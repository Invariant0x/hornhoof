//! F91, the other computer: the ship's package becomes the task's copy, and the work goes up as a bundle of
//! what is new. Git runs only as entered into the lent folder, the way the lane runs it.
use super::*;
use std::path::{Path, PathBuf};
use std::process::Command;

type Scene = super::super::super::super::TempDir;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=Tester",
            "-c",
            "user.email=tester@example.test",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn commit(dir: &Path, file: &str) -> String {
    std::fs::write(dir.join(file), "work\n").unwrap();
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", file]);
    git(dir, &["rev-parse", "HEAD"])
}

/// What task-copies sends with `have`: the head's name, then a pack.
fn package(ship: &Path, have: Option<&str>) -> Vec<u8> {
    let head = git(ship, &["rev-parse", "task-t1"]);
    let not = have.map(|have| format!("^{have}"));
    let mut list = vec!["rev-list", "--objects"];
    match &not {
        Some(not) => list.extend([head.as_str(), not]),
        None => list.extend(["--no-walk", head.as_str()]),
    }
    let objects = git(ship, &list);
    let file = ship.join(".git/objects-list");
    std::fs::write(&file, format!("{objects}\n")).unwrap();
    let pack = Command::new("git")
        .arg("-C")
        .arg(ship)
        .args(["pack-objects", "-q", "--stdout"])
        .stdin(std::fs::File::open(&file).unwrap())
        .output()
        .unwrap();
    assert!(pack.status.success());
    let mut out = format!("{head}\n").into_bytes();
    out.extend(pack.stdout);
    out
}

/// The same of a ship whose repository is its own: the base and every branch, with their history.
fn own_package(ship: &Path) -> Vec<u8> {
    let head = git(ship, &["rev-parse", "task-t1"]);
    let format = "--format=%(objectname) %(refname)";
    let heads = git(ship, &["for-each-ref", format, "refs/heads"]);
    let objects = git(ship, &["rev-list", "--objects", "--all"]);
    let file = ship.join(".git/objects-list");
    std::fs::write(&file, format!("{objects}\n")).unwrap();
    let pack = Command::new("git")
        .arg("-C")
        .arg(ship)
        .args(["pack-objects", "-q", "--stdout"])
        .stdin(std::fs::File::open(&file).unwrap())
        .output()
        .unwrap();
    assert!(pack.status.success());
    let mut out = format!("{head}\nbase main\n{heads}\n\n").into_bytes();
    out.extend(pack.stdout);
    out
}

fn scene(name: &str) -> (Scene, PathBuf, PathBuf, Lent) {
    super::super::super::super::ensure_catalog();
    let scene = super::super::super::super::resources().temp(name).unwrap();
    for part in ["ship", "copy", "home"] {
        scene.sub_create(part, 0o700).unwrap();
    }
    let ship = scene.path().join("ship");
    git(&ship, &["init", "-q", "-b", "task-t1"]);
    commit(&ship, "old.txt");
    commit(&ship, "a.txt");
    let copy = scene.path().join("copy");
    let lent = scene.lend("copy").unwrap();
    (scene, ship, copy, lent)
}

#[tokio::test]
async fn a_package_becomes_the_copy_and_only_new_work_goes_up() {
    let (scene, ship, copy, lent) = scene("package-in");
    let home = scene.path().join("home");
    let head = git(&ship, &["rev-parse", "HEAD"]);
    apply(&lent, &home, "t1", &package(&ship, None))
        .await
        .unwrap();
    assert!(copy.join("a.txt").is_file());
    assert_eq!(git(&copy, &["rev-list", "--count", "HEAD"]), "1");
    assert_eq!(have(&lent), Some(head.clone()));
    assert!(hand_up(&lent, &home, "t1").await.unwrap().is_none());

    let work = commit(&copy, "b.txt");
    let (bundle, at) = hand_up(&lent, &home, "t1").await.unwrap().unwrap();
    assert_eq!(at, work);
    let file = scene.path().join("up.bundle");
    std::fs::write(&file, &bundle).unwrap();
    git(&ship, &["fetch", "-q", file.to_str().unwrap(), "task-t1"]);
    git(&ship, &["merge", "-q", "--ff-only", "FETCH_HEAD"]);
    assert!(clean(&lent, &home).await.unwrap());
    std::fs::write(copy.join("draft.txt"), "not committed\n").unwrap();
    assert!(!clean(&lent, &home).await.unwrap());

    // The ship's branch goes on: the copy follows it, and what was not committed stays.
    let next = commit(&ship, "c.txt");
    apply(&lent, &home, "t1", &package(&ship, Some(&work)))
        .await
        .unwrap();
    assert_eq!(git(&copy, &["rev-parse", "HEAD"]), next);
    assert!(copy.join("draft.txt").is_file());
}

#[tokio::test]
async fn a_joined_computer_gets_the_base_and_the_branches_and_folds_them() {
    let (scene, ship, copy, lent) = scene("package-own");
    let home = scene.path().join("home");
    git(&ship, &["branch", "main"]);
    git(&ship, &["switch", "-q", "-c", "task-other", "main"]);
    commit(&ship, "other.txt");
    git(&ship, &["switch", "-q", "task-t1"]);
    apply(&lent, &home, "t1", &own_package(&ship))
        .await
        .unwrap();
    assert!(hand_up(&lent, &home, "t1").await.unwrap().is_none());

    git(&copy, &["fetch", "-q", "origin"]);
    git(
        &copy,
        &["merge", "-q", "--no-ff", "-m", "fold", "origin/task-other"],
    );
    git(&copy, &["push", "-q", "origin", "HEAD:main"]);
    let (bundle, at) = hand_up(&lent, &home, "t1").await.unwrap().unwrap();
    assert_eq!(at, git(&copy, &["rev-parse", "HEAD"]));
    let file = scene.path().join("up.bundle");
    std::fs::write(&file, &bundle).unwrap();
    let file = file.to_str().unwrap();
    git(&ship, &["fetch", "-q", file, "main"]);
    assert_eq!(git(&ship, &["rev-parse", "FETCH_HEAD"]), at);
}

#[tokio::test]
async fn a_copy_that_went_its_own_way_keeps_its_work() {
    let (scene, ship, copy, lent) = scene("package-apart");
    let home = scene.path().join("home");
    let head = git(&ship, &["rev-parse", "HEAD"]);
    apply(&lent, &home, "t1", &package(&ship, None))
        .await
        .unwrap();
    let mine = commit(&copy, "mine.txt");
    let theirs = commit(&ship, "theirs.txt");
    apply(&lent, &home, "t1", &package(&ship, Some(&head)))
        .await
        .unwrap();
    assert_eq!(git(&copy, &["rev-parse", "HEAD"]), mine);
    assert_eq!(git(&copy, &["rev-parse", "refs/ship/task-t1"]), theirs);
}

/// A copy left on another branch: the ship's new commits come to the task's branch, and that one stays.
#[tokio::test]
async fn a_copy_left_on_main_gets_the_ships_commits_on_the_tasks_branch() {
    let (scene, ship, copy, lent) = scene("package-main");
    let home = scene.path().join("home");
    git(&ship, &["branch", "main"]);
    let main = git(&ship, &["rev-parse", "main"]);
    apply(&lent, &home, "t1", &own_package(&ship))
        .await
        .unwrap();
    git(&copy, &["switch", "-q", "main"]);
    let next = commit(&ship, "c.txt");
    apply(&lent, &home, "t1", &own_package(&ship))
        .await
        .unwrap();
    assert_eq!(git(&copy, &["rev-parse", "main"]), main);
    assert_eq!(git(&copy, &["rev-parse", "task-t1"]), next);
    assert_eq!(git(&copy, &["symbolic-ref", "HEAD"]), "refs/heads/main");
}

/// The server went down before the copy was marked as made: the next turn makes it again.
#[tokio::test]
async fn a_copy_whose_making_was_torn_is_made_again() {
    let (scene, ship, copy, lent) = scene("package-torn");
    let home = scene.path().join("home");
    git(&ship, &["branch", "main"]);
    let head = git(&ship, &["rev-parse", "HEAD"]);
    let package = own_package(&ship);
    apply(&lent, &home, "t1", &package).await.unwrap();
    std::fs::remove_file(copy.join(SHIP_HEAD)).unwrap();
    apply(&lent, &home, "t1", &package).await.unwrap();
    assert_eq!(have(&lent), Some(head));
    git(&copy, &["fetch", "-q", "origin"]);
}

/// `git gc`, its own run after a commit too, moves the refs into `packed-refs`: the copy is still the one
/// that stands, and the next package takes nothing from it.
#[tokio::test]
async fn a_copy_with_packed_refs_is_not_taken_for_a_new_one() {
    let (scene, ship, copy, lent) = scene("package-packed");
    let home = scene.path().join("home");
    let head = git(&ship, &["rev-parse", "HEAD"]);
    apply(&lent, &home, "t1", &package(&ship, None))
        .await
        .unwrap();
    let mine = commit(&copy, "mine.txt");
    std::fs::write(copy.join("a.txt"), "not committed\n").unwrap();
    git(&copy, &["pack-refs", "--all"]);
    commit(&ship, "theirs.txt");
    apply(&lent, &home, "t1", &package(&ship, Some(&head)))
        .await
        .unwrap();
    assert_eq!(git(&copy, &["rev-parse", "HEAD"]), mine);
    let left = std::fs::read_to_string(copy.join("a.txt")).unwrap();
    assert_eq!(left, "not committed\n");
}

/// The mail: the package is read from it, and after the turn the bundle and the mark of uncommitted work
/// stand in it; the next turn starts with neither.
#[tokio::test]
async fn the_mail_brings_the_package_and_takes_the_work() {
    let (scene, ship, copy, lent) = scene("package-mail");
    let home = scene.path().join("home");
    scene.sub_create("mail", 0o700).unwrap();
    let mail = scene.lend("mail").unwrap();
    mail.write("package", &package(&ship, None), 0o600).unwrap();
    take(&lent, &mail, &home, "t1").await.unwrap();
    give(&lent, &mail, &home, "t1").await.unwrap();
    assert!(!mail.exists("bundle") && mail.exists("clean"));
    let work = commit(&copy, "b.txt");
    std::fs::write(copy.join("draft.txt"), "x").unwrap();
    give(&lent, &mail, &home, "t1").await.unwrap();
    assert!(!mail.exists("clean"));
    assert_eq!(mail.read_to_string("head").unwrap(), work);
    assert_eq!(head_of(&mail.read("bundle").unwrap(), "t1"), Some(work));
    take(&lent, &mail, &home, "t1").await.unwrap();
    assert!(!mail.exists("bundle") && !mail.exists("clean"));
}

/// The machine's word that the task is the ship's survives the reading of the request: without it the turn
/// asks this computer's own task-copies, which knows no such task.
#[tokio::test]
async fn the_reading_of_a_chat_keeps_the_word_that_the_task_is_the_ships() {
    let request = serde_json::json!({"expectedProfile":"main","agentId":"peer_1","message":"Hi",
        "taskId":"t1","taskTurn":"work","received":true});
    let (_, read) = super::super::super::accept_chat(request)
        .await
        .ok()
        .unwrap();
    assert_eq!(
        (&read["received"], &read["taskId"]),
        (&true.into(), &"t1".into())
    );
}

/// A computer the ship put out sends the task's branch: what the copy holds off it is not put on the task.
#[tokio::test]
async fn the_copy_stands_on_main() {
    let (scene, ship, copy, lent) = scene("package-left");
    let home = scene.path().join("home");
    scene.sub_create("mail", 0o700).unwrap();
    let mail = scene.lend("mail").unwrap();
    git(&ship, &["branch", "main"]);
    apply(&lent, &home, "t1", &own_package(&ship))
        .await
        .unwrap();
    let work = commit(&copy, "b.txt");
    git(&copy, &["switch", "-q", "main"]);
    leave_in(&lent, &mail, &home, "t1").await.unwrap();
    assert_eq!(mail.read_to_string("head").unwrap(), work);
    assert!(mail.exists("clean"));

    std::fs::write(copy.join("draft.txt"), "not committed\n").unwrap();
    leave_in(&lent, &mail, &home, "t1").await.unwrap();
    assert!(!mail.exists("clean"), "the copy stays");
    assert_eq!(git(&copy, &["rev-parse", "task-t1"]), work);

    git(&copy, &["switch", "-q", "task-t1"]);
    leave_in(&lent, &mail, &home, "t1").await.unwrap();
    assert!(mail.exists("clean"));
    let sent = mail.read_to_string("head").unwrap();
    assert_eq!(git(&copy, &["rev-parse", &format!("{sent}^")]), work);
}

/// The folder goes by the mark: a commit on another branch, or a stash, goes up with nothing and keeps it.
#[tokio::test]
async fn a_copy_with_work_off_the_tasks_branch_is_not_let_go() {
    let (scene, ship, copy, lent) = scene("package-off");
    let home = scene.path().join("home");
    scene.sub_create("mail", 0o700).unwrap();
    let mail = scene.lend("mail").unwrap();
    git(&ship, &["branch", "main"]);
    git(&ship, &["switch", "-q", "-c", "task-other", "main"]);
    commit(&ship, "other.txt");
    git(&ship, &["switch", "-q", "task-t1"]);
    apply(&lent, &home, "t1", &own_package(&ship))
        .await
        .unwrap();
    // What the ship gave is no work of this computer.
    git(&copy, &["fetch", "-q", "origin"]);
    give(&lent, &mail, &home, "t1").await.unwrap();
    assert!(mail.exists("clean"));

    std::fs::write(copy.join("a.txt"), "stashed\n").unwrap();
    git(&copy, &["stash", "-q"]);
    give(&lent, &mail, &home, "t1").await.unwrap();
    assert!(!mail.exists("clean"), "a stash");
    git(&copy, &["stash", "drop", "-q"]);

    git(&copy, &["switch", "-q", "-c", "design"]);
    commit(&copy, "design.txt");
    git(&copy, &["push", "-q", "origin", "design"]);
    git(&copy, &["switch", "-q", "task-t1"]);
    give(&lent, &mail, &home, "t1").await.unwrap();
    assert!(!mail.exists("clean"), "another branch");
}
