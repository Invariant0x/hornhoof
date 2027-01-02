//! The way of a letter to the core and what is kept of it.

use super::{
    super::chat::Draft,
    super::stand_in::{FILE, GONE, Rig, agent, OFF_THE_CREW, person, rig},
    Ring,
};
use app_core::clock::now_ms;
use app_platform::documents::crew_principal;
use serde_json::{Value, json};
use std::sync::Arc;

fn waits(rig: &Rig, from: &str, to: &str) -> bool {
    rig.chat.unread(from, to, None).unwrap()["unread"] == true
}

fn askers(rig: &Rig, agent: &str) -> usize {
    rig.chat.askers(agent).unwrap()["people"].as_array().unwrap().len()
}

fn kept(rig: &Rig, agent: &str) -> Vec<String> {
    let ids = rig.chat.with(|log, _| {
        let open = log.open_of(agent).into_iter();
        Ok(open.map(|open| open.letter.id.clone()).collect())
    });
    ids.unwrap()
}

fn kept_ids(rig: &Rig, agent: &str) -> Vec<String> {
    let tray = rig.chat.with(|log, _| Ok(log.unwritten(agent)));
    tray.unwrap()
}

fn send(rig: &Rig, who: &str, to: &str, text: &str, id: &str) {
    let who = match who {
        "captain" | "boris" | "vera" => person(who),
        _ => agent(who),
    };
    rig.send_as(&who, to, text, Some(id)).unwrap();
}

#[tokio::test]
async fn a_letter_is_given_to_the_core_once_with_who_wrote_it_and_from_where() {
    let mut rig = rig("given");
    send(&rig, "vera", "group:dept-1", "@Bob the numbers?", "l1");
    rig.chat.deliver("bob").await;
    let asked = rig.asked();
    assert_eq!(asked[0], ("delivery.watch", json!({"agent_id": "bob"})));
    let (op, mut body) = asked[2].clone();
    let at = body.as_object_mut().unwrap().remove("created_at").unwrap();
    assert!(at.as_str().unwrap().ends_with('Z'), "{at}");
    assert_eq!(op, "delivery.submit");
    assert_eq!(
        body,
        json!({
            "agent_id": "bob", "delivery_id": "l1", "letter_id": "l1", "kind": "letter",
            "author": "Vera", "source": "chat", "reply_ref": "group:dept-1",
            "text": "@Bob the numbers?", "first_words": true,
            "metadata": {"from": "vera", "kind": "person", "group": "Sales"},
        })
    );
    rig.chat.deliver("bob").await;
    rig.restart();
    rig.chat.deliver("bob").await;
    assert!(rig.submitted().is_empty());
}

#[tokio::test]
async fn what_the_ship_itself_tells_an_agent_has_no_address_for_an_answer() {
    let rig = rig("told");
    send(&rig, "task-turns", "anna", "A task for you", "l1");
    rig.chat.deliver("anna").await;
    let asked = rig.asked();
    let (_, body) = asked.iter().find(|(op, _)| *op == "delivery.submit").unwrap();
    assert_eq!(body["kind"], "observation");
    assert_eq!(body["text"], "A task for you");
    assert!(body.get("reply_ref").is_none() && body.get("letter_id").is_none());
}

#[tokio::test]
async fn letters_go_one_after_another_and_wait_behind_the_one_that_did_not_go() {
    let rig = rig("order");
    send(&rig, "captain", "anna", "one", "l1");
    send(&rig, "captain", "anna", "two", "l2");
    rig.ship.refuses.lock().unwrap().insert("delivery.submit", "away");
    rig.chat.deliver("anna").await;
    assert_eq!(rig.submitted(), ["l1"]);
    assert_eq!(rig.chat.why("anna"), Some(json!({"why": "away"})));
    // The answer was lost: the same id again, and a core that has it says so.
    rig.ship.refuses.lock().unwrap().insert("delivery.submit", "conflict");
    rig.chat.deliver("anna").await;
    assert_eq!(rig.submitted(), ["l1", "l2"]);
    assert_eq!(rig.chat.why("anna"), None);
    rig.chat.deliver("anna").await;
    assert!(rig.submitted().is_empty());
}

#[tokio::test]
async fn the_files_of_a_letter_go_up_in_parts_and_a_gone_one_is_named() {
    let rig = rig("parts");
    let bytes = vec![7u8; 4 * 1024 * 1024 + 3];
    *rig.ship.bytes.lock().unwrap() = bytes.clone();
    let line = |id: &str, name: &str| format!("[[hh-file:{id}:{}:application/pdf:{name}]]", bytes.len());
    let text = format!("Look\n{}\n{}", line(FILE, "big.pdf"), line(GONE, "old.pdf"));
    send(&rig, "captain", "anna", &text, "l1");
    rig.chat.deliver("anna").await;
    let asked = rig.asked();
    let parts: Vec<_> = asked.iter().filter(|(op, _)| *op == "delivery.upload").collect();
    let offsets: Vec<_> = parts.iter().map(|(_, b)| b["offset"].clone()).collect();
    assert_eq!(offsets, [json!(0), json!(4 * 1024 * 1024)]);
    assert_eq!(parts[1].1["data_b64"], "BwcH");
    let (_, letter) = asked.last().unwrap();
    assert_eq!(letter["text"], "Look\nold.pdf: the file is gone");
    assert_eq!(
        letter["files"],
        json!([{"name": "big.pdf", "mime": "application/pdf", "upload_id": parts[0].1["upload_id"]}])
    );
    rig.ship.bytes.lock().unwrap().clear();
    send(&rig, "captain", "carl", &line(FILE, "empty.txt"), "l2");
    rig.chat.deliver("carl").await;
    let asked = rig.asked();
    assert_eq!(asked.last().unwrap().1["files"][0]["data_b64"], "");
}

#[tokio::test]
async fn a_web_encoded_attachment_reaches_the_agent_under_its_carried_name() {
    let rig = rig("carried-name");
    *rig.ship.file_name.lock().unwrap() = Some("отчёт мая.pdf");
    let text = format!(
        "Look\n[[hh-file:{FILE}:4:application%2Fpdf:%D0%BE%D1%82%D1%87%D1%91%D1%82%20%D0%BC%D0%B0%D1%8F.pdf]]"
    );
    send(&rig, "captain", "anna", &text, "l1");
    rig.chat.deliver("anna").await;
    let asked = rig.asked();
    let (_, letter) = asked.iter().find(|(op, _)| *op == "delivery.submit").unwrap();
    assert_eq!(letter["files"][0]["name"], "отчёт мая.pdf");
}

#[tokio::test]
async fn a_persons_letter_stays_until_it_is_answered_and_another_until_the_agent_rests() {
    let rig = rig("done");
    send(&rig, "captain", "anna", "How is it?", "l1");
    send(&rig, "carl", "anna", "Lunch?", "l2");
    assert!(waits(&rig, "captain", "anna"));
    rig.chat.deliver("anna").await;
    assert!(waits(&rig, "captain", "anna") && askers(&rig, "anna") == 0);
    rig.chat.written("anna", "l1");
    rig.chat.written("anna", "l2");
    assert!(!waits(&rig, "captain", "anna"));
    assert_eq!(askers(&rig, "anna"), 1);
    // Typed into a turn that goes on, it is not behind the agent yet: a plan does not send the next one.
    rig.stands("anna", "busy", None, 0);
    assert!(waits(&rig, "captain", "anna"));
    // At rest since before they were typed: nothing was taken in yet.
    rig.stands("anna", "ready", None, 0);
    rig.chat.deliver("anna").await;
    assert_eq!(kept(&rig, "anna"), ["l1", "l2"]);
    rig.stands("anna", "ready", None, now_ms() + 60_000);
    rig.chat.deliver("anna").await;
    assert_eq!(kept(&rig, "anna"), ["l1"]);
    send(&rig, "anna", "captain", "Fine", "a1");
    rig.chat.deliver("anna").await;
    assert!(kept(&rig, "anna").is_empty() && askers(&rig, "anna") == 0);
}

/// The one on watch hears at once of who is held up and of who ended a turn without an answer, and of who is at work
/// only when it lasts.
#[tokio::test]
async fn who_is_at_work_has_half_an_hour_for_an_answer() {
    let rig = rig("late");
    send(&rig, "captain", "anna", "Do it", "l1");
    rig.chat.deliver("anna").await;
    rig.chat.written("anna", "l1");
    let late = |minutes: u64| {
        let said = rig.chat.late(now_ms() + minutes * 60_000 + 1000).unwrap();
        let rows = said["agents"].as_array().unwrap().clone();
        rows.iter().map(|row| row["why"].clone()).collect::<Vec<_>>()
    };
    rig.stands("anna", "busy", None, now_ms());
    assert_eq!(late(29), [] as [Value; 0]);
    assert_eq!(late(30), [Value::Null]);
    rig.stands("anna", "blocked", Some("rate_limit"), now_ms());
    assert_eq!(late(5), [json!("limit")]);
    rig.stands("anna", "ready", None, now_ms());
    assert_eq!(late(4), [] as [Value; 0]);
    assert_eq!(late(5), [Value::Null]);
    send(&rig, "anna", "captain", "Done", "a1");
    assert_eq!(late(60), [] as [Value; 0]);
}

/// "I am on it" ends nothing: until the turn is over the agent works for who asked, with their rights.
#[tokio::test]
async fn who_asked_stays_the_asker_to_the_end_of_the_turn_also_after_an_answer() {
    for rests in ["ready", "sleeping"] {
        let rig = rig("asker");
        send(&rig, "captain", "anna", "Do it", "l1");
        rig.chat.deliver("anna").await;
        rig.chat.written("anna", "l1");
        rig.stands("anna", "busy", None, now_ms());
        send(&rig, "anna", "captain", "I am on it", "a1");
        rig.chat.deliver("anna").await;
        assert_eq!(askers(&rig, "anna"), 1, "{rests}");
        // A limit holds the turn up, it goes on later.
        rig.stands("anna", "blocked", Some("rate_limit"), now_ms() + 30_000);
        rig.chat.deliver("anna").await;
        assert_eq!(askers(&rig, "anna"), 1, "{rests}");
        rig.stands("anna", rests, None, now_ms() + 60_000);
        rig.chat.deliver("anna").await;
        assert_eq!(askers(&rig, "anna"), 0, "{rests}");
    }
}

#[tokio::test]
async fn a_persons_reaction_wants_no_answer() {
    let rig = rig("reaction-done");
    let reaction = Draft {
        id: Some("l1".into()),
        to: vec!["anna".into()],
        text: "👍".into(),
        reaction: true,
        ..Draft::default()
    };
    rig.chat.send(&person("captain"), reaction).unwrap();
    rig.chat.deliver("anna").await;
    rig.chat.written("anna", "l1");
    rig.stands("anna", "ready", None, now_ms() + 60_000);
    rig.chat.deliver("anna").await;
    assert!(kept(&rig, "anna").is_empty());
}

#[tokio::test]
async fn after_the_core_came_up_it_is_asked_what_it_has_and_given_what_it_does_not_know() {
    let rig = rig("up");
    for (id, text) in [("l1", "typed"), ("l2", "queued"), ("l3", "unknown")] {
        send(&rig, "captain", "anna", text, id);
    }
    rig.chat.deliver("anna").await;
    rig.asked();
    {
        let mut statuses = rig.ship.statuses.lock().unwrap();
        statuses.insert("l1".into(), "written");
        statuses.insert("l2".into(), "queued");
        statuses.remove("l3");
    }
    rig.chat.heard(Ring::Up).await;
    rig.chat.deliver("anna").await;
    let asked = rig.asked();
    assert_eq!(asked[0], ("delivery.watch", json!({"agent_id": "anna"})));
    let given: Vec<&Value> = asked
        .iter()
        .filter(|(op, _)| *op == "delivery.submit")
        .map(|(_, body)| &body["delivery_id"])
        .collect();
    assert_eq!(given, ["l3"]);
    assert_eq!(askers(&rig, "anna"), 1);
}

#[tokio::test]
async fn the_person_sees_why_a_letter_waits_and_who_is_at_it() {
    let rig = rig("why");
    send(&rig, "captain", "anna", "Hello", "l1");
    let summary = || rig.chat.summary(&person("captain")).unwrap();
    *rig.ship.declared.lock().unwrap() =
        json!({"refused": {"code": "limit", "why": "used up", "until": 5}});
    rig.chat.deliver("anna").await;
    assert!(rig.submitted().is_empty());
    assert_eq!(summary()["why"], json!({"anna": {"why": "limit", "until": 5}}));
    *rig.ship.declared.lock().unwrap() = json!({});
    rig.stands("anna", "blocked", Some("permission_prompt"), 0);
    rig.chat.deliver("anna").await;
    assert_eq!(rig.submitted(), ["l1"]);
    assert_eq!(summary()["why"], json!({"anna": {"why": "question"}}));
    rig.stands("anna", "sleeping", Some("no_room"), 0);
    assert_eq!(summary()["why"], json!({"anna": {"why": "memory"}}));
    rig.stands("anna", "sleeping", None, 0);
    assert_eq!(summary()["why"], json!({}));
}

#[tokio::test]
async fn at_work_is_who_is_in_a_turn_right_now_and_nobody_else() {
    let rig = rig("at_work");
    let at_work = || rig.chat.summary(&person("captain")).unwrap()["atWork"].clone();
    assert_eq!(at_work(), json!([]));
    // No letter is needed: the program is in a turn.
    rig.stands("anna", "busy", None, 0);
    assert_eq!(at_work(), json!(["anna"]));
    for (state, reason) in [
        ("ready", None),
        ("sleeping", None),
        ("blocked", Some("usage_limit")),
        ("blocked", Some("sign_in")),
    ] {
        rig.stands("anna", state, reason, 0);
        assert_eq!(at_work(), json!([]), "{state} {reason:?}");
    }
}

#[tokio::test]
async fn one_at_work_on_a_letter_shows_from_whom_and_what_to_whoever_may_read_it() {
    let rig = rig("doing");
    let doing = |who: &str| rig.chat.summary(&person(who)).unwrap()["doing"].clone();
    rig.send(&agent("carl"), "anna", "Collect the data\nby 22:03").unwrap();
    rig.chat.deliver("anna").await;
    rig.stands("anna", "busy", None, 0);
    // Not typed into its terminal yet, so the turn is not known to be about it.
    assert_eq!(doing("captain"), json!({}));
    rig.chat.written("anna", &rig.submitted()[0]);
    let said = json!({"from": "Carl", "text": "Collect the data\nby 22:03", "moment": false});
    assert_eq!(doing("captain"), json!({"anna": said}));
    // A member who has no part in that talk sees that the agent works, and no more.
    assert_eq!(doing("boris"), json!({}));
    assert_eq!(rig.chat.summary(&person("boris")).unwrap()["atWork"], json!(["anna"]));
}

#[tokio::test]
async fn the_words_of_a_person_are_for_them_and_those_of_a_timer_stand_alone() {
    let rig = rig("doing_private");
    let doing = |who: &str| rig.chat.summary(&person(who)).unwrap()["doing"].clone();
    rig.stands("bob", "busy", None, 0);
    send(&rig, "boris", "bob", "My own matter", "l1");
    rig.chat.deliver("bob").await;
    rig.chat.written("bob", "l1");
    assert_eq!(doing("boris"), json!({"bob": {"from": "Boris", "text": "My own matter", "moment": false}}));
    assert_eq!(doing("captain"), json!({}));
    let timer = crew_principal("schedules", "Schedules");
    rig.send_as(&timer, "bob", &"ы".repeat(300), Some("t1")).unwrap();
    rig.chat.deliver("bob").await;
    rig.chat.written("bob", "t1");
    assert_eq!(doing("captain"), json!({"bob": {"from": null, "text": "ы".repeat(200), "moment": false}}));
    assert_eq!(doing("boris"), json!({}));
}

#[tokio::test]
async fn a_turn_at_a_computer_that_is_not_heard_is_not_work() {
    let (rig, _) = moved_away("at_work_away").await;
    rig.stands("anna", "busy", None, 0);
    let at_work = || rig.chat.summary(&person("captain")).unwrap()["atWork"].clone();
    assert_eq!(at_work(), json!(["anna"]));
    rig.ship.computers.lock().unwrap().clear();
    assert_eq!(at_work(), json!([]));
}

/// The captain's letters that are not read yet, and the talks where running dots show.
fn marks(rig: &Rig, who: &str) -> (Value, Value) {
    let summary = rig.chat.summary(&person(who)).unwrap();
    (summary["mine"]["open"].clone(), summary["writing"].clone())
}

#[tokio::test]
async fn a_letter_is_as_far_as_the_server_saw_it_go_and_dots_show_only_for_a_typed_one() {
    let rig = rig("marks");
    // At work on something else.
    rig.stands("anna", "busy", None, 0);
    send(&rig, "captain", "anna", "Hello", "l1");
    // The ship has it and nothing holds the agent up.
    assert_eq!(marks(&rig, "captain"), (json!({"l1": "delivered"}), json!([])));
    let letter = rig.chat.with(|log, _| Ok(log.letter("l1").unwrap().at));
    assert_eq!(
        rig.chat.summary(&person("captain")).unwrap()["mine"]["upto"],
        letter.unwrap()
    );
    rig.chat.deliver("anna").await;
    assert_eq!(marks(&rig, "captain"), (json!({"l1": "delivered"}), json!([])));
    // The agent cannot take it now.
    rig.stands("anna", "blocked", Some("permission_prompt"), 0);
    assert_eq!(marks(&rig, "captain").0, json!({"l1": "deferred"}));
    rig.stands("anna", "busy", None, 0);
    let before = *rig.chat.news.borrow();
    rig.chat.written("anna", "l1");
    assert!(*rig.chat.news.borrow() > before);
    assert_eq!(marks(&rig, "captain"), (json!({}), json!(["anna"])));
    assert_eq!(marks(&rig, "boris"), (json!({}), json!([])));
    // Typed stays read, and an agent that is held up shows no dots.
    rig.stands("anna", "blocked", Some("permission_prompt"), 0);
    assert_eq!(marks(&rig, "captain"), (json!({}), json!([])));
}

#[tokio::test]
async fn a_letter_to_several_waits_by_the_clock_only_while_none_of_them_can_take_it() {
    let rig = rig("several");
    send(&rig, "captain", "group:dept-1", "@all the numbers?", "l1");
    let open = || marks(&rig, "captain").0;
    rig.chat.deliver("bob").await;
    assert_eq!(open(), json!({"l1": "delivered"}));
    rig.stands("carl", "blocked", Some("rate_limit"), 0);
    assert_eq!(open(), json!({"l1": "delivered"}));
    rig.stands("bob", "blocked", Some("rate_limit"), 0);
    assert_eq!(open(), json!({"l1": "deferred"}));
    rig.stands("bob", "ready", None, 0);
    rig.chat.written("bob", "l1");
    assert_eq!(open(), json!({"l1": "delivered"}));
    rig.stands("carl", "busy", None, 0);
    rig.chat.written("carl", "l1");
    assert_eq!(marks(&rig, "captain"), (json!({}), json!(["group:dept-1"])));
}

#[tokio::test]
async fn a_recording_being_heard_and_the_letter_behind_it_have_one_mark() {
    let rig = rig("marks-voice");
    let voice = format!("[[hh-file:{FILE}:4:audio/ogg:voice.ogg]]");
    send(&rig, "captain", "anna", &voice, "l1");
    send(&rig, "captain", "anna", "two", "l2");
    *rig.ship.heard.lock().unwrap() = json!({ "text": null, "hearing": true });
    assert_eq!(marks(&rig, "captain").0, json!({"l1": "delivered", "l2": "delivered"}));
    rig.chat.deliver("anna").await;
    assert_eq!(marks(&rig, "captain").0, json!({"l1": "delivered", "l2": "delivered"}));
}

#[tokio::test]
async fn the_clock_stands_while_the_agent_cannot_take_the_letter_and_goes_when_it_can() {
    let rig = rig("marks-gone");
    send(&rig, "captain", "anna", "one", "l1");
    // Its subscription is gone: known with the first try to give the letter.
    *rig.ship.declared.lock().unwrap() = json!({ "refused": { "code": "no_subscription" } });
    rig.chat.deliver("anna").await;
    assert_eq!(marks(&rig, "captain").0, json!({"l1": "deferred"}));
    *rig.ship.declared.lock().unwrap() = json!({});
    rig.chat.deliver("anna").await;
    // Its computer is not heard: known with no try at all.
    let far = "b".repeat(64);
    moved(&rig, &far);
    let summary = rig.chat.summary(&person("captain")).unwrap();
    assert_eq!(summary["mine"]["open"], json!({"l1": "deferred"}));
    assert_eq!(summary["why"], json!({"anna": {"why": "away"}}));
    // Heard again: the pages are told, and it is one mark with nothing else done.
    rig.ship.computers.lock().unwrap().push(far);
    let before = *rig.chat.news.borrow();
    rig.chat.heard(Ring::Up).await;
    assert!(*rig.chat.news.borrow() > before);
    assert_eq!(marks(&rig, "captain").0, json!({"l1": "delivered"}));
}

#[test]
fn a_person_has_one_mark_until_they_have_seen_the_letter() {
    let rig = rig("person-marks");
    send(&rig, "captain", "boris", "Hello", "l1");
    assert_eq!(marks(&rig, "captain").0, json!({"l1": "delivered"}));
    let at = rig.chat.with(|log, _| Ok(log.letter("l1").unwrap().at));
    rig.chat.read_up_to(&person("boris"), "captain", at.unwrap()).unwrap();
    assert_eq!(marks(&rig, "captain").0, json!({}));
}

#[tokio::test]
async fn what_is_not_typed_yet_is_taken_back_from_an_agent_off_the_crew() {
    let _one = OFF_THE_CREW.lock().await;
    let rig = rig("off");
    rig.ship.crew.lock().unwrap()["members"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id": "off-agent", "name": "Off", "kind": "agent", "subscriptionId": "s1"}));
    send(&rig, "captain", "off-agent", "typed", "l1");
    send(&rig, "captain", "off-agent", "queued", "l2");
    rig.chat.deliver("off-agent").await;
    rig.chat.written("off-agent", "l1");
    rig.asked();
    rig.ship.alarms.lock().unwrap().push("a1");
    // A core that does not answer is asked again by the next round.
    rig.ship.once.lock().unwrap().insert("terminal.stop", "away");
    app_core::exclusion::publish_excluded(["off-agent".to_owned()].into());
    rig.chat.deliver("off-agent").await;
    assert!(rig.chat.concerned().contains(&"off-agent".to_owned()));
    rig.asked();
    rig.ship.alarms.lock().unwrap().push("a1");
    rig.chat.deliver("off-agent").await;
    let cancelled: Vec<(&str, Value)> = rig.asked();
    let named = json!({"agent_id": "off-agent"});
    assert_eq!(
        cancelled,
        [
            ("delivery.status", json!({"agent_id": "off-agent", "delivery_id": "l2"})),
            ("delivery.cancel", json!({"agent_id": "off-agent", "delivery_id": "l2"})),
            ("intent.list", named.clone()),
            ("intent.cancel", json!({"agent_id": "off-agent", "call_id": "off-a1", "intent_id": "a1"})),
            ("terminal.stop", named),
        ]
    );
    assert!(kept_ids(&rig, "off-agent").is_empty());
}

#[tokio::test]
async fn a_letter_rings_the_agents_it_wakes_and_each_gets_it() {
    let rig = rig("ring");
    let mut rung = rig.chat.post.rung.lock().unwrap().take().unwrap();
    send(&rig, "vera", "group:dept-1", "@all, look", "l1");
    let mut agents = Vec::new();
    while let Ok(ring) = rung.try_recv() {
        agents.push(ring);
    }
    let to = |agent: &str| Ring::Agent(agent.to_owned());
    assert_eq!(agents, [to("bob"), to("carl")]);
    let chat = Arc::clone(&rig.chat);
    for ring in agents {
        let Ring::Agent(agent) = ring else { continue };
        chat.deliver(&agent).await;
    }
    assert_eq!(rig.submitted(), ["l1", "l1"]);
}

/// What the core was given since the last look: to whom, which letter, and whether it waits for another.
fn given(rig: &Rig) -> Vec<(String, String, bool)> {
    let asked = rig.asked().into_iter();
    let letters = asked.filter(|(op, _)| *op == "delivery.submit");
    let text = |v: &Value| v.as_str().unwrap().to_owned();
    letters
        .map(|(_, b)| (text(&b["agent_id"]), text(&b["delivery_id"]), b["quiet"] == true))
        .collect()
}

#[tokio::test]
async fn everybody_in_a_group_gets_what_is_said_there_and_only_who_it_is_for_is_woken() {
    let rig = rig("group-all");
    let all = ["anna", "bob", "carl"];
    let to = |agent: &str, id: &str, quiet: bool| (agent.to_owned(), id.to_owned(), quiet);
    let deliver = async || {
        for agent in all {
            rig.chat.deliver(agent).await;
        }
        given(&rig)
    };
    // A person names nobody: all are woken, and the first officer is to answer.
    send(&rig, "captain", "group:crew", "Where do we stand?", "l1");
    assert_eq!(deliver().await, all.map(|agent| to(agent, "l1", false)));
    assert_eq!(all.map(|agent| kept(&rig, agent)), [["l1"], ["l1"], ["l1"]]);
    // A person names one, and an agent nobody: the others get it with their next letter.
    send(&rig, "captain", "group:crew", "@Bob and the numbers?", "l2");
    send(&rig, "bob", "group:crew", "12.", "l3");
    let expected = [
        to("anna", "l2", true), to("anna", "l3", true), to("bob", "l2", false),
        to("carl", "l2", true), to("carl", "l3", true),
    ];
    assert_eq!(deliver().await, expected);
    assert!(deliver().await.is_empty());
    // A sign put on a line goes to nobody else.
    let draft = Draft {
        to: vec!["group:crew".into()],
        text: "👍".into(),
        reaction: true,
        ..Draft::default()
    };
    rig.chat.send(&person("captain"), draft).unwrap();
    assert!(deliver().await.is_empty());
}

#[tokio::test]
async fn a_quiet_letter_gives_no_right_wants_no_answer_and_goes_with_the_turn_that_took_it() {
    let rig = rig("group-quiet");
    send(&rig, "vera", "group:dept-1", "@Bob the numbers?", "l1");
    rig.chat.deliver("carl").await;
    rig.chat.written("carl", "l1");
    assert_eq!(askers(&rig, "carl"), 0);
    assert!(!waits(&rig, "vera", "carl"));
    let late = || rig.chat.late(now_ms() + 3_600_000).unwrap()["agents"].clone();
    assert!(late().as_array().unwrap().iter().all(|row| row["agent"] != "carl"), "{}", late());
    let all = || rig.chat.with(|log, _| Ok(log.all_open_of("carl").len())).unwrap();
    assert_eq!(all(), 1);
    rig.stands("carl", "ready", None, now_ms() + 1);
    rig.chat.deliver("carl").await;
    assert_eq!(all(), 0);
}

#[tokio::test]
async fn what_waits_for_another_letter_is_not_asked_after_one_by_one() {
    let rig = rig("group-ask");
    for id in ["l1", "l2", "l3"] {
        send(&rig, "bob", "group:dept-1", "News", id);
    }
    rig.chat.deliver("carl").await;
    rig.asked();
    rig.chat.deliver("carl").await;
    let asked = rig.asked();
    let ops: Vec<_> = asked.iter().map(|(op, body)| (*op, &body["delivery_id"])).collect();
    assert_eq!(ops, [("delivery.status", &json!("l1"))]);
}

#[tokio::test]
async fn the_answer_of_any_agent_answers_what_was_said_to_all() {
    let rig = rig("group-answer");
    send(&rig, "captain", "group:crew", "Who has the numbers?", "l1");
    let late = || {
        let late = rig.chat.late(now_ms() + 3_600_000).unwrap();
        let agents = late["agents"].as_array().unwrap().iter();
        agents.map(|row| row["agent"].as_str().unwrap().to_owned()).collect::<Vec<_>>()
    };
    for agent in ["bob", "carl"] {
        rig.chat.deliver(agent).await;
        rig.chat.written(agent, "l1");
    }
    assert_eq!(late(), ["anna"]);
    send(&rig, "bob", "group:crew", "I have them.", "l2");
    assert!(late().is_empty());
    rig.chat.deliver("anna").await;
    rig.chat.written("anna", "l1");
    assert!(late().is_empty());
}

#[tokio::test]
async fn a_recording_of_a_quiet_letter_goes_as_its_words() {
    let rig = rig("group-voice");
    let line = format!("[[hh-file:{FILE}:4:audio/ogg:voice.ogg]]");
    *rig.ship.heard.lock().unwrap() = json!({ "text": "Look at it.", "hearing": false });
    send(&rig, "vera", "group:dept-1", &format!("@Bob\n{line}"), "l1");
    rig.chat.deliver("carl").await;
    let asked = rig.asked();
    let (_, letter) = asked.iter().find(|(op, _)| *op == "delivery.submit").unwrap();
    assert_eq!(letter["text"], "@Bob\nfile: voice.ogg (its words: Look at it.)");
    assert!(letter.get("files").is_none());
}

#[tokio::test]
async fn a_file_of_a_quiet_letter_is_named_and_not_carried() {
    let rig = rig("group-file");
    let line = format!("[[hh-file:{FILE}:4:application/pdf:plan.pdf]]");
    send(&rig, "vera", "group:dept-1", &format!("@Bob look\n{line}"), "l1");
    rig.chat.deliver("carl").await;
    let asked = rig.asked();
    let (_, letter) = asked.iter().find(|(op, _)| *op == "delivery.submit").unwrap();
    assert_eq!(letter["text"], "@Bob look\nfile: plan.pdf");
    assert!(letter.get("files").is_none());
}

#[tokio::test(start_paused = true)]
async fn the_one_timer_of_the_ship_calls_the_round_every_minute() {
    static GONE: tokio::sync::Notify = tokio::sync::Notify::const_new();
    app_platform::ports::round::give(|| GONE.notify_one());
    let rig = rig("round");
    send(&rig, "captain", "anna", "Hello", "l1");
    // A limit ends with no news: only the timer brings the letter.
    *rig.ship.declared.lock().unwrap() = json!({"refused": {"code": "limit", "why": "used up"}});
    rig.chat.deliver("anna").await;
    *rig.ship.declared.lock().unwrap() = json!({});
    if let Some(rung) = rig.chat.post.rung.lock().unwrap().as_mut() {
        while rung.try_recv().is_ok() {}
    }
    let began = tokio::time::Instant::now();
    tokio::spawn(super::run(Arc::clone(&rig.chat)));
    for minute in 1..=2 {
        GONE.notified().await;
        assert_eq!(began.elapsed().as_secs(), minute * 60);
    }
    assert_eq!(rig.submitted(), ["l1"]);
}

#[tokio::test]
async fn an_agent_is_watched_once_for_each_start_of_the_core() {
    let rig = rig("watch");
    let watches = || {
        let asked = rig.asked().into_iter();
        asked.filter(|(op, _)| *op == "delivery.watch").count()
    };
    send(&rig, "captain", "anna", "one", "l1");
    rig.chat.deliver("anna").await;
    send(&rig, "captain", "anna", "two", "l2");
    rig.chat.deliver("anna").await;
    assert_eq!(watches(), 1);
    rig.chat.heard(Ring::Up).await;
    rig.chat.deliver("anna").await;
    assert_eq!(watches(), 1);
}

#[tokio::test]
async fn a_letter_refused_for_good_does_not_hold_those_behind_it() {
    let rig = rig("refused");
    let file = format!("Look\n[[hh-file:{FILE}:4:application/pdf:a.pdf]]");
    send(&rig, "captain", "anna", &file, "l1");
    send(&rig, "captain", "anna", "two", "l2");
    // What may pass stops the round, a refused file too.
    rig.ship.refuses.lock().unwrap().insert("delivery.upload", "away");
    rig.chat.deliver("anna").await;
    assert!(rig.submitted().is_empty());
    assert_eq!(rig.chat.why("anna"), Some(json!({"why": "file"})));
    rig.ship.refuses.lock().unwrap().clear();
    rig.ship.refuses.lock().unwrap().insert("l1", "invalid_request");
    rig.chat.deliver("anna").await;
    assert_eq!(rig.submitted(), ["l2"]);
    assert_eq!(rig.chat.why("anna"), Some(json!({"why": "file"})));
    assert!(waits(&rig, "captain", "anna"));
}

#[tokio::test]
async fn a_writer_without_a_name_is_the_author_by_their_id() {
    let rig = rig("author");
    rig.ship.crew.lock().unwrap()["members"][0]["name"] = json!("");
    send(&rig, "captain", "anna", "Hi", "l1");
    rig.chat.deliver("anna").await;
    assert_eq!(rig.asked().last().unwrap().1["author"], "captain");
}

#[tokio::test]
async fn a_reset_of_its_memory_ends_the_talk_at_the_core_before_the_next_letter() {
    let rig = rig("reset");
    // Its own id: the resets too are one for every test.
    rig.ship.crew.lock().unwrap()["members"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id": "reset-agent", "name": "Rex", "kind": "agent", "subscriptionId": "s1"}));
    send(&rig, "captain", "reset-agent", "given before", "l0");
    rig.chat.deliver("reset-agent").await;
    rig.ship.statuses.lock().unwrap().insert("l0".into(), "queued");
    send(&rig, "captain", "reset-agent", "before", "l1");
    rig.asked();
    let at = rig.chat.with(|log, _| Ok(log.letter("l1").unwrap().at)).unwrap();
    app_core::exclusion::publish_resets([("reset-agent".to_owned(), at)].into());
    send(&rig, "captain", "reset-agent", "after", "l2");
    // A call of the ship is pending: nothing is given into the old talk.
    rig.ship.once.lock().unwrap().insert("memory.reset", "busy");
    rig.chat.deliver("reset-agent").await;
    assert!(rig.submitted().is_empty());
    rig.chat.deliver("reset-agent").await;
    let asked = rig.asked();
    let ops: Vec<&str> = asked.iter().map(|(op, _)| *op).collect();
    let body = &asked.iter().find(|(op, _)| *op == "memory.reset").unwrap().1;
    assert_eq!(*body, json!({"agent_id": "reset-agent", "revision": 3, "request_id": format!("reset-{at}")}));
    assert!(ops.iter().position(|op| *op == "terminal.stop") < ops.iter().position(|op| *op == "memory.reset"));
    let submitted: Vec<&Value> = asked.iter().filter(|(op, _)| *op == "delivery.submit").map(|(_, b)| &b["delivery_id"]).collect();
    assert_eq!(submitted, ["l2"]);
    // Carried out once, after a restart of the server too.
    let mut rig = rig;
    rig.restart();
    rig.chat.deliver("reset-agent").await;
    assert!(rig.asked().iter().all(|(op, _)| *op != "memory.reset"));
}

#[tokio::test]
async fn what_is_given_before_a_reset_is_taken_back() {
    let rig = rig("reset-given");
    rig.ship.crew.lock().unwrap()["members"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id": "reset-queued", "name": "Rey", "kind": "agent", "subscriptionId": "s1"}));
    send(&rig, "captain", "reset-queued", "queued", "l1");
    rig.chat.deliver("reset-queued").await;
    rig.asked();
    let at = rig.chat.with(|log, _| Ok(log.letter("l1").unwrap().at)).unwrap();
    app_core::exclusion::publish_resets([("reset-queued".to_owned(), at)].into());
    rig.chat.deliver("reset-queued").await;
    assert!(rig.asked().contains(&("delivery.cancel", json!({"agent_id": "reset-queued", "delivery_id": "l1"}))));
}

#[tokio::test]
async fn a_write_of_unknown_outcome_is_left_to_the_core() {
    let rig = rig("uncertain");
    send(&rig, "captain", "anna", "Hello", "l1");
    rig.chat.deliver("anna").await;
    rig.asked();
    rig.ship.statuses.lock().unwrap().insert("l1".into(), "uncertain");
    rig.chat.deliver("anna").await;
    let asked = rig.asked();
    assert!(asked.iter().all(|(op, _)| !matches!(*op, "delivery.resolve" | "delivery.submit")), "{asked:?}");
    // Once the core has settled it, the letter leaves the tray.
    assert_eq!(kept_ids(&rig, "anna"), ["l1"]);
    rig.ship.statuses.lock().unwrap().insert("l1".into(), "written");
    rig.chat.deliver("anna").await;
    assert!(kept_ids(&rig, "anna").is_empty());
}

#[tokio::test]
async fn letters_of_an_agent_the_core_does_not_know_are_given_again() {
    let rig = rig("unknown-agent");
    send(&rig, "captain", "anna", "Hello", "l1");
    rig.chat.deliver("anna").await;
    rig.asked();
    rig.chat.heard(Ring::Up).await;
    rig.ship.once.lock().unwrap().insert("delivery.watch", "not_found");
    rig.chat.deliver("anna").await;
    assert_eq!(rig.submitted(), ["l1"]);
}

#[tokio::test]
async fn a_letter_cancelled_at_a_core_is_given_there_under_its_next_name() {
    let rig = rig("cancelled");
    send(&rig, "captain", "anna", "Hello", "l1");
    rig.chat.deliver("anna").await;
    rig.asked();
    // Cancelled when the agent left this computer; now it is back.
    rig.ship.statuses.lock().unwrap().insert("l1".into(), "cancelled");
    rig.chat.deliver("anna").await;
    assert_eq!(rig.submitted(), ["l1.2"]);
    // And once more: there and back again.
    rig.ship.statuses.lock().unwrap().insert("l1.2".into(), "cancelled");
    rig.chat.deliver("anna").await;
    assert_eq!(rig.submitted(), ["l1.3"]);
    rig.chat.written("anna", "l1.3");
    assert!(kept_ids(&rig, "anna").is_empty());
}

#[tokio::test]
async fn a_file_that_was_not_carried_this_time_holds_the_letters_behind_it() {
    let rig = rig("carry");
    let file = format!("Look\n[[hh-file:{FILE}:4:application/pdf:a.pdf]]");
    send(&rig, "captain", "anna", &file, "l1");
    send(&rig, "captain", "anna", "two", "l2");
    *rig.ship.carries.lock().unwrap() = false;
    rig.chat.deliver("anna").await;
    assert!(rig.submitted().is_empty());
    assert_eq!(rig.chat.why("anna"), Some(json!({"why": "file"})));
}

#[tokio::test]
async fn a_letter_with_a_recording_waits_for_its_words_and_no_other_letter_waits_with_it() {
    let mut rig = rig("voice");
    let voice = format!("[[hh-file:{FILE}:4:audio/ogg:voice.ogg]]");
    send(&rig, "captain", "anna", &voice, "l1");
    send(&rig, "captain", "anna", "two", "l2");
    send(&rig, "captain", "carl", "three", "l3");
    *rig.ship.heard.lock().unwrap() = json!({ "text": null, "hearing": true });
    rig.chat.deliver("anna").await;
    rig.chat.deliver("carl").await;
    assert_eq!(rig.submitted(), ["l2", "l3"]);
    assert_eq!(rig.chat.why("anna"), None);
    rig.restart();
    *rig.ship.heard.lock().unwrap() = json!({ "text": "Send the report.", "hearing": false });
    rig.chat.deliver("anna").await;
    let (op, letter) = rig.asked().pop().unwrap();
    assert_eq!((op, &letter["delivery_id"]), ("delivery.submit", &json!("l1")));
    assert_eq!(letter["text"], "voice.ogg (its words: Send the report.)");
    assert_eq!(letter["files"][0]["name"], "voice.ogg");
}

#[tokio::test]
async fn a_recording_without_words_goes_as_it_is() {
    let rig = rig("silent");
    let voice = format!("Look\n[[hh-file:{FILE}:4:audio/ogg:voice.ogg]]");
    for (id, text) in [("l1", json!(null)), ("l2", json!(""))] {
        *rig.ship.heard.lock().unwrap() = json!({ "text": text, "hearing": false });
        send(&rig, "captain", "anna", &voice, id);
        rig.chat.deliver("anna").await;
        let (_, letter) = rig.asked().pop().unwrap();
        assert_eq!((&letter["delivery_id"], &letter["text"]), (&json!(id), &json!("Look")));
    }
}

/// Anna signs in on the computer `machine` and sits there from now on.
fn moved(rig: &Rig, machine: &str) {
    let mut crew = rig.ship.crew.lock().unwrap();
    let id = format!("at-{machine}");
    let at = json!({"id": id, "profileId": "p", "provider": "Claude", "machineId": machine, "enabled": true});
    crew["subscriptions"].as_array_mut().unwrap().push(at);
    let anna = crew["members"].as_array_mut().unwrap().iter_mut().find(|m| m["id"] == "anna");
    anna.unwrap()["subscriptionId"] = id.into();
}

#[tokio::test]
async fn an_agent_moved_to_another_computer_is_watched_at_the_core_there() {
    let rig = rig("moved-watch");
    send(&rig, "captain", "anna", "one", "l1");
    rig.chat.deliver("anna").await;
    rig.asked();
    moved(&rig, &"b".repeat(64));
    rig.chat.deliver("anna").await;
    assert!(rig.asked().iter().any(|(op, _)| *op == "delivery.watch"));
}

/// Anna has the letter of a person and one of an agent typed here and one more in the queue, and is moved to the
/// computer `b`. Both computers are heard, and both cores list her.
async fn moved_away(name: &str) -> (Rig, String) {
    let rig = rig(name);
    send(&rig, "captain", "anna", "typed", "l1");
    send(&rig, "carl", "anna", "also typed", "l2");
    send(&rig, "captain", "anna", "queued", "l3");
    rig.chat.deliver("anna").await;
    for id in ["l1", "l2"] {
        rig.ship.statuses.lock().unwrap().insert(id.into(), "written");
        rig.chat.written("anna", id);
    }
    let new = "b".repeat(64);
    moved(&rig, &new);
    *rig.ship.computers.lock().unwrap() = vec![new.clone()];
    let lists = [(String::new(), vec!["carl", "peer_x", "anna"]), (new.clone(), vec!["anna"])];
    rig.ship.lists.lock().unwrap().extend(lists);
    rig.asked();
    (rig, new)
}

#[tokio::test]
async fn an_agent_at_work_where_it_left_ends_its_turn_there_first() {
    let (rig, _) = moved_away("busy").await;
    rig.ship.frames.lock().unwrap().insert(String::new(), "busy");
    rig.chat.leave().await;
    assert!(rig.asked().iter().all(|(op, _)| !["terminal.stop", "delivery.cancel"].contains(op)));
    // Meanwhile the record says that it ends a turn here, also once it has answered.
    let at_turn = |at: &str| rig.chat.at_turn("anna", at).unwrap()["yes"] == true;
    send(&rig, "anna", "captain", "Done", "a1");
    rig.chat.deliver("anna").await;
    assert!(at_turn("") && !at_turn(&"c".repeat(64)));
    rig.asked();
    // Nothing given there goes to the new computer, a new letter does.
    send(&rig, "captain", "anna", "new", "l4");
    rig.chat.deliver("anna").await;
    assert_eq!(rig.submitted(), ["l4"]);
    // The turn ended: the agent's letter was taken in, the person's one is still to be answered.
    rig.ship.frames.lock().unwrap().insert(String::new(), "ready");
    rig.chat.leave().await;
    assert!(rig.asked().iter().any(|(op, _)| *op == "terminal.stop"));
    // Called off: the answered letter is done, and the computer has no say any more.
    assert!(!at_turn(""));
    assert_eq!(kept(&rig, "anna"), ["l3", "l4"]);
    rig.ship.statuses.lock().unwrap().remove("l3");
    rig.chat.deliver("anna").await;
    assert_eq!(rig.submitted(), ["l3"]);
}

#[tokio::test]
async fn a_turn_cut_by_a_limit_is_begun_anew_where_the_agent_sits() {
    let (rig, new) = moved_away("limit").await;
    rig.ship.frames.lock().unwrap().insert(String::new(), "blocked");
    rig.ship.alarms.lock().unwrap().push("a1");
    rig.chat.leave().await;
    let asked = rig.asked();
    let of_here: Vec<&str> = asked.iter().filter(|(_, body)| body["at"] == "").map(|(op, _)| *op).collect();
    assert_eq!(
        of_here,
        ["delivery.status", "delivery.cancel", "intent.list", "intent.cancel", "terminal.stop"]
    );
    // The core it sits at is not asked to cancel anything.
    assert!(asked.iter().all(|(op, body)| body["at"] != new.as_str() || *op == "delivery.status"));
    assert_eq!(kept(&rig, "anna"), ["l1", "l2", "l3"]);
    rig.ship.statuses.lock().unwrap().clear();
    rig.chat.deliver("anna").await;
    assert_eq!(rig.submitted(), ["l1", "l2", "l3"]);
}

#[tokio::test]
async fn what_a_computer_that_is_away_was_given_goes_where_the_agent_sits() {
    let (rig, _) = moved_away("away").await;
    moved(&rig, &"c".repeat(64));
    // The first move gave nothing: all of it is still with the computer here, which is always heard.
    rig.chat.leave().await;
    rig.asked();
    rig.ship.statuses.lock().unwrap().clear();
    rig.chat.deliver("anna").await;
    assert_eq!(rig.submitted(), ["l1", "l2", "l3"]);
    // Now the computer that has them is away when the agent is moved back.
    let back = json!("s1");
    rig.ship.crew.lock().unwrap()["members"][3]["subscriptionId"] = back;
    rig.ship.statuses.lock().unwrap().clear();
    rig.ship.computers.lock().unwrap().clear();
    rig.chat.deliver("anna").await;
    assert_eq!(rig.submitted(), ["l1", "l2", "l3"]);
}

#[tokio::test]
async fn back_at_a_computer_that_did_not_hear_it_left_nothing_typed_meanwhile_is_typed_again() {
    let rig = rig("back");
    send(&rig, "captain", "anna", "Hello", "l1");
    rig.chat.deliver("anna").await;
    // Typed at the other computer; the core here still has it in its queue.
    rig.chat.written("anna", "l1");
    let at = "b".repeat(64);
    let _ = rig.chat.with(|log, _| {
        let _ = log.go_through("anna", |open| {
            open.given = Some(at.clone());
            true
        });
        Ok(())
    });
    rig.ship.crew.lock().unwrap()["members"][3]["subscriptionId"] = json!("s1");
    rig.ship.lists.lock().unwrap().insert(String::new(), vec!["anna"]);
    rig.asked();
    rig.chat.leave().await;
    let named = json!({"agent_id": "anna", "delivery_id": "l1", "at": ""});
    assert_eq!(rig.asked(), [("delivery.status", named.clone()), ("delivery.cancel", named)]);
}

#[tokio::test]
async fn a_letter_typed_where_the_agent_ends_its_turn_is_noted_at_once_and_not_given_again() {
    let (rig, _) = moved_away("late").await;
    rig.ship.frames.lock().unwrap().insert(String::new(), "busy");
    // The one that waited in the queue there is typed after the move, and answered before the round.
    rig.chat.heard(Ring::Written("anna".into(), "l3".into())).await;
    send(&rig, "anna", "captain", "Done", "a1");
    rig.ship.frames.lock().unwrap().insert(String::new(), "ready");
    rig.chat.leave().await;
    rig.asked();
    rig.chat.deliver("anna").await;
    assert!(rig.submitted().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_recording_whose_words_are_not_ready_is_tried_again_in_a_few_seconds_and_once() {
    let rig = rig("hearing-again");
    let voice = format!("[[hh-file:{FILE}:4:audio/ogg:voice.ogg]]");
    send(&rig, "captain", "anna", &voice, "l1");
    *rig.ship.heard.lock().unwrap() = json!({ "text": null, "hearing": true });
    let mut rung = rig.chat.post.rung.lock().unwrap().take().unwrap();
    while rung.try_recv().is_ok() {}
    let began = tokio::time::Instant::now();
    // Rung twice while it is being heard: one more try is due, not two.
    rig.chat.deliver("anna").await;
    rig.chat.deliver("anna").await;
    let soon = std::time::Duration::from_secs(30);
    let ring = tokio::time::timeout(soon, rung.recv()).await;
    assert_eq!(ring, Ok(Some(Ring::Agent("anna".into()))));
    assert_eq!(began.elapsed().as_secs(), 3);
    let more = tokio::time::timeout(std::time::Duration::from_secs(30), rung.recv()).await;
    assert!(more.is_err(), "{more:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_former_reason_goes_as_soon_as_the_core_takes_the_agent_again() {
    let rig = rig("reason-over");
    let voice = format!("[[hh-file:{FILE}:4:audio/ogg:voice.ogg]]");
    send(&rig, "captain", "anna", &voice, "l1");
    *rig.ship.declared.lock().unwrap() = json!({"refused": {"code": "limit", "why": "used up"}});
    rig.chat.deliver("anna").await;
    assert_eq!(rig.chat.why("anna"), Some(json!({"why": "limit"})));
    *rig.ship.declared.lock().unwrap() = json!({});
    rig.ship.media.lock().unwrap().clear();
    // The words take long: the recognition does not come back while this is held.
    let recognising = rig.ship.heard.lock().unwrap();
    let chat = Arc::clone(&rig.chat);
    let delivery = tokio::spawn(async move { chat.deliver("anna").await });
    let soon = std::time::Duration::from_secs(5);
    let began = std::time::Instant::now();
    while !rig.ship.media.lock().unwrap().iter().any(|(op, _)| op == "words") {
        assert!(began.elapsed() < soon, "the words are asked for");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(rig.chat.why("anna"), None);
    drop(recognising);
    let done = tokio::time::timeout(soon, delivery).await;
    done.expect("the delivery ends").unwrap();
}

/// The event of a core that tells the first words of an agent.
fn said(rig: &Rig, agent: &str, letter: &str, to: &str, text: &str) {
    rig.chat.said(&json!({
        "agent_id": agent, "delivery_id": letter, "reply_ref": to, "text": text, "alone": true
    }));
}

#[tokio::test]
async fn only_a_persons_letter_that_asks_wants_first_words() {
    let rig = rig("wants");
    send(&rig, "captain", "anna", "The numbers?", "l1");
    send(&rig, "carl", "anna", "Mine are ready", "l2");
    send(&rig, "task-turns", "anna", "A task for you", "l3");
    let reaction = Draft {
        to: vec!["anna".into()],
        text: "+".into(),
        reaction: true,
        ..Draft::default()
    };
    rig.chat.send(&person("captain"), reaction).unwrap();
    rig.chat.deliver("anna").await;
    let asked = rig.asked().into_iter();
    let flags: Vec<bool> = asked
        .filter(|(op, _)| *op == "delivery.submit")
        .map(|(_, body)| body["first_words"] == true)
        .collect();
    assert_eq!(flags, [true, false, false, false]);
}

#[tokio::test]
async fn first_words_are_a_letter_of_the_agent_and_the_question_stays_open() {
    let rig = rig("words");
    send(&rig, "captain", "anna", "The numbers?", "l1");
    rig.chat.deliver("anna").await;
    rig.chat.heard(Ring::Written("anna".into(), "l1".into())).await;
    rig.stands("anna", "busy", None, now_ms());
    send(&rig, "vera", "group:dept-1", "@Carl and yours?", "l2");

    assert_eq!(marks(&rig, "captain").1, json!(["anna"]));
    said(&rig, "anna", "l1", "captain", "On it.");
    said(&rig, "anna", "l1", "captain", "On it.");
    assert_eq!(rig.words(&person("captain"), Some("anna")), ["The numbers?", "On it."]);
    // Still at work for who asked, and with their rights; what comes next is not being written.
    assert_eq!(marks(&rig, "captain").1, json!([]));
    assert_eq!(askers(&rig, "anna"), 1);

    // The turn ends: the question has had no answer.
    rig.stands("anna", "ready", None, now_ms() + 1);
    rig.chat.deliver("anna").await;
    assert_eq!(kept(&rig, "anna"), ["l1"]);
    send(&rig, "anna", "captain", "Done: 12.", "l3");
    rig.chat.deliver("anna").await;
    assert!(kept(&rig, "anna").is_empty());
}

#[tokio::test]
async fn work_after_the_turn_of_an_unanswered_letter_is_not_writing_to_its_writer() {
    let rig = rig("silent");
    send(&rig, "captain", "anna", "No more archives, please", "l1");
    rig.chat.deliver("anna").await;
    rig.chat.heard(Ring::Written("anna".into(), "l1".into())).await;
    rig.stands("anna", "busy", None, now_ms());
    assert_eq!(marks(&rig, "captain").1, json!(["anna"]));
    // The turn ends without a word, and the agent goes on with what others ask.
    rig.stands("anna", "ready", None, now_ms() + 1);
    rig.chat.deliver("anna").await;
    rig.stands("anna", "busy", None, now_ms() + 2);
    rig.chat.deliver("anna").await;
    let summary = rig.chat.summary(&person("captain")).unwrap();
    assert_eq!((&summary["writing"], &summary["doing"]), (&json!([]), &json!({})));
    assert_eq!(kept(&rig, "anna"), ["l1"]);
}

#[tokio::test]
async fn first_words_reach_only_the_conversation_of_their_letter() {
    let rig = rig("apart");
    send(&rig, "captain", "carl", "The numbers?", "l1");
    rig.chat.deliver("carl").await;
    rig.chat.heard(Ring::Written("carl".into(), "l1".into())).await;
    said(&rig, "carl", "l1", "captain", "On it.");
    // A member writes into the captain's turn: nothing said before is theirs.
    send(&rig, "vera", "group:dept-1", "@Carl and yours?", "l2");
    rig.chat.deliver("carl").await;
    rig.chat.heard(Ring::Written("carl".into(), "l2".into())).await;
    assert_eq!(rig.words(&person("vera"), Some("group:dept-1")), ["@Carl and yours?"]);
    assert_eq!(askers(&rig, "carl"), 2);
}

#[tokio::test]
async fn words_of_a_turn_with_other_work_are_for_the_captain_while_nobody_else_asks() {
    let rig = rig("amid");
    let amid = |letter: &str, to: &str| {
        rig.chat.said(&json!({
            "agent_id": "carl", "delivery_id": letter, "reply_ref": to, "text": "I see it.", "alone": false
        }));
    };
    send(&rig, "task-turns", "carl", "A task for you", "l0");
    send(&rig, "captain", "carl", "The numbers?", "l1");
    amid("l1", "captain");
    assert_eq!(rig.words(&person("captain"), Some("carl")), ["The numbers?", "I see it."]);

    send(&rig, "vera", "group:dept-1", "@Carl and yours?", "l2");
    amid("l2", "group:dept-1");
    assert_eq!(rig.words(&person("vera"), Some("group:dept-1")), ["@Carl and yours?"]);
    send(&rig, "captain", "carl", "And now?", "l3");
    amid("l3", "captain");
    assert_eq!(rig.words(&person("captain"), Some("carl")), ["The numbers?", "I see it.", "And now?"]);
}

#[tokio::test]
async fn an_agent_in_a_turn_is_told_busy_and_the_ships_free_moment_is_marked_for_the_card() {
    let rig = rig("moment");
    let world = crew_principal("world", "World");
    let busy = || rig.chat.unread("world", "anna", None).unwrap()["busy"].clone();
    rig.send(&world, "anna", "A moment").unwrap();
    rig.chat.deliver("anna").await;
    assert_eq!(busy(), json!(false));
    rig.stands("anna", "busy", None, 0);
    rig.chat.written("anna", &rig.submitted()[0]);
    assert_eq!(busy(), json!(true));
    let card = rig.chat.summary(&person("captain")).unwrap()["doing"]["anna"].clone();
    assert_eq!(card["moment"], json!(true));
}
