//! The body of a refused request (NEED §29): `{"error": <text>, "code": <stable machine id>}`.
//!
//! `error` stays the server's text and is the fallback for an older client. `code` is optional (older
//! routes send only `error`) and never changes once released: the web client (`ApiError.code`) shows its
//! own dictionary text for a known code in the interface language. A code is a short `snake_case` id.

use crate::storage::StoreError;
use axum::{
    Json,
    extract::rejection::JsonRejection,
    http::StatusCode,
    response::{IntoResponse, Response},
};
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

/// A refusal of a route whose client has the words: the code stands for the text too.
pub fn coded(status: StatusCode, code: &str) -> Refusal {
    refusal(status, code, code)
}

/// The JSON body of a request, or `bad_request`.
pub fn body<T>(input: Result<Json<T>, JsonRejection>) -> Result<T, Refusal> {
    input
        .map(|Json(value)| value)
        .map_err(|_| coded(StatusCode::BAD_REQUEST, "bad_request"))
}

/// A refusal of a slice's route: its status, the stable `code` and the slice's own words.
#[derive(Debug)]
pub struct ApiErr {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: String,
}

impl IntoResponse for ApiErr {
    fn into_response(self) -> Response {
        refusal(self.status, self.code, &self.message).into_response()
    }
}

impl From<StoreError> for ApiErr {
    fn from(err: StoreError) -> Self {
        Self {
            status: if err.is_quota() {
                StatusCode::INSUFFICIENT_STORAGE
            } else {
                StatusCode::INTERNAL_SERVER_ERROR
            },
            code: "storage_error",
            message: err.to_string(),
        }
    }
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
