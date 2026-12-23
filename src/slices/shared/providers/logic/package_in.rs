//! F91, the other computer: the ship's package of a task (the head's name, then a pack) becomes the
//! task's copy there, and what the agent committed goes back as a bundle. The folder is the agent's to
//! write, so Git runs in it only inside the boundary, as at the hand-in. A copy that stands already is
//! never overwritten: its branch goes forward when it can, else the ship's head stays beside it as
//! `refs/ship/task-<id>` for the agent to merge.

use super::super::super::Lent;
use super::super::task_copy::{self, Copies};
use super::hand_in::{Confine, GIT, MAX_BUNDLE, bundled, head_of};
use super::{Lanes, lanes_root};
use app_platform::operations::OperationError;
use serde_json::{Value, json};
use std::path::Path;

/// What stands in the task's `mail` folder: the ship's package, the work's bundle for the ship with its
/// head's name, and the mark that nothing in the copy is left uncommitted.
const PACKAGE: &str = "package";
const BUNDLE: &str = "bundle";
const HEAD: &str = "head";
const CLEAN: &str = "clean";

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
    confine: Confine,
) -> Result<(), &'static str> {
    for stale in [BUNDLE, HEAD, CLEAN] {
        if mail.exists(stale) {
            mail.remove_file(stale).map_err(|_| "storage")?;
        }
    }
    let package = mail.read(PACKAGE).map_err(|_| "no_copy")?;
    apply(copy, home, task, &package, confine).await
}

/// After the turn: what is new goes to `mail` for the ship, and whether anything stays uncommitted.
pub(in super::super) async fn give(
    copy: &Lent,
    mail: &Lent,
    home: &Path,
    task: &str,
    confine: Confine,
) -> Result<(), &'static str> {
    let store = |name: &str, bytes: &[u8]| mail.write(name, bytes, 0o600).map_err(|_| "storage");
    // Never a mark of an earlier look: the folder goes by it.
    if mail.exists(CLEAN) {
        mail.remove_file(CLEAN).map_err(|_| "storage")?;
    }
    if let Some((bundle, commit)) = hand_up(copy, home, task, confine).await? {
        store(BUNDLE, &bundle)?;
        store(HEAD, commit.as_bytes())?;
    }
    if clean(copy, home, confine).await? {
        store(CLEAN, b"")?;
    }
    Ok(())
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
        let root = lanes_root().map_err(|_| "storage")?;
        let name = format!("{}-{}", super::hand_in::HOME, task_copy::new_token());
        root.create_dir_all(&name, 0o700).map_err(|_| "storage")?;
        let home = root.path().join(&name);
        let confine = self.git_of();
        let done = if after {
            give(copy, &mail, &home, task, confine).await
        } else {
            take(copy, &mail, &home, task, confine).await
        };
        let _ = root.remove_dir_all(&name);
        done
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
    confine: Confine,
    args: &[&str],
    input: Vec<u8>,
) -> Result<Vec<u8>, &'static str> {
    let git = super::super::super::resources()
        .program(None, &GIT)
        .ok()
        .flatten()
        .ok_or("git_unavailable")?;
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
    let (program, line) = confine(copy, home, &git, &line)?;
    bundled(&program, &line, home, input, MAX_BUNDLE).await
}

/// The package into the copy.
pub(in super::super) async fn apply(
    copy: &Lent,
    home: &Path,
    task: &str,
    package: &[u8],
    confine: Confine,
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
    let new = have(copy).is_none();
    let none = Vec::new;
    if new {
        let name = format!("task-{task}");
        git(
            copy,
            home,
            confine,
            &["init", "-q", "--template=", "-b", &name],
            none(),
        )
        .await?;
    }
    let pack = package[line + 1..].to_vec();
    git(copy, home, confine, &["index-pack", "--stdin"], pack).await?;
    if new {
        // The head alone came: it is where this copy's history starts.
        copy.write(".git/shallow", format!("{head}\n").as_bytes(), 0o600)
            .map_err(|_| "storage")?;
        git(copy, home, confine, &["update-ref", &branch, head], none()).await?;
        git(copy, home, confine, &["reset", "-q", "--hard"], none()).await?;
    }
    git(copy, home, confine, &["update-ref", &ship, head], none()).await?;
    // Last: a copy without it is made again from the start.
    copy.write(SHIP_HEAD, format!("{head}\n").as_bytes(), 0o600)
        .map_err(|_| "storage")?;
    if !new {
        let _ = git(
            copy,
            home,
            confine,
            &["merge", "-q", "--ff-only", head],
            none(),
        )
        .await;
    }
    Ok(())
}

/// What the copy's branch has and the ship's head has not, as a bundle and its head; `None`: nothing.
pub(in super::super) async fn hand_up(
    copy: &Lent,
    home: &Path,
    task: &str,
    confine: Confine,
) -> Result<Option<(Vec<u8>, String)>, &'static str> {
    let branch = format!("refs/heads/task-{task}");
    let not = format!("^refs/ship/task-{task}");
    let new = git(
        copy,
        home,
        confine,
        &["rev-list", "-n1", &branch, &not],
        Vec::new(),
    )
    .await?;
    if new.is_empty() {
        return Ok(None);
    }
    let args = ["bundle", "create", "--quiet", "-", &branch, &not];
    let bundle = git(copy, home, confine, &args, Vec::new()).await?;
    let commit = head_of(&bundle, task).ok_or("bundle_failed")?;
    Ok(Some((bundle, commit)))
}

/// Nothing in the copy is left uncommitted.
pub(in super::super) async fn clean(
    copy: &Lent,
    home: &Path,
    confine: Confine,
) -> Result<bool, &'static str> {
    let args = ["status", "--porcelain"];
    Ok(git(copy, home, confine, &args, Vec::new())
        .await?
        .is_empty())
}

#[cfg(test)]
#[path = "../tests/package_in_tests.rs"]
mod tests;
