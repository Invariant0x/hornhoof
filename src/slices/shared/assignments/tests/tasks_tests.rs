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
