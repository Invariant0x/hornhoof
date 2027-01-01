//! What this slice tells the platform: private record, owner-only API closed to outsiders, except the signed
//! machine-to-machine door, a person's move of their own sign-in and the providers of their own computer (by any way in), the fleet (any signed-in person, by any way in).
use app_platform::facts::{Facts, Methods, Route, Sub, Who};
use axum::http::Method;

pub(super) const FACTS: Facts = Facts {
    private: true,
    access: &[
        Route::new(Sub::Exact("/inbound"), Methods::Any).who(Who::Machine),
        // A person signs in on their own computer and everybody reads the figures, by any way in; which computer
        // is whose is asked by the proxy itself (`reach`).
        Route::new(Sub::Pattern("/*/providers/*"), Methods::Any).who(Who::Member),
        Route::new(Sub::Pattern("/*/providers/login/*"), Methods::Any).who(Who::Member),
        Route::new(Sub::Exact(""), Methods::Only(&[Method::GET])).who(Who::Member),
        Route::new(Sub::Prefix("/fleet/"), Methods::Any).who(Who::Member),
        // F98: a person moves their own subscription from a phone and through the published address too.
        Route::new(Sub::Exact("/sign-in"), Methods::Only(&[Method::POST])).who(Who::Member),
        Route::new(Sub::Prefix(""), Methods::Any)
            .who(Who::Owner)
            .closed(),
    ],
    owner_command: Some(super::api::OWNER_COMMAND),
    ..Facts::NONE
};
