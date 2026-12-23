//! The way of an agent to a phone: the reply of its turn, when it is exactly one strict JSON object, is a request, and
//! one request for a turn is one handing out of the phone and one command to it (an agent asks again in its next turn:
//! its place in the line does not outlive its turn). The identity of the turn is providers', the crew is the one the
//! caller took just now, and the owners of the work, the crew, the machines and adb are stand-ins the test sets. Every
//! id, name and serial here is made up.
use super::agent::{self, Book, Outcome, SWIPE_MS, Status, Who};
use super::phones_found::*;
use super::phones_line::*;
use super::phones_rig::*;
use super::work::Turn;
use super::*;
use app_platform::documents::CrewSnapshot;
use serde_json::Value;

pub(super) const MACHINE_B: &str =
    "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

/// A crew document of the platform's form: `(id, kind, machine)`, `machine` "" for an agent of this installation.
pub(super) fn crew_with(members: &[(&str, &str, &str)]) -> CrewSnapshot {
    super::super::ensure_catalog();
    let mut people = Vec::new();
    let mut subscriptions = Vec::new();
    for (id, kind, machine) in members {
        let mut member = json!({ "id": id, "name": id, "role": "Crew", "kind": kind });
        if *kind == "agent" {
            member["subscriptionId"] = json!(format!("sub-{id}"));
            let mut sub = json!({
                "id": format!("sub-{id}"), "profileId": format!("prof-{id}"),
                "provider": "Codex", "ownerId": "owner-1", "enabled": true
            });
            if !machine.is_empty() {
                sub["machineId"] = json!(machine);
            }
            subscriptions.push(sub);
        }
        people.push(member);
    }
    CrewSnapshot {
        members: people,
        subscriptions,
        locale: None,
    }
}

pub(super) struct Way {
    pub(super) l: Line,
    pub(super) bridge: Bridge,
    pub(super) book: Book,
    pub(super) crew: Option<CrewSnapshot>,
}
pub(super) fn way() -> Way {
    let l = line();
    let bridge = l.rig.bridge_on(&l.queue);
    let crew = crew_with(&[
        ("a1", "agent", ""),
        ("a2", "agent", ""),
        ("far", "agent", MACHINE_B),
        ("human-1", "human", ""),
    ]);
    Way {
        l,
        bridge,
        book: Book::default(),
        crew: Some(crew),
    }
}
impl Way {
    /// A turn of `agent` that runs on `task-1`, with a token of its own.
    pub(super) fn turn(&self, agent: &str, n: u32) -> Who {
        let token = format!("turn-{agent}-{n}");
        self.l.rig.facts.run(agent, &token, Some("task-1"));
        Who {
            agent: agent.into(),
            task: "task-1".into(),
            token,
        }
    }
    pub(super) async fn ask(&self, who: &Who, reply: &str) -> Option<Outcome> {
        let (bridge, book) = (&self.bridge, &self.book);
        agent::request(bridge, book, self.crew.as_ref(), who, reply).await
    }
    pub(super) async fn tap(&self, who: &Who) -> Option<Outcome> {
        self.ask(
            who,
            &envelope(&self.l.phone, "tap", json!({"x": 10, "y": 20})),
        )
        .await
    }
    /// The turn is over, as providers says.
    pub(super) fn over(&self, who: &Who) {
        self.l.rig.facts.end(&who.agent, &who.token, Turn::Over);
    }
    pub(super) fn inputs(&self) -> usize {
        self.l.rig.stand.inputs().len()
    }
}
pub(super) fn envelope(id: &str, action: &str, args: Value) -> String {
    json!({"phone": {"id": id, "do": action, "args": args}}).to_string()
}
pub(super) fn code(outcome: &Option<Outcome>) -> Option<&str> {
    match outcome {
        Some(Outcome {
            status: Status::Refused { code, .. },
            ..
        }) => Some(code.as_str()),
        _ => None,
    }
}
pub(super) fn done(outcome: &Option<Outcome>) -> bool {
    matches!(
        outcome,
        Some(Outcome {
            status: Status::Done,
            ..
        })
    )
}

#[tokio::test]
async fn a_running_agent_that_asks_gets_the_phone_and_one_command_goes_to_it() {
    let p = way();
    let who = p.turn("a1", 1);
    let outcome = p.tap(&who).await;
    assert_eq!(
        outcome,
        Some(Outcome {
            phone: p.l.phone.clone(),
            action: "tap".into(),
            status: Status::Done
        })
    );
    assert_eq!(p.l.rig.stand.inputs(), ["input tap 10 20"]);
    assert_eq!(p.book.last_result("a1", "task-1"), outcome);
    assert_eq!(p.book.last_result("a2", "task-1"), None);
}

#[tokio::test]
async fn swipe_key_and_text_are_each_one_command_of_the_panels_set() {
    let p = way();
    let (id, mut n, mut last) = (p.l.phone.clone(), 0, None);
    let cases = [
        (
            envelope(&id, "swipe", json!({"x1": 1, "y1": 2, "x2": 3, "y2": 4})),
            format!("input swipe 1 2 3 4 {SWIPE_MS}"),
        ),
        (
            envelope(&id, "key", json!({"key": "home"})),
            "input keyevent KEYCODE_HOME".to_owned(),
        ),
        (
            envelope(&id, "key", json!({"key": "back"})),
            "input keyevent KEYCODE_BACK".to_owned(),
        ),
        (
            envelope(&id, "text", json!({"text": "hello world"})),
            "input text".to_owned(),
        ),
    ];
    for (reply, command) in cases {
        n += 1;
        let who = p.turn("a1", n);
        if let Some(before) = &last {
            p.over(before);
        }
        let before = p.inputs();
        assert!(done(&p.ask(&who, &reply).await), "{reply}");
        let all = p.l.rig.stand.inputs();
        assert_eq!(all.len(), before + 1, "{reply}: one command");
        assert!(all[before].contains(&command), "{reply}: {}", all[before]);
        last = Some(who);
    }
}

#[tokio::test]
async fn a_person_who_holds_the_screen_makes_the_agent_wait_with_no_command_and_a_new_turn_gets_it_when_it_closes()
 {
    let p = way();
    let usb = listed(&p.bridge, "Usb One").await;
    let screen = p.bridge.open("captain", &usb, false).await.unwrap().session;
    let reached = p.l.rig.stand.reached();
    let who = p.turn("a1", 1);
    let outcome = p.tap(&who).await;
    assert_eq!(
        outcome.map(|o| o.status),
        Some(Status::Queued { position: 1 })
    );
    assert_eq!((p.inputs(), p.l.rig.stand.reached()), (0, reached));
    p.bridge.stop("captain", &screen).unwrap();
    p.over(&who);
    let again = p.turn("a1", 2);
    assert!(done(&p.tap(&again).await));
    assert_eq!(p.inputs(), 1);
}

#[tokio::test]
async fn stop_gives_no_command_to_anyone_and_after_resume_the_first_to_ask_has_the_phone() {
    let p = way();
    let (first, second) = (p.turn("a1", 1), p.turn("a2", 1));
    assert!(done(&p.tap(&first).await));
    assert_eq!(
        p.tap(&second).await.map(|o| o.status),
        Some(Status::Queued { position: 1 })
    );
    let stop = format!("/phones/{}/stop", p.l.phone);
    assert_eq!(
        call(&p.bridge, captain(), Method::POST, &stop, json!({}))
            .await
            .0,
        200
    );
    let (third, fourth) = (p.turn("a1", 2), p.turn("a2", 2));
    assert_eq!(code(&p.tap(&third).await), Some("phone_stopped"));
    assert_eq!(code(&p.tap(&fourth).await), Some("phone_stopped"));
    assert_eq!(
        p.inputs(),
        1,
        "after the first command nothing else was sent"
    );
    let resume = format!("/phones/{}/resume", p.l.phone);
    assert_eq!(
        call(&p.bridge, captain(), Method::POST, &resume, json!({}))
            .await
            .0,
        200
    );
    for turn in [&first, &second, &third, &fourth] {
        p.over(turn);
    }
    let (fifth, sixth) = (p.turn("a2", 3), p.turn("a1", 3));
    assert!(
        done(&p.tap(&fifth).await),
        "the one whose request came first"
    );
    assert_eq!(
        p.tap(&sixth).await.map(|o| o.status),
        Some(Status::Queued { position: 1 })
    );
    assert_eq!(p.inputs(), 2);
}

#[tokio::test]
async fn during_a_pause_nothing_is_taken_and_a_lease_from_before_it_is_over_after_it() {
    let p = way();
    let first = p.turn("a1", 1);
    assert!(done(&p.tap(&first).await));
    p.bridge.pause.set(true);
    let second = p.turn("a2", 1);
    let reached = p.l.rig.stand.reached();
    assert_eq!(code(&p.tap(&second).await), Some("paused"));
    assert_eq!(
        (p.inputs(), p.l.rig.stand.reached()),
        (1, reached),
        "no adb during the pause"
    );
    p.bridge.pause.set(false);
    let third = p.turn("a2", 2);
    assert!(
        done(&p.tap(&third).await),
        "the lease of the first agent did not outlive the pause"
    );
    assert_eq!(p.inputs(), 2);
}

fn keys(value: &Value) -> Vec<&str> {
    let mut keys: Vec<&str> = value
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    keys
}

#[tokio::test]
async fn what_an_agent_is_told_and_the_book_keeps_is_the_phone_the_verb_and_the_status_and_nothing_else()
 {
    let p = way();
    let id = p.l.phone.clone();
    // Done: no picture, no size, no field of anything else.
    let done = serde_json::to_value(p.tap(&p.turn("a1", 1)).await.unwrap()).unwrap();
    assert_eq!(done, json!({"phone": id, "do": "tap", "status": "done"}));
    let kept = p.book.last_result("a1", "task-1").unwrap();
    assert_eq!(serde_json::to_value(kept).unwrap(), done);
    // Queued behind the first: the place and nothing else.
    let queued = serde_json::to_value(p.tap(&p.turn("a2", 1)).await.unwrap()).unwrap();
    let place = json!({"queued": {"position": 1}});
    assert_eq!(queued, json!({"phone": id, "do": "tap", "status": place}));
    // Refused, as the operation answers it (the store has no crew): the same three keys, and the refusal's two.
    let who = p.turn("a3", 1);
    let reply = envelope(&id, "tap", json!({"x": 1, "y": 2}));
    let input = json!({"agent": "a3", "task": "task-1", "turnToken": who.token, "reply": reply});
    let store = p.l.rig.store();
    let told = agent::operate(&p.bridge, &p.book, &store, "agent_turn_request", input).await;
    let told = told.unwrap();
    assert_eq!(keys(&told), ["phone"]);
    assert_eq!(keys(&told["phone"]), ["do", "phone", "status"]);
    assert_eq!(keys(&told["phone"]["status"]), ["refused"]);
    assert_eq!(
        keys(&told["phone"]["status"]["refused"]),
        ["code", "message"]
    );
    let which = json!({"agent": "a3", "task": "task-1"});
    let read = agent::operate(&p.bridge, &p.book, &store, "last_result", which).await;
    assert_eq!(read.unwrap(), told, "the book keeps what was told");
}

#[tokio::test]
async fn an_agent_that_asks_for_the_list_is_told_the_phones_of_its_project_by_id_name_and_state_and_nothing_more()
 {
    let p = way();
    let foreign = p.l.rig.registry("project-2");
    let stranger = principal("stranger", true);
    let other = foreign
        .register(
            &stranger,
            found_second("m3", "192.0.2.9:5555"),
            "Foreign phone",
        )
        .unwrap();
    let seen = views(&p.bridge, captain()).await;
    let state = seen[0]["state"].clone();
    assert_eq!(
        (seen.len(), seen[0]["id"].as_str()),
        (1, Some(p.l.phone.as_str()))
    );
    let asked = p.ask(&p.turn("a1", 1), r#"{"phone":{"do":"list"}}"#).await;
    let told = serde_json::to_value(&asked).unwrap();
    let listed = json!([{"id": p.l.phone, "name": "Kitchen phone", "state": state}]);
    let expected = json!({"phone": "", "do": "list", "status": {"listed": listed}});
    assert_eq!(told, expected);
    let kept = serde_json::to_value(p.book.last_result("a1", "task-1")).unwrap();
    assert_eq!(kept, expected, "the list is the last result too");
    let text = told.to_string();
    assert!(!text.contains("USBPHONE01") && !text.contains(&other.id));
    // The word alone is the request: an id or arguments with it make plain text of the reply.
    for (n, more) in [(2, r#","id":"x""#), (3, r#","args":{}"#)] {
        let reply = format!(r#"{{"phone":{{"do":"list"{more}}}}}"#);
        assert_eq!(p.ask(&p.turn("a1", n), &reply).await, None, "{reply}");
    }
}
