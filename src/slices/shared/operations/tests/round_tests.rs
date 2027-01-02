use super::{room::Shortfall, *};
use app_platform::{
    storage::StorageHeadroom,
    work::{pause_test_guard, pause_test_reader},
};
use std::cell::RefCell;

const MINUTE: u64 = 60_000;

fn aboard() -> Value {
    json!({ "locale": "pt-BR", "firstOfficer": "boris", "members": [
        { "id": "captain", "name": "Captain", "kind": "human" },
        { "id": "gone", "name": "Gone", "kind": "agent", "skills": ["ops-task-watch"], "excluded": { "at": 1 } },
        { "id": "mark", "name": "Mark", "kind": "agent", "skills": ["summary", "ops-task-watch"] },
        { "id": "anna", "name": "Anna", "kind": "agent" },
        { "id": "boris", "name": "Boris", "kind": "agent" },
    ] })
}

/// What the round sees: who waits, what the store says of room on the disk, and what was sent.
#[derive(Default)]
struct Chat {
    waiting: RefCell<Vec<Value>>,
    short: RefCell<Option<Shortfall>>,
    full: bool,
    sent: RefCell<Vec<Value>>,
}

impl Chat {
    fn is_short_for(&self, waits: Option<&str>) {
        let room = StorageHeadroom {
            quota_bytes: 1000,
            data_used_bytes: 900,
            private_used_bytes: 60,
            incomplete: false,
            total_used_bytes: 960,
            atomic_write_reserve_bytes: 0,
            available_bytes: 40,
            physical_free_bytes: None,
        };
        *self.short.borrow_mut() = Some((70, room, waits.map(str::to_owned)));
    }

    fn waits(&self, rows: Value) {
        *self.waiting.borrow_mut() = rows.as_array().unwrap().clone();
    }

    /// One round at this minute, and the letters it sent.
    fn round(
        &self,
        crew: &Value,
        told: &mut Told,
        minute: u64,
    ) -> Vec<Value> {
        let short = self.short.borrow().clone();
        go_round(crew, told, minute * MINUTE, short, &|op, input| match op {
            "waiting" => Some(json!({ "agents": *self.waiting.borrow() })),
            "send" if !self.full => {
                self.sent.borrow_mut().push(input);
                Some(json!({ "letter": {} }))
            }
            _ => None,
        });
        self.sent.take()
    }
}

#[test]
fn no_answer_is_told_once_and_again_only_for_another_letter() {
    let _running = pause_test_reader();
    let (chat, crew, mut told) = (Chat::default(), aboard(), Told::default());
    chat.waits(json!([
        { "agent": "anna", "since": 3 * MINUTE, "why": "sign_in" },
        { "agent": "boris", "since": 4 * MINUTE },
    ]));
    let letter = json!({ "to": ["mark"], "text": "Anna (anna) has not answered for 7 minutes: sign_in\nBoris (boris) has not answered for 6 minutes" });
    assert_eq!(chat.round(&crew, &mut told, 10), [letter]);
    assert!(chat.round(&crew, &mut told, 15).is_empty());

    chat.waits(json!([
        { "agent": "anna", "since": 3 * MINUTE, "why": "sign_in" },
        { "agent": "boris", "since": 14 * MINUTE },
    ]));
    let letter = json!({ "to": ["mark"], "text": "Boris (boris) has not answered for 6 minutes" });
    assert_eq!(chat.round(&crew, &mut told, 20), [letter]);
}

#[test]
fn an_agent_at_work_for_long_is_told_with_its_time_and_again_for_every_new_reason() {
    let _running = pause_test_reader();
    let (chat, crew, mut told) = (Chat::default(), aboard(), Told::default());
    let mut heard = |minute: u64, why: Option<&str>| {
        chat.waits(json!([{ "agent": "anna", "since": 0, "why": why }]));
        let sent = chat.round(&crew, &mut told, minute);
        sent.first().map(|letter| letter["text"].as_str().unwrap().to_owned())
    };
    let says = |words: &str| Some(format!("Anna (anna) has not answered for {words}"));
    assert_eq!(heard(95, None), says("95 minutes"));
    assert_eq!(heard(100, Some("silent")), says("100 minutes: silent"));
    // At work again and silent again is no news.
    assert_eq!(heard(105, None), None);
    assert_eq!(heard(110, Some("silent")), None);
    assert_eq!(heard(115, Some("question")), says("115 minutes: question"));
}

#[test]
fn a_new_dispatcher_hears_of_all_who_wait() {
    let _running = pause_test_reader();
    let (chat, mut crew, mut told) = (Chat::default(), aboard(), Told::default());
    chat.waits(json!([{ "agent": "anna", "since": MINUTE }]));
    assert_eq!(chat.round(&crew, &mut told, 10)[0]["to"], json!(["mark"]));
    crew["members"][2]["skills"] = json!([]);
    crew["members"][4]["skills"] = json!(["ops-task-watch"]);
    assert_eq!(chat.round(&crew, &mut told, 15)[0]["to"], json!(["boris"]));
    assert!(chat.round(&crew, &mut told, 20).is_empty());
}

#[test]
fn letters_that_wait_for_the_dispatcher_are_one_line_in_the_room() {
    let _running = pause_test_reader();
    let (chat, crew, mut told) = (Chat::default(), aboard(), Told::default());
    chat.waits(json!([{ "agent": "mark", "since": MINUTE, "why": "client" }]));
    let line =
        json!({ "to": ["group:crew"], "text": "Mark está de plantão e não responde há 9 min." });
    assert_eq!(chat.round(&crew, &mut told, 10), [line]);
    assert!(chat.round(&crew, &mut told, 15).is_empty());
}

#[tokio::test]
async fn nothing_goes_on_pause_or_without_a_dispatcher_and_it_is_told_afterwards() {
    let _alone = pause_test_guard().await;
    let (chat, mut told) = (Chat::default(), Told::default());
    chat.waits(json!([{ "agent": "anna", "since": MINUTE }]));
    chat.is_short_for(None);
    pause::set(true);
    assert!(chat.round(&aboard(), &mut told, 10).is_empty());
    chat.short.take();
    pause::set(false);
    let mut nobody = aboard();
    nobody["members"][2]["skills"] = json!([]);
    assert!(chat.round(&nobody, &mut told, 10).is_empty());
    assert_eq!(chat.round(&aboard(), &mut told, 10).len(), 1);
}

#[test]
fn a_letter_the_chat_did_not_take_goes_with_the_next_round() {
    let _running = pause_test_reader();
    let (mut chat, crew, mut told) = (Chat::default(), aboard(), Told::default());
    chat.waits(json!([{ "agent": "anna", "since": MINUTE }]));
    chat.is_short_for(None);
    chat.full = true;
    assert!(chat.round(&crew, &mut told, 10).is_empty());
    chat.full = false;
    assert_eq!(chat.round(&crew, &mut told, 15).len(), 2);
}

#[test]
fn the_first_officer_hears_once_of_each_thing_that_waits_for_room() {
    let _running = pause_test_reader();
    let (chat, crew, mut told) = (Chat::default(), aboard(), Told::default());
    let mut heard = |waits: Option<&str>| {
        chat.is_short_for(waits);
        chat.round(&crew, &mut told, 0)
    };
    let sent = heard(Some("Task t2 waits."));
    assert_eq!(sent[0]["to"], json!(["boris"]));
    let text = sent[0]["text"].as_str().unwrap();
    assert!(text.starts_with("Task t2 waits.\nThere is no room on the disk"), "{text}");
    let bytes = r#"{"available":40,"private":60,"project":900,"quota":1000,"requested":70}"#;
    assert!(text.contains(bytes), "{text}");
    // Two that wait at once are named by turns.
    assert_eq!(heard(Some("Task t5 waits.")).len(), 1);
    assert!(heard(Some("Task t2 waits.")).is_empty());
    let nothing_named = heard(None);
    assert!(nothing_named[0]["text"].as_str().unwrap().starts_with("There is no room"));

    chat.short.take();
    assert!(chat.round(&crew, &mut told, 0).is_empty());
    chat.is_short_for(Some("Task t2 waits."));
    assert_eq!(chat.round(&crew, &mut told, 0).len(), 1);
}
