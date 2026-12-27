//! F46, the captain's live check: `GET /models` and `GET /rates` at the same time once gave 409 on `/models`.
//! Two reads of a pinned profile never refuse each other; a sign-in or a profile change under way still gets
//! 409 with a machine code, and the next read after it gets 200. No profile and no CLI exist here: each read
//! answers "unavailable" with 200 once it may look its profile up.
use super::*;
use axum::{body::to_bytes, http::HeaderValue};

fn pinned() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert("x-hornhoof-profile", HeaderValue::from_static("p1"));
    headers
}

async fn answer(response: Response) -> (StatusCode, Value) {
    let status = response.status();
    let bytes = to_bytes(response.into_body(), MAX_BODY).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn models(state: &Shared) -> (StatusCode, Value) {
    answer(models_read(State(state.clone()), pinned()).await).await
}

async fn rates(state: &Shared) -> (StatusCode, Value) {
    answer(rates_read(State(state.clone()), RawQuery(None), pinned()).await).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_reads_of_a_pinned_profile_never_refuse_each_other() {
    let state: Shared = Arc::new(Bridge::default());
    // Another read is at its profile lookup, holding what a read holds: both reads still answer.
    let other = read_state(&state).expect("a read");
    assert_eq!(
        models(&state).await.0,
        StatusCode::OK,
        "/models beside a read"
    );
    assert_eq!(
        rates(&state).await.0,
        StatusCode::OK,
        "/rates beside a read"
    );
    drop(other);
    // And both at once, again and again, as the card asks them.
    for _ in 0..50 {
        let (a, b) = tokio::join!(
            tokio::spawn({
                let state = state.clone();
                async move { models(&state).await.0 }
            }),
            tokio::spawn({
                let state = state.clone();
                async move { rates(&state).await.0 }
            }),
        );
        assert_eq!((a.unwrap(), b.unwrap()), (StatusCode::OK, StatusCode::OK));
    }
}

#[tokio::test]
async fn a_change_under_way_is_busy_with_a_code_and_the_next_read_gets_its_answer() {
    let state: Shared = Arc::new(Bridge::default());
    let change = change_state(&state).expect("a sign-in under way");
    for (name, (status, body)) in [
        ("/models", models(&state).await),
        ("/rates", rates(&state).await),
    ] {
        assert_eq!(status, StatusCode::CONFLICT, "{name}");
        assert_eq!(body["code"], BUSY_CODE, "{name}: {body}");
    }
    drop(change);
    assert_eq!(models(&state).await.0, StatusCode::OK);
    assert_eq!(rates(&state).await.0, StatusCode::OK);
    // A read holds nothing once it answered: a sign-in goes right after it.
    assert!(
        change_state(&state).is_some(),
        "a read left the state taken"
    );
}

#[test]
fn only_a_page_with_nobody_at_the_figures_reads_behind() {
    assert!(!looked(Some("behind")));
    assert!(looked(None));
}
