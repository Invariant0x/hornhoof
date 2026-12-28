//! What this slice tells the platform: attachments are the owner's and closed to outsiders, except that a task's
//! files are read by any member, whoever does the task puts files of their own on it, and a person brings files of
//! their own to a direct talk (the handler asks whose agent it is before it shows another's). A company pause holds a new upload; viewing a file and removing a draft
//! (which frees space) go on.
use app_platform::facts::{Facts, Methods, Pause, Route, Sub, Who};
use axum::http::Method;

pub(super) const FACTS: Facts = Facts {
    private: true,
    access: &[
        Route::new(Sub::Pattern("/*/media"), Methods::Only(&[Method::POST]))
            .who(Who::Member)
            .pause(Pause::Hold),
        Route::new(
            Sub::Pattern("/*/media/take"),
            Methods::Only(&[Method::POST]),
        )
        .who(Who::Owner)
        .closed()
        .pause(Pause::Hold),
        Route::new(
            Sub::Pattern("/*/media/*/keep"),
            Methods::Only(&[Method::POST]),
        )
        .who(Who::Member)
        .pause(Pause::Hold),
        Route::new(
            Sub::Pattern("/*/media/*"),
            Methods::Only(&[Method::GET, Method::HEAD, Method::DELETE]),
        )
        .who(Who::Member),
        Route::new(
            Sub::Pattern("/*/media/*/delivery"),
            Methods::Only(&[Method::GET]),
        )
        .who(Who::Member),
        Route::new(
            Sub::Pattern("/*/media/*/words"),
            Methods::Only(&[Method::GET]),
        )
        .who(Who::Member),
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
