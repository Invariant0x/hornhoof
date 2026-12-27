//! A person can see their own read marks. The owner manages the mailbox.
//! Other slices deliver a letter and retrieve its answer on behalf of its sender.
//! Groups use their own membership. Crew calls and external services share the same ports.
use app_platform::BODY_BYTES;
use app_platform::facts::{Acting, Facts, Methods, PortBody, PortRoute, PortSub, Route, Sub, Who};
use axum::http::Method;

fn recipient(token: &str) -> bool {
    super::api::valid_agent_id(token)
}

/// `<recipient>/letters/<request id>`: the answer to a letter, read back by the id its sender gave it.
fn letter_by_request(sub: &str) -> bool {
    sub.split_once("/letters/")
        .is_some_and(|(to, request)| recipient(to) && super::api::valid_request_token(request))
}

/// The token of a group port: `groups/<departmentId>`.
fn group(token: &str) -> bool {
    token.strip_prefix("groups/").is_some_and(recipient)
}

/// A group port call must say which outside service it comes from: the same list the handler and `/send` use.
fn from_service(body: &serde_json::Value) -> bool {
    body["via"]
        .as_str()
        .is_some_and(|via| via == "crew" || super::api::is_service_source(via))
}

pub(super) const FACTS: Facts = Facts {
    private: true,
    access: &[
        // READ (F08/F54): a signed-in person's own read marks and summary; the handler checks the
        // person and the conversation (`read::may_reach`: the owner, or a person with their own agent or one that wrote to them).
        Route::new(Sub::Pattern("/*/recent"), Methods::Only(&[Method::GET])).who(Who::Member),
        Route::new(Sub::Pattern("/*/page"), Methods::Only(&[Method::GET])).who(Who::Member),
        Route::new(Sub::Pattern("/*/send"), Methods::Only(&[Method::POST])).who(Who::Member),
        Route::new(Sub::Pattern("/*/letters/*"), Methods::Only(&[Method::GET])).who(Who::Member),
        Route::new(Sub::Exact("/read-through"), Methods::Only(&[Method::POST])).who(Who::Member),
        Route::new(Sub::Exact("/summary"), Methods::Only(&[Method::GET])).who(Who::Member),
        Route::new(Sub::Exact("/writing"), Methods::Only(&[Method::GET])).who(Who::Member),
        Route::new(Sub::Exact("/groups"), Methods::Any).who(Who::Member),
        Route::new(Sub::Prefix("/groups/"), Methods::Any).who(Who::Member),
        Route::new(Sub::Prefix(""), Methods::Any)
            .who(Who::Owner)
            .closed(),
    ],
    ports: &[
        PortRoute {
            method: Method::POST,
            sub: PortSub::Token {
                tail: "/send",
                valid: recipient,
            },
            body: PortBody::Json,
            acting: Acting::Caller,
            max_body: 64 * 1024,
            max_response: BODY_BYTES,
            allow: None,
            headers: None,
        },
        // F89 I2: the Telegram handler reads the answer to the letter it sent, as the same person.
        PortRoute {
            method: Method::GET,
            sub: PortSub::Token {
                tail: "",
                valid: letter_by_request,
            },
            body: PortBody::Absent,
            acting: Acting::Caller,
            max_body: 0,
            max_response: BODY_BYTES,
            allow: None,
            headers: None,
        },
        // F89 and F90: and the person's own dialogue with an agent, to carry what was said in the app.
        PortRoute {
            method: Method::GET,
            sub: PortSub::Token {
                tail: "/recent",
                valid: recipient,
            },
            body: PortBody::Absent,
            acting: Acting::Caller,
            max_body: 0,
            max_response: BODY_BYTES,
            allow: None,
            headers: None,
        },
        // F08 G1: a service's handler (Telegram, Slack) writes a person's message into a department's group, as
        // that person.
        PortRoute {
            method: Method::POST,
            sub: PortSub::Token {
                tail: "/messages",
                valid: group,
            },
            body: PortBody::Json,
            acting: Acting::Caller,
            max_body: 32 * 1024,
            max_response: BODY_BYTES,
            allow: Some(from_service),
            headers: None,
        },
        // F89: who is at work on the person's own talks, for the messenger to show it.
        PortRoute {
            method: Method::GET,
            sub: PortSub::Exact("writing"),
            body: PortBody::Absent,
            acting: Acting::Caller,
            max_body: 0,
            max_response: BODY_BYTES,
            allow: None,
            headers: None,
        },
        // F89, F90: the groups the linked person sees on the ship, for the messenger to repeat them.
        PortRoute {
            method: Method::GET,
            sub: PortSub::Exact("groups"),
            body: PortBody::Absent,
            acting: Acting::Caller,
            max_body: 0,
            max_response: BODY_BYTES,
            allow: None,
            headers: None,
        },
        // F08 G1: and reads what came after its cursor.
        PortRoute {
            method: Method::POST,
            sub: PortSub::Token {
                tail: "/feed",
                valid: group,
            },
            body: PortBody::Json,
            acting: Acting::Caller,
            max_body: 1024,
            max_response: BODY_BYTES,
            allow: Some(from_service),
            headers: None,
        },
    ],
    ..Facts::NONE
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_port_carries_the_longest_answer() {
        for port in FACTS.ports {
            assert!(
                port.max_response >= 2 * app_platform::TEXT_BYTES,
                "{port:?}"
            );
        }
    }
}
