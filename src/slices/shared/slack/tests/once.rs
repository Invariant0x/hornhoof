//! R7: one line of a group conversation goes to Slack once, and one line of Slack goes to the company under
//! one id, however often the same portion comes and whatever fails in between.

use super::super::{model::Inflight, web::WebError};
use super::stand::*;
use serde_json::{Value, json};
use std::sync::atomic::Ordering;

/// Channel C1 carries `ops`, the feed has begun, and the company's feed gives the same line each time.
fn a_feed_that_repeats_one_line(stand: &Stand) {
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
        "conversations.members",
        Ok(json!({ "ok": true, "members": ["U0BOT", "U1"] })),
    );
    stand.fake.set(
        "conversations.history#C1",
        Ok(json!({ "ok": true, "messages": [] })),
    );
    stand.fake.set(
        "chat.postMessage",
        Ok(json!({ "ok": true, "ts": "1700000009.000100" })),
    );
    let portion = json!({
        "cursor": "g-0000000002",
        "messages": [feed_line("g-0000000002", "from Mira", app_core::relay::LineAuthor::Agent("mira"))]
    });
    inbox_says(stand, 200, portion);
}

fn lines_posted(stand: &Stand) -> usize {
    let texts = stand.posted();
    texts
        .iter()
        .filter(|p| p["text"] == "Mira: from Mira")
        .count()
}

/// The name stands in the line itself: while the crew cannot be read the line waits instead of going out nameless.
#[tokio::test]
async fn a_line_of_an_agent_waits_while_the_crew_cannot_be_read() {
    let stand = Stand::new();
    a_feed_that_repeats_one_line(&stand);
    stand.people.unread.store(true, Ordering::Relaxed);
    round(&stand).await;
    let texts = stand.posted();
    assert!(texts.iter().all(|p| p["text"] != "from Mira"), "{texts:?}");
    stand.people.unread.store(false, Ordering::Relaxed);
    round(&stand).await;
    assert_eq!(lines_posted(&stand), 1);
}

#[tokio::test]
async fn the_same_portion_of_the_feed_twice_makes_one_post() {
    let stand = Stand::new();
    a_feed_that_repeats_one_line(&stand);
    for _ in 0..3 {
        round(&stand).await;
    }
    assert_eq!(lines_posted(&stand), 1);
}

#[tokio::test]
async fn a_restart_between_the_portions_makes_no_second_post() {
    let stand = Stand::new();
    a_feed_that_repeats_one_line(&stand);
    round(&stand).await;
    let again = stand.restarted();
    again.work_once().await;
    again.work_once().await;
    assert_eq!(lines_posted(&stand), 1);
}

#[tokio::test]
async fn an_error_of_slack_and_then_success_makes_one_post_and_a_repeat_of_the_portion_none() {
    let stand = Stand::new();
    a_feed_that_repeats_one_line(&stand);
    stand
        .fake
        .then("chat.postMessage", Err(WebError::unreachable()));
    round(&stand).await;
    stand.advance(60_000);
    round(&stand).await;
    stand.advance(60_000);
    round(&stand).await;
    let texts = stand.posted();
    let good = texts
        .iter()
        .filter(|p| p["text"] == "Mira: from Mira")
        .count();
    assert_eq!(good, 2, "one that failed and one that went: {texts:?}");
    assert!(state_of(&stand).outgoing.is_empty());
}

// ---------- the way in: the id of the letter is the same each time ----------

fn ids_of_the_letters(stand: &Stand) -> Vec<Value> {
    let sent = stand.inbox.sent_to("mira/send");
    sent.into_iter()
        .filter_map(|(_, _, _, b)| b)
        .map(|b| b["id"].clone())
        .collect()
}

#[tokio::test]
async fn a_save_that_fails_after_the_inbox_took_the_message_gives_the_same_letter_again() {
    let stand = Stand::new();
    stand.anna_with_mira();
    stand.in_thread(&[("1700000001.000100", "hello Mira")]);
    stand.engine.poll_once().await.ok();
    stand
        .memory
        .fail_save
        .store(true, std::sync::atomic::Ordering::Relaxed);
    stand.engine.work_once().await;
    stand
        .memory
        .fail_save
        .store(false, std::sync::atomic::Ordering::Relaxed);
    let again = stand.restarted();
    again.poll_once().await.ok();
    again.work_once().await;
    let ids = ids_of_the_letters(&stand);
    assert!(
        !ids.is_empty() && ids.iter().all(|id| *id == ids[0]),
        "{ids:?}"
    );
}

// ---------- the way out: a part is not posted again when it may be there already ----------

fn sending_stand() -> Stand {
    let stand = Stand::new();
    stand.anna_with_mira();
    stand.consent(true);
    stand.fake.set(
        "chat.postMessage",
        Ok(json!({ "ok": true, "ts": "1700000009.000100" })),
    );
    stand
}

/// What Slack shows in the history of the direct channel after our part was posted.
fn history_with_our_part(id: &str, part: usize) -> Value {
    let mark = json!({ "event_type": "hornhoof_out", "event_payload": { "id": id, "part": part } });
    let line = json!({ "ts": "1700000009.000100", "user": "U0BOT", "text": "x", "metadata": mark });
    json!({ "ok": true, "messages": [line] })
}

fn mark_as_in_flight(stand: &Stand, part: usize) {
    let at = stand.engine.now();
    let _ = stand.engine.change(|s| {
        if let Some(o) = s.outgoing.first_mut() {
            o.inflight = Some(Inflight {
                part,
                at,
                file: None,
            });
        }
    });
}

#[tokio::test]
async fn a_part_carries_its_id_and_number_as_metadata_and_leaves_no_mark_behind() {
    let stand = sending_stand();
    queue_answer(&stand, "a-x", "first");
    stand.engine.work_once().await;
    let posted = stand.posted();
    assert_eq!(posted.len(), 1, "{posted:?}");
    let mark = json!({ "event_type": "hornhoof_out", "event_payload": { "id": "a-x", "part": 0 } });
    assert_eq!(posted[0]["metadata"], mark);
    assert!(state_of(&stand).outgoing.is_empty());
}

#[tokio::test]
async fn a_save_that_fails_right_after_the_post_does_not_post_again_after_a_restart() {
    let stand = sending_stand();
    queue_answer(&stand, "a-x", "first");
    let broken = stand.memory.clone();
    stand.fake.on_call(move |method| {
        if method == "chat.postMessage" {
            broken.fail_save.store(true, Ordering::Relaxed);
        }
    });
    stand.engine.work_once().await;
    stand.memory.fail_save.store(false, Ordering::Relaxed);
    stand.fake.set(
        "conversations.history#D1",
        Ok(history_with_our_part("a-x", 0)),
    );
    let again = stand.restarted();
    again.work_once().await;
    again.work_once().await;
    assert_eq!(stand.posted().len(), 1, "{:?}", stand.posted());
    // The engine that works now is the restarted one, and what it found is on disk: the first engine kept
    // in memory only what it managed to save.
    assert!(
        again.read(|s| s.outgoing.is_empty()).unwrap_or(false),
        "it is marked as sent"
    );
    assert!(
        lock(&stand.memory.state).outgoing.is_empty(),
        "and saved so"
    );
}

#[tokio::test]
async fn a_send_that_was_confirmed_and_saved_is_not_posted_again_after_a_restart() {
    let stand = sending_stand();
    queue_answer(&stand, "a-x", "first");
    stand.engine.work_once().await;
    assert_eq!(stand.posted().len(), 1);
    assert!(
        lock(&stand.memory.state).outgoing.is_empty(),
        "saved as sent"
    );
    let again = stand.restarted();
    again.work_once().await;
    again.work_once().await;
    assert_eq!(stand.posted().len(), 1, "{:?}", stand.posted());
}

#[tokio::test]
async fn a_part_that_is_not_in_the_history_is_posted_once() {
    let stand = sending_stand();
    queue_answer(&stand, "a-x", "first");
    mark_as_in_flight(&stand, 0);
    stand.fake.set(
        "conversations.history#D1",
        Ok(json!({ "ok": true, "messages": [] })),
    );
    stand.engine.work_once().await;
    stand.engine.work_once().await;
    assert_eq!(stand.posted().len(), 1);
    assert!(state_of(&stand).outgoing.is_empty());
}

#[tokio::test]
async fn when_the_history_cannot_be_read_nothing_is_posted_and_the_owner_sees_delivery_unknown() {
    let stand = sending_stand();
    queue_answer(&stand, "a-x", "first");
    mark_as_in_flight(&stand, 0);
    stand
        .fake
        .set("conversations.history#D1", Err(WebError::unreachable()));
    stand.engine.work_once().await;
    stand.advance(120_000);
    stand.engine.work_once().await;
    assert!(stand.posted().is_empty(), "not blindly");
    let held = state_of(&stand);
    assert_eq!(held.outgoing.len(), 1, "the line is kept");
    let unknown = held
        .failed
        .iter()
        .filter(|f| f.code == "delivery_unknown")
        .count();
    assert_eq!(unknown, 1, "shown to the owner once: {:?}", held.failed);
    // Another person's private talk: the owner learns whom and when, not what.
    let (_, shown) = call(&stand, "GET", "/", Value::Null, captain()).await;
    let row = &shown["admin"]["unknown"][0];
    assert_eq!((&row["to"], &row["text"]), (&json!("anna"), &Value::Null));
    assert!(row["at"].is_u64(), "{shown}");
    let (_, own) = call(&stand, "GET", "/", Value::Null, who("anna", false, false)).await;
    assert!(own.get("admin").is_none(), "{own}");
    // In the owner's own direct channel the start of the text is shown.
    let _ = stand.engine.change(|s| {
        if let Some(l) = s.links.get_mut("anna") {
            l.owner = true;
        }
    });
    let (_, shown) = call(&stand, "GET", "/", Value::Null, captain()).await;
    assert_eq!(shown["admin"]["unknown"][0]["text"], "first");
    assert!(stand.posted().is_empty(), "showing it sends nothing");
    // The history says it is not there and Slack then refuses for good: nothing is unknown any more.
    stand.fake.set(
        "conversations.history#D1",
        Ok(json!({ "ok": true, "messages": [] })),
    );
    let refusal = WebError {
        error: Some("channel_not_found".into()),
        retry_after: None,
    };
    stand.fake.set("chat.postMessage", Err(refusal));
    stand.advance(600_000);
    stand.engine.work_once().await;
    assert!(state_of(&stand).outgoing.is_empty());
    let (_, shown) = call(&stand, "GET", "/", Value::Null, captain()).await;
    assert_eq!(shown["admin"]["unknown"], json!([]));
    // Disconnecting forgets it with the rest of the workspace.
    let _ = stand.engine.change(|s| s.forget_workspace());
    assert!(state_of(&stand).failed.is_empty());
}

#[tokio::test]
async fn a_mark_that_cannot_be_saved_means_no_post() {
    let stand = sending_stand();
    queue_answer(&stand, "a-x", "first");
    stand.memory.fail_save.store(true, Ordering::Relaxed);
    stand.engine.work_once().await;
    assert!(stand.posted().is_empty());
}

#[tokio::test]
async fn a_limit_on_the_look_into_the_history_is_waited_out_as_slack_asks() {
    let stand = sending_stand();
    queue_answer(&stand, "a-x", "first");
    mark_as_in_flight(&stand, 0);
    let limit = WebError {
        error: Some("ratelimited".into()),
        retry_after: Some(30),
    };
    stand.fake.set("conversations.history#D1", Err(limit));
    stand.engine.work_once().await;
    stand.advance(29_000);
    stand.engine.work_once().await;
    assert_eq!(stand.fake.count("conversations.history"), 1);
}
