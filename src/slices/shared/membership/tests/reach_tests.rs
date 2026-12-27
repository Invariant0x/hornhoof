//! F90/F89 §10–§11: who may write to whom is one rule of membership (`may_reach`,
//! `reachable`), asked by telegram and slack instead of keeping copies. The answer comes from the records
//! of the moment: the account (membership), the agents (crew), the departments (`roster`).
use super::super::operations::reach::{Company, may_reach, reachable};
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

/// Crew: kai is the first officer, gone is excluded; kai and dev work on Bo's subscriptions (kai on a reserve of
/// the captain's now), ops on Cy's, mira on the captain's.
fn company() -> Company {
    let members = json!([
        {"id": "mira", "name": "Мира", "kind": "agent", "subscriptionId": "ana"},
        {"id": "kai", "name": "Кай", "kind": "agent", "subscriptionId": "ana", "boundSubscriptionId": "bo"},
        {"id": "dev", "name": "Дев", "kind": "agent", "subscriptionId": "bo"},
        {"id": "ops", "name": "Опс", "kind": "agent", "subscriptionId": "cy"},
        {"id": "gone", "name": "Ушёл", "kind": "agent", "subscriptionId": "bo", "excluded": {"at": 1}},
        {"id": "member-1", "name": "Bo", "kind": "human"}
    ]);
    let subscriptions = json!([
        {"id": "ana", "ownerId": "captain"},
        {"id": "bo", "ownerId": "member-1"},
        {"id": "cy", "ownerId": "member-2"}
    ]);
    let roster = json!([
        {"id": "eng", "name": "Инженерия", "agentIds": ["ops"], "personIds": ["member-1"]},
        {"id": "ops", "name": "Эксплуатация", "agentIds": ["ops"], "personIds": ["member-2"]}
    ]);
    let rows = |v: &Value| v.as_array().unwrap().clone();
    Company::from_records(&rows(&members), &rows(&subscriptions), &roster, Some("kai"))
}

fn yes() -> Value {
    json!({"allowed": true})
}

fn no(reason: &str) -> Value {
    json!({"allowed": false, "reason": reason})
}

#[test]
fn the_owner_reaches_every_agent_and_a_person_their_own() {
    let (doc, c) = (team(), company());
    let captain = member(Some(&doc), "captain");
    let bo = member(Some(&doc), "member-1");
    // The owner reaches every active agent, in a department or not.
    assert_eq!(may_reach(captain.as_ref(), "ops", &c), yes());
    assert_eq!(may_reach(captain.as_ref(), "mira", &c), yes());
    // A person reaches their own, one on a reserve included.
    assert_eq!(may_reach(bo.as_ref(), "kai", &c), yes());
    assert_eq!(may_reach(bo.as_ref(), "dev", &c), yes());
}

#[test]
fn inactive_another_persons_and_an_unknown_agent_are_refused_with_a_reason() {
    let (doc, c) = (team(), company());
    let bo = member(Some(&doc), "member-1");
    // A department shared with an agent gives no talk of one's own with it.
    assert_eq!(may_reach(bo.as_ref(), "ops", &c), no("not_yours"));
    assert_eq!(may_reach(bo.as_ref(), "mira", &c), no("not_yours"));
    // An excluded agent is unknown even to its person; so is a made-up id.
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
    assert_eq!(
        reachable(bo.as_ref(), &c),
        json!({"agents": [], "groups": []})
    );
}

#[test]
fn reachable_names_what_the_rule_allows() {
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
    // The orchestrator is offered only to one who may write to it.
    let cy = member(Some(&doc), "member-2");
    assert_eq!(reachable(cy.as_ref(), &c)["orchestrator"], Value::Null);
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
