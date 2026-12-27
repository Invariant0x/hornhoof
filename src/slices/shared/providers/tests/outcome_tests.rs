// F72: the outcome of a letter's turn, from what is kept and from the CLI's journal. No model and no real CLI:
// journals are written by hand or by the stand-in of the lane tests.
use super::super::super::replay::Begin;
use super::super::{Lanes, tests::Rig};
use super::*;
use serde_json::json;
use std::{
    fs,
    sync::atomic::{AtomicU64, Ordering},
    time::SystemTime,
};

const LETTER: &str = "Составь план найма: двух человек";
/// Before the turns of these journals, and before this installation marked anything.
const CREATED: u64 = 1_700_000_000_000;
const DAY: u64 = 24 * 60 * 60 * 1000;

struct Case {
    rig: Rig,
    replays: Replays,
    dir: super::super::super::super::TempDir,
}

impl Case {
    fn new(name: &str) -> Self {
        let rig = Rig::new(name);
        fs::create_dir_all(&rig.target.home).unwrap();
        let dir = super::super::super::super::resources()
            .temp(&format!("outcome-{name}"))
            .unwrap();
        let replays = Replays::in_dir(dir.try_clone().unwrap());
        Case { rig, replays, dir }
    }

    fn key(&self) -> String {
        replay::key(&self.rig.target.id, "mira", "plan:hire")
    }

    fn ask(&self, since: Option<u64>) -> Outcome {
        self.ask_on(&self.rig.target.id, since)
    }

    fn ask_on(&self, profile: &str, since: Option<u64>) -> Outcome {
        self.ask_of(profile, LETTER, since)
    }

    fn ask_of(&self, profile: &str, text: &str, since: Option<u64>) -> Outcome {
        let asked = Asked {
            agent: "mira",
            profile,
            request: "plan:hire",
            letter: replay::Letter::default(),
            text,
            since,
        };
        outcome(&self.replays, &asked, |id| {
            (id == self.rig.target.id).then(|| Target {
                id: self.rig.target.id.clone(),
                kind: self.rig.target.kind.clone(),
                home: self.rig.target.home.clone(),
            })
        })
    }

    /// The folder the agent's own line runs in.
    fn work(&self) -> String {
        lanes_root()
            .unwrap()
            .path()
            .join(lane_dir(&self.rig.target.id, "mira", Cli::Claude, None))
            .join("work")
            .to_string_lossy()
            .into_owned()
    }

    /// Writes a session's journal, last changed `quiet` seconds ago.
    fn journal(&self, session: &str, lines: &[String], quiet: u64) {
        let folder = self.rig.target.home.join("projects/made-up");
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join(format!("{session}.jsonl"));
        fs::write(&path, lines.concat()).unwrap();
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(quiet))
            .unwrap();
    }

    fn fresh(&self) -> super::super::super::replay::Guard {
        let Begin::Fresh(guard) = self.replays.begin(self.key()) else {
            panic!("not fresh")
        };
        guard
    }

    fn mark(&self, session: &str) {
        self.fresh()
            .sent(Some(Trace {
                session: session.into(),
                offset: 0,
            }))
            .unwrap();
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

fn line(v: Value) -> String {
    format!("{v}\n")
}

fn user(cwd: &str, letter: &str) -> String {
    line(
        json!({"type":"user","cwd":cwd,"timestamp":"2026-12-22T14:30:59.970Z",
        "message":{"role":"user","content":format!("SYSTEM: x\n\nUser: {letter}\nAssistant:")}}),
    )
}

fn said(kind: &str, text: &str, stop: Option<&str>) -> String {
    let mut block = json!({"type":kind});
    block[kind] = text.into();
    line(json!({"type":"assistant","message":{"id":"m1","content":[block],"stop_reason":stop}}))
}

fn ended() -> String {
    line(json!({"type":"system","subtype":"turn_duration"}))
}

/// The case of 22.12: Claude answered in full, the answer was lost to a 502, and nothing was marked. The
/// recorded journal of such a turn, its message and folder made this letter's.
#[tokio::test]
async fn a_letter_from_before_the_marks_is_answered_from_the_journal_of_its_line() {
    let case = Case::new("outcome-recorded");
    let mut lines: Vec<String> = include_str!("claude_355_turn.jsonl")
        .lines()
        .map(|l| format!("{l}\n"))
        .collect();
    let mut first: Value = serde_json::from_str(&lines[0]).unwrap();
    first["cwd"] = case.work().into();
    // The letter's instruction is a part of a longer question, as the client sends it.
    first["message"]["content"] =
        format!("SYSTEM: x\n\nUser: Вопрос капитана.\n{LETTER}\nОтветь JSON.\nAssistant:").into();
    lines[0] = line(first);
    case.journal("old-session", &lines, 0);
    // Without the time of its creation nothing is taken from a journal.
    assert_eq!(case.ask(None), Outcome::Unknown);
    let answered = Outcome::Answered("made-up text".into());
    assert_eq!(case.ask(Some(CREATED)), answered);
    // It is kept now: a repeat of the chat gets it and the model is not asked.
    assert!(
        matches!(case.replays.begin(case.key()), Begin::Done(reply) if reply == "made-up text")
    );
}

#[tokio::test]
async fn without_a_mark_anything_but_one_finished_turn_of_this_line_is_unknown() {
    let case = Case::new("outcome-unmarked");
    let work = case.work();
    let turn = |cwd: &str| {
        vec![
            user(cwd, LETTER),
            said("text", "готово", Some("end_turn")),
            ended(),
        ]
    };
    // Unfinished.
    case.journal("a", &[user(&work, LETTER)], 60);
    assert_eq!(case.ask(Some(CREATED)), Outcome::Unknown);
    // The same letter twice.
    case.journal("a", &turn(&work), 60);
    case.journal("b", &turn(&work), 60);
    assert_eq!(case.ask(Some(CREATED)), Outcome::Unknown);
    fs::remove_file(case.rig.target.home.join("projects/made-up/b.jsonl")).unwrap();
    // Another line of the profile does not count.
    case.journal("a", &turn("/elsewhere"), 60);
    assert_eq!(case.ask(Some(CREATED)), Outcome::Unknown);
    // A turn older than the letter is another one.
    case.journal("a", &turn(&work), 60);
    let later = chrono::DateTime::parse_from_rfc3339("2026-12-23T00:00:00Z")
        .unwrap()
        .timestamp_millis() as u64;
    fs::write(
        case.dir.path().join("replies/marking-since"),
        (later + 1).to_string(),
    )
    .unwrap();
    assert_eq!(case.ask(Some(later)), Outcome::Unknown);
    assert_eq!(case.ask(Some(CREATED)), Outcome::Answered("готово".into()));
}

/// A letter that was never sent gets no answer of a letter that contains its words, whenever it was made.
#[tokio::test]
async fn a_letter_never_sent_gets_no_answer_of_one_that_contains_it() {
    let case = Case::new("outcome-contained");
    case.journal(
        "a",
        &[
            user(&case.work(), "да, сделай"),
            said("text", "сделано", Some("end_turn")),
            ended(),
        ],
        60,
    );
    let me = &case.rig.target.id;
    // Handed over since this installation marks: nothing is on the disk, so it was not sent. No journal is read.
    let marked = case.replays.marking_since().unwrap();
    assert_eq!(case.ask_of(me, "да", Some(marked)), Outcome::NotSent);
    // Older than the marks: too short to be told apart by its words.
    assert_eq!(case.ask_of(me, "да", Some(CREATED)), Outcome::Unknown);
    assert_eq!(case.ask_of(me, "да", None), Outcome::Unknown);
    // Nothing was kept for it.
    assert!(matches!(case.replays.begin(case.key()), Begin::Fresh(_)));
}

#[tokio::test]
async fn a_marked_letter_is_settled_by_the_journal_after_its_mark() {
    let case = Case::new("outcome-marked");
    case.mark("s");
    // No trace at all.
    assert_eq!(case.ask(None), Outcome::Unknown);
    let asked = user("/any", LETTER);
    let thought = said("thinking", "", Some("end_turn"));
    // Still being written, then left unfinished.
    case.journal("s", &[asked.clone(), thought.clone()], 0);
    assert_eq!(case.ask(Some(now())), Outcome::Running);
    case.journal("s", &[asked.clone(), thought.clone()], 60);
    assert_eq!(case.ask(Some(now())), Outcome::Unknown);
    // A turn that ended without text, a text cut off without a stop, another person's message first, and an
    // answer that belongs to the next message.
    let answer = said("text", "готово", Some("end_turn"));
    for lines in [
        vec![asked.clone(), thought, ended()],
        vec![asked.clone(), said("text", "нача", None)],
        vec![user("/any", "другое"), answer.clone(), ended()],
        vec![
            asked.clone(),
            user("/any", "другое"),
            answer.clone(),
            ended(),
        ],
    ] {
        case.journal("s", &lines, 60);
        assert_eq!(case.ask(None), Outcome::Unknown, "{lines:?}");
    }
    // A final stop with its text and no record of the end.
    case.journal("s", &[asked, answer], 60);
    assert_eq!(case.ask(None), Outcome::Answered("готово".into()));
}

/// The program is given a note in place of each file line of the letter.
#[tokio::test]
async fn a_marked_letter_with_files_is_found_by_its_words_and_one_of_files_alone_by_their_notes() {
    let file = format!("[[hh-file:{}:5:image/png:a.png]]", "a".repeat(32));
    let note = "[attachment: attachments/a.png (image/png, 5 bytes)]";
    let answer = said("text", "готово", Some("end_turn"));
    for (name, words) in [
        ("files-words", format!("{LETTER}\n\n")),
        ("files-only", String::new()),
    ] {
        let case = Case::new(name);
        case.mark("s");
        let asked = user("/any", &format!("{words}{note}"));
        case.journal("s", &[asked, answer.clone(), ended()], 60);
        let letter = format!("{words}{file}");
        let found = case.ask_of(&case.rig.target.id, &letter, Some(now()));
        assert_eq!(found, Outcome::Answered("готово".into()), "{name}");
    }
}

/// The same lines after a restart: a letter that is not found would be sent and paid for again.
#[tokio::test]
async fn a_letter_beside_a_turn_of_the_clis_own_is_found_by_its_mark() {
    let note = line(
        json!({"type":"user","origin":{"kind":"task-notification"},"message":{"role":"user",
            "content":"<task-notification>made up</task-notification>"}}),
    );
    let queued = line(json!({"type":"attachment","cwd":"/any",
        "attachment":{"type":"queued_command","commandMode":"prompt","prompt":format!("User: {LETTER}")}}));
    let own = said("text", "свои слова", Some("end_turn"));
    let answer = said("text", "готово", Some("end_turn"));
    let asked = user("/any", LETTER);
    let before = vec![
        note.clone(),
        own.clone(),
        ended(),
        asked,
        answer.clone(),
        ended(),
    ];
    let inside = vec![note, own, queued, answer.clone(), ended()];
    // A line the owner typed into the viewer in the middle of the letter's turn does not cut it.
    let typed = line(json!({"type":"attachment",
        "attachment":{"type":"queued_command","commandMode":"prompt","prompt":"другое"}}));
    let beside = vec![user("/any", LETTER), typed, answer, ended()];
    for (name, lines) in [
        ("outcome-own-before", before),
        ("outcome-own-inside", inside),
        ("outcome-own-beside", beside),
    ] {
        let case = Case::new(name);
        case.mark("s");
        case.journal("s", &lines, 60);
        assert_eq!(case.ask(None), Outcome::Answered("готово".into()), "{name}");
    }
}

#[tokio::test]
async fn a_turn_that_runs_is_running_whatever_profile_is_asked() {
    let case = Case::new("outcome-running");
    let _guard = case.fresh();
    assert_eq!(case.ask(Some(now())), Outcome::Running);
    assert_eq!(case.ask_on("another", Some(now())), Outcome::Running);
}

static CLOCK: AtomicU64 = AtomicU64::new(10_000);
fn clock() -> u64 {
    CLOCK.load(Ordering::SeqCst)
}

#[tokio::test]
async fn not_sent_holds_across_a_restart_and_only_while_a_record_would_still_be_there() {
    let mut case = Case::new("outcome-not-sent");
    let dir = case.dir.try_clone().unwrap();
    let restarted = || Replays::with_clock(dir.try_clone().unwrap(), clock);
    // The case's own state wrote the real time; this test goes by its own clock.
    fs::remove_file(case.dir.path().join("replies/marking-since")).unwrap();
    case.replays = restarted();
    let marking = case.replays.marking_since().unwrap();
    assert_eq!(marking, clock());
    assert_eq!(case.ask(Some(marking)), Outcome::NotSent);
    assert_eq!(case.ask(None), Outcome::Unknown);
    // Handed over before this installation marked its turns.
    assert_eq!(case.ask(Some(marking - 1)), Outcome::Unknown);
    // The server stopped between the claim and the send: still proven after the restart.
    CLOCK.fetch_add(60_000, Ordering::SeqCst);
    case.replays = restarted();
    assert_eq!(case.replays.marking_since(), Some(marking));
    assert_eq!(case.ask(Some(marking + 1)), Outcome::NotSent);
    // A mark under another profile is found after a restart too.
    case.mark("s");
    case.replays = restarted();
    assert_eq!(case.ask_on("another", Some(marking)), Outcome::Unknown);
    // A day on, the record is gone and so is the proof.
    CLOCK.fetch_add(DAY, Ordering::SeqCst);
    assert_eq!(case.ask(Some(marking)), Outcome::Unknown);
    // Room was made by removing a newer record than the letter.
    let since = clock();
    CLOCK.fetch_add(1, Ordering::SeqCst);
    for n in 0..300 {
        let key = replay::key("p", "other", &n.to_string());
        case.replays.mark(&key, &replay::Letter::default()).unwrap();
        CLOCK.fetch_add(1, Ordering::SeqCst);
    }
    assert_eq!(case.ask(Some(since)), Outcome::Unknown);
    assert_eq!(case.ask(Some(clock())), Outcome::NotSent);
}

#[tokio::test]
async fn a_refusal_of_the_client_takes_the_mark_off() {
    let case = Case::new("outcome-refused");
    let since = case.replays.marking_since().unwrap();
    let mut guard = case.fresh();
    guard.sent(None).unwrap();
    guard.refused();
    drop(guard);
    assert_eq!(case.ask(Some(since)), Outcome::NotSent);
}

#[tokio::test]
async fn a_turn_whose_mark_cannot_be_written_is_not_given() {
    let case = Case::new("outcome-unwritable");
    fs::remove_dir_all(case.dir.path().join("replies")).unwrap();
    fs::write(case.dir.path().join("replies"), "a file in its place").unwrap();
    let lanes = Lanes::default();
    let (lane, _) = lanes
        .ensure(&case.rig.target, "mira", case.rig.spec())
        .await
        .unwrap();
    let mut guard = case.fresh();
    let said = lane
        .ask_marked(LETTER, &mut |trace| guard.sent(trace))
        .await;
    assert!(said.is_err(), "{said:?}");
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(case.rig.count(), 0, "the CLI got the letter");
    // The line is not left waiting for a reply that was never asked for.
    let next = tokio::time::timeout(Duration::from_secs(20), lane.ask("дальше"))
        .await
        .expect("the line stayed busy");
    assert!(next.is_ok(), "{next:?}");
    lanes.revoke_profile(&case.rig.target.id).await;
}

/// The whole way: the mark names the lane's session and place, the reply is lost, and it is found again.
#[tokio::test]
async fn a_lost_reply_of_a_marked_turn_is_found_without_a_second_call() {
    let case = Case::new("outcome-lost");
    let lanes = Lanes::default();
    let (lane, _) = lanes
        .ensure(&case.rig.target, "mira", case.rig.spec())
        .await
        .unwrap();
    lane.ask("раньше").await.unwrap();
    let mut guard = case.fresh();
    let reply = lane
        .ask_marked(LETTER, &mut |trace| guard.sent(trace))
        .await
        .unwrap();
    drop(guard);
    assert_eq!(case.ask(None), Outcome::Answered(reply));
    assert_eq!(case.rig.count(), 2);
    lanes.revoke_profile(&case.rig.target.id).await;
}

/// The operation takes what the contract says and answers in its words; a profile it does not know tells nothing.
#[test]
fn the_operation_checks_its_input_and_answers_unknown_for_what_it_cannot_know() {
    use super::super::super::super::operations::handle;
    let inbox = app_core::access::Principal {
        id: "inbox".into(),
        name: String::new(),
        email: String::new(),
        owner: false,
    };
    let input =
        json!({"agent":"mira","profile":"p-none","request":{"id":"never-sent"},"letter":"текст"});
    assert_eq!(
        handle(&inbox, "turn_outcome", input.clone()).unwrap(),
        json!({"outcome":"unknown"})
    );
    for (key, value) in [
        ("request", Value::Null),
        ("profile", json!("")),
        ("letter", json!("  ")),
        ("turn", json!("chat")),
        ("since", json!("yesterday")),
    ] {
        let mut wrong = input.clone();
        wrong[key] = value;
        assert!(handle(&inbox, "turn_outcome", wrong).is_err(), "{key}");
    }
}

/// The chat turn is cut while the CLI is at a silent command: the letter's turn is running for as long as the
/// line lives and it has not ended, not "unknown" after 8 s of silence, which would send the letter anew.
#[tokio::test]
async fn a_turn_left_behind_is_running_while_its_line_lives_however_silent() {
    let case = Case::new("outcome-cut");
    let lanes = Lanes::default();
    let (lane, _) = lanes
        .ensure(&case.rig.target, "mira", case.rig.spec())
        .await
        .unwrap();
    let mut guard = case.fresh();
    let prompt = format!("HANGS {LETTER}");
    let mut sent = |trace| {
        asking(case.key(), &lane);
        guard.sent(trace)
    };
    let cut =
        tokio::time::timeout(Duration::from_secs(3), lane.ask_marked(&prompt, &mut sent)).await;
    assert!(cut.is_err(), "{cut:?}");
    drop(guard);
    let journal = lane.home_dir.join(lane.journal_path().unwrap()).unwrap();
    let silent_since = SystemTime::now() - Duration::from_secs(600);
    let file = fs::File::options().write(true).open(&journal).unwrap();
    file.set_modified(silent_since).unwrap();
    assert_eq!(case.ask(None), Outcome::Running);
    // The CLI is gone: nothing will finish it.
    lanes.revoke_profile(&case.rig.target.id).await;
    assert_eq!(case.ask(None), Outcome::Unknown);
}
