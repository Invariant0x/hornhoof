// ---- The operation fleet_machine (contract/operations.json): read only, for the crew; a machine of the fleet is told with its owner, its
// name and whether it was ended, anything else (an id nobody knows, a computer that is no machine of it) is none. ----

/// The operations answer from the one directory that `register` was given last: the tests that register one take turns.
static TAKING_TURNS: Mutex<()> = Mutex::new(());
fn turn() -> std::sync::MutexGuard<'static, ()> {
    TAKING_TURNS.lock().unwrap_or_else(|e| e.into_inner())
}

fn told_of(source: &Shared, id: &str) -> Option<fleet::Found> {
    source.fleet_machine(id).unwrap()
}

#[test]
fn a_machine_of_the_fleet_is_told_with_its_owner_and_its_name_and_is_not_revoked() {
    let root = Fixture::new();
    let source = root.source();
    let [a, _, c] = stocked(&source);
    assert_eq!(
        told_of(&source, &a),
        Some(fleet::Found {
            owner: "alice".into(),
            name: "alice-a".into(),
            revoked: false
        })
    );
    assert_eq!(
        told_of(&source, &c).map(|found| found.owner),
        Some("bob".into())
    );
}

#[test]
fn a_machine_that_was_ended_is_still_told_and_is_revoked() {
    let root = Fixture::new();
    let source = root.source();
    let [a, b, _] = stocked(&source);
    let alice = Principal {
        id: "alice".into(),
        name: "alice".into(),
        email: String::new(),
        owner: false,
    };
    source.update(|book| book.fleet.revoke(&alice, &a)).unwrap();
    let found = told_of(&source, &a).expect("an ended machine is still the fleet's");
    assert!(found.revoked);
    assert_eq!(found.owner, "alice");
    assert!(!told_of(&source, &b).unwrap().revoked);
    // An ended computer runs nothing for anybody; one not heard from since the start cannot say.
    assert_eq!(source.holds_turn(&a, "a1").unwrap(), Some(false));
    assert_eq!(source.holds_turn(&b, "a1").unwrap(), None);
}

#[test]
fn the_operation_answers_with_three_fields_or_null_and_refuses_what_is_not_an_id() {
    let _turn = turn();
    let root = Fixture::new();
    let source = root.source();
    let [a, _, _] = stocked(&source);
    register(&source);
    let who = Principal {
        id: "captain".into(),
        name: "Captain".into(),
        email: String::new(),
        owner: true,
    };
    let ask = |input: Value| operations::handle(&who, "fleet_machine", input);
    assert_eq!(
        ask(json!({"id": a})),
        Ok(json!({"owner": "alice", "name": "alice-a", "revoked": false}))
    );
    assert_eq!(ask(json!({"id": "f".repeat(64)})), Ok(Value::Null));
    for bad in [json!({}), json!({"id": ""}), json!({"id": 7}), json!(null)] {
        assert_eq!(
            ask(bad),
            Err(app_platform::operations::OperationError::Invalid("id"))
        );
    }
    assert_eq!(
        operations::handle(&who, "list_all", json!({})),
        Err(app_platform::operations::OperationError::UnknownOperation)
    );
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
            "fleet_machine",
            "fleet_machines",
            "holds_turn",
            "models",
            "usage"
        ]
    );
    // The lookups, the usage and the models are the crew's, on behalf of a person, and the duty engineer (F73) reads the list; whether a
    // computer runs a turn is the inbox's question; no service account is let into them.
    for (operation, callers) in [
        ("fleet_machine", json!(["shared/crew"])),
        (
            "fleet_machines",
            json!(["shared/crew", "shared/operations"]),
        ),
        ("holds_turn", json!(["shared/inbox"])),
        ("models", json!(["shared/crew"])),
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
    let alice = Principal {
        id: "alice".into(),
        name: "alice".into(),
        email: String::new(),
        owner: false,
    };
    source.update(|book| book.fleet.revoke(&alice, &a)).unwrap();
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
fn a_fleet_that_cannot_be_told_is_an_error_of_both_operations_and_not_an_empty_answer() {
    let machine = "a".repeat(64);
    assert_eq!(listed_in(None), Err(OperationError::Internal));
    assert_eq!(found_in(None, &machine), Err(OperationError::Internal));
    let root = Fixture::new();
    let source = root.source();
    assert_eq!(listed_in(Some(source.clone())), Ok(json!([])));
    assert_eq!(found_in(Some(source.clone()), &machine), Ok(Value::Null));
    // A book that cannot be read: its lock is left poisoned.
    let poisoned = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        source.read::<()>(|_| panic!("the book is left poisoned"))
    }));
    assert!(poisoned.is_err());
    assert_eq!(
        listed_in(Some(source.clone())),
        Err(OperationError::Internal)
    );
    assert_eq!(
        found_in(Some(source), &machine),
        Err(OperationError::Internal)
    );
}
