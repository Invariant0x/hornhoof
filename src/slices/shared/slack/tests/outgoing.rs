//! S8 and S9: an answer goes back exactly once, in pieces when long, and nothing leaves for Slack without
//! the owner's decisions.

use super::super::web::WebError;
use super::stand::*;
use serde_json::json;
use std::sync::atomic::Ordering;

// ---------- S8: the answer goes out once ----------

#[tokio::test]
async fn an_answer_goes_to_the_same_thread_exactly_once_and_a_limit_is_waited_out() {
    let stand = Stand::new();
    stand.anna_with_mira();
    stand.consent(true);
    stand.in_thread(&[("1700000001.000100", "hello Mira")]);
    round(&stand).await;
    stand
        .inbox
        .otherwise
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .replace((
            200,
            json!({ "deliveryState": "completed", "responseText": "Done." }),
        ));
    stand.fake.then(
        "chat.postMessage",
        Err(WebError {
            error: Some("ratelimited".into()),
            retry_after: Some(7),
        }),
    );
    stand.fake.set(
        "chat.postMessage",
        Ok(json!({ "ok": true, "ts": "1700000009.000100" })),
    );
    stand.engine.work_once().await;
    assert_eq!(stand.posted().len(), 1, "tried once, Slack said wait");
    stand.advance(3_000);
    stand.engine.work_once().await;
    assert_eq!(stand.posted().len(), 1, "not before Retry-After");
    stand.advance(5_000);
    stand.engine.work_once().await;
    stand.engine.work_once().await;
    let posted = stand.posted();
    assert_eq!(
        posted.len(),
        2,
        "one refused, one sent, never a third: {posted:?}"
    );
    assert_eq!(
        (
            posted[1]["channel"].as_str(),
            posted[1]["thread_ts"].as_str(),
            posted[1]["text"].as_str()
        ),
        (Some("D1"), Some(ROOT), Some("Done."))
    );
    assert!(
        stand
            .engine
            .read(|s| s.outgoing.is_empty() && s.awaiting.is_empty())
            .unwrap_or(false)
    );
}

#[tokio::test]
async fn a_long_answer_goes_in_pieces_and_a_retry_goes_on_where_it_stopped() {
    let stand = Stand::new();
    stand.anna_with_mira();
    stand.consent(true);
    let text = format!("{}\n{}", "a".repeat(3000), "b".repeat(3000));
    let _ = stand.engine.change(|s| {
        s.outgoing.push(super::super::model::Outgoing {
            id: "a-x".into(),
            member_id: Some("anna".into()),
            channel: "D1".into(),
            thread_ts: Some(ROOT.into()),
            text,
            conversation: "direct:mira".into(),
            kind: "answer".into(),
            sent_parts: 0,
            attempts: 0,
            next_at: 0,
            inflight: None,
        });
    });
    stand.fake.then(
        "chat.postMessage",
        Ok(json!({ "ok": true, "ts": "1700000009.000100" })),
    );
    stand
        .fake
        .then("chat.postMessage", Err(WebError::unreachable()));
    stand.fake.set(
        "chat.postMessage",
        Ok(json!({ "ok": true, "ts": "1700000009.000200" })),
    );
    // No answer from Slack leaves the outcome open: before the second piece goes again, the thread is read,
    // and it does not have it.
    stand.fake.set(
        "conversations.replies#D1",
        Ok(json!({ "ok": true, "messages": [] })),
    );
    stand.engine.work_once().await;
    assert_eq!(
        stand.posted().len(),
        2,
        "first piece went, the second failed"
    );
    stand.advance(3_000);
    stand.engine.work_once().await;
    let posted = stand.posted();
    assert_eq!(posted.len(), 3, "only the second piece is sent again");
    assert_ne!(posted[0]["text"], posted[2]["text"]);
    assert!(
        stand.fake.count("conversations.replies") >= 1,
        "the thread is read before the piece goes again"
    );
}

/// A long answer for Anna in her thread of Mira, with the owner's decision to send.
fn long_answer_for_anna(stand: &Stand) {
    stand.anna_with_mira();
    stand.consent(true);
    let text = format!("{}\n{}", "a".repeat(3000), "b".repeat(3000));
    let _ = stand.engine.change(|s| {
        s.outgoing.push(super::super::model::Outgoing {
            id: "a-x".into(),
            member_id: Some("anna".into()),
            channel: "D1".into(),
            thread_ts: Some(ROOT.into()),
            text,
            conversation: "direct:mira".into(),
            kind: "answer".into(),
            sent_parts: 0,
            attempts: 0,
            next_at: 0,
            inflight: None,
        });
    });
}

#[tokio::test]
async fn a_piece_slack_refused_outright_is_sent_again_without_looking_it_up() {
    let stand = Stand::new();
    long_answer_for_anna(&stand);
    stand.fake.then(
        "chat.postMessage",
        Ok(json!({ "ok": true, "ts": "1700000009.000100" })),
    );
    stand.fake.then(
        "chat.postMessage",
        Err(WebError {
            error: Some("ratelimited".into()),
            retry_after: Some(2),
        }),
    );
    stand.fake.set(
        "chat.postMessage",
        Ok(json!({ "ok": true, "ts": "1700000009.000200" })),
    );
    stand.engine.work_once().await;
    assert_eq!(
        stand.posted().len(),
        2,
        "first piece went, Slack refused the second"
    );
    stand.advance(3_000);
    stand.engine.work_once().await;
    assert_eq!(stand.posted().len(), 3, "the refused piece goes once more");
    assert_eq!(
        stand.fake.count("conversations.replies"),
        0,
        "a refusal is known: nothing to look up"
    );
}

#[tokio::test]
async fn a_person_turned_away_between_two_pieces_gets_no_more() {
    let stand = Stand::new();
    long_answer_for_anna(&stand);
    stand.fake.set(
        "chat.postMessage",
        Ok(json!({ "ok": true, "ts": "1700000009.000100" })),
    );
    let people = stand.people.clone();
    stand.fake.on_call(move |method| {
        if method == "chat.postMessage" {
            people.add("anna", false, false);
        }
    });
    stand.engine.work_once().await;
    stand.engine.work_once().await;
    assert_eq!(
        stand.posted().len(),
        1,
        "the right is asked again before the second piece"
    );
    assert!(
        stand
            .engine
            .read(|s| s.outgoing.is_empty())
            .unwrap_or(false),
        "the rest is dropped unsent"
    );
}

#[tokio::test]
async fn a_pause_between_two_pieces_holds_the_rest_and_it_goes_after_the_pause() {
    let stand = Stand::new();
    long_answer_for_anna(&stand);
    stand.fake.set(
        "chat.postMessage",
        Ok(json!({ "ok": true, "ts": "1700000009.000100" })),
    );
    let paused = stand.paused.clone();
    stand.fake.on_call(move |method| {
        if method == "chat.postMessage" {
            paused.store(true, Ordering::Relaxed);
        }
    });
    stand.engine.work_once().await;
    assert_eq!(stand.posted().len(), 1, "no piece goes during a pause");
    assert_eq!(state_of(&stand).outgoing[0].sent_parts, 1);
    stand.fake.on_call(|_| {});
    stand.paused.store(false, Ordering::Relaxed);
    stand.engine.work_once().await;
    let posted = stand.posted();
    assert_eq!(posted.len(), 2, "only the rest goes: {posted:?}");
    assert_ne!(posted[0]["text"], posted[1]["text"]);
    assert!(state_of(&stand).outgoing.is_empty());
}

// ---------- S9: the owner's decisions ----------

#[tokio::test]
async fn nothing_leaves_for_slack_without_the_owners_decision() {
    let stand = Stand::new();
    stand.anna_with_mira();
    stand.in_thread(&[("1700000001.000100", "hello Mira")]);
    stand.fake.set(
        "chat.postMessage",
        Ok(json!({ "ok": true, "ts": "1700000009.000100" })),
    );
    round(&stand).await;
    inbox_says(
        &stand,
        200,
        json!({ "deliveryState": "completed", "responseText": "Done." }),
    );
    stand.engine.work_once().await;
    assert_eq!(
        stand.engine.read(|s| s.outgoing.len()).unwrap_or(0),
        1,
        "the answer waits in the queue"
    );
    assert!(stand.posted().is_empty());
    // The owner's press is the consent: the answer goes.
    stand.consent(true);
    stand.engine.work_once().await;
    assert_eq!(stand.posted().len(), 1);
}

// ---------- the right of the person is asked again right before the send ----------

/// An answer for Anna already in the queue, with the owner's decision to send.
fn answer_waiting_for_anna(stand: &Stand) {
    stand.anna_with_mira();
    stand.consent(true);
    stand.fake.set(
        "chat.postMessage",
        Ok(json!({ "ok": true, "ts": "1700000009.000100" })),
    );
    queue_answer(stand, "a-right", "Done.");
}

fn queued(stand: &Stand) -> usize {
    stand
        .engine
        .read(|s| s.outgoing.len())
        .unwrap_or(usize::MAX)
}

#[tokio::test]
async fn an_answer_goes_out_while_membership_still_lets_the_person_in() {
    let stand = Stand::new();
    answer_waiting_for_anna(&stand);
    stand.engine.work_once().await;
    assert_eq!(stand.posted().len(), 1);
    assert_eq!(queued(&stand), 0);
}

#[tokio::test]
async fn a_person_membership_turned_away_after_the_answer_was_queued_gets_nothing() {
    let stand = Stand::new();
    answer_waiting_for_anna(&stand);
    stand.people.add("anna", false, false);
    stand.engine.work_once().await;
    assert!(
        stand.posted().is_empty(),
        "no post to a person who is not let in"
    );
    assert_eq!(queued(&stand), 0, "the refused answer leaves the queue");
}

#[tokio::test]
async fn an_answer_whose_person_was_unlinked_meanwhile_is_dropped_unsent() {
    let stand = Stand::new();
    answer_waiting_for_anna(&stand);
    let _ = stand.engine.change(|s| {
        s.links.remove("anna");
    });
    stand.engine.work_once().await;
    assert!(stand.posted().is_empty());
    assert_eq!(queued(&stand), 0);
}

#[tokio::test]
async fn when_membership_gives_no_answer_the_answer_waits_and_is_not_sent() {
    let stand = Stand::new();
    answer_waiting_for_anna(&stand);
    lock(&stand.people.persons).remove("anna");
    stand.engine.work_once().await;
    assert!(
        stand.posted().is_empty(),
        "an unknown answer is never a yes"
    );
    assert_eq!(queued(&stand), 1, "the answer waits for membership");
    stand.people.add("anna", true, false);
    stand.engine.work_once().await;
    assert_eq!(
        stand.posted().len(),
        1,
        "and goes once membership lets her in"
    );
}

#[tokio::test]
async fn what_slack_would_read_as_markup_goes_out_as_text() {
    let stand = Stand::new();
    stand.anna_with_mira();
    stand.consent(true);
    stand.fake.set(
        "chat.postMessage",
        Ok(json!({ "ok": true, "ts": "1700000009.000100" })),
    );
    queue_answer(&stand, "a-x", "<!channel> a < b && c > d");
    stand.engine.work_once().await;
    assert_eq!(
        stand.posted()[0]["text"],
        "&lt;!channel&gt; a &lt; b &amp;&amp; c &gt; d"
    );
}
