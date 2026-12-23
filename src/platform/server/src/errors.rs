//! The body of a refused request (NEED §29): `{"error": <text>, "code": <stable machine id>}`.
//!
//! `error` stays the server's text and is the fallback for an older client. `code` is optional (older
//! routes send only `error`) and never changes once released: the web client (`ApiError.code`) shows its
//! own dictionary text for a known code in the interface language. A code is a short `snake_case` id.

use axum::{Json, http::StatusCode};
use serde_json::{Value, json};

/// A refusal as a route returns it.
pub type Refusal = (StatusCode, Json<Value>);

/// A refusal with a machine `code` next to the fallback text.
pub(crate) fn refusal(status: StatusCode, code: &str, message: &str) -> Refusal {
    debug_assert!(
        app_core::protocol::valid_refusal_code(code),
        "refusal code must be snake_case: {code:?}"
    );
    (status, Json(json!({ "error": message, "code": code })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_carries_the_code_and_keeps_the_text_as_the_fallback() {
        let (status, Json(body)) = refusal(
            StatusCode::CONFLICT,
            "revision_conflict",
            "Данные обновлены",
        );
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(
            body,
            json!({ "error": "Данные обновлены", "code": "revision_conflict" })
        );
    }
}
