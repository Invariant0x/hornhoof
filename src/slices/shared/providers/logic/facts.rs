//! What this slice tells the platform: private record, owner-only API closed to outsiders, and the calls a paired installation may make for a machine it approved.
use app_platform::facts::{
    Acting, Facts, Headers, Methods, PortBody, PortRoute, PortSub, Route, Sub, Who,
};
use axum::http::{Method, StatusCode};
use serde_json::Value;

/// A machine may only select, add, sign out or delete a profile, and take or put its sign-in (F98).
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
        )
    )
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

/// A carried sign-in has a month of hours it spent with it (F97): an order may be as large as an answer.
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
        // Everybody signed in sees the figures of every subscription; reading only.
        Route::new(Sub::Exact("/rates"), Methods::Only(&[Method::GET])).who(Who::Member),
        Route::new(Sub::Exact("/tokens"), Methods::Only(&[Method::GET])).who(Who::Member),
        Route::new(Sub::Exact("/models"), Methods::Only(&[Method::GET])).who(Who::Member),
        Route::new(Sub::Prefix(""), Methods::Any)
            .who(Who::Owner)
            .closed(),
    ],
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
    ],
    ..Facts::NONE
};

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_machine_may_only_select_add_delete_or_move_a_profile() {
        assert!(profile_action(&json!({ "action": "select" })));
        assert!(profile_action(&json!({ "action": "add" })));
        assert!(profile_action(&json!({ "action": "delete" })));
        assert!(profile_action(&json!({ "action": "sign-out" })));
        assert!(profile_action(&json!({ "action": "take" })));
        assert!(profile_action(&json!({ "action": "put" })));
        for action in ["rename", "spent", ""] {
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
