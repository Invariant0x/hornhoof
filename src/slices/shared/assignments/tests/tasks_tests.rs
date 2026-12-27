use super::*;

const REASON: &str = "Waiting for crew";

fn board() -> Value {
    json!({
        "scope": "voyage",
        "items": [
            { "id": "t-1", "title": "Repair scrubber", "ownerIds": ["captain"], "status": "active" },
            { "id": "t-2", "title": "Chart relay", "ownerIds": [], "status": "pending", "reason": "Waiting for telemetry" },
            { "id": "t-3", "title": "Finished check", "ownerIds": [], "status": "done" }
        ]
    })
}

fn before() -> Vec<Held<'static>> {
    vec![
        Held {
            id: "t-1",
            status: "active",
            reason: None,
        },
        Held {
            id: "t-2",
            status: "pending",
            reason: Some("Waiting for telemetry"),
        },
    ]
}

#[test]
fn held_tasks_become_blocked_with_the_reason_and_the_rest_is_untouched() {
    let held = hold(&board(), &["t-1", "t-2", "t-3", "gone"], REASON).unwrap();
    assert_eq!(held["items"][0]["status"], "blocked");
    assert_eq!(held["items"][0]["reason"], REASON);
    assert_eq!(held["items"][1]["status"], "blocked");
    assert_eq!(
        held["items"][2]["status"], "done",
        "a finished task is not put on hold"
    );
    assert_eq!(
        held["items"][0]["title"], "Repair scrubber",
        "payloads are kept"
    );
    assert!(
        hold(&held, &["t-1", "t-2"], REASON).is_none(),
        "already blocked: nothing to do"
    );
    assert!(hold(&board(), &[], REASON).is_none());
    assert!(hold(&Value::Null, &["t-1"], REASON).is_none());
}

#[test]
fn released_tasks_get_their_earlier_status_and_reason_back() {
    let held = hold(&board(), &["t-1", "t-2"], REASON).unwrap();
    let back = release(&held, &before(), REASON).unwrap();
    assert_eq!(back["items"][0]["status"], "active");
    assert!(
        back["items"][0].get("reason").is_none(),
        "no earlier reason: the key goes away"
    );
    assert_eq!(back["items"][1]["status"], "pending");
    assert_eq!(back["items"][1]["reason"], "Waiting for telemetry");
    assert_eq!(back["items"][2]["status"], "done");
}

#[test]
fn a_task_edited_meanwhile_is_not_overwritten_on_release() {
    let mut held = hold(&board(), &["t-1", "t-2"], REASON).unwrap();
    held["items"][1]["status"] = json!("cancelled");
    held["items"][0]["reason"] = json!("Another reason");
    // Neither task is blocked with our reason any more.
    assert!(release(&held, &before(), REASON).is_none());
    held["items"][0]["reason"] = json!(REASON);
    let back = release(&held, &before(), REASON).unwrap();
    assert_eq!(back["items"][0]["status"], "active");
    assert_eq!(back["items"][1]["status"], "cancelled");
    assert!(release(&held, &[], REASON).is_none());
}

#[test]
fn only_the_tasks_nobody_else_is_on() {
    let board = serde_json::json!({ "items": [
        { "id": "theirs", "ownerIds": ["a"] },
        { "id": "shared", "ownerIds": ["a", "b"] },
        { "id": "nobody", "ownerIds": [] },
        { "id": "handed-in", "ownerIds": ["a"], "output": { "text": "done" } },
        { "id": "given-back", "ownerIds": ["a"], "output": { "text": "done" }, "remark": "again" },
    ] });
    assert_eq!(super::only_of(&board, &["a"]), ["theirs", "given-back"]);
}
