//! What this slice tells the platform: private record, owner-only and local-only API, held during a pause
//! except what tears a session down.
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
    ..Facts::NONE
};
