//! Access facts for shared/project-tools (F88): per-project sandbox tools, closed to outsiders.
//! Signed-in members may read at the local address; only the owner may create, test, approve, disable, or roll back.
//! Teardown/recovery actions (`disable`, `reject`, `rollback`) remain available during pause; all other mutations hold on pause.
use app_platform::facts::{Facts, Methods, Pause, Route, Sub, Who};

pub(super) const FACTS: Facts = Facts {
    access: &[
        Route::new(Sub::Pattern("/*/disable"), Methods::NotGet)
            .who(Who::Owner)
            .closed(),
        Route::new(Sub::Pattern("/*/rollback"), Methods::NotGet)
            .who(Who::Owner)
            .closed(),
        Route::new(Sub::Pattern("/*/versions/*/reject"), Methods::NotGet)
            .who(Who::Owner)
            .closed(),
        Route::new(Sub::Slice, Methods::NotGet)
            .who(Who::Owner)
            .closed()
            .pause(Pause::Hold),
        Route::new(Sub::Slice, Methods::Any).closed(),
    ],
    tab_instructions: true,
    ..Facts::NONE
};
