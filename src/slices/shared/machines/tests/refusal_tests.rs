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

#[test]
fn a_ship_asks_of_the_program_here_only_about_agents_turns_and_events() {
    let asked = |method: &str, path: &str| {
        program_request(&json!({ "method": method, "path": path })).is_some()
    };
    assert!(asked("PUT", "agents/anna:t1") && asked("POST", "turns/a.1/stop"));
    assert!(asked("GET", "events?after=4&wait=0"));
    assert!(!asked("DELETE", "turns/a.1") && !asked("GET", "views/1"));
    assert!(!asked("GET", "turns/../hello") && !asked("POST", "terminals/anna/talk"));
}

#[test]
fn an_agent_of_the_ship_is_another_than_this_computers_own_of_the_same_id() {
    let lent = delegation::local_id("ship", "mira");
    assert_ne!(lent, "mira");
    let asked = [
        json!({"request": {"method": "PUT", "path": "agents/mira", "body": {}}}),
        json!({"request": {"method": "PUT", "path": "agents/mira:t1/floors", "body": {}}}),
        json!({"request": {"method": "PUT", "path": "turns/a.1", "body": {"agent": "mira:t1"}}}),
        json!({"declare": {"agent": "mira"}}),
        json!({"turn_ended": {"agent": "mira"}}),
    ];
    let there = asked.map(|mut body| {
        lend_names("ship", &mut body);
        body
    });
    assert_eq!(there[0]["request"]["path"], format!("agents/{lent}"));
    assert_eq!(
        there[1]["request"]["path"],
        format!("agents/{lent}:t1/floors")
    );
    assert_eq!(there[2]["request"]["body"]["agent"], format!("{lent}:t1"));
    assert_eq!(there[3]["declare"]["agent"], lent);
    assert_eq!(there[4]["turn_ended"]["agent"], lent);
    // A turn's own id and the events name no agent.
    assert_eq!(there[2]["request"]["path"], "turns/a.1");
}
