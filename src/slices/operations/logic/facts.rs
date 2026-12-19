//! What this slice tells the platform: private record, owner-only and local-only API, held during a pause
//! except what tears a check down, and the address the platform calls to run a check for an agent.
use app_platform::facts::{Facts, Methods, Pause, Route, Sub, Who};

pub(super) const FACTS: Facts = Facts {
    private: true,
    access: &[
        Route::new(Sub::Slice, Methods::Any)
            .who(Who::Owner)
            .closed()
            .pause(Pause::HoldUnlessTeardown),
        Route::new(Sub::Prefix(""), Methods::Any)
            .who(Who::Owner)
            .closed(),
    ],
    routes: &[("operations-check", "/api/workspace/operations/check")],
    ..Facts::NONE
};
