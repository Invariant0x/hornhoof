//! What this slice tells the platform: private record, owner-only and local-only API, and the one call
//! other slices make to deliver a message to a crew member's mailbox.
use app_platform::facts::{Acting, Facts, Methods, PortBody, PortRoute, PortSub, Route, Sub, Who};
use axum::http::Method;

fn recipient(token: &str) -> bool {
    !token.is_empty()
        && token.len() <= 64
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub(super) const FACTS: Facts = Facts {
    private: true,
    access: &[Route::new(Sub::Prefix(""), Methods::Any)
        .who(Who::Owner)
        .closed()],
    ports: &[PortRoute {
        method: Method::POST,
        sub: PortSub::Token {
            tail: "/send",
            valid: recipient,
        },
        body: PortBody::Json,
        acting: Acting::Caller,
        max_body: 64 * 1024,
        max_response: 256 * 1024,
        allow: None,
        headers: None,
    }],
    ..Facts::NONE
};
