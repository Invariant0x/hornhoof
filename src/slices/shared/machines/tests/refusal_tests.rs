use super::*;

/// The ship waits for a busy line and asks the owner to sign in only when it is told so.
#[test]
fn a_task_turn_refused_on_a_joined_computer_keeps_its_cause() {
    let busy = json!({"error": "An operation is already running", "code": "busy"});
    assert_eq!(
        turn_refusal(409, &busy),
        json!({"error": "busy", "code": "busy"})
    );
    let login = json!({"error": "owner_action_required", "kind": "login"});
    assert_eq!(turn_refusal(409, &login), login);
    let limit = json!({"error": "The limit is used up", "reason": "limit"});
    assert_eq!(
        turn_refusal(429, &limit),
        json!({"error": "provider", "reason": "limit"})
    );
}
