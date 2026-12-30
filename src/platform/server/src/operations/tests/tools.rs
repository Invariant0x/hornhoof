use super::*;

fn owner(principal: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    Ok(match op {
        "for_officer" => serde_json::json!({ "shown": input["agent"] == "officer" }),
        _ => serde_json::json!({ "done": format!("{} {} {input}", principal.id, op) }),
    })
}

fn service() -> Service {
    Service::new(
        owner,
        r#"{
          "say": {"callers": ["shared/alpha"], "tool": {"description": "Says.", "input": {"type": "object"}}},
          "hire": {"callers": ["shared/alpha"], "tool": {"description": "Hires.", "input": {"type": "object"}, "shown": "for_officer", "secret": true}},
          "for_officer": {"callers": ["shared/alpha"]},
          "plain": {"callers": ["shared/alpha"]}
        }"#,
    )
}

fn names(agent: &str) -> Vec<String> {
    let listed = shown_in([&service()].into_iter(), agent);
    let name = |tool: &Value| tool["name"].as_str().unwrap().to_owned();
    listed.iter().map(name).collect()
}

#[test]
fn a_tool_is_listed_to_whom_its_owner_says() {
    assert_eq!(names("mira"), ["say"]);
    assert_eq!(names("officer"), ["hire", "say"]);
}

#[test]
fn a_tool_that_gives_out_a_secret_is_listed_as_one() {
    let listed = shown_in([&service()].into_iter(), "officer");
    assert_eq!(listed[0]["secret"], true);
    assert_eq!(listed[1]["secret"], false);
}

#[test]
fn the_server_says_who_asks_and_no_argument_does() {
    let claimed = serde_json::json!({ "agent": "captain", "text": "hi" });
    let said = use_in([&service()].into_iter(), "mira", "say", claimed).unwrap();
    assert_eq!(
        said["done"],
        r#"crew:mira say {"agent":"mira","text":"hi"}"#
    );
}

#[test]
fn an_operation_that_is_no_tool_is_not_called() {
    for name in ["plain", "for_officer", "none"] {
        let asked = use_in(
            [&service()].into_iter(),
            "mira",
            name,
            serde_json::json!({}),
        );
        assert_eq!(asked, Err(OperationError::UnknownOperation), "{name}");
    }
}

#[test]
fn a_hidden_tool_is_refused_by_its_name_too() {
    let call = |agent| {
        use_in(
            [&service()].into_iter(),
            agent,
            "hire",
            serde_json::json!({}),
        )
    };
    assert_eq!(call("mira"), Err(OperationError::Forbidden));
    assert!(call("officer").is_ok());
}
