//! What a task gave, on its branch: the performer's answer and files in `runs/<task>/`, committed by the server
//! in the mirror (a tree through the mirror's own index; no work tree and no Git in the agent's clone). The
//! agent's clone never holds these commits, so the branch's work head, which every hand-in and proof goes by,
//! stays the commit below them (`refs/results/<branch>` names the newest one).

use super::*;

impl Place {
    /// `head` without the results commit on top of it: the work the agent's clone knows.
    pub(super) fn work_head(
        &self,
        target: &Target,
        mirror: &Path,
        head: String,
    ) -> Result<String, Refusal> {
        let results = self.commit_of(mirror, &results_ref(target))?;
        if results.as_deref() != Some(head.as_str()) {
            return Ok(head);
        }
        Ok(self
            .commit_of(mirror, &format!("{head}^1"))?
            .unwrap_or(head))
    }

    /// Commits `files` (name, bytes) as `runs/<task>/` on the task's branch, on top of its work. Each such
    /// commit keeps the one before it as a parent, so the branch only goes forward for whoever holds it.
    /// `false`: the branch holds exactly these already, or the task has no branch. In a step.
    pub(in super::super) fn keep_results(
        &self,
        target: &Target,
        files: &[(String, Vec<u8>)],
    ) -> Result<bool, Refusal> {
        self.check_target(target)?;
        self.take_mirror(target)?;
        let mirror_rel = self.mirror_rel(target)?;
        let mirror = self.abs(&mirror_rel)?;
        let branch_ref = format!("refs/heads/{}", target.branch());
        let Some(tip) = self.commit_of(&mirror, &branch_ref)? else {
            return Ok(false);
        };
        let work = self.work_head(target, &mirror, tip.clone())?;
        let part_rel = mirror_rel.join("result-part");
        let part = self.abs(&part_rel)?.to_string_lossy().into_owned();
        let mut entries = Vec::new();
        for (name, bytes) in files {
            self.root
                .write(&part_rel, bytes, 0o600)
                .map_err(|_| refuse("storage", "a result cannot be written"))?;
            let blob = self.must(&mirror, &["hash-object", "-w", "--no-filters", &part])?;
            entries.push(format!("100644,{blob},runs/{}/{name}", target.task_id));
        }
        let _ = self.root.remove_file(&part_rel);
        let Some(commit) = self.commit_results(target, &mirror_rel, &work, &tip, &entries)? else {
            return Ok(false);
        };
        self.must(&mirror, &["update-ref", &branch_ref, &commit, &tip])?;
        self.must(&mirror, &["update-ref", &results_ref(target), &commit])?;
        Ok(true)
    }

    /// Moves the task's branch from `before` to the work `commit` handed in. Results that lay on the branch come
    /// along on top of it: without them the branch would go back for the repository, which refuses that.
    pub(super) fn move_branch(
        &self,
        target: &Target,
        mirror_rel: &Path,
        commit: &str,
        before: &str,
    ) -> Result<(), Refusal> {
        let mirror = self.abs(mirror_rel)?;
        // The same work handed in again: its results stay where they are.
        if self.work_head(target, &mirror, before.to_owned())? == commit {
            return Ok(());
        }
        let results = self.commit_of(&mirror, &results_ref(target))?;
        let carried =
            if results.as_deref() == Some(before) && !self.is_ancestor(&mirror, before, commit)? {
                let folder = format!("runs/{}/", target.task_id);
                // Only what the results added to the work: the agent's own files there are as it left them now.
                let work = format!("{before}^1");
                let added = ["diff-tree", "-r", "-z", &work, before, "--", &folder];
                let listed = self.must(&mirror, &added)?;
                let fields: Vec<_> = listed.split('\0').collect();
                // `:mode mode object object letter`, then the path.
                let entries: Vec<_> = fields
                    .chunks_exact(2)
                    .filter_map(|pair| {
                        Some(format!("100644,{},{}", pair[0].split(' ').nth(3)?, pair[1]))
                    })
                    .collect();
                self.commit_results(target, mirror_rel, commit, commit, &entries)?
            } else {
                None
            };
        let head = carried.as_deref().unwrap_or(commit);
        let branch_ref = format!("refs/heads/{}", target.branch());
        self.must(&mirror, &["update-ref", &branch_ref, head, before])?;
        if carried.is_some() {
            self.must(&mirror, &["update-ref", &results_ref(target), head])?;
        }
        Ok(())
    }

    /// The commit of the results `entries` (`mode,object,path`) on top of `work`; `None` when `tip` is that already.
    fn commit_results(
        &self,
        target: &Target,
        mirror_rel: &Path,
        work: &str,
        tip: &str,
        entries: &[String],
    ) -> Result<Option<String>, Refusal> {
        let mirror = self.abs(mirror_rel)?;
        let before = self.commit_of(&mirror, &results_ref(target))?;
        // Left by a Git killed here: only a step uses this index, and this is the only step running.
        let _ = self.root.remove_file(mirror_rel.join("index.lock"));
        self.must(&mirror, &["read-tree", work])?;
        for entry in entries {
            self.must(
                &mirror,
                &["update-index", "--add", "--replace", "--cacheinfo", entry],
            )?;
        }
        let tree = self.must(&mirror, &["write-tree"])?;
        let _ = self.root.remove_file(mirror_rel.join("index"));
        if tip != work && tree == self.must(&mirror, &["rev-parse", &format!("{tip}^{{tree}}")])? {
            return Ok(None);
        }
        let message = format!("Result of task {}", target.task_id);
        let mut commit = vec!["commit-tree", &tree, "-p", work];
        if let Some(before) = before.as_deref()
            && !self.is_ancestor(&mirror, before, work)?
        {
            commit.extend(["-p", before]);
        }
        commit.extend(["-m", &message]);
        self.signing(&commit, |args| self.must(&mirror, args))
            .map(Some)
    }
}

fn results_ref(target: &Target) -> String {
    format!("refs/results/{}", target.branch())
}
