//! What this slice tells the platform: private record, owner-only and local-only API except the signed
//! machine-to-machine door and the fleet (any signed-in person, by any way in), and the address workers chat through on a paired machine.
use app_platform::facts::{Facts, Methods, Pause, Route, Sub, Who};
use axum::http::Method;

pub(super) const FACTS: Facts = Facts {
    private: true,
    access: &[
        Route::new(Sub::Exact("/inbound"), Methods::Any).who(Who::Machine),
        Route::new(Sub::Pattern("/*/providers/chat"), Methods::Any)
            .who(Who::Owner)
            .closed()
            .pause(Pause::Hold),
        Route::new(Sub::Exact(""), Methods::Only(&[Method::GET])).who(Who::Member),
        Route::new(Sub::Prefix("/fleet/"), Methods::Any).who(Who::Member),
        Route::new(Sub::Prefix(""), Methods::Any)
            .who(Who::Owner)
            .closed(),
    ],
    owner_command: Some(super::api::OWNER_COMMAND),
    routes: &[(
        "agent-chat-remote",
        "/api/shared/machines/{machine}/providers/chat",
    )],
    ..Facts::NONE
};
