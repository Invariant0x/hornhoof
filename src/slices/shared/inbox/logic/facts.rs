//! Access facts for shared/inbox: every signed-in person, each to what is theirs, which the slice looks after
//! itself. And what the bridges to other messengers may ask through the port, as the person they act for.
use app_platform::{
    BODY_BYTES,
    facts::{Acting, Facts, Methods, PortBody, PortRoute, PortSub, Route, Sub, Who},
};
use axum::http::Method;

const GET: Methods = Methods::Only(&[Method::GET]);
const POST: Methods = Methods::Only(&[Method::POST]);

pub(super) const FACTS: Facts = Facts {
    private: true,
    access: &[
        Route::new(Sub::Exact("/send"), POST),
        Route::new(Sub::Exact("/letters"), GET),
        Route::new(Sub::Exact("/read"), POST),
        Route::new(Sub::Exact("/summary"), GET),
        Route::new(
            Sub::Exact("/groups"),
            Methods::Only(&[Method::GET, Method::POST]),
        ),
        Route::new(Sub::Prefix(""), Methods::Any)
            .who(Who::Owner)
            .closed(),
    ],
    ports: &[
        port(Method::POST, "send", PortBody::Json),
        port(Method::GET, "letters", PortBody::Absent),
        port(Method::GET, "summary", PortBody::Absent),
        port(Method::GET, "groups", PortBody::Absent),
    ],
    ..Facts::NONE
};

const fn port(method: Method, sub: &'static str, body: PortBody) -> PortRoute {
    PortRoute {
        method,
        sub: PortSub::Exact(sub),
        body,
        acting: Acting::Caller,
        max_body: BODY_BYTES,
        max_response: BODY_BYTES,
        allow: None,
        headers: None,
    }
}
