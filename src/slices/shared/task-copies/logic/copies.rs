//! A task's own working copy of the ship's repository. One bare mirror per folder, the server's alone. Decision B (F91): each task gets a clone of its own, on branch `task-<id>` from
//! the base, with no way back to the mirror (no remote, no alternates, no worktree of it); once the
//! clone stands in its place the server never runs Git in it again. The agent's work comes back only
//! as a bundle of that branch, taken through a quarantine (`Place::accept`). Copies made by earlier
//! versions (worktrees of the mirror) are never lent, prepared again or removed by the server.
//! Nothing here takes a path from a request: every path is built from checked ids under the folder the
//! host grants the slice (`src/app/server/resources.json`, `git`), and the disk is reached only through
//! that `Dir`.

use super::super::{Dir, Kind, Lent, Lock};
use super::git::{Reach, Run, Transports, git, git_copy, git_mirror, git_mirror_keyed};
use app_core::git_ref::valid_branch;
use app_platform::storage::CACHE_TAG;
use serde::{Deserialize, Serialize};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What an earlier version made the `origin` of a copy of the ship's own repository: a bare repository
/// inside its `.git`.
const ORIGIN_REPOSITORY: &str = ".git/origin.git";

// Decision B, by responsibility: making the agent's clone, taking its work from a bundle, removing a
// copy. `Place` stays the one way in; each of these adds its steps to it.
#[path = "copies_accept.rs"]
pub(super) mod accept;
#[path = "copies_adopt.rs"]
mod adopt;
#[path = "copies_clone.rs"]
mod clone;
// F66 D: a session's work as it comes in, and the task's branch exported, in folders of the slice's own.
#[path = "copies_kept.rs"]
mod kept;
pub(super) use kept::hex_id;
#[path = "copies_proof.rs"]
mod proof;
#[path = "copies_remove.rs"]
mod remove;
#[path = "copies_results.rs"]
mod results;

/// Build output and caches that come back by themselves: what the commit does not hold in a real folder
/// of one of these names at the top of the agent's clone is let go by a removal, and named (R1–R4).
const REBUILDABLE: &[&str] = &[
    "node_modules",
    "dist",
    "build",
    "target",
    ".cache",
    ".next",
    ".nuxt",
    ".turbo",
    ".parcel-cache",
    "coverage",
    "out",
    "__pycache__",
    ".pytest_cache",
    ".venv",
    "venv",
    ".gradle",
    ".DS_Store",
];
const MAX_LISTED: usize = 50;
/// The largest bundle taken (A3, F65): the bundle, its pack and the repacked pack stay well inside the
/// room a hand-in needs.
pub(super) const MAX_BUNDLE: u64 = 256 << 20;
const ORIGIN_FETCH: &str = "+refs/heads/*:refs/remotes/origin/*";

/// Where the copies live and what Git may reach. `root` is the slice's granted folder: its path is real
/// and every step below it is opened without following a link.
#[derive(Clone, Debug)]
pub(super) struct Place {
    root: Arc<Dir>,
    transports: Transports,
    keys: Keys,
    author: Author,
}

/// The login and key a target's remote is reached with, when the ship holds one.
type Keys = fn(&Target) -> Option<(String, String)>;
/// The name and address the server commits with, when somebody is known.
type Author = fn() -> Option<(String, String)>;

/// The repository a copy was made from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Target {
    pub(super) task_id: String,
    pub(super) department_id: String,
    pub(super) repository_id: String,
    pub(super) url: String,
    pub(super) base: String,
    pub(super) folder: String,
}

/// The folders of `REBUILDABLE` that are made again from what the commit holds; `target` is one of them only with
/// the tag of a cache (`CACHE_TAG`).
const MADE_AGAIN: &[&str] = &[
    "node_modules",
    ".next",
    ".nuxt",
    ".turbo",
    ".parcel-cache",
    ".gradle",
    "__pycache__",
    ".pytest_cache",
];

/// What a removal let go (R4): build output in a folder at the top of the agent's clone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Removed {
    pub(super) skipped: Vec<Skipped>,
    /// The bytes of every file of the clone removed, its `.git` included, counted before the removal.
    pub(super) bytes: u64,
}

/// One folder of build output let go: its name, and how many files and bytes it held that the commit
/// does not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Skipped {
    pub(super) dir: String,
    pub(super) files: u64,
    pub(super) bytes: u64,
}

/// Why a step did not happen. Nothing was changed when one is returned.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Refusal {
    pub(super) code: &'static str,
    pub(super) message: String,
    pub(super) files: Vec<String>,
    /// The one code that says why, when the refusal has one (`fetch_failed`: one of `COPY_WHY`).
    pub(super) reason: Option<String>,
}

pub(super) fn refuse(code: &'static str, message: impl Into<String>) -> Refusal {
    Refusal {
        code,
        message: message.into(),
        files: Vec::new(),
        reason: None,
    }
}

/// Why a fetch brought nothing, as the refusal of a task's turn says it (`path_of`).
pub(super) const COPY_WHY: [&str; 5] = [
    "copy_key",
    "copy_not_found",
    "copy_branch",
    "copy_silent",
    "invalid_url",
];

/// The code of `COPY_WHY` that git's words (`LC_ALL=C`) say, none for any other trouble. The words
/// themselves go nowhere.
pub(super) fn why_not_fetched(err: &str) -> Option<&'static str> {
    let said = |any: &[&str]| any.iter().any(|words| err.contains(words));
    if said(&[
        "Authentication failed",
        "returned error: 401",
        "returned error: 403",
        "could not read Username",
        "could not read Password",
    ]) {
        Some("copy_key")
    } else if said(&["couldn't find remote ref"]) {
        Some("copy_branch")
    } else if said(&[
        "' not found",
        "returned error: 404",
        "does not appear to be a git repository",
    ]) {
        Some("copy_not_found")
    } else {
        // The network: what curl and ssh say when the repository is not reached or breaks off.
        said(&[
            "unable to access",
            "Could not resolve",
            "Connection refused",
            "Connection reset",
            "Connection timed out",
            "Operation timed out",
            "remote end hung up",
            "early EOF",
        ])
        .then_some("copy_silent")
    }
}

/// What stands in a task's copy's place, looked at without Git and without following a link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CopyKind {
    /// Nothing.
    None,
    /// The agent's own clone (decision B): its `.git` a folder. The server never runs Git in it.
    Clone,
    /// A copy made by an earlier version: a worktree of the mirror, its `.git` a file. Never lent, prepared
    /// or removed by the server (F65 G1).
    Worktree,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Status {
    pub(super) head: String,
    pub(super) tip: String,
    pub(super) base_head: String,
}

/// `[A-Za-z0-9._-]`, not starting with a dot, at most 100: safe as one path segment and inside a ref name.
pub(super) fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && !name.starts_with('.')
        && !name.ends_with(".lock")
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

impl Place {
    /// The copies in a folder the platform handed over (the grant `git`, or a temporary one in tests).
    pub(super) fn open(root: Dir, transports: Transports) -> Self {
        Self {
            root: Arc::new(root),
            transports,
            keys: |_| None,
            author: || None,
        }
    }

    pub(super) fn authored(mut self, author: Author) -> Self {
        self.author = author;
        self
    }

    /// Runs a git command that writes, with the options naming who does before `args`.
    pub(super) fn signing<T>(&self, args: &[&str], run: impl FnOnce(&[&str]) -> T) -> T {
        let identity = self.identity();
        let mut all: Vec<&str> = identity.iter().map(String::as_str).collect();
        all.extend_from_slice(args);
        run(&all)
    }

    fn identity(&self) -> [String; 4] {
        let (name, email) = (self.author)().unwrap_or_else(|| {
            let (name, email) = app_core::git_ref::NOBODY;
            (name.to_owned(), email.to_owned())
        });
        let option = |key: &str, value: String| format!("user.{key}={value}");
        [
            "-c".to_owned(),
            option("name", name),
            "-c".to_owned(),
            option("email", email),
        ]
    }

    pub(super) fn keyed(mut self, keys: Keys) -> Self {
        self.keys = keys;
        self
    }

    /// Git on a mirror talking to the target's repository.
    fn remote(&self, mirror: &Path, target: &Target, args: &[&str]) -> Result<Run, Refusal> {
        // Git is told of `https` alone; plain `http` passes `url_ok` only for this very computer, and must not
        // leave it: neither after a redirect nor through a proxy.
        let plain: &[&str] = if target.url.starts_with("http://") {
            &[
                "-c",
                "protocol.http.allow=always",
                "-c",
                "http.followRedirects=false",
                "-c",
                "http.proxy=",
            ]
        } else {
            &[]
        };
        let args = &[plain, args].concat()[..];
        let Some(key) = (self.keys)(target) else {
            return self.run(mirror, Reach::Network, args);
        };
        git_mirror_keyed(mirror, self.transports, &target.url, &key, args)
            .map_err(|m| refuse("git", m))
    }

    #[cfg(test)]
    pub(super) fn root(&self) -> &Path {
        self.root.path()
    }

    /// B2 (F65): the bytes free on the file system of the place's own root, where a hand-in's quarantine,
    /// packs and the mirror lie (not the slice's data folder, which may be elsewhere): the platform's
    /// `fstatvfs` of the root's open descriptor. Unknown: `None`, and nothing is taken.
    pub(super) fn free_bytes(&self) -> Option<u64> {
        self.root.available_bytes().ok()
    }

    /// The relative name of a folder under the root, built from checked ids. A step that is a link, or
    /// that cannot be looked at without following one, is refused.
    fn under(&self, parts: &[&str]) -> Result<PathBuf, Refusal> {
        let mut rel = PathBuf::new();
        for part in parts {
            if !safe_name(part) {
                return Err(refuse(
                    "unsafe_path",
                    "an id cannot be used as a folder name",
                ));
            }
            rel.push(part);
            match self.root.stat(&rel) {
                Ok(stat) if stat.is_symlink() => {
                    return Err(refuse("unsafe_path", "a folder of the copy is a link"));
                }
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(_) => {
                    return Err(refuse(
                        "unsafe_path",
                        "a folder of the copy cannot be reached",
                    ));
                }
            }
        }
        Ok(rel)
    }

    /// The absolute name of `rel` for Git, checked by the platform like every name.
    fn abs(&self, rel: &Path) -> Result<PathBuf, Refusal> {
        self.root
            .join(rel)
            .map_err(|_| refuse("unsafe_path", "the folder is outside the copies"))
    }

    fn is_file(&self, rel: &Path) -> bool {
        self.root.stat(rel).is_ok_and(|s| s.is_file())
    }

    fn make_dir(&self, rel: &Path, what: &'static str) -> Result<(), Refusal> {
        self.root
            .create_dir_all(rel, 0o700)
            .map_err(|_| refuse("storage", what))
    }

    fn mirror_rel(&self, target: &Target) -> Result<PathBuf, Refusal> {
        self.under(&["mirrors", &target.department_id, &target.folder_git()])
    }

    fn copy_rel(&self, task_id: &str) -> Result<PathBuf, Refusal> {
        self.under(&["copies", task_id])
    }

    pub(super) fn mirror(&self, target: &Target) -> Result<PathBuf, Refusal> {
        self.abs(&self.mirror_rel(target)?)
    }

    pub(super) fn copy(&self, task_id: &str) -> Result<PathBuf, Refusal> {
        self.abs(&self.copy_rel(task_id)?)
    }

    /// The first of `names` that stands in the copy of `task`, looked at only; a link counts as what it
    /// is named.
    pub(super) fn holds<'a>(&self, task: &str, names: [&'a str; 2]) -> Option<&'a str> {
        let copy = self.copy_rel(task).ok()?;
        names
            .into_iter()
            .find(|name| self.root.exists(copy.join(name)))
    }

    /// The folder of a task's copy, lent for the one turn on it (F91, decision A; the platform's
    /// `Dir::lend`), when the agent's own clone stands there (decision B): a folder whose `.git` is a
    /// folder, every step below the root opened without following a link. It keeps the grant's right to
    /// write, reaches nothing above it, and knows which folder it holds (`Lent::identity`), so the turn's
    /// CLI enters exactly this one. No Git runs: what the clone holds is the agent's. `no_copy` when
    /// nothing is there; `unsafe_path` for anything else, a worktree of the mirror made by an earlier
    /// version included (lent, it would give the agent the mirror's objects and refs).
    pub(super) fn lend_copy(&self, target: &Target) -> Result<Lent, &'static str> {
        let rel = self.copy_rel(&target.task_id).map_err(|_| "unsafe_path")?;
        match self.copy_kind(target).map_err(|_| "unsafe_path")? {
            CopyKind::Clone => self.root.lend(&rel).map_err(|_| "unsafe_path"),
            CopyKind::None => Err("no_copy"),
            CopyKind::Worktree => Err("unsafe_path"),
        }
    }

    /// What stands in the copy's place, by looking only: nothing, a folder whose `.git` is a folder (the
    /// agent's clone) or a file (a worktree made by an earlier version). Anything else, a link included,
    /// is `unsafe_path`.
    fn copy_kind(&self, target: &Target) -> Result<CopyKind, Refusal> {
        let rel = self.copy_rel(&target.task_id)?;
        let odd = || refuse("unsafe_path", "something else stands in the copy's place");
        match self.root.stat(&rel) {
            Ok(stat) if stat.is_dir() => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(CopyKind::None),
            _ => return Err(odd()),
        }
        match self.root.stat(rel.join(".git")) {
            Ok(stat) if stat.is_dir() => Ok(CopyKind::Clone),
            Ok(stat) if stat.is_file() => Ok(CopyKind::Worktree),
            _ => Err(odd()),
        }
    }

    fn url_ok(&self, url: &str) -> bool {
        let remote = app_platform::git_address::parse(url).is_some();
        let local = self.transports == Transports::HttpsAndLocal
            && Path::new(url).is_absolute()
            && !url.contains("::");
        remote || local
    }

    /// Git on a folder of the root.
    fn run(&self, dir: &Path, reach: Reach, args: &[&str]) -> Result<Run, Refusal> {
        match self.mirror_at(dir) {
            true => git_mirror(dir, self.transports, reach, args),
            false => git(dir, self.transports, reach, args),
        }
        .map_err(|m| refuse("git", m))
    }

    /// Whether `dir` is a mirror (`mirrors/<department>/<folder>.git` under the root).
    fn mirror_at(&self, dir: &Path) -> bool {
        dir.strip_prefix(self.root.path())
            .is_ok_and(|rel| rel.starts_with("mirrors") && rel.components().count() == 3)
    }

    fn must(&self, dir: &Path, args: &[&str]) -> Result<String, Refusal> {
        let run = self.run(dir, Reach::Local, args)?;
        if run.ok() {
            Ok(run.line())
        } else {
            Err(refuse("git", first_line(&run.err)))
        }
    }

    fn commit_of(&self, mirror: &Path, reference: &str) -> Result<Option<String>, Refusal> {
        let run = self.run(
            mirror,
            Reach::Local,
            &[
                "rev-parse",
                "--verify",
                "-q",
                &format!("{reference}^{{commit}}"),
            ],
        )?;
        match run.code {
            Some(0) => Ok(Some(run.line())),
            Some(1) => Ok(None),
            _ => Err(refuse("git", first_line(&run.err))),
        }
    }

    fn is_ancestor(&self, mirror: &Path, older: &str, newer: &str) -> Result<bool, Refusal> {
        let run = self.run(
            mirror,
            Reach::Local,
            &["merge-base", "--is-ancestor", older, newer],
        )?;
        match run.code {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => Err(refuse("git", first_line(&run.err))),
        }
    }

    fn check_target(&self, target: &Target) -> Result<(), Refusal> {
        if !safe_name(&target.task_id)
            || !safe_name(&target.department_id)
            || !safe_name(&target.folder)
        {
            return Err(refuse(
                "unsafe_path",
                "an id cannot be used as a folder name",
            ));
        }
        if !valid_branch(&target.base) {
            return Err(refuse(
                "invalid_branch",
                "the base branch is not a plain branch name",
            ));
        }
        if !target.is_own() && !self.url_ok(&target.url) {
            return Err(refuse(
                "invalid_url",
                "the repository address is not an https address",
            ));
        }
        Ok(())
    }

    /// The task's mirror, made on first use, taken and held to the repository at `target.url`; the ship's
    /// own repository (no address) starts with an empty commit on its base. In a step.
    fn open_mirror(&self, target: &Target) -> Result<PathBuf, Refusal> {
        let mirror_rel = self.mirror_rel(target)?;
        let mirror = self.abs(&mirror_rel)?;
        // A mirror is made only where no folder of it stands: a folder without HEAD is taken
        // as a mirror and checked, never made again over its config.
        if !self.root.exists(&mirror_rel) {
            // Made beside its place and moved there whole: a kill half way leaves no mirror behind.
            let making_rel = self.under(&["making-mirror"])?;
            self.clear(&making_rel)?;
            self.make_dir(&making_rel, "the mirror folder cannot be created")?;
            let making = self.abs(&making_rel)?;
            self.must(&making, &["init", "--bare", "-q", "."])?;
            if target.is_own() {
                self.first_commit(&making, &target.base)?;
            } else {
                self.own_must(&making, &["remote", "add", "origin", &target.url])?;
            }
            let parent_rel = mirror_rel.parent().expect("mirror has a parent");
            self.make_dir(parent_rel, "the mirror folder cannot be created")?;
            self.root
                .rename(&making_rel, &mirror_rel)
                .map_err(|_| refuse("storage", "the mirror cannot be put in its place"))?;
        } else if !target.is_own()
            && self.must(&mirror, &["remote", "get-url", "origin"])? != target.url
        {
            return Err(refuse(
                "mirror_mismatch",
                "the department's folder already holds another repository",
            ));
        }
        // The lines push straight into the ship's own repository: where its branches stood is kept, so that
        // a push over another's work loses nothing.
        if target.is_own() {
            let kept = ["config", "--get", "core.logAllRefUpdates"];
            if !self.own(&mirror, &kept)?.ok() {
                self.own_must(&mirror, &["config", "core.logAllRefUpdates", "true"])?;
            }
        }
        Ok(mirror)
    }

    /// An empty commit on `base`, which HEAD names: what the first task of a new repository starts from.
    fn first_commit(&self, mirror: &Path, base: &str) -> Result<(), Refusal> {
        let tree = self.own_must(mirror, &["hash-object", "-w", "-t", "tree", "/dev/null"])?;
        let commit = ["commit-tree", tree.as_str(), "-m", "Start"];
        let commit = self.signing(&commit, |args| self.own_must(mirror, args))?;
        let branch = format!("refs/heads/{base}");
        self.own_must(mirror, &["update-ref", &branch, &commit, ""])?;
        self.own_must(mirror, &["symbolic-ref", "HEAD", &branch])?;
        Ok(())
    }

    /// The base as the repository has it, brought into the mirror. It may take as long as the network does,
    /// so no step is held over it: called before one, and only the mirror's opening is a step of its own.
    pub(in super::super) fn fetch(&self, target: &Target) -> Result<(), Refusal> {
        self.check_target(target)?;
        let step = (!kept::in_step()).then(|| self.step_lock()).transpose()?;
        let mirror = self.open_mirror(target)?;
        drop(step);
        // The ship's own repository is the mirror: there is nowhere to fetch from.
        if target.is_own() {
            return Ok(());
        }
        #[cfg(test)]
        kept::seam("before_fetch");
        let base = &target.base;
        let spec = format!("+refs/heads/{base}:refs/remotes/origin/{base}");
        let fetched = self
            .remote(
                &mirror,
                target,
                &["fetch", "--no-tags", "-q", "origin", &spec],
            )
            // Git did not come back at all: the repository did not answer in time.
            .map_err(|mut r| {
                r.reason = r
                    .message
                    .contains("took too long")
                    .then(|| "copy_silent".to_owned());
                r
            })?;
        if !fetched.ok() {
            let mut refusal = refuse("fetch_failed", first_line(&fetched.err));
            refusal.reason = why_not_fetched(&fetched.err).map(str::to_owned);
            return Err(refusal);
        }
        Ok(())
    }

    /// All the repository has, brought into the mirror to prove a copy by: what an agent fetched or sent itself. A
    /// branch deleted there stays here. What does not come leaves the copy where it is. Outside a step.
    pub(in super::super) fn fetch_all(&self, target: &Target) {
        let _ = self.mirror(target).and_then(|mirror| {
            self.remote(&mirror, target, &["fetch", "-q", "origin", ORIGIN_FETCH])
        });
    }

    /// Moves the local base forward to what [`Place::fetch`] brought, when nothing integrated here is
    /// waiting to be sent. In a step. Returns the mirror.
    fn refresh(&self, target: &Target) -> Result<PathBuf, Refusal> {
        self.check_target(target)?;
        let mirror = self.open_mirror(target)?;
        if target.is_own() {
            return Ok(mirror);
        }
        let base = &target.base;
        let origin = self
            .commit_of(&mirror, &format!("refs/remotes/origin/{base}"))?
            .ok_or_else(|| refuse("fetch_failed", "the base branch is not in the repository"))?;
        let local_ref = format!("refs/heads/{base}");
        match self.commit_of(&mirror, &local_ref)? {
            None => {
                self.must(&mirror, &["update-ref", &local_ref, &origin, ""])?;
            }
            Some(local) if local == origin || self.is_ancestor(&mirror, &origin, &local)? => {}
            Some(local) if self.is_ancestor(&mirror, &local, &origin)? => {
                self.must(&mirror, &["update-ref", &local_ref, &origin, &local])?;
            }
            Some(local) => {
                // Integrated here and moved on the remote: bring the remote's work in when it merges
                // cleanly; otherwise the base stays as it is.
                if let Some(tree) = self.merge(&mirror, &local, &origin)? {
                    let message = format!("Merge origin/{base} into {base}");
                    let commit = [
                        "commit-tree",
                        &tree,
                        "-p",
                        &local,
                        "-p",
                        &origin,
                        "-m",
                        &message,
                    ];
                    let commit = self.signing(&commit, |args| self.must(&mirror, args))?;
                    self.must(&mirror, &["update-ref", &local_ref, &commit, &local])?;
                }
            }
        }
        Ok(mirror)
    }

    pub(super) fn status(&self, target: &Target) -> Result<Status, Refusal> {
        self.check_target(target)?;
        let mirror = self.mirror(target)?;
        let branch_ref = format!("refs/heads/{}", target.branch());
        let base_ref = format!("refs/heads/{}", target.base);
        let tip = self.commit_of(&mirror, &branch_ref)?.unwrap_or_default();
        let head = self.work_head(target, &mirror, tip.clone())?;
        let base_head = self.commit_of(&mirror, &base_ref)?.unwrap_or_default();
        Ok(Status {
            head,
            tip,
            base_head,
        })
    }

    /// The task's branch to the repository's remote under its own name, when it has commits the base has
    /// not: never forced, never the base. What keeps it from going (no right to push, a remote branch that went
    /// elsewhere, no network) stops nobody: the work stays here and `follow_unsent` sends it again.
    pub(super) fn push_task(&self, target: &Target) {
        let _ = self.try_push_task(target);
    }

    /// What a disconnected computer left of the task, beside its branch ([`Place::accept_aside`]), to the
    /// repository's remote under the same names; the remote is asked only when one is not there yet.
    /// `false` when it did not go.
    pub(super) fn push_aside(&self, target: &Target) -> bool {
        if target.is_own() {
            return true;
        }
        let names = format!("refs/heads/left-{}-*", target.branch());
        let format = "--format=%(objectname) %(refname:strip=2)";
        let send = || {
            let mirror = self.mirror(target)?;
            let left = self.run(&mirror, Reach::Local, &["for-each-ref", format, &names])?;
            if !left.ok() {
                return Err(refuse("git", first_line(&left.err)));
            }
            for (commit, name) in left.out.lines().filter_map(|line| line.split_once(' ')) {
                let there = self.commit_of(&mirror, &format!("refs/remotes/origin/{name}"))?;
                if there.as_deref() != Some(commit) {
                    let spec = format!("{names}:{names}");
                    let sent = self.remote(&mirror, target, &["push", "origin", &spec])?;
                    return Ok(sent.ok());
                }
            }
            Ok::<_, Refusal>(true)
        };
        send().unwrap_or(false)
    }

    /// Whether the task's branch, at `head`, holds `commit` already.
    pub(super) fn in_branch(&self, target: &Target, commit: &str, head: &str) -> bool {
        self.mirror(target)
            .and_then(|mirror| self.is_ancestor(&mirror, commit, head))
            .unwrap_or(false)
    }

    /// [`Place::push_task`], told: `Ok(true)` when the branch went now, the code `push` when the repository
    /// would not take it.
    pub(super) fn try_push_task(&self, target: &Target) -> Result<bool, Refusal> {
        if target.is_own() || target.branch() == target.base {
            return Ok(false);
        }
        self.check_target(target)?;
        let mirror = self.mirror(target)?;
        let branch = target.branch();
        // Asked first: it is all that is asked of a task whose branch is there already.
        let tip = self.commit_of(&mirror, &format!("refs/heads/{branch}"))?;
        let Some(tip) = tip else {
            return Ok(false);
        };
        if self.on_remote(target, &mirror, &tip)?
            || self.is_ancestor(&mirror, &tip, &self.status(target)?.base_head)?
        {
            return Ok(false);
        }
        let url = self.must(&mirror, &["remote", "get-url", "origin"])?;
        if url != target.url || !self.url_ok(&url) {
            return Ok(false);
        }
        let spec = format!("refs/heads/{branch}:refs/heads/{branch}");
        let sent = self.remote(&mirror, target, &["push", "--porcelain", "origin", &spec])?;
        if !sent.ok() {
            return Err(refuse("push", first_line(&sent.err)));
        }
        Ok(true)
    }

    /// Whether the repository holds `head` under the branch's own name, by the mirror's record of it; the
    /// ship's own repository is the mirror, so what it was handed it holds.
    pub(super) fn on_remote(
        &self,
        target: &Target,
        mirror: &Path,
        head: &str,
    ) -> Result<bool, Refusal> {
        if target.is_own() {
            return Ok(true);
        }
        let branch = target.branch();
        let tracking = format!("refs/remotes/origin/{branch}");
        match self.commit_of(mirror, &tracking)? {
            Some(there) => self.is_ancestor(mirror, head, &there),
            None => Ok(false),
        }
    }

    /// Whether the task's work waits for its merge and the repository holds it under the task's branch.
    pub(super) fn waits_in_repository(&self, target: &Target) -> Result<bool, Refusal> {
        let status = self.status(target)?;
        let mirror = self.mirror(target)?;
        Ok(!status.tip.is_empty()
            && !self.is_ancestor(&mirror, &status.tip, &status.base_head)?
            && self.on_remote(target, &mirror, &status.tip)?)
    }

    /// The tree of `ours` merged with `theirs`; `None` when they conflict. Writes objects only, no ref.
    fn merge(&self, mirror: &Path, ours: &str, theirs: &str) -> Result<Option<String>, Refusal> {
        let run = self.run(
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
        match run.code {
            Some(0) => Ok(Some(run.line())),
            Some(1) => Ok(None),
            _ => Err(refuse("git", first_line(&run.err))),
        }
    }
}

impl Target {
    /// The ship's own repository, which has no address: the mirror is all there is of it.
    pub(super) fn is_own(&self) -> bool {
        self.url.is_empty()
    }
    pub(super) fn branch(&self) -> String {
        format!("task-{}", self.task_id)
    }
    fn folder_git(&self) -> String {
        format!("{}.git", self.folder)
    }
}

fn first_line(text: &str) -> String {
    text.lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("git failed")
        .trim()
        .chars()
        .take(300)
        .collect()
}
