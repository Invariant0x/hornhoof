//! What this slice tells the platform: private record, owner-only and local-only API except the signed
//! machine-to-machine door, and the address workers chat through on a paired machine.
use app_platform::facts::{Facts, Methods, Pause, Route, Sub, Who};

pub(super) const FACTS: Facts = Facts {
    private: true,
    access: &[
        Route::new(Sub::Exact("/inbound"), Methods::Any).who(Who::Machine),
        Route::new(Sub::Pattern("/*/providers/chat"), Methods::Any)
            .who(Who::Owner)
            .closed()
            .pause(Pause::Hold),
        Route::new(Sub::Prefix(""), Methods::Any)
            .who(Who::Owner)
            .closed(),
    ],
    routes: &[(
        "agent-chat-remote",
        "/api/workspace/machines/{machine}/providers/chat",
    )],
    ..Facts::NONE
};
