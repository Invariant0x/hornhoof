//! F72 pins: what the formal F72 asks of the mailbox and no other test states through the real routes.

use super::tests::{Harness, binding_a, owner_access};
use super::*;
use axum::http::Method;
use std::sync::atomic::Ordering;

/// The server as it starts again: a new state (no locks, no memory) on the same data folder and clock.
fn restarted(h: &Harness) -> Harness {
    let now = h.now.clone();
    let clock = now.clone();
    let state = InboxState::new(
        Store::new(h.tmp.0.clone(), 64 * 1024 * 1024),
        Arc::new(move || clock.load(Ordering::SeqCst)),
    );
    Harness {
        tmp: super::tests::TempDir(h.tmp.0.clone()),
        app: router_with_state(state),
        now,
    }
}

/// The letter as `/letter/{id}` and as the first page show it.
async fn shown(h: &Harness, id: &str) -> (Value, Value) {
    let (s, letter) = h
        .call(
            Method::GET,
            &format!("/nav/letter/{id}"),
            Some(owner_access()),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{letter}");
    let (s, page) = h
        .call(
            Method::GET,
            "/nav/page?limit=10",
            Some(owner_access()),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{page}");
    let on_page = page["letters"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|l| l["id"] == json!(id))
        .cloned()
        .unwrap_or(Value::Null);
    (letter, on_page)
}

/// F72 (FEATURES 580): a letter from a meeting keeps its source, also after a restart. The body is the one the
/// host sends for a meeting turn (`ui/web/hostInbox.ts`: source "meeting", a command with an override).
#[tokio::test]
async fn a_meeting_letter_keeps_its_source_on_the_letter_and_the_page_and_after_a_restart() {
    let h = Harness::new("pin-meeting");
    let body = json!({
        "id": "meeting_m1",
        "text": "Meeting question",
        "source": "meeting",
        "scope": "meeting:m1",
        "deliveryKind": "command",
        "hasOverride": true,
        "binding": binding_a(),
    });
    let (s, sent) = h
        .call(
            Method::POST,
            "/nav/send",
            Some(owner_access()),
            Some(body.clone()),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{sent}");
    assert_eq!(sent["letter"]["source"], "meeting");
    let id = sent["letter"]["id"].as_str().unwrap_or_default().to_owned();

    let (letter, on_page) = shown(&h, &id).await;
    for seen in [&letter, &on_page] {
        assert_eq!(seen["source"], "meeting", "{seen}");
        assert_eq!(seen["scope"], "meeting:m1", "{seen}");
        assert_eq!(seen["requestId"], "meeting_m1", "{seen}");
    }

    let h = restarted(&h);
    let (letter, on_page) = shown(&h, &id).await;
    for seen in [&letter, &on_page] {
        assert_eq!(seen["source"], "meeting", "{seen}");
        assert_eq!(seen["scope"], "meeting:m1", "{seen}");
        assert_eq!(seen["requestId"], "meeting_m1", "{seen}");
    }
    // Sent again after the restart: the same letter, its source untouched.
    let (s, again) = h
        .call(Method::POST, "/nav/send", Some(owner_access()), Some(body))
        .await;
    assert_eq!(s, StatusCode::OK, "{again}");
    assert_eq!(again["created"], false);
    assert_eq!(again["letter"]["id"], json!(id));
    assert_eq!(again["letter"]["source"], "meeting");
}

/// Sends a plain letter of the owner and gives its letter id.
async fn send(h: &Harness, recipient: &str, request: &str) -> String {
    let (s, v) = h
        .call(
            Method::POST,
            &format!("/{recipient}/send"),
            Some(owner_access()),
            Some(json!({ "id": request, "text": format!("Letter {request}"), "binding": binding_a() })),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    v["letter"]["id"].as_str().unwrap_or_default().to_owned()
}

/// Claims the head batch, which must be exactly `letter`, and gives the claim id.
async fn claim(h: &Harness, recipient: &str, letter: &str) -> String {
    let (s, v) = h
        .call(
            Method::POST,
            &format!("/{recipient}/claim"),
            Some(owner_access()),
            Some(json!({ "binding": binding_a(), "holder": "tab-1" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["batch"]["letters"][0]["id"], json!(letter), "{v}");
    assert_eq!(
        v["batch"]["letters"].as_array().map(Vec::len),
        Some(1),
        "{v}"
    );
    v["batch"]["claimId"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

async fn post(h: &Harness, uri: &str, body: Value) {
    let (s, v) = h
        .call(Method::POST, uri, Some(owner_access()), Some(body))
        .await;
    assert_eq!(s, StatusCode::OK, "{uri}: {v}");
}

/// `(request id, delivery state)` of a mailbox's page, newest first.
async fn states(h: &Harness, recipient: &str, queue: bool) -> Vec<(String, String)> {
    let uri = format!("/{recipient}/page?limit=50&queue={queue}");
    let (s, page) = h.call(Method::GET, &uri, Some(owner_access()), None).await;
    assert_eq!(s, StatusCode::OK, "{page}");
    page["letters"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|l| {
            (
                l["requestId"].as_str().unwrap_or_default().to_owned(),
                l["deliveryState"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(r, s)| ((*r).to_owned(), (*s).to_owned()))
        .collect()
}

/// F72 (FEATURES 579): the card shows only waiting and taken letters. `queue=true` gives Pending and
/// Claimed; a completed letter is hidden there and still shown without it.
#[tokio::test]
async fn the_queue_page_shows_pending_and_claimed_and_hides_completed() {
    let h = Harness::new("pin-queue");

    // nav: one completed, one that failed and waits, one pending behind it.
    let done = send(&h, "nav", "done").await;
    let claim_id = claim(&h, "nav", &done).await;
    post(
        &h,
        "/nav/complete",
        json!({ "claimId": claim_id, "responseText": "Done.", "binding": binding_a() }),
    )
    .await;
    let stuck = send(&h, "nav", "stuck").await;
    let claim_id = claim(&h, "nav", &stuck).await;
    post(
        &h,
        "/nav/fail",
        json!({ "claimId": claim_id, "ambiguous": true }),
    )
    .await;
    send(&h, "nav", "waiting").await;

    // fo: one taken by an agent right now, one pending behind it.
    let taken = send(&h, "fo", "taken").await;
    claim(&h, "fo", &taken).await;
    send(&h, "fo", "next").await;

    assert_eq!(
        states(&h, "nav", false).await,
        pairs(&[
            ("waiting", "pending"),
            ("stuck", "pending"),
            ("done", "completed"),
        ]),
        "without the queue every letter is shown"
    );
    assert_eq!(
        states(&h, "nav", true).await,
        pairs(&[("waiting", "pending"), ("stuck", "pending")]),
        "the queue hides the completed letter"
    );
    assert_eq!(
        states(&h, "fo", true).await,
        pairs(&[("next", "pending"), ("taken", "claimed")]),
        "the queue shows the letter an agent holds"
    );
    assert_eq!(states(&h, "fo", false).await, states(&h, "fo", true).await);
}
