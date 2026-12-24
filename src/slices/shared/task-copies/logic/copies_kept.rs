//! F66 D: a session's work kept by task-copies, and the task's branch exported for a session. Three folders
//! of the slice's own beside the copies, never lent to an agent or a lane: `incoming/` (one slot per
//! session, held by the live process of one call of the owner's `keep`, written by providers), `kept/` (a session's bundle, at most four per task and 1 GiB
//! together) and `exports/` (the task's branch, bundled from the mirror for one read). A kept bundle reaches
//! the mirror only through `accept_kept_from` and its quarantine.

use super::super::git::git_mirror_stream;
use super::*;
use std::io::{Read, Write};
use std::marker::PhantomData;
use std::sync::Mutex;

const INCOMING: &str = "incoming";
const KEPT: &str = "kept";
const EXPORTS: &str = "exports";
/// At most this many kept bundles of a task, and this many bytes of them together.
const MAX_KEPT: usize = 4;
const MAX_KEPT_BYTES: u64 = 1 << 30;
/// At most this many exports of a task at once (T3): past them a new one is `busy`.
const MAX_EXPORTS: usize = 4;
/// The step's lock between processes (T4): the server and `app-server work` beside it.
const STEP_FILE: &str = "step.lock";

/// The slots and exports this process holds open, by the absolute name of their mark (T1-T3): each one's
/// lock (`flock`) lives until its keep ends, a later export of the task by this process, or the process.
/// Another process sees it held, and once the process is gone, free: never by age.
static HELD: Mutex<Vec<(PathBuf, Lock)>> = Mutex::new(Vec::new());

fn held() -> std::sync::MutexGuard<'static, Vec<(PathBuf, Lock)>> {
    HELD.lock().unwrap_or_else(|p| p.into_inner())
}

thread_local! {
    /// This thread holds step.lock: it is inside a step (F65).
    static IN_STEP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A step, held: step.lock of the grant, and this thread inside the step until it is dropped.
pub(in super::super) struct Stepping {
    _lock: Lock,
    /// TM1: not `Send`. The mark "inside the step" is this thread's, set when the step begins and taken
    /// away when it is dropped, so a Stepping held across an `.await` or moved to another thread would
    /// mark the wrong thread: that does not build.
    _this_thread: PhantomData<*const ()>,
}

impl Drop for Stepping {
    fn drop(&mut self) {
        IN_STEP.with(|inside| inside.set(false));
    }
}

#[cfg(test)]
type TestHook = (&'static str, Box<dyn FnOnce()>);

#[cfg(test)]
thread_local! {}

#[cfg(test)]
thread_local! {
    /// The tests' seams, by name: each runs once, on this thread, where the code reaches it.
    static SEAMS: std::cell::RefCell<Vec<TestHook>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Runs the seam `name` this thread's test set, once.
#[cfg(test)]
pub(super) fn seam(name: &str) {
    let found = SEAMS.with(|seams| {
        let mut seams = seams.borrow_mut();
        let at = seams.iter().position(|(n, _)| *n == name)?;
        Some(seams.remove(at).1)
    });
    if let Some(seam) = found {
        seam();
    }
}

#[cfg(test)]
impl Place {
    /// The tests' seam: `seam` runs on this thread once, after a reader outside a step found the mirror's
    /// config not as kept and before it tries step.lock (a step through meanwhile).
    pub(in super::super) fn before_trying_step(&self, seam: impl FnOnce() + 'static) {
        self.at_seam("before_try_step", seam);
    }

    /// The tests' seam `name` (`before_try_step`, `after_init`, `before_fetch`, `before_branch_move`):
    /// `seam` runs on this thread once, where the code reaches it.
    pub(in super::super) fn at_seam(&self, name: &'static str, seam: impl FnOnce() + 'static) {
        SEAMS.with(|seams| seams.borrow_mut().push((name, Box::new(seam))));
    }
}

/// Whether this thread is inside a step (holds step.lock): only there is the mirror's seal or alarm
/// written (F65); outside, the mirror's config is only looked at.
pub(super) fn in_step() -> bool {
    IN_STEP.with(|inside| inside.get())
}

/// A session or an export's nonce: 32 lowercase hex, safe as one path segment.
pub(in super::super) fn hex_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn invalid() -> Refusal {
    refuse("invalid_input", "an id is not 32 hex or not a task's")
}

impl Place {
    /// The step's lock between processes (T4, F65): every step that writes the mirror, a quarantine or the
    /// record takes it before the process's own Mutex, and lets it go after (`Dir::lock`, `flock`). While it
    /// is held, this thread is inside the step ([`in_step`]): only there are the mirror's seal and alarm
    /// written.
    pub(in super::super) fn step_lock(&self) -> Result<Stepping, Refusal> {
        let lock = self
            .root
            .lock(STEP_FILE)
            .map_err(|_| refuse("storage", "the step's lock cannot be taken"))?;
        IN_STEP.with(|inside| inside.set(true));
        Ok(Stepping {
            _lock: lock,
            _this_thread: PhantomData,
        })
    }

    /// step.lock taken without waiting, for a reader outside a step (G1b, Mac, F65): `None` while a step
    /// holds it (or it cannot be taken); otherwise this thread is inside a step of its own until dropped.
    pub(super) fn try_step(&self) -> Option<Stepping> {
        let lock = self.root.try_lock(STEP_FILE).ok()?;
        IN_STEP.with(|inside| inside.set(true));
        Some(Stepping {
            _lock: lock,
            _this_thread: PhantomData,
        })
    }

    /// Takes the lock of a mark without waiting: one held by a live process (this one too) is `busy`.
    fn try_mark(&self, mark: &Path) -> Result<Lock, Refusal> {
        match self.root.try_lock(mark) {
            Ok(lock) => Ok(lock),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                Err(refuse("busy", "a live process holds it"))
            }
            Err(_) => Err(refuse("storage", "a mark cannot be taken")),
        }
    }

    fn mark_name(&self, mark: &Path) -> Result<PathBuf, Refusal> {
        self.abs(mark)
    }

    /// This process holds the mark `mark` from now on.
    fn hold(&self, mark: &Path, lock: Lock) -> Result<(), Refusal> {
        let name = self.mark_name(mark)?;
        held().push((name, lock));
        Ok(())
    }

    /// Whether this process holds the mark.
    fn holds(&self, mark: &Path) -> bool {
        self.mark_name(mark)
            .is_ok_and(|name| held().iter().any(|(held, _)| *held == name))
    }

    /// This process lets go of every mark at `mark` or below it.
    fn let_go(&self, mark: &Path) {
        if let Ok(name) = self.mark_name(mark) {
            held().retain(|(held, _)| !held.starts_with(&name));
        }
    }

    /// `<commit> <ref>`, a line for every branch of the mirror.
    pub(in super::super) fn branch_heads(&self, mirror: &Path) -> Result<String, Refusal> {
        let format = "--format=%(objectname) %(refname)";
        let heads = self.run(
            mirror,
            Reach::Local,
            &["for-each-ref", format, "refs/heads"],
        )?;
        if !heads.ok() {
            return Err(refuse("git", first_line(&heads.err)));
        }
        Ok(heads.out)
    }

    /// A pack of the mirror's objects that `list` (a `rev-list --objects`) names.
    pub(in super::super) fn packed(
        &self,
        mirror_rel: &Path,
        list: &[&str],
    ) -> Result<Vec<u8>, Refusal> {
        let mirror = self.abs(mirror_rel)?;
        let failed = |why: &str| refuse("git", why.to_owned());
        let bytes = |from: &mut dyn std::io::BufRead| {
            let mut all = Vec::new();
            from.take(MAX_BUNDLE + 1).read_to_end(&mut all).map(|_| all)
        };
        let git = |args: &[&str], input: Vec<u8>| {
            self.guarded(mirror_rel, || {
                let (got, ok) = git_mirror_stream(&mirror, self.transports, args, input, bytes)
                    .map_err(|why| failed(&why))?;
                got.ok()
                    .filter(|got| ok || got.len() as u64 > MAX_BUNDLE)
                    .ok_or_else(|| failed("the package cannot be made"))
            })
        };
        let objects = git(list, Vec::new())?;
        git(&["pack-objects", "-q", "--stdout"], objects)
    }

    /// The package of `export` with `have`, written at `to`: the head's name and a pack. In the ship's own
    /// repository the other computer has no other way to the base and the branches: between them stand
    /// `base <name>`, a line `<commit> <ref>` for every branch and an empty line, and the history is whole.
    fn package(
        &self,
        target: &Target,
        mirror_rel: &Path,
        to: &Path,
        head: &str,
        have: &str,
    ) -> Result<(), Refusal> {
        let mirror = self.abs(mirror_rel)?;
        let heads = if target.is_own() {
            self.branch_heads(&mirror)?
        } else {
            String::new()
        };
        let known = !have.is_empty() && self.commit_of(&mirror, have)?.is_some();
        let not = format!("^{have}");
        let mut list = vec!["rev-list", "--objects"];
        if !known && !target.is_own() {
            list.push("--no-walk");
        }
        list.push(head);
        list.extend(heads.lines().filter_map(|line| line.split(' ').next()));
        if known {
            list.push(&not);
        }
        let pack = self.packed(mirror_rel, &list)?;
        self.root
            .write_with(to, 0o600, |file| {
                writeln!(file, "{head}")?;
                if target.is_own() {
                    writeln!(file, "base {}\n{heads}", target.base)?;
                }
                file.write_all(&pack)
            })
            .map_err(|_| refuse("storage", "the package cannot be written"))
    }

    /// `export_bundle`: the task's branch `task-<id>` of the mirror, at its head, bundled alone into
    /// `exports/<task>/<nonce>/task-<id>.bundle` (Git under the mirror's guard, G1b), and that folder lent
    /// for one read. KP4: whatever an earlier export of the task left goes first, so a repeat never finds an
    /// old file. Past 256 MiB: `too_large`, and nothing stays.
    ///
    /// F91, `have`: the package for a computer without the mirror, under the same name: the head on the
    /// first line, then a pack of what the head holds and `have` does not (`have` unknown here or empty:
    /// the head alone, without its history).
    pub(in super::super) fn export(
        &self,
        target: &Target,
        nonce: &str,
        have: Option<&str>,
    ) -> Result<Lent, Refusal> {
        self.check_target(target)?;
        if !hex_id(nonce) {
            return Err(invalid());
        }
        let no_copy = || refuse("no_copy", "nothing was prepared for this task");
        let mirror_rel = self.mirror_rel(target)?;
        if !self.root.exists(&mirror_rel) {
            return Err(no_copy());
        }
        let mirror = self.abs(&mirror_rel)?;
        let branch_ref = format!("refs/heads/{}", target.branch());
        let head = self.commit_of(&mirror, &branch_ref)?.ok_or_else(no_copy)?;
        let task = &target.task_id;
        let task_rel = self.under(&[EXPORTS, task])?;
        self.make_dir(&task_rel, "the exports' folder cannot be made")?;
        // An earlier export of the task by this very process is over: a process exports once at a time. Its
        // mark is free once let go, and the sweep below takes it away with its folder.
        self.let_go(&task_rel);
        let mark = self.under(&[EXPORTS, task, &format!("{nonce}.open")])?;
        let lock = self.try_mark(&mark)?;
        let rel = self.under(&[EXPORTS, task, nonce])?;
        // KP4, T3: what no live process holds goes; one a live process still reads stays.
        let live = self.sweep_exports(&task_rel, nonce)?;
        if live >= MAX_EXPORTS {
            return Err(refuse("busy", "the task has as many exports as it may"));
        }
        self.clear(&rel)?;
        self.make_dir(&rel, "the export's folder cannot be made")?;
        let name = format!("{}.bundle", target.branch());
        let made = match have {
            None => {
                let out = self.abs(&rel.join(&name))?;
                out.to_str()
                    .ok_or_else(|| refuse("unsafe_path", "the export's name is not text"))
                    .and_then(|out| {
                        self.must(&mirror, &["bundle", "create", "-q", out, &branch_ref])
                    })
                    .map(drop)
            }
            Some(have) => self.package(target, &mirror_rel, &rel.join(&name), &head, have),
        };
        let fits = || {
            self.root
                .stat(rel.join(&name))
                .is_ok_and(|s| s.is_file() && s.len <= MAX_BUNDLE)
        };
        if let Err(refusal) = made {
            let _ = self.root.remove_dir_all(&rel);
            return Err(refusal);
        }
        if !fits() {
            let _ = self.root.remove_dir_all(&rel);
            return Err(refuse("too_large", "the task's branch is past 256 MiB"));
        }
        let lent = self
            .root
            .lend(&rel)
            .map_err(|_| refuse("unsafe_path", "the export's folder cannot be lent"))?;
        self.hold(&mark, lock)?;
        Ok(lent)
    }

    /// The task's copy is removed: its exports go with it, this process's own too; one another live process
    /// still reads stays.
    pub(in super::super) fn drop_exports(&self, task: &str) {
        if let Ok(task_rel) = self.under(&[EXPORTS, task])
            && self.root.exists(&task_rel)
        {
            self.let_go(&task_rel);
            let _ = self.sweep_exports(&task_rel, "");
        }
    }

    /// Removes every export of the task no live process holds (its folder and its mark), but `nonce`'s;
    /// the number of those still held.
    fn sweep_exports(&self, task_rel: &Path, nonce: &str) -> Result<usize, Refusal> {
        let entries = self
            .root
            .list(task_rel)
            .map_err(|_| refuse("storage", "the exports cannot be read"))?;
        let mut nonces: Vec<String> = entries
            .iter()
            .filter_map(|e| e.name.to_str())
            .map(|name| name.strip_suffix(".open").unwrap_or(name).to_owned())
            .filter(|other| hex_id(other) && other != nonce)
            .collect();
        nonces.sort();
        nonces.dedup();
        let mut live = 0;
        for other in nonces {
            let mark = task_rel.join(format!("{other}.open"));
            match self.try_mark(&mark) {
                // Nonces are never used again, so a free mark is removed with its export.
                Ok(lock) => {
                    let _ = self.clear(&task_rel.join(&other));
                    let _ = self.root.remove_file(&mark);
                    drop(lock);
                }
                Err(refusal) if refusal.code == "busy" => live += 1,
                Err(refusal) => return Err(refusal),
            }
        }
        Ok(live)
    }

    /// `open_kept_slot`: the slot of one call of the owner's `keep` of `session`
    /// (`incoming/<task>/<session>/`), lent to providers to write the session's bundle into. KP2, T1: the
    /// slot is held by the live process that opened it, through its mark `incoming/<task>/<session>.open`
    /// (a `flock` beside the slot, not lent) until its keep ends or the process does: while it is held,
    /// another opening is `busy`, however long its writer takes; once free, what a writer that is gone left
    /// goes at once.
    pub(in super::super) fn open_slot(&self, task: &str, session: &str) -> Result<Lent, Refusal> {
        if !safe_name(task) || !hex_id(session) {
            return Err(invalid());
        }
        let (slot, mark) = self.slot_of(task, session)?;
        self.make_dir(
            &self.under(&[INCOMING, task])?,
            "the incoming folder cannot be made",
        )?;
        let lock = self.try_mark(&mark)?;
        self.clear(&slot)?;
        self.make_dir(&slot, "the slot cannot be made")?;
        let lent = self
            .root
            .lend(&slot)
            .map_err(|_| refuse("unsafe_path", "the slot cannot be lent"))?;
        self.hold(&mark, lock)?;
        Ok(lent)
    }

    /// The slot of `session` and its mark, as names under the root.
    fn slot_of(&self, task: &str, session: &str) -> Result<(PathBuf, PathBuf), Refusal> {
        let slot = self.under(&[INCOMING, task, session])?;
        let mark = self.under(&[INCOMING, task, &format!("{session}.open")])?;
        Ok((slot, mark))
    }

    /// The call that opened the slot is over (T2: whatever its end): the slot goes, and this process lets
    /// its mark go. The mark's file stays (a session's next slot takes the same one; removing it would let
    /// two processes lock two files of one name). What cannot be removed now goes at the next opening.
    fn close_slot(&self, task: &str, session: &str) {
        if let Ok((slot, mark)) = self.slot_of(task, session) {
            let _ = self.clear(&slot);
            self.let_go(&mark);
        }
    }

    /// The task's copy is removed: its slot marks (`incoming/<task>`) go with it, in that step, when no live
    /// process holds any of them (each taken here without waiting, and held until the folder is gone, so no
    /// opening comes between: an opening takes its mark under step.lock too). While one is held, the
    /// folder stays as it is. What cannot be read or removed stays too: the copy is removed either way.
    pub(in super::super) fn drop_incoming(&self, task: &str) {
        let Ok(task_rel) = self.under(&[INCOMING, task]) else {
            return;
        };
        if !self.root.exists(&task_rel) {
            return;
        }
        let Ok(entries) = self.root.list(&task_rel) else {
            return;
        };
        let mut taken = Vec::new();
        for name in entries.iter().filter_map(|e| e.name.to_str()) {
            if name.ends_with(".open") {
                match self.try_mark(&task_rel.join(name)) {
                    Ok(lock) => taken.push(lock),
                    Err(_) => return,
                }
            }
        }
        let _ = self.clear(&task_rel);
        drop(taken);
    }

    /// `keep_session`: the bundle providers wrote into the session's slot moves into
    /// `kept/<task>/<session>/task-<task>.bundle`, and the slot goes. Only a plain file, looked at without
    /// following a link (`unsafe_path`), at most 256 MiB (`too_large`); a session kept already is
    /// `exists` unless the bytes are the same (then the same answer again); past four bundles or 1 GiB of
    /// the task's, `kept_full`, and what is kept stays as it is. The bytes kept.
    pub(in super::super) fn keep(&self, target: &Target, session: &str) -> Result<u64, Refusal> {
        let task = target.task_id.as_str();
        if !safe_name(task) || !hex_id(session) {
            return Err(invalid());
        }
        let (_, mark) = self.slot_of(task, session)?;
        if !self.holds(&mark) {
            // Not this process's slot: one a live process holds is busy; one no process holds is what a
            // writer that is gone left, never kept.
            let lock = self.try_mark(&mark)?;
            self.close_slot(task, session);
            drop(lock);
            return Err(refuse("no_bundle", "no slot of this keep holds a bundle"));
        }
        let kept = self.keep_held(target, session);
        self.close_slot(task, session);
        kept
    }

    /// `keep` of the slot this process holds; whatever the end, `keep` closes the slot after. KB1 (F65):
    /// the slot's writer may outlive its entry and rewrite the file, so what is kept is a copy checked as
    /// accept checks a bundle (check B, the same function, [`Place::checked_bundle`], with no commit to
    /// compare): anything else is `invalid_bundle`, and what is kept stays as it was.
    fn keep_held(&self, target: &Target, session: &str) -> Result<u64, Refusal> {
        let task = target.task_id.as_str();
        let (slot_rel, _) = self.slot_of(task, session)?;
        let name = format!("task-{task}.bundle");
        let file = slot_rel.join(&name);
        let len = match self.root.stat(&file) {
            Ok(stat) if stat.is_file() => stat.len,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Err(refuse("no_bundle", "the slot holds no bundle"));
            }
            _ => {
                return Err(refuse(
                    "unsafe_path",
                    "the slot's bundle is not a plain file",
                ));
            }
        };
        if len > MAX_BUNDLE {
            return Err(refuse("too_large", "the bundle is past 256 MiB"));
        }
        let invalid_bundle = |why: &str| refuse("invalid_bundle", why.to_owned());
        // Check B against the mirror as it is now (the task's own, under this step), in accept's order:
        // the target's names, the task's one accept or keep at a time, the mirror taken.
        self.check_target(target)?;
        let _one = self.accepting(target)?;
        self.take_mirror(target)?;
        let mirror_rel = self.mirror_rel(target)?;
        if !self.root.exists(&mirror_rel) {
            return Err(invalid_bundle("no mirror to check the bundle against"));
        }
        let mirror = self.abs(&mirror_rel)?;
        let base_head = self
            .commit_of(&mirror, &format!("refs/heads/{}", target.base))?
            .ok_or_else(|| invalid_bundle("no base in the mirror to check the bundle against"))?;
        let quarantine_rel = self.under(&[super::accept::QUARANTINE, task])?;
        self.clear(&quarantine_rel)?;
        let checked = self
            .root
            .open_read(&file)
            .map_err(|_| refuse("unsafe_path", "the slot's bundle is not a plain file"));
        // There is no commit to compare; work sharing no history with the base is no bundle of the task.
        let checked = checked.and_then(|bundle| {
            self.checked_bundle(
                target,
                &mirror_rel,
                &quarantine_rel,
                bundle,
                super::accept::Checking::Keep,
                &base_head,
            )
        });
        let checked = checked.map_err(|refusal| match refusal.code {
            "not_on_base" => invalid_bundle(&refusal.message),
            _ => refusal,
        });
        let kept = checked.and_then(|_| {
            self.keep_checked(task, session, &quarantine_rel.join("incoming.bundle"))
        });
        let _ = self.root.remove_dir_all(&quarantine_rel);
        kept
    }

    /// The checked copy `copy` (in the quarantine) kept as `session`'s bundle: the same bytes kept already
    /// are the same answer, other bytes `exists`; past the task's four bundles or 1 GiB `kept_full`.
    fn keep_checked(&self, task: &str, session: &str, copy: &Path) -> Result<u64, Refusal> {
        let name = format!("task-{task}.bundle");
        let len = match self.root.stat(copy) {
            Ok(stat) if stat.is_file() => stat.len,
            _ => return Err(refuse("storage", "the checked bundle cannot be read")),
        };
        let kept_rel = self.under(&[KEPT, task, session])?;
        let kept = kept_rel.join(&name);
        match self.root.stat(&kept) {
            Ok(stat) if stat.is_file() => {
                let same = stat.len == len && self.sha_of(&kept)? == self.sha_of(copy)?;
                return if same {
                    Ok(len)
                } else {
                    Err(refuse("exists", "another bundle of the session is kept"))
                };
            }
            Ok(_) => {
                return Err(refuse("unsafe_path", "the kept bundle is not a plain file"));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return Err(refuse("storage", "the kept bundles cannot be read")),
        }
        let (bundles, bytes) = self.kept_of(task)?;
        if bundles >= MAX_KEPT || bytes.saturating_add(len) > MAX_KEPT_BYTES {
            return Err(refuse("kept_full", "the task keeps as much as it may"));
        }
        self.make_dir(&kept_rel, "the kept folder cannot be made")?;
        self.root
            .rename(copy, &kept)
            .map_err(|_| refuse("storage", "the bundle cannot be kept"))?;
        // What moved is what was checked: a plain file of that length, else it goes.
        if !self
            .root
            .stat(&kept)
            .is_ok_and(|s| s.is_file() && s.len == len)
        {
            let _ = self.root.remove_dir_all(&kept_rel);
            return Err(refuse("unsafe_path", "the kept bundle changed"));
        }
        Ok(len)
    }

    /// `kept_of`: how many bundles the task keeps, and their bytes; slots are not counted. Anything that
    /// cannot be read is `storage` (providers takes it as full).
    pub(in super::super) fn kept_of(&self, task: &str) -> Result<(usize, u64), Refusal> {
        if !safe_name(task) {
            return Err(invalid());
        }
        let task_rel = self.under(&[KEPT, task])?;
        let sessions = match self.root.list(&task_rel) {
            Ok(sessions) => sessions,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok((0, 0)),
            Err(_) => return Err(refuse("storage", "the kept bundles cannot be read")),
        };
        let name = format!("task-{task}.bundle");
        let (mut bundles, mut bytes) = (0, 0u64);
        for session in sessions {
            let rel = task_rel.join(&session.name).join(&name);
            match self.root.stat(&rel) {
                Ok(stat) if stat.is_file() => {
                    bundles += 1;
                    bytes = bytes.saturating_add(stat.len);
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                _ => return Err(refuse("storage", "a kept bundle cannot be read")),
            }
        }
        Ok((bundles, bytes))
    }

    /// The folder a kept bundle of `session` lies in, as `accept_from` reads it; none is `no_kept`.
    pub(in super::super) fn kept(&self, task: &str, session: &str) -> Result<Dir, Refusal> {
        if !safe_name(task) || !hex_id(session) {
            return Err(invalid());
        }
        let rel = self.under(&[KEPT, task, session])?;
        let no_kept = || refuse("no_kept", "no bundle of the session is kept");
        if !self.is_file(&rel.join(format!("task-{task}.bundle"))) {
            return Err(no_kept());
        }
        self.root.sub(&rel).map_err(|_| no_kept())
    }

    /// `drop_kept`, and a kept bundle taken: the session's kept folder goes; none is `no_kept`.
    pub(in super::super) fn drop_kept(&self, task: &str, session: &str) -> Result<(), Refusal> {
        drop(self.kept(task, session)?);
        let rel = self.under(&[KEPT, task, session])?;
        self.root
            .remove_dir_all(&rel)
            .map_err(|_| refuse("storage", "the kept bundle cannot be removed"))
    }

    /// The SHA-256 of a file of the root, read without following a link.
    fn sha_of(&self, rel: &Path) -> Result<[u8; 32], Refusal> {
        let mut file = self
            .root
            .open_read(rel)
            .map_err(|_| refuse("unsafe_path", "a bundle cannot be read"))?;
        let mut hash = Sha256::new();
        let mut buf = vec![0u8; 64 << 10];
        loop {
            match file.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => hash.update(&buf[..n]),
                Err(_) => return Err(refuse("storage", "a bundle cannot be read")),
            }
        }
        Ok(hash.finalize().into())
    }
}
