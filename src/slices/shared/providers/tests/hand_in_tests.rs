//! Decision B, the lane's side: after the executor's work turn the task's branch of the agent's clone goes
//! to task-copies as a bundle that Git made entered into the copy. task-copies is a stand-in here; local Git only.
use super::*;
use app_core::access::Principal;
use app_platform::operations::OperationError;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};

type Scene = super::super::super::TempDir;
type Copies = super::super::task_copy::Copies;

/// One folder of this process for every test here: `copy-<task>`, `lane-<task>`, `outbox-<task>`.
fn shared() -> &'static Scene {
    static SCENE: OnceLock<Scene> = OnceLock::new();
    SCENE.get_or_init(|| {
        super::super::super::ensure_catalog();
        super::super::super::resources().temp("hand-in").unwrap()
    })
}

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

/// The agent's clone as task-copies makes it (branch `task-<task>`, no remote), with one commit of
/// work, lent; the lane's folder; the head.
fn prepared(task: &str) -> (Lent, Dir, PathBuf, String) {
    let scene = shared();
    for part in ["copy", "lane", "outbox"] {
        scene.sub_create(format!("{part}-{task}"), 0o700).unwrap();
    }
    let copy = scene.path().join(format!("copy-{task}"));
    git(
        &copy,
        &["init", "-q", "--template=", "-b", &format!("task-{task}")],
    );
    std::fs::write(copy.join("work.txt"), "work\n").unwrap();
    git(&copy, &["add", "-A"]);
    git(&copy, &["commit", "-q", "-m", "Work"]);
    let head = git(&copy, &["rev-parse", "HEAD"]);
    (
        scene.lend(format!("copy-{task}")).unwrap(),
        scene.sub(format!("lane-{task}")).unwrap(),
        copy,
        head,
    )
}

static MARKS: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

/// What task-copies was asked: (operation, member, input).
static ASKED: Mutex<Vec<(String, String, Value)>> = Mutex::new(Vec::new());

fn asked(task: &str) -> Vec<(String, String, Value)> {
    ASKED
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, _, input)| input["taskId"] == task)
        .cloned()
        .collect()
}

fn note(who: &Principal, op: &str, input: &Value) {
    assert!(
        !who.owner,
        "the lane asks as the member, never as the owner"
    );
    let member = app_platform::documents::crew_actor(who)
        .unwrap_or_default()
        .to_owned();
    ASKED
        .lock()
        .unwrap()
        .push((op.to_owned(), member, input.clone()));
}

/// task-copies' `open_outbox` and `open_copy`: the task's outbox and copy of the scene, for the work turn
/// only.
fn open(who: &Principal, op: &str, input: Value) -> Result<Lent, OperationError> {
    note(who, op, &input);
    assert_eq!(input["taskTurn"], "work");
    let task = input["taskId"].as_str().unwrap_or_default();
    let folder = match op {
        "open_outbox" => "outbox",
        "open_copy" => {
            // H2: every opening names its turn, and the copy keeps a mark per token.
            let token = input["turnToken"].as_str().unwrap_or_default();
            assert!(token.len() == 32 && token.bytes().all(|b| b.is_ascii_hexdigit()));
            MARKS
                .lock()
                .unwrap()
                .push((task.to_owned(), token.to_owned()));
            "copy"
        }
        other => panic!("task-copies was asked to open {other}"),
    };
    shared()
        .lend(format!("{folder}-{task}"))
        .map_err(|_| OperationError::Internal)
}

/// The heads the mirror has: (task, commit).
static HAVE: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

/// task-copies' `head`, `accept_work` and `end_turn`: a commit of a task it already took is `unchanged`. The
/// tasks `hb-refuse-<reason>` are refused so; `hb-once` is `no_room` the first time; `hb-odd` gets an
/// answer that is none of task-copies'.
fn call(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    note(who, op, &input);
    match op {
        "accept_work" => {
            assert_eq!(input["taskTurn"], "work");
            let task = input["taskId"].as_str().unwrap_or_default().to_owned();
            let commit = input["commit"].as_str().unwrap_or_default().to_owned();
            match task.as_str() {
                "hb-refuse-no_room" => return Err(OperationError::Invalid("no_room")),
                "hb-refuse-repository_changed" => {
                    return Err(OperationError::Invalid("repository_changed"));
                }
                "hb-refuse-busy" => return Err(OperationError::Invalid("busy")),
                "hb-refuse-forbidden" => return Err(OperationError::Forbidden),
                "hb-odd" => return Ok(json!({ "outcome": "maybe" })),
                _ => {}
            }
            static TAKEN: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
            static ONCE: Mutex<Vec<String>> = Mutex::new(Vec::new());
            if task.starts_with("hb-once") {
                let mut once = ONCE.lock().unwrap();
                if !once.contains(&task) {
                    once.push(task.clone());
                    return Err(OperationError::Invalid("no_room"));
                }
            }
            let mut taken = TAKEN.lock().unwrap();
            let outcome = if taken.contains(&(task.clone(), commit.clone())) {
                "unchanged"
            } else {
                taken.push((task, commit.clone()));
                "taken"
            };
            Ok(json!({ "outcome": outcome, "commit": commit }))
        }
        "head" => {
            let task = input["taskId"].as_str().unwrap_or_default();
            Ok(match HAVE.lock().unwrap().iter().find(|(t, _)| t == task) {
                Some((_, commit)) => json!({ "outcome": "ready", "commit": commit }),
                None => json!({ "outcome": "refused", "reason": "no_copy" }),
            })
        }
        "end_turn" => {
            let task = input["taskId"].as_str().unwrap_or_default();
            let token = input["turnToken"].as_str().expect("the turn's token");
            MARKS
                .lock()
                .unwrap()
                .retain(|(t, k)| !(t == task && k == token));
            Ok(json!({ "outcome": "ended" }))
        }
        other => panic!("task-copies was asked {other}"),
    }
}

fn never_path_of(_: &Principal, _: &str, _: Value) -> Result<Value, OperationError> {
    panic!("the hand-in asked path_of")
}

/// The task's branch is bundled into the outbox lent to the work turn, and handed in
/// at exactly its head as the member; the clone gets nothing of it. The same head again is `unchanged`.
#[tokio::test]
async fn the_branch_is_bundled_into_the_outbox_and_handed_in_at_its_head() {
    let (copy, lane, path, head) = prepared("hb-work");
    let copies = Copies {
        path_of: never_path_of,
        open,
        call,
    };
    let done = run(&copy, &lane, HOME, "mira", "hb-work", &copies)
        .await
        .unwrap();
    assert_eq!(
        (done.outcome.as_str(), done.commit.as_str()),
        ("taken", head.as_str())
    );
    let bundle = shared().path().join("outbox-hb-work/task-hb-work.bundle");
    let heads = git(&path, &["bundle", "list-heads", bundle.to_str().unwrap()]);
    assert_eq!(heads, format!("{head} refs/heads/task-hb-work"));
    assert_eq!(
        git(&path, &["status", "--porcelain"]),
        "",
        "the clone got a file"
    );
    let ops: Vec<(String, String)> = asked("hb-work")
        .into_iter()
        .map(|(op, member, _)| (op, member))
        .collect();
    assert_eq!(
        ops,
        [
            ("head".to_owned(), "mira".to_owned()),
            ("open_outbox".to_owned(), "mira".to_owned()),
            ("accept_work".to_owned(), "mira".to_owned())
        ]
    );
    let accepted = &asked("hb-work")[2].2;
    assert_eq!(
        *accepted,
        json!({ "taskId": "hb-work", "taskTurn": "work", "commit": head })
    );

    let again = run(&copy, &lane, HOME, "mira", "hb-work", &copies)
        .await
        .unwrap();
    assert_eq!(again.outcome, "unchanged");
}

/// The mirror's head is a colleague's push the copy never saw: the whole branch is bundled instead.
#[tokio::test]
async fn a_head_the_copy_does_not_have_does_not_stop_the_hand_in() {
    let (copy, lane, _, head) = prepared("hb-unseen");
    HAVE.lock()
        .unwrap()
        .push(("hb-unseen".into(), "a".repeat(40)));
    let copies = Copies {
        path_of: never_path_of,
        open,
        call,
    };
    let handed = run(&copy, &lane, HOME, "mira", "hb-unseen", &copies)
        .await
        .unwrap();
    assert_eq!(handed.commit, head);
}

/// A repository whose history is larger than a hand-in may be: the work of the task alone is handed in,
/// and a branch with nothing new is still answered.
#[tokio::test]
async fn a_large_history_does_not_stop_the_hand_in() {
    let (copy, lane, path, _) = prepared("hb-large");
    // 2 MiB that do not compress, in a commit the mirror has; then one line of work.
    let mut state = 1u64;
    let large: Vec<u8> = (0..2 << 20)
        .map(|_| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (state >> 56) as u8
        })
        .collect();
    std::fs::write(path.join("large.bin"), large).unwrap();
    git(&path, &["add", "-A"]);
    git(&path, &["commit", "-q", "-m", "History"]);
    git(
        &path,
        &["commit", "-q", "--allow-empty", "-m", "Head of the mirror"],
    );
    let have = git(&path, &["rev-parse", "HEAD"]);
    HAVE.lock().unwrap().push(("hb-large".into(), have.clone()));
    std::fs::write(path.join("work.txt"), "work\nand one line\n").unwrap();
    git(&path, &["commit", "-q", "-a", "-m", "One line"]);
    let head = git(&path, &["rev-parse", "HEAD"]);
    let copies = Copies {
        path_of: never_path_of,
        open,
        call,
    };
    let done = run(&copy, &lane, HOME, "mira", "hb-large", &copies)
        .await
        .unwrap();
    assert_eq!(
        (done.outcome, done.commit),
        ("taken".to_owned(), head.clone())
    );
    HAVE.lock().unwrap().push(("hb-same".into(), head));
    git(&path, &["branch", "task-hb-same"]);
    shared().sub_create("outbox-hb-same", 0o700).unwrap();
    let same = run(&copy, &lane, HOME, "mira", "hb-same", &copies)
        .await
        .unwrap();
    assert_eq!(same.outcome, "taken");
}

/// The commit handed in is the one the bundle names for the task's branch, named once.
#[test]
fn the_bundle_names_the_tasks_branch_once() {
    let a = "a".repeat(40);
    let b = "b".repeat(40);
    let one = format!("# v2 git bundle\n{a} refs/heads/task-x\n\nPACK");
    assert_eq!(head_of(one.as_bytes(), "x"), Some(a.clone()));
    let v3 =
        format!("# v3 git bundle\n@object-format=sha1\n-{b} base\n{a} refs/heads/task-x\n\nPACK");
    assert_eq!(head_of(v3.as_bytes(), "x"), Some(a.clone()));
    let twice = format!("# v2 git bundle\n{a} refs/heads/task-x\n{b} refs/heads/task-x\n\nPACK");
    assert_eq!(head_of(twice.as_bytes(), "x"), None);
    let other = format!("# v2 git bundle\n{a} refs/heads/task-y\n\nPACK");
    assert_eq!(head_of(other.as_bytes(), "x"), None);
    assert_eq!(head_of(b"not a bundle", "x"), None);
}

/// What the turn's answer says of its hand-in (`handIn` of `contract/chat-response.json`): taken or
/// unchanged at a commit, or refused with the reason.
#[test]
fn the_hand_in_answer_is_taken_unchanged_or_refused_with_its_reason() {
    let taken = HandedIn {
        outcome: "taken".into(),
        commit: "c".repeat(40),
    };
    assert_eq!(
        answer(Ok(taken)),
        json!({ "outcome": "taken", "commit": "c".repeat(40) })
    );
    assert_eq!(
        answer(Err("busy")),
        json!({ "outcome": "refused", "reason": "busy" })
    );
}

/// Each refusal of a hand-in is its own reason, and the contract of the answer names every one.
#[tokio::test]
async fn each_refusal_of_a_hand_in_says_its_reason() {
    let copies = Copies {
        path_of: never_path_of,
        open,
        call,
    };
    let mut seen = vec!["bundle_too_large"];
    for reason in ["no_room", "repository_changed", "busy", "forbidden"] {
        let task = format!("hb-refuse-{reason}");
        let (copy, lane, _, _) = prepared(&task);
        let done = run(&copy, &lane, HOME, "mira", &task, &copies).await;
        assert_eq!(done.err(), Some(reason), "{task}");
        seen.push(reason);
    }
    // task-copies said something that is no answer of its: nothing is taken for sure.
    let (copy, lane, _, _) = prepared("hb-odd");
    let done = run(&copy, &lane, HOME, "mira", "hb-odd", &copies).await;
    assert_eq!(done.err(), Some("copies_unavailable"));
    seen.push("copies_unavailable");
    // A copy whose Git makes no bundle of the task's branch.
    let scene = shared();
    for part in ["copy", "lane", "outbox"] {
        scene.sub_create(format!("{part}-hb-nogit"), 0o700).unwrap();
    }
    let copy = scene.lend("copy-hb-nogit").unwrap();
    let lane = scene.sub("lane-hb-nogit").unwrap();
    let done = run(&copy, &lane, HOME, "mira", "hb-nogit", &copies).await;
    assert_eq!(done.err(), Some("bundle_failed"));
    seen.push("bundle_failed");
    assert!(
        asked("hb-nogit")
            .iter()
            .all(|(op, _, _)| op != "accept_work")
    );
    // A bundle past the limit is not kept, and the program is ended.
    let home = shared().path().join("lane-hb-nogit");
    let sh = Path::new("/bin/sh");
    let flood = ["-c".to_owned(), "head -c 3000 /dev/zero".to_owned()];
    assert_eq!(
        bundled(sh, &flood, &home, Vec::new(), 1000).await.err(),
        Some("bundle_too_large")
    );
    assert_eq!(
        bundled(sh, &flood, &home, Vec::new(), 4000)
            .await
            .map(|b| b.len()),
        Ok(3000)
    );

    let contract: Value =
        serde_json::from_str(include_str!("../contract/chat-response.json")).unwrap();
    let declared = &contract["handIn"]["reason"]["oneOf"];
    for reason in seen {
        assert!(
            declared.as_array().unwrap().iter().any(|r| r == reason),
            "{reason} is not declared"
        );
    }
}
