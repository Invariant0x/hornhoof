//! F66 D: the work of a session on another computer as it comes in, and the task's branch exported for it. Two
//! folders of the slice's own beside the copies, never lent to an agent or a lane: `incoming/` (one slot per
//! session, written by machines) and `exports/` (the task's branch, packed from the mirror for one read). What a
//! slot holds reaches the mirror only through `accept_kept_from` and its quarantine.

use super::super::git::git_mirror_stream;
use super::*;
use std::io::{Read, Write};
use std::marker::PhantomData;

const INCOMING: &str = "incoming";
const EXPORTS: &str = "exports";
/// Where a version before this one left the bundles it refused; their work stands on the computer that made it.
const KEPT: &str = "kept";
/// The step's lock: the mirror, the copies and the record change together, one step at a time.
const STEP_FILE: &str = "step.lock";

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
    /// The tests' seam `name` (`before_try_step`, `after_init`, `before_fetch`, `before_branch_move`):
    /// `seam` runs on this thread once, where the code reaches it. `before_try_step` is reached after a reader outside
    /// a step found the mirror's config not as kept and before it tries step.lock (a step through meanwhile).
    pub(in super::super) fn at_seam(&self, name: &'static str, seam: impl FnOnce() + 'static) {
        SEAMS.with(|seams| seams.borrow_mut().push((name, Box::new(seam))));
    }
}

/// Whether this thread is inside a step (holds step.lock): only there is the mirror's seal or alarm
/// written (F65); outside, the mirror's config is only looked at.
pub(super) fn in_step() -> bool {
    IN_STEP.with(|inside| inside.get())
}

/// A session or a turn's token: 32 lowercase hex, safe as one path segment.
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

    /// `open_kept_slot`: the slot of `session` (`incoming/<task>/<session>/`), lent empty to machines to write the
    /// session's bundle into. What a try before this one left in it goes.
    pub(in super::super) fn open_slot(&self, task: &str, session: &str) -> Result<Lent, Refusal> {
        let slot = self.slot_of(task, session)?;
        self.clear(&slot)?;
        self.make_dir(&slot, "the slot cannot be made")?;
        self.root
            .lend(&slot)
            .map_err(|_| refuse("unsafe_path", "the slot cannot be lent"))
    }

    /// The slot of `session` as machines left it; none is `no_bundle`.
    pub(in super::super) fn slot(&self, task: &str, session: &str) -> Result<Dir, Refusal> {
        self.root
            .sub(self.slot_of(task, session)?)
            .map_err(|_| refuse("no_bundle", "the session has no slot"))
    }

    /// The slot of `session` goes. What cannot be removed now goes at the next opening.
    pub(in super::super) fn drop_slot(&self, task: &str, session: &str) {
        if let Ok(slot) = self.slot_of(task, session) {
            let _ = self.clear(&slot);
        }
    }

    /// The slot of `session`, as a name under the root.
    fn slot_of(&self, task: &str, session: &str) -> Result<PathBuf, Refusal> {
        if !safe_name(task) || !hex_id(session) {
            return Err(invalid());
        }
        self.under(&[INCOMING, task, session])
    }

    /// The task's copy is removed: what was on its way in and out goes with it. What cannot be removed stays: the
    /// copy is removed either way.
    pub(in super::super) fn drop_passing(&self, task: &str) {
        for folder in [EXPORTS, INCOMING, KEPT] {
            if let Ok(rel) = self.under(&[folder, task]) {
                let _ = self.clear(&rel);
            }
        }
    }
}
