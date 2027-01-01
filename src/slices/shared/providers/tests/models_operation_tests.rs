use super::super::operations::handle;
use app_core::access::Principal;
use app_platform::operations::OperationError;
use serde_json::json;

#[test]
fn a_profile_the_core_does_not_know_names_no_models() {
    let crew = Principal {
        id: "crew:crew".into(),
        name: "crew".into(),
        email: String::new(),
        owner: false,
    };
    assert_eq!(
        handle(&crew, "models", json!({})),
        Err(OperationError::Invalid("profileId"))
    );
    assert_eq!(
        handle(&crew, "models", json!({ "profileId": "nobody" })),
        Ok(json!({ "models": [], "available": false }))
    );
}
