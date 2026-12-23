//! Work that is lost (a panic, a worker that does not answer) may have sent its command: nobody is told that nothing
//! went. No work at all is another thing: then nothing went. Every name here is made up.
use super::super::agent::{self, Book, Who};
use super::super::fleet::{Answer, Fleet, Guard, Order, Reported};
use super::super::line::{self, Line};
use super::super::machines::Linked;
use super::super::phones_agent::{code, crew_with, done, envelope};
use super::super::work::Turn;
use super::super::*;
use super::joint;
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

/// The machines as they are, but the work dies once its order is on the way.
struct Dies(Linked);
impl Fleet for Dies {
    fn machines(&self) -> Vec<String> {
        self.0.machines()
    }
    fn phones(&self, machine: &str) -> Option<Vec<Reported>> {
        self.0.phones(machine)
    }
    fn order<'a>(&'a self, _: &'a str, _: &'a str, _: Order, _: Guard) -> Answer<'a> {
        Box::pin(async { panic!("the work is lost after the order went") })
    }
}

/// What the caller is told of `op` by this line.
async fn told(line: Option<Arc<Line>>, op: &'static str) -> Value {
    let wait = Duration::from_secs(5);
    let asked = move || line::ask(line.as_deref(), op, json!({}), wait).unwrap();
    tokio::task::spawn_blocking(asked).await.unwrap()
}

async fn dies(_: String, _: Value) -> std::result::Result<Value, OperationError> {
    panic!("the work is lost")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn lost_work_may_have_sent_its_command_and_no_work_at_all_sent_nothing() {
    let line = Arc::new(Line::start(dies).unwrap());
    let ordered = told(Some(line.clone()), "phone_act").await;
    let delivered = json!({"status": {"refused": {"code": "timeout_delivered"}}});
    assert_eq!(ordered, delivered);
    let asked = told(Some(line.clone()), "agent_turn_request").await;
    assert_eq!(asked["refused"]["code"], "outcome_unknown");
    // These send nothing: as before.
    for op in ["last_result", "take_frame", "local_phones"] {
        let said = told(Some(line.clone()), op).await;
        assert_eq!(said["refused"]["code"], "timeout", "{op}");
    }
    let ordered = told(None, "phone_act").await;
    assert_eq!(ordered, json!({"status": {"refused": {"code": "timeout"}}}));
    let asked = told(None, "agent_turn_request").await;
    assert_eq!(asked["refused"]["code"], "unavailable");
}

#[tokio::test]
async fn the_last_result_of_lost_work_is_outcome_unknown_and_of_a_turn_that_ended_is_its_own() {
    let j = joint().await;
    let book: Arc<Book> = Arc::default();
    // One agent, a turn each time: taps the phone and hands back what the request came to.
    let asked = |turn: u32, bridge: Bridge| {
        let (book, agent) = (book.clone(), "a1".to_owned());
        let token = format!("turn-{turn}");
        j.rig.facts.run(&agent, &token, Some("task-1"));
        let crew = crew_with(&[(agent.as_str(), "agent", "")]);
        let reply = envelope(&j.phone, "tap", json!({"x": 1, "y": 2}));
        let task = "task-1".into();
        let who = Who { agent, task, token };
        tokio::spawn(async move { agent::request(&bridge, &book, Some(&crew), &who, &reply).await })
    };
    let first = asked(1, j.bridge.clone()).await.unwrap();
    assert!(done(&first));
    assert_eq!(book.last_result("a1", "task-1"), first);
    let mut dying = j.bridge.clone();
    dying.fleet = Arc::new(Dies(dying.linked.clone().unwrap()));
    j.rig.facts.end("a1", "turn-1", Turn::Over);
    assert!(asked(2, dying).await.is_err(), "the work died");
    let last = book.last_result("a1", "task-1");
    assert_eq!(code(&last), Some("outcome_unknown"), "not the one before");
}
