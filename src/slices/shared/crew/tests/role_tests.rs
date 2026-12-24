//! The role of an agent. An agent whose role is blank is not bound (`seat.rs`), so no write of the crew makes one.
use super::*;
use serde_json::json;

const WORD: &str = "Укажите роль сотрудника";

fn owner() -> Principal {
    Principal {
        id: "captain".into(),
        name: "Captain".into(),
        email: String::new(),
        owner: true,
    }
}
/// A crew of the owner and one agent with this role.
fn crew(role: &str) -> Value {
    json!({
        "members": [
            {"id": "captain", "name": "Captain", "role": "Owner", "kind": "human"},
            {"id": "ada", "name": "Ada", "role": role, "kind": "agent"}
        ],
        "machines": [],
        "subscriptions": []
    })
}
/// What a write of `value` over `old` is refused with; `None` when it is taken.
fn refusal(old: &Value, value: Value) -> Option<&'static str> {
    save(&owner(), old, value).err()
}

#[test]
fn a_new_agent_with_a_blank_role_is_refused() {
    let mut old = crew("Analyst");
    old["members"].as_array_mut().unwrap().pop();
    for role in ["", "  \n"] {
        assert_eq!(refusal(&old, crew(role)), Some(WORD), "{role:?}");
        assert_eq!(refusal(&Value::Null, crew(role)), Some(WORD), "{role:?}");
    }
}

#[test]
fn the_role_of_an_agent_cannot_be_cleared() {
    for role in ["", "  \n"] {
        assert_eq!(
            refusal(&crew("Analyst"), crew(role)),
            Some(WORD),
            "{role:?}"
        );
    }
}

#[test]
fn an_agent_that_had_a_blank_role_does_not_block_other_edits() {
    let old = crew("");
    let mut value = old.clone();
    value["members"][0]["role"] = json!("Captain");
    let saved = save(&owner(), &old, value).unwrap().value;
    assert_eq!(saved["members"][0]["role"], "Captain");
    assert_eq!(saved["members"][1]["role"], "");
}

#[test]
fn an_agent_with_a_blank_role_can_be_given_one() {
    assert_eq!(refusal(&crew(""), crew("Analyst")), None);
}

#[test]
fn a_human_may_have_a_blank_role() {
    let old = crew("Analyst");
    let mut value = old.clone();
    value["members"][0]["role"] = json!("");
    assert_eq!(refusal(&old, value), None);
}
