//! Tests for F72: a long queue and batch_id grouping.

use super::off_tab_tests::{TestFixture, binding_b};
use super::tests::{binding_a, owner_access};
use super::*;
use axum::http::Method;

async fn post_json(fx: &TestFixture, uri: &str, body: Value) -> (StatusCode, Value) {
    fx.call(Method::POST, uri, Some(owner_access()), Some(body))
        .await
}

async fn post_complete(fx: &TestFixture, agent: &str, claim_id: &Value, text: &str) {
    let body = json!({ "claimId": claim_id, "responseText": text, "binding": binding_a() });
    assert_eq!(
        post_json(fx, &format!("/{agent}/complete"), body).await.0,
        StatusCode::OK
    );
}

#[tokio::test]
async fn oldest_pending_letter_is_reachable_when_queue_exceeds_page_limit() {
    let fx = TestFixture::new("head-pending");
    let first = fx.send_plain("fo", "p-0", "Head", binding_b()).await;
    for i in 1..=22 {
        fx.send_plain("fo", &format!("p-{i}"), "Tail", binding_a())
            .await;
    }
    let page = fx.page("fo", "?limit=20&queue=true").await;
    assert_eq!(
        (page["more"].as_bool(), page["pendingCount"].as_u64()),
        (Some(true), Some(23))
    );
    let before = page["letters"][19]["id"].as_str().unwrap();
    let older = fx
        .page("fo", &format!("?limit=20&queue=true&before={before}"))
        .await;
    let head = older["letters"].as_array().unwrap().last().unwrap();
    assert_eq!(
        (head["id"].as_str(), head["deliveryState"].as_str()),
        (Some(first.as_str()), Some("pending"))
    );
    assert_eq!(head["binding"], binding_b());
}

#[tokio::test]
async fn batch_id_keeps_identical_replies_at_same_timestamp_separate() {
    let fx = TestFixture::new("batch-id");
    for (id, text) in [("b1", "One"), ("b2", "Two")] {
        fx.send_plain("fo", id, text, binding_a()).await;
        let (_, c) = fx.claim("fo", binding_a(), "tab").await;
        post_complete(&fx, "fo", &c["batch"]["claimId"], "SAME").await;
    }
    let conv = fx.page("fo", "").await["conversation"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(conv.len(), 4, "distinct batches must not merge: {conv:?}");
    assert_eq!(
        (conv[1]["role"].as_str(), conv[3]["role"].as_str()),
        (Some("assistant"), Some("assistant"))
    );
}
