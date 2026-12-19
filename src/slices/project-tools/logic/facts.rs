//! Access facts for workspace/project-tools (F88): local-only per-project sandbox tools.
//! Signed-in local members may read; only local owner may create, test, approve, disable, or roll back.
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
    ..Facts::NONE
};
