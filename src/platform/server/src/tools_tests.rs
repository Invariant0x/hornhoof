use super::*;

#[test]
fn a_refusal_is_told_as_a_failed_call() {
    let done = told(Ok(json!({ "done": "Hired." })));
    assert_eq!(done, Ok("Hired.".to_owned()));
    let refused = told(Ok(json!({ "refused": "A role is needed." })));
    assert_eq!(refused, Err("A role is needed.".to_owned()));
    assert!(told(Err(OperationError::Internal)).is_err());
}

#[test]
fn an_argument_loses_its_secrets_before_an_owner_hears_it_and_names_no_caller() {
    let secret = "sk-ant-oat01-abcdefghijklmnopqrstuvwxyz";
    let said = json!({ "to": ["mira"], "text": format!("key {secret}"), "n": 2 });
    let got = cleaned(&said, &[]).unwrap();
    assert!(!got.to_string().contains(secret), "{got}");
    assert_eq!(got["to"][0], "mira");
    assert_eq!(got["n"], 2);
    for name in ["agent", "from"] {
        let claimed = json!({ name: "captain" });
        assert!(cleaned(&claimed, &[]).is_err(), "{name}");
    }
}

#[test]
fn an_excluded_agent_does_nothing_more() {
    app_core::exclusion::publish_excluded(["gone".to_owned()].into());
    let of = |agent| answer(agent, "no_such_tool", &json!({})).unwrap_err();
    assert_eq!(of("gone"), "You may not do this.");
    assert_eq!(of("mira"), "There is no such tool.");
}
