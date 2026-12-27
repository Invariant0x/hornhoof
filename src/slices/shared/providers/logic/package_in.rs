//! F91, the other computer: the ship's package of a task (the head's name, then a pack) becomes the
//! task's copy there, and what the agent committed goes back as a bundle. The folder is the agent's to
//! write, so Git runs in it only inside the boundary, as at the hand-in. A copy that stands already is
//! never overwritten: its branch goes forward when it can, else the ship's head stays beside it as
//! `refs/ship/task-<id>` for the agent to merge.

use super::super::super::Lent;
use super::super::task_copy::{self, Copies};
use super::hand_in::{GIT, MAX_BUNDLE, bundled, head_of, line_of};
use super::{Lanes, lanes_root};
use app_platform::operations::OperationError;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// What stands in the task's `mail` folder: the ship's package, the work's bundle for the ship with its
/// head's name, and the mark that the copy holds nothing the ship does not get.
const PACKAGE: &str = "package";
const BUNDLE: &str = "bundle";
const HEAD: &str = "head";
const CLEAN: &str = "clean";

/// In the copy of a task of the ship's own repository: what stands in for it, the copy's `origin`.
pub(super) const ORIGIN: &str = ".git/origin.git";

/// Git's arguments bringing the base the turn pushed into its `origin` into the copy's base, forward only.
/// Taken from the clone's own record of the push (`origin/<base>`): `origin` itself is written anew by any
/// package, a turn torn before its hand-up and begun again included.
fn pushed(base: &str) -> Vec<String> {
    let spec = format!("refs/remotes/origin/{base}:refs/heads/{base}");
    [
        "-c",
        "core.hooksPath=/dev/null",
        "-c",
        "core.fsmonitor=false",
        "fetch",
        "--quiet",
        "--no-tags",
        "--update-head-ok",
        ".",
        spec.as_str(),
    ]
    .map(str::to_owned)
    .to_vec()
}

/// In the copy, when the ship's repository is its own: the name of its base.
const SHIP_BASE: &str = ".git/ship-base";
/// The ref of the base as the ship last gave it: what it holds is no news from this computer.
const GIVEN_BASE: &str = "refs/ship/base";

/// In the copy: the ship's head it has last been given. A file of its own, since a ref does not stay in
/// one: `git gc` moves it into `packed-refs`. machines reads it for what the next package starts from.
const SHIP_HEAD: &str = ".git/ship-head";

/// The copies of a turn whose task is the ship's: no board and no record here, only the folders that
/// task-copies lends (`open_received`); the gates of the turn were the ship's.
pub(in super::super) fn received() -> Copies {
    Copies {
        path_of: |_, _, input| {
            let task = input["taskId"].as_str().unwrap_or_default();
            Ok(json!({ "outcome": "ready", "branch": format!("task-{task}") }))
        },
        open: |_, _, input| lend(&input, "copy"),
        // `head`, `end_turn`: there is no record to ask.
        call: |_, _, _| Ok(Value::Null),
    }
}

fn lend(input: &Value, part: &str) -> Result<Lent, OperationError> {
    let service = app_platform::documents::crew_principal("providers", "Providers");
    let input = json!({ "taskId": input["taskId"], "part": part });
    task_copy::copies_open(&service, "open_received", input)
}

/// Before the turn: the ship's package goes into the copy.
pub(in super::super) async fn take(
    copy: &Lent,
    mail: &Lent,
    home: &Path,
    task: &str,
) -> Result<(), &'static str> {
    for stale in [BUNDLE, HEAD, CLEAN] {
        if mail.exists(stale) {
            mail.remove_file(stale).map_err(|_| "storage")?;
        }
    }
    let package = mail.read(PACKAGE).map_err(|_| "no_copy")?;
    apply(copy, home, task, &package).await
}

/// After the turn: what is new goes to `mail` for the ship, and whether anything stays in the copy alone.
pub(in super::super) async fn give(
    copy: &Lent,
    mail: &Lent,
    home: &Path,
    task: &str,
) -> Result<(), &'static str> {
    let store = |name: &str, bytes: &[u8]| mail.write(name, bytes, 0o600).map_err(|_| "storage");
    // Never a mark of an earlier look: the folder goes by it.
    if mail.exists(CLEAN) {
        mail.remove_file(CLEAN).map_err(|_| "storage")?;
    }
    if let Some((bundle, commit)) = hand_up(copy, home, task).await? {
        store(BUNDLE, &bundle)?;
        store(HEAD, commit.as_bytes())?;
    }
    if clean(copy, home).await? && all_given(copy, home, task).await? {
        store(CLEAN, b"")?;
    }
    Ok(())
}

/// Whether every commit of the copy, a stash too, is the ship's already or goes up with the task's branch and
/// the base: one on another branch goes nowhere, and the copy that holds it stays.
async fn all_given(copy: &Lent, home: &Path, task: &str) -> Result<bool, &'static str> {
    let mut given = format!("^refs/heads/task-{task}\n^refs/ship/task-{task}\n");
    if let Ok(base) = copy.read_to_string(SHIP_BASE) {
        given.push_str(&format!("^refs/heads/{base}\n^{GIVEN_BASE}\n"));
    }
    let heads = copy.read_to_string(format!("{ORIGIN}/packed-refs"));
    for line in heads.unwrap_or_default().lines() {
        if let Some((commit, _)) = line.split_once(' ').filter(|(commit, _)| named(commit)) {
            given.push_str(&format!("^{commit}\n"));
        }
    }
    let other = ["rev-list", "-n1", "--all", "--stdin"];
    Ok(git(copy, home, &other, given.into_bytes())
        .await?
        .is_empty())
}

/// The ship put this computer out: what the copy of `task` has and the ship has not, uncommitted changes
/// too, is committed to the task's branch and put into `mail` as after a turn. No [`CLEAN`] mark: the copy
/// holds more than that, and stays.
pub(in super::super) async fn leave(task: &str) -> Result<(), &'static str> {
    let part = |part| lend(&json!({ "taskId": task }), part).map_err(|_| "copies_unavailable");
    let (copy, mail) = (part("copy")?, part("mail")?);
    for stale in [BUNDLE, HEAD, CLEAN] {
        if mail.exists(stale) {
            mail.remove_file(stale).map_err(|_| "storage")?;
        }
    }
    // Never made: nothing of anybody's is in it.
    if have(&copy).is_none() {
        return mail.write(CLEAN, b"", 0o600).map_err(|_| "storage");
    }
    let home = Home::new()?;
    leave_in(&copy, &mail, &home.path, task).await
}

pub(in super::super) async fn leave_in(
    copy: &Lent,
    mail: &Lent,
    home: &Path,
    task: &str,
) -> Result<(), &'static str> {
    commit_left(copy, home, task).await?;
    give(copy, mail, home, task).await
}

/// Everything uncommitted, onto the task's branch when the copy stands on it. A copy that stands elsewhere
/// (the base, after a merge) has a tree that is not the task's: nothing of it is put on the task.
async fn commit_left(copy: &Lent, home: &Path, task: &str) -> Result<(), &'static str> {
    let head = git(
        copy,
        home,
        &["rev-parse", "--symbolic-full-name", "HEAD"],
        Vec::new(),
    )
    .await?;
    let on_task = head.trim_ascii_end() == format!("refs/heads/task-{task}").as_bytes();
    if !on_task {
        return Ok(());
    }
    git(copy, home, &["add", "-A"], Vec::new()).await?;
    if clean(copy, home).await? {
        return Ok(());
    }
    let commit = [
        "-c",
        "user.name=Hornhoof",
        "-c",
        "user.email=hornhoof@localhost",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "-q",
        "-m",
        "Unfinished work of a disconnected computer",
    ];
    git(copy, home, &commit, Vec::new()).await.map(drop)
}

/// A home of Git's own, gone with its holder.
struct Home {
    root: super::super::super::Dir,
    name: String,
    path: PathBuf,
}

impl Home {
    fn new() -> Result<Self, &'static str> {
        let root = lanes_root().map_err(|_| "storage")?;
        let name = format!("{}-{}", super::hand_in::HOME, task_copy::new_token());
        root.create_dir_all(&name, 0o700).map_err(|_| "storage")?;
        let path = root.path().join(&name);
        Ok(Self { root, name, path })
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = self.root.remove_dir_all(&self.name);
    }
}

impl Lanes {
    /// [`take`] or (`after` the turn) [`give`] for a turn on a received task, with a home of Git's own.
    pub(in super::super) async fn received(
        &self,
        copy: &Lent,
        task: &str,
        after: bool,
    ) -> Result<(), &'static str> {
        let mail = lend(&json!({ "taskId": task }), "mail").map_err(|_| "copies_unavailable")?;
        let home = Home::new()?;
        if after {
            give(copy, &mail, &home.path, task).await
        } else {
            take(copy, &mail, &home.path, task).await
        }
    }
}

/// [`SHIP_HEAD`] as the copy says it; `None`: the copy is not made yet.
fn have(copy: &Lent) -> Option<String> {
    let text = copy.read_to_string(SHIP_HEAD).ok()?;
    Some(text.trim().to_owned()).filter(|commit| named(commit))
}

fn named(commit: &str) -> bool {
    commit.len() == 40
        && commit
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

async fn git(
    copy: &Lent,
    home: &Path,
    args: &[&str],
    input: Vec<u8>,
) -> Result<Vec<u8>, &'static str> {
    let line = [
        "-c",
        "core.hooksPath=/dev/null",
        "-c",
        "core.fsmonitor=false",
    ]
    .iter()
    .chain(args)
    .map(|piece| (*piece).to_owned())
    .collect::<Vec<_>>();
    entered(copy, home, &line, input).await
}

/// Git in the copy, inside the boundary, with a whole line of arguments.
async fn entered(
    copy: &Lent,
    home: &Path,
    line: &[String],
    input: Vec<u8>,
) -> Result<Vec<u8>, &'static str> {
    let git = super::super::super::resources()
        .program(None, &GIT)
        .ok()
        .flatten()
        .ok_or("git_unavailable")?;
    let (program, line) = line_of(copy.enter(&git, line))?;
    bundled(&program, &line, home, input, MAX_BUNDLE).await
}

/// The package into the copy.
pub(in super::super) async fn apply(
    copy: &Lent,
    home: &Path,
    task: &str,
    package: &[u8],
) -> Result<(), &'static str> {
    let line = package
        .iter()
        .position(|b| *b == b'\n')
        .ok_or("bad_package")?;
    let head = std::str::from_utf8(&package[..line])
        .ok()
        .filter(|head| named(head))
        .ok_or("bad_package")?;
    let branch = format!("refs/heads/task-{task}");
    let ship = format!("refs/ship/task-{task}");
    let (own, pack) = ship_repository(&package[line + 1..])?;
    let new = have(copy).is_none();
    let none = Vec::new;
    if new {
        let name = format!("task-{task}");
        git(
            copy,
            home,
            &["init", "-q", "--template=", "-b", &name],
            none(),
        )
        .await?;
    }
    git(copy, home, &["index-pack", "--stdin"], pack.to_vec()).await?;
    if new {
        // Without the ship's own repository the head alone came: it is where this copy's history starts.
        if own.is_none() {
            copy.write(".git/shallow", format!("{head}\n").as_bytes(), 0o600)
                .map_err(|_| "storage")?;
        }
        git(copy, home, &["update-ref", &branch, head], none()).await?;
        git(copy, home, &["reset", "-q", "--hard"], none()).await?;
    }
    git(copy, home, &["update-ref", &ship, head], none()).await?;
    if let Some((base, heads)) = own {
        stand_in(copy, home, base, heads, new).await?;
    }
    // Last: a copy without it is made again from the start.
    copy.write(SHIP_HEAD, format!("{head}\n").as_bytes(), 0o600)
        .map_err(|_| "storage")?;
    if !new {
        // The copy may stand on another branch: only the task's follows the ship's.
        let at = git(copy, home, &["symbolic-ref", "-q", "HEAD"], none()).await;
        let spec = format!("{ship}:{branch}");
        let follow: &[&str] = match at {
            Ok(at) if at.trim_ascii() == branch.as_bytes() => &["merge", "-q", "--ff-only", head],
            _ => &["fetch", "-q", "--no-tags", ".", &spec],
        };
        let _ = git(copy, home, follow, none()).await;
    }
    Ok(())
}

/// What a package says of the ship's own repository (its base and `<commit> <ref>` of every branch), and the
/// pack after it; a package of a ship whose repository has an address is the pack alone.
type Own<'a> = Option<(&'a str, &'a str)>;

fn ship_repository(rest: &[u8]) -> Result<(Own<'_>, &[u8]), &'static str> {
    if !rest.starts_with(b"base ") {
        return Ok((None, rest));
    }
    let end = rest
        .windows(2)
        .position(|w| w == b"\n\n")
        .ok_or("bad_package")?;
    let said = std::str::from_utf8(&rest[..end + 1]).map_err(|_| "bad_package")?;
    let (base, heads) = said.split_once('\n').ok_or("bad_package")?;
    let base = base
        .strip_prefix("base ")
        .filter(|base| app_core::git_ref::valid_branch(base))
        .ok_or("bad_package")?;
    Ok((Some((base, heads)), &rest[end + 2..]))
}

/// The ship's own repository as the package has it, put where the copy's `origin` reads it (a bare
/// repository that borrows the copy's objects): the ship itself is out of this computer's reach.
async fn stand_in(
    copy: &Lent,
    home: &Path,
    base: &str,
    heads: &str,
    new: bool,
) -> Result<(), &'static str> {
    let failed = |_| "storage";
    if !copy.exists(ORIGIN) {
        let args = ["init", "-q", "--bare", "--template=", ORIGIN];
        git(copy, home, &args, Vec::new()).await?;
        let alternates = format!("{ORIGIN}/objects/info/alternates");
        copy.write(alternates, b"../../objects\n", 0o600)
            .map_err(failed)?;
    }
    // A branch pushed there before would hide what the ship has now.
    let loose = format!("{ORIGIN}/refs/heads");
    if copy.exists(&loose) {
        copy.remove_dir_all(&loose).map_err(failed)?;
    }
    copy.write(format!("{ORIGIN}/packed-refs"), heads.as_bytes(), 0o600)
        .map_err(failed)?;
    copy.write(SHIP_BASE, base.as_bytes(), 0o600)
        .map_err(failed)?;
    let named = format!(" refs/heads/{base}");
    let commit = heads
        .lines()
        .find_map(|line| line.strip_suffix(&named))
        .ok_or("bad_package")?;
    git(copy, home, &["update-ref", GIVEN_BASE, commit], Vec::new()).await?;
    if new {
        let local = format!("refs/heads/{base}");
        git(copy, home, &["update-ref", &local, commit], Vec::new()).await?;
        // A making torn before its end may have named it already.
        let _ = git(copy, home, &["remote", "remove", "origin"], Vec::new()).await;
        git(copy, home, &["remote", "add", "origin", ORIGIN], Vec::new()).await?;
    }
    Ok(())
}

/// What the copy's branch has and the ship's head has not, as a bundle and its head; `None`: nothing.
pub(in super::super) async fn hand_up(
    copy: &Lent,
    home: &Path,
    task: &str,
) -> Result<Option<(Vec<u8>, String)>, &'static str> {
    let branch = format!("refs/heads/task-{task}");
    let base = copy
        .read_to_string(SHIP_BASE)
        .ok()
        .filter(|base| app_core::git_ref::valid_branch(base));
    // With the base beside it the ship's head goes again, so that the bundle always names the task's branch.
    let not = match &base {
        Some(base) => {
            // What the turn pushed into the base of its `origin` is the copy's base too, forward only.
            let _ = entered(copy, home, &pushed(base), Vec::new()).await;
            format!("^refs/ship/task-{task}^@")
        }
        None => format!("^refs/ship/task-{task}"),
    };
    let named = base.as_ref().map(|base| format!("refs/heads/{base}"));
    let refs: Vec<&str> = [Some(branch.as_str()), named.as_deref()]
        .into_iter()
        .flatten()
        .collect();
    let mut news = vec!["rev-list", "-n1"];
    news.extend(&refs);
    let since = format!("^refs/ship/task-{task}");
    news.push(&since);
    let given = format!("^{GIVEN_BASE}");
    if base.is_some() {
        news.push(&given);
    }
    if git(copy, home, &news, Vec::new()).await?.is_empty() {
        return Ok(None);
    }
    let mut args = vec!["bundle", "create", "--quiet", "-"];
    args.extend(&refs);
    args.push(&not);
    let bundle = git(copy, home, &args, Vec::new()).await?;
    let commit = head_of(&bundle, task).ok_or("bundle_failed")?;
    Ok(Some((bundle, commit)))
}

/// Nothing in the copy is left uncommitted.
pub(in super::super) async fn clean(copy: &Lent, home: &Path) -> Result<bool, &'static str> {
    let args = ["status", "--porcelain"];
    Ok(git(copy, home, &args, Vec::new()).await?.is_empty())
}

#[cfg(test)]
#[path = "../tests/package_in_tests.rs"]
mod tests;
