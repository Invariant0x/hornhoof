//! The first round of the review: a pause stops what goes to Slack, a pause in the company keeps the message
//! waiting, a long run of messages is read in full, and a failed connect gives the old token back.

use super::super::engine::Keep;
use super::helpers::reach_of;
use super::stand::*;
use serde_json::{Value, json};
use std::sync::atomic::Ordering;

#[tokio::test]
async fn the_threads_are_not_made_while_the_company_is_paused() {
    let stand = Stand::new();
    stand.anna_with_mira();
    // `anna_with_mira` has the thread of Mira already: the threads are to be made, so none is there.
    let _ = stand.engine.change(|s| {
        if let Some(link) = s.links.get_mut("anna") {
            link.threads.clear();
        }
    });
    stand.consent(true);
    stand.fake.set(
        "start_thread",
        Ok(json!({ "thread_ts": "1700000010.000100" })),
    );
    stand.paused.store(true, Ordering::Relaxed);
    let (code, e) = call(
        &stand,
        "POST",
        "/repeat",
        json!({ "language": "en" }),
        captain(),
    )
    .await;
    assert_eq!((code, &e["error"]), (423, &json!("paused")));
    assert_eq!(stand.fake.count("start_thread"), 0);
    stand.paused.store(false, Ordering::Relaxed);
    stand
        .people
        .can_reach("anna", reach_of(&[("mira", "Mira")], None));
    let (code, _) = call(
        &stand,
        "POST",
        "/repeat",
        json!({ "language": "en" }),
        captain(),
    )
    .await;
    assert_eq!(code, 200, "it works again when the pause is over");
    assert_eq!(stand.fake.count("start_thread"), 1);
}

#[tokio::test]
async fn a_pause_makes_no_channel_or_thread_by_itself_and_still_removes_who_may_not_read() {
    let stand = Stand::new();
    a_bound_channel(&stand);
    let _ = stand.engine.change(|s| {
        if let Some(link) = s.links.get_mut("anna") {
            link.threads.clear();
        }
    });
    stand.people.may_join("anna", "group:ops", Some(false));
    stand.people.may_join("anna", "group:dev", Some(true));
    stand
        .people
        .can_reach("anna", reach_of(&[("mira", "Mira")], None));
    stand
        .fake
        .set("kick", Ok(json!({})));
    stand.paused.store(true, Ordering::Relaxed);
    stand.engine.look_once().await.ok();
    assert_eq!(stand.fake.count("create_private_channel"), 0);
    assert_eq!(stand.fake.count("start_thread"), 0);
    assert_eq!(stand.fake.count("kick"), 1);
}

#[tokio::test]
async fn a_failed_connect_gives_the_working_token_back_and_not_nothing() {
    let stand = Stand::new();
    let (code, _) = connect_with(&stand, TOKEN).await;
    assert_eq!(code, 200);
    stand.memory.fail_save.store(true, Ordering::Relaxed);
    let other = "xoxb-3-3-another-test-token";
    let (code, _) = put_app(&stand, other).await;
    assert_eq!(code, 503);
    assert_eq!(
        stand.memory.token().as_deref(),
        Some(TOKEN),
        "the old token still works"
    );
}

/// Anna's channel C1 carries the department `ops`.
fn a_bound_channel(stand: &Stand) {
    stand.anna_with_mira();
    stand.consent(true);
    stand.people.may_join("anna", "group:ops", Some(true));
    let _ = stand.engine.change(|s| {
        let c = s.channels.entry("C1".into()).or_default();
        c.conversation = Some("group:ops".into());
    });
    stand.fake.set(
        "members",
        Ok(json!({ "members": ["U0BOT", "U1"] })),
    );
    stand.fake.set(
        "start_thread",
        Ok(json!({ "thread_ts": "1700000009.000100" })),
    );
}

#[tokio::test]
async fn a_bound_channel_that_is_gone_is_blocked_and_not_asked_again() {
    let stand = Stand::new();
    a_bound_channel(&stand);
    stand.consent(false);
    stand
        .fake
        .set("members", refused("channel_not_found"));
    for _ in 0..2 {
        assert!(stand.engine.look_once().await.is_ok());
    }
    assert_eq!(stand.fake.count("members"), 1);
    let (_, shown) = call(&stand, "GET", "/", Value::Null, captain()).await;
    assert_eq!(shown["admin"]["channels"][0]["reason"], "channel_not_found");
}

// ---------- R5-3: a public link serves a person's own link, not the owner's part ----------

#[tokio::test]
async fn through_a_public_link_a_participant_and_the_owner_link_as_at_home() {
    let stand = Stand::new();
    stand.connect_app();
    stand.people.add("anna", true, false);
    stand.people.add("captain", true, true);
    let anna = || who("anna", false, true);
    let (status, issued) = call(&stand, "POST", "/link", Value::Null, anna()).await;
    assert_eq!(status, 200, "{issued}");
    let code = code_of(&issued);
    assert!(send_code(&stand, code, "U1", "D1").is_ok());
    let confirm = json!({ "slackId": "U1" });
    let (status, _) = call(&stand, "POST", "/link/confirm", confirm, anna()).await;
    assert_eq!(status, 200);

    // The owner is the owner from outside too.
    let outside = || who("captain", true, true);
    let (status, issued) = call(&stand, "POST", "/link", Value::Null, outside()).await;
    assert_eq!(status, 200, "{issued}");
    let code = code_of(&issued);
    assert!(send_code(&stand, code, "U2", "D2").is_ok());
    let confirm = json!({ "slackId": "U2" });
    let (status, _) = call(&stand, "POST", "/link/confirm", confirm, outside()).await;
    assert_eq!(status, 200);

    for (id, owner) in [("anna", false), ("captain", true)] {
        let outside = who(id, owner, true);
        let (status, view) = call(&stand, "GET", "/", Value::Null, outside).await;
        assert_eq!((status, &view["link"]["state"]), (200, &json!("linked")));
        assert_eq!(view.get("admin").is_some(), owner, "{id}: {view}");
    }
}

#[tokio::test]
async fn through_a_public_link_the_link_is_taken_back_and_the_owners_part_is_refused() {
    let stand = Stand::new();
    stand.anna_with_mira();
    let before = state_of(&stand);
    for (method, path, body) in [
        ("PUT", "/app", json!({ "token": TOKEN })),
        ("DELETE", "/app", Value::Null),
        ("DELETE", "/links/anna", Value::Null),
        ("POST", "/repeat", json!({ "language": "en" })),
    ] {
        let (status, e) = call(&stand, method, path, body, who("anna", false, true)).await;
        let refused = (status, &e["error"]);
        assert_eq!(refused, (403, &json!("forbidden")), "{method} {path}");
    }
    assert_eq!(state_of(&stand), before, "the owner's part is as it was");
    stand.link("captain", "U2", "D2", true);
    for (id, owner) in [("anna", false), ("captain", true)] {
        let outside = who(id, owner, true);
        let (status, _) = call(&stand, "DELETE", "/link", Value::Null, outside).await;
        assert_eq!(status, 200, "{id}");
        assert!(!state_of(&stand).links.contains_key(id));
    }
}
