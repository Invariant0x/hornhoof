//! What the slice makes of the answers of membership: a refusal is a no, no answer is a wait.

use super::super::{
    engine::Verdict,
    live::{agent_from, reach_of, verdict},
    model::{App, State},
};
use app_platform::operations::OperationError;
use serde_json::{Value, json};

#[test]
fn a_right_is_allowed_denied_or_waits_as_membership_answers() {
    assert_eq!(verdict(Ok(json!({ "allowed": true }))), Verdict::Allowed);
    assert_eq!(
        verdict(Ok(
            json!({ "allowed": false, "reason": "not_in_department" })
        )),
        Verdict::Denied("not_in_department".into())
    );
    assert_eq!(
        verdict(Ok(json!({}))),
        Verdict::Denied("not_allowed".into())
    );
}

#[test]
fn a_refusal_of_the_question_or_the_asker_is_a_no_and_not_a_wait() {
    for error in [
        OperationError::Invalid("unknown_person"),
        OperationError::Forbidden,
    ] {
        assert_eq!(verdict(Err(error)), Verdict::Denied("not_allowed".into()));
    }
}

#[test]
fn no_answer_at_all_is_a_wait() {
    for error in [
        OperationError::UnknownOwner,
        OperationError::UnknownOperation,
        OperationError::Internal,
    ] {
        assert_eq!(verdict(Err(error)), Verdict::Unavailable);
    }
}

#[test]
fn what_a_person_may_reach_follows_the_answer_and_a_refusal_is_nothing() {
    let answer = json!({
        "agents": [{ "id": "mira", "name": "Mira" }],
        "groups": [{ "conversation": "group:ops", "name": "Ops" }],
        "orchestrator": "mira"
    });
    let reach = reach_of(Ok(answer)).unwrap_or_default();
    assert_eq!(reach.agents, [("mira".to_owned(), "Mira".to_owned())]);
    assert_eq!(reach.groups, [("group:ops".to_owned(), "Ops".to_owned())]);
    assert_eq!(reach.orchestrator.as_deref(), Some("mira"));
    for error in [
        OperationError::Invalid("unknown_person"),
        OperationError::Forbidden,
    ] {
        assert_eq!(reach_of(Err(error)), Some(Default::default()));
    }
    for error in [
        OperationError::UnknownOwner,
        OperationError::UnknownOperation,
        OperationError::Internal,
    ] {
        assert_eq!(reach_of(Err(error)), None);
    }
    assert!(reach_of(Ok(Value::Null)).is_some_and(|r| r.agents.is_empty()));
}

#[test]
fn an_agent_whose_subscription_is_off_still_takes_letters() {
    let members =
        [json!({"id": "ada", "kind": "agent", "name": "Ada", "subscriptionId": "sub-ada"})];
    let off = [json!({"id": "sub-ada", "enabled": false, "profileId": "p", "machineId": "m"})];
    let agent = agent_from(&members, &off, "ada");
    assert!(agent.is_some_and(|a| a.binding["subscriptionId"] == "sub-ada"));
}

#[test]
fn another_workspace_needs_the_owners_consent_anew() {
    let mut state = State::default();
    state.set_app(
        App {
            team_id: "T1".into(),
            ..Default::default()
        },
        1,
    );
    state.consent.send = true;
    state.set_app(
        App {
            team_id: "T2".into(),
            ..Default::default()
        },
        2,
    );
    assert!(!state.consent.send);
}
