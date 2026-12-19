//! What this slice tells the platform: private record, local only except fetching and storing the blob.
use app_platform::facts::{Facts, Methods, Route, Sub};
use axum::http::Method;

pub(super) const FACTS: Facts = Facts {
    private: true,
    access: &[
        Route::new(
            Sub::Exact("/blob"),
            Methods::Only(&[Method::GET, Method::PUT]),
        ),
        Route::new(Sub::Prefix(""), Methods::Any).closed(),
    ],
    ..Facts::NONE
};
