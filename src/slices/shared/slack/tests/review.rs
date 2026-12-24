//! The first round of the review: a pause stops what goes to Slack, a pause in the company keeps the message
//! waiting, a long run of messages is read in full, and a failed connect gives the old token back.

use super::super::{
    engine::{Keep, Verdict},
    queue::request_id,
    web::WebError,
};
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
        "chat.postMessage",
        Ok(json!({ "ok": true, "ts": "1700000010.000100" })),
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
    assert_eq!(stand.fake.count("chat.postMessage"), 0);
    stand.paused.store(false, Ordering::Relaxed);
    stand.fake.set(
        "conversations.list",
        Ok(json!({ "ok": true, "channels": [] })),
    );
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
    assert_eq!(stand.fake.count("chat.postMessage"), 1);
}

#[tokio::test]
async fn a_pause_makes_no_channel_or_thread_by_itself_and_still_removes_who_may_not_read() {
    let stand = Stand::new();
    a_bound_channel_with_a_line(&stand);
    let _ = stand.engine.change(|s| {
        if let Some(link) = s.links.get_mut("anna") {
            link.threads.clear();
        }
    });
    stand
        .people
        .may_join("anna", "group:ops", Verdict::Denied("out".into()));
    stand.people.may_join("anna", "group:dev", Verdict::Allowed);
    stand
        .people
        .can_reach("anna", reach_of(&[("mira", "Mira")], None));
    stand
        .fake
        .set("conversations.kick", Ok(json!({ "ok": true })));
    stand.paused.store(true, Ordering::Relaxed);
    stand.engine.poll_once().await.ok();
    assert_eq!(stand.fake.count("conversations.create"), 0);
    assert_eq!(stand.fake.count("chat.postMessage"), 0);
    assert_eq!(stand.fake.count("conversations.kick"), 1);
}

#[tokio::test]
async fn a_pause_in_the_company_keeps_the_message_waiting_and_it_arrives_once() {
    let stand = Stand::new();
    stand.anna_with_mira();
    stand.consent(true);
    stand.in_thread(&[("1700000001.000100", "hello Mira")]);
    stand.fake.set(
        "chat.postMessage",
        Ok(json!({ "ok": true, "ts": "1700000009.000100" })),
    );
    inbox_says(&stand, 423, json!({ "error": "paused" }));
    round(&stand).await;
    let waiting = state_of(&stand);
    assert_eq!(waiting.incoming.len(), 1, "the message waits");
    assert_eq!(
        stand.fake.count("chat.postMessage"),
        0,
        "nobody is told it was not delivered"
    );
    inbox_says(&stand, 200, json!({}));
    stand.clock.fetch_add(3_600_000, Ordering::Relaxed);
    stand.engine.work_once().await;
    stand.clock.fetch_add(3_600_000, Ordering::Relaxed);
    stand.engine.work_once().await;
    assert_eq!(state_of(&stand).incoming.len(), 0);
    assert_eq!(state_of(&stand).awaiting.len(), 1);
    let ids: Vec<Value> = stand
        .inbox
        .recorded()
        .into_iter()
        .filter_map(|(_, _, sub, body)| sub.ends_with("/send").then_some(body))
        .map(|b| b.map_or(Value::Null, |b| b["id"].clone()))
        .collect();
    let id = json!(request_id("T1", "D1", "1700000001.000100"));
    assert_eq!(
        ids,
        vec![id.clone(), id],
        "the same letter id each time, so the inbox takes it once"
    );
}

#[tokio::test]
async fn a_run_of_more_than_one_page_is_read_to_its_end_and_nothing_between_is_lost() {
    let stand = Stand::new();
    stand.anna_with_mira();
    stand.consent(true);
    stand.fake.set(
        "conversations.list",
        Ok(json!({ "ok": true, "channels": [{ "id": "D1", "user": "U1", "is_im": true }] })),
    );
    let line = |ts: &str| json!({ "ts": ts, "user": "U1", "text": format!("line {ts}") });
    stand.fake.then(
        "conversations.history#D1",
        Ok(json!({
            "ok": true,
            "messages": [line("1700000003.000100"), line("1700000002.000100")],
            "has_more": true,
            "response_metadata": { "next_cursor": "page2" }
        })),
    );
    stand.fake.then(
        "conversations.history#D1",
        Ok(json!({ "ok": true, "messages": [line("1700000001.000100")], "has_more": false })),
    );
    stand.fake.set(
        "chat.postMessage",
        Ok(json!({ "ok": true, "ts": "1700000009.000100" })),
    );
    stand.engine.poll_once().await.ok();
    let asked: Vec<Value> = stand
        .fake
        .calls()
        .into_iter()
        .filter(|(m, _)| m == "conversations.history")
        .map(|(_, p)| p)
        .collect();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert_eq!(asked[1]["cursor"], "page2");
    let held = state_of(&stand);
    let mut have: Vec<String> = held.incoming.iter().map(|i| i.ts.clone()).collect();
    have.sort();
    assert_eq!(
        have,
        [
            "1700000001.000100",
            "1700000002.000100",
            "1700000003.000100"
        ]
    );
    assert_eq!(
        held.cursors.get("D1").map(String::as_str),
        Some("1700000003.000100")
    );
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

/// Anna's channel C1 carries the department `ops`; Slack shows one line there.
fn a_bound_channel_with_a_line(stand: &Stand) {
    stand.anna_with_mira();
    stand.in_thread(&[]);
    stand.consent(true);
    stand.people.may_join("anna", "group:ops", Verdict::Allowed);
    let _ = stand.engine.change(|s| {
        let c = s.channels.entry("C1".into()).or_default();
        c.conversation = Some("group:ops".into());
        c.feed_started = true;
    });
    stand.fake.set(
        "conversations.members",
        Ok(json!({ "ok": true, "members": ["U0BOT", "U1"] })),
    );
    let line = json!({ "ts": "1700000005.000100", "user": "U1", "text": "hi ops" });
    stand.fake.set(
        "conversations.history#C1",
        Ok(json!({ "ok": true, "messages": [line] })),
    );
    stand.fake.set(
        "chat.postMessage",
        Ok(json!({ "ok": true, "ts": "1700000009.000100" })),
    );
}

fn asks_of_the_department(stand: &Stand) -> Vec<(String, Value)> {
    let sent = stand.inbox.recorded();
    let asks = sent
        .into_iter()
        .filter(|(_, _, sub, _)| sub.starts_with("groups/ops/"));
    asks.map(|(_, _, sub, body)| (sub, body.unwrap_or(Value::Null)))
        .collect()
}

#[tokio::test]
async fn the_line_and_the_feed_ask_the_company_as_slack_so_the_owner_gets_no_bypass() {
    let stand = Stand::new();
    a_bound_channel_with_a_line(&stand);
    let answer =
        json!({ "message": { "id": "g-0000000001" }, "cursor": "g-0000000001", "messages": [] });
    inbox_says(&stand, 200, answer);
    round(&stand).await;
    let asks = asks_of_the_department(&stand);
    let kinds: Vec<&str> = asks.iter().map(|(s, _)| s.as_str()).collect();
    assert!(
        kinds.contains(&"groups/ops/messages") && kinds.contains(&"groups/ops/feed"),
        "{kinds:?}"
    );
    assert!(asks.iter().all(|(_, b)| b["via"] == "slack"), "{asks:?}");
}

#[tokio::test]
async fn a_person_who_is_not_in_the_department_is_refused_once_and_the_line_does_not_wait_forever()
{
    let stand = Stand::new();
    a_bound_channel_with_a_line(&stand);
    inbox_says(&stand, 403, json!({ "error": "not_member" }));
    round(&stand).await;
    stand.clock.fetch_add(3_600_000, Ordering::Relaxed);
    round(&stand).await;
    let lines = asks_of_the_department(&stand);
    let tries = lines
        .iter()
        .filter(|(s, _)| s == "groups/ops/messages")
        .count();
    assert_eq!(tries, 1, "{lines:?}");
    assert_eq!(state_of(&stand).incoming.len(), 0);
    assert!(lines.iter().all(|(_, b)| b["via"] == "slack"), "{lines:?}");
}

#[tokio::test]
async fn a_line_for_a_department_that_is_gone_is_refused_and_does_not_wait_forever() {
    let stand = Stand::new();
    a_bound_channel_with_a_line(&stand);
    inbox_says(&stand, 404, json!({ "error": "not_found" }));
    round(&stand).await;
    assert!(state_of(&stand).incoming.is_empty());
}

/// Slack answers the history of the bound channel with this error.
fn history_fails(stand: &Stand, error: &str, retry_after: Option<u64>) {
    let error = WebError {
        error: Some(error.into()),
        retry_after,
    };
    stand.fake.set("conversations.history#C1", Err(error));
}

#[tokio::test]
async fn a_bound_channel_that_is_gone_is_blocked_and_the_direct_channels_are_still_read() {
    let stand = Stand::new();
    a_bound_channel_with_a_line(&stand);
    stand.anna_says_hello();
    history_fails(&stand, "channel_not_found", None);
    let polled = stand.engine.poll_once().await;
    assert!(polled.is_ok(), "{polled:?}");
    stand.engine.work_once().await;
    assert_eq!(stand.inbox.sends(), 1, "Anna's direct message arrived once");
    let held = state_of(&stand);
    assert_eq!(
        held.channels["C1"].blocked.as_deref(),
        Some("channel_not_found")
    );
    let (_, shown) = call(&stand, "GET", "/", Value::Null, captain()).await;
    assert_eq!(shown["admin"]["channels"][0]["reason"], "channel_not_found");
    // A blocked channel is not asked again every round.
    let asked = stand.fake.count("conversations.history");
    stand.engine.poll_once().await.ok();
    assert_eq!(
        stand.fake.count("conversations.history"),
        asked + 1,
        "only the direct channel"
    );
}

#[tokio::test]
async fn a_failing_thread_or_a_temporary_error_skips_that_one_and_the_rest_is_read() {
    let stand = Stand::new();
    a_bound_channel_with_a_line(&stand);
    stand.anna_says_hello();
    stand
        .fake
        .set("conversations.history#C1", Err(WebError::unreachable()));
    let polled = stand.engine.poll_once().await;
    assert!(polled.is_ok(), "{polled:?}");
    assert_eq!(
        state_of(&stand).channels["C1"].blocked,
        None,
        "a temporary error blocks nothing"
    );
    history_fails(&stand, "ratelimited", Some(3));
    assert!(
        stand.engine.poll_once().await.is_err(),
        "a rate limit goes up"
    );
    history_fails(&stand, "invalid_auth", None);
    assert!(
        stand
            .engine
            .poll_once()
            .await
            .is_err_and(|e| e.app_refused())
    );
}

// ---------- R5-3: a public link serves a person's own link, not the owner's part ----------

#[tokio::test]
async fn through_a_public_link_a_participant_links_and_the_owner_does_it_at_home() {
    let stand = Stand::new();
    stand.connect_app();
    stand.people.add("anna", true, false);
    stand.people.add("captain", true, true);
    let anna = || who("anna", false, true);
    let (status, issued) = call(&stand, "POST", "/link", Value::Null, anna()).await;
    assert_eq!(status, 200, "{issued}");
    let code = issued["code"].as_str().unwrap_or_default();
    assert!(send_code(&stand, code, "U1", "D1").is_ok());
    let confirm = json!({ "slackId": "U1" });
    let (status, _) = call(&stand, "POST", "/link/confirm", confirm, anna()).await;
    assert_eq!(status, 200);

    // The owner: a code and its confirmation at home only.
    let code = code_for_owner(&stand).await;
    assert!(send_code(&stand, &code, "U2", "D2").is_ok());
    let confirm = json!({ "slackId": "U2" });
    let before = state_of(&stand);
    for (path, body) in [("/link", Value::Null), ("/link/confirm", confirm.clone())] {
        let outside = who("captain", true, true);
        let (status, e) = call(&stand, "POST", path, body, outside).await;
        let refused = (status, &e["error"]);
        assert_eq!(refused, (403, &json!("forbidden")), "{path}");
    }
    assert_eq!(state_of(&stand), before);
    let (status, _) = call(&stand, "POST", "/link/confirm", confirm, captain()).await;
    assert_eq!(status, 200);

    for (id, owner) in [("anna", false), ("captain", true)] {
        let outside = who(id, owner, true);
        let (status, view) = call(&stand, "GET", "/", Value::Null, outside).await;
        assert_eq!((status, &view["link"]["state"]), (200, &json!("linked")));
        assert!(view.get("admin").is_none(), "{id}: {view}");
    }
}

/// The owner's code, taken at the local address.
async fn code_for_owner(stand: &Stand) -> String {
    let (status, body) = call(stand, "POST", "/link", Value::Null, captain()).await;
    assert_eq!(status, 200, "{body}");
    body["code"].as_str().unwrap_or_default().to_owned()
}

#[tokio::test]
async fn through_a_public_link_the_link_is_taken_back_and_the_owners_part_is_refused() {
    let stand = Stand::new();
    stand.anna_with_mira();
    let before = state_of(&stand);
    for owner in [false, true] {
        let id = if owner { "captain" } else { "anna" };
        for (method, path, body) in [
            ("PUT", "/app", json!({ "token": TOKEN })),
            ("DELETE", "/app", Value::Null),
            ("DELETE", "/links/anna", Value::Null),
            ("POST", "/repeat", json!({ "language": "en" })),
        ] {
            let (status, e) = call(&stand, method, path, body, who(id, owner, true)).await;
            let refused = (status, &e["error"]);
            assert_eq!(refused, (403, &json!("forbidden")), "{id} {method} {path}");
        }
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
