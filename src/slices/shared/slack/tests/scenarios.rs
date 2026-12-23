//! S5 and S7: a message from Slack becomes one letter or group line exactly once, and only when the
//! company allows it; a question the company cannot answer keeps the message waiting.

use super::super::{engine::Verdict, queue::request_id};
use super::stand::*;
use serde_json::{Value, json};
use std::sync::atomic::Ordering;

// ---------- S5: exactly once ----------

#[tokio::test]
async fn a_message_in_the_thread_of_an_agent_is_one_letter_from_the_person() {
    let stand = Stand::new();
    stand.anna_with_mira();
    stand.in_thread(&[("1700000001.000100", "hello Mira")]);
    round(&stand).await;
    let sent = stand.inbox.recorded();
    assert_eq!(stand.inbox.sends(), 1, "{sent:?}");
    let (who_, owner, sub, body) = &sent[0];
    assert_eq!(
        (who_.as_str(), owner.as_str(), sub.as_str()),
        ("anna", "shared/inbox", "mira/send")
    );
    let body = body.clone().unwrap_or(Value::Null);
    assert_eq!(body["id"], request_id("T1", "D1", "1700000001.000100"));
    assert!(
        body["id"]
            .as_str()
            .is_some_and(|id| id.starts_with("slack-") && id.len() == 6 + 32)
    );
    assert_eq!(body["source"], "slack");
    assert_eq!(body["scope"], "direct:anna");
    assert_eq!(body["text"], "hello Mira");
    assert_eq!(
        body["sender"],
        json!({ "kind": "person", "id": "anna", "name": "anna" })
    );
    assert_eq!(stand.fake.unexpected(), 0);
}

#[tokio::test]
async fn a_repeat_of_the_same_event_and_a_restart_deliver_nothing_new() {
    let stand = Stand::new();
    stand.anna_with_mira();
    stand.in_thread(&[("1700000001.000100", "hello Mira")]);
    round(&stand).await;
    round(&stand).await;
    assert_eq!(stand.inbox.sends(), 1, "the same ts again");
    let again = stand.restarted();
    again.poll_once().await.ok();
    again.work_once().await;
    assert_eq!(
        stand.inbox.sends(),
        1,
        "after a restart, Slack still shows the same line"
    );
    // The cursor was kept, so Slack is asked only for what is newer.
    let asked: Vec<Value> = stand
        .fake
        .calls()
        .into_iter()
        .filter(|(m, _)| m == "conversations.replies")
        .map(|(_, p)| p)
        .collect();
    assert_eq!(
        asked.last().map(|p| p["oldest"].clone()),
        Some(json!("1700000001.000100"))
    );
}

#[tokio::test]
async fn a_message_not_taken_yet_waits_for_the_pause_and_for_an_inbox_that_answers() {
    let stand = Stand::new();
    stand.anna_with_mira();
    stand.in_thread(&[("1700000001.000100", "hello Mira")]);
    stand.paused.store(true, Ordering::Relaxed);
    round(&stand).await;
    assert_eq!(stand.inbox.sends(), 0, "paused");
    stand.paused.store(false, Ordering::Relaxed);
    // The inbox first fails, then takes it: one letter with one id.
    stand
        .inbox
        .answers
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push_back(Ok((503, json!({}))));
    stand.engine.work_once().await;
    assert_eq!(stand.inbox.sends(), 1);
    stand.engine.work_once().await;
    assert_eq!(stand.inbox.sends(), 1, "waits for its backoff");
    stand.advance(3_000);
    stand.engine.work_once().await;
    let ids: Vec<Value> = stand
        .inbox
        .recorded()
        .into_iter()
        .filter_map(|(_, _, _, b)| b)
        .map(|b| b["id"].clone())
        .collect();
    assert_eq!(ids.len(), 2);
    assert_eq!(ids[0], ids[1], "the retry is the same letter");
    stand.advance(60_000);
    stand.engine.work_once().await;
    assert_eq!(stand.inbox.sends(), 2, "delivered, nothing more");
}

#[tokio::test]
async fn a_line_that_is_not_in_a_thread_goes_to_the_agent_the_server_names() {
    let stand = Stand::new();
    stand.anna_with_mira();
    stand.fake.set(
        "conversations.history#D1",
        Ok(json!({ "ok": true, "messages": [{ "ts": "1700000002.000100", "user": "U1", "text": "anyone?" }] })),
    );
    stand.in_thread(&[]);
    round(&stand).await;
    let sent = stand.inbox.sent_to("mira/send");
    assert_eq!(sent.len(), 1, "{:?}", stand.inbox.recorded());
}

// ---------- S7: rights ----------

#[tokio::test]
async fn nobody_reaches_an_agent_or_a_department_the_company_does_not_allow() {
    let stand = Stand::new();
    stand.anna_with_mira();
    stand.consent(true);
    stand
        .people
        .may_reach("anna", "mira", Verdict::Denied("no_department".into()));
    stand.in_thread(&[("1700000001.000100", "hello Mira")]);
    stand.fake.set(
        "chat.postMessage",
        Ok(json!({ "ok": true, "ts": "1700000009.000100" })),
    );
    round(&stand).await;
    assert_eq!(stand.inbox.sends(), 0);
    let posted = stand.posted();
    assert_eq!(posted.len(), 1, "{posted:?}");
    assert!(
        posted[0]["text"]
            .as_str()
            .is_some_and(|t| t == "You may not write to this agent.")
    );
    // The inbox's own refusal is told to the person too.
    stand.people.may_reach("anna", "mira", Verdict::Allowed);
    stand.in_thread(&[("1700000005.000100", "again")]);
    stand
        .inbox
        .otherwise
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .replace((403, json!({})));
    stand.advance(11 * 60 * 1000);
    round(&stand).await;
    round(&stand).await;
    let last = stand.posted().pop().unwrap_or(Value::Null);
    assert!(
        last["text"]
            .as_str()
            .is_some_and(|t| t == "The message was not delivered. Open the app."),
        "{last}"
    );
}

#[tokio::test]
async fn when_the_company_cannot_answer_a_message_waits_and_is_neither_lost_nor_delivered() {
    let stand = Stand::new();
    stand.anna_with_mira();
    stand.in_thread(&[("1700000001.000100", "hello Mira")]);
    // Membership does not know the question yet: not a yes, not a no.
    stand.people.may_reach("anna", "mira", Verdict::Unavailable);
    round(&stand).await;
    assert_eq!(stand.inbox.sends(), 0);
    assert_eq!(
        stand.engine.read(|s| s.incoming.len()).unwrap_or(0),
        1,
        "still waiting"
    );
    stand.people.may_reach("anna", "mira", Verdict::Allowed);
    stand.advance(120_000);
    stand.engine.work_once().await;
    assert_eq!(stand.inbox.sends(), 1);
    assert_eq!(stand.engine.read(|s| s.incoming.len()).unwrap_or(1), 0);
}

#[tokio::test]
async fn a_letter_waits_while_the_crew_cannot_be_read() {
    let stand = Stand::new();
    stand.anna_with_mira();
    stand.in_thread(&[("1700000001.000100", "hello Mira")]);
    stand.people.unread.store(true, Ordering::Relaxed);
    round(&stand).await;
    assert_eq!(stand.inbox.sends(), 0);
    assert_eq!(state_of(&stand).incoming.len(), 1);
    assert!(state_of(&stand).outgoing.is_empty(), "no refusal");
    stand.people.unread.store(false, Ordering::Relaxed);
    stand.advance(120_000);
    stand.engine.work_once().await;
    assert_eq!(stand.inbox.sends(), 1);
    assert!(state_of(&stand).incoming.is_empty());
}

#[tokio::test]
async fn a_letter_carries_the_characters_the_person_typed_not_the_entities_of_slack() {
    let stand = Stand::new();
    stand.anna_with_mira();
    stand.in_thread(&[(
        "1700000001.000100",
        "if a &lt; b &amp;&amp; c &gt; d, write &amp;lt;",
    )]);
    round(&stand).await;
    let sent = stand.inbox.sent_to("mira/send");
    let body = sent[0].3.clone().unwrap_or(Value::Null);
    assert_eq!(body["text"], "if a < b && c > d, write &lt;");
}

#[tokio::test]
async fn a_reply_also_sent_to_the_channel_is_a_letter_like_any_other() {
    let stand = Stand::new();
    stand.anna_with_mira();
    stand.fake.set(
        "conversations.history#D1",
        Ok(json!({ "ok": true, "messages": [{
            "ts": "1700000001.000100", "user": "U1", "text": "hello Mira",
            "thread_ts": ROOT, "subtype": "thread_broadcast",
        }] })),
    );
    round(&stand).await;
    assert_eq!(stand.inbox.sent_to("mira/send").len(), 1);
}

#[tokio::test]
async fn a_link_follows_the_direct_channel_of_another_app_and_the_answer_is_still_waited_for() {
    let stand = Stand::new();
    stand.anna_with_mira();
    // `D0` was the direct channel with the app connected before.
    let _ = stand.engine.change(|s| {
        if let Some(link) = s.links.get_mut("anna") {
            link.dm = "D0".into();
        }
    });
    stand.fake.set(
        "conversations.history#D1",
        Ok(json!({ "ok": true, "messages": [{ "ts": "1700000001.000100", "user": "U1", "text": "hello" }] })),
    );
    round(&stand).await;
    let held = state_of(&stand);
    assert_eq!(held.links["anna"].dm, "D1");
    assert!(
        held.links["anna"].threads.is_empty(),
        "the old roots are gone"
    );
    assert_eq!(held.awaiting.len(), 1, "the answer has somewhere to go");
}
