//! What this slice tells the platform: private record, owner-only API closed to outsiders, except the signed
//! machine-to-machine door, a person's move of their own sign-in and the providers of their own computer (by any way in), the fleet (any signed-in person, by any way in), and the address workers chat through on a paired machine.
use app_platform::facts::{
    Acting, Facts, Methods, Pause, PortBody, PortRoute, PortSub, Route, Sub, Who,
};
use axum::http::Method;

pub(super) const FACTS: Facts = Facts {
    private: true,
    access: &[
        Route::new(Sub::Exact("/inbound"), Methods::Any).who(Who::Machine),
        Route::new(Sub::Pattern("/*/providers/chat"), Methods::Any)
            .who(Who::Owner)
            .closed()
            .pause(Pause::Hold),
        // A person signs in on their own computer and everybody reads the figures, by any way in; which computer
        // is whose is asked by the proxy itself (`reach`). The chat stays the captain's, above.
        Route::new(Sub::Pattern("/*/providers/*"), Methods::Any).who(Who::Member),
        Route::new(Sub::Pattern("/*/providers/login/*"), Methods::Any).who(Who::Member),
        Route::new(Sub::Exact(""), Methods::Only(&[Method::GET])).who(Who::Member),
        Route::new(Sub::Prefix("/fleet/"), Methods::Any).who(Who::Member),
        // F98: a person moves their own subscription from a phone and through the published address too.
        Route::new(Sub::Exact("/sign-in"), Methods::Only(&[Method::POST])).who(Who::Member),
        Route::new(
            Sub::Exact("/sign-in/release"),
            Methods::Only(&[Method::POST]),
        )
        .who(Who::Member),
        Route::new(Sub::Prefix(""), Methods::Any)
            .who(Who::Owner)
            .closed(),
    ],
    owner_command: Some(super::api::OWNER_COMMAND),
    routes: &[(
        "agent-chat-remote",
        "/api/shared/machines/{machine}/providers/chat",
    )],
    // F73: the duty engineer of shared/operations looks at the screen of a line on a joined computer and
    // presses a key there, by the road of the owner's own terminal.
    ports: &[PortRoute {
        method: Method::POST,
        sub: PortSub::Token {
            tail: "/providers/session",
            valid: app_platform::work::is_hex64,
        },
        body: PortBody::Json,
        acting: Acting::Caller,
        max_body: 4096,
        max_response: 64 * 1024,
        allow: Some(|body| matches!(body["action"].as_str(), Some("screen" | "press"))),
        headers: None,
    }],
    ..Facts::NONE
};
