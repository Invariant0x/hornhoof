//! F66 D: the work of a session on another computer kept by task-copies, and the task's branch exported for it.
//! Three folders of the slice's own beside the copies, never lent to an agent or a lane: `incoming/` (one slot per
//! session, written by machines), `kept/` (a session's bundle, at most four per task and 1 GiB together) and
//! `exports/` (the task's branch, packed from the mirror for one read). A kept bundle reaches the mirror only
//! through `accept_kept_from` and its quarantine.

use super::super::git::git_mirror_stream;
use super::*;
use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::marker::PhantomData;
use std::sync::{Mutex, MutexGuard};

const INCOMING: &str = "incoming";
const KEPT: &str = "kept";
const EXPORTS: &str = "exports";
/// At most this many kept bundles of a task, and this many bytes of them together.
const MAX_KEPT: usize = 4;
const MAX_KEPT_BYTES: u64 = 1 << 30;
/// The step's lock: the mirror, the copies and the record change together, one step at a time.
const STEP_FILE: &str = "step.lock";

/// The slots being written, by their absolute names: each from its opening until its keep. What a server
/// before this one left is not among them.
static SLOTS: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

fn slots() -> MutexGuard<'static, BTreeSet<PathBuf>> {
    SLOTS.lock().unwrap_or_else(|p| p.into_inner())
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

/// A session: 32 lowercase hex, safe as one path segment.
pub(in super::super) fn hex_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn invalid() -> Refusal {
    refuse("invalid_input", "an id is not 32 hex or not a task's")
}

impl Place {
    /// The step's lock (T4, F65): every step that writes the mirror, a quarantine or the record takes it.
    /// While it is held, this thread is inside the step ([`in_step`]): only there are the mirror's seal and
    /// alarm written.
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

    /// The package of `export`, written at `to`: the head's name and a pack. In the ship's own repository
    /// the other computer has no other way to the base and the branches: between them stand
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

    /// `export_bundle`: the task's branch `task-<id>` of the mirror, for a computer without the mirror
    /// (F91), at `exports/<task>/task-<id>.bundle` (Git under the mirror's guard, G1b), and that folder lent
    /// for one read: the head on the first line, then a pack of what the head holds and `have` does not
    /// (`have` unknown here or empty: the head alone, without its history). KP4: what an earlier export of the
    /// task left goes first, so a repeat never finds an old file. Past 256 MiB: `too_large`, and nothing
    /// stays.
    pub(in super::super) fn export(&self, target: &Target, have: &str) -> Result<Lent, Refusal> {
        self.check_target(target)?;
        let no_copy = || refuse("no_copy", "nothing was prepared for this task");
        let mirror_rel = self.mirror_rel(target)?;
        if !self.root.exists(&mirror_rel) {
            return Err(no_copy());
        }
        let mirror = self.abs(&mirror_rel)?;
        let branch_ref = format!("refs/heads/{}", target.branch());
        let head = self.commit_of(&mirror, &branch_ref)?.ok_or_else(no_copy)?;
        let rel = self.under(&[EXPORTS, &target.task_id])?;
        self.clear(&rel)?;
        self.make_dir(&rel, "the export's folder cannot be made")?;
        let file = rel.join(format!("{}.bundle", target.branch()));
        let made = self
            .package(target, &mirror_rel, &file, &head, have)
            .and_then(|()| {
                self.root
                    .stat(&file)
                    .is_ok_and(|s| s.is_file() && s.len <= MAX_BUNDLE)
                    .then_some(())
                    .ok_or_else(|| refuse("too_large", "the task's branch is past 256 MiB"))
            });
        if let Err(refusal) = made {
            let _ = self.root.remove_dir_all(&rel);
            return Err(refusal);
        }
        self.root
            .lend(&rel)
            .map_err(|_| refuse("unsafe_path", "the export's folder cannot be lent"))
    }

    /// `open_kept_slot`: the slot of `session` (`incoming/<task>/<session>/`), lent to machines to write the
    /// session's bundle into. KP2, T1: from its opening until its keep the slot is its writer's, and another
    /// opening is `busy`, however long that takes; what a server before this one left goes at once.
    pub(in super::super) fn open_slot(&self, task: &str, session: &str) -> Result<Lent, Refusal> {
        let slot = self.slot_of(task, session)?;
        let name = self.abs(&slot)?;
        if slots().contains(&name) {
            return Err(refuse("busy", "the session's slot is being written"));
        }
        self.clear(&slot)?;
        self.make_dir(&slot, "the slot cannot be made")?;
        let lent = self
            .root
            .lend(&slot)
            .map_err(|_| refuse("unsafe_path", "the slot cannot be lent"))?;
        slots().insert(name);
        Ok(lent)
    }

    /// The slot of `session`, as a name under the root.
    fn slot_of(&self, task: &str, session: &str) -> Result<PathBuf, Refusal> {
        if !safe_name(task) || !hex_id(session) {
            return Err(invalid());
        }
        self.under(&[INCOMING, task, session])
    }

    /// The task's copy is removed: its export goes with it, and so do its slots unless one is being written.
    /// What cannot be removed stays: the copy is removed either way.
    pub(in super::super) fn drop_passing(&self, task: &str) {
        if let Ok(exports) = self.under(&[EXPORTS, task]) {
            let _ = self.clear(&exports);
        }
        if let Ok(incoming) = self.under(&[INCOMING, task])
            && let Ok(name) = self.abs(&incoming)
            && !slots().iter().any(|slot| slot.starts_with(&name))
        {
            let _ = self.clear(&incoming);
        }
    }

    /// `keep_session`: the bundle machines wrote into the session's slot moves into
    /// `kept/<task>/<session>/task-<task>.bundle`, and the slot goes. Only a plain file, looked at without
    /// following a link (`unsafe_path`), at most 256 MiB (`too_large`); a session kept already is
    /// `exists` unless the bytes are the same (then the same answer again); past four bundles or 1 GiB of
    /// the task's, `kept_full`, and what is kept stays as it is. The bytes kept.
    pub(in super::super) fn keep(&self, target: &Target, session: &str) -> Result<u64, Refusal> {
        let slot = self.slot_of(&target.task_id, session)?;
        // One that nobody opened is what a server before this one left: never kept.
        let kept = if slots().remove(&self.abs(&slot)?) {
            self.keep_written(target, session, &slot)
        } else {
            Err(refuse("no_bundle", "no slot of this keep holds a bundle"))
        };
        // T2: whatever the end. What cannot be removed now goes at the next opening.
        let _ = self.clear(&slot);
        kept
    }

    /// `keep` of a slot that was opened. KB1 (F65): what is kept is a copy checked as accept checks a bundle
    /// (check B, the same function, [`Place::checked_bundle`], with no commit to compare): anything else is
    /// `invalid_bundle`, and what is kept stays as it was.
    fn keep_written(&self, target: &Target, session: &str, slot: &Path) -> Result<u64, Refusal> {
        let task = target.task_id.as_str();
        let name = format!("task-{task}.bundle");
        let file = slot.join(&name);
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
        // the target's names, the mirror taken.
        self.check_target(target)?;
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
