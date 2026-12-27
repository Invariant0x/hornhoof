//! F69 (the fleet): a machine hands a session's work over through four operations of F66 D (`open_kept_slot`,
//! `export_bundle`, `keep_session`, `accept_kept`): they are the machines slice's alone, through its service
//! account (`crew:machines`).
use super::*;

const CONTRACT: &str = include_str!("../contract/operations.json");
const FOUR: [&str; 4] = [
    "open_kept_slot",
    "export_bundle",
    "keep_session",
    "accept_kept",
];
const SESSION: &str = "0123456789abcdef0123456789abcdef";

fn person(id: &str) -> Principal {
    Principal {
        id: id.into(),
        name: id.into(),
        email: String::new(),
        owner: false,
    }
}

#[test]
fn the_contract_lets_machines_call_the_four_operations_as_its_service_account_and_no_other() {
    let rules: Value = serde_json::from_str(CONTRACT).unwrap();
    for (op, rule) in rules.as_object().unwrap() {
        let callers: Vec<&str> = rule["callers"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        let named = callers.contains(&"shared/machines");
        // F91: the folders of a task received from another ship.
        if op == "path_of" {
            // F91: asked as the crew member whose turn goes to a computer of the fleet.
            assert!(named && rule.get("serviceActors").is_none(), "{op}");
        } else if matches!(
            op.as_str(),
            "open_received" | "received_tasks" | "drop_received"
        ) {
            assert!(named && rule.get("serviceActors").is_none(), "{op}");
        } else if op == "forget_ship" {
            // F101: a computer the ship has put out forgets the ship's copies.
            assert!(named && rule.get("serviceActors").is_none(), "{op}");
        } else if FOUR.contains(&op.as_str()) {
            assert_eq!(callers, ["shared/machines"], "{op}");
            assert_eq!(
                rule["serviceActors"],
                json!({ "shared/machines": "machines" }),
                "{op}"
            );
        } else {
            assert!(!named, "{op}: machines is not a caller");
            assert!(rule.get("serviceActors").is_none(), "{op}");
        }
    }
}

#[test]
fn the_four_operations_are_the_machines_slices_alone() {
    let d = desk("d-machines-gate");
    let agent_input = json!({ "taskId": "t1", "agentId": "mira", "have": "" });
    let kept_input = json!({
        "taskId": "t1", "sessionId": SESSION, "agentId": "mira", "commit": "0".repeat(40)
    });
    let export = |who: &Principal| {
        export_bundle_in(&d.store, &d.w.place, &ready_turn(), who, &agent_input).err()
    };
    let open_slot = |who: &Principal| d.open_slot_as(who, SESSION).err();
    let keep = |who: &Principal| d.keep(who, SESSION);
    let accept = |who: &Principal| d.accept_kept(who, &ready_turn(), kept_input.clone());
    assert_eq!(export(&machines()), None);
    assert_eq!(open_slot(&machines()), None);
    assert_ne!(keep(&machines()), Err(OperationError::Forbidden));
    assert_ne!(accept(&machines()), Err(OperationError::Forbidden));
    for who in [
        owner(),
        person("anna"),
        person("crew:telegram"),
        person("crew:mira"),
        person("machines"),
    ] {
        assert_eq!(
            open_slot(&who),
            Some(OperationError::Forbidden),
            "{}",
            who.id
        );
        assert_eq!(export(&who), Some(OperationError::Forbidden), "{}", who.id);
        assert_eq!(keep(&who), Err(OperationError::Forbidden), "{}", who.id);
        assert_eq!(accept(&who), Err(OperationError::Forbidden), "{}", who.id);
    }
}
