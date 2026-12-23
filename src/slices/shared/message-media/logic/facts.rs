//! What this slice tells the platform: attachments are the owner's and local only, except that a task's
//! files are read by any member. A company pause holds a new upload; viewing a file and removing a draft
//! (which frees space) go on.
use app_platform::facts::{Facts, Methods, Pause, Route, Sub, Who};
use axum::http::Method;

pub(super) const FACTS: Facts = Facts {
    private: true,
    access: &[
        Route::new(Sub::Pattern("/*/media"), Methods::Only(&[Method::POST]))
            .who(Who::Owner)
            .closed()
            .pause(Pause::Hold),
        Route::new(
            Sub::Pattern("/*/media/take"),
            Methods::Only(&[Method::POST]),
        )
        .who(Who::Owner)
        .closed()
        .pause(Pause::Hold),
        Route::new(Sub::Pattern("/*/media/pin"), Methods::Only(&[Method::POST]))
            .who(Who::Owner)
            .closed()
            .pause(Pause::Hold),
        Route::new(
            Sub::Pattern("/*/media/*/keep"),
            Methods::Only(&[Method::POST]),
        )
        .who(Who::Owner)
        .closed()
        .pause(Pause::Hold),
        // A task's files, by the address as the browser writes it; the handler checks the rest.
        Route::new(
            Sub::Prefix("/meeting%3Atask%2F"),
            Methods::Only(&[Method::GET]),
        )
        .who(Who::Member),
        Route::new(Sub::Prefix(""), Methods::Any)
            .who(Who::Owner)
            .closed(),
    ],
    ..Facts::NONE
};
