//! F70-П: what providers hands to phones and takes from it, on stand-ins of the operation (the server's catalog
//! is not there). The turn's own path through `chat_turn` (a ready copy, a lane) is the integration's.
use super::*;
use serde_json::json;
use std::sync::Mutex;

const BEAT: Duration = Duration::from_secs(60);

/// The phones of a test's Bridge unless it says otherwise: there is no such slice to ask.
pub(super) fn unavailable(
    _: &app_core::access::Principal,
    _: &str,
    _: Value,
) -> Result<Value, OperationError> {
    Err(OperationError::UnknownOwner)
}

fn who() -> Identity {
    Identity {
        agent: "mira".into(),
        task: "t1".into(),
        token: "0123456789abcdef0123456789abcdef".into(),
    }
}

static ASKED: Mutex<Vec<(String, String, Value)>> = Mutex::new(Vec::new());

/// phones: takes a request, whatever the reply says; notes who asked, what, and with what.
fn serving(
    principal: &app_core::access::Principal,
    op: &str,
    input: Value,
) -> Result<Value, OperationError> {
    let actor = app_platform::documents::crew_actor(principal).unwrap_or("?");
    ASKED
        .lock()
        .unwrap()
        .push((actor.to_owned(), op.to_owned(), input));
    Ok(json!({ "phone": { "phone": "ph1", "do": "tap", "status": "done" } }))
}

#[tokio::test]
async fn the_reply_goes_to_phones_with_the_identity_of_the_turn_and_its_answer_is_the_phone() {
    // The reply names another agent and task, as a forged envelope would: none of it is the turn's identity.
    let reply =
        r#"{"phone":{"id":"ph1","do":"tap","args":{}},"agent":"evil","task":"t9","turnToken":"x"}"#;
    let phone = after_reply(serving, Some(&who()), reply, BEAT).await;
    assert_eq!(
        phone,
        Some(json!({ "phone": "ph1", "do": "tap", "status": "done" }))
    );
    let asked = ASKED.lock().unwrap().clone();
    assert_eq!(asked.len(), 1, "{asked:?}");
    let (actor, op, input) = &asked[0];
    assert_eq!(
        (actor.as_str(), op.as_str()),
        ("mira", "agent_turn_request")
    );
    assert_eq!(
        input,
        &json!({
            "agent": "mira", "task": "t1", "turnToken": "0123456789abcdef0123456789abcdef",
            "reply": reply,
        })
    );
}

static PLAIN: Mutex<usize> = Mutex::new(0);

/// phones: the reply is plain text, so it does nothing.
fn plain(_: &app_core::access::Principal, _: &str, _: Value) -> Result<Value, OperationError> {
    *PLAIN.lock().unwrap() += 1;
    Ok(json!({ "phone": null }))
}

#[tokio::test]
async fn a_turn_without_a_task_asks_nothing_and_a_plain_reply_leaves_phone_null() {
    assert_eq!(after_reply(plain, None, "done, no phone", BEAT).await, None);
    assert_eq!(
        *PLAIN.lock().unwrap(),
        0,
        "phones was asked for a turn with no task"
    );
    assert_eq!(
        after_reply(plain, Some(&who()), "done, no phone", BEAT).await,
        Some(Value::Null)
    );
    assert_eq!(*PLAIN.lock().unwrap(), 1);
}

/// phones: refuses or fails by what the reply says, the way the three outcomes a turn can meet.
fn failing(
    _: &app_core::access::Principal,
    _: &str,
    input: Value,
) -> Result<Value, OperationError> {
    match input["reply"].as_str() {
        Some("timeout") => Ok(json!({ "refused": { "code": "timeout", "message": "slow" } })),
        Some("odd") => Ok(json!({ "refused": { "code": "other\nline" }, "phone": "text" })),
        Some("unreadable") => Ok(json!({ "phone": "not an object" })),
        Some("unknown") => Ok(json!({ "refused": { "code": "outcome_unknown", "message": "?" } })),
        _ => Err(OperationError::Forbidden),
    }
}

#[tokio::test]
async fn phones_that_refuse_or_fail_are_a_refusal_in_phone_and_never_a_failed_turn() {
    let refusal = |code: &str| Some(json!({ "refused": { "code": code } }));
    for (reply, code) in [
        ("timeout", "timeout"),
        // Sent and not heard of since: it may have been carried out, so it is not "nothing was done".
        ("unknown", "outcome_unknown"),
        // A code phones does not define is not passed on.
        ("odd", "unavailable"),
        // An answer that is neither null nor an object is not a phone.
        ("unreadable", "unavailable"),
        // The operation itself refused (Forbidden, unknown owner, ...).
        ("anything", "unavailable"),
    ] {
        assert_eq!(
            after_reply(failing, Some(&who()), reply, BEAT).await,
            refusal(code),
            "{reply}"
        );
    }
}

static LAST: Mutex<Vec<Value>> = Mutex::new(Vec::new());

/// phones: the last request of this agent on this task, as it answered it.
fn last(_: &app_core::access::Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    assert_eq!(op, "last_result");
    LAST.lock().unwrap().push(input.clone());
    Ok(match input["task"].as_str() {
        Some("t1") => json!({ "phone": { "phone": "ph1", "do": "tap", "status": "done" } }),
        Some("t2") => json!({ "phone": null }),
        _ => json!({ "refused": { "code": "unavailable" } }),
    })
}

#[tokio::test]
async fn the_next_turn_of_a_task_is_given_the_way_to_ask_and_the_last_result_as_text() {
    let (said, captured) = brief(last, "mira", "t1", true, BEAT)
        .await
        .expect("a brief");
    assert!(!captured);
    for way in [
        "\"phone\"",
        "app {\"package\"}",
        "url {\"url\"}",
        "{\"phone\":{\"do\":\"list\"}}",
        "capture {}",
    ] {
        assert!(said.contains(way), "{way}: {said}");
    }
    assert!(!said.contains("not available to you"), "{said}");
    assert!(said.contains("\"status\":\"done\""), "{said}");
    assert!(
        said.contains("ends with outcome_unknown, it may have been carried out"),
        "{said}"
    );
    assert_eq!(
        LAST.lock().unwrap()[0],
        json!({ "agent": "mira", "task": "t1" })
    );
    // No request before: the way to ask, and no result.
    let (fresh, captured) = brief(last, "mira", "t2", false, BEAT)
        .await
        .expect("a brief");
    assert!(!captured);
    assert!(fresh.contains("\"phone\""), "{fresh}");
    assert!(!fresh.contains("status"), "{fresh}");
    // A model that cannot be shown the screen is not offered the picture, and is told so.
    assert!(!fresh.contains("capture"), "{fresh}");
    assert!(
        fresh
            .contains("The picture of the phone's screen is not available to you with this model."),
        "{fresh}"
    );
    // Phones took no part: the agent is not told of a way it does not have.
    assert_eq!(brief(last, "mira", "t3", true, BEAT).await, None);
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nsynthetic picture";

/// Who asked `take_frame`, and with what.
static TAKEN: Mutex<Vec<(String, Value)>> = Mutex::new(Vec::new());

/// phones: the last request was a capture that was done; `take_frame` answers as the task names it.
fn capturing(
    principal: &app_core::access::Principal,
    op: &str,
    input: Value,
) -> Result<Value, OperationError> {
    if op == "last_result" {
        return Ok(json!({ "phone": { "phone": "ph1", "do": "capture", "status": "done" } }));
    }
    assert_eq!(op, "take_frame");
    let task = input["task"].as_str().unwrap_or_default().to_owned();
    let actor = app_platform::documents::crew_actor(principal).unwrap_or("?");
    TAKEN.lock().unwrap().push((actor.to_owned(), input));
    Ok(match task.as_str() {
        "png" => json!({ "png": STANDARD.encode(PNG) }),
        "null" => json!({ "png": null }),
        "refused" => json!({ "refused": { "code": "unavailable" } }),
        "not-base64" => json!({ "png": "%%%" }),
        "not-png" => json!({ "png": STANDARD.encode(b"GIF89a") }),
        "too-big" => {
            json!({ "png": STANDARD.encode([PNG, &vec![0; 16 * 1024 * 1024]].concat()) })
        }
        _ => return Err(OperationError::Internal),
    })
}

/// The turn of `task` with the brief, and the picture it is given, on a model that can see one or not.
async fn briefed(task: &str, screen: bool) -> (String, Option<Vec<u8>>) {
    let who = Identity {
        task: task.into(),
        ..who()
    };
    let request = json!({ "message": "go" });
    let (request, picture) = with_brief(capturing, Some(&who), screen, request, BEAT).await;
    (request["message"].as_str().unwrap().to_owned(), picture)
}

#[tokio::test]
async fn the_picture_of_a_capture_is_taken_for_a_turn_whose_model_can_see_it() {
    const ATTACHED: &str = "The picture of the phone's screen you took is attached to this message, for this turn only.";
    const NONE: &str =
        "No new picture of the phone's screen is attached; ask for capture if you need one.";
    // A model that cannot see it: take_frame is not asked at all, so nothing is lost there.
    let (said, picture) = briefed("png", false).await;
    assert_eq!(picture, None);
    assert!(!said.contains("capture {}") && !said.contains(ATTACHED) && !said.contains(NONE));
    assert!(TAKEN.lock().unwrap().is_empty());

    let (said, picture) = briefed("png", true).await;
    assert_eq!(picture.as_deref(), Some(PNG));
    assert!(
        said.starts_with("go\n\n") && said.ends_with(ATTACHED),
        "{said}"
    );
    assert_eq!(
        *TAKEN.lock().unwrap(),
        [(
            "mira".to_owned(),
            json!({ "agent": "mira", "task": "png", "turnToken": who().token })
        )]
    );
    // Nothing of a picture, or nothing that is one: the turn goes on without it.
    for task in [
        "null",
        "refused",
        "failed",
        "not-base64",
        "not-png",
        "too-big",
    ] {
        let (said, picture) = briefed(task, true).await;
        assert_eq!(picture, None, "{task}");
        assert!(said.ends_with(NONE), "{task}: {said}");
    }
    // A message that leaves room for the brief and not for the sentence on the picture: nothing is taken, since
    // the agent could not be told of it.
    let asked = TAKEN.lock().unwrap().len();
    let (brief_text, _) = brief(capturing, "mira", "png", true, BEAT)
        .await
        .expect("a brief");
    let long = "x".repeat(super::super::MAX_MESSAGE - 2 - brief_text.chars().count());
    let who = Identity {
        task: "png".into(),
        ..who()
    };
    let request = json!({ "message": long });
    let (request, picture) = with_brief(capturing, Some(&who), true, request, BEAT).await;
    assert_eq!(picture, None);
    assert_eq!(TAKEN.lock().unwrap().len(), asked);
    assert!(request["message"].as_str().unwrap().ends_with(&brief_text));
}
