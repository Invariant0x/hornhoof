//! F90/F89 §10–§11: who may write to whom is one rule of membership (`may_reach`, `may_join`,
//! `reachable`), asked by telegram and slack instead of keeping copies. The answer comes from the records
//! of the moment: the account (membership), the agents and roles (crew), the departments (`roster`).
use super::super::operations::reach::{Company, may_join, may_reach, reachable};
use super::*;
use app_platform::operations::OperationError;

fn team() -> Membership {
    serde_json::from_value(json!({
        "accounts": [
            {"id": "captain", "name": "Ana", "email": "ana@example.test"},
            {"id": "member-1", "name": "Bo", "email": "bo@example.test"},
            {"id": "member-2", "name": "Cy", "email": "cy@example.test"}
        ],
        "invitations": []
    }))
    .unwrap()
}

/// The team without member-1, as after the owner removed that person.
fn team_without_bo() -> Membership {
    serde_json::from_value(json!({
        "accounts": [
            {"id": "captain", "name": "Ana", "email": "ana@example.test"},
            {"id": "member-2", "name": "Cy", "email": "cy@example.test"}
        ],
        "invitations": []
    }))
    .unwrap()
}

/// Crew: crew names kai the first officer, gone is excluded.
fn company() -> Company {
    let members = json!([
        {"id": "mira", "name": "Мира", "role": "Navigator", "kind": "agent"},
        {"id": "kai", "name": "Кай", "role": " Orchestrator ", "kind": "agent"},
        {"id": "dev", "name": "Дев", "role": "Engineer", "kind": "agent"},
        {"id": "ops", "name": "Опс", "role": "SRE", "kind": "agent"},
        {"id": "gone", "name": "Ушёл", "role": "Engineer", "kind": "agent", "excluded": {"at": 1}},
        {"id": "member-1", "name": "Bo", "kind": "human"}
    ]);
    let roster = json!([
        {"id": "eng", "name": "Инженерия", "agentIds": ["dev", "gone"], "personIds": ["member-1"]},
        {"id": "ops", "name": "Эксплуатация", "agentIds": ["ops"], "personIds": ["member-2"]}
    ]);
    Company::from_records(members.as_array().unwrap(), &roster, Some("kai"))
}

fn yes() -> Value {
    json!({"allowed": true})
}

fn no(reason: &str) -> Value {
    json!({"allowed": false, "reason": reason})
}

#[test]
fn the_owner_the_orchestrator_and_an_agent_of_ones_own_department_may_be_reached() {
    let (doc, c) = (team(), company());
    let captain = member(Some(&doc), "captain");
    let bo = member(Some(&doc), "member-1");
    // The owner reaches every active agent, in a department or not.
    assert_eq!(may_reach(captain.as_ref(), "ops", &c), yes());
    assert_eq!(may_reach(captain.as_ref(), "mira", &c), yes());
    // Anyone active reaches the orchestrator and the agents of their own departments.
    assert_eq!(may_reach(bo.as_ref(), "kai", &c), yes());
    assert_eq!(may_reach(bo.as_ref(), "dev", &c), yes());
}

#[test]
fn inactive_another_department_and_an_unknown_agent_are_refused_with_a_reason() {
    let (doc, c) = (team(), company());
    let bo = member(Some(&doc), "member-1");
    assert_eq!(may_reach(bo.as_ref(), "ops", &c), no("no_department"));
    assert_eq!(may_reach(bo.as_ref(), "mira", &c), no("no_department"));
    // An excluded agent is unknown even in the person's own department; so is a made-up id.
    assert_eq!(may_reach(bo.as_ref(), "gone", &c), no("unknown_agent"));
    assert_eq!(may_reach(bo.as_ref(), "nobody", &c), no("unknown_agent"));
    // An account the records do not have is inactive, before anything else is looked at.
    let stranger = member(Some(&doc), "member-9");
    assert_eq!(may_reach(stranger.as_ref(), "kai", &c), no("inactive"));
    assert_eq!(may_reach(None, "nobody", &c), no("inactive"));
}

#[test]
fn a_removed_member_is_inactive_at_once_for_every_question() {
    let c = company();
    let before = team();
    assert_eq!(
        may_reach(member(Some(&before), "member-1").as_ref(), "dev", &c),
        yes()
    );
    // The operations read the stored record on every call: the next call after the removal sees it.
    let after = team_without_bo();
    let bo = member(Some(&after), "member-1");
    assert_eq!(may_reach(bo.as_ref(), "dev", &c), no("inactive"));
    assert_eq!(may_reach(bo.as_ref(), "kai", &c), no("inactive"));
    assert_eq!(may_join(bo.as_ref(), "eng", &c), no("inactive"));
    assert_eq!(
        reachable(bo.as_ref(), &c),
        json!({"agents": [], "groups": []})
    );
}

#[test]
fn a_group_is_joined_only_by_the_people_of_its_department_the_owner_included() {
    let (doc, c) = (team(), company());
    let bo = member(Some(&doc), "member-1");
    assert_eq!(may_join(bo.as_ref(), "eng", &c), yes());
    assert_eq!(may_join(bo.as_ref(), "ops", &c), no("not_in_department"));
    assert_eq!(
        may_join(bo.as_ref(), "nope", &c),
        no("unknown_conversation")
    );
    // No exception for the owner: only people of the department.
    let captain = member(Some(&doc), "captain");
    assert_eq!(
        may_join(captain.as_ref(), "eng", &c),
        no("not_in_department")
    );
    assert_eq!(may_join(None, "eng", &c), no("inactive"));
}

#[test]
fn reachable_names_what_the_rule_allows_and_the_orchestrator() {
    let (doc, c) = (team(), company());
    let bo = member(Some(&doc), "member-1");
    assert_eq!(
        reachable(bo.as_ref(), &c),
        json!({
            "agents": [{"id": "kai", "name": "Кай"}, {"id": "dev", "name": "Дев"}],
            "groups": [{"conversation": "group:eng", "name": "Инженерия"}],
            "orchestrator": "kai"
        })
    );
    let captain = member(Some(&doc), "captain");
    assert_eq!(
        reachable(captain.as_ref(), &c),
        json!({
            "agents": [
                {"id": "mira", "name": "Мира"},
                {"id": "kai", "name": "Кай"},
                {"id": "dev", "name": "Дев"},
                {"id": "ops", "name": "Опс"}
            ],
            "groups": [],
            "orchestrator": "kai"
        })
    );
    // Nobody: nothing, not even the orchestrator.
    assert_eq!(reachable(None, &c), json!({"agents": [], "groups": []}));
}

#[test]
fn the_operations_are_declared_and_refuse_a_bad_request() {
    super::super::ensure_catalog();
    let caller = app_platform::documents::crew_principal("slack", "Slack");
    let ask = |op: &str, input: Value| super::super::operations::handle(&caller, op, input);
    for (op, input, field) in [
        ("may_reach", json!({}), "person"),
        ("may_reach", json!({"person": "", "agent": "kai"}), "person"),
        ("may_reach", json!({"person": "member-1"}), "agent"),
        (
            "may_reach",
            json!({"person": "member-1", "agent": 7}),
            "agent",
        ),
        ("may_join", json!({"conversation": "group:eng"}), "person"),
        ("may_join", json!({"person": "member-1"}), "conversation"),
        (
            "may_join",
            json!({"person": "member-1", "conversation": "direct:dev"}),
            "conversation",
        ),
        (
            "may_join",
            json!({"person": "member-1", "conversation": "group:"}),
            "conversation",
        ),
        ("reachable", json!({}), "person"),
        ("reachable", json!({"person": "x".repeat(201)}), "person"),
    ] {
        assert_eq!(
            ask(op, input.clone()),
            Err(OperationError::Invalid(field)),
            "{op} {input}"
        );
    }
}
