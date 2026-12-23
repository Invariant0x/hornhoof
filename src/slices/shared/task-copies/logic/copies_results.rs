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
        let before = self.commit_of(&mirror, &results_ref(target))?;
        let part_rel = mirror_rel.join("result-part");
        let part = self.abs(&part_rel)?.to_string_lossy().into_owned();
        self.must(&mirror, &["read-tree", &work])?;
        for (name, bytes) in files {
            self.root
                .write(&part_rel, bytes, 0o600)
                .map_err(|_| refuse("storage", "a result cannot be written"))?;
            let blob = self.must(&mirror, &["hash-object", "-w", "--no-filters", &part])?;
            let entry = format!("100644,{blob},runs/{}/{name}", target.task_id);
            self.must(
                &mirror,
                &["update-index", "--add", "--replace", "--cacheinfo", &entry],
            )?;
        }
        let tree = self.must(&mirror, &["write-tree"])?;
        let _ = self.root.remove_file(&part_rel);
        let _ = self.root.remove_file(mirror_rel.join("index"));
        if tip != work && tree == self.must(&mirror, &["rev-parse", &format!("{tip}^{{tree}}")])? {
            return Ok(false);
        }
        let message = format!("Result of task {}", target.task_id);
        let mut commit = IDENTITY.to_vec();
        commit.extend(["commit-tree", &tree, "-p", &work]);
        if let Some(before) = before.as_deref()
            && !self.is_ancestor(&mirror, before, &work)?
        {
            commit.extend(["-p", before]);
        }
        commit.extend(["-m", &message]);
        let commit = self.must(&mirror, &commit)?;
        self.must(&mirror, &["update-ref", &branch_ref, &commit, &tip])?;
        self.must(&mirror, &["update-ref", &results_ref(target), &commit])?;
        Ok(true)
    }
}

fn results_ref(target: &Target) -> String {
    format!("refs/results/{}", target.branch())
}
