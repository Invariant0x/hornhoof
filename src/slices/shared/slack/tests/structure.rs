//! S6 and S10: channels and threads, for each person alone; and the live client against a Slack on 127.0.0.1.

use super::super::{model::State, web::WebError};
use super::helpers::{inbox_says, incoming, loopback, queue_line, reach_of};
use super::stand::*;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex, atomic::Ordering};

// ---------- S6: channels ----------

#[tokio::test]
async fn a_bound_channel_carries_a_line_into_the_group_and_an_unbound_one_nothing() {
    let stand = Stand::new();
    stand.anna_with_mira();
    stand.in_thread(&[]);
    stand.people.may_join("anna", "group:ops", Some(true));
    let _ = stand.engine.change(|s| {
        for (id, bound) in [("C1", true), ("C2", false)] {
            let c = s.channels.entry(id.into()).or_default();
            c.conversation = bound.then(|| "group:ops".to_owned());
        }
    });
    stand.fake.set(
        "conversations.members",
        Ok(json!({ "ok": true, "members": ["U0BOT", "U1"] })),
    );
    for id in ["C1", "C2"] {
        stand.fake.set(
            &format!("conversations.history#{id}"),
            Ok(json!({ "ok": true, "messages": [{ "ts": "1700000003.000100", "user": "U1", "text": format!("line in {id}") }] })),
        );
    }
    stand
        .inbox
        .otherwise
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .replace((202, json!({ "message": { "id": "g-0000000001" } })));
    round(&stand).await;
    let sent = stand.inbox.sent_to("groups/ops/messages");
    assert_eq!(sent.len(), 1, "{:?}", stand.inbox.recorded());
    assert_eq!(
        sent[0].3.as_ref().map(|b| b["text"].clone()),
        Some(json!("line in C1"))
    );
    let asked: Vec<String> = stand
        .fake
        .calls()
        .into_iter()
        .filter(|(m, _)| m == "conversations.history")
        .map(|(_, p)| p["channel"].as_str().unwrap_or_default().to_owned())
        .collect();
    assert!(
        !asked.contains(&"C2".to_owned()),
        "a channel that is not bound is never even read: {asked:?}"
    );
}

#[tokio::test]
async fn a_line_written_from_slack_is_not_carried_back_and_the_others_go_out_once() {
    let stand = Stand::new();
    stand.anna_with_mira();
    stand.in_thread(&[]);
    stand.consent(true);
    stand.people.may_join("anna", "group:ops", Some(true));
    let _ = stand.engine.change(|s| {
        let c = s.channels.entry("C1".into()).or_default();
        c.conversation = Some("group:ops".into());
        c.feed_started = true;
    });
    stand.fake.set(
        "conversations.history#C1",
        Ok(json!({ "ok": true, "messages": [] })),
    );
    stand.fake.set(
        "chat.postMessage",
        Ok(json!({ "ok": true, "ts": "1700000009.000100" })),
    );
    let anna = app_core::relay::LineAuthor::Person {
        id: "anna",
        name: "Anna",
    };
    let mut own = feed_line("g-0000000001", "from Slack", anna);
    own["via"] = json!("slack");
    let mira = app_core::relay::LineAuthor::Agent("mira");
    let lines = json!([own, feed_line("g-0000000002", "from Mira", mira)]);
    let portion = json!({ "cursor": "g-0000000002", "messages": lines });
    inbox_says(&stand, 200, portion);
    stand.fake.set(
        "conversations.members",
        Ok(json!({ "ok": true, "members": ["U0BOT", "U1"] })),
    );
    round(&stand).await;
    round(&stand).await;
    let posted = stand.posted();
    assert_eq!(posted.len(), 1, "{posted:?}");
    assert_eq!(posted[0]["channel"], "C1");
    assert_eq!(posted[0]["text"], "Mira: from Mira");
}

// ---------- S10: one action repeats the chats ----------

/// A connected app, departments `ops` and `design`, Anna in `ops` and Bob in `design`, both linked.
fn two_departments() -> Stand {
    let stand = Stand::new();
    stand.connect_app();
    stand.link("anna", "U1", "D1", false);
    stand.link("bob", "U2", "D2", false);
    for (key, name, member, other) in [
        ("group:ops", "Ops", "anna", "bob"),
        ("group:design", "Design & Art", "bob", "anna"),
    ] {
        lock(&stand.people.groups).push((key.into(), name.into()));
        stand.people.may_join(member, key, Some(true));
        stand.people.may_join(other, key, Some(false));
    }
    stand
        .people
        .can_reach("anna", reach_of(&[("mira", "Mira"), ("lev", "Lev")], None));
    stand
        .people
        .can_reach("bob", reach_of(&[("mira", "Mira")], None));
    stand.fake.set(
        "conversations.create",
        Ok(json!({ "ok": true, "channel": { "id": "C1" } })),
    );
    stand.fake.then(
        "conversations.create",
        Ok(json!({ "ok": true, "channel": { "id": "C2" } })),
    );
    stand
        .fake
        .set("conversations.invite", Ok(json!({ "ok": true })));
    stand
        .fake
        .set("conversations.kick", Ok(json!({ "ok": true })));
    stand.fake.set(
        "conversations.members",
        Ok(json!({ "ok": true, "members": ["U0BOT"] })),
    );
    stand.fake.set(
        "chat.postMessage",
        Ok(json!({ "ok": true, "ts": "1700000010.000100" })),
    );
    stand
}

async fn press(stand: &Stand) -> (u16, Value) {
    call(
        stand,
        "POST",
        "/repeat",
        json!({ "language": "en" }),
        captain(),
    )
    .await
}

async fn refused_on_panel(stand: &Stand) -> Value {
    let (_, shown) = call(stand, "GET", "/", Value::Null, captain()).await;
    shown["admin"]["refused"].clone()
}

fn params(stand: &Stand, method: &str) -> Vec<Value> {
    let calls = stand.fake.calls().into_iter();
    calls.filter(|(m, _)| m == method).map(|(_, p)| p).collect()
}

#[tokio::test]
async fn one_press_makes_a_private_channel_per_department_and_the_threads_of_each_person() {
    let stand = two_departments();
    assert_eq!(press(&stand).await, (200, json!({})));
    let made = params(&stand, "conversations.create");
    assert_eq!(
        made,
        [
            json!({ "name": "design---art", "is_private": true }),
            json!({ "name": "ops", "is_private": true })
        ]
    );
    assert_eq!(
        params(&stand, "conversations.invite"),
        [
            json!({ "channel": "C2", "users": "U2" }),
            json!({ "channel": "C1", "users": "U1" })
        ],
        "only the people of the department are invited"
    );
    let threads: Vec<Value> = stand
        .posted()
        .iter()
        .map(|p| p["channel"].clone())
        .collect();
    assert_eq!(threads, [json!("D1"), json!("D1"), json!("D2")]);
    assert!(
        stand.engine.read(|s| s.consent.send).unwrap_or(false),
        "the press is the consent to send"
    );
    // Again: nothing new is made.
    assert_eq!(press(&stand).await, (200, json!({})));
    assert_eq!(stand.fake.count("conversations.create"), 2);
    assert_eq!(stand.posted().len(), 3);
}

#[tokio::test]
async fn the_channel_of_the_lounge_starts_empty_and_a_department_brings_its_last_lines() {
    let stand = two_departments();
    lock(&stand.people.groups).push(("group:crew".into(), "Crew lounge".into()));
    stand.people.may_join("anna", "group:crew", Some(true));
    stand.fake.then(
        "conversations.create",
        Ok(json!({ "ok": true, "channel": { "id": "C3" } })),
    );
    assert_eq!(press(&stand).await, (200, json!({})));
    let started = stand.engine.read(|s| {
        let channels = s.channels.values();
        let mut all: Vec<_> = channels
            .map(|c| (c.conversation.clone().unwrap_or_default(), c.feed_started))
            .collect();
        all.sort();
        all
    });
    assert_eq!(
        started.ok(),
        Some(vec![
            ("group:crew".into(), false),
            ("group:design".into(), true),
            ("group:ops".into(), true)
        ])
    );
}

#[tokio::test]
async fn whoever_may_not_read_the_group_is_removed_from_its_channel() {
    let stand = two_departments();
    stand.fake.set(
        "conversations.members",
        Ok(json!({ "ok": true, "members": ["U0BOT", "U1", "U2", "U9"] })),
    );
    stand
        .fake
        .then("conversations.kick", refused("not_in_channel"));
    assert_eq!(press(&stand).await.0, 200);
    let out: Vec<String> = params(&stand, "conversations.kick")
        .iter()
        .map(|p| {
            format!(
                "{} {}",
                p["channel"].as_str().unwrap_or_default(),
                p["user"].as_str().unwrap_or_default()
            )
        })
        .collect();
    assert_eq!(out, ["C2 U1", "C2 U9", "C1 U2", "C1 U9"]);
    assert_eq!(stand.fake.count("conversations.invite"), 0);
}

#[tokio::test]
async fn a_taken_name_gets_the_number_of_the_department_once() {
    let stand = two_departments();
    // The first channel is made; the name of the second is taken.
    stand
        .fake
        .then("conversations.create", refused("name_taken"));
    assert_eq!(press(&stand).await.0, 200);
    let names: Vec<Value> = params(&stand, "conversations.create")
        .iter()
        .map(|p| p["name"].clone())
        .collect();
    assert_eq!(
        names,
        [json!("design---art"), json!("ops"), json!("ops-ops")]
    );
}

#[tokio::test]
async fn with_both_names_held_a_third_one_is_made() {
    let stand = two_departments();
    for _ in 0..2 {
        stand
            .fake
            .then("conversations.create", refused("name_taken"));
    }
    assert_eq!(press(&stand).await.0, 200);
    assert_eq!(refused_on_panel(&stand).await, json!([]));
    let last = params(&stand, "conversations.create")[3]["name"].clone();
    assert_eq!(last, json!("ops-ops-1700000000"));
}

#[tokio::test]
async fn a_person_without_agents_does_not_stop_the_press() {
    let stand = two_departments();
    lock(&stand.people.reachable).remove("bob");
    assert_eq!(press(&stand).await.0, 200);
    assert_eq!(stand.posted().len(), 2, "Anna's threads only");
}

#[tokio::test]
async fn an_unlinked_person_leaves_the_channels_at_once() {
    let stand = two_departments();
    assert_eq!(press(&stand).await.0, 200);
    stand.fake.set(
        "conversations.members",
        Ok(json!({ "ok": true, "members": ["U0BOT", "U1"] })),
    );
    let (code, _) = call(&stand, "DELETE", "/link", Value::Null, member("anna")).await;
    assert_eq!(code, 200);
    let kicked = params(&stand, "conversations.kick");
    assert!(
        kicked.contains(&json!({ "channel": "C1", "user": "U1" })),
        "{kicked:?}"
    );
}

#[tokio::test]
async fn who_was_excluded_from_the_ship_is_not_shown_among_the_connected() {
    let stand = two_departments();
    stand.people.add("bob", false, false);
    let (_, shown) = call(&stand, "GET", "/", Value::Null, captain()).await;
    let links = shown["admin"]["links"].as_array().cloned();
    let ids: Vec<Value> = links
        .unwrap_or_default()
        .iter()
        .map(|l| l["memberId"].clone())
        .collect();
    assert_eq!(ids, [json!("anna")]);
}

#[tokio::test]
async fn a_channel_slack_archived_is_made_anew() {
    let stand = two_departments();
    stand
        .fake
        .then("conversations.invite", refused("is_archived"));
    assert_eq!(press(&stand).await.0, 200);
    assert_eq!(stand.fake.count("conversations.create"), 2);
    stand.fake.set(
        "conversations.create",
        Ok(json!({ "ok": true, "channel": { "id": "C3" } })),
    );
    stand.advance(61_000);
    let _ = stand.engine.poll_once().await;
    assert_eq!(stand.fake.count("conversations.create"), 3);
    let invited = params(&stand, "conversations.invite");
    assert!(invited.iter().any(|p| p["channel"] == "C3"), "{invited:?}");
    assert_eq!(refused_on_panel(&stand).await, json!([]));
}

#[tokio::test]
async fn a_refused_invitation_holds_up_nothing_and_is_named_at_the_button() {
    let stand = two_departments();
    stand
        .fake
        .set("conversations.invite", refused("user_is_restricted"));
    assert_eq!(press(&stand).await.0, 200);
    let named = json!([
        { "name": "bob", "reason": "user_is_restricted" },
        { "name": "anna", "reason": "user_is_restricted" }
    ]);
    assert_eq!(refused_on_panel(&stand).await, named);
    // The invitation is tried again every minute, so what the owner reads stays true.
    let asked = stand.fake.count("conversations.invite");
    stand.advance(61_000);
    let _ = stand.engine.poll_once().await;
    assert!(stand.fake.count("conversations.invite") > asked);
    assert_eq!(refused_on_panel(&stand).await, named);
    stand
        .fake
        .set("conversations.invite", Ok(json!({ "ok": true })));
    stand.advance(61_000);
    let _ = stand.engine.poll_once().await;
    assert_eq!(refused_on_panel(&stand).await, json!([]));
    assert_eq!(stand.posted().len(), 3, "the threads are made");
    queue_line(&stand, "C1", "from the ship");
    stand.engine.work_once().await;
    assert!(
        stand.posted().iter().any(|p| p["text"] == "from the ship"),
        "the others get the line"
    );
}

#[tokio::test]
async fn an_invitation_slack_did_not_answer_is_sent_again() {
    let stand = two_departments();
    stand
        .fake
        .set("conversations.invite", Err(WebError::unreachable()));
    assert_eq!(press(&stand).await.0, 200);
    let asked = stand.fake.count("conversations.invite");
    stand
        .fake
        .set("conversations.invite", Ok(json!({ "ok": true })));
    stand.advance(61_000);
    let _ = stand.engine.poll_once().await;
    assert!(stand.fake.count("conversations.invite") > asked);
    assert_eq!(refused_on_panel(&stand).await, json!([]));
}

#[tokio::test]
async fn a_right_lost_while_the_ship_is_silent_removes_before_anything_is_taken_in() {
    let stand = two_departments();
    assert_eq!(press(&stand).await.0, 200);
    stand.people.may_join("anna", "group:ops", Some(false));
    stand.fake.set(
        "conversations.members",
        Ok(json!({ "ok": true, "members": ["U0BOT", "U1"] })),
    );
    stand.fake.set(
        "conversations.history#C1",
        Ok(json!({ "ok": true, "messages": [] })),
    );
    stand.fake.set(
        "conversations.list",
        Ok(json!({ "ok": true, "channels": [] })),
    );
    let _ = stand.engine.poll_once().await;
    let calls = stand.fake.calls();
    let at = |method: &str| {
        calls
            .iter()
            .position(|(m, p)| m == method && p["channel"] == "C1")
    };
    assert!(at("conversations.kick").is_some(), "{calls:?}");
    // Nothing changed and nothing was said: the members are not asked again.
    let looks = stand.fake.count("conversations.members");
    let _ = stand.engine.poll_once().await;
    assert_eq!(stand.fake.count("conversations.members"), looks);
}

// ---------- the move is long: a pause or another app in the middle of it ----------

#[tokio::test]
async fn a_pause_in_the_middle_of_the_move_holds_the_rest_until_it_is_lifted() {
    let stand = two_departments();
    stand
        .fake
        .set("conversations.invite", refused("user_is_restricted"));
    let paused = stand.paused.clone();
    stand.fake.on_call(move |method| {
        if method == "conversations.create" {
            paused.store(true, Ordering::Relaxed);
        }
    });
    assert_eq!(press(&stand).await, (200, json!({})));
    assert_eq!(stand.fake.count("conversations.create"), 1);
    assert_eq!(stand.posted().len(), 0);
    assert_eq!(stand.fake.count("conversations.invite"), 0);
    let bob = json!({ "name": "bob", "reason": "user_is_restricted" });
    // Lifted, and paused again at the first thread.
    let paused = stand.paused.clone();
    stand.fake.on_call(move |method| {
        if method == "chat.postMessage" {
            paused.store(true, Ordering::Relaxed);
        }
    });
    stand.paused.store(false, Ordering::Relaxed);
    stand.advance(61_000);
    let _ = stand.engine.poll_once().await;
    assert_eq!(stand.fake.count("conversations.create"), 2);
    assert_eq!(stand.posted().len(), 1);
    stand.fake.on_call(|_| {});
    stand.paused.store(false, Ordering::Relaxed);
    stand.advance(61_000);
    let _ = stand.engine.poll_once().await;
    assert_eq!(stand.fake.count("conversations.create"), 2);
    assert_eq!(stand.posted().len(), 3, "nothing is posted twice");
    assert_eq!(
        refused_on_panel(&stand).await,
        json!([bob, { "name": "anna", "reason": "user_is_restricted" }])
    );
}

/// Presses the button while `then` happens at the first call of `method`.
async fn press_while(stand: &Stand, method: &'static str, then: fn(&mut State)) {
    let engine = stand.engine.clone();
    stand.fake.on_call(move |called| {
        if called == method {
            let _ = engine.change(then);
        }
    });
    assert_eq!(press(stand).await.0, 200);
}

fn disconnected(s: &mut State) {
    s.app = None;
    s.forget_workspace();
}

/// Connected again, to the workspace named.
fn connected(s: &mut State, team: &str) {
    let mut app = s.app.clone().unwrap_or_default();
    app.team_id = team.into();
    s.set_app(app, START + 1_000);
}

#[tokio::test]
async fn a_move_stops_when_its_app_is_gone_and_writes_nothing_of_it() {
    let changes: [fn(&mut State); 3] = [
        disconnected,
        |s| connected(s, "T2"),
        // The same workspace, disconnected and connected again.
        |s| {
            let app = s.app.clone().unwrap_or_default();
            disconnected(s);
            s.set_app(app, START + 1_000);
        },
    ];
    for change in changes {
        let stand = two_departments();
        press_while(&stand, "conversations.create", change).await;
        assert_eq!(stand.fake.count("conversations.create"), 1);
        assert_eq!(stand.fake.count("conversations.invite"), 0);
        assert_eq!(stand.posted().len(), 0);
        assert!(state_of(&stand).channels.is_empty());
        assert_eq!(refused_on_panel(&stand).await, json!([]));

        let stand = two_departments();
        press_while(&stand, "chat.postMessage", change).await;
        assert_eq!(stand.posted().len(), 1);
        let links = state_of(&stand).links;
        assert!(links.values().all(|l| l.threads.is_empty()), "{links:?}");
    }
}

#[tokio::test]
async fn a_new_token_for_the_same_workspace_does_not_stop_the_move() {
    for method in ["conversations.create", "chat.postMessage"] {
        let stand = two_departments();
        press_while(&stand, method, |s| connected(s, "T1")).await;
        stand.advance(61_000);
        let _ = stand.engine.poll_once().await;
        assert_eq!(stand.fake.count("conversations.create"), 2, "{method}");
        assert_eq!(stand.posted().len(), 3, "{method}");
        let state = state_of(&stand);
        assert_eq!(state.channels.len(), 2, "{method}");
        let threads: usize = state.links.values().map(|l| l.threads.len()).sum();
        assert_eq!(threads, 3, "{method}");
    }
}

#[tokio::test]
async fn in_a_pause_who_lost_the_right_is_removed_and_nobody_is_invited_until_it_is_lifted() {
    let stand = two_departments();
    assert_eq!(press(&stand).await.0, 200);
    stand.people.may_join("bob", "group:design", Some(false));
    stand.people.may_join("anna", "group:design", Some(true));
    stand.fake.set(
        "conversations.members",
        Ok(json!({ "ok": true, "members": ["U0BOT", "U2"] })),
    );
    stand.fake.set(
        "conversations.history",
        Ok(json!({ "ok": true, "messages": [] })),
    );
    stand.fake.set(
        "conversations.list",
        Ok(json!({ "ok": true, "channels": [] })),
    );
    let asked = stand.fake.count("conversations.invite");
    stand.paused.store(true, Ordering::Relaxed);
    let _ = stand.engine.poll_once().await;
    let out = params(&stand, "conversations.kick");
    assert!(
        out.contains(&json!({ "channel": "C2", "user": "U2" })),
        "{out:?}"
    );
    assert_eq!(stand.fake.count("conversations.invite"), asked);
    stand.paused.store(false, Ordering::Relaxed);
    let _ = stand.engine.poll_once().await;
    let invited = params(&stand, "conversations.invite");
    assert!(
        invited[asked..].contains(&json!({ "channel": "C2", "users": "U1" })),
        "{invited:?}"
    );
}

#[tokio::test]
async fn nobody_is_invited_once_the_app_is_gone_while_the_members_are_asked() {
    let changes: [fn(&mut State); 2] = [disconnected, |s| connected(s, "T2")];
    for change in changes {
        let stand = two_departments();
        press_while(&stand, "conversations.members", change).await;
        assert_eq!(stand.fake.count("conversations.invite"), 0);
    }
}

// ---------- what an earlier connection was answered is not kept in the next one ----------

/// Reads Slack once while `change` happens at the first call of `method`; gives the state right after it.
async fn read_while(
    stand: &Stand,
    method: &'static str,
    change: fn(&mut State),
) -> Arc<Mutex<Option<State>>> {
    let (engine, changed) = (stand.engine.clone(), Arc::new(Mutex::new(None)));
    let kept = changed.clone();
    stand.fake.on_call(move |called| {
        let mut kept = lock(&kept);
        if called == method && kept.is_none() {
            let _ = engine.change(change);
            *kept = engine.read(Clone::clone).ok();
        }
    });
    let _ = stand.engine.poll_once().await;
    changed
}

/// Anna with a line and a reply waiting in Slack.
fn something_to_read() -> Stand {
    let stand = Stand::new();
    stand.anna_with_mira();
    stand.fake.set(
        "conversations.history#D1",
        Ok(json!({ "ok": true, "messages": [
            { "ts": "1700000001.000100", "user": "U1", "text": "hello" },
            { "ts": ROOT, "user": "U0BOT", "text": "Mira", "latest_reply": "1700000002.000100" },
        ] })),
    );
    stand.in_thread(&[("1700000002.000100", "a reply")]);
    stand
}

#[tokio::test]
async fn what_slack_answers_to_a_connection_that_was_left_is_not_kept() {
    let other: fn(&mut State) = |s| connected(s, "T2");
    // The new workspace has its channel already: the earlier key must not close it.
    let moved: fn(&mut State) = |s| {
        connected(s, "T2");
        s.channels.entry("C9".into()).or_default().conversation = Some("group:ops".into());
    };
    for (method, change) in [
        ("conversations.list", other),
        ("conversations.history", disconnected),
        ("conversations.history", moved),
        ("conversations.replies", other),
        ("reactions.list", other),
    ] {
        let stand = something_to_read();
        if method == "conversations.list" {
            stand.fake.set(
                method,
                Ok(json!({ "ok": true, "channels": [{ "id": "D7", "user": "U1" }] })),
            );
        }
        stand
            .fake
            .set("conversations.history#C9", refused("channel_not_found"));
        let changed = read_while(&stand, method, change).await;
        let changed = lock(&changed).clone();
        assert!(changed.is_some(), "{method} was not asked");
        assert_eq!(Some(state_of(&stand)), changed, "{method}");
    }
    // A new token for the same workspace stops nothing.
    let stand = something_to_read();
    read_while(&stand, "conversations.history", |s| connected(s, "T1")).await;
    assert_eq!(state_of(&stand).incoming.len(), 2);
}

#[tokio::test]
async fn a_refusal_of_the_earlier_token_says_nothing_about_the_new_one() {
    let stand = something_to_read();
    stand
        .fake
        .set("conversations.history#D1", refused("token_revoked"));
    read_while(&stand, "conversations.history", |s| connected(s, "T1")).await;
    assert_ne!(stand.engine.status(), "token_revoked");
}

#[tokio::test]
async fn the_direct_channels_listed_for_an_earlier_connection_are_asked_anew() {
    let stand = something_to_read();
    let _ = stand.engine.poll_once().await;
    let _ = stand.engine.change(|s| {
        let app = s.app.clone().unwrap_or_default();
        disconnected(s);
        s.set_app(app, START + 1_000);
    });
    let _ = stand.engine.poll_once().await;
    assert_eq!(stand.fake.count("conversations.list"), 2);
}

#[tokio::test]
async fn what_the_earlier_app_was_refused_is_forgotten_with_it() {
    for another in [true, false] {
        let stand = two_departments();
        stand
            .fake
            .set("conversations.invite", refused("user_is_restricted"));
        assert_eq!(press(&stand).await.0, 200);
        let (code, _) = if another {
            stand.fake.set(
                "auth.test",
                Ok(json!({ "ok": true, "team_id": "T2", "user_id": "U0BOT" })),
            );
            put_app(&stand, TOKEN).await
        } else {
            call(&stand, "DELETE", "/app", Value::Null, captain()).await
        };
        assert_eq!(code, 200);
        assert_eq!(refused_on_panel(&stand).await, json!([]), "{another}");
    }
}

#[tokio::test]
async fn a_new_token_is_asked_for_reactions_at_once() {
    let stand = something_to_read();
    stand.fake.set("reactions.list", refused("missing_scope"));
    let _ = stand.engine.poll_once().await;
    assert_eq!(connect_with(&stand, TOKEN).await.0, 200);
    let _ = stand.engine.poll_once().await;
    assert_eq!(stand.fake.count("reactions.list"), 2);
}

#[tokio::test]
async fn a_letter_delivered_while_the_workspace_changes_waits_for_no_answer_in_the_new_one() {
    let stand = Stand::new();
    stand.anna_with_mira();
    stand.anna_says_hello();
    let _ = stand.engine.poll_once().await;
    let engine = stand.engine.clone();
    stand.inbox.on_ask(move |sub| {
        if sub == "mira/send" {
            let _ = engine.change(|s| connected(s, "T2"));
        }
    });
    stand.engine.work_once().await;
    assert_eq!(stand.inbox.sends(), 1);
    assert!(state_of(&stand).awaiting.is_empty());
}

#[tokio::test]
async fn own_lines_asked_for_an_earlier_connection_are_not_kept_and_nobody_else_is_asked() {
    let changes: [fn(&mut State); 2] = [disconnected, |s| connected(s, "T2")];
    for change in changes {
        let stand = Stand::new();
        stand.anna_with_mira();
        stand.consent(true);
        stand.link("bob", "U2", "D2", false);
        stand
            .people
            .can_reach("bob", reach_of(&[("mira", "Mira")], None));
        let _ = stand.engine.change(|s| {
            if let Some(l) = s.links.get_mut("bob") {
                l.threads.insert("mira".into(), ROOT.into());
            }
        });
        let turns = json!([{ "letterId": "L1", "role": "user", "text": "from the app" }]);
        inbox_says(&stand, 200, turns);
        let engine = stand.engine.clone();
        stand.inbox.on_ask(move |sub| {
            if sub == "mira/recent" {
                let _ = engine.change(change);
            }
        });
        stand.engine.work_once().await;
        assert_eq!(stand.inbox.sent_to("mira/recent").len(), 1);
        let state = state_of(&stand);
        assert!(state.outgoing.is_empty(), "{:?}", state.outgoing);
        assert!(state.links.values().all(|l| l.heard.is_empty()));
    }
}

// ---------- the live client against a Slack on 127.0.0.1 ----------

#[tokio::test]
async fn the_live_client_sends_the_token_as_a_bearer_and_reads_a_limit() {
    use axum::{
        Router,
        http::{HeaderMap, StatusCode, header},
        routing::{get, post},
    };
    let app = Router::new()
        .route(
            "/auth.test",
            get(|headers: HeaderMap| async move {
                let bearer = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).unwrap_or_default().to_owned();
                axum::Json(json!({ "ok": bearer == format!("Bearer {TOKEN}"), "team_id": "T1", "error": "invalid_auth" }))
            }),
        )
        .route(
            "/chat.postMessage",
            post(|| async { (StatusCode::TOO_MANY_REQUESTS, [(header::RETRY_AFTER, "3")], "slow down") }),
        );
    let base = loopback(app).await;
    let client = super::super::web::Live::new(TOKEN, &base);
    use super::super::web::WebApi;
    let me = client.call("auth.test", json!({})).await;
    assert_eq!(me.map(|v| v["team_id"].clone()), Ok(json!("T1")));
    let limited = client
        .call("chat.postMessage", json!({ "channel": "D1", "text": "x" }))
        .await;
    assert_eq!(
        limited,
        Err(WebError {
            error: Some("ratelimited".into()),
            retry_after: Some(3)
        })
    );
    let wrong = super::super::web::Live::new("xoxb-0-0-other-test-token", &base);
    let refused = wrong.call("auth.test", json!({})).await;
    assert!(refused.is_err_and(|e| e.app_refused()));
}

#[test]
fn a_token_is_cut_out_of_any_text() {
    let text = format!("failed at https://slack.com with {TOKEN} and xoxb-9-9-redacted-test-token");
    let cut = super::super::web::redact(&text, TOKEN);
    assert!(!cut.contains("xoxb-"), "{cut}");
    assert!(cut.contains("failed at"));
}

#[tokio::test]
async fn the_live_client_gives_a_server_error_and_a_refusal_without_the_token() {
    use super::super::web::{Live, WebApi};
    use axum::{Router, http::StatusCode, routing::get};
    let app = Router::new()
        .route("/auth.test", get(|| async { StatusCode::BAD_GATEWAY }))
        .route(
            "/conversations.info",
            get(|| async { axum::Json(json!({ "ok": false, "error": format!("bad {TOKEN}") })) }),
        );
    let base = loopback(app).await;
    let client = Live::new(TOKEN, &base);
    let down = client.call("auth.test", json!({})).await;
    // A 5xx is named by its status and is a temporary error: nothing is closed for it.
    let expected = WebError {
        error: Some("http_502".into()),
        retry_after: None,
    };
    assert_eq!(down, Err(expected));
    assert!(down.is_err_and(|e| !e.app_refused() && !e.permanent() && !e.channel_gone()));
    let refused = client
        .call("conversations.info", json!({ "channel": "C1" }))
        .await;
    let shown = format!("{refused:?}");
    assert!(refused.is_err() && !shown.contains("xoxb-"), "{shown}");
}

#[tokio::test]
async fn a_round_cut_by_a_rate_limit_goes_on_from_where_it_was_cut() {
    let stand = Stand::new();
    stand.connect_app();
    stand.fake.set(
        "conversations.list",
        Ok(json!({ "ok": true, "channels": [{ "id": "D1", "user": "U1" }, { "id": "D2", "user": "U2" }] })),
    );
    for id in ["D1", "D2"] {
        stand.fake.set(
            &format!("conversations.history#{id}"),
            Ok(json!({ "ok": true, "messages": [] })),
        );
    }
    stand.fake.then(
        "conversations.history#D2",
        Err(WebError {
            error: Some("ratelimited".into()),
            retry_after: Some(1),
        }),
    );
    assert!(stand.engine.poll_once().await.is_err());
    let read = |stand: &Stand| {
        let calls = stand.fake.calls().into_iter();
        calls
            .filter(|(m, _)| m == "conversations.history")
            .map(|(_, p)| p["channel"].as_str().unwrap_or_default().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(read(&stand), ["D1", "D2"]);
    assert!(stand.engine.poll_once().await.is_ok());
    assert_eq!(read(&stand), ["D1", "D2", "D2"], "goes on at D2");
    assert!(stand.engine.poll_once().await.is_ok());
    assert_eq!(read(&stand)[3..], ["D1", "D2"], "and then from the start");
}

#[tokio::test]
async fn ten_groups_and_five_dialogs_stay_under_every_limit_of_slack() {
    let stand = Stand::new();
    stand.connect_app();
    let _ = stand.engine.change(|s| {
        for n in 0..10 {
            let c = s.channels.entry(format!("C{n}")).or_default();
            c.conversation = Some(format!("group:{n}"));
        }
    });
    let dialogs: Vec<Value> = (0..5)
        .map(|n| json!({ "id": format!("D{n}"), "user": format!("U{n}"), "is_im": true }))
        .collect();
    stand.fake.set(
        "conversations.list",
        Ok(json!({ "ok": true, "channels": dialogs })),
    );
    stand.fake.set(
        "conversations.history",
        Ok(json!({ "ok": true, "messages": [] })),
    );
    stand.fake.set(
        "conversations.members",
        Ok(json!({ "ok": true, "members": ["U0BOT"] })),
    );
    let mut waited = 0;
    while waited < 60_000 {
        assert!(stand.engine.poll_once().await.is_ok());
        let pause = stand.engine.pause().as_millis() as u64;
        stand.advance(pause);
        waited += pause;
    }
    for (method, limit) in [
        ("conversations.history", 50),
        ("conversations.members", 100),
        ("conversations.list", 20),
    ] {
        let made = stand.fake.count(method);
        assert!(made > 0 && made <= limit, "{method}: {made}");
    }
}

#[tokio::test]
async fn five_people_with_ten_agents_cost_one_look_each_and_a_new_reply_is_read_at_once() {
    let stand = Stand::new();
    stand.connect_app();
    for p in 0..5 {
        let dm = format!("D{p}");
        stand.link(&format!("m{p}"), &format!("U{p}"), &dm, false);
        let _ = stand.engine.change(|s| {
            if let Some(l) = s.links.get_mut(&format!("m{p}")) {
                l.threads = (0..10)
                    .map(|a| (format!("a{a}"), format!("17000000{p}{a}.000000")))
                    .collect();
            }
        });
    }
    stand.fake.set(
        "conversations.list",
        Ok(json!({ "ok": true, "channels": [] })),
    );
    let look = |p: u32, latest: Option<&str>| {
        let roots: Vec<Value> = (0..10)
            .map(|a| {
                let mut root = json!({ "ts": format!("17000000{p}{a}.000000"), "bot_id": "B1" });
                if let (3, Some(ts)) = (a, latest) {
                    root["latest_reply"] = json!(ts);
                }
                root
            })
            .collect();
        Ok(json!({ "ok": true, "messages": roots }))
    };
    for p in 0..5 {
        stand
            .fake
            .set(&format!("conversations.history#D{p}"), look(p, None));
    }
    let _ = stand.engine.poll_once().await;
    assert_eq!(stand.fake.count("conversations.replies"), 0);
    stand.fake.set(
        "conversations.history#D2",
        look(2, Some("1800000000.000100")),
    );
    stand.fake.set(
        "conversations.replies#D2",
        Ok(json!({ "ok": true, "messages": [
            { "ts": "1800000000.000100", "user": "U2", "text": "more", "thread_ts": "1700000023.000000" }
        ] })),
    );
    let mut waited = 0;
    while waited < 60_000 {
        let pause = stand.engine.pause().as_millis() as u64;
        stand.advance(pause);
        waited += pause;
        assert!(stand.engine.poll_once().await.is_ok());
        assert_eq!(stand.fake.count("conversations.replies"), 1);
    }
    let looks = stand.fake.count("conversations.history");
    assert!(looks <= 50, "{looks}");
}

#[tokio::test]
async fn a_thread_slack_refuses_does_not_hold_up_the_others() {
    let stand = Stand::new();
    stand.connect_app();
    stand.link("anna", "U1", "D1", false);
    let _ = stand.engine.change(|s| {
        if let Some(l) = s.links.get_mut("anna") {
            l.threads = [("a", "1700000001.000000"), ("b", "1700000002.000000")]
                .map(|(a, ts)| (a.to_owned(), ts.to_owned()))
                .into();
        }
    });
    stand.fake.set(
        "conversations.list",
        Ok(json!({ "ok": true, "channels": [] })),
    );
    stand.fake.set(
        "conversations.history#D1",
        Ok(json!({ "ok": true, "messages": [] })),
    );
    stand.fake.then(
        "conversations.replies#D1",
        Err(WebError {
            error: Some("thread_not_found".into()),
            retry_after: None,
        }),
    );
    stand.fake.then(
        "conversations.replies#D1",
        Ok(json!({ "ok": true, "messages": [] })),
    );
    assert!(stand.engine.poll_once().await.is_ok());
    assert_eq!(stand.fake.count("conversations.replies"), 2);
}

#[tokio::test]
async fn after_a_month_the_roots_out_of_the_look_are_asked_live_ones_at_once_old_ones_in_turn() {
    let stand = Stand::new();
    stand.connect_app();
    stand.advance(40 * 86_400_000);
    let now = stand.engine.now() / 1000;
    for p in 0..5 {
        stand.link(&format!("m{p}"), &format!("U{p}"), &format!("D{p}"), false);
        let _ = stand.engine.change(|s| {
            if let Some(l) = s.links.get_mut(&format!("m{p}")) {
                l.threads = (0..10)
                    .map(|a| (format!("a{a}"), format!("10{p}{a}.000000")))
                    .collect();
            }
            // Two agents of each person were written to today.
            for a in 0..2 {
                s.cursors
                    .insert(format!("D{p}/10{p}{a}.000000"), format!("{now}.000000"));
            }
        });
    }
    stand.fake.set(
        "conversations.list",
        Ok(json!({ "ok": true, "channels": [] })),
    );
    stand.fake.set(
        "conversations.history",
        Ok(json!({ "ok": true, "messages": [] })),
    );
    stand.fake.set(
        "conversations.replies",
        Ok(json!({ "ok": true, "messages": [] })),
    );
    let _ = stand.engine.poll_once().await;
    assert_eq!(stand.fake.count("conversations.replies"), 10 + 1);
    let mut waited = 0;
    let before = (
        stand.fake.count("conversations.history"),
        stand.fake.count("conversations.replies"),
    );
    while waited < 60_000 {
        let pause = stand.engine.pause().as_millis() as u64;
        stand.advance(pause);
        waited += pause;
        assert!(stand.engine.poll_once().await.is_ok());
    }
    assert!(stand.fake.count("conversations.history") - before.0 <= 50);
    assert!(stand.fake.count("conversations.replies") - before.1 <= 50);
}

#[tokio::test]
async fn after_the_move_a_new_group_appears_by_itself_with_its_last_lines() {
    let stand = two_departments();
    assert_eq!(press(&stand).await.0, 200);
    stand.fake.set(
        "conversations.create",
        Ok(json!({ "ok": true, "channel": { "id": "C3" } })),
    );
    lock(&stand.people.groups).push(("group:room-1".into(), "Plans".into()));
    stand.people.may_join("anna", "group:room-1", Some(true));
    stand.fake.set(
        "conversations.members",
        Ok(json!({ "ok": true, "members": ["U0BOT"] })),
    );
    let made = stand.fake.count("conversations.create");
    let _ = stand.engine.poll_once().await;
    assert_eq!(stand.fake.count("conversations.create"), made + 1);
    let _ = stand.engine.poll_once().await;
    assert_eq!(
        stand.fake.count("conversations.create"),
        made + 1,
        "once a minute, and only what is missing"
    );
    stand.engine.work_once().await;
    let feed = stand.inbox.sent_to("groups/room-1/feed");
    assert_eq!(
        feed[0].3.as_ref().map(|b| b["limit"].clone()),
        Some(json!(6))
    );
}

#[tokio::test]
async fn a_group_slack_refuses_holds_up_neither_the_others_nor_the_threads() {
    let stand = two_departments();
    // Every name tried for one group is taken.
    for _ in 0..3 {
        stand
            .fake
            .then("conversations.create", refused("name_taken"));
    }
    assert_eq!(press(&stand).await.0, 200);
    let refused = refused_on_panel(&stand).await;
    assert_eq!(refused.as_array().map(Vec::len), Some(1));
    assert_eq!(refused[0]["reason"], "name_taken");
    assert_eq!(stand.fake.count("conversations.create"), 4);
    assert_eq!(stand.posted().len(), 3, "the threads are made");
}

#[tokio::test]
async fn a_stranger_in_a_channel_is_told_once_and_alone_and_nothing_of_theirs_is_kept() {
    let stand = two_departments();
    assert_eq!(press(&stand).await.0, 200);
    stand.fake.set(
        "conversations.list",
        Ok(json!({ "ok": true, "channels": [] })),
    );
    stand.fake.set(
        "chat.postEphemeral",
        Ok(json!({ "ok": true, "message_ts": "1700000020.000100" })),
    );
    for ts in ["1700000020.000100", "1700000021.000100"] {
        stand.fake.set(
            "conversations.history",
            Ok(json!({ "ok": true, "messages": [{ "ts": ts, "user": "U9", "text": "secret words" }] })),
        );
        let _ = stand.engine.poll_once().await;
        let kept = stand
            .engine
            .read(|s| serde_json::to_string(s).unwrap_or_default())
            .unwrap_or_default();
        assert!(!kept.contains("secret words"), "{kept}");
        stand.engine.work_once().await;
        stand.engine.work_once().await;
    }
    let told = params(&stand, "chat.postEphemeral");
    let alone = |channel: &str| json!({ "channel": channel, "user": "U9", "text": "I do not know you: your Slack is not linked to the ship." });
    assert_eq!(told, [alone("C1"), alone("C2")], "once in each channel");
    assert!(!stand.posted().iter().any(|p| p["channel"] == "U9"));
}

#[tokio::test]
async fn a_stranger_is_told_once_the_disk_is_written_again() {
    let stand = Stand::new();
    stand.connect_app();
    stand.consent(true);
    stand.fake.set(
        "chat.postMessage",
        Ok(json!({ "ok": true, "ts": "1700000009.000100" })),
    );
    let _ = stand
        .engine
        .change(|s| s.incoming.push(incoming("D9", "1.1", "U9", "hello")));
    stand.memory.fail_save.store(true, Ordering::Relaxed);
    stand.engine.work_once().await;
    stand.memory.fail_save.store(false, Ordering::Relaxed);
    for _ in 0..3 {
        stand.engine.work_once().await;
    }
    let told = stand.posted();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0]["text"]
            .as_str()
            .is_some_and(|t| t.starts_with("I do not know you"))
    );
}

#[tokio::test]
async fn a_round_that_stops_early_keeps_the_refused_invitations_and_tries_them_again() {
    let stand = two_departments();
    stand
        .fake
        .set("conversations.invite", refused("user_is_restricted"));
    assert_eq!(press(&stand).await.0, 200);
    let named = refused_on_panel(&stand).await;
    // A limit on the first channel: the round stops before the second one is looked at.
    stand
        .fake
        .then("conversations.members", refused("ratelimited"));
    stand.advance(61_000);
    let _ = stand.engine.poll_once().await;
    let shown = refused_on_panel(&stand).await;
    for name in named.as_array().into_iter().flatten() {
        assert!(
            shown.as_array().is_some_and(|s| s.contains(name)),
            "{shown}"
        );
    }
    let asked = stand.fake.count("conversations.invite");
    stand.advance(61_000);
    let _ = stand.engine.poll_once().await;
    assert_eq!(stand.fake.count("conversations.invite"), asked + 2);
    assert_eq!(refused_on_panel(&stand).await, named);
}

#[tokio::test]
async fn a_channel_slack_refused_something_in_is_kept_and_not_made_anew() {
    let stand = two_departments();
    press(&stand).await;
    let _ = stand.engine.change(|s| {
        if let Some(c) = s.channels.get_mut("C1") {
            c.blocked = Some("restricted_action".into());
        }
    });
    assert_eq!(press(&stand).await, (200, json!({})));
    assert_eq!(stand.fake.count("conversations.create"), 2);
    assert_eq!(state_of(&stand).channels["C1"].blocked, None);
}
