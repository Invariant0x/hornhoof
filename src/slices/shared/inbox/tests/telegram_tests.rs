//! F89 Telegram: the background handler sends a person's letter through the `send` port (I1) and
//! reads the answer back by its request id (I2).
//!
//! Moved out of `logic/api.rs` (`tests::telegram_ports`) as is, no new logic.

use super::tests::{Harness, binding_a, make_access, owner_access};
use super::*;
use app_core::access::Principal;
use axum::http::Method;

fn from_telegram(id: &str, scope: &str) -> Value {
    json!({
        "id": id,
        "text": "Status of the hull?",
        "sender": { "kind": "person", "id": "liza", "name": "Liza" },
        "source": "telegram",
        "scope": scope,
        "binding": binding_a(),
    })
}

async fn send(h: &Harness, access: Access, body: Value) -> (StatusCode, Value) {
    h.call(Method::POST, "/nav/send", Some(access), Some(body))
        .await
}

async fn by_request(h: &Harness, request: &str) -> (StatusCode, Value) {
    h.call(
        Method::GET,
        &format!("/nav/letters/{request}"),
        Some(owner_access()),
        None,
    )
    .await
}

#[tokio::test]
async fn i1_a_persons_letter_from_telegram_is_queued_once_with_its_author_and_conversation() {
    let h = Harness::new("tg-i1");
    let id = "tg-0123456789abcdef0123456789abcdef";
    let (status, body) = send(&h, owner_access(), from_telegram(id, "direct:liza")).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let letter = &body["letter"];
    assert_eq!(
        (
            letter["sender"]["kind"].as_str(),
            letter["sender"]["id"].as_str()
        ),
        (Some("person"), Some("liza"))
    );
    assert_eq!(
        (letter["source"].as_str(), letter["scope"].as_str()),
        (Some("telegram"), Some("direct:liza"))
    );
    // A repeat after a restart of the handler is the same letter.
    let (again, body) = send(&h, owner_access(), from_telegram(id, "direct:liza")).await;
    assert_eq!(
        (again, body["created"].as_bool()),
        (StatusCode::OK, Some(false))
    );
}

#[tokio::test]
async fn i1_a_telegram_letter_goes_only_into_its_authors_own_conversation_never_a_group_one() {
    let h = Harness::new("tg-i1-scope");
    for scope in [
        "direct:hugo",
        // a department's group is its shared history, written through its own route
        "group:engineering",
        "project",
        "task/t1",
        "group:",
        "group:a/b",
        "system:liza",
    ] {
        let (status, body) = send(&h, owner_access(), from_telegram("tg-x", scope)).await;
        assert_eq!(
            (status, body["code"].as_str()),
            (StatusCode::BAD_REQUEST, Some("conversation_not_allowed")),
            "{scope}: {body}"
        );
    }
    let mut agent = from_telegram("tg-y", "direct:liza");
    agent["sender"]["kind"] = json!("agent");
    let (status, body) = send(&h, owner_access(), agent).await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::BAD_REQUEST, Some("conversation_not_allowed"))
    );
    let (_, page) = h
        .call(Method::GET, "/nav/page", Some(owner_access()), None)
        .await;
    assert_eq!(page["total"], json!(0), "nothing was queued: {page}");
}

#[tokio::test]
async fn every_outside_service_letter_goes_only_into_its_authors_own_conversation() {
    let h = Harness::new("svc-scope");
    // Slack (F90) goes through the same port as Telegram; the spelling of the source does not open a way round.
    for source in ["slack", "Slack", " slack ", "Telegram", "TELEGRAM"] {
        for scope in ["direct:hugo", "group:engineering", "project"] {
            let mut letter = from_telegram("svc-x", scope);
            letter["source"] = json!(source);
            let (status, body) = send(&h, owner_access(), letter).await;
            assert_eq!(
                (status, body["code"].as_str()),
                (StatusCode::BAD_REQUEST, Some("conversation_not_allowed")),
                "{source:?} {scope}: {body}"
            );
        }
    }
    let (_, page) = h
        .call(Method::GET, "/nav/page", Some(owner_access()), None)
        .await;
    assert_eq!(page["total"], json!(0), "nothing was queued: {page}");
    // A person's own conversation is open to every service.
    let mut own = from_telegram("sl-0123456789abcdef0123456789abcdef", "direct:liza");
    own["source"] = json!("slack");
    let (status, body) = send(&h, owner_access(), own).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
}

#[tokio::test]
async fn i1_the_port_carries_the_same_rights_as_the_inbox_a_member_who_is_not_the_owner_is_refused()
{
    let h = Harness::new("tg-i1-rights");
    let member = Principal {
        id: "liza".into(),
        name: "Liza".into(),
        email: "member@example.test".into(),
        owner: false,
    };
    let (status, _) = send(
        &h,
        make_access(Some(member), false),
        from_telegram("tg-z", "direct:liza"),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = send(
        &h,
        make_access(None, false),
        from_telegram("tg-z", "direct:liza"),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn i2_the_answer_is_read_by_request_id_and_only_once_the_letter_is_completed() {
    let h = Harness::new("tg-i2");
    let id = "tg-feedfacefeedfacefeedfacefeedface";
    assert_eq!(
        by_request(&h, id).await.1["code"].as_str(),
        Some("not_found")
    );
    send(&h, owner_access(), from_telegram(id, "direct:liza")).await;
    let (status, waiting) = by_request(&h, id).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        waiting["deliveryState"].as_str(),
        Some("pending"),
        "{waiting}"
    );
    assert!(waiting.get("responseText").is_none(), "{waiting}");

    let (_, claimed) = h
        .call(
            Method::POST,
            "/nav/claim",
            Some(owner_access()),
            Some(json!({ "binding": binding_a() })),
        )
        .await;
    let claim = claimed["batch"]["claimId"].as_str().unwrap().to_owned();
    let (status, _) = h
        .call(
            Method::POST,
            "/nav/complete",
            Some(owner_access()),
            Some(json!({ "claimId": claim, "responseText": "Hull is sound.", "binding": binding_a() })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, done) = by_request(&h, id).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (
            done["deliveryState"].as_str(),
            done["responseText"].as_str()
        ),
        (Some("completed"), Some("Hull is sound.")),
        "{done}"
    );
    let (status, body) = by_request(&h, "tg%2Fa").await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::BAD_REQUEST, Some("bad_request"))
    );
}

#[test]
fn the_ports_are_declared_send_by_post_and_the_answer_by_get_with_its_request_id() {
    let ports = super::super::facts::FACTS.ports;
    let read = ports
        .iter()
        .find(|p| p.method == Method::GET)
        .expect("a GET port for the answer");
    let app_platform::facts::PortSub::Token { tail, valid } = read.sub else {
        panic!("the answer port takes the recipient and the request id");
    };
    let ok = |sub: &str| sub.strip_suffix(tail).is_some_and(valid);
    assert!(ok("nav/letters/tg-0123abcd"));
    for bad in [
        "nav/letters/",
        "nav/letters/a/b",
        "nav/page",
        "../letters/x",
        "nav/letters/x?y=1",
        "nav/letter/x",
    ] {
        assert!(!ok(bad), "{bad}");
    }
    assert_eq!(read.body, app_platform::facts::PortBody::Absent);
}

async fn history(h: &Harness, access: Access) -> Value {
    h.call(Method::GET, "/nav/recent", Some(access), None)
        .await
        .1
}

#[tokio::test]
async fn an_answered_messenger_letter_is_in_the_authors_own_dialogue_once_with_its_source() {
    let h = Harness::new("tg-history");
    let mut letter = from_telegram("tg-feedfacefeedfacefeedfacefeedfac0", "direct:captain");
    letter["sender"] = json!({ "kind": "person", "id": "captain", "name": "Captain" });
    let (status, body) = send(&h, owner_access(), letter).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let (_, claimed) = h
        .call(
            Method::POST,
            "/nav/claim",
            Some(owner_access()),
            Some(json!({ "binding": binding_a() })),
        )
        .await;
    let claim = claimed["batch"]["claimId"].as_str().unwrap().to_owned();
    h.call(
        Method::POST,
        "/nav/complete",
        Some(owner_access()),
        Some(json!({ "claimId": claim, "responseText": "Hull is sound.", "binding": binding_a() })),
    )
    .await;
    let turns = history(&h, owner_access()).await;
    let shown: Vec<(&str, &str)> = turns
        .as_array()
        .unwrap()
        .iter()
        .map(|t| (t["role"].as_str().unwrap(), t["source"].as_str().unwrap()))
        .collect();
    assert_eq!(shown, [("user", "telegram"), ("assistant", "telegram")]);
    let other = make_access(
        Some(Principal {
            id: "liza".into(),
            name: "Liza".into(),
            email: "liza@example.test".into(),
            owner: false,
        }),
        false,
    );
    assert_eq!(history(&h, other).await, json!([]), "only one's own");
}

#[test]
fn a_slice_reads_the_persons_own_dialogue_through_a_port() {
    let ports = super::super::facts::FACTS.ports;
    let read = ports.iter().any(|p| {
        let app_platform::facts::PortSub::Token { tail, valid } = p.sub else {
            return false;
        };
        p.method == Method::GET
            && tail == "/recent"
            && "nav/recent".strip_suffix(tail).is_some_and(valid)
    });
    assert!(read);
}

#[tokio::test]
async fn a_long_talk_still_fits_into_the_answer_of_the_port_with_its_newest_turns() {
    let h = Harness::new("tg-recent");
    for n in 0..24 {
        let id = format!("tg-{n:032x}");
        let mut letter = from_telegram(&id, "direct:captain");
        letter["sender"] = json!({ "kind": "person", "id": "captain", "name": "Captain" });
        let (status, body) = send(&h, owner_access(), letter).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        let (_, claimed) = h
            .call(
                Method::POST,
                "/nav/claim",
                Some(owner_access()),
                Some(json!({ "binding": binding_a() })),
            )
            .await;
        let claim = claimed["batch"]["claimId"].as_str().unwrap().to_owned();
        let answer = format!("{n} {}", "я".repeat(12_000));
        h.call(
            Method::POST,
            "/nav/complete",
            Some(owner_access()),
            Some(json!({ "claimId": claim, "responseText": answer, "binding": binding_a() })),
        )
        .await;
    }
    let (status, turns) = h
        .call(Method::GET, "/nav/recent", Some(owner_access()), None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(turns.to_string().len() < 512 * 1024);
    let last = turns.as_array().unwrap().last().unwrap();
    assert!(last["text"].as_str().unwrap().starts_with("23 "));
}

#[tokio::test]
async fn i2_one_answer_to_two_waiting_letters_goes_to_the_messenger_once_with_the_last() {
    let h = Harness::new("tg-once");
    let ids = [
        "tg-0123456789abcdef0123456789abcde1",
        "tg-0123456789abcdef0123456789abcde2",
    ];
    for id in ids {
        let (status, body) = send(&h, owner_access(), from_telegram(id, "direct:liza")).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }
    let claim = json!({ "binding": binding_a() });
    let (_, claimed) = h
        .call(
            Method::POST,
            "/nav/claim",
            Some(owner_access()),
            Some(claim),
        )
        .await;
    let done = json!({
        "claimId": claimed["batch"]["claimId"], "responseText": "Both are fine.", "binding": binding_a()
    });
    let (status, body) = h
        .call(
            Method::POST,
            "/nav/complete",
            Some(owner_access()),
            Some(done),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, first) = by_request(&h, ids[0]).await;
    let (_, last) = by_request(&h, ids[1]).await;
    assert_eq!(first["deliveryState"], "completed", "{first}");
    assert!(first.get("responseText").is_none(), "{first}");
    assert_eq!(last["responseText"], "Both are fine.", "{last}");
}

/// A letter from the app and one from Telegram answered together: Telegram has the answer to its own letter, so
/// the talk does not offer it once more as said in the app.
#[tokio::test]
async fn one_answer_to_the_app_and_to_telegram_is_telegrams() {
    let h = Harness::new("tg-both");
    for (id, source) in [("app-1", "captain"), ("tg-1", "telegram")] {
        let mut letter = from_telegram(id, "direct:captain");
        letter["sender"] = json!({ "kind": "person", "id": "captain", "name": "Captain" });
        letter["source"] = json!(source);
        send(&h, owner_access(), letter).await;
    }
    let body = Some(json!({ "binding": binding_a() }));
    let (_, claimed) = h
        .call(Method::POST, "/nav/claim", Some(owner_access()), body)
        .await;
    let batch = &claimed["batch"];
    assert_eq!(batch["letters"].as_array().unwrap().len(), 2, "{claimed}");
    let done =
        json!({ "claimId": batch["claimId"], "responseText": "All fine", "binding": binding_a() });
    h.call(
        Method::POST,
        "/nav/complete",
        Some(owner_access()),
        Some(done),
    )
    .await;
    let turns = history(&h, owner_access()).await;
    let turns = turns.as_array().unwrap();
    let answers: Vec<&Value> = turns.iter().filter(|t| t["role"] == "assistant").collect();
    assert_eq!(answers.len(), 1, "{turns:?}");
    assert_eq!(answers[0]["source"], "telegram");
}
