//! Access facts for shared/task-copies: only the local owner, never on the published external
//! address. Steps that change copies, the base or the remote hold on a company pause.

use app_platform::facts::{Facts, Methods, Pause, Route, Sub, Who};

pub(super) const FACTS: Facts = Facts {
    access: &[
        Route::new(Sub::Slice, Methods::NotGet)
            .who(Who::Owner)
            .closed()
            .pause(Pause::Hold),
        Route::new(Sub::Slice, Methods::Any)
            .who(Who::Owner)
            .closed(),
    ],
    owner_command: Some(super::api::CHECK_COMMAND),
    ..Facts::NONE
};
