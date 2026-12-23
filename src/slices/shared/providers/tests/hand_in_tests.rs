//! Decision B, the lane's side: after the executor's work turn the task's branch of the agent's clone goes
//! to task-copies as a bundle that Git made inside the proven boundary (enter → confine → git). Without
//! the boundary nothing is made and nothing is asked. task-copies is a stand-in here; local Git only.
use super::*;
use app_core::access::Principal;
use app_platform::operations::OperationError;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock};

type Scene = super::super::super::super::TempDir;
type Copies = super::super::super::task_copy::Copies;

/// One folder of this process for every test here: `copy-<task>`, `lane-<task>`, `outbox-<task>`.
fn shared() -> &'static Scene {
    static SCENE: OnceLock<Scene> = OnceLock::new();
    SCENE.get_or_init(|| {
        super::super::super::super::ensure_catalog();
        super::super::super::super::resources()
            .temp("hand-in")
            .unwrap()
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

/// The marks task-copies keeps: (task, turn's token).
static MARKS: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

fn marks(task: &str) -> Vec<String> {
    MARKS
        .lock()
        .unwrap()
        .iter()
        .filter(|(t, _)| t == task)
        .map(|(_, k)| k.clone())
        .collect()
}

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

fn never_open(_: &Principal, _: &str, _: Value) -> Result<Lent, OperationError> {
    panic!("the outbox was asked for without a boundary")
}

fn never_call(_: &Principal, _: &str, _: Value) -> Result<Value, OperationError> {
    panic!("task-copies was asked to take work without a boundary")
}

/// No boundary here: the hand-in stops before anything is made or asked.
fn no_boundary(
    _: &Lent,
    _: &Path,
    _: &Path,
    _: &[String],
) -> Result<(PathBuf, Vec<String>), &'static str> {
    Err("boundary_unavailable")
}

/// The test's stand-in for the proven boundary: the same entry into the lent copy, Git as it is (no
/// Landlock or namespaces on this machine).
fn entered_only(
    copy: &Lent,
    _: &Path,
    git: &Path,
    args: &[String],
) -> Result<(PathBuf, Vec<String>), &'static str> {
    let mut line = copy
        .enter(git, args)
        .map_err(|_| "unsafe_path")?
        .into_iter()
        .map(|piece| piece.into_string().map_err(|_| "unsafe_path"));
    let program = line.next().ok_or("unsafe_path")??;
    Ok((PathBuf::from(program), line.collect::<Result<_, _>>()?))
}

fn files_of(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// Without the proven boundary no bundle is made, task-copies is not asked (no outbox, no accept_work),
/// and the clone is as it was.
#[tokio::test]
async fn without_the_boundary_nothing_is_made_and_nothing_is_asked() {
    let (copy, lane, path, head) = prepared("hb-none");
    let before = files_of(&path);
    let copies = Copies {
        path_of: never_path_of,
        open: never_open,
        call: never_call,
    };
    let done = run(&copy, &lane, HOME, "mira", "hb-none", &copies, no_boundary).await;
    assert_eq!(done.err(), Some("boundary_unavailable"));
    assert_eq!(files_of(&path), before);
    assert_eq!(git(&path, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(&path, &["status", "--porcelain"]), "");
    assert!(files_of(&shared().path().join("outbox-hb-none")).is_empty());
    assert!(asked("hb-none").is_empty());
}

/// Inside the boundary the task's branch is bundled into the outbox lent to the work turn, and handed in
/// at exactly its head as the member; the clone gets nothing of it. The same head again is `unchanged`.
#[tokio::test]
async fn the_branch_is_bundled_into_the_outbox_and_handed_in_at_its_head() {
    let (copy, lane, path, head) = prepared("hb-work");
    let copies = Copies {
        path_of: never_path_of,
        open,
        call,
    };
    let done = run(&copy, &lane, HOME, "mira", "hb-work", &copies, entered_only)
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

    let again = run(&copy, &lane, HOME, "mira", "hb-work", &copies, entered_only)
        .await
        .unwrap();
    assert_eq!(again.outcome, "unchanged");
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
    let done = run(
        &copy,
        &lane,
        HOME,
        "mira",
        "hb-large",
        &copies,
        entered_only,
    )
    .await
    .unwrap();
    assert_eq!(
        (done.outcome, done.commit),
        ("taken".to_owned(), head.clone())
    );
    HAVE.lock().unwrap().push(("hb-same".into(), head));
    git(&path, &["branch", "task-hb-same"]);
    shared().sub_create("outbox-hb-same", 0o700).unwrap();
    let same = run(&copy, &lane, HOME, "mira", "hb-same", &copies, entered_only)
        .await
        .unwrap();
    assert_eq!(same.outcome, "taken");
}

/// Only the executor's work turn on a task hands in: the reviewer's turn and a turn without a task never.
#[test]
fn only_the_executors_work_turn_hands_in() {
    assert!(due(&json!({ "taskId": "t1", "taskTurn": "work" })));
    assert!(due(&json!({ "taskId": "t1" })), "work is the default turn");
    assert!(!due(&json!({ "taskId": "t1", "taskTurn": "review" })));
    assert!(!due(&json!({ "message": "hello" })));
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
        answer(Err("boundary_unavailable")),
        json!({ "outcome": "refused", "reason": "boundary_unavailable" })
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
    let mut seen = vec!["boundary_unavailable", "bundle_too_large"];
    for reason in ["no_room", "repository_changed", "busy", "forbidden"] {
        let task = format!("hb-refuse-{reason}");
        let (copy, lane, _, _) = prepared(&task);
        let done = run(&copy, &lane, HOME, "mira", &task, &copies, entered_only).await;
        assert_eq!(done.err(), Some(reason), "{task}");
        seen.push(reason);
    }
    // task-copies said something that is no answer of its: nothing is taken for sure.
    let (copy, lane, _, _) = prepared("hb-odd");
    let done = run(&copy, &lane, HOME, "mira", "hb-odd", &copies, entered_only).await;
    assert_eq!(done.err(), Some("copies_unavailable"));
    seen.push("copies_unavailable");
    // A copy whose Git makes no bundle of the task's branch.
    let scene = shared();
    for part in ["copy", "lane", "outbox"] {
        scene.sub_create(format!("{part}-hb-nogit"), 0o700).unwrap();
    }
    let copy = scene.lend("copy-hb-nogit").unwrap();
    let lane = scene.sub("lane-hb-nogit").unwrap();
    let done = run(
        &copy,
        &lane,
        HOME,
        "mira",
        "hb-nogit",
        &copies,
        entered_only,
    )
    .await;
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

// ---- The lane: a retry without a CLI turn, and a mark no lane holds -------------------------

type Rig = super::super::tests::Rig;

fn lanes_over(copies: Copies, confine: Confine) -> super::super::Lanes {
    super::super::Lanes::over_hand_in(copies, confine)
}

fn ops(task: &str) -> Vec<String> {
    asked(task).into_iter().map(|(op, _, _)| op).collect()
}

/// Liza B (captain, 2): the hand-in again, without a CLI turn: while the lane's turn runs it is `busy`;
/// a refusal leaves the clone's commit where it was, and the retry takes it. The CLI is never asked, and
/// the lane (and the turn's mark) stays until it stops.
#[tokio::test]
async fn a_hand_in_again_takes_what_the_clone_holds_without_a_cli_turn() {
    let rig = Rig::new("hand-in-again");
    let copies = Copies {
        path_of: never_path_of,
        open,
        call,
    };
    let lanes = lanes_over(copies, entered_only);
    let (copy, _, _, head) = prepared("hb-once-live");
    let work = super::super::TaskWork {
        task: "hb-once-live".into(),
        dir: copy,
        token: "0".repeat(32),
        picture: None,
    };
    let (lane, _) = lanes
        .ensure_in(&rig.target, "mira", rig.spec(), Some(work))
        .await
        .unwrap();
    let before = rig.count();
    {
        let _running = lane.turn.lock().await;
        assert_eq!(
            lanes.hand_in_again("mira", "hb-once-live").await,
            json!({ "outcome": "refused", "reason": "busy" })
        );
    }
    assert!(ops("hb-once-live").is_empty(), "asked while the turn ran");
    assert_eq!(
        lanes.hand_in_again("mira", "hb-once-live").await,
        json!({ "outcome": "refused", "reason": "no_room" })
    );
    assert_eq!(
        lanes.hand_in_again("mira", "hb-once-live").await,
        json!({ "outcome": "taken", "commit": head })
    );
    assert_eq!(rig.count(), before, "the CLI was asked");
    assert!(!ops("hb-once-live").contains(&"end_turn".to_owned()));
    assert!(!ops("hb-once-live").contains(&"open_copy".to_owned()));
    drop(lane);
    lanes.close_task("mira", "hb-once-live").await;
    assert_eq!(
        ops("hb-once-live").last().map(String::as_str),
        Some("end_turn")
    );
}

/// With no lane of the task left (it stopped), the retry opens the copy as the work turn, hands in, and
/// ends that turn: its mark does not outlive it.
#[tokio::test]
async fn a_hand_in_again_without_a_lane_opens_the_copy_and_ends_its_turn() {
    let copies = Copies {
        path_of: never_path_of,
        open,
        call,
    };
    let lanes = lanes_over(copies, entered_only);
    let (copy, _, _, head) = prepared("hb-again");
    drop(copy);
    assert_eq!(
        lanes.hand_in_again("mira", "hb-again").await,
        json!({ "outcome": "taken", "commit": head })
    );
    assert_eq!(
        ops("hb-again"),
        [
            "open_copy",
            "head",
            "open_outbox",
            "accept_work",
            "end_turn"
        ]
    );
    let lanes = lanes_over(copies, no_boundary);
    let (copy, _, _, _) = prepared("hb-again-none");
    drop(copy);
    assert_eq!(
        lanes.hand_in_again("mira", "hb-again-none").await,
        json!({ "outcome": "refused", "reason": "boundary_unavailable" })
    );
    assert_eq!(ops("hb-again-none"), ["open_copy", "end_turn"]);
}

/// A Docker installation is the workspace of whoever it runs: there the hand-in's Git runs as the agent's
/// CLI runs, with no boundary of its own and no question about its seat. Outside one, as before.
#[tokio::test]
async fn in_a_container_work_is_handed_in_without_a_boundary() {
    let copies = Copies {
        path_of: never_path_of,
        open,
        call,
    };
    let crew = |agent: &str| {
        json!({
            "subscriptions": [{ "id": "s", "profileId": "p", "machineId": "local", "enabled": true }],
            "members": [{ "id": agent, "kind": "agent", "subscriptionId": "s" }],
        })
    };
    for (task, boxed, assigned, taken) in [
        ("hb-boxed", true, "mira", true),
        ("hb-boxed-other", true, "kai", true),
        ("hb-unboxed", false, "mira", false),
    ] {
        let crew = crew(assigned);
        let lanes = lanes_over(copies, no_boundary).with_crew(move || Some(crew.clone()));
        let lanes = if boxed { lanes.containerised() } else { lanes };
        let (copy, _, _, head) = prepared(task);
        drop(copy);
        let expected = if taken {
            json!({ "outcome": "taken", "commit": head })
        } else {
            json!({ "outcome": "refused", "reason": "boundary_unavailable" })
        };
        assert_eq!(lanes.hand_in_again("mira", task).await, expected, "{task}");
    }
}

/// Liza B (captain, 3): a turn that opened the copy (and so marked it) ends its mark when no lane holds the
/// task after it: refused before the lane, or a lane that did not start. A live lane keeps it until it
/// stops.
#[tokio::test]
async fn a_mark_no_lane_holds_ends_with_the_turn() {
    let rig = Rig::new("hand-in-unheld");
    let copies = Copies {
        path_of: never_path_of,
        open,
        call,
    };
    let lanes = lanes_over(copies, no_boundary);
    // Refused before any lane (pause, busy, not allowed, the CLI's options).
    lanes.end_unheld("mira", "hb-unheld", &"1".repeat(32)).await;
    assert_eq!(ops("hb-unheld"), ["end_turn"]);

    // A lane that did not start: its copy is no longer the folder lent.
    let (copy, _, path, _) = prepared("hb-nostart");
    std::fs::rename(&path, shared().path().join("moved-hb-nostart")).unwrap();
    std::fs::create_dir(&path).unwrap();
    let work = super::super::TaskWork {
        task: "hb-nostart".into(),
        dir: copy,
        token: "0".repeat(32),
        picture: None,
    };
    let refused = lanes
        .ensure_in(&rig.target, "mira", rig.spec(), Some(work))
        .await
        .err();
    assert!(refused.is_some());
    lanes
        .end_unheld("mira", "hb-nostart", &"0".repeat(32))
        .await;
    assert_eq!(ops("hb-nostart"), ["end_turn"]);

    // A live lane holds it: nothing now, the end comes with the lane.
    let (copy, _, _, _) = prepared("hb-held");
    let work = super::super::TaskWork {
        task: "hb-held".into(),
        dir: copy,
        token: "0".repeat(32),
        picture: None,
    };
    let (lane, _) = lanes
        .ensure_in(&rig.target, "mira", rig.spec(), Some(work))
        .await
        .unwrap();
    drop(lane);
    lanes.end_unheld("mira", "hb-held", &"0".repeat(32)).await;
    assert!(ops("hb-held").is_empty());
    lanes.close_task("mira", "hb-held").await;
    assert_eq!(ops("hb-held"), ["end_turn"]);
}

/// Whether task-copies was asked `op` for `task` within a while (a step spawned when a future went).
async fn asked_soon(task: &str, op: &str) -> bool {
    for _ in 0..40 {
        if ops(task).iter().any(|o| o == op) {
            return true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    false
}

/// Liza B (captain, 3): the client goes between the opening of the copy and the lane's start, and the
/// turn's future is dropped: its mark ends all the same (the opening's guard). A live lane of the task
/// keeps its own mark until it stops (H2b: the dropped turn's token is its own, never the lane's).
#[tokio::test]
async fn a_turn_dropped_after_opening_the_copy_ends_its_mark() {
    let rig = Rig::new("hand-in-dropped");
    let copies = Copies {
        path_of: never_path_of,
        open,
        call,
    };
    let lanes = lanes_over(copies, no_boundary);
    let turn = |task: &'static str| {
        let lanes = lanes.clone();
        async move {
            let mut opening = lanes.opening();
            // D1: the guard holds the turn before its opening of the copy, so a future dropped during
            // the opening ends the mark too.
            let token = opening.mark("mira", task);
            MARKS.lock().unwrap().push((task.to_owned(), token));
            std::future::pending::<()>().await;
            opening.end().await;
        }
    };
    let cut = std::time::Duration::from_millis(50);
    let foreign = "f".repeat(32);
    MARKS
        .lock()
        .unwrap()
        .push(("hb-dropped".to_owned(), foreign.clone()));
    assert!(tokio::time::timeout(cut, turn("hb-dropped")).await.is_err());
    assert!(
        asked_soon("hb-dropped", "end_turn").await,
        "the mark stayed"
    );
    assert_eq!(ops("hb-dropped"), ["end_turn"]);
    assert_eq!(
        marks("hb-dropped"),
        [foreign],
        "another turn's mark went, or this one stayed"
    );

    let (copy, _, _, _) = prepared("hb-dropped-held");
    let work = super::super::TaskWork {
        task: "hb-dropped-held".into(),
        dir: copy,
        token: "0".repeat(32),
        picture: None,
    };
    let (lane, _) = lanes
        .ensure_in(&rig.target, "mira", rig.spec(), Some(work))
        .await
        .unwrap();
    drop(lane);
    let held = "0".repeat(32);
    MARKS
        .lock()
        .unwrap()
        .push(("hb-dropped-held".to_owned(), held.clone()));
    assert!(
        tokio::time::timeout(cut, turn("hb-dropped-held"))
            .await
            .is_err()
    );
    assert!(asked_soon("hb-dropped-held", "end_turn").await);
    assert_eq!(
        marks("hb-dropped-held"),
        [held],
        "the live lane's mark ended"
    );
    lanes.close_task("mira", "hb-dropped-held").await;
    assert!(marks("hb-dropped-held").is_empty());
}

/// The test's boundary that looks at Git's home: empty when Git comes, and left with a file of its own,
/// which no other hand-in may see.
static HOMES: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn peeking(
    copy: &Lent,
    home: &Path,
    git: &Path,
    args: &[String],
) -> Result<(PathBuf, Vec<String>), &'static str> {
    let seen = std::fs::read_dir(home).map(Iterator::count).unwrap_or(0);
    assert_eq!(
        seen, 0,
        "Git's home held something of another hand-in: {home:?}"
    );
    std::fs::write(home.join("left-behind"), "x").unwrap();
    HOMES.lock().unwrap().push(home.to_path_buf());
    entered_only(copy, home, git, args)
}

/// Liza H1 (F65): a hand-in without a lane gets a home of its own (writable inside the boundary), empty
/// when it begins and gone when it ends: two hand-ins of different tasks see nothing of each other.
#[tokio::test]
async fn each_hand_in_without_a_lane_has_a_home_of_its_own_and_leaves_none() {
    let copies = Copies {
        path_of: never_path_of,
        open,
        call,
    };
    let lanes = lanes_over(copies, peeking);
    for task in ["hb-home-1", "hb-home-2"] {
        let (copy, _, _, _) = prepared(task);
        drop(copy);
        assert_eq!(lanes.hand_in_again("mira", task).await["outcome"], "taken");
    }
    let homes = HOMES.lock().unwrap().clone();
    assert_eq!(homes.len(), 2);
    assert_ne!(homes[0], homes[1], "one home for both");
    for home in homes {
        assert!(!home.exists(), "{home:?} stayed");
    }
}

/// Liza H2 (F65): turn A opened the copy and its lane is not up yet; a hand-in again meanwhile (no lane)
/// opens the copy as a turn of its own and ends only that: A's mark stays until A ends.
#[tokio::test]
async fn a_hand_in_again_beside_a_starting_turn_leaves_that_turns_mark() {
    let copies = Copies {
        path_of: never_path_of,
        open,
        call,
    };
    let lanes = lanes_over(copies, entered_only);
    let (copy, _, _, _) = prepared("hb-h2");
    drop(copy);
    let mut opening = lanes.opening();
    let a = opening.mark("mira", "hb-h2");
    let ready = super::super::super::task_copy::Ready {
        task: "hb-h2".into(),
        agent: "mira".into(),
    };
    drop(super::super::super::task_copy::folder(open, &ready, &a).unwrap());
    assert_eq!(marks("hb-h2"), std::slice::from_ref(&a));
    assert_eq!(
        lanes.hand_in_again("mira", "hb-h2").await["outcome"],
        "taken"
    );
    assert_eq!(
        marks("hb-h2"),
        std::slice::from_ref(&a),
        "the hand-in again ended turn A's mark"
    );
    opening.end().await;
    assert!(marks("hb-h2").is_empty());
}

/// A second folder of a task's copy (the copy made again): a lane that served the first one is started
/// anew in it.
fn copy_again(task: &str) -> Lent {
    let scene = shared();
    let name = format!("copy-{task}-again");
    scene.sub_create(&name, 0o700).unwrap();
    scene.lend(name).unwrap()
}

/// Liza H2b (F65): every turn has a token of its own. A turn that restarts the task's lane (its copy made
/// again, the right lost) keeps its own mark: the old lane's stop ends only the old lane's token, and the
/// new lane goes on under the turn's.
#[tokio::test]
async fn a_turn_that_restarts_the_lane_keeps_its_own_mark() {
    let rig = Rig::new("hand-in-restart");
    let copies = Copies {
        path_of: never_path_of,
        open,
        call,
    };
    let lanes = lanes_over(copies, no_boundary);
    let (copy, _, _, _) = prepared("hb-restart");
    let old = "1".repeat(32);
    MARKS
        .lock()
        .unwrap()
        .push(("hb-restart".to_owned(), old.clone()));
    let work = super::super::TaskWork {
        task: "hb-restart".into(),
        dir: copy,
        token: old.clone(),
        picture: None,
    };
    let (first, _) = lanes
        .ensure_in(&rig.target, "mira", rig.spec(), Some(work))
        .await
        .unwrap();
    // The next turn: a new token, the copy opened with it, and the lane started anew in another folder.
    let mut opening = lanes.opening();
    let new = opening.mark("mira", "hb-restart");
    assert_ne!(new, old, "the turn took the lane's token");
    MARKS
        .lock()
        .unwrap()
        .push(("hb-restart".to_owned(), new.clone()));
    let work = super::super::TaskWork {
        task: "hb-restart".into(),
        dir: copy_again("hb-restart"),
        token: new.clone(),
        picture: None,
    };
    let (second, fresh) = lanes
        .ensure_in(&rig.target, "mira", rig.spec(), Some(work))
        .await
        .unwrap();
    assert!(fresh && !Arc::ptr_eq(&first, &second));
    drop((first, second));
    assert_eq!(
        marks("hb-restart"),
        std::slice::from_ref(&new),
        "the turn's own mark went with the old lane"
    );
    opening.end().await;
    assert_eq!(
        marks("hb-restart"),
        [new],
        "the new lane's turn lost its mark"
    );
    lanes.close_task("mira", "hb-restart").await;
    assert!(marks("hb-restart").is_empty());
}

/// Liza H2b: a turn that goes on in the live lane gives it its new token; the lane's earlier mark ends only
/// after that. One mark stays, never the old one alone.
#[tokio::test]
async fn a_turn_in_the_live_lane_hands_it_the_new_token_and_the_old_mark_goes() {
    let rig = Rig::new("hand-in-adopt");
    let copies = Copies {
        path_of: never_path_of,
        open,
        call,
    };
    let lanes = lanes_over(copies, no_boundary);
    let (_, _, _, _) = prepared("hb-adopt");
    let old = "2".repeat(32);
    MARKS
        .lock()
        .unwrap()
        .push(("hb-adopt".to_owned(), old.clone()));
    let lend = || shared().lend("copy-hb-adopt").unwrap();
    let work = super::super::TaskWork {
        task: "hb-adopt".into(),
        dir: lend(),
        token: old.clone(),
        picture: None,
    };
    let (first, _) = lanes
        .ensure_in(&rig.target, "mira", rig.spec(), Some(work))
        .await
        .unwrap();
    let mut opening = lanes.opening();
    let new = opening.mark("mira", "hb-adopt");
    MARKS
        .lock()
        .unwrap()
        .push(("hb-adopt".to_owned(), new.clone()));
    assert!(marks("hb-adopt").len() <= 2);
    let work = super::super::TaskWork {
        task: "hb-adopt".into(),
        dir: lend(),
        token: new.clone(),
        picture: None,
    };
    let (again, fresh) = lanes
        .ensure_in(&rig.target, "mira", rig.spec(), Some(work))
        .await
        .unwrap();
    assert!(!fresh && Arc::ptr_eq(&first, &again));
    drop((first, again));
    assert_eq!(marks("hb-adopt"), std::slice::from_ref(&new));
    opening.end().await;
    assert_eq!(marks("hb-adopt"), [new]);
    lanes.close_task("mira", "hb-adopt").await;
    assert!(marks("hb-adopt").is_empty());
}

/// The boundary's own temporary folder (`<copy>/.tmp`, made by the platform's confine): this test's makes
/// it, empty for `hb-tmp`, with a file in it for `hb-tmp-full`.
fn making_tmp(
    copy: &Lent,
    home: &Path,
    git: &Path,
    args: &[String],
) -> Result<(PathBuf, Vec<String>), &'static str> {
    let tmp = copy.path().join(".tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    if copy.path().ends_with("copy-hb-tmp-full") {
        std::fs::write(tmp.join("left"), "x").unwrap();
    }
    entered_only(copy, home, git, args)
}

/// Liza: after Git, the hand-in takes away the boundary's `.tmp` it left in the clone, when it is empty and
/// was not there before; never what is in it, never one that was there already.
#[tokio::test]
async fn the_hand_in_takes_away_only_the_empty_tmp_its_boundary_left() {
    let copies = Copies {
        path_of: never_path_of,
        open,
        call,
    };
    for (task, stays) in [("hb-tmp", false), ("hb-tmp-full", true)] {
        let (copy, lane, path, _) = prepared(task);
        let done = run(&copy, &lane, HOME, "mira", task, &copies, making_tmp).await;
        assert!(done.is_ok(), "{task}: {done:?}");
        assert_eq!(path.join(".tmp").exists(), stays, "{task}");
    }
    let (copy, lane, path, _) = prepared("hb-tmp-before");
    std::fs::create_dir(path.join(".tmp")).unwrap();
    let done = run(
        &copy,
        &lane,
        HOME,
        "mira",
        "hb-tmp-before",
        &copies,
        making_tmp,
    )
    .await;
    assert!(done.is_ok());
    assert!(
        path.join(".tmp").is_dir(),
        "a .tmp that was there before went"
    );
}
