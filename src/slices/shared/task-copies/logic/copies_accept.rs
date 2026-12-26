//! Decision B: the agent's work taken from a bundle of its clone, through a quarantine of the server's
//! own, into the mirror (F91, and F66 D through the same function).

use super::*;
use std::collections::BTreeSet;
use std::sync::Mutex;

/// Where a bundle is taken apart before anything of it reaches the mirror. Never lent.
pub(super) const QUARANTINE: &str = "quarantine";

/// What check B ([`Place::checked_bundle`]) checks a bundle for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Checking<'a> {
    /// accept: the task's branch at exactly this commit.
    Accept(&'a str),
    /// accept_kept: the task's branch at exactly this commit, and only forward from `head`, the head the
    /// branch had before the bundle was looked at (none: no such branch). Asked before the base: a commit
    /// the head is or holds is [`Passed::InBranch`]; one that does not continue the head is `branch_moved`.
    Kept {
        commit: &'a str,
        head: Option<&'a str>,
    },
    /// keep (KB1): no commit to compare.
    Keep,
}

/// What a bundle that passed check B is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Passed {
    /// Its commit is work to be taken, or kept.
    Work,
    /// [`Checking::Kept`]: the task's branch holds the commit already; there is nothing to take.
    InBranch,
}

/// Which hand-in takes a bundle into the branch.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    /// accept_work (F91): the branch goes to the commit named, whatever it held (rewritten work is taken).
    Work,
    /// accept_kept: the branch only goes forward, a kept bundle may be long after its work.
    Kept,
    /// accept_kept of what a disconnected computer left, when its task's branch does not take it: a branch of
    /// its own, `left-task-<id>-<commit>`; what it merged into the base, `left-<base>-<commit>`.
    Aside,
}

/// Where the executor's lane leaves its bundle for the server (lent to its work turn, `open_outbox`).
const OUTBOX: &str = "outbox";
const RECEIVED: &str = "received";
/// The quarantines in use: one hand-in of a task at a time (A5).
static ACCEPTING: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

/// A task's turn to be handed in, held until dropped.
pub(in super::super) struct AcceptSlot(PathBuf);

impl Drop for AcceptSlot {
    fn drop(&mut self) {
        ACCEPTING
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&self.0);
    }
}

impl Place {
    /// Decision B (F91, and F66 D through the same function): takes the task's branch `task-<id>` from a
    /// bundle the lane made in the agent's own clone, and returns the commit taken. Only that branch is
    /// taken, only at exactly `commit`, and only on the base: HEAD, tags and other branches of the bundle
    /// are left out. The bundle is taken apart in a quarantine of the server's own (it reads the mirror's
    /// objects, writes none of them): every object of it is checked as `transfer.fsckObjects` checks a
    /// push (`index-pack --strict`), the commit's history must be whole, and every prerequisite must be in
    /// the mirror. Only then do the objects the commit needs move into the mirror and the branch move;
    /// no config, hook or other ref of the bundle or the clone ever reaches it, but one: a computer of the
    /// fleet has no other way to the base of the ship's own repository, so a base in the bundle that continues the mirror's (the
    /// team merged) moves it forward; one that went apart from it is `base_moved`, with the branch taken. A refusal leaves the mirror
    /// as it was: `wrong_commit`, `invalid_bundle`, `not_on_base`.
    pub(in super::super) fn accept(
        &self,
        target: &Target,
        bundle: impl Read,
        commit: &str,
    ) -> Result<String, Refusal> {
        self.take(target, bundle, commit, Way::Work)?;
        Ok(commit.to_owned())
    }

    /// [`Way::Aside`]: the kept bundle becomes a branch of its own; the task's branch and the base stay.
    pub(in super::super) fn accept_aside(
        &self,
        kept: &Dir,
        target: &Target,
        commit: &str,
    ) -> Result<(), Refusal> {
        let file = self.open_bundle(kept, target)?;
        self.take(target, file, commit, Way::Aside).map(drop)
    }

    /// The one taking of a bundle into the task's branch, by both ways. `false`: the branch holds the
    /// commit already and nothing moved ([`Way::Kept`] alone).
    fn take(
        &self,
        target: &Target,
        bundle: impl Read,
        commit: &str,
        way: Way,
    ) -> Result<bool, Refusal> {
        self.check_target(target)?;
        let _slot = self.accepting(target)?;
        self.take_mirror(target)?;
        if !object_name(commit) {
            return Err(refuse("wrong_commit", "the commit is not named in full"));
        }
        let mirror_rel = self.mirror_rel(target)?;
        let no_copy = || refuse("no_copy", "nothing was prepared for this task");
        if !self.root.exists(&mirror_rel) {
            return Err(no_copy());
        }
        let mirror = self.abs(&mirror_rel)?;
        let base_head = self
            .commit_of(&mirror, &format!("refs/heads/{}", target.base))?
            .ok_or_else(no_copy)?;
        let branch_ref = format!("refs/heads/{}", target.branch());
        // A kept bundle is judged by the head read here, once, and the branch is moved from that very head.
        let tip = match way {
            Way::Work | Way::Aside => None,
            Way::Kept => self.commit_of(&mirror, &branch_ref)?,
        };
        let judged = match &tip {
            Some(tip) => Some(self.work_head(target, &mirror, tip.clone())?),
            None => None,
        };
        let checking = match way {
            Way::Work | Way::Aside => Checking::Accept(commit),
            Way::Kept => Checking::Kept {
                commit,
                head: judged.as_deref(),
            },
        };
        let quarantine_rel = self.under(&[QUARANTINE, &target.task_id])?;
        self.clear(&quarantine_rel)?;
        let taken = self.take_bundle(
            target,
            &mirror_rel,
            &quarantine_rel,
            bundle,
            checking,
            &base_head,
        );
        let _ = self.root.remove_dir_all(&quarantine_rel);
        let (passed, merged) = taken?;
        // A bundle may bring the base forward and leave the branch as it is.
        let advance = |merged: Option<String>| match merged {
            Some(merged) => {
                // Another folded meanwhile: the branch is taken, the base is not, and the agent is told to
                // merge again, as git says it of any push.
                if !self.is_ancestor(&mirror, &base_head, &merged)? {
                    return Err(refuse("base_moved", "the base moved on meanwhile"));
                }
                let base = format!("refs/heads/{}", target.base);
                self.must(&mirror, &["update-ref", &base, &merged, &base_head])
                    .map(drop)
            }
            None => Ok(()),
        };
        // What would otherwise be lost stays under a branch of its own, `left-<name>-<commit>`.
        let put_aside = |name: &str, commit: &str| {
            let short = commit.get(..8).unwrap_or(commit);
            let aside = format!("refs/heads/left-{name}-{short}");
            self.must(&mirror, &["update-ref", &aside, commit])
                .map(drop)
        };
        if way == Way::Aside {
            put_aside(&target.branch(), commit)?;
            // What the computer merged into the base and the ship has not goes with it.
            if let Some(merged) = merged {
                put_aside(&target.base, &merged)?;
            }
            return Ok(true);
        }
        if passed == Passed::InBranch {
            advance(merged)?;
            return Ok(false);
        }
        let before = match way {
            Way::Work | Way::Aside => self.commit_of(&mirror, &branch_ref)?,
            Way::Kept => tip,
        }
        .unwrap_or_default();
        // Work is replaced, as a copy that was behind replaces it: what the repository has not is put aside.
        if way == Way::Work
            && !before.is_empty()
            && !self.is_ancestor(
                &mirror,
                &self.work_head(target, &mirror, before.clone())?,
                commit,
            )?
            && !self.on_remote(target, &mirror, &before)?
        {
            put_aside(&target.branch(), &before)?;
        }
        #[cfg(test)]
        kept::seam("before_branch_move");
        if let Err(failed) = self.must(&mirror, &["update-ref", &branch_ref, commit, &before]) {
            // Git says of a head that is not the old one no more than of any failure: the head is looked at.
            let moved = way == Way::Kept
                && self.commit_of(&mirror, &branch_ref)?.unwrap_or_default() != before;
            return Err(if moved {
                refuse("branch_moved", "the task's branch moved meanwhile")
            } else {
                failed
            });
        }
        advance(merged)?;
        Ok(true)
    }

    /// What a bundle of the ship's own repository has for the base: its `refs/heads/<base>`, when `base_head`
    /// does not hold it already and its history is whole. Asked in the quarantine.
    fn merged_base(
        &self,
        target: &Target,
        quarantine: &Path,
        base_head: &str,
    ) -> Result<Option<String>, Refusal> {
        if !target.is_own() {
            return Ok(None);
        }
        let file = quarantine.join("incoming.bundle");
        let file = file.to_string_lossy();
        let base_ref = format!("refs/heads/{}", target.base);
        let heads = self.bundle_heads(quarantine, &file, &base_ref)?;
        let Some(named) = heads.into_iter().find(|oid| object_name(oid)) else {
            return Ok(None);
        };
        let held = ["merge-base", "--is-ancestor", &named, base_head];
        let whole = [
            "rev-list",
            "--objects",
            "--quiet",
            &named,
            "--not",
            base_head,
        ];
        let news = !self.own(quarantine, &held)?.ok() && self.own(quarantine, &whole)?.ok();
        Ok(news.then_some(named))
    }

    /// A5 (F65): the one hand-in of `target` at a time; another meanwhile is `busy`. Two would share
    /// (and clear) one quarantine.
    pub(in super::super) fn accepting(&self, target: &Target) -> Result<AcceptSlot, Refusal> {
        let key = self.abs(&self.under(&[QUARANTINE, target.task_id.as_str()])?)?;
        let mut held = ACCEPTING.lock().unwrap_or_else(|p| p.into_inner());
        if !held.insert(key.clone()) {
            return Err(refuse("busy", "the task's work is being handed in already"));
        }
        Ok(AcceptSlot(key))
    }

    /// The task's outbox, lent to the executor's work turn for its bundle (made if missing): a folder of
    /// its own, not the clone, so the clone holds nothing of the hand-in.
    pub(in super::super) fn lend_outbox(&self, task_id: &str) -> Result<Lent, &'static str> {
        let rel = self.under(&[OUTBOX, task_id]).map_err(|_| "unsafe_path")?;
        self.root
            .create_dir_all(&rel, 0o700)
            .map_err(|_| "storage")?;
        self.root.lend(&rel).map_err(|_| "unsafe_path")
    }

    /// F91, a computer of the fleet: a folder of a task whose ship is elsewhere, `received/<task>/<part>`
    /// (`copy`: the task's copy there; `mail`: the ship's package and the work's bundle), made if missing
    /// and lent. No record of the task is kept: the folder is all there is.
    pub(in super::super) fn lend_received(
        &self,
        task_id: &str,
        part: &str,
    ) -> Result<Lent, &'static str> {
        let rel = self
            .under(&[RECEIVED, task_id, part])
            .map_err(|_| "unsafe_path")?;
        self.root
            .create_dir_all(&rel, 0o700)
            .map_err(|_| "storage")?;
        self.root.lend(&rel).map_err(|_| "unsafe_path")
    }

    /// The tasks whose folders stand here.
    pub(in super::super) fn received_tasks(&self) -> Result<Vec<String>, Refusal> {
        let rel = self.under(&[RECEIVED])?;
        if !self.root.exists(&rel) {
            return Ok(Vec::new());
        }
        let entries = self
            .root
            .list(&rel)
            .map_err(|_| refuse("storage", "the folder cannot be read"))?;
        Ok(entries
            .iter()
            .filter_map(|entry| entry.name.to_str().map(str::to_owned))
            .collect())
    }

    /// The received task's folders go.
    pub(in super::super) fn drop_received(&self, task_id: &str) -> Result<(), Refusal> {
        let rel = self.under(&[RECEIVED, task_id])?;
        if self.root.exists(&rel) {
            self.root
                .remove_dir_all(&rel)
                .map_err(|_| refuse("storage", "the folder cannot be removed"))?;
        }
        Ok(())
    }

    /// Everything in the folder of copies goes; the folder stays.
    pub(in super::super) fn forget(&self) -> Result<(), Refusal> {
        self.root
            .empty()
            .map_err(|_| refuse("storage", "the copies cannot be removed"))
    }

    /// The task's outbox as the server reads it; none is `no_bundle`.
    pub(in super::super) fn outbox(&self, task_id: &str) -> Result<Dir, Refusal> {
        let rel = self.under(&[OUTBOX, task_id])?;
        self.root
            .sub(&rel)
            .map_err(|_| refuse("no_bundle", "the lane handed in no bundle"))
    }

    /// Decision B: `accept` of the bundle `task-<id>.bundle` in the lane's outbox (a grant of its own, not
    /// the clone), opened without following a link: none is `no_bundle`, anything but a plain file
    /// `unsafe_path`.
    pub(in super::super) fn accept_from(
        &self,
        outbox: &Dir,
        target: &Target,
        commit: &str,
    ) -> Result<String, Refusal> {
        let file = self.open_bundle(outbox, target)?;
        self.accept(target, file, commit)
    }

    /// `accept_kept` (D): the kept bundle `task-<id>.bundle` of `kept`, opened as `accept_from` opens one and
    /// taken only forward: the branch goes to `commit` when `commit` continues its head (`true`), stays when
    /// the head is `commit` or holds it (`false`), and is otherwise `branch_moved`, also when it moves while
    /// the bundle is looked at. The bundle is looked into in every case.
    pub(in super::super) fn accept_kept_from(
        &self,
        kept: &Dir,
        target: &Target,
        commit: &str,
    ) -> Result<bool, Refusal> {
        let file = self.open_bundle(kept, target)?;
        self.take(target, file, commit, Way::Kept)
    }

    /// The bundle `task-<id>.bundle` of the folder `outbox`, opened without following a link: none is
    /// `no_bundle`, anything but a plain file `unsafe_path`.
    fn open_bundle(&self, outbox: &Dir, target: &Target) -> Result<impl Read + use<>, Refusal> {
        if !safe_name(&target.task_id) {
            return Err(refuse("unsafe_path", "an id cannot be used as a file name"));
        }
        let name = format!("{}.bundle", target.branch());
        let not_plain = || {
            refuse(
                "unsafe_path",
                "the bundle is not a plain file of the outbox",
            )
        };
        match outbox.stat(&name) {
            Ok(stat) if stat.is_file() => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Err(refuse("no_bundle", "the lane handed in no bundle"));
            }
            _ => return Err(not_plain()),
        }
        let file = outbox.open_read(&name).map_err(|_| not_plain())?;
        if !file.metadata().is_ok_and(|m| m.is_file()) {
            return Err(not_plain());
        }
        Ok(file)
    }

    /// Check B (F91 decision B; F66 D: keep runs it too, KB1), the one check of a bundle before anything of
    /// it is used: copied (at most 256 MiB) into the quarantine `quarantine_rel`, a bare repository of the
    /// server's own whose only link to the mirror is reading its objects (`objects/info/alternates`), and
    /// unbundled there (every prerequisite must be in the mirror); one value of the task's branch (A1), the
    /// commit named when there is one (`wrong_commit`); no loose objects; every pack as a push with
    /// `transfer.fsckObjects` checks it (`index-pack --strict`); its head a commit whose history is whole
    /// down to the commit it shares with the base (none: `not_on_base`). Anything else is
    /// `invalid_bundle`. The checked copy stays in the quarantine (`incoming.bundle`) for the caller.
    pub(super) fn checked_bundle(
        &self,
        target: &Target,
        mirror_rel: &Path,
        quarantine_rel: &Path,
        bundle: impl Read,
        checking: Checking,
        base_head: &str,
    ) -> Result<Passed, Refusal> {
        let commit = match checking {
            Checking::Accept(commit) | Checking::Kept { commit, .. } => Some(commit),
            Checking::Keep => None,
        };
        let invalid = |why: &str| refuse("invalid_bundle", why.to_owned());
        let parent_rel = quarantine_rel.parent().expect("a quarantine has a parent");
        self.make_dir(parent_rel, "the quarantine cannot be created")?;
        self.must(
            &self.abs(parent_rel)?,
            &["init", "--bare", "-q", "--template=", &target.task_id],
        )?;
        let quarantine = self.abs(quarantine_rel)?;
        let objects = self.abs(&mirror_rel.join("objects"))?;
        let objects = objects
            .to_str()
            .ok_or_else(|| refuse("unsafe_path", "the mirror's name is not text"))?;
        self.root
            .write(
                quarantine_rel.join("objects/info/alternates"),
                format!("{objects}\n").as_bytes(),
                0o600,
            )
            .map_err(|_| refuse("storage", "the quarantine cannot be written"))?;

        let file_rel = quarantine_rel.join("incoming.bundle");
        let mut size = 0;
        self.root
            .write_with(&file_rel, 0o600, |file| {
                size = io::copy(&mut bundle.take(MAX_BUNDLE + 1), file)?;
                Ok(())
            })
            .map_err(|_| invalid("the bundle cannot be read"))?;
        if size > MAX_BUNDLE {
            return Err(invalid("the bundle is too large"));
        }
        let file = self.abs(&file_rel)?.to_string_lossy().into_owned();
        let unbundled = self.own(&quarantine, &["bundle", "unbundle", &file])?;
        if !unbundled.ok() {
            return Err(invalid(&first_line(&unbundled.err)));
        }
        let branch_ref = format!("refs/heads/{}", target.branch());
        let named = self.bundle_heads(&quarantine, &file, &branch_ref)?;
        // A1 (F65): one value of the task's branch, or no bundle of one commit.
        let named = match named.as_slice() {
            [] => return Err(invalid("the bundle holds no branch of this task")),
            [one] => one.clone(),
            _ => return Err(invalid("the bundle names the task's branch more than once")),
        };
        if commit.is_some_and(|commit| named != commit) {
            return Err(refuse(
                "wrong_commit",
                "the task's branch in the bundle is not the commit named",
            ));
        }
        // Every object as a push with `transfer.fsckObjects` checks it, in every pack the bundle brought;
        // nothing else may have been written.
        for entry in self
            .root
            .list(quarantine_rel.join("objects"))
            .map_err(|_| refuse("storage", "the quarantine cannot be read"))?
        {
            if entry.name != "info" && entry.name != "pack" {
                return Err(invalid("the bundle wrote loose objects"));
            }
        }
        let check_rel = quarantine_rel.join("check.idx");
        let check = self.abs(&check_rel)?.to_string_lossy().into_owned();
        for pack in self.packs(&quarantine_rel.join("objects/pack"), ".pack")? {
            let pack = self
                .abs(&quarantine_rel.join("objects/pack").join(&pack))?
                .to_string_lossy()
                .into_owned();
            let checked = self.own(
                &quarantine,
                &["index-pack", "--strict", "-o", &check, &pack],
            )?;
            let _ = self.root.remove_file(&check_rel);
            if !checked.ok() {
                return Err(invalid(&first_line(&checked.err)));
            }
        }
        let kind = self.own(&quarantine, &["cat-file", "-t", &named])?;
        if !kind.ok() || kind.line() != "commit" {
            return Err(invalid("the task's branch in the bundle is no commit"));
        }
        // Before the base: what the branch holds already is not asked where the base is now. A commit whose
        // history cannot be walked is no answer (Git's code 128) and the bundle's fault.
        if let Checking::Kept {
            head: Some(head), ..
        } = checking
        {
            let holds = |older: &str, newer: &str| -> Result<bool, Refusal> {
                let asked =
                    self.own(&quarantine, &["merge-base", "--is-ancestor", older, newer])?;
                match asked.code {
                    Some(0) => Ok(true),
                    Some(1) => Ok(false),
                    _ => Err(invalid("the history of the commit is not whole")),
                }
            };
            if holds(&named, head)? {
                return Ok(Passed::InBranch);
            }
            if !holds(head, &named)? {
                return Err(refuse(
                    "branch_moved",
                    "the task's branch has work that the commit does not continue",
                ));
            }
        }
        // The base the work is checked from, the same for every way in: the commit it shares with the base,
        // which moves on with every task merged meanwhile; none is no work of the task.
        let shared = self.own(&quarantine, &["merge-base", base_head, &named])?;
        let from = match shared.code {
            Some(0) if object_name(&shared.line()) => shared.line(),
            Some(0 | 1) => {
                return Err(refuse(
                    "not_on_base",
                    format!("the task's work does not start from {}", target.base),
                ));
            }
            _ => return Err(refuse("git", first_line(&shared.err))),
        };
        let whole = self.own(
            &quarantine,
            &["rev-list", "--objects", "--quiet", &named, "--not", &from],
        )?;
        if !whole.ok() {
            return Err(invalid("the history of the commit is not whole"));
        }
        Ok(Passed::Work)
    }

    /// Every value a bundle gives the ref `name`.
    fn bundle_heads(
        &self,
        repository: &Path,
        file: &str,
        name: &str,
    ) -> Result<Vec<String>, Refusal> {
        let heads = self.own(repository, &["bundle", "list-heads", file, name])?;
        Ok(heads
            .out
            .lines()
            .filter_map(|line| line.split_once(' '))
            .filter(|(_, named)| *named == name)
            .map(|(oid, _)| oid.to_owned())
            .collect())
    }

    /// The quarantine of `accept`: a bare repository of the server's own whose only link to the mirror is
    /// reading its objects (`objects/info/alternates`). The bundle is checked there (check B,
    /// [`Place::checked_bundle`]), and only the objects the commit needs and the mirror lacks are packed
    /// and moved into the mirror. Nothing moves of a bundle that is [`Passed::InBranch`].
    fn take_bundle(
        &self,
        target: &Target,
        mirror_rel: &Path,
        quarantine_rel: &Path,
        bundle: impl Read,
        checking: Checking,
        base_head: &str,
    ) -> Result<(Passed, Option<String>), Refusal> {
        let invalid = |why: &str| refuse("invalid_bundle", why.to_owned());
        let checked = self.checked_bundle(
            target,
            mirror_rel,
            quarantine_rel,
            bundle,
            checking,
            base_head,
        )?;
        let (Checking::Accept(commit) | Checking::Kept { commit, .. }) = checking else {
            return Err(refuse("storage", "no commit is named to be taken"));
        };
        if checked == Passed::InBranch && !target.is_own() {
            return Ok((checked, None));
        }
        let quarantine = self.abs(quarantine_rel)?;
        let branch_ref = format!("refs/heads/{}", target.branch());
        // Only what the commit needs and the mirror lacks: the quarantine's one ref is the task's branch,
        // and repacking it locally drops the rest of the bundle (other branches, tags).
        self.own_must(&quarantine, &["update-ref", &branch_ref, commit, ""])?;
        let merged = self.merged_base(target, &quarantine, base_head)?;
        if let Some(merged) = &merged {
            // A ref of its own, so that the repacking keeps what only the base holds.
            let base_ref = format!("refs/heads/{}", target.base);
            self.own_must(&quarantine, &["update-ref", &base_ref, merged, ""])?;
        }
        self.own_must(
            &quarantine,
            &[
                "-c",
                "repack.writeBitmaps=false",
                "repack",
                "-a",
                "-d",
                "-l",
                "-q",
            ],
        )?;
        let from = quarantine_rel.join("objects/pack");
        let to = mirror_rel.join("objects/pack");
        // A2: only packs, their reverse indexes and indexes move; anything else refuses the hand-in.
        // A4 (left, F65): without a boundary a process of the server's own user could put a pack here
        // between the repack and the move; it could write the mirror as well, and under the boundary the
        // quarantine is out of its reach (only the clone and the outbox are lent).
        let all = self
            .root
            .list(&from)
            .map_err(|_| refuse("storage", "a pack folder cannot be read"))?;
        if all
            .iter()
            .any(|entry| entry.kind != Kind::File || !entry.name.to_str().is_some_and(movable_pack))
        {
            return Err(invalid("the quarantine holds files that are not packs"));
        }
        // The pack first, its index last: Git never finds an index without its pack.
        let mut names = self.packs(&from, ".pack")?;
        names.extend(self.packs(&from, ".rev")?);
        names.extend(self.packs(&from, ".idx")?);
        for name in names {
            self.root
                .rename(from.join(&name), to.join(&name))
                .map_err(|_| refuse("storage", "the taken objects cannot be put in the mirror"))?;
        }
        Ok((checked, merged))
    }

    /// The `pack-*` files of a pack folder ending in `ending`, by name.
    fn packs(&self, rel: &Path, ending: &str) -> Result<Vec<String>, Refusal> {
        let mut names: Vec<String> = self
            .root
            .list(rel)
            .map_err(|_| refuse("storage", "a pack folder cannot be read"))?
            .into_iter()
            .filter(|entry| entry.kind == Kind::File)
            .filter_map(|entry| entry.name.into_string().ok())
            .filter(|name| name.starts_with("pack-") && name.ends_with(ending))
            .collect();
        names.sort();
        Ok(names)
    }
}

/// A commit named in full: 40 (SHA-1) or 64 (SHA-256) lowercase hex digits.
pub(in super::super) fn object_name(name: &str) -> bool {
    matches!(name.len(), 40 | 64)
        && name
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
