//! F89 port M1 (`handoff20/agents/f89-contract.md` §6): other slices ask whether a person still belongs to
//! the project through the operation `person` of shared/membership, never by reading its private record.
use super::*;
use app_platform::operations::OperationError;
use serde_json::Value;

fn team() -> Membership {
    serde_json::from_value(json!({
        "accounts": [
            {"id": "captain", "name": "Ana", "email": "ana@example.test"},
            {"id": "member-1", "name": "Bo", "email": "bo@example.test"}
        ],
        "invitations": []
    }))
    .unwrap()
}

#[test]
fn person_is_an_operation_other_slices_call_and_it_refuses_a_bad_request() {
    super::super::ensure_catalog();
    let caller = app_platform::documents::crew_principal("telegram", "Telegram");
    let ask = |op: &str, input: Value| super::super::operations::handle(&caller, op, input);
    assert_eq!(
        app_platform::operations::call(
            "shared/membership",
            &caller,
            "person",
            json!({"id": "captain"}),
            super::super::resources()
        ),
        Err(OperationError::Forbidden),
        "the account alone cannot stand in for another caller"
    );
    for bad in [
        json!({}),
        json!({"id": ""}),
        json!({"id": 7}),
        json!({"id": "x".repeat(201)}),
    ] {
        assert_eq!(
            ask("person", bad.clone()),
            Err(OperationError::Invalid("id")),
            "{bad}"
        );
    }
    assert_eq!(
        ask("people", json!({"id": "captain"})),
        Err(OperationError::UnknownOperation)
    );
}

#[test]
fn a_member_is_found_by_id_only_and_the_captain_is_the_owner() {
    let doc = team();
    let captain = member(Some(&doc), "captain").unwrap();
    assert_eq!((captain.name.as_str(), captain.owner), ("Ana", true));
    let bo = member(Some(&doc), "member-1").unwrap();
    assert_eq!((bo.name.as_str(), bo.owner), ("Bo", false));
    // Unknown or removed, and a project without a record yet: nobody.
    assert_eq!(member(Some(&doc), "member-2"), None);
    assert_eq!(member(None, "captain"), None);
    // Never by name or email.
    assert_eq!(member(Some(&doc), "bo@example.test"), None);
    assert_eq!(member(Some(&doc), "Bo"), None);
}
