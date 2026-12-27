//! An address named after the ship worked in its own repository: the own mirror becomes the mirror of that
//! address, and everything it holds is pushed there, never forced.

use super::*;
/// Lies in an adopted mirror until the repository has its base.
const PENDING: &str = "to-push";
/// The config a bare repository starts with.
const PLAIN_CONFIG: &[u8] =
    b"[core]\n\trepositoryformatversion = 0\n\tfilemode = true\n\tbare = true\n\tlogallrefupdates = true\n";

impl Place {
    /// The own mirror becomes the mirror of the address `target` names, or, where that address has one
    /// already, gives it everything it holds; the address has it all from [`Place::publish`] on. In a step.
    /// Nothing left to take is not an error.
    pub(in super::super) fn adopt(&self, own: &Target, target: &Target) -> Result<(), Refusal> {
        let own_rel = self.mirror_rel(own)?;
        let new_rel = self.mirror_rel(target)?;
        if self.root.exists(&own_rel) {
            if self.root.exists(&new_rel) {
                self.move_into(own, target)?;
            } else {
                self.mark_pending(&own_rel)?;
                // What the ship wrote into its own repository's config does not go to an address with its key.
                self.root
                    .write(own_rel.join("config"), PLAIN_CONFIG, 0o600)
                    .map_err(|_| refuse("storage", "the mirror's config cannot be written"))?;
                self.root
                    .rename(&own_rel, &new_rel)
                    .map_err(|_| refuse("storage", "the mirror cannot be put in its place"))?;
                self.forget_unsealed(&new_rel);
            }
        }
        if !self.pending(target) {
            return Ok(());
        }
        // A mirror just renamed has no address yet, after a stop half way too.
        let mirror = self.abs(&new_rel)?;
        if !self
            .own(&mirror, &["config", "--get", "remote.origin.url"])?
            .ok()
        {
            self.own_must(&mirror, &["remote", "add", "origin", &target.url])?;
        }
        self.take_mirror(target)?;
        let old = format!("refs/heads/{}", own.base);
        let base = format!("refs/heads/{}", target.base);
        if self.commit_of(&mirror, &base)?.is_none()
            && let Some(head) = self.commit_of(&mirror, &old)?
        {
            self.must(&mirror, &["update-ref", &base, &head])?;
            self.must(&mirror, &["symbolic-ref", "HEAD", &base])?;
            self.must(&mirror, &["update-ref", "-d", &old])?;
        }
        Ok(())
    }

    /// The own mirror's branches, and which commits on them are results, into the mirror the address already
    /// has: the base is joined with the one
    /// there, a task's branch takes its name, and one that would be lost under it stays as
    /// `<name>-was-<commit>`. The own mirror goes when all is moved.
    fn move_into(&self, own: &Target, target: &Target) -> Result<(), Refusal> {
        let own_rel = self.mirror_rel(own)?;
        let new_rel = self.mirror_rel(target)?;
        self.take_mirror(target)?;
        let mirror = self.abs(&new_rel)?;
        let bundle = self
            .abs(&own_rel.join("moving.bundle"))?
            .to_string_lossy()
            .into_owned();
        self.must(
            &self.abs(&own_rel)?,
            &[
                "bundle",
                "create",
                "-q",
                &bundle,
                "--branches",
                "--glob=refs/results/*",
            ],
        )?;
        self.mark_pending(&new_rel)?;
        let moved = self.run(&mirror, Reach::Local, &["bundle", "unbundle", &bundle])?;
        if !moved.ok() {
            return Err(refuse("git", first_line(&moved.err)));
        }
        // The base is joined when every branch is in its place: the join asks which of them stand on ours.
        let mut joined = None;
        for (commit, name) in moved.out.lines().filter_map(|line| line.split_once(' ')) {
            let is_base = name == format!("refs/heads/{}", own.base);
            let name = if is_base {
                format!("refs/heads/{}", target.base)
            } else {
                name.to_owned()
            };
            let old = self.commit_of(&mirror, &name)?;
            if let Some(old) = &old
                && !is_base
                && old != commit
            {
                if self.is_ancestor(&mirror, commit, old)? {
                    continue;
                }
                if !self.is_ancestor(&mirror, old, commit)? {
                    let kept = format!("{name}-was-{}", &old[..8]);
                    self.must(&mirror, &["update-ref", &kept, old])?;
                }
            }
            self.must(&mirror, &["update-ref", &name, commit])?;
            if is_base && let Some(old) = old {
                joined = Some((name, commit, old));
            }
        }
        if let Some((name, commit, old)) = joined {
            self.join_base(&mirror, &name, commit, &old)?;
        }
        self.root
            .remove_dir_all(&own_rel)
            .map_err(|_| refuse("storage", "the own repository cannot be removed"))?;
        self.forget_unsealed(&own_rel);
        Ok(())
    }

    fn mark_pending(&self, mirror_rel: &Path) -> Result<(), Refusal> {
        self.root
            .write(mirror_rel.join(PENDING), b"", 0o600)
            .map_err(|_| refuse("storage", "the mirror cannot be marked"))
    }

    /// The copy's `origin` is moved to the address of `to`, when it is the mirror of `own` or the repository
    /// that stood in for it inside the copy (an earlier version). Written in its `.git/config`, as a file:
    /// the server runs no Git in a clone.
    pub(in super::super) fn point_origin(&self, own: &Target, to: &Target) -> Result<(), Refusal> {
        if self.copy_kind(to)? != CopyKind::Clone {
            return Ok(());
        }
        let git = self.copy_rel(&to.task_id)?.join(".git");
        let failed = |_| refuse("storage", "the copy's origin cannot be written");
        let config = self.root.read(git.join("config")).map_err(failed)?;
        let config = String::from_utf8_lossy(&config);
        let address = if to.is_own() {
            self.mirror(to)?.to_string_lossy().into_owned()
        } else {
            to.url.clone()
        };
        let mirror = self.mirror(own)?.to_string_lossy().into_owned();
        let mut new = config.to_string();
        for old in [ORIGIN_REPOSITORY, &mirror] {
            new = new.replace(&format!("url = {old}\n"), &format!("url = {address}\n"));
        }
        if new != config {
            self.root
                .write(git.join("config"), new.as_bytes(), 0o600)
                .map_err(failed)?;
            // The repository that stood in for the address inside the copy is read by nobody now.
            let _ = self
                .root
                .remove_dir_all(self.copy_rel(&to.task_id)?.join(ORIGIN_REPOSITORY));
        }
        Ok(())
    }

    /// Whether the mirror of `target` still has to be pushed to its address.
    pub(in super::super) fn pending(&self, target: &Target) -> bool {
        self.mirror_rel(target)
            .is_ok_and(|rel| self.root.exists(rel.join(PENDING)))
    }

    /// Everything the adopted mirror holds goes to the address: the base (joined first with what the address
    /// already has; a base that cannot be joined or sent goes as `hornhoof-<base>`, and the address keeps its
    /// own), then every other branch: the tasks', and those the lines pushed. The network is asked outside a
    /// step. The mark stays until the repository has everything it will take. `true`: the base went as a
    /// branch of its own.
    pub(in super::super) fn publish(&self, target: &Target) -> Result<bool, Refusal> {
        match self.fetch(target) {
            Ok(()) => {}
            // An empty repository has no branch yet: everything is new to it.
            Err(r) if r.reason.as_deref() == Some("copy_branch") => {}
            Err(r) => return Err(r),
        }
        let mirror = self.mirror(target)?;
        let base = format!("refs/heads/{}", target.base);
        {
            let _step = self.step_lock()?;
            let theirs =
                self.commit_of(&mirror, &format!("refs/remotes/origin/{}", target.base))?;
            if let (Some(ours), Some(theirs)) = (self.commit_of(&mirror, &base)?, theirs) {
                self.join_base(&mirror, &base, &ours, &theirs)?;
            }
        }
        let spec = format!("{base}:{base}");
        let sent = self.remote(&mirror, target, &["push", "--porcelain", "origin", &spec])?;
        // Only a refusal of the base itself sends it aside. A failure on the way, or a push of somebody else's
        // since the fetch, is tried again.
        let apart = sent.out.contains("rejected]") && !sent.out.contains("(fetch first)");
        if !sent.ok() && !apart {
            return Err(refuse("git", first_line(&sent.err)));
        }
        if apart {
            let spec = format!("{base}:refs/heads/hornhoof-{}", target.base);
            let aside = self.remote(&mirror, target, &["push", "origin", &spec])?;
            if !aside.ok() {
                return Err(refuse("git", first_line(&aside.err)));
            }
        }
        let branches = self.run(
            &mirror,
            Reach::Local,
            &["for-each-ref", "--format=%(refname)", "refs/heads"],
        )?;
        let mut refused = None;
        for branch in branches.out.lines().filter(|branch| *branch != base) {
            let spec = format!("{branch}:{branch}");
            let sent = self.remote(&mirror, target, &["push", "--porcelain", "origin", &spec])?;
            // One the repository has another history of stays here; any other refusal is tried again.
            if !sent.ok() && !sent.out.contains("[rejected]") {
                refused.get_or_insert_with(|| refuse("git", first_line(&sent.err)));
            }
        }
        if let Some(refused) = refused {
            return Err(refused);
        }
        let _ = self
            .root
            .remove_file(self.mirror_rel(target)?.join(PENDING));
        Ok(apart)
    }

    /// The repository's base brought into ours: ours moves to it, or a merge of both is made (of unrelated
    /// histories too: the own repository started from an empty commit). On a conflict ours stays.
    fn join_base(
        &self,
        mirror: &Path,
        base: &str,
        ours: &str,
        theirs: &str,
    ) -> Result<(), Refusal> {
        if self.is_ancestor(mirror, theirs, ours)? {
            return Ok(());
        }
        // The empty first commit of a repository no branch began on is not carried into theirs.
        let stand = [
            "for-each-ref",
            "--format=%(refname)",
            "--contains",
            ours,
            "refs/heads",
        ];
        if self.run(mirror, Reach::Local, &stand)?.out.trim() == base
            && self.must(mirror, &["rev-list", "--count", ours])? == "1"
            && self
                .must(mirror, &["ls-tree", "--name-only", ours])?
                .is_empty()
        {
            self.must(mirror, &["update-ref", base, theirs, ours])?;
            return Ok(());
        }
        let merged = self.run(
            mirror,
            Reach::Local,
            &[
                "merge-tree",
                "--write-tree",
                "--allow-unrelated-histories",
                "--no-messages",
                ours,
                theirs,
            ],
        )?;
        let tree = merged.line();
        let commit = match merged.code {
            Some(0) => {
                let commit = [
                    "commit-tree",
                    &tree,
                    "-p",
                    theirs,
                    "-p",
                    ours,
                    "-m",
                    "Join the ship's own repository",
                ];
                self.signing(&commit, |args| self.must(mirror, args))?
            }
            Some(1) => return Ok(()),
            _ => return Err(refuse("git", first_line(&merged.err))),
        };
        self.must(mirror, &["update-ref", base, &commit, ours])?;
        Ok(())
    }
}
