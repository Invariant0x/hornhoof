//! Access facts for shared/project-tools (F88): every member sees the bridge display; the rest is read at the local
//! address and changed by the captain. Turning a module off goes on during a pause.
use app_platform::facts::{Facts, Methods, Pause, Route, Sub, Who};

pub(super) const FACTS: Facts = Facts {
    access: &[
        Route::new(
            Sub::Exact("/display"),
            Methods::Only(&[axum::http::Method::GET]),
        ),
        Route::new(Sub::Pattern("/*/off"), Methods::NotGet)
            .who(Who::Owner)
            .closed(),
        Route::new(Sub::Slice, Methods::NotGet)
            .who(Who::Owner)
            .closed()
            .pause(Pause::Hold),
        Route::new(Sub::Slice, Methods::Any).closed(),
    ],
    ..Facts::NONE
};
