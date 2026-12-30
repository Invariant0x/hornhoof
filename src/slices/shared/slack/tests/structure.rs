//! S6 and S10: channels and threads, for each person alone.

use super::super::{model::State, manage::SlackError};
use super::helpers::reach_of;
use super::stand::*;
use serde_json::{Value, json};
use std::sync::atomic::Ordering;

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
        "create_private_channel",
        Ok(json!({ "channel": "C1" })),
    );
    stand.fake.then(
        "create_private_channel",
        Ok(json!({ "channel": "C2" })),
    );
    stand
        .fake
        .set("invite", Ok(json!({})));
    stand
        .fake
        .set("kick", Ok(json!({})));
    stand.fake.set(
        "members",
        Ok(json!({ "members": ["U0BOT"] })),
    );
    stand.fake.set(
        "start_thread",
        Ok(json!({ "thread_ts": "1700000010.000100" })),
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
    let made = params(&stand, "create_private_channel");
    assert_eq!(
        made,
        [
            json!({ "name": "design---art" }),
            json!({ "name": "ops" })
        ]
    );
    assert_eq!(
        params(&stand, "invite"),
        [
            json!({ "channel": "C2", "user": "U2" }),
            json!({ "channel": "C1", "user": "U1" })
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
    assert_eq!(stand.fake.count("create_private_channel"), 2);
    assert_eq!(stand.posted().len(), 3);
}

#[tokio::test]
async fn whoever_may_not_read_the_group_is_removed_from_its_channel() {
    let stand = two_departments();
    stand.fake.set(
        "members",
        Ok(json!({ "members": ["U0BOT", "U1", "U2", "U9"] })),
    );
    stand
        .fake
        .then("kick", refused("not_in_channel"));
    assert_eq!(press(&stand).await.0, 200);
    let out: Vec<String> = params(&stand, "kick")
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
    assert_eq!(stand.fake.count("invite"), 0);
}

#[tokio::test]
async fn a_taken_name_gets_the_number_of_the_department_once() {
    let stand = two_departments();
    // The first channel is made; the name of the second is taken.
    stand
        .fake
        .then("create_private_channel", refused("name_taken"));
    assert_eq!(press(&stand).await.0, 200);
    let names: Vec<Value> = params(&stand, "create_private_channel")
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
            .then("create_private_channel", refused("name_taken"));
    }
    assert_eq!(press(&stand).await.0, 200);
    assert_eq!(refused_on_panel(&stand).await, json!([]));
    let last = params(&stand, "create_private_channel")[3]["name"].clone();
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
        "members",
        Ok(json!({ "members": ["U0BOT", "U1"] })),
    );
    let (code, _) = call(&stand, "DELETE", "/link", Value::Null, member("anna")).await;
    assert_eq!(code, 200);
    let kicked = params(&stand, "kick");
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
        .then("invite", refused("is_archived"));
    assert_eq!(press(&stand).await.0, 200);
    assert_eq!(stand.fake.count("create_private_channel"), 2);
    stand.fake.set(
        "create_private_channel",
        Ok(json!({ "channel": "C3" })),
    );
    stand.advance(61_000);
    let _ = stand.engine.look_once().await;
    assert_eq!(stand.fake.count("create_private_channel"), 3);
    let invited = params(&stand, "invite");
    assert!(invited.iter().any(|p| p["channel"] == "C3"), "{invited:?}");
    assert_eq!(refused_on_panel(&stand).await, json!([]));
}

#[tokio::test]
async fn a_refused_invitation_holds_up_nothing_and_is_named_at_the_button() {
    let stand = two_departments();
    stand
        .fake
        .set("invite", refused("user_is_restricted"));
    assert_eq!(press(&stand).await.0, 200);
    let named = json!([
        { "name": "bob", "reason": "user_is_restricted" },
        { "name": "anna", "reason": "user_is_restricted" }
    ]);
    assert_eq!(refused_on_panel(&stand).await, named);
    // The invitation is tried again every minute, so what the owner reads stays true.
    let asked = stand.fake.count("invite");
    stand.advance(61_000);
    let _ = stand.engine.look_once().await;
    assert!(stand.fake.count("invite") > asked);
    assert_eq!(refused_on_panel(&stand).await, named);
    stand
        .fake
        .set("invite", Ok(json!({})));
    stand.advance(61_000);
    let _ = stand.engine.look_once().await;
    assert_eq!(refused_on_panel(&stand).await, json!([]));
    assert_eq!(stand.posted().len(), 3, "the threads are made");
}

#[tokio::test]
async fn an_invitation_slack_did_not_answer_is_sent_again() {
    let stand = two_departments();
    stand
        .fake
        .set("invite", Err(SlackError::unreachable()));
    assert_eq!(press(&stand).await.0, 200);
    let asked = stand.fake.count("invite");
    stand
        .fake
        .set("invite", Ok(json!({})));
    stand.advance(61_000);
    let _ = stand.engine.look_once().await;
    assert!(stand.fake.count("invite") > asked);
    assert_eq!(refused_on_panel(&stand).await, json!([]));
}

#[tokio::test]
async fn a_right_lost_on_the_ship_removes_at_the_next_look() {
    let stand = two_departments();
    assert_eq!(press(&stand).await.0, 200);
    stand.people.may_join("anna", "group:ops", Some(false));
    stand.fake.set(
        "members",
        Ok(json!({ "members": ["U0BOT", "U1"] })),
    );
    let _ = stand.engine.look_once().await;
    let calls = stand.fake.calls();
    let at = |method: &str| {
        calls
            .iter()
            .position(|(m, p)| m == method && p["channel"] == "C1")
    };
    assert!(at("kick").is_some(), "{calls:?}");
    // Nothing changed and nothing was said: the members are not asked again.
    let looks = stand.fake.count("members");
    let _ = stand.engine.look_once().await;
    assert_eq!(stand.fake.count("members"), looks);
}

// ---------- the move is long: a pause or another app in the middle of it ----------

#[tokio::test]
async fn a_pause_in_the_middle_of_the_move_holds_the_rest_until_it_is_lifted() {
    let stand = two_departments();
    stand
        .fake
        .set("invite", refused("user_is_restricted"));
    let paused = stand.paused.clone();
    stand.fake.on_call(move |method| {
        if method == "create_private_channel" {
            paused.store(true, Ordering::Relaxed);
        }
    });
    assert_eq!(press(&stand).await, (200, json!({})));
    assert_eq!(stand.fake.count("create_private_channel"), 1);
    assert_eq!(stand.posted().len(), 0);
    assert_eq!(stand.fake.count("invite"), 0);
    let bob = json!({ "name": "bob", "reason": "user_is_restricted" });
    // Lifted, and paused again at the first thread.
    let paused = stand.paused.clone();
    stand.fake.on_call(move |method| {
        if method == "start_thread" {
            paused.store(true, Ordering::Relaxed);
        }
    });
    stand.paused.store(false, Ordering::Relaxed);
    stand.advance(61_000);
    let _ = stand.engine.look_once().await;
    assert_eq!(stand.fake.count("create_private_channel"), 2);
    assert_eq!(stand.posted().len(), 1);
    stand.fake.on_call(|_| {});
    stand.paused.store(false, Ordering::Relaxed);
    stand.advance(61_000);
    let _ = stand.engine.look_once().await;
    assert_eq!(stand.fake.count("create_private_channel"), 2);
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
    s.forget_workspace(START);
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
        press_while(&stand, "create_private_channel", change).await;
        assert_eq!(stand.fake.count("create_private_channel"), 1);
        assert_eq!(stand.fake.count("invite"), 0);
        assert_eq!(stand.posted().len(), 0);
        assert!(state_of(&stand).channels.is_empty());
        assert_eq!(refused_on_panel(&stand).await, json!([]));

        let stand = two_departments();
        press_while(&stand, "start_thread", change).await;
        assert_eq!(stand.posted().len(), 1);
        let links = state_of(&stand).links;
        assert!(links.values().all(|l| l.threads.is_empty()), "{links:?}");
    }
}

#[tokio::test]
async fn a_new_token_for_the_same_workspace_does_not_stop_the_move() {
    for method in ["create_private_channel", "start_thread"] {
        let stand = two_departments();
        press_while(&stand, method, |s| connected(s, "T1")).await;
        stand.advance(61_000);
        let _ = stand.engine.look_once().await;
        assert_eq!(stand.fake.count("create_private_channel"), 2, "{method}");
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
        "members",
        Ok(json!({ "members": ["U0BOT", "U2"] })),
    );
    let asked = stand.fake.count("invite");
    stand.paused.store(true, Ordering::Relaxed);
    let _ = stand.engine.look_once().await;
    let out = params(&stand, "kick");
    assert!(
        out.contains(&json!({ "channel": "C2", "user": "U2" })),
        "{out:?}"
    );
    assert_eq!(stand.fake.count("invite"), asked);
    stand.paused.store(false, Ordering::Relaxed);
    let _ = stand.engine.look_once().await;
    let invited = params(&stand, "invite");
    assert!(
        invited[asked..].contains(&json!({ "channel": "C2", "user": "U1" })),
        "{invited:?}"
    );
}

#[tokio::test]
async fn nobody_is_invited_once_the_app_is_gone_while_the_members_are_asked() {
    let changes: [fn(&mut State); 2] = [disconnected, |s| connected(s, "T2")];
    for change in changes {
        let stand = two_departments();
        press_while(&stand, "members", change).await;
        assert_eq!(stand.fake.count("invite"), 0);
    }
}

// ---------- what an earlier connection was answered says nothing of the next one ----------

#[tokio::test]
async fn the_loop_tells_whether_slack_still_takes_the_app() {
    let stand = Stand::new();
    stand.connect_app();
    *lock(&stand.fake.health) = Some("auth_required");
    let _ = stand.engine.look_once().await;
    assert_eq!(stand.engine.status(), "token_revoked");
    *lock(&stand.fake.health) = Some("retry");
    let _ = stand.engine.look_once().await;
    assert_eq!(stand.engine.status(), "slack_unreachable");
    *lock(&stand.fake.health) = None;
    let _ = stand.engine.look_once().await;
    assert_eq!(stand.engine.status(), "running");
}

#[tokio::test]
async fn a_refusal_of_the_earlier_token_says_nothing_about_the_new_one() {
    let stand = Stand::new();
    stand.connect_app();
    *lock(&stand.fake.health) = Some("auth_required");
    let engine = stand.engine.clone();
    stand.fake.on_call(move |_| {
        let _ = engine.change(|s| connected(s, "T1"));
    });
    let _ = stand.engine.look_once().await;
    assert_ne!(stand.engine.status(), "token_revoked");
}

#[tokio::test]
async fn what_the_earlier_app_was_refused_is_forgotten_with_it() {
    for another in [true, false] {
        let stand = two_departments();
        stand
            .fake
            .set("invite", refused("user_is_restricted"));
        assert_eq!(press(&stand).await.0, 200);
        let (code, _) = if another {
            stand.fake.set(
                "auth_test",
                Ok(json!({ "team_id": "T2", "user_id": "U0BOT" })),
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
async fn after_the_move_a_new_group_appears_by_itself() {
    let stand = two_departments();
    assert_eq!(press(&stand).await.0, 200);
    stand.fake.set(
        "create_private_channel",
        Ok(json!({ "channel": "C3" })),
    );
    lock(&stand.people.groups).push(("group:room-1".into(), "Plans".into()));
    stand.people.may_join("anna", "group:room-1", Some(true));
    stand.fake.set(
        "members",
        Ok(json!({ "members": ["U0BOT"] })),
    );
    let made = stand.fake.count("create_private_channel");
    let _ = stand.engine.look_once().await;
    assert_eq!(stand.fake.count("create_private_channel"), made + 1);
    let _ = stand.engine.look_once().await;
    assert_eq!(
        stand.fake.count("create_private_channel"),
        made + 1,
        "once a minute, and only what is missing"
    );
}

#[tokio::test]
async fn a_group_slack_refuses_holds_up_neither_the_others_nor_the_threads() {
    let stand = two_departments();
    // Every name tried for one group is taken.
    for _ in 0..3 {
        stand
            .fake
            .then("create_private_channel", refused("name_taken"));
    }
    assert_eq!(press(&stand).await.0, 200);
    let refused = refused_on_panel(&stand).await;
    assert_eq!(refused.as_array().map(Vec::len), Some(1));
    assert_eq!(refused[0]["reason"], "name_taken");
    assert_eq!(stand.fake.count("create_private_channel"), 4);
    assert_eq!(stand.posted().len(), 3, "the threads are made");
}

#[tokio::test]
async fn a_round_that_stops_early_keeps_the_refused_invitations_and_tries_them_again() {
    let stand = two_departments();
    stand
        .fake
        .set("invite", refused("user_is_restricted"));
    assert_eq!(press(&stand).await.0, 200);
    let named = refused_on_panel(&stand).await;
    // A limit on the first channel: the round stops before the second one is looked at.
    stand
        .fake
        .then("members", refused("ratelimited"));
    stand.advance(61_000);
    let _ = stand.engine.look_once().await;
    let shown = refused_on_panel(&stand).await;
    for name in named.as_array().into_iter().flatten() {
        assert!(
            shown.as_array().is_some_and(|s| s.contains(name)),
            "{shown}"
        );
    }
    let asked = stand.fake.count("invite");
    stand.advance(61_000);
    let _ = stand.engine.look_once().await;
    assert_eq!(stand.fake.count("invite"), asked + 2);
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
    assert_eq!(stand.fake.count("create_private_channel"), 2);
    assert_eq!(state_of(&stand).channels["C1"].blocked, None);
}

#[tokio::test]
async fn a_new_thread_of_an_agent_gets_the_last_six_lines_of_the_talk() {
    let stand = two_departments();
    stand.people.may_reach("anna", "mira", Some(true));
    lock(&stand.inbox.letters)
        .extend((1..=8).map(|n| super::feed::letter(n, "mira", "anna", &format!("line {n}"))));
    assert_eq!(press(&stand).await, (200, json!({})));
    assert_eq!(press(&stand).await, (200, json!({})));
    let sends = stand.fake.sends().into_iter();
    let in_thread = sends.filter(|s| {
        s["address"]["channel"] == "D1" && s["address"]["thread_ts"] == "1700000010.000100"
    });
    let said: Vec<Value> = in_thread.map(|s| s["message"]["text"].clone()).collect();
    let last: Vec<Value> = (3..=8).map(|n| json!(format!("line {n}"))).collect();
    assert_eq!(said, last);
}
