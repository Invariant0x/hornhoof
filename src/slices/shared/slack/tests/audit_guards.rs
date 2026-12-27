//! Guard and reset regression tests from the shared/slack audit.

use super::super::model::{Failed, Inflight, Outgoing};
use super::helpers::inbox_says;
use super::stand::*;
use app_core::relay::LineAuthor;
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[tokio::test]
async fn unknown_text_uses_live_owner_status_not_stale_link_flag() {
    let stand = Stand::new();
    stand.connect_app();
    stand.link("anna", "U1", "D1", true);
    stand.people.add("anna", true, false);
    stand.link("boss", "U2", "D2", false);
    stand.people.add("boss", true, true);
    let _ = stand.engine.change(|s| {
        for (id, channel) in [("a-1", "D1"), ("a-2", "D2")] {
            s.outgoing.push(Outgoing {
                id: id.into(),
                channel: channel.into(),
                text: "secret".into(),
                kind: "answer".into(),
                inflight: Some(Inflight {
                    part: 0,
                    at: START,
                    file: None,
                }),
                ..Default::default()
            });
            s.failed.push(Failed {
                id: id.into(),
                channel: channel.into(),
                code: "delivery_unknown".into(),
                at: START,
            });
        }
    });
    let (_, shown) = call(&stand, "GET", "/", Value::Null, captain()).await;
    let unknown = shown["admin"]["unknown"].as_array().cloned();
    let rows = unknown.unwrap_or_default();
    let text_of = |id: &str| rows.iter().find(|r| r["id"] == id).map(|r| &r["text"]);
    assert_eq!(text_of("a-1"), Some(&Value::Null));
    assert_eq!(text_of("a-2"), Some(&json!("secret")));
}

#[tokio::test]
async fn disconnect_resets_token_revoked_status_to_idle() {
    let stand = Stand::new();
    stand.connect_app();
    stand.engine.set_status("token_revoked");
    let (code, _) = call(&stand, "DELETE", "/app", Value::Null, captain()).await;
    assert_eq!(code, 200);
    let (_, shown) = call(&stand, "GET", "/", Value::Null, captain()).await;
    assert_eq!(shown["status"], "idle");
}

#[tokio::test]
async fn feed_once_skips_blocked_channel_without_polling_or_advancing_cursor() {
    let stand = Stand::new();
    stand.anna_with_mira();
    stand.consent(true);
    stand.people.may_join("anna", "group:ops", Some(true));
    let _ = stand.engine.change(|s| {
        let c = s.channels.entry("C1".into()).or_default();
        c.conversation = Some("group:ops".into());
        c.feed_started = true;
        c.after = Some("g-1".into());
        c.blocked = Some("is_archived".into());
    });
    stand
        .engine
        .admitted("C1", BTreeSet::from(["U1".to_owned()]));
    inbox_says(
        &stand,
        200,
        json!({
            "cursor": "g-2",
            "messages": [feed_line("g-2", "hi", LineAuthor::Agent("mira"))]
        }),
    );
    stand.engine.work_once().await;
    assert!(stand.inbox.sent_to("groups/ops/feed").is_empty());
    assert_eq!(
        state_of(&stand).channels["C1"].after.as_deref(),
        Some("g-1")
    );
}

#[tokio::test]
async fn personal_once_skips_when_the_dm_queue_is_full() {
    let stand = Stand::new();
    stand.anna_with_mira();
    stand.consent(true);
    let _ = stand.engine.change(|s| {
        for n in 0..100 {
            s.outgoing.push(Outgoing {
                id: format!("q-{n}"),
                member_id: Some("anna".into()),
                channel: "D1".into(),
                text: "held".into(),
                kind: "answer".into(),
                next_at: u64::MAX,
                ..Default::default()
            });
        }
    });
    inbox_says(
        &stand,
        200,
        json!([{ "letterId": "L2", "role": "user", "text": "overflow" }]),
    );
    stand.engine.work_once().await;
    assert!(stand.inbox.sent_to("mira/recent").is_empty());
    assert_eq!(state_of(&stand).outgoing.len(), 100);
}
