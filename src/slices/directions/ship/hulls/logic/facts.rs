//! What this slice tells the platform: the hull catalogue is readable before sign-in on the local address.
use app_platform::facts::{Facts, Methods, Route, Sub, Who};
use axum::http::Method;

pub(super) const FACTS: Facts = Facts {
    access: &[
        Route::new(Sub::Exact("/catalog"), Methods::Only(&[Method::GET])).who(Who::PublicLocal),
    ],
    ..Facts::NONE
};
