//! What this slice tells the platform: private record, owner-only API closed to outsiders, the address workers
//! chat through, and the calls a paired installation may make for a machine it approved.
use app_platform::facts::{
    Acting, Facts, Headers, Methods, Pause, PortBody, PortRoute, PortSub, Route, Sub, Who,
};
use axum::http::{Method, StatusCode};
use serde_json::Value;

/// A machine may only select, add, sign out, delete or move a profile: its sign-in and what it spent.
fn profile_action(body: &Value) -> bool {
    matches!(
        body["action"].as_str(),
        Some(
            "select"
                | "add"
                | "delete"
                | "sign-out"
                | "take"
                | "put"
                | "drop"
                | "spent"
                | "add-spent"
        )
    )
}

fn duty_action(body: &Value) -> bool {
    matches!(body["action"].as_str(), Some("screen" | "press"))
}

/// The profile a rates or models question is about travels in a header, not in a body.
fn profile_header(body: &Value) -> Result<Vec<(&'static str, String)>, StatusCode> {
    body["expectedProfile"]
        .as_str()
        .filter(|id| !id.is_empty() && id.len() <= 64)
        .map(|id| vec![("x-hornhoof-profile", id.to_owned())])
        .ok_or(StatusCode::BAD_REQUEST)
}

fn tokens_headers(body: &Value) -> Result<Vec<(&'static str, String)>, StatusCode> {
    let since = body["since"].as_u64().ok_or(StatusCode::BAD_REQUEST)?;
    let mut headers = profile_header(body)?;
    headers.push(("x-hornhoof-since", since.to_string()));
    Ok(headers)
}

const fn call(
    method: Method,
    route: &'static str,
    body: PortBody,
    allow: Option<fn(&Value) -> bool>,
    headers: Option<Headers>,
) -> PortRoute {
    PortRoute {
        method,
        sub: PortSub::Exact(route),
        body,
        acting: Acting::Delegated,
        max_body: 65536,
        max_response: 256 * 1024,
        allow,
        headers,
    }
}

const fn post(route: &'static str) -> PortRoute {
    call(Method::POST, route, PortBody::Json, None, None)
}

/// The turn a machine's installation asks of its own `chat`: larger than the other calls (`api::FLEET_BODY`).
const fn chat_call() -> PortRoute {
    let mut route = post("chat");
    route.max_body = super::api::FLEET_BODY;
    // The reply goes back to the ship whole.
    route.max_response = app_platform::BODY_BYTES;
    route
}

/// What a moved subscription spent is a month of hours (F97): an order may be as large as an answer.
const fn profiles_call() -> PortRoute {
    let mut route = call(
        Method::POST,
        "profiles",
        PortBody::Json,
        Some(profile_action),
        None,
    );
    route.max_body = route.max_response;
    route
}

pub(super) const FACTS: Facts = Facts {
    private: true,
    access: &[
        Route::new(Sub::Exact("/chat"), Methods::Any)
            .who(Who::Owner)
            .closed()
            .pause(Pause::Hold),
        // Everybody signed in sees the figures of every subscription; reading only.
        Route::new(Sub::Exact("/rates"), Methods::Only(&[Method::GET])).who(Who::Member),
        Route::new(Sub::Exact("/tokens"), Methods::Only(&[Method::GET])).who(Who::Member),
        Route::new(Sub::Exact("/models"), Methods::Only(&[Method::GET])).who(Who::Member),
        Route::new(Sub::Prefix(""), Methods::Any)
            .who(Who::Owner)
            .closed(),
    ],
    routes: &[("agent-chat", "/api/shared/providers/chat")],
    ports: &[
        call(Method::GET, "profiles", PortBody::Absent, None, None),
        profiles_call(),
        call(
            Method::GET,
            "rates",
            PortBody::HeadersOnly,
            None,
            Some(profile_header),
        ),
        call(
            Method::GET,
            "tokens",
            PortBody::HeadersOnly,
            None,
            Some(tokens_headers),
        ),
        call(
            Method::GET,
            "models",
            PortBody::HeadersOnly,
            None,
            Some(profile_header),
        ),
        post("login"),
        post("login/check"),
        post("login/code"),
        post("cancel"),
        chat_call(),
        post("session"),
        // F73: the duty engineer of shared/operations looks at a line's screen and presses a key.
        PortRoute {
            method: Method::POST,
            sub: PortSub::Exact("screen"),
            body: PortBody::Json,
            acting: Acting::Caller,
            max_body: 4096,
            max_response: 64 * 1024,
            allow: Some(duty_action),
            headers: None,
        },
    ],
    ..Facts::NONE
};

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_turn_for_a_machine_carries_a_whole_letter_and_reply() {
        let chat = chat_call();
        assert!(chat.max_body >= 2 * app_platform::TEXT_BYTES);
        assert!(chat.max_response >= 2 * app_platform::TEXT_BYTES);
    }

    #[test]
    fn a_machine_may_only_select_add_delete_or_move_a_profile() {
        assert!(profile_action(&json!({ "action": "select" })));
        assert!(profile_action(&json!({ "action": "add" })));
        assert!(profile_action(&json!({ "action": "delete" })));
        assert!(profile_action(&json!({ "action": "sign-out" })));
        assert!(profile_action(&json!({ "action": "take" })));
        assert!(profile_action(&json!({ "action": "put" })));
        assert!(profile_action(&json!({ "action": "drop" })));
        assert!(profile_action(&json!({ "action": "spent" })));
        assert!(profile_action(&json!({ "action": "add-spent" })));
        for action in ["rename", ""] {
            assert!(!profile_action(&json!({ "action": action })), "{action}");
        }
        assert!(!profile_action(&json!({})));
    }

    #[test]
    fn rates_and_models_name_their_profile_in_a_header_and_only_when_it_is_sane() {
        assert_eq!(
            profile_header(&json!({ "expectedProfile": "main" })).unwrap(),
            vec![("x-hornhoof-profile", "main".to_owned())]
        );
        for body in [
            json!({}),
            json!({ "expectedProfile": "" }),
            json!({ "expectedProfile": "x".repeat(65) }),
            json!({ "expectedProfile": 7 }),
        ] {
            assert_eq!(
                profile_header(&body),
                Err(StatusCode::BAD_REQUEST),
                "{body}"
            );
        }
    }
}
