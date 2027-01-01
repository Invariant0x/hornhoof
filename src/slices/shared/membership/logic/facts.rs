//! What this slice tells the platform: the record is private, and the sign-in routes are open to anyone.
use app_platform::facts::{Facts, Methods, Route, Sub, Who};

pub(super) const FACTS: Facts = Facts {
    private: true,
    session_users: Some(super::api::session_users),
    access: &[
        // Never served on the published address, but the only way in before the first sign-in.
        Route::new(Sub::Exact("/local"), Methods::Any)
            .who(Who::PublicLocal)
            .closed(),
        Route::new(Sub::Exact("/setup"), Methods::Any)
            .who(Who::Public)
            .closed(),
        Route::new(Sub::Exact(""), Methods::Any).who(Who::Public),
        Route::new(Sub::Exact("/login"), Methods::Any).who(Who::Public),
        Route::new(Sub::Exact("/redeem"), Methods::Any).who(Who::Public),
        Route::new(Sub::Exact("/logout"), Methods::Any).who(Who::Public),
        Route::new(Sub::Exact("/accept"), Methods::Any).who(Who::Public),
    ],
    ..Facts::NONE
};
