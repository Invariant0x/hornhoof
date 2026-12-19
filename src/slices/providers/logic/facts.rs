//! What this slice tells the platform: private record, owner-only and local-only API, the address workers
//! chat through, and the calls a paired installation may make for a machine it approved.
use app_platform::facts::{
    Acting, Facts, Headers, Methods, Pause, PortBody, PortRoute, PortSub, Route, Sub, Who,
};
use axum::http::{Method, StatusCode};
use serde_json::Value;

/// A machine may only select an approved profile or add its own.
fn profile_action(body: &Value) -> bool {
    matches!(body["action"].as_str(), Some("select" | "add"))
}

/// The profile a rates or models question is about travels in a header, not in a body.
fn profile_header(body: &Value) -> Result<Vec<(&'static str, String)>, StatusCode> {
    body["expectedProfile"]
        .as_str()
        .filter(|id| !id.is_empty() && id.len() <= 64)
        .map(|id| vec![("x-hornhoof-profile", id.to_owned())])
        .ok_or(StatusCode::BAD_REQUEST)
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

pub(super) const FACTS: Facts = Facts {
    private: true,
    access: &[
        Route::new(Sub::Exact("/chat"), Methods::Any)
            .who(Who::Owner)
            .closed()
            .pause(Pause::Hold),
        Route::new(Sub::Prefix(""), Methods::Any)
            .who(Who::Owner)
            .closed(),
    ],
    routes: &[("agent-chat", "/api/workspace/providers/chat")],
    ports: &[
        call(Method::GET, "profiles", PortBody::Absent, None, None),
        call(
            Method::POST,
            "profiles",
            PortBody::Json,
            Some(profile_action),
            None,
        ),
        call(
            Method::GET,
            "rates",
            PortBody::HeadersOnly,
            None,
            Some(profile_header),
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
        post("chat"),
        post("session"),
    ],
    ..Facts::NONE
};

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_machine_may_only_select_or_add_a_profile() {
        assert!(profile_action(&json!({ "action": "select" })));
        assert!(profile_action(&json!({ "action": "add" })));
        for action in ["delete", "rename", "limit", ""] {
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
