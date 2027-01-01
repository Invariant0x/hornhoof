//! S1–S2: the owner connects the app and the token stays in the private place. The rest of the scenarios are
//! in the modules below; all run over the stand of `stand.rs` and `fakes.rs`, with no network.

#[path = "audit_guards.rs"]
mod audit_guards;
#[path = "fakes.rs"]
pub(super) mod fakes;
use serde_json::{Value, json};
#[path = "helpers.rs"]
mod helpers;
#[path = "links.rs"]
mod links;
use super::engine::Keep;
use stand::*;
#[path = "records.rs"]
mod records;
#[path = "review.rs"]
mod review;
#[path = "stand.rs"]
pub(super) mod stand;
#[path = "structure.rs"]
mod structure;
#[path = "talk.rs"]
mod talk;
#[path = "feed.rs"]
mod feed;

const GOOD: &str = "xoxb-1-1-test-token-value";

fn app_body(token: &str) -> Value {
    json!({ "token": token })
}

// ---------- S1: the owner connects the app ----------

#[tokio::test]
async fn the_owner_connects_the_app_and_the_token_is_nowhere_but_the_private_file() {
    let stand = Stand::new();
    let (code, body) = connect_with(&stand, GOOD).await;
    assert_eq!(code, 200, "{body}");
    assert_eq!(stand.memory.token().as_deref(), Some(GOOD));
    assert!(
        !stand.memory.saved_text().contains(GOOD),
        "the token is not in the state"
    );
    let (_, shown) = call(&stand, "GET", "/", Value::Null, captain()).await;
    assert_eq!(shown["app"]["team"], "Crew");
    assert_eq!(shown["app"]["botName"], "hornhoof");
    assert!(
        !shown.to_string().contains("xoxb"),
        "no token in the overview"
    );
    // Only `auth_test` was asked of Slack, over a connection of its own with the token alone, then taken off.
    assert_eq!(
        stand
            .fake
            .calls()
            .iter()
            .map(|(m, _)| m.as_str())
            .collect::<Vec<_>>(),
        ["auth_test"]
    );
    let connects = stand.fake.connects();
    assert_eq!(connects.len(), 1);
    assert_eq!(connects[0]["config"], json!({ "bot_token": GOOD }));
    assert!(stand.fake.connections().is_empty());
    assert_eq!(stand.fake.unexpected(), 0);
}

#[tokio::test]
async fn a_token_slack_refuses_is_not_kept() {
    let stand = Stand::new();
    stand.fake.set("auth_test", refused("invalid_auth"));
    let (code, body) = call(&stand, "PUT", "/app", app_body(GOOD), captain()).await;
    assert_eq!(
        (code, &body["error"]),
        (400, &json!("app_refused")),
        "{body}"
    );
    assert!(stand.memory.token().is_none());
    assert!(stand.engine.app().is_none());
    assert_eq!(
        stand
            .memory
            .saves
            .load(std::sync::atomic::Ordering::Relaxed),
        0
    );
    // Slack that does not answer is another thing: the owner may try again, nothing is kept either.
    stand
        .fake
        .set("auth_test", Err(super::manage::SlackError::unreachable()));
    let (code, body) = call(&stand, "PUT", "/app", app_body(GOOD), captain()).await;
    assert_eq!(
        (code, &body["error"]),
        (503, &json!("service_unavailable")),
        "{body}"
    );
    assert!(stand.memory.token().is_none());
    // A text that is no bot token is refused before anything leaves.
    let before = stand.fake.calls().len();
    let (code, body) = call(&stand, "PUT", "/app", app_body("not a token"), captain()).await;
    assert_eq!((code, &body["error"]), (400, &json!("token_invalid")));
    assert_eq!(stand.fake.calls().len(), before);
}

#[tokio::test]
async fn only_the_owner_manages_the_app_and_repeats_the_chats() {
    let stand = Stand::new();
    stand.fake.set("auth_test", auth_ok());
    stand.link("anna", "U1", "D1", false);
    let routes = [
        ("PUT", "/app", app_body(GOOD)),
        ("DELETE", "/app", Value::Null),
        ("DELETE", "/links/anna", Value::Null),
        ("POST", "/repeat", json!({ "language": "en" })),
    ];
    for (who_, actor) in [
        ("a member", who("anna", false, false)),
        ("a member from outside", who("anna", false, true)),
    ] {
        for (method, path, body) in &routes {
            let (code, _) = call(&stand, method, path, body.clone(), actor.clone()).await;
            assert_eq!(code, 403, "{who_}: {method} {path}");
        }
    }
    let (code, _) = call(&stand, "GET", "/", Value::Null, nobody()).await;
    assert_eq!(code, 401);
    assert!(stand.fake.calls().is_empty(), "nothing reached Slack");
    assert!(stand.memory.token().is_none());
    assert!(
        stand
            .engine
            .read(|s| s.links.contains_key("anna") && s.channels.is_empty() && !s.consent.send)
            .unwrap_or(false)
    );
}

// ---------- S2: the token only in the private place ----------

#[tokio::test]
async fn without_a_private_place_nothing_is_asked_and_nothing_is_written() {
    let stand = Stand::with(false);
    stand.fake.set("auth_test", auth_ok());
    let (code, body) = call(&stand, "PUT", "/app", app_body(GOOD), captain()).await;
    assert_eq!(
        (code, &body["error"]),
        (503, &json!("slack_private_storage_missing")),
        "{body}"
    );
    assert!(stand.fake.calls().is_empty(), "the token is not even tried");
    assert!(stand.memory.token().is_none());
    assert!(stand.engine.app().is_none());
    assert_eq!(
        stand
            .memory
            .saves
            .load(std::sync::atomic::Ordering::Relaxed),
        0
    );
    let (_, shown) = call(&stand, "GET", "/", Value::Null, captain()).await;
    assert_eq!(shown["admin"]["privateStorage"], false);
}

#[tokio::test]
async fn a_failed_save_leaves_neither_the_app_nor_the_token() {
    let stand = Stand::new();
    stand.fake.set("auth_test", auth_ok());
    stand
        .memory
        .fail_save
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let (code, _) = call(&stand, "PUT", "/app", app_body(GOOD), captain()).await;
    assert_eq!(code, 503);
    assert!(
        stand.memory.token().is_none(),
        "no token for an app that was not kept"
    );
    assert!(stand.engine.app().is_none());
}

#[tokio::test]
async fn disconnecting_forgets_the_token_and_what_belongs_to_the_workspace() {
    let stand = Stand::new();
    stand.connect_app();
    stand.link("anna", "U1", "D1", false);
    let (code, _) = call(&stand, "DELETE", "/app", Value::Null, captain()).await;
    assert_eq!(code, 200);
    assert!(stand.memory.token().is_none());
    assert!(
        stand
            .engine
            .read(|s| s.app.is_none())
            .unwrap_or(false)
    );
    assert!(
        stand
            .engine
            .read(|s| s.links.contains_key("anna"))
            .unwrap_or(false),
        "people stay linked, they are people"
    );
}

#[tokio::test]
async fn a_disconnect_that_cannot_be_written_leaves_the_app_and_the_token() {
    let stand = Stand::new();
    stand.connect_app();
    for broken in [&stand.memory.fail_token, &stand.memory.fail_save] {
        broken.store(true, std::sync::atomic::Ordering::Relaxed);
        let (code, _) = call(&stand, "DELETE", "/app", Value::Null, captain()).await;
        assert_eq!(code, 503);
        assert!(stand.memory.token().is_some());
        assert!(stand.engine.app().is_some());
        broken.store(false, std::sync::atomic::Ordering::Relaxed);
    }
}

#[tokio::test]
async fn a_disconnect_the_core_did_not_take_is_told_and_can_be_asked_again() {
    let stand = Stand::new();
    stand.connect_app();
    stand.engine.configure().await.unwrap();
    assert_eq!(stand.fake.connections().len(), 1);
    stand.fake.set("channel.disconnect", refused("unavailable"));
    let (code, _) = call(&stand, "DELETE", "/app", Value::Null, captain()).await;
    assert_eq!(code, 503);
    assert!(stand.memory.token().is_some() && stand.engine.app().is_some());
    stand.fake.unset("channel.disconnect");
    let (code, _) = call(&stand, "DELETE", "/app", Value::Null, captain()).await;
    assert_eq!(code, 200);
    assert!(stand.memory.token().is_none());
    assert!(stand.fake.connections().is_empty(), "the core keeps no token");
}

/// The linking records as the file of today's code holds them: read, and written back byte for byte.
#[test]
fn the_kept_file_is_read_and_written_byte_for_byte() {
    let kept = concat!(
        r#"{"app":null,"consent":{"send":true},"#,
        r#""codes":[{"digest":"ab12","memberId":"eve","name":"Eve","owner":false,"expiresAt":5}],"#,
        r#""pending":{"oz":{"slackId":"U2","dm":"D2","owner":false,"name":"Oz","expiresAt":6}},"#,
        r#""links":{"cap":{"slackId":"U1","dm":"D1","name":"Cap","owner":true,"linkedAt":7,"#,
        r#""threads":{"mira":"1.2"}}},"#,
        r#""channels":{},"#,
        r#""badTries":{"U3":[8]}}"#,
    );
    let state: super::model::State = serde_json::from_str(kept).unwrap();
    assert_eq!(serde_json::to_string(&state).unwrap(), kept);
    // A file written while the account had a name and messages were queued here is read as well.
    let before = kept
        .replace(r#""badTries""#, r#""incoming":[],"noticed":{"U3":9},"badTries""#)
        .replace(r#""dm":"D2""#, r#""slackName":"oz","dm":"D2""#);
    let old: super::model::State = serde_json::from_str(&before).unwrap();
    assert_eq!(old, state);
}

#[tokio::test]
async fn the_tool_connects_and_moves_as_the_page_does_and_never_says_the_token() {
    let stand = Stand::new();
    stand.fake.set("auth_test", stand::auth_ok());
    let secret = |name: &str| (name == "Slack").then(|| GOOD.to_owned());
    let ask = json!({ "do": "connect", "key": "Slack" });
    let refused = super::asked(&stand.engine, &ask, || false, secret).await;
    assert_eq!(refused["refused"], "A member asked, and this is the captain's.");
    let early = super::asked(&stand.engine, &json!({ "do": "move" }), || true, secret).await;
    assert_eq!(early["refused"], "No Slack app is connected yet: connect it first.");
    let lost = json!({ "do": "connect", "key": "Gone" });
    let lost = super::asked(&stand.engine, &lost, || true, secret).await;
    assert_eq!(lost["refused"], "The vault gave no record named \"Gone\".");
    assert!(stand.memory.token().is_none());
    let done = super::asked(&stand.engine, &ask, || true, secret).await;
    assert_eq!(done["done"], "The Slack app is connected.");
    assert_eq!(stand.memory.token().as_deref(), Some(GOOD));
    assert!(!format!("{refused}{early}{lost}{done}").contains(GOOD));
}
