//! A task's own working copy of the ship's repository. One bare mirror per folder, the server's alone. Decision B (F91): each task gets a clone of its own, on branch `task-<id>` from
//! the base, with no way back to the mirror (no remote, no alternates, no worktree of it); once the
//! clone stands in its place the server never runs Git in it again. The agent's work comes back only
//! as a bundle of that branch, taken through a quarantine (`Place::accept`). Copies made by earlier
//! versions (worktrees of the mirror) are only looked at and removed, never lent or prepared again.
//! Nothing here takes a path from a request: every path is built from checked ids under the folder the
//! host grants the slice (`src/app/server/resources.json`, `git`), and the disk is reached only through
//! that `Dir`.

use super::super::{Dir, Kind, Lent, Lock};
use super::git::{Reach, Run, Transports, git, git_copy, git_mirror, git_mirror_keyed};
use app_core::git_ref::valid_branch;
use app_platform::storage::CACHE_TAG;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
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
// F66 D: a session's work kept, and the task's branch exported, in folders of the slice's own.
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
/// A copy's `.git` and the mirror's note of it are one short line each.
const MAX_GIT_FILE: u64 = 4096;
/// What a mirror's config may hold when the server takes a mirror it has no fingerprint of (G1b): the
/// repository's format written by `init` (booleans and numbers only), and its `origin` written by
/// `remote add` (the task's repository, `ORIGIN_FETCH`). Nothing that runs.
const PLAIN_CORE: &[&str] = &[
    "core.repositoryformatversion",
    "core.filemode",
    "core.bare",
    "core.logallrefupdates",
    "core.ignorecase",
    "core.precomposeunicode",
    "core.symlinks",
];
const ORIGIN_FETCH: &str = "+refs/heads/*:refs/remotes/origin/*";
/// The config of a mirror made by the server is a few lines.
const MAX_PLAIN_CONFIG: usize = 16 * 1024;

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
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub(super) struct Removed {
    pub(super) skipped: Vec<Skipped>,
    /// The bytes of every file of the clone removed, its `.git` included, counted before the removal. Not
    /// part of an answer.
    #[serde(skip)]
    pub(super) bytes: u64,
}

/// One folder of build output let go: its name, and how many files and bytes it held that the commit
/// does not.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(super) struct Skipped {
    pub(super) dir: String,
    pub(super) files: u64,
    pub(super) bytes: u64,
}

/// A2 (F65): the only files a hand-in moves into the mirror: a pack, its index and its reverse index.
/// Anything else a repack could leave beside them (`.keep`, `.promisor`, `.bitmap`, `.mtimes`) is not
/// the mirror's to get.
pub(super) fn movable_pack(name: &str) -> bool {
    name.starts_with("pack-")
        && [".pack", ".idx", ".rev"]
            .iter()
            .any(|ending| name.ends_with(ending))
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
    /// A copy made by an earlier version: a worktree of the mirror, its `.git` a file (F65 G1).
    Worktree,
}

/// How Git reaches a copy made by an earlier version (F65 G1): the git dir the server keeps for it in
/// the mirror (`<mirror>/worktrees/<task>`) and the copy as the work tree. Made only by `Place::copy_git`.
struct CopyGit {
    git_dir: PathBuf,
    mirror: PathBuf,
    copy: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Status {
    pub(super) head: String,
    pub(super) tip: String,
    pub(super) base_head: String,
    pub(super) uncommitted: Vec<String>,
}

/// The mirrors of an earlier version the server took as plain outside a step (F65), by absolute name,
/// with their config's fingerprint then: read with as they are until a step seals them, and a config
/// other than that one is the owner's note (`unsealed_moved`). It is compared at the start of
/// take_mirror, before a step writes the config itself, and forgotten when a step has made the mirror
/// anew (after its `init`, which writes the config key by key: a reader may have remembered a part of it,
/// UN1′) or seals it.
///
/// Its limits (F65): this memory lives no longer than the process: only a change after the server took the
/// mirror is caught, a change before it is not. And the window: only mirrors of an earlier version, from the
/// update until their first step (which seals them); a sealed mirror is held to its seal.
///
/// A mirror the server makes anew (`refresh`) is sealed as `init` left it (P0) before any other git runs on
/// it (UN1): what a reader remembered of it while the step ran is, after a prepare that failed, either of
/// no use (the seal is there) or equal to the config (the seal could not be written), never a false alarm.
static UNSEALED: std::sync::Mutex<std::collections::BTreeMap<PathBuf, String>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

fn unsealed() -> std::sync::MutexGuard<'static, std::collections::BTreeMap<PathBuf, String>> {
    UNSEALED.lock().unwrap_or_else(|p| p.into_inner())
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
        let rel = self
            .mirror_at(mirror)
            .ok_or_else(|| refuse("git", "no mirror"))?;
        self.guarded(&rel, || {
            git_mirror_keyed(mirror, self.transports, &target.url, &key, args)
                .map_err(|m| refuse("git", m))
        })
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

    /// The folder of a task's copy, lent for the one turn on it (F91, decision A; the platform's
    /// `Dir::lend`), when the agent's own clone stands there (decision B): a folder whose `.git` is a
    /// folder, every step below the root opened without following a link. It keeps the grant's right to
    /// write, reaches nothing above it, and knows which folder it holds (`Lent::identity`), so the turn's
    /// CLI enters exactly this one. No Git runs: what the clone holds is the agent's. `no_copy` when
    /// nothing is there; `unsafe_path` for anything else, a worktree of the mirror made by an earlier
    /// version included (lent, it would give the agent the mirror's objects and refs).
    pub(super) fn lend_copy(&self, target: &Target) -> Result<Lent, &'static str> {
        let rel = self.copy_rel(&target.task_id).map_err(|_| "unsafe_path")?;
        // A mirror whose config changed outside the server stops every task of the repository (G1b).
        self.take_mirror(target)
            .and_then(|()| self.config_kept(&self.mirror_rel(target)?))
            .map_err(|r| match r.code {
                "unsafe_path" => "unsafe_path",
                _ => "storage",
            })?;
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

    /// The way Git reaches a copy made by an earlier version, when it is the worktree the server made: its
    /// `.git` is exactly the line `git worktree add` wrote (`gitdir: <mirror>/worktrees/<task>`) and the
    /// mirror's note of that worktree points back at this copy. Anything else is `unsafe_path`: the `.git`
    /// was the CLI's to write, so it may confirm the git dir, never name it, and Git never reads it
    /// (`git_copy`). Such a copy is only looked at and removed (decision B).
    fn copy_git(&self, target: &Target) -> Result<CopyGit, Refusal> {
        self.take_mirror(target)?;
        let mirror_rel = self.mirror_rel(target)?;
        let copy_rel = self.copy_rel(&target.task_id)?;
        let git_dir_rel = mirror_rel.join("worktrees").join(&target.task_id);
        let git_dir = self.abs(&git_dir_rel)?;
        let copy = self.abs(&copy_rel)?;
        let moved = || {
            refuse(
                "unsafe_path",
                "the copy's .git is not the one the server made",
            )
        };
        let (Some(git_dir_name), Some(copy_name)) = (git_dir.to_str(), copy.to_str()) else {
            return Err(moved());
        };
        let points =
            self.short_file(&copy_rel.join(".git")) == Some(format!("gitdir: {git_dir_name}\n"));
        let back =
            self.short_file(&git_dir_rel.join("gitdir")) == Some(format!("{copy_name}/.git\n"));
        // The git dir itself as Git wrote it: its common dir is the mirror, and no config of its own is
        // read (the CLI may be granted this folder to commit; its `commondir` or `config.worktree` would
        // otherwise bring config of the CLI's choosing).
        let common = self.short_file(&git_dir_rel.join("commondir")).as_deref() == Some("../..\n");
        let mirror = self.abs(&mirror_rel)?;
        let own_config = self.root.exists(git_dir_rel.join("config.worktree"))
            || self.reads_worktree_config(&mirror)?;
        if points && back && common && !own_config {
            Ok(CopyGit {
                git_dir,
                mirror,
                copy,
            })
        } else {
            Err(moved())
        }
    }

    /// Whether the mirror reads per-worktree config (`extensions.worktreeConfig`): the server never turns it
    /// on, so it being on means somebody else wrote the mirror's config.
    fn reads_worktree_config(&self, mirror: &Path) -> Result<bool, Refusal> {
        let run = self.run(
            mirror,
            Reach::Local,
            &[
                "config",
                "--type=bool",
                "--get",
                "extensions.worktreeConfig",
            ],
        )?;
        Ok(run.ok() && run.line() == "true")
    }

    /// A short regular file under the root, read without following a link; `None` for anything else.
    fn short_file(&self, rel: &Path) -> Option<String> {
        let mut text = String::new();
        self.root
            .open_read(rel)
            .ok()?
            .take(MAX_GIT_FILE)
            .read_to_string(&mut text)
            .ok()?;
        Some(text)
    }

    fn url_ok(&self, url: &str) -> bool {
        let remote = app_platform::git_address::parse(url).is_some();
        let local = self.transports == Transports::HttpsAndLocal
            && Path::new(url).is_absolute()
            && !url.contains("::");
        remote || local
    }

    /// Git on a folder of the root. On a mirror, only while its config is the one the server left
    /// (G1b).
    fn run(&self, dir: &Path, reach: Reach, args: &[&str]) -> Result<Run, Refusal> {
        match self.mirror_at(dir) {
            Some(rel) => self.guarded(&rel, || {
                git_mirror(dir, self.transports, reach, args).map_err(|m| refuse("git", m))
            }),
            None => git(dir, self.transports, reach, args).map_err(|m| refuse("git", m)),
        }
    }

    /// G1b: one step of Git on a mirror or a copy of it, held to the mirror's config being the one the
    /// server left.
    pub(super) fn guarded<T>(
        &self,
        mirror_rel: &Path,
        step: impl FnOnce() -> Result<T, Refusal>,
    ) -> Result<T, Refusal> {
        self.config_kept(mirror_rel)?;
        let done = step();
        // G1b-race: Git read the config while it ran; a change made meanwhile is caught here (narrows the
        // window, does not close it: only decision B does).
        self.config_kept(mirror_rel)?;
        done
    }

    /// The mirror `dir` is, as a name under the root (`mirrors/<department>/<folder>.git`).
    fn mirror_at(&self, dir: &Path) -> Option<PathBuf> {
        let rel = dir.strip_prefix(self.root.path()).ok()?;
        let parts: Vec<_> = rel.components().collect();
        (parts.len() == 3 && parts[0].as_os_str() == "mirrors").then(|| rel.to_path_buf())
    }

    /// G1b (F65): a copy is a worktree of the mirror, so a `git config` run in it writes the mirror's
    /// config, which every copy of the repository and the mirror itself read. The server keeps a
    /// fingerprint of that config after its own writes and checks it before every git on the mirror or a
    /// copy: any other content refuses `unsafe_path` for every task of the repository, Git does not run,
    /// and a note beside the mirror tells the owner; the refusal stays until the owner removes the note.
    /// A mirror without a fingerprint (made by an earlier version) is taken only with a plain config.
    /// Outside a step, a config not as kept is looked at again inside a step taken without waiting
    /// ([`Place::kept_or_told`]).
    fn config_kept(&self, mirror_rel: &Path) -> Result<(), Refusal> {
        // Everybody in the ship writes into its own repository: its config is theirs too.
        if mirror_rel.file_name() == Some("own.git".as_ref()) {
            return Ok(());
        }
        self.kept_or_told(self.config_kept_now(mirror_rel), || {
            self.config_kept_now(mirror_rel)
        })
    }

    /// G1b outside a step (Mac, F65): a reader outside a step that found the mirror's config not as kept
    /// (not plain, or not the sealed one) tries step.lock without waiting (W1: it never waits). Held by
    /// another's step: the change may be that step's own, half way, so it is refused with no alarm, and the
    /// step judges it itself. Free: no step is half
    /// way, so the reader is inside a step of its own and looks `again`, since a step may have ended and
    /// sealed the config between the first look and the lock: as kept now, it goes on with no alarm; not,
    /// the alarm is written as in any step, and putting the config back does not lift it. Inside a step
    /// nothing is tried (the step holds the lock already).
    fn kept_or_told<T>(
        &self,
        found: Result<T, Refusal>,
        again: impl FnOnce() -> Result<T, Refusal>,
    ) -> Result<T, Refusal> {
        if found.is_ok() || kept::in_step() {
            return found;
        }
        #[cfg(test)]
        kept::seam("before_try_step");
        match self.try_step() {
            Some(_step) => again(),
            None => found,
        }
    }

    fn config_kept_now(&self, mirror_rel: &Path) -> Result<(), Refusal> {
        let (seal, alarm) = config_notes(mirror_rel);
        let changed = || {
            refuse(
                "unsafe_path",
                "the repository's shared Git config was changed outside the server",
            )
        };
        if self.root.exists(&alarm) {
            return Err(changed());
        }
        match (self.short_file(&seal), self.config_print(mirror_rel)?) {
            (Some(seal), Some(now)) if seal == now => Ok(()),
            // No mirror yet: nothing to keep (G1b-link, G1b-head: only while its folder is not there;
            // without it there is no copy either, their git dirs lie in it).
            (None, _) if !self.root.exists(mirror_rel) => Ok(()),
            // Outside a step, a mirror of an earlier version taken as plain, as it was then (F65).
            (None, Some(now)) if !kept::in_step() && self.unsealed_as(mirror_rel, &now) => Ok(()),
            // Taken by a reader outside a step, and changed since: no change of the server's (its own
            // writes are in steps, sealed), so the owner is told (in a step, `kept_or_told`).
            (None, Some(now)) if self.unsealed_moved(mirror_rel, &now) => {
                Err(self.config_changed(mirror_rel))
            }
            // A mirror of an earlier version that no step has taken yet (`take_mirror` comes first).
            (None, Some(_)) => Err(refuse(
                "unsafe_path",
                "the mirror of an earlier version is not taken yet",
            )),
            _ => Err(self.config_changed(mirror_rel)),
        }
    }

    /// The owner's note beside the mirror and the log line: its config is not the server's. Every task
    /// of the repository is refused until the owner removes the note.
    /// The mirror's config is not what the server left: refused. The alarm (every task of the repository
    /// refused until the owner looks) is written only inside a step (F65): outside, a reader may see the
    /// step's own change half way, and that is no alarm ([`Place::kept_or_told`] takes a step when none
    /// runs).
    fn config_changed(&self, mirror_rel: &Path) -> Refusal {
        if kept::in_step() {
            let _ = self.root.write(
                config_notes(mirror_rel).1,
                b"changed outside the server\n",
                0o600,
            );
            eprintln!(
                "task-copies: the Git config of {} was changed outside the server; its copies are refused",
                mirror_rel.display()
            );
        }
        refuse(
            "unsafe_path",
            "the repository's shared Git config was changed outside the server",
        )
    }

    /// G1b: a mirror without a fingerprint (made by an earlier version) is taken once, at the start of a
    /// step on one of its tasks, when its config is a plain file holding only what the server writes for
    /// this repository (`PLAIN_CORE`, `origin`); anything else (a link included, G1b-link) is the owner's
    /// note and `unsafe_path`. Outside a step (F65) a plain one is worked with and not sealed; one not
    /// plain is refused, and told in a step its reader takes when none runs ([`Place::kept_or_told`]). A
    /// fingerprinted mirror, or none yet, is left to `config_kept`.
    fn take_mirror(&self, target: &Target) -> Result<(), Refusal> {
        let mirror_rel = self.mirror_rel(target)?;
        let (seal, alarm) = config_notes(&mirror_rel);
        if target.is_own()
            || !self.root.exists(&mirror_rel)
            || self.root.exists(&seal)
            || self.root.exists(&alarm)
        {
            return Ok(());
        }
        if let Some(print) = self.config_print(&mirror_rel)?
            && self.config_plain(&mirror_rel, &target.url)?
            && !self.unsealed_moved(&mirror_rel, &print)
        {
            if kept::in_step() {
                return self.seal_config(&mirror_rel);
            }
            // Outside a step (F65): worked with as it is, remembered by this process; only a step seals it.
            if let Ok(name) = self.abs(&mirror_rel) {
                unsealed().insert(name, print);
            }
            return Ok(());
        }
        self.kept_or_told(Err(self.config_changed(&mirror_rel)), || {
            self.take_mirror(target)
        })
    }

    /// The mirror was taken as plain outside a step by this process with a config other than `now`: changed
    /// since, never by the server (its writes are in steps, and sealed), so the owner's note (F65).
    fn unsealed_moved(&self, mirror_rel: &Path, now: &str) -> bool {
        self.abs(mirror_rel)
            .is_ok_and(|name| unsealed().get(&name).is_some_and(|print| print != now))
    }

    /// The tests' hook: this process remembers `print` for the mirror, as a reader outside a step would.
    #[cfg(test)]
    pub(in super::super) fn remember_unsealed(&self, mirror_rel: &Path, print: &str) {
        if let Ok(name) = self.abs(mirror_rel) {
            unsealed().insert(name, print.to_owned());
        }
    }

    fn forget_unsealed(&self, mirror_rel: &Path) {
        if let Ok(name) = self.abs(mirror_rel) {
            unsealed().remove(&name);
        }
    }

    /// The mirror was taken as plain outside a step by this process, with its config as it is now.
    fn unsealed_as(&self, mirror_rel: &Path, now: &str) -> bool {
        self.abs(mirror_rel)
            .is_ok_and(|name| unsealed().get(&name).is_some_and(|print| print == now))
    }

    /// The fingerprint (sha256, hex) of a mirror's config, read without following a link. `None`: no plain
    /// file stands there (gone, a link). A file that could not be looked at is `storage`, never a change.
    fn config_print(&self, mirror_rel: &Path) -> Result<Option<String>, Refusal> {
        let config = mirror_rel.join("config");
        let unread = || refuse("storage", "the mirror's config cannot be read");
        match self.root.read(&config) {
            Ok(bytes) => Ok(Some(
                Sha256::digest(bytes)
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect(),
            )),
            Err(_) => match self.root.stat(&config) {
                Ok(found) if !found.is_file() => Ok(None),
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
                _ => Err(unread()),
            },
        }
    }

    fn seal_config(&self, mirror_rel: &Path) -> Result<(), Refusal> {
        let print = self
            .config_print(mirror_rel)?
            .ok_or_else(|| refuse("storage", "the mirror's config cannot be read"))?;
        self.root
            .write(config_notes(mirror_rel).0, print.as_bytes(), 0o600)
            .map_err(|_| refuse("storage", "the mirror's fingerprint cannot be written"))?;
        // Sealed: what a reader remembered of it is of no use any more.
        self.forget_unsealed(mirror_rel);
        Ok(())
    }

    /// Whether a mirror's config holds only what the server writes for the repository at `url`, read as
    /// data (`--file`, no includes): `PLAIN_CORE` keys with booleans or numbers, `remote.origin.url` equal
    /// to `url`, `remote.origin.fetch` equal to `ORIGIN_FETCH` (G1b-values).
    /// An error: Git could not look (not started, stopped), which says nothing about the config.
    fn config_plain(&self, mirror_rel: &Path, url: &str) -> Result<bool, Refusal> {
        let parent = self.abs(mirror_rel.parent().expect("mirror has a parent"))?;
        let config = self.abs(&mirror_rel.join("config"))?;
        let config = config.to_string_lossy().into_owned();
        let run = git(
            &parent,
            self.transports,
            Reach::Local,
            &["config", "--file", &config, "--null", "--list"],
        )
        .map_err(|m| refuse("git", m))?;
        if run.code.is_none() {
            return Err(refuse("git", "git was ended while it read the config"));
        }
        Ok(run.ok()
            && run.out.len() < MAX_PLAIN_CONFIG
            && run
                .out
                .split('\0')
                .filter(|entry| !entry.is_empty())
                .all(|entry| {
                    let (key, value) = entry.split_once('\n').unwrap_or((entry, ""));
                    match key {
                        "remote.origin.url" => value == url,
                        "remote.origin.fetch" => value == ORIGIN_FETCH,
                        _ => PLAIN_CORE.contains(&key) && plain_value(value),
                    }
                }))
    }

    /// Git over a task's copy, only through the git dir the server keeps for it (F65 G1), and only
    /// while the mirror's config is the server's (G1b).
    fn run_copy(&self, copy: &CopyGit, args: &[&str]) -> Result<Run, Refusal> {
        let rel = self.copy_mirror(copy)?;
        self.guarded(&rel, || {
            git_copy(
                &copy.git_dir,
                &copy.mirror,
                &copy.copy,
                self.transports,
                args,
            )
            .map_err(|m| refuse("git", m))
        })
    }

    fn copy_mirror(&self, copy: &CopyGit) -> Result<PathBuf, Refusal> {
        self.mirror_at(&copy.mirror)
            .ok_or_else(|| refuse("unsafe_path", "the copy's mirror is not under the root"))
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
        Ok(run.ok().then(|| run.line()))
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
        // A mirror is made only where no folder of it stands (G1b-head): a folder without HEAD is taken
        // as a mirror and checked, never made again over its config.
        if !self.root.exists(&mirror_rel) {
            // Made beside its place and moved there whole: a kill half way leaves no mirror behind.
            let making_rel = self.under(&["making-mirror"])?;
            self.clear(&making_rel)?;
            self.make_dir(&making_rel, "the mirror folder cannot be created")?;
            let making = self.abs(&making_rel)?;
            self.must(&making, &["init", "--bare", "-q", "."])?;
            #[cfg(test)]
            kept::seam("after_init");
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
            // What a reader remembered at this place was another mirror's (UN1′, F65).
            self.forget_unsealed(&mirror_rel);
            self.take_mirror(target)?;
        } else {
            self.take_mirror(target)?;
            if !target.is_own()
                && self.must(&mirror, &["remote", "get-url", "origin"])? != target.url
            {
                return Err(refuse(
                    "mirror_mismatch",
                    "the department's folder already holds another repository",
                ));
            }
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
                if let Ok(tree) = self.merge(&mirror, &local, &origin)? {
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
        self.take_mirror(target)?;
        let mirror = self.mirror(target)?;
        let branch_ref = format!("refs/heads/{}", target.branch());
        let base_ref = format!("refs/heads/{}", target.base);
        let tip = self.commit_of(&mirror, &branch_ref)?.unwrap_or_default();
        let head = self.work_head(target, &mirror, tip.clone())?;
        let base_head = self.commit_of(&mirror, &base_ref)?.unwrap_or_default();
        // Whatever stands in the copy's place is looked at without Git. The agent's clone is never read:
        // its work counts once taken from a bundle. Only a copy made by an earlier version is looked into,
        // through the server's git dir for it (F65 G1).
        let kind = self.copy_kind(target)?;
        let uncommitted = if kind == CopyKind::Worktree {
            self.changes(&self.copy_git(target)?)?
        } else {
            Vec::new()
        };
        Ok(Status {
            head,
            tip,
            base_head,
            uncommitted,
        })
    }

    /// The task's branch to the repository's remote under its own name, when it has commits the base has
    /// not: never forced, never the base. Whatever keeps it from going (no right to push, a remote branch
    /// that went elsewhere, no network) is nobody's error: the work stays here and the next turn tries again.
    pub(super) fn push_task(&self, target: &Target) {
        let _ = self.try_push_task(target);
    }

    /// What a disconnected computer left of the task, beside its branch ([`Place::accept_aside`]), to the
    /// repository's remote under the same names.
    pub(super) fn push_aside(&self, target: &Target) {
        if target.is_own() {
            return;
        }
        let spec = format!(
            "refs/heads/left-{0}-*:refs/heads/left-{0}-*",
            target.branch()
        );
        let _ = self
            .mirror(target)
            .and_then(|mirror| self.remote(&mirror, target, &["push", "origin", &spec]));
    }

    /// Whether the task's branch, at `head`, holds `commit` already.
    pub(super) fn in_branch(&self, target: &Target, commit: &str, head: &str) -> bool {
        self.mirror(target)
            .and_then(|mirror| self.is_ancestor(&mirror, commit, head))
            .unwrap_or(false)
    }

    fn try_push_task(&self, target: &Target) -> Result<(), Refusal> {
        let status = self.status(target)?;
        let mirror = self.mirror(target)?;
        let branch = target.branch();
        if target.is_own()
            || branch == target.base
            || status.tip.is_empty()
            || self.is_ancestor(&mirror, &status.tip, &status.base_head)?
            || self.on_remote(target, &mirror, &status.tip)?
        {
            return Ok(());
        }
        let url = self.must(&mirror, &["remote", "get-url", "origin"])?;
        if url == target.url && self.url_ok(&url) {
            let spec = format!("refs/heads/{branch}:refs/heads/{branch}");
            self.remote(&mirror, target, &["push", "--porcelain", "origin", &spec])?;
        }
        Ok(())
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
        Ok(self.commit_of(mirror, &tracking)?.as_deref() == Some(head))
    }

    /// Whether the task's work waits for its merge and the repository holds it under the task's branch.
    pub(super) fn waits_in_repository(&self, target: &Target) -> Result<bool, Refusal> {
        let status = self.status(target)?;
        let mirror = self.mirror(target)?;
        Ok(!status.tip.is_empty()
            && !self.is_ancestor(&mirror, &status.tip, &status.base_head)?
            && self.on_remote(target, &mirror, &status.tip)?)
    }

    /// Changed and untracked files of a copy made by an earlier version, through the server's git dir for
    /// it. Submodules are not entered: their `.git` is the CLI's.
    fn changes(&self, copy: &CopyGit) -> Result<Vec<String>, Refusal> {
        let args = [
            "status",
            "--porcelain=v1",
            "--untracked-files=all",
            "--ignore-submodules=all",
        ];
        let run = self.run_copy(copy, &args)?;
        if !run.ok() {
            return Err(refuse("git", first_line(&run.err)));
        }
        // The porcelain lines as git wrote them: a code may start with a space (` M`), so nothing is trimmed
        // before the `XY ` is cut off, and a name keeps every character of it.
        Ok(run
            .out
            .lines()
            .filter(|line| !line.starts_with("!! "))
            .map(|line| line.get(3..).unwrap_or_default().to_owned())
            .collect())
    }

    /// The tree of `ours` merged with `theirs`, or the conflicting files. Writes objects only, no ref.
    fn merge(
        &self,
        mirror: &Path,
        ours: &str,
        theirs: &str,
    ) -> Result<Result<String, Vec<String>>, Refusal> {
        let run = self.run(
            mirror,
            Reach::Local,
            &[
                "merge-tree",
                "--write-tree",
                "--allow-unrelated-histories",
                "--name-only",
                "--no-messages",
                ours,
                theirs,
            ],
        )?;
        let mut lines = run.out.lines();
        let tree = lines.next().unwrap_or_default().trim().to_owned();
        match run.code {
            Some(0) => Ok(Ok(tree)),
            Some(1) => Ok(Err(lines
                .filter(|l| !l.is_empty())
                .take(MAX_LISTED)
                .map(str::to_owned)
                .collect())),
            _ => Err(refuse("git", first_line(&run.err))),
        }
    }
}

/// A config value the server's `init` writes: a boolean or a number (empty is `true`).
fn plain_value(value: &str) -> bool {
    value.is_empty()
        || value.parse::<i64>().is_ok()
        || matches!(
            value.to_ascii_lowercase().as_str(),
            "true" | "false" | "yes" | "no" | "on" | "off"
        )
}

/// Beside a mirror `<folder>.git`: the fingerprint of its config and the owner's note that it changed.
fn config_notes(mirror_rel: &Path) -> (PathBuf, PathBuf) {
    let name = mirror_rel
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let beside = mirror_rel.parent().unwrap_or(Path::new(""));
    (
        beside.join(format!("{name}.config-sha256")),
        beside.join(format!("{name}.config-changed")),
    )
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
