//! The crew record and the machines of the fleet (F69 step 3). An agent on a `local` subscription may name a machine of the fleet, and only
//! through the assignment (`assign_in`, called by `/crew/assign` inside `allow_assignment`): the editor's `save_with` keeps the machine of
//! such an agent as the old record has it, and its row. The rule (`fleet_case`) is one for both: a row with an owner, a `local`
//! subscription, a machine the fleet knows, and not an ended one when the machine is new. Every other case is the rule of one machine.
use super::*;
use app_platform::work::{Liveness, MachineOfMember, Refusal, machine_of_member, run_allowed};
use serde_json::json;

fn x() -> String {
    "a".repeat(64)
}
fn y() -> String {
    "b".repeat(64)
}
fn owner() -> Principal {
    Principal {
        id: "captain".into(),
        name: "Captain".into(),
        email: String::new(),
        owner: true,
    }
}
/// The fleet: x belongs to alice, y to bob; `ended` lists the ones that were revoked.
fn fleet_of(ended: &[String]) -> impl Fn(&str) -> Option<Found> + use<> {
    let ended = ended.to_vec();
    move |id| {
        let owner = match id {
            _ if id == x() => "alice",
            _ if id == y() => "bob",
            _ => return None,
        };
        Some(Found {
            owner: owner.into(),
            name: format!("{owner}-machine"),
            revoked: ended.iter().any(|e| e == id),
        })
    }
}
fn nobody(_: &str) -> Option<Found> {
    None
}
/// A crew whose agent ada sits on a `local` subscription; the rows of the machines in `rows` are there.
fn crew(rows: &[(String, &str)], ada_on: Option<&str>) -> Value {
    super::super::ensure_catalog();
    let mut machines = vec![json!({"id":"local","name":"Home","platform":"Linux","online":true})];
    for (id, owner) in rows {
        machines.push(json!({"id": id, "name": format!("{owner}-machine"), "ownerId": owner}));
    }
    let mut ada =
        json!({"id":"ada","name":"Ada","role":"Analyst","kind":"agent","subscriptionId":"sub"});
    if let Some(machine) = ada_on {
        ada["machineId"] = json!(machine);
    }
    json!({
        "members": [
            {"id":"captain","name":"Captain","role":"Owner","kind":"human"},
            {"id":"alice","name":"Alice","role":"Engineer","kind":"human"},
            {"id":"bob","name":"Bob","role":"Engineer","kind":"human"},
            ada
        ],
        "machines": machines,
        "subscriptions": [{"id":"sub","name":"Main","provider":"Claude","ownerId":"captain",
            "machineId":"local","profileId":"p123","enabled":true}]
    })
}
fn both() -> [(String, &'static str); 2] {
    [(x(), "alice"), (y(), "bob")]
}
fn ada(doc: &Value) -> &Value {
    &doc["members"][3]
}
fn row_of<'a>(doc: &'a Value, id: &str) -> Option<&'a Value> {
    doc["machines"]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["id"] == id))
}

#[test]
fn an_agent_on_a_local_subscription_is_assigned_to_a_machine_of_the_fleet_and_the_row_is_written() {
    let old = crew(&[], None);
    let new = assign_in(&old, "ada", Some(&x()), &fleet_of(&[])).unwrap();
    assert_eq!(ada(&new)["machineId"], json!(x()));
    assert_eq!(
        ada(&new)["subscriptionId"],
        "sub",
        "the subscription stays on the server"
    );
    assert_eq!(
        row_of(&new, &x()),
        Some(&json!({"id": x(), "name": "alice-machine", "ownerId": "alice"}))
    );
    // Nothing else changed.
    let mut expected = old.clone();
    expected["members"][3]["machineId"] = json!(x());
    expected["machines"]
        .as_array_mut()
        .unwrap()
        .push(row_of(&new, &x()).unwrap().clone());
    assert_eq!(new, expected);
    // The record that the route writes passes the rule inside the guard, and only inside it.
    let fleet = fleet_of(&[]);
    let expected = Expected {
        member: "ada".into(),
        machine: Some(x()),
        found: fleet(&x()),
    };
    let written =
        allow_assignment(expected, || save_with(&owner(), &old, new.clone(), &fleet)).unwrap();
    assert_eq!(written.value, new);
    let editor = save_with(&owner(), &old, new, &fleet).unwrap();
    assert_eq!(
        ada(&editor.value).get("machineId"),
        None,
        "the editor does not add it"
    );
    // Back on `local`: the machineId is taken off.
    let back = assign_in(&written.value, "ada", None, &fleet).unwrap();
    assert_eq!(ada(&back).get("machineId"), None);
}

#[test]
fn the_rule_of_an_agent_on_the_fleet_wants_a_row_with_an_owner_a_local_subscription_and_a_machine_the_fleet_knows()
 {
    let rows = both();
    let fleet = fleet_of(&[]);
    assert_eq!(
        fleet_case(&crew(&rows, Some(&x())), "ada", &fleet, true),
        Ok(())
    );
    // No row.
    assert!(fleet_case(&crew(&[], Some(&x())), "ada", &fleet, true).is_err());
    // A row without an ownerId (an old row).
    let mut ownerless = crew(&[], Some(&x()));
    ownerless["machines"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id": x(), "name": "alice-machine"}));
    assert!(fleet_case(&ownerless, "ada", &fleet, true).is_err());
    // The fleet does not know the id: a computer of no fleet.
    assert!(fleet_case(&crew(&rows, Some(&x())), "ada", &nobody, true).is_err());
    // The subscription is not on `local`.
    let mut elsewhere = crew(&rows, Some(&x()));
    elsewhere["machines"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"c".repeat(64),"name":"Old","ownerId":"captain"}));
    elsewhere["subscriptions"][0]["machineId"] = json!("c".repeat(64));
    assert!(fleet_case(&elsewhere, "ada", &fleet, true).is_err());
    // An ended machine: refused when the machine is new, not when it is the one the agent had.
    let ended = fleet_of(&[x()]);
    assert!(fleet_case(&crew(&rows, Some(&x())), "ada", &ended, true).is_err());
    assert_eq!(
        fleet_case(&crew(&rows, Some(&x())), "ada", &ended, false),
        Ok(())
    );
}

#[test]
fn the_assignment_refuses_what_the_rule_refuses() {
    // A computer the fleet does not know.
    assert!(assign_in(&crew(&both(), None), "ada", Some(&x()), &nobody).is_err());
    // A subscription that is not on `local`.
    let mut elsewhere = crew(&both(), None);
    elsewhere["machines"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"c".repeat(64),"name":"Old","ownerId":"captain"}));
    elsewhere["subscriptions"][0]["machineId"] = json!("c".repeat(64));
    assert!(assign_in(&elsewhere, "ada", Some(&x()), &fleet_of(&[])).is_err());
    // Nobody of that id, and a person.
    assert!(assign_in(&crew(&both(), None), "ghost", Some(&x()), &fleet_of(&[])).is_err());
    assert!(assign_in(&crew(&both(), None), "alice", Some(&x()), &fleet_of(&[])).is_err());
}

#[test]
fn a_new_assignment_on_a_revoked_machine_is_refused_and_one_from_it_is_not() {
    let rows = both();
    let ended = [x()];
    assert!(assign_in(&crew(&rows, None), "ada", Some(&x()), &fleet_of(&ended)).is_err());
    // N7: from the revoked machine at once to another, and back to `local`.
    let old = crew(&rows, Some(&x()));
    let moved = assign_in(&old, "ada", Some(&y()), &fleet_of(&ended)).unwrap();
    assert_eq!(ada(&moved)["machineId"], json!(y()));
    let freed = assign_in(&old, "ada", None, &fleet_of(&ended)).unwrap();
    assert_eq!(ada(&freed).get("machineId"), None);
}

#[test]
fn an_assignment_that_was_made_stays_valid_in_a_save_after_the_machine_is_revoked() {
    let rows = both();
    let old = crew(&rows, Some(&x()));
    // The editor saves something else while the machine is revoked: nothing about the machine changes, the save passes.
    let mut edited = old.clone();
    edited["members"][3]["role"] = json!("Navigator");
    let saved = save_with(&owner(), &old, edited, &fleet_of(&[x()])).unwrap();
    assert_eq!(ada(&saved.value)["machineId"], json!(x()));
    assert_eq!(ada(&saved.value)["role"], "Navigator");
}

#[test]
fn a_stale_tab_neither_changes_nor_drops_the_machine_of_an_agent_on_the_fleet() {
    let rows = both();
    let stored = crew(&rows, Some(&x()));
    // The tab was opened before the assignment: its agent has no machine, and it saves its edit of the card.
    let mut stale = crew(&[], None);
    stale["members"][3]["role"] = json!("Navigator");
    let saved = save_with(&owner(), &stored, stale, &fleet_of(&[]))
        .unwrap()
        .value;
    assert_eq!(ada(&saved)["machineId"], json!(x()), "not taken off");
    assert_eq!(
        ada(&saved)["role"],
        "Navigator",
        "the rest of the edit is kept"
    );
    assert_eq!(
        row_of(&saved, &x()).map(|row| row["ownerId"].clone()),
        Some(json!("alice")),
        "the row of the machine is kept for the agent that names it"
    );
    // A tab that names another machine does not change it either.
    let mut other = crew(&rows, Some(&y()));
    other["members"][3]["role"] = json!("Navigator");
    let saved = save_with(&owner(), &stored, other, &fleet_of(&[]))
        .unwrap()
        .value;
    assert_eq!(ada(&saved)["machineId"], json!(x()), "not changed");
}

#[test]
fn a_stale_tab_that_names_the_machine_the_owner_just_freed_does_not_put_the_agent_back() {
    let rows = both();
    // In the record: the owner of x took ada off it (x -> local). The tab of the project owner still has ada on x.
    for stored in [crew(&rows, Some("local")), crew(&rows, None)] {
        let mut tab = crew(&rows, Some(&x()));
        tab["members"][3]["role"] = json!("Navigator");
        let saved = save_with(&owner(), &stored, tab, &fleet_of(&[]))
            .unwrap()
            .value;
        assert_eq!(
            ada(&saved).get("machineId"),
            stored["members"][3].get("machineId"),
            "the machine is as the record has it"
        );
        assert_eq!(
            ada(&saved)["role"],
            "Navigator",
            "the rest of the edit is kept"
        );
    }
}

/// The record with another computer and a subscription on it.
fn with_pair(mut doc: Value) -> Value {
    doc["machines"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"c".repeat(64),"name":"Old","ownerId":"captain"}));
    doc["subscriptions"].as_array_mut().unwrap().push(
        json!({"id":"sub-pair","name":"Old","provider":"Claude","ownerId":"captain",
               "machineId":"c".repeat(64),"profileId":"p456","enabled":true}),
    );
    doc
}
const ON_THE_FLEET: &str = "Агент работает на машине парка: сначала снимите его с машины";

#[test]
fn a_tab_does_not_lead_an_agent_off_the_fleet_by_a_subscription_of_an_old_pair() {
    let rows = both();
    // ada was on a subscription of another computer, the owner put her on `local` and the assignment on x; the tab still has her there.
    let stored = with_pair(crew(&rows, Some(&x())));
    let mut tab = with_pair(crew(&rows, Some(&"c".repeat(64))));
    tab["members"][3]["subscriptionId"] = json!("sub-pair");
    assert_eq!(
        save_with(&owner(), &stored, tab, &fleet_of(&[])).map(|c| c.value),
        Err(ON_THE_FLEET)
    );
}

#[test]
fn a_tab_does_not_lead_an_agent_off_the_fleet_by_the_machine_of_her_local_subscription() {
    let rows = both();
    let stored = with_pair(crew(&rows, Some(&x())));
    let mut tab = with_pair(crew(&rows, Some(&"c".repeat(64))));
    tab["subscriptions"][0]["machineId"] = json!("c".repeat(64));
    assert_eq!(
        save_with(&owner(), &stored, tab, &fleet_of(&[])).map(|c| c.value),
        Err(ON_THE_FLEET)
    );
}

#[test]
fn after_the_agent_is_taken_off_the_fleet_the_editor_changes_her_subscription_as_it_did() {
    let rows = both();
    // The record after /crew/assign (x -> local): ada is on `local` with no machine.
    let stored = with_pair(crew(&rows, None));
    let mut tab = with_pair(crew(&rows, Some(&"c".repeat(64))));
    tab["members"][3]["subscriptionId"] = json!("sub-pair");
    let saved = save_with(&owner(), &stored, tab, &fleet_of(&[]))
        .unwrap()
        .value;
    assert_eq!(ada(&saved)["subscriptionId"], "sub-pair");
    assert_eq!(ada(&saved)["machineId"], json!("c".repeat(64)));
}

#[test]
fn an_agent_on_the_fleet_may_move_to_another_local_subscription_in_the_editor() {
    let rows = both();
    let mut stored = crew(&rows, Some(&x()));
    stored["subscriptions"].as_array_mut().unwrap().push(
        json!({"id":"sub-2","name":"Second","provider":"Codex","ownerId":"captain",
               "machineId":"local","profileId":"p789","enabled":true}),
    );
    let mut tab = stored.clone();
    tab["members"][3]["subscriptionId"] = json!("sub-2");
    let saved = save_with(&owner(), &stored, tab, &fleet_of(&[]))
        .unwrap()
        .value;
    assert_eq!(ada(&saved)["subscriptionId"], "sub-2");
    assert_eq!(ada(&saved)["machineId"], json!(x()));
}

#[test]
fn the_rule_of_the_old_pairs_is_the_one_it_was() {
    // Every case: the same answer, and the same words, from `save` and from `save_with` that asks a fleet that knows nothing.
    let pair = "c".repeat(64);
    let mut cases = vec![];
    let mut on_pair = crew(&[], Some(&pair));
    on_pair["machines"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id": pair, "name": "Old", "ownerId": "captain"}));
    on_pair["subscriptions"][0]["machineId"] = json!(pair);
    cases.push(on_pair.clone());
    let mut other = on_pair.clone();
    other["members"][3]["machineId"] = json!("local");
    cases.push(other);
    cases.push(crew(&[], Some("local")));
    cases.push(crew(&[], Some("ghost")));
    cases.push(crew(&[], None));
    for case in cases {
        let was = save(&owner(), &Value::Null, case.clone()).map(|c| c.value);
        let now = save_with(&owner(), &Value::Null, case, &nobody).map(|c| c.value);
        assert_eq!(was, now);
    }
}

#[test]
fn an_agent_with_an_assignment_on_a_revoked_machine_runs_nowhere_after_the_editor_saves() {
    let rows = both();
    let ended = [x()];
    let old = crew(&rows, Some(&x()));
    let mut edited = old.clone();
    edited["members"][3]["role"] = json!("Navigator");
    let saved = save_with(&owner(), &old, edited, &fleet_of(&ended))
        .unwrap()
        .value;
    let snapshot = app_platform::documents::CrewSnapshot {
        members: saved["members"].as_array().unwrap().clone(),
        subscriptions: saved["subscriptions"].as_array().unwrap().clone(),
        locale: None,
    };
    assert_eq!(
        machine_of_member(&snapshot, "ada"),
        MachineOfMember::Machine(x())
    );
    let live = |id: &str| {
        if id == x() {
            Liveness::Revoked
        } else {
            Liveness::Online
        }
    };
    assert_eq!(
        run_allowed(&snapshot, "ada", &MachineOfMember::Machine(x()), live),
        Err(Refusal::Revoked)
    );
    // Nowhere else: on this installation it is a foreign agent, and the platform does not move it there.
    assert_eq!(
        run_allowed(&snapshot, "ada", &MachineOfMember::Local, live),
        Err(Refusal::Foreign)
    );
}

fn alice() -> Principal {
    Principal {
        id: "alice".into(),
        name: "Alice".into(),
        email: String::new(),
        owner: false,
    }
}
fn freeing() -> Expected {
    Expected {
        member: "ada".into(),
        machine: None,
        found: None,
    }
}

#[test]
fn under_the_guard_the_record_is_the_old_one_with_that_one_assignment_and_nothing_else() {
    let rows = both();
    let old = crew(&rows, Some(&x()));
    let freed = assign_in(&old, "ada", None, &fleet_of(&[])).unwrap();
    // Taking ada off x: only her machineId changes, and that is written.
    let saved = allow_assignment(freeing(), || {
        save_with(&owner(), &old, freed.clone(), &nobody)
    })
    .unwrap();
    assert_eq!(saved.value, freed);
    // Any other difference, in her own card, in another member's, in the machines or in the subscriptions: refused.
    let changes: [fn(&mut Value); 4] = [
        |doc| doc["members"][3]["role"] = json!("Navigator"),
        |doc| doc["members"][2]["role"] = json!("Navigator"),
        |doc| doc["machines"][0]["name"] = json!("Elsewhere"),
        |doc| doc["subscriptions"][0]["enabled"] = json!(false),
    ];
    for change in changes {
        let mut more = freed.clone();
        change(&mut more);
        let refused = allow_assignment(freeing(), || {
            save_with(&owner(), &old, more, &nobody).map(|c| c.value)
        });
        assert!(refused.is_err());
    }
    // Another agent's machine, or another machine than the one the route checked: refused.
    let mut other = freed.clone();
    other["members"][3]["machineId"] = json!(y());
    let refused = allow_assignment(freeing(), || {
        save_with(&owner(), &old, other, &nobody).map(|c| c.value)
    });
    assert!(refused.is_err());
}

#[test]
fn under_the_guard_too_a_member_who_is_not_the_owner_writes_nothing() {
    let rows = both();
    let old = crew(&rows, Some(&x()));
    let freed = assign_in(&old, "ada", None, &fleet_of(&[])).unwrap();
    assert_eq!(
        allow_assignment(freeing(), || {
            save_with(&alice(), &old, freed.clone(), &nobody).map(|c| c.value)
        }),
        Err("Изменить экипаж может владелец")
    );
}

#[test]
fn outside_the_guard_a_member_who_is_not_the_owner_writes_nothing() {
    let rows = both();
    let old = crew(&rows, Some(&x()));
    let freed = assign_in(&old, "ada", None, &fleet_of(&[])).unwrap();
    assert_eq!(
        save_with(&alice(), &old, freed, &fleet_of(&[])).map(|c| c.value),
        Err("Изменить экипаж может владелец")
    );
}

#[test]
fn under_the_guard_the_answer_of_the_fleet_is_the_one_the_route_got_and_the_fleet_is_not_asked_again()
 {
    let rows = both();
    let old = crew(&rows, None);
    let live = fleet_of(&[]);
    let placed = assign_in(&old, "ada", Some(&x()), &live).unwrap();
    // The route was told x is a machine of the fleet: the rule takes that, and `nobody` is what it would be asked otherwise.
    let told = Expected {
        member: "ada".into(),
        machine: Some(x()),
        found: live(&x()),
    };
    let saved =
        allow_assignment(told, || save_with(&owner(), &old, placed.clone(), &nobody)).unwrap();
    assert_eq!(saved.value, placed);
    // The route was told it is ended: the rule refuses what the route would not have written.
    let ended = Expected {
        member: "ada".into(),
        machine: Some(x()),
        found: fleet_of(&[x()])(&x()),
    };
    assert!(
        allow_assignment(ended, || {
            save_with(&owner(), &old, placed.clone(), &live).map(|c| c.value)
        })
        .is_err()
    );
}
