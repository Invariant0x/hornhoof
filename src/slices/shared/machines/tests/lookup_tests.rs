// ---- The operations of this slice (contract/operations.json): read only. ----

/// The operations answer from the one directory that `register` was given last: the tests that register one take turns.
static TAKING_TURNS: Mutex<()> = Mutex::new(());
fn turn() -> std::sync::MutexGuard<'static, ()> {
    TAKING_TURNS.lock().unwrap_or_else(|e| e.into_inner())
}

#[test]
fn a_machine_that_was_ended_runs_no_turn_and_one_not_heard_from_cannot_say() {
    let root = Fixture::new();
    let source = root.source();
    let [a, b, _] = stocked(&source);
    source.update(|book| book.fleet.revoke(&a)).unwrap();
    assert_eq!(source.holds_turn(&a, "a1").unwrap(), Some(false));
    assert_eq!(source.holds_turn(&b, "a1").unwrap(), None);
}

#[test]
fn only_the_crew_asks_of_machines_and_no_service_account_is_let_in() {
    let contract: Value =
        serde_json::from_str(include_str!("../contract/operations.json")).unwrap();
    let mut asked = contract
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect::<Vec<_>>();
    asked.sort();
    assert_eq!(
        asked,
        [
            "fleet_machines",
            "holds_turn",
            "models",
            "program",
            "turn_outcome",
            "usage"
        ]
    );
    // The usage and the models are the crew's, on behalf of a person; the duty engineer (F73) reads the list, and the
    // crew does for a person's own computers, assignments for the tasks of a computer put out; whether a computer runs a turn, how it ended and what the core's program there says are the inbox's questions; no service account is let into them.
    for (operation, callers) in [
        (
            "fleet_machines",
            json!(["shared/operations", "shared/crew", "shared/assignments"]),
        ),
        ("holds_turn", json!(["shared/inbox"])),
        ("models", json!(["shared/crew"])),
        ("program", json!(["shared/inbox"])),
        ("turn_outcome", json!(["shared/inbox"])),
        ("usage", json!(["shared/crew"])),
    ] {
        assert_eq!(contract[operation]["callers"], callers);
        assert_eq!(contract[operation]["serviceActors"], Value::Null);
    }
    let who = Principal {
        id: "phones".into(),
        name: "Phones".into(),
        email: String::new(),
        owner: false,
    };
    // Every operation of the contract has its handler, and what phones is told instead of asking has none.
    for operation in asked {
        assert_ne!(
            operations::handle(&who, &operation, json!({})),
            Err(app_platform::operations::OperationError::UnknownOperation),
            "{operation}"
        );
    }
    for gone in ["hardware_key", "phones_of", "machine_state", "phone_order"] {
        assert_eq!(
            operations::handle(&who, gone, json!({"machine": "a".repeat(64)})),
            Err(app_platform::operations::OperationError::UnknownOperation),
            "{gone}"
        );
    }
}

#[test]
fn every_machine_of_the_fleet_is_listed_the_ended_ones_too_and_nothing_else_is_told() {
    let _turn = turn();
    let root = Fixture::new();
    let source = root.source();
    let [a, b, c] = stocked(&source);
    source.update(|book| book.fleet.revoke(&a)).unwrap();
    register(&source);
    let who = Principal {
        id: "captain".into(),
        name: "Captain".into(),
        email: String::new(),
        owner: true,
    };
    let told = operations::handle(&who, "fleet_machines", json!({})).unwrap();
    assert_eq!(
        told,
        json!([
            {"id": a, "name": "alice-a", "owner": "alice", "revoked": true},
            {"id": b, "name": "alice-b", "owner": "alice", "revoked": false},
            {"id": c, "name": "bob-c", "owner": "bob", "revoked": false}
        ])
    );
    for row in told.as_array().unwrap() {
        assert_eq!(row.as_object().unwrap().len(), 4, "no other field is told");
    }
}

#[test]
fn a_fleet_without_machines_is_an_empty_list() {
    let _turn = turn();
    let root = Fixture::new();
    let source = root.source();
    register(&source);
    let who = Principal {
        id: "captain".into(),
        name: "Captain".into(),
        email: String::new(),
        owner: true,
    };
    assert_eq!(
        operations::handle(&who, "fleet_machines", json!({})),
        Ok(json!([]))
    );
}

// ---- A list that cannot be read is an error, not an empty one: the screen and the crew would take the empty one as true. ----

#[test]
fn a_fleet_that_cannot_be_told_is_an_error_and_not_an_empty_answer() {
    assert_eq!(listed_in(None), Err(OperationError::Internal));
    let root = Fixture::new();
    let source = root.source();
    assert_eq!(listed_in(Some(source.clone())), Ok(json!([])));
    // A book that cannot be read: its lock is left poisoned.
    let poisoned = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        source.read::<()>(|_| panic!("the book is left poisoned"))
    }));
    assert!(poisoned.is_err());
    assert_eq!(listed_in(Some(source)), Err(OperationError::Internal));
}
