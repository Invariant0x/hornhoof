//! Decision B: the agent's own clone of a task's branch, made apart from the copy's place and moved into
//! it whole; from then on the server runs no Git in it.

use super::*;

/// Where a new clone is made before it is moved into the copy's place. Never lent.
const MAKING: &str = "making";

impl Place {
    /// The fetch and the copy in one, as the tests use it: the routes fetch before their step.
    #[cfg(test)]
    pub(in super::super) fn prepare(&self, target: &Target) -> Result<(PathBuf, String), Refusal> {
        self.fetch(target)?;
        self.place_copy(target)
    }

    /// The task's copy on branch `task-<id>` from the base: a clone of its own (decision B). Preparing again
    /// keeps the clone and its work and runs no Git in it. A copy made by an earlier version (a worktree
    /// of the mirror) is not prepared again: `copy_outdated`, until the owner removes it.
    pub(in super::super) fn place_copy(
        &self,
        target: &Target,
    ) -> Result<(PathBuf, String), Refusal> {
        let mirror = self.refresh(target)?;
        let copy = self.copy(&target.task_id)?;
        let base_ref = format!("refs/heads/{}", target.base);
        let base_head = self.must(&mirror, &["rev-parse", &base_ref])?;
        match self.copy_kind(target)? {
            CopyKind::Clone => return Ok((copy, base_head)),
            CopyKind::Worktree => {
                // Its `.git` must still be the server's (else unsafe_path, F65 G1).
                self.copy_git(target)?;
                return Err(refuse(
                    "copy_outdated",
                    "the task's copy was made by an earlier version; remove it and prepare again",
                ));
            }
            CopyKind::None => {}
        }
        let branch_ref = format!("refs/heads/{}", target.branch());
        let head = match self.commit_of(&mirror, &branch_ref)? {
            Some(tip) => self.work_head(target, &mirror, tip)?,
            None => {
                self.must(&mirror, &["update-ref", &branch_ref, &base_head, ""])?;
                base_head.clone()
            }
        };
        let making_rel = self.under(&[MAKING, &target.task_id])?;
        self.clear(&making_rel)?;
        let made = self.make_clone(target, &mirror, &making_rel, &head);
        let placed = made.and_then(|()| {
            self.make_dir(Path::new("copies"), "the copies folder cannot be created")?;
            self.root
                .rename(&making_rel, self.copy_rel(&target.task_id)?)
                .map_err(|_| refuse("storage", "the copy cannot be put in its place"))
        });
        if placed.is_err() {
            let _ = self.root.remove_dir_all(&making_rel);
        }
        placed?;
        Ok((copy, base_head))
    }

    /// A clone of the task's branch at `head`, made in `making_rel` (not the copy's place, so nothing can
    /// lend it half made): a repository of its own (`init` without templates: no hooks), the branch's
    /// history from a bundle the mirror writes, its files checked out, no alternates. `origin` is the
    /// repository's own address.
    fn make_clone(
        &self,
        target: &Target,
        mirror: &Path,
        making_rel: &Path,
        head: &str,
    ) -> Result<(), Refusal> {
        let branch = target.branch();
        let branch_ref = format!("refs/heads/{branch}");
        let parent_rel = making_rel.parent().expect("a making folder has a parent");
        self.make_dir(parent_rel, "the folder for a new copy cannot be created")?;
        self.must(
            &self.abs(parent_rel)?,
            &["init", "-q", "--template=", "-b", &branch, &target.task_id],
        )?;
        let git_dir = self.abs(&making_rel.join(".git"))?;
        let work_tree = self.abs(making_rel)?;
        let bundle_rel = making_rel.join(".git").join("incoming.bundle");
        let bundle = self.abs(&bundle_rel)?;
        let bundle_name = bundle.to_string_lossy().into_owned();
        // The base goes beside the task's branch: the agent has no remote to take it from when the task's
        // work has to be merged with it.
        let base_ref = format!("refs/heads/{}", target.base);
        let base_head = self.must(mirror, &["rev-parse", &base_ref])?;
        self.must(
            mirror,
            &[
                "bundle",
                "create",
                "-q",
                &bundle_name,
                &branch_ref,
                &base_ref,
            ],
        )?;
        self.own_must(&git_dir, &["bundle", "unbundle", &bundle_name])?;
        let _ = self.root.remove_file(&bundle_rel);
        // The agent fetches and pushes by itself: origin is the repository's real address, for the ship's own
        // repository the mirror itself.
        let own = mirror.to_string_lossy();
        let origin = if target.is_own() { &*own } else { &target.url };
        self.own_must(&git_dir, &["remote", "add", "origin", origin])?;
        let update = ["update-ref", branch_ref.as_str(), head, ""];
        self.signing(&update, |args| self.own_must(&git_dir, args))?;
        let update = ["update-ref", base_ref.as_str(), &base_head];
        self.signing(&update, |args| self.own_must(&git_dir, args))?;
        let checked_out = self
            .signing(&["reset", "-q", "--hard"], |args| {
                git_copy(&git_dir, &git_dir, &work_tree, self.transports, args)
            })
            .map_err(|m| refuse("git", m))?;
        if !checked_out.ok() {
            return Err(refuse("git", first_line(&checked_out.err)));
        }
        Ok(())
    }

    /// Git on a repository of the server's own that is no mirror and no lent copy: a clone being made, or
    /// a quarantine. Named as the git dir; its config is the one `init` wrote.
    pub(super) fn own(&self, git_dir: &Path, args: &[&str]) -> Result<Run, Refusal> {
        git_mirror(git_dir, self.transports, Reach::Local, args).map_err(|m| refuse("git", m))
    }

    pub(super) fn own_must(&self, git_dir: &Path, args: &[&str]) -> Result<String, Refusal> {
        let run = self.own(git_dir, args)?;
        if run.ok() {
            Ok(run.line())
        } else {
            Err(refuse("git", first_line(&run.err)))
        }
    }

    /// Removes what an earlier step left at `rel` (a clone half made, a quarantine).
    pub(super) fn clear(&self, rel: &Path) -> Result<(), Refusal> {
        match self.root.stat(rel) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            _ => self.root.remove_dir_all(rel).map_err(|_| {
                refuse(
                    "storage",
                    "a folder left by an earlier step cannot be removed",
                )
            }),
        }
    }
}
