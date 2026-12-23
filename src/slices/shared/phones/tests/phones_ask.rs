//! The line between the platform's handler of operations (synchronous, with no state) and the workers of the slice:
//! the answer is the worker's, a worker whose caller has stopped waiting sends nothing to a phone, and a slow phone holds
//! no one else. Every test builds a line of its own, so none of them shares anything with another. Every id, name and
//! serial here is made up.
use super::agent::{self, Book, Status, Who};
use super::line::{self, Line, SLACK};
use super::phones_agent::*;
use super::phones_found::*;
use super::phones_launch::{NOTES, RESOLVED, STARTING};
use super::phones_rig::*;
use super::registry::CHROME;
use super::work::Turn;
use super::*;
use serde_json::Value;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// A line whose workers do what a request of the turn named in the job does, with the crew and bridge of the way.
fn line_of(p: &Way, book: &Arc<Book>) -> Arc<Line> {
    let (bridge, crew, book) = (p.bridge.clone(), p.crew.clone(), book.clone());
    let run = move |_op: String, input: Value| {
        let (bridge, crew, book) = (bridge.clone(), crew.clone(), book.clone());
        async move {
            let text = |key: &str| input[key].as_str().unwrap_or_default().to_owned();
            let who = Who {
                agent: text("agent"),
                task: text("task"),
                token: text("turnToken"),
            };
            let outcome = agent::request(&bridge, &book, crew.as_ref(), &who, &text("reply")).await;
            Ok(json!({ "phone": outcome }))
        }
    };
    Arc::new(Line::start(run).expect("a runtime here"))
}
/// The job of the turn `who` that taps the phone `id`.
fn tap_job(who: &Who, id: &str) -> Value {
    let reply = envelope(id, "tap", json!({"x": 1, "y": 2}));
    json!({"agent": who.agent, "task": who.task, "turnToken": who.token, "reply": reply})
}
/// `line::ask` from where the handler of the platform is called: a thread that may wait.
fn asking(line: &Arc<Line>, job: Value, limit: Duration) -> tokio::task::JoinHandle<Value> {
    let line = line.clone();
    let wait = move || line::ask(Some(&line), "agent_turn_request", job, limit).unwrap();
    tokio::task::spawn_blocking(wait)
}
/// What the book says of the agent once the work is over, for the most of ten seconds: until then it says that nobody
/// knows.
async fn written(book: &Book, who: &Who) -> agent::Outcome {
    let last = async {
        loop {
            if let Some(last) = book.last_result(&who.agent, &who.task)
                && !matches!(&last.status, Status::Refused { code, .. } if code == "outcome_unknown")
            {
                return last;
            }
            tokio::task::yield_now().await;
        }
    };
    tokio::time::timeout(Duration::from_secs(10), last)
        .await
        .unwrap()
}
fn timed_out(status: &Status) -> bool {
    matches!(status, Status::Refused { code, .. } if code == "timeout")
}

#[test]
fn with_no_line_the_request_is_refused_unavailable_and_nothing_panics() {
    let answer = line::ask(
        None,
        "agent_turn_request",
        json!({}),
        Duration::from_millis(10),
    );
    let answer = answer.unwrap();
    assert_eq!(answer["refused"]["code"], "unavailable");
    assert_eq!(answer.get("phone"), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_request_through_the_line_is_the_same_as_one_without_it() {
    let p = way();
    let who = p.turn("a1", 1);
    let line = line_of(&p, &Arc::default());
    let answer = asking(&line, tap_job(&who, &p.l.phone), Duration::from_secs(10)).await;
    let answer = answer.unwrap();
    assert_eq!(answer["phone"]["status"], "done");
    assert_eq!(p.l.rig.stand.inputs(), ["input tap 1 2"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn the_answer_is_the_workers_even_when_it_comes_after_the_limit_and_it_says_nothing_was_sent()
{
    let p = way();
    let who = p.turn("a1", 1);
    let book: Arc<Book> = Arc::default();
    let line = line_of(&p, &book);
    // The first question to the phone is held until the deadline of the job has passed, and then let go.
    let (open, arrived) = p.l.rig.stand.shut();
    let limit = Duration::from_millis(100);
    let began = Instant::now();
    let answer = asking(&line, tap_job(&who, &p.l.phone), limit);
    tokio::task::spawn_blocking(move || arrived.recv())
        .await
        .unwrap()
        .unwrap();
    while began.elapsed() < limit * 4 {
        tokio::task::yield_now().await;
    }
    assert!(began.elapsed() < limit + SLACK, "the caller still waits");
    open.send(()).unwrap();
    let answer = answer.await.unwrap();
    // The worker's own answer, not the caller's: the request and the refusal that nothing went to the phone.
    assert_eq!(answer["refused"], Value::Null, "{answer}");
    assert_eq!(answer["phone"]["status"]["refused"]["code"], "timeout");
    assert!(timed_out(&written(&book, &who).await.status));
    assert!(
        p.l.rig.stand.inputs().is_empty(),
        "the command went to the phone late"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_caller_that_gave_up_is_told_outcome_unknown_and_the_command_is_never_sent_afterwards() {
    let p = way();
    let who = p.turn("a1", 1);
    let book: Arc<Book> = Arc::default();
    let line = line_of(&p, &book);
    let (open, _arrived) = p.l.rig.stand.shut();
    let answer = asking(&line, tap_job(&who, &p.l.phone), Duration::from_millis(100));
    // Nothing comes back for the limit and the slack: the caller cannot know whether the command went.
    assert_eq!(answer.await.unwrap()["refused"]["code"], "outcome_unknown");
    open.send(()).unwrap();
    assert!(timed_out(&written(&book, &who).await.status));
    assert!(
        p.l.rig.stand.inputs().is_empty(),
        "the command went to the phone late"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_slow_phone_holds_no_other_request() {
    let p = way();
    let second =
        p.l.queue
            .registry
            .register(
                &principal("captain", true),
                found_second_here("192.0.2.7:5555"),
                "Wifi phone",
            )
            .unwrap()
            .id;
    let (slow, quick) = (p.turn("a1", 1), p.turn("a2", 1));
    let line = line_of(&p, &Arc::default());
    let (open, arrived) = p.l.rig.stand.shut();
    let first = asking(&line, tap_job(&slow, &p.l.phone), Duration::from_secs(10));
    tokio::task::spawn_blocking(move || arrived.recv())
        .await
        .unwrap()
        .unwrap();
    // The first request waits at the gate; the second, for another phone, is done meanwhile.
    let answer = asking(&line, tap_job(&quick, &second), Duration::from_secs(10)).await;
    let answer = answer.unwrap();
    assert_eq!(answer["phone"]["status"], "done", "{answer}");
    assert_eq!(p.l.rig.stand.inputs(), ["input tap 1 2"]);
    open.send(()).unwrap();
    assert_eq!(first.await.unwrap()["phone"]["status"], "done");
    assert_eq!(p.l.rig.stand.inputs().len(), 2);
}

#[tokio::test]
async fn a_command_that_ran_out_of_time_after_it_started_is_outcome_unknown_and_is_not_repeated() {
    let p = way();
    p.allow(&[CHROME]);
    p.l.rig.stand.stall();
    let id = p.l.phone.clone();
    let asked = [
        envelope(&id, "tap", json!({"x": 1, "y": 2})),
        envelope(&id, "url", json!({"url": "https://example.test/"})),
    ];
    for (n, reply) in (1..).zip(asked) {
        let turn = p.turn("a1", n);
        let outcome = p.ask(&turn, &reply).await;
        assert_eq!(code(&outcome), Some("outcome_unknown"), "{reply}");
        p.over(&turn);
    }
    assert_eq!((p.inputs(), p.l.rig.stand.fed().len()), (1, 1));
}

#[tokio::test]
async fn a_phone_that_changed_after_the_command_went_is_outcome_unknown_and_not_phone_changed() {
    let commands = [
        ("tap", json!({"x": 1, "y": 2})),
        ("url", json!({"url": "https://example.test/"})),
    ];
    for (verb, args) in commands {
        let p = way();
        p.allow(&[CHROME]);
        p.l.rig.stand.swap_after_command();
        let reply = envelope(&p.l.phone, verb, args);
        let outcome = p.ask(&p.turn("a1", 1), &reply).await;
        assert_eq!(code(&outcome), Some("outcome_unknown"), "{verb}");
        assert_eq!(
            p.inputs() + p.l.rig.stand.fed().len(),
            1,
            "{verb}: sent once"
        );
    }
}

/// The commands that have gone to phones: of input, and starts.
fn commands(p: &Way) -> usize {
    let fed = p.l.rig.stand.fed();
    p.inputs() + fed.iter().filter(|(c, _)| c.contains("am start")).count()
}
/// A way whose phone takes a tap, an address and an app, with the request of each.
fn taking(verb: &str, args: Value) -> (Way, String) {
    let p = way();
    p.allow(&[CHROME, NOTES]);
    p.l.rig.stand.say("resolve-activity", RESOLVED);
    p.l.rig.stand.say("am start", STARTING);
    let reply = envelope(&p.l.phone, verb, args);
    (p, reply)
}
fn each_command() -> [(&'static str, Value); 3] {
    [
        ("tap", json!({"x": 1, "y": 2})),
        ("url", json!({"url": "https://example.test/"})),
        ("app", json!({"package": NOTES})),
    ]
}

#[tokio::test]
async fn a_turn_closed_while_the_phone_is_checked_right_before_the_command_sends_nothing() {
    for (verb, args) in each_command() {
        let (p, reply) = taking(verb, args);
        // How many times a whole request asks the phone who it is: the last of them comes after the command.
        let (before, whole) = (p.l.rig.stand.asked().len(), p.turn("a1", 1));
        assert!(done(&p.ask(&whole, &reply).await), "{verb}");
        p.over(&whole);
        let questions = p.l.rig.stand.asked().len() - before;
        let (sent, next) = (commands(&p), p.turn("a1", 2));
        let (facts, token) = (p.l.rig.facts.clone(), next.token.clone());
        let close = move || facts.end("a1", &token, Turn::Over);
        p.l.rig.stand.at_question(questions - 1, close);
        let outcome = p.ask(&next, &reply).await;
        assert_eq!(code(&outcome), Some("phone_session_gone"), "{verb}");
        assert_eq!(commands(&p), sent, "{verb}: no command");
    }
}

#[tokio::test]
async fn a_command_adb_itself_fails_may_have_reached_the_phone_and_is_outcome_unknown() {
    for (verb, args) in each_command() {
        let (p, reply) = taking(verb, args);
        p.l.rig.stand.break_commands();
        let outcome = p.ask(&p.turn("a1", 1), &reply).await;
        assert_eq!(code(&outcome), Some("outcome_unknown"), "{verb}");
        assert_eq!(commands(&p), 1, "{verb}: sent once");
    }
}
