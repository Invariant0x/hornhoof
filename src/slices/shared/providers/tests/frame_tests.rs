//! F70: the picture of a phone's screen in a Claude line of a task. Its path is pasted by itself, then the text; the
//! line serves that one turn; the file, the session's journal and the CLI's cached copy of the picture go, also when
//! the turn is dropped or fails, at the next start of the line and at the start of the server. The CLI is the
//! stand-in of the lane tests, and the picture is made up.
use super::{Cli, Lanes, NativeLane, TaskWork, frame, tests::Rig};
use app_core::access::Principal;
use app_platform::operations::OperationError;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime},
};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nsynthetic picture";
const TOKEN: &str = "0123456789abcdef0123456789abcdef";
const GONE: &str = "11111111-2222-4333-8444-555555555555";
const OTHER: &str = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";

/// task-copies: a turn's mark ends without a word; nothing is lent through it.
fn quiet(_: &Principal, _: &str, _: Value) -> Result<Value, OperationError> {
    Ok(json!({}))
}

fn unlent(_: &Principal, _: &str, _: Value) -> Result<super::super::super::Lent, OperationError> {
    Err(OperationError::UnknownOperation)
}

struct Scene {
    rig: Rig,
    lanes: Lanes,
    folder: super::super::super::TempDir,
}

/// A task's copy (empty), as a lane finds it.
fn scene(name: &str) -> Scene {
    let rig = Rig::new(name);
    let folder = super::super::super::resources().temp(name).unwrap();
    folder.sub_create("copy", 0o700).unwrap();
    let lanes = Lanes::over_copies(super::super::task_copy::Copies {
        path_of: quiet,
        open: unlent,
        call: quiet,
    });
    Scene { rig, lanes, folder }
}

impl Scene {
    async fn lane(&self) -> (Arc<NativeLane>, bool) {
        let work = TaskWork {
            task: "tp".into(),
            dir: self.folder.lend("copy").unwrap(),
            token: TOKEN.into(),
            picture: None,
        };
        self.lanes
            .ensure_in(&self.rig.target, "mira", self.rig.spec(), Some(work))
            .await
            .unwrap()
    }

    /// The JSON lines the stand-in wrote in its home.
    fn lines(&self, name: &str) -> Vec<String> {
        std::fs::read_to_string(self.rig.target.home.join(name))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    /// Whether nothing is left of the turn of `lane`, waited for: no line, no file, no journal, no cached copy.
    async fn left_nothing(&self, lane: &NativeLane, journal: &Path) -> bool {
        for _ in 0..100 {
            let live = self
                .lanes
                .get_task(&self.rig.target.id, "mira", Cli::Claude, "tp")
                .await;
            if live.is_none()
                && !lane.work.exists(picture_of(lane.session()))
                && !lane.home_dir.exists(journal)
                && !cached(lane, lane.session())
            {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        false
    }
}

fn picture_of(session: &str) -> PathBuf {
    Path::new("frame").join(format!("{session}.png"))
}

/// Whether the CLI's cache under the line's TMPDIR has a folder of `session`.
fn cached(lane: &NativeLane, session: &str) -> bool {
    let tops = lane.own.list("").unwrap_or_default();
    tops.into_iter().any(|top| {
        let top = PathBuf::from(top.name);
        top.to_string_lossy().starts_with("claude-")
            && lane
                .own
                .list(&top)
                .unwrap_or_default()
                .into_iter()
                .any(|project| lane.own.exists(top.join(project.name).join(session)))
    })
}

#[tokio::test]
async fn a_turn_with_a_picture_pastes_its_path_alone_then_the_text_and_leaves_nothing_of_it() {
    let s = scene("frame-turn");
    let (lane, _) = s.lane().await;
    let line = s.lanes.one_turn("mira", "tp", TOKEN);
    let reply = lane.ask_with("ПОСМОТРИ на экран", Some(PNG)).await.unwrap();
    assert!(reply.contains("ответ"), "{reply}");
    let file = lane.work.path().join(picture_of(lane.session()));
    assert_eq!(s.lines("pictures.jsonl"), [file.to_string_lossy()]);
    assert_eq!(s.lines("prompts.jsonl"), ["\nПОСМОТРИ на экран"]);
    let standin: Value =
        serde_json::from_slice(&std::fs::read(s.rig.target.home.join("standin.json")).unwrap())
            .unwrap();
    let argv: Vec<&str> = standin["argv"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let at = argv.iter().position(|a| *a == "--add-dir").unwrap();
    assert_eq!(argv[at + 1], lane.work.path().to_string_lossy());
    assert!(argv.contains(&"--restricted"), "{argv:?}");
    let journal = lane.journal_path().unwrap();
    assert!(lane.home_dir.exists(&journal));
    assert!(cached(&lane, lane.session()));

    // The end of the turn: the line and all that holds the picture go; nothing is written into the copy.
    line.close().await;
    assert!(s.left_nothing(&lane, &journal).await);
    assert!(!lane.alive().await);
    assert_eq!(
        std::fs::read_dir(s.folder.path().join("copy"))
            .unwrap()
            .count(),
        0
    );

    // The next turn has a new line with a session of its own, and a turn with no picture keeps its line.
    let (next, fresh) = s.lane().await;
    assert!(fresh);
    assert_ne!(next.session(), lane.session());
    next.ask("дальше").await.unwrap();
    assert_eq!(s.lines("pictures.jsonl").len(), 1);
    s.lanes.one_turn("mira", "tp", TOKEN).close().await;
    assert!(next.alive().await);
    s.lanes.close_task("mira", "tp").await;
}

#[tokio::test]
async fn a_turn_with_a_picture_that_fails_or_is_dropped_leaves_nothing_of_it_either() {
    let s = scene("frame-lost");
    // The CLI answers with an error.
    let (lane, _) = s.lane().await;
    let line = s.lanes.one_turn("mira", "tp", TOKEN);
    assert!(lane.ask_with("LIMIT", Some(PNG)).await.is_err());
    let journal = lane.journal_path().unwrap();
    drop(line);
    assert!(s.left_nothing(&lane, &journal).await);

    // The request is dropped while the CLI works.
    let (lane, _) = s.lane().await;
    let (lanes, at_work) = (s.lanes.clone(), lane.clone());
    let turn = tokio::spawn(async move {
        let _line = lanes.one_turn("mira", "tp", TOKEN);
        at_work.ask_with("SLOW", Some(PNG)).await
    });
    for _ in 0..200 {
        if s.lines("prompts.jsonl").len() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(s.lines("prompts.jsonl").len(), 2);
    let journal = lane.journal_path().unwrap();
    turn.abort();
    assert!(s.left_nothing(&lane, &journal).await);
}

/// What a session left in `lane`'s home and TMPDIR, made up: its journal and the CLI's copy of the picture.
fn plant(s: &Scene, lane: &NativeLane, session: &str) -> (PathBuf, PathBuf) {
    let journal = s
        .rig
        .target
        .home
        .join("projects/made-up")
        .join(format!("{session}.jsonl"));
    std::fs::create_dir_all(journal.parent().unwrap()).unwrap();
    std::fs::write(&journal, "{}\n").unwrap();
    let copy = PathBuf::from("claude-1/made-up")
        .join(session)
        .join("images/1.png");
    lane.own.write(&copy, PNG, 0o600).unwrap();
    (journal, lane.own.path().join(copy))
}

#[tokio::test]
async fn what_a_stopped_server_left_on_a_line_goes_before_its_cli_starts_again() {
    let s = scene("frame-left");
    let (lane, _) = s.lane().await;
    let (journal, copy) = plant(&s, &lane, GONE);
    let (other_journal, other_copy) = plant(&s, &lane, OTHER);
    let history = s.rig.target.home.join("history.jsonl");
    std::fs::write(&history, "{}\n").unwrap();
    lane.work.write(picture_of(GONE), PNG, 0o600).unwrap();
    lane.work.write("frame/notes.png", PNG, 0o600).unwrap();
    lane.stop().await;

    let (next, fresh) = s.lane().await;
    assert!(fresh);
    assert!(!journal.exists() && !copy.exists());
    assert!(next.work.list("frame").unwrap().is_empty());
    assert!(other_journal.exists() && other_copy.exists() && history.exists());
    s.lanes.close_task("mira", "tp").await;
}

#[test]
fn the_start_of_the_server_clears_what_earlier_turns_left_and_not_a_later_one() {
    let rig = Rig::new("frame-start");
    let lanes = super::super::super::resources()
        .temp("frame-start-lanes")
        .unwrap();
    let journal = |session: &str| {
        let path = rig
            .target
            .home
            .join("projects/made-up")
            .join(format!("{session}.jsonl"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "{}\n").unwrap();
        path
    };
    let left = |lane: &str, session: &str| {
        let work = lanes
            .sub_create(Path::new(lane).join("work"), 0o700)
            .unwrap();
        work.write(picture_of(session), PNG, 0o600).unwrap();
        work.write(
            format!("claude-1/made-up/{session}/images/1.png"),
            PNG,
            0o600,
        )
        .unwrap();
        work
    };
    let (earlier, earlier_journal) = (left("one", GONE), journal(GONE));
    std::thread::sleep(Duration::from_millis(100));
    let started = SystemTime::now();
    std::thread::sleep(Duration::from_millis(100));
    let (later, later_journal) = (left("two", OTHER), journal(OTHER));
    let homes = [rig.target.home.clone()];

    // A home that is not in a granted folder: its journals cannot be looked at, so nothing is taken as cleared.
    frame::sweep_all(&lanes, &[PathBuf::from("/nowhere")], started);
    assert!(earlier.exists(picture_of(GONE)) && earlier_journal.exists());

    frame::sweep_all(&lanes, &homes, started);
    assert!(!earlier.exists(picture_of(GONE)) && !earlier_journal.exists());
    assert!(!earlier.exists(format!("claude-1/made-up/{GONE}")));
    assert!(later.exists(picture_of(OTHER)) && later_journal.exists());
    assert!(later.exists(format!("claude-1/made-up/{OTHER}")));
}
