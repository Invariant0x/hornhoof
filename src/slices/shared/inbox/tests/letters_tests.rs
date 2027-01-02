//! Letters: who writes to whom, who sees what, and that none is lost or doubled.

use super::{
    chat::Ask,
    groups::Making,
    stand_in::{FILE, Rig, agent, code, person, rig, OFF_THE_CREW},
};
use app_core::access::{Access, Principal};
use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use tower::ServiceExt;

const CAPTAIN: fn() -> Principal = || person("captain");

fn with(talk: &str) -> Ask {
    Ask {
        with: Some(talk.into()),
        ..Ask::default()
    }
}

#[test]
fn a_letter_says_who_wrote_it_by_the_sign_in_and_not_by_itself() {
    let rig = rig("who");
    let letter = rig.send(&CAPTAIN(), "anna", "Check the report").unwrap();
    assert_eq!(
        serde_json::to_value(&letter.from).unwrap(),
        json!({"kind": "person", "id": "captain", "name": "Ivan"})
    );
    let letter = rig.send(&agent("anna"), "captain", "Done").unwrap();
    assert_eq!(
        serde_json::to_value(&letter.from).unwrap(),
        json!({"kind": "agent", "id": "anna", "name": "Anna"})
    );
    let letter = rig
        .send(
            &app_platform::documents::crew_principal("schedules", "Schedules"),
            "anna",
            "It is nine",
        )
        .unwrap();
    assert_eq!(
        serde_json::to_value(&letter.from).unwrap(),
        json!({"kind": "ship", "id": "schedules", "name": "Schedules"})
    );
}

#[test]
fn one_letter_goes_to_two_agents_and_each_talk_has_it() {
    let rig = rig("two");
    let letter = rig
        .send(&CAPTAIN(), "anna carl anna", "Meet at nine")
        .unwrap();
    assert_eq!(letter.to, ["anna", "carl"]);
    assert_eq!(rig.words(&CAPTAIN(), Some("anna")), ["Meet at nine"]);
    assert_eq!(rig.words(&CAPTAIN(), Some("carl")), ["Meet at nine"]);
    assert_eq!(rig.words(&CAPTAIN(), None), ["Meet at nine"]);
}

#[test]
fn the_same_id_is_one_letter_and_from_somebody_else_another() {
    let mut rig = rig("same");
    let first = rig.send_as(&CAPTAIN(), "anna", "Once", Some("m1")).unwrap();
    rig.restart();
    let again = rig.send_as(&CAPTAIN(), "anna", "Once", Some("m1")).unwrap();
    assert_eq!(first, again);
    let other = rig
        .send_as(&agent("carl"), "anna", "Mine", Some("m1"))
        .unwrap();
    assert_ne!(other.id, first.id);
    assert_eq!(
        rig.send_as(&agent("carl"), "anna", "Mine", Some("m1"))
            .unwrap(),
        other
    );
    assert_eq!(rig.words(&CAPTAIN(), Some("anna")), ["Once"]);
    assert_eq!(rig.words(&agent("carl"), Some("anna")), ["Mine"]);
}

#[test]
fn an_agent_may_put_words_for_a_messenger_below_its_letter_and_a_person_may_not() {
    let rig = rig("below");
    let below = |who: &_, to: &str| {
        let draft = serde_json::from_value(json!({ "to": [to], "text": "plan", "below": "whole" }));
        rig.chat.send(who, draft.unwrap()).unwrap().below
    };
    assert_eq!(below(&agent("anna"), "captain").as_deref(), Some("whole"));
    assert_eq!(below(&CAPTAIN(), "anna"), None);
}

#[test]
fn a_name_in_quoted_words_names_nobody() {
    let rig = rig("quoted");
    let woken = |text: &str| rig.send(&CAPTAIN(), "group:crew", text).unwrap().to;
    assert_eq!(woken("@Carl look"), ["group:crew", "carl"]);
    let quoted = app_platform::ports::incoming::reaction("👍", "@Carl look");
    assert_eq!(woken(&quoted), ["group:crew", "anna"]);
}

#[test]
fn another_letter_under_a_used_id_is_refused_and_not_lost() {
    let rig = rig("used-id");
    rig.send_as(&agent("carl"), "anna", "First", Some("reply-1")).unwrap();
    for (to, words) in [("anna", "Second"), ("bob", "First")] {
        let said = rig.send_as(&agent("carl"), to, words, Some("reply-1"));
        assert_eq!(code(said), "used_id", "{to} {words}");
    }
    assert_eq!(rig.words(&agent("carl"), Some("anna")), ["First"]);
}

#[test]
fn a_repeat_into_a_group_is_the_same_letter_whoever_is_to_answer_by_then() {
    let rig = rig("group-repeat");
    let send = |to: &str| rig.send_as(&person("vera"), to, "Good morning", Some("m1"));
    let first = send("group:dept-1").unwrap();
    assert_eq!(send("group:dept-1 carl").unwrap(), first);
}

#[test]
fn who_is_unknown_and_who_may_not_is_refused_with_a_code_and_nothing_is_written() {
    let rig = rig("refused");
    let boris = person("boris");
    assert_eq!(code(rig.send(&CAPTAIN(), "anna nobody", "Hi")), "not_found");
    assert_eq!(code(rig.send(&boris, "anna", "Hi")), "not_allowed");
    assert_eq!(code(rig.send(&boris, "group:dept-1", "Hi")), "not_member");
    assert_eq!(code(rig.send(&boris, "bob", "  ")), "bad_request");
    assert_eq!(
        code(rig.send_as(&boris, "bob", "Hi", Some("a\nb"))),
        "bad_request"
    );
    assert_eq!(
        code(rig.send(&CAPTAIN(), "group:crew group:dept-1", "Hi")),
        "not_allowed"
    );
    assert!(rig.words(&CAPTAIN(), None).is_empty() && rig.words(&boris, None).is_empty());
    // Their own agent, and one who wrote to them.
    rig.send(&boris, "bob", "Hello").unwrap();
    rig.send(&agent("anna"), "boris", "A question").unwrap();
    rig.send(&boris, "anna", "An answer").unwrap();
    // A letter in a group opens no talk.
    rig.send(&agent("carl"), "group:crew", "Hello all").unwrap();
    assert_eq!(code(rig.send(&boris, "carl", "Hi")), "not_allowed");
}

#[test]
fn nobody_else_sees_a_talk() {
    let rig = rig("private");
    let boris = person("boris");
    rig.send(&boris, "bob", "Between us").unwrap();
    rig.send(&agent("bob"), "boris", "Of course").unwrap();
    rig.send(&agent("bob"), "carl", "Help me").unwrap();
    assert_eq!(rig.words(&boris, Some("bob")), ["Between us", "Of course"]);
    assert_eq!(rig.words(&boris, None), ["Between us", "Of course"]);
    assert!(
        rig.words(&CAPTAIN(), Some("bob")).is_empty() && rig.words(&CAPTAIN(), None).is_empty()
    );
    let of_box = |of: &str| Ask {
        of_box: Some(of.into()),
        ..Ask::default()
    };
    assert_eq!(
        code(rig.chat.letters(&boris, &of_box("bob"), 1000)),
        "forbidden"
    );
    assert!(rig.page(&CAPTAIN(), of_box("bob")).0.is_empty());
    assert_eq!(rig.page(&CAPTAIN(), of_box("carl")).0.len(), 1);
}

#[test]
fn a_group_is_seen_by_its_people_and_the_named_are_to_answer() {
    let rig = rig("group");
    let vera = person("vera");
    let to = |text: &str| rig.send(&vera, "group:dept-1", text).unwrap().to;
    // Nobody is named and the first officer is not in it.
    assert_eq!(to("Good morning"), ["group:dept-1", "bob", "carl"]);
    assert_eq!(to("@bob, and you?"), ["group:dept-1", "bob"]);
    assert_eq!(to("@Bobby is nobody"), ["group:dept-1", "bob", "carl"]);
    assert_eq!(to("@ALL to the deck"), ["group:dept-1", "bob", "carl"]);
    assert_eq!(to("@все на палубу"), ["group:dept-1", "bob", "carl"]);
    // Beside a group its own agents may be named, as an answer to one of them is.
    assert_eq!(
        rig.send(&vera, "group:dept-1 carl", "Yes").unwrap().to,
        ["group:dept-1", "carl"]
    );
    assert_eq!(
        code(rig.send(&vera, "group:dept-1 anna", "Yes")),
        "not_allowed"
    );
    // An agent does not wake itself.
    assert_eq!(
        rig.send(&agent("bob"), "Sales", "@all done").unwrap().to,
        ["group:dept-1", "carl"]
    );
    assert_eq!(rig.words(&CAPTAIN(), Some("group:dept-1")).len(), 7);
    assert_eq!(
        code(
            rig.chat
                .letters(&person("boris"), &with("group:dept-1"), 1000)
        ),
        "not_member"
    );
    assert_eq!(
        code(rig.chat.letters(&agent("anna"), &with("Sales"), 1000)),
        "not_member"
    );
    // What was said in a group is no part of a talk between two.
    assert!(rig.words(&vera, Some("bob")).is_empty());
}

#[test]
fn people_make_groups_of_those_they_may_write_to() {
    let mut rig = rig("making");
    let make = |rig: &Rig, who: &str, group: Value| {
        let making: Making = serde_json::from_value(group).unwrap();
        rig.chat.make_group(&person(who), making)
    };
    assert_eq!(
        code(make(
            &rig,
            "boris",
            json!({"name": "Mine", "members": ["anna"]})
        )),
        "not_allowed"
    );
    assert_eq!(
        code(make(
            &rig,
            "boris",
            json!({"name": "Mine", "departmentIds": ["dept-1"]})
        )),
        "not_member"
    );
    assert_eq!(
        code(make(&rig, "boris", json!({"name": " \n "}))),
        "bad_request"
    );
    let group = make(
        &rig,
        "captain",
        json!({"name": "Launch", "members": ["anna", "boris"], "departmentIds": ["dept-1"]}),
    )
    .unwrap();
    assert_eq!(
        (group.name.as_str(), group.members.as_slice()),
        (
            "Launch",
            ["anna", "bob", "carl"].map(String::from).as_slice()
        )
    );
    rig.restart();
    let of = |who: &str| {
        let groups = rig.chat.groups(&person(who)).unwrap();
        let groups = groups["groups"].as_array().unwrap().clone();
        groups
            .iter()
            .map(|g| g["name"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(of("captain"), ["Lounge", "Sales", "Launch"]);
    assert_eq!(of("boris"), ["Lounge", "Launch"]);
    assert_eq!(
        rig.send(&person("boris"), "Launch", "@Anna go").unwrap().to[1..],
        ["anna"]
    );
}

#[test]
fn a_page_goes_both_ways_and_says_whether_there_is_more() {
    let rig = rig("pages");
    let at: Vec<u64> = (0..5)
        .map(|n| rig.send(&CAPTAIN(), "anna", &format!("{n}")).unwrap().at)
        .collect();
    assert!(at.is_sorted_by(|a, b| a < b));
    let page = |ask: Ask| {
        let (letters, more) = rig.page(&CAPTAIN(), ask);
        (
            letters
                .iter()
                .map(|l| l.text.clone())
                .collect::<String>(),
            more,
        )
    };
    let two = || Ask {
        limit: Some(2),
        ..with("anna")
    };
    assert_eq!(page(two()), ("34".into(), true));
    assert_eq!(
        page(Ask {
            before: Some(at[3]),
            ..two()
        }),
        ("12".into(), true)
    );
    assert_eq!(
        page(Ask {
            before: Some(at[1]),
            ..two()
        }),
        ("0".into(), false)
    );
    assert_eq!(
        page(Ask {
            after: Some(at[0]),
            ..two()
        }),
        ("12".into(), true)
    );
    assert_eq!(
        page(Ask {
            after: Some(at[2]),
            ..two()
        }),
        ("34".into(), false)
    );
    // One that is too long for a page comes whole and alone.
    rig.send(&CAPTAIN(), "anna", &"x".repeat(20_000)).unwrap();
    let (letters, more) = rig
        .chat
        .letters(&agent("anna"), &with("Ivan"), 10_000)
        .unwrap();
    assert_eq!(
        (letters.len(), letters[0].text.len(), more),
        (1, 20_000, true)
    );
}

#[test]
fn an_agents_box_pages_by_before_and_after() {
    let rig = rig("box-pages");
    let at: Vec<u64> = (0..5)
        .map(|n| rig.send(&CAPTAIN(), "anna", &format!("{n}")).unwrap().at)
        .collect();
    assert!(at.is_sorted_by(|a, b| a < b));
    let page = |ask: Ask| {
        let (letters, more) = rig.page(&CAPTAIN(), ask);
        (
            letters
                .iter()
                .map(|l| l.text.clone())
                .collect::<String>(),
            more,
        )
    };
    let two = || Ask {
        of_box: Some("anna".into()),
        limit: Some(2),
        ..Ask::default()
    };
    assert_eq!(page(two()), ("34".into(), true));
    assert_eq!(
        page(Ask {
            before: Some(at[3]),
            ..two()
        }),
        ("12".into(), true)
    );
    assert_eq!(
        page(Ask {
            before: Some(at[1]),
            ..two()
        }),
        ("0".into(), false)
    );
    assert_eq!(
        page(Ask {
            after: Some(at[1]),
            ..two()
        }),
        ("23".into(), true)
    );
}

#[test]
fn what_was_seen_stays_seen_and_ones_own_words_are_never_unread() {
    let mut rig = rig("read");
    let unread = |rig: &Rig, who: &str| rig.chat.summary(&person(who)).unwrap()["unreadBy"].clone();
    rig.send(&CAPTAIN(), "anna", "Hello").unwrap();
    let first = rig.send(&agent("anna"), "captain", "One").unwrap();
    let second = rig.send(&agent("anna"), "captain", "Two").unwrap();
    rig.send(&agent("bob"), "group:dept-1", "For all").unwrap();
    assert_eq!(
        unread(&rig, "captain"),
        json!({"anna": 2, "group:dept-1": 1})
    );
    assert_eq!(unread(&rig, "boris"), json!({}));
    rig.chat.read_up_to(&CAPTAIN(), "anna", first.at).unwrap();
    assert_eq!(unread(&rig, "captain")["anna"], 1);
    rig.chat.read_up_to(&CAPTAIN(), "anna", second.at).unwrap();
    let before = *rig.chat.news.borrow();
    rig.chat.read_up_to(&CAPTAIN(), "anna", second.at).unwrap();
    rig.chat.read_up_to(&CAPTAIN(), "anna", first.at).unwrap();
    assert_eq!(*rig.chat.news.borrow(), before);
    rig.restart();
    assert_eq!(unread(&rig, "captain"), json!({"group:dept-1": 1}));
    let latest = rig.chat.summary(&CAPTAIN()).unwrap()["latest"]["text"].clone();
    assert_eq!(latest, "Two");
    assert_eq!(
        code(rig.chat.read_up_to(&person("boris"), "group:dept-1", 1)),
        "not_member"
    );
}

#[test]
fn who_is_off_the_crew_neither_writes_nor_gets_and_has_no_history() {
    let _one = OFF_THE_CREW.blocking_lock();
    let rig = rig("gone");
    {
        let mut crew = rig.ship.crew.lock().unwrap();
        let gone =
            json!({"id": "gone-agent", "name": "Gone", "kind": "agent", "subscriptionId": "s1"});
        crew["members"].as_array_mut().unwrap().push(gone);
        let sales = crew["departments"][0]["agentIds"].as_array_mut();
        sales.unwrap().push("gone-agent".into());
    }
    let gone = agent("gone-agent");
    rig.send(&gone, "captain", "I leave").unwrap();
    rig.send(&gone, "anna", "Take over").unwrap();
    rig.send(&CAPTAIN(), "gone-agent", "Farewell").unwrap();
    app_core::exclusion::publish_excluded(["gone-agent".to_owned()].into());
    assert_eq!(code(rig.send(&gone, "captain", "Still here")), "excluded");
    for by in ["gone-agent", "Gone"] {
        assert_eq!(code(rig.send(&CAPTAIN(), by, "Hello?")), "not_found");
    }
    assert!(rig.words(&CAPTAIN(), None).is_empty());
    assert_eq!(rig.chat.summary(&CAPTAIN()).unwrap()["unreadBy"], json!({}));
    let unread = |from: &str, to: &str| rig.chat.unread(from, to, None).unwrap()["unread"].clone();
    assert_eq!(unread("captain", "gone-agent"), false);
    assert_eq!(unread("gone-agent", "anna"), false);
    // Their group goes on without them, with its files too.
    let words = format!("@all, look\n[[hh-file:{FILE}:7:application/pdf:a.pdf]]");
    let letter = rig.send(&CAPTAIN(), "Sales", &words).unwrap();
    assert_eq!(letter.to, ["group:dept-1", "bob", "carl"]);
}

#[test]
fn a_disk_that_takes_nothing_is_said_and_what_cannot_be_read_is_not_written_over() {
    let mut rig = rig("disk");
    rig.send(&CAPTAIN(), "anna", "Before").unwrap();
    app_platform::storage::disk_takes(&rig.ship.dir, false);
    assert_eq!(code(rig.send(&CAPTAIN(), "anna", "Lost?")), "storage_error");
    app_platform::storage::disk_takes(&rig.ship.dir, true);
    rig.send(&CAPTAIN(), "anna", "After").unwrap();
    assert_eq!(rig.words(&CAPTAIN(), None), ["Before", "After"]);
    let log = rig.ship.dir.join("state/inbox.0.json");
    std::fs::write(&log, "[{").unwrap();
    rig.restart();
    assert_eq!(
        code(rig.send(&CAPTAIN(), "anna", "Over it")),
        "storage_error"
    );
    assert_eq!(
        code(rig.chat.letters(&CAPTAIN(), &Ask::default(), 1000)),
        "storage_error"
    );
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "[{");
}

#[test]
fn only_the_last_piece_of_the_log_is_written() {
    let mut rig = rig("pieces");
    let long = "x".repeat(600_000);
    for _ in 0..3 {
        rig.send(&CAPTAIN(), "anna", &long).unwrap();
    }
    let first = rig.ship.dir.join("state/inbox.0.json");
    let was = std::fs::metadata(&first).unwrap().modified().unwrap();
    rig.send(&CAPTAIN(), "anna", "The last").unwrap();
    assert_eq!(std::fs::metadata(&first).unwrap().modified().unwrap(), was);
    assert!(rig.ship.dir.join("state/inbox.1.json").exists());
    rig.restart();
    assert_eq!(
        rig.words(&CAPTAIN(), None).len(),
        2,
        "about a megabyte at a time"
    );
    assert_eq!(
        rig.page(
            &CAPTAIN(),
            Ask {
                after: Some(0),
                ..Ask::default()
            }
        )
        .0
        .len(),
        1
    );
}

#[tokio::test]
async fn the_page_gets_its_shapes_and_a_summary_lets_go_when_something_is_new() {
    let rig = rig("http");
    let app = super::routes(rig.chat.clone());
    let ask = |who: Option<&str>, method: &str, path: &str, body: Value| {
        let user = who.map(person);
        let mut asked = Request::builder().method(method).uri(path);
        if !body.is_null() {
            asked = asked.header("content-type", "application/json");
        }
        let body = if body.is_null() {
            Body::empty()
        } else {
            body.to_string().into()
        };
        let mut asked = asked.body(body).unwrap();
        asked.extensions_mut().insert(Access {
            user,
            external: false,
            begin: Arc::new(|_| None),
            end: Arc::new(String::new),
        });
        let app = app.clone();
        async move {
            let answer = app.oneshot(asked).await.unwrap();
            let status = answer.status();
            let bytes = to_bytes(answer.into_body(), 1 << 20).await.unwrap();
            (
                status,
                serde_json::from_slice::<Value>(&bytes).unwrap_or_default(),
            )
        }
    };
    let none = Value::Null;
    let (status, _) = ask(None, "GET", "/letters", none.clone()).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, said) = ask(
        Some("captain"),
        "POST",
        "/send",
        json!({"id": "m1", "to": ["anna"], "text": "Hi", "via": "telegram"}),
    )
    .await;
    assert_eq!(
        (status, &said["letter"]["id"], &said["letter"]["via"]),
        (StatusCode::CREATED, &json!("m1"), &json!("telegram"))
    );
    let (_, said) = ask(
        Some("captain"),
        "GET",
        "/letters?with=anna&limit=5",
        none.clone(),
    )
    .await;
    assert_eq!(
        (&said["letters"][0]["text"], &said["more"]),
        (&json!("Hi"), &json!(false))
    );
    let (_, said) = ask(Some("captain"), "GET", "/summary", none.clone()).await;
    assert_eq!(said["mine"]["open"], json!({"m1": "delivered"}));
    let (status, said) = ask(
        Some("boris"),
        "POST",
        "/send",
        json!({"to": ["anna"], "text": "Hi"}),
    )
    .await;
    assert_eq!(
        (status, &said["code"]),
        (StatusCode::FORBIDDEN, &json!("not_allowed"))
    );
    let (status, _) = ask(
        Some("captain"),
        "POST",
        "/read",
        json!({"with": "anna", "at": 5}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, said) = ask(Some("captain"), "GET", "/groups", none.clone()).await;
    assert_eq!(
        said["groups"][0],
        json!({"id": "crew", "name": "Lounge", "members": ["anna", "carl", "bob"]})
    );
    let (status, said) = ask(
        Some("captain"),
        "POST",
        "/groups",
        json!({"name": "Two", "members": ["anna"]}),
    )
    .await;
    assert_eq!(
        (status, &said["members"]),
        (StatusCode::CREATED, &json!(["anna"]))
    );

    let (_, said) = ask(Some("boris"), "GET", "/summary", none.clone()).await;
    assert_eq!(said["reach"], json!([{"id": "bob", "name": "Bob"}]));
    let path = format!("/summary?after={}", said["revision"]);
    let held = tokio::spawn(ask(Some("boris"), "GET", &path, none));
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!held.is_finished());
    rig.send(&agent("bob"), "boris", "Ready").unwrap();
    let (_, said) = tokio::time::timeout(Duration::from_secs(5), held)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (&said["unreadBy"]["bob"], &said["latest"]["text"]),
        (&json!(1), &json!("Ready"))
    );
}

#[test]
fn the_summary_names_the_last_line_of_each_group_the_own_ones_too() {
    let rig = rig("newest");
    let newest = |rig: &Rig| rig.chat.summary(&CAPTAIN()).unwrap()["newest"].clone();
    assert_eq!(newest(&rig), json!({}));
    rig.send_as(&CAPTAIN(), "group:dept-1", "one", Some("l1")).unwrap();
    rig.send_as(&CAPTAIN(), "anna", "private", Some("l2")).unwrap();
    assert_eq!(newest(&rig), json!({"group:dept-1": "l1"}));
}
