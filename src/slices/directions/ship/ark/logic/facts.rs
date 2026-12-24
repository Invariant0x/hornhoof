//! What this slice tells the platform: which calls to its API the ship slices that depend on it may make.
use app_platform::facts::{Acting, Facts, PortBody, PortRoute, PortSub};
use axum::http::Method;

fn command(token: &str) -> bool {
    !token.is_empty()
        && token.len() <= 48
        && token
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

pub(super) const FACTS: Facts = Facts {
    ports: &[
        PortRoute {
            method: Method::GET,
            sub: PortSub::Exact(""),
            body: PortBody::Absent,
            acting: Acting::Caller,
            max_body: 0,
            max_response: 512 * 1024,
            allow: None,
            headers: None,
        },
        PortRoute {
            method: Method::POST,
            sub: PortSub::Token {
                tail: "",
                valid: command,
            },
            body: PortBody::Json,
            acting: Acting::Caller,
            max_body: 64 * 1024,
            max_response: 512 * 1024,
            allow: None,
            headers: None,
        },
    ],
    ..Facts::NONE
};
