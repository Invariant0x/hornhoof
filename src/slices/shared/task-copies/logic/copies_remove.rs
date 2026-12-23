//! Removing a task's copy: never while something of the task would be lost (feature.json: a copy with
//! uncommitted, unintegrated or unrecoverable work is not removed).

use super::*;

impl Place {
    /// [`Place::remove_as`] as the owner removes a copy (the tests call the place without a record).
    #[cfg(test)]
    pub(in super::super) fn remove(&self, target: &Target) -> Result<Removed, Refusal> {
        self.remove_between(target, |_| {})
    }

    /// [`Place::remove`], with `between` run on the clone moved aside between the two passes of its proof
    /// (the tests' hook for a write made meanwhile).
    #[cfg(test)]
    pub(in super::super) fn remove_between(
        &self,
        target: &Target,
        between: impl FnOnce(&Path),
    ) -> Result<Removed, Refusal> {
        self.remove_as(target, Remover::Owner, between)
    }

    /// Removes the task's copy and branch, unless something would be lost: commits of the task taken but
    /// not integrated into the base, or anything in the agent's clone the mirror does not hold (proven
    /// by reading it as data, `proof`). A copy made by an earlier version is never removed by the server
    /// (`copy_outdated`): the owner moves its work over and removes it by hand. Other copies and the
    /// mirror are untouched. The task's slot marks go with the copy unless a live process holds one
    /// (`drop_incoming`); its kept bundles stay.
    /// `remover` says who removes (for room more must be proven); `between` is run on the clone moved aside
    /// between the two passes of its proof.
    pub(in super::super) fn remove_as(
        &self,
        target: &Target,
        remover: Remover,
        between: impl FnOnce(&Path),
    ) -> Result<Removed, Refusal> {
        let kind = self.copy_kind(target)?;
        if kind == CopyKind::Worktree {
            // Its `.git` is still the line the server wrote, or it is not looked at at all (F65 G1).
            self.copy_git(target)?;
            return Err(refuse(
                "copy_outdated",
                "the copy was made by an earlier version (a worktree of the mirror); the server does not \
                 remove it: move its work over and remove the folder by hand",
            ));
        }
        let status = self.status(target)?;
        let mirror_rel = self.mirror_rel(target)?;
        let mirror = self.abs(&mirror_rel)?;
        let unmerged = !status.head.is_empty()
            && !status.base_head.is_empty()
            && !self.is_ancestor(&mirror, &status.head, &status.base_head)?;
        // For room, work the repository holds under the task's own branch is safe there: its copy may go
        // before the merge, and the mirror keeps the branch the copy is taken from again.
        let waits = remover == Remover::Renew
            || remover == Remover::Room
                && unmerged
                && self.on_remote(&mirror, &target.branch(), &status.head)?;
        if unmerged && !waits {
            return Err(refuse(
                "copy_has_work",
                "the task has commits that are not integrated into the base",
            ));
        }
        if remover == Remover::Room && !waits {
            self.require_in_repository(target, &mirror, &status.head)?;
        }
        let mut removed = Removed::default();
        match kind {
            CopyKind::Clone if status.head.is_empty() => {
                return Err(refuse(
                    "copy_unverifiable",
                    "the task's branch is gone from the mirror: nothing to prove the clone against",
                ));
            }
            CopyKind::Clone => {
                removed.bytes = self.bytes_of(&self.copy_rel(&target.task_id)?);
                removed.skipped =
                    self.remove_clone(target, &mirror_rel, &status.head, remover, between)?;
            }
            CopyKind::Worktree => {}
            CopyKind::None => {
                if self.is_file(&mirror_rel.join("HEAD"))
                    && self
                        .root
                        .exists(mirror_rel.join("worktrees").join(&target.task_id))
                {
                    let _ = self.run(&mirror, Reach::Local, &["worktree", "prune"]);
                }
            }
        }
        if !status.head.is_empty() && !waits {
            let branch_ref = format!("refs/heads/{}", target.branch());
            self.must(&mirror, &["update-ref", "-d", &branch_ref, &status.head])?;
        }
        self.drop_incoming(&target.task_id);
        self.drop_exports(&target.task_id);
        Ok(removed)
    }

    /// For room the record's marks are not taken: the mirror's own record of the repository must hold the
    /// task's `head` (a task opened again keeps the earlier send's mark; a merge may be in no record), else
    /// `copy_has_work`. A branch that is gone is left to the proof of the clone.
    fn require_in_repository(
        &self,
        target: &Target,
        mirror: &Path,
        head: &str,
    ) -> Result<(), Refusal> {
        if head.is_empty() {
            return Ok(());
        }
        let tracking = format!("refs/remotes/origin/{}", target.base);
        if let Some(origin) = self.commit_of(mirror, &tracking)?
            && self.is_ancestor(mirror, head, &origin)?
        {
            return Ok(());
        }
        Err(refuse(
            "copy_has_work",
            "the task's work is not in the repository",
        ))
    }

    /// The bytes of every file under the folder `rel`, no link followed; what cannot be listed or looked at
    /// counts nothing.
    fn bytes_of(&self, rel: &Path) -> u64 {
        let Ok(folder) = self.root.sub(rel) else {
            return 0;
        };
        let (mut bytes, mut folders) = (0u64, vec![PathBuf::new()]);
        while let Some(dir) = folders.pop() {
            for entry in folder.list(&dir).unwrap_or_default() {
                let name = dir.join(&entry.name);
                if entry.kind == Kind::Dir {
                    folders.push(name);
                } else if let Ok(stat) = folder.stat(&name) {
                    bytes = bytes.saturating_add(stat.len);
                }
            }
        }
        bytes
    }

    /// Keeps the clone at `clone` from the pass for room when a folder of its build output that is not made
    /// again holds a file the commit lacks: `copy_has_work`, naming the folders.
    fn hold_output(
        &self,
        clone: &Path,
        remover: Remover,
        skipped: &[Skipped],
    ) -> Result<(), Refusal> {
        if remover == Remover::Owner {
            return Ok(());
        }
        let held: Vec<String> = skipped
            .iter()
            .filter(|s| s.files > 0 && !self.made_again(clone, &s.dir))
            .map(|s| s.dir.clone())
            .collect();
        if held.is_empty() {
            return Ok(());
        }
        Err(Refusal {
            code: "copy_has_work",
            message: "the clone holds files in folders that are not made again by themselves"
                .into(),
            files: held,
            reason: None,
        })
    }

    /// Whether the folder `dir` at the top of the clone is made again: one of `MADE_AGAIN`, or `target` holding
    /// a plain file `CACHEDIR.TAG` that begins as a cache's does.
    fn made_again(&self, clone: &Path, dir: &str) -> bool {
        if dir != "target" {
            return MADE_AGAIN.contains(&dir);
        }
        let tag = clone.join(dir).join("CACHEDIR.TAG");
        let mut head = [0u8; CACHE_TAG.len()];
        self.root.stat(&tag).is_ok_and(|stat| stat.is_file())
            && self
                .root
                .open_read(&tag)
                .and_then(|mut file| file.read_exact(&mut head))
                .is_ok()
            && &head == CACHE_TAG
    }

    /// The agent's clone moved aside to `removing/<task>` (one rename inside the root), proven to hold
    /// nothing beyond `commit` twice, the second pass finding every file as the first did, then removed as
    /// a folder. Anything else puts it back in its place, and says why. Its build output let go is named
    /// in the answer and the log (R4). Left: a process of the same user holding the clone open may still
    /// write after the second pass (no boundary yet). Only the turns of this start of the server are known to be
    /// over before (`turn_running`); a lane an earlier start left running is not.
    fn remove_clone(
        &self,
        target: &Target,
        mirror_rel: &Path,
        commit: &str,
        remover: Remover,
        between: impl FnOnce(&Path),
    ) -> Result<Vec<Skipped>, Refusal> {
        let copy_rel = self.copy_rel(&target.task_id)?;
        let aside_rel = self.under(&["removing", target.task_id.as_str()])?;
        self.make_dir(
            Path::new("removing"),
            "the folder for removals cannot be made",
        )?;
        if self.root.stat(&aside_rel).is_ok() {
            return Err(refuse(
                "storage",
                format!(
                    "an earlier removal of this task was left half done in removing/{}: look at it by hand",
                    target.task_id
                ),
            ));
        }
        self.root
            .rename(&copy_rel, &aside_rel)
            .map_err(|_| refuse("storage", "the copy cannot be moved aside to be looked at"))?;
        let branch = target.branch();
        let proven = self
            .prove(&aside_rel, mirror_rel, &branch, commit, remover)
            .and_then(super::proof::Proof::clean)
            .and_then(|first| {
                between(&self.abs(&aside_rel)?);
                let second = self
                    .prove(&aside_rel, mirror_rel, &branch, commit, remover)
                    .and_then(super::proof::Proof::clean)?;
                if !first.same_as(&second) {
                    return Err(refuse(
                        "copy_has_work",
                        "the clone changed while it was looked at",
                    ));
                }
                self.hold_output(&aside_rel, remover, &second.skipped)?;
                Ok(second)
            });
        let proof = match proven {
            Ok(proof) => proof,
            Err(refusal) => {
                if self.root.rename(&aside_rel, &copy_rel).is_err() {
                    return Err(refuse(
                        "storage",
                        format!(
                            "{}; the clone could not be put back and stays in removing/{}",
                            refusal.message, target.task_id
                        ),
                    ));
                }
                return Err(refusal);
            }
        };
        self.root
            .remove_dir_all(&aside_rel)
            .map_err(|_| refuse("storage", "the copy cannot be removed"))?;
        if !proof.skipped.is_empty() {
            let named: Vec<String> = proof
                .skipped
                .iter()
                .map(|s| format!("{}/ ({} files, {} bytes)", s.dir, s.files, s.bytes))
                .collect();
            eprintln!(
                "task-copies: the clone of task {} was removed with its build output {}",
                target.task_id,
                named.join(", ")
            );
        }
        Ok(proof.skipped)
    }
}
