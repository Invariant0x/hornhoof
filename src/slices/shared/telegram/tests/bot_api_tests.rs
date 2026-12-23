//! T13: the live Bot API client against a fake Bot API on 127.0.0.1. Nothing leaves the machine: the address
//! is given only here, through `bot::live_at`; the working code has `api.telegram.org` fixed.

use super::bot::{live_at, live_client};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::post,
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const TOKEN: &str = "123456:AAH-secret-part";

type Seen = Arc<Mutex<Vec<(String, Value)>>>;

async fn fake(
    State(seen): State<Seen>,
    Path((bot, method)): Path<(String, String)>,
    body: Option<Json<Value>>,
) -> Response {
    let body = body.map(|Json(v)| v).unwrap_or(Value::Null);
    seen.lock()
        .unwrap()
        .push((format!("/{bot}/{method}"), body));
    if bot != format!("bot{TOKEN}") {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"ok": false, "error_code": 404, "description": "Not Found"})),
        )
            .into_response();
    }
    match method.as_str() {
        "getMe" => Json(json!({"ok": true, "result": {"id": 123456, "username": "hull_bot"}})).into_response(),
        "sendMessage" => (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({
                "ok": false, "error_code": 429, "description": "Too Many Requests: retry after 7",
                "parameters": {"retry_after": 7}
            })),
        )
            .into_response(),
        "getUpdates" => (
            StatusCode::UNAUTHORIZED,
            Json(json!({"ok": false, "error_code": 401, "description": format!("Unauthorized for bot{TOKEN}")})),
        )
            .into_response(),
        "getChat" => (StatusCode::FOUND, [(header::LOCATION, "/elsewhere")]).into_response(),
        _ => (StatusCode::INTERNAL_SERVER_ERROR, "not json").into_response(),
    }
}

async fn elsewhere(State(seen): State<Seen>) -> &'static str {
    seen.lock()
        .unwrap()
        .push(("/elsewhere".to_owned(), Value::Null));
    "followed"
}

async fn serve() -> (String, Seen) {
    let seen: Seen = Arc::default();
    let app = Router::new()
        .route("/{bot}/{method}", post(fake))
        .route("/elsewhere", post(elsewhere).get(elsewhere))
        .with_state(seen.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = listener.local_addr().unwrap();
    assert!(at.ip().is_loopback());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{at}"), seen)
}

#[tokio::test]
async fn the_live_client_against_a_fake_bot_api_on_loopback() {
    let (base, seen) = serve().await;
    let bot = (live_at(&base))(TOKEN);

    // A call goes to /bot<token>/<method> with its parameters as JSON, and the result comes back.
    let me = bot.call("getMe", json!({})).await.unwrap();
    assert_eq!(me["username"], "hull_bot");
    let sent = bot
        .call("sendMessage", json!({"chat_id": 42, "text": "hi"}))
        .await
        .unwrap_err();
    assert_eq!(
        seen.lock().unwrap()[1],
        (
            "/bot123456:AAH-secret-part/sendMessage".to_owned(),
            json!({"chat_id": 42, "text": "hi"})
        )
    );

    // 429: the wait Telegram asks for is kept, the call is not a permanent refusal.
    assert_eq!(
        (sent.code, sent.retry_after, sent.permanent()),
        (Some(429), Some(7), false)
    );

    // 401: the bot is refused, and the token is cut out of what Telegram said.
    let refused = bot.call("getUpdates", json!({})).await.unwrap_err();
    assert!(refused.bot_refused());
    assert!(
        !refused.description.contains("AAH-secret-part"),
        "{}",
        refused.description
    );

    // A redirect is not followed: the call fails as no answer, and nothing reached the other address.
    let moved = bot
        .call("getChat", json!({"chat_id": 42}))
        .await
        .unwrap_err();
    assert_eq!(moved.code, None);
    assert!(
        !moved.description.contains("AAH-secret-part"),
        "{}",
        moved.description
    );

    // A body that is not the Bot API's JSON is no answer either, never a success.
    let broken = bot.call("getChatMemberCount", json!({})).await.unwrap_err();
    assert_eq!(broken.code, None);

    // A file that does not come says so without the token, which its address holds.
    let missing = bot.download("photos/1.jpg").await.unwrap_err();
    assert!(!missing.description.contains("AAH-secret-part"));
    let gone = (live_at("http://127.0.0.1:1"))(TOKEN);
    let unreached = gone.download("photos/1.jpg").await.unwrap_err();
    assert!(
        !unreached.description.contains("AAH-secret-part"),
        "{}",
        unreached.description
    );

    let seen = seen.lock().unwrap();
    assert!(
        seen.iter().all(|(path, _)| path != "/elsewhere"),
        "{seen:?}"
    );
    assert_eq!(seen.len(), 5, "{seen:?}");
}

/// O-1: the working client reads no proxy from the process environment (`HTTPS_PROXY`, `NO_PROXY`): that would be
/// reading the environment past resources.json. reqwest lists its proxies in `Debug` only when it has any, and the
/// automatic system proxy is always one of them unless the builder says `no_proxy`. No request is made.
#[test]
fn the_live_client_takes_no_proxy_from_the_environment() {
    let client = live_client().expect("the live client builds");
    let shown = format!("{client:?}");
    assert!(!shown.contains("proxies"), "{shown}");
}
