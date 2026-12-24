//! What this slice tells the platform: private record, closed to outsiders except reading the version.
use app_platform::facts::{Facts, Methods, Route, Sub};
use axum::http::Method;

pub(super) const FACTS: Facts = Facts {
    private: true,
    access: &[
        Route::new(Sub::Exact("/version"), Methods::Only(&[Method::GET])),
        Route::new(Sub::Prefix(""), Methods::Any).closed(),
    ],
    ..Facts::NONE
};
