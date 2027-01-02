use super::*;
use app_platform::operations::{tools, use_tool};
use std::cell::RefCell;

fn aboard() -> Value {
    json!({ "firstOfficer": "nina", "members": [
        { "id": "nina", "name": "Nina", "kind": "agent" },
        { "id": "mark", "name": "Mark", "kind": "agent", "skills": ["ops-task-watch"] },
        { "id": "gone", "name": "Gone", "kind": "agent", "skills": ["ops-task-watch"], "excluded": { "at": 1 } },
        { "id": "anna", "name": "Anna", "kind": "agent", "skills": ["summary"] },
        { "id": "far-1", "name": "José", "kind": "agent", "machineId": "0a".repeat(32) },
    ] })
}

fn at_rest(text: &str) -> Value {
    json!({ "text": text, "state": "at_rest", "since": 60_000, "why": "client" })
}

/// What the function says to Mark at the eleventh minute, and what shared/terminals was asked. `seen` is what that
/// answers; with `allowed: false` in it a member's letter is at work.
fn used(op: &str, mut input: Value, seen: Value) -> (Value, Vec<(String, Value)>) {
    let asked = RefCell::new(Vec::new());
    input["agent"] = json!("mark");
    let said = answer(&aboard(), op, &input, 660_000, &|op, input| {
        if op == "may" {
            assert_eq!(input, json!({}));
            return Ok(json!({ "allowed": seen["allowed"] != false }));
        }
        asked.borrow_mut().push((op.to_owned(), input));
        Ok(seen.clone())
    });
    (said.unwrap(), asked.into_inner())
}

#[test]
fn the_whole_screen_comes_with_its_time() {
    let screen = format!("{}[ ] I accept", "line\n".repeat(200));
    let (said, asked) = used("look_terminal", json!({ "who": "Anna" }), at_rest(&screen));
    assert_eq!(
        said["done"],
        format!("at_rest for 10 minutes, client\n\n{screen}")
    );
    assert_eq!(asked, [("screen".into(), json!({ "agent": "anna" }))]);
}

#[test]
fn words_and_a_key_reach_the_terminal_that_was_named_on_any_computer() {
    for (who, agent) in [("anna", "anna"), ("josé", "far-1"), ("far-1", "far-1")] {
        let input = json!({ "who": who, "text": "yes", "key": "Enter" });
        let (said, asked) = used("type_terminal", input, json!({ "screen": at_rest("Done") }));
        let typed = json!({ "agent": agent, "text": "yes", "key": "Enter" });
        assert_eq!(asked, [("type".into(), typed)]);
        assert_eq!(said["done"], "at_rest for 10 minutes, client\n\nDone");
    }
}

#[test]
fn a_terminal_that_is_shut_or_out_of_reach_is_said_so() {
    let shut = json!({ "state": "shut", "since": 60_000, "why": "client" });
    let (said, _) = used("look_terminal", json!({ "who": "anna" }), shut);
    assert_eq!(said, json!({ "done": "shut for 10 minutes, client\n\n" }));

    let away = json!({ "refused": { "code": "away", "why": "Its computer does not answer." } });
    for op in ["look_terminal", "type_terminal"] {
        let (said, _) = used(op, json!({ "who": "far-1", "key": "Esc" }), away.clone());
        assert_eq!(said, json!({ "refused": "Its computer does not answer." }));
    }
}

#[test]
fn nobody_is_asked_about_somebody_who_is_not_aboard() {
    for who in ["Gone", "Stranger"] {
        let (said, asked) = used(
            "type_terminal",
            json!({ "who": who, "key": "Esc" }),
            Value::Null,
        );
        assert!(said["refused"].as_str().unwrap().contains(who));
        assert!(asked.is_empty());
    }
}

#[test]
fn a_members_word_opens_no_terminal() {
    for op in ["look_terminal", "type_terminal"] {
        let (said, asked) = used(
            op,
            json!({ "who": "anna", "key": "Esc" }),
            json!({ "allowed": false }),
        );
        assert_eq!(
            said,
            json!({ "refused": "A member asked, and this is the captain's." })
        );
        assert!(asked.is_empty());
    }
}

#[test]
fn only_the_dispatcher_and_the_first_officer_have_the_two_functions() {
    for (agent, shown) in [
        ("nina", true),
        ("mark", true),
        ("gone", false),
        ("anna", false),
    ] {
        let said = answer(
            &aboard(),
            "on_watch",
            &json!({ "agent": agent }),
            0,
            &|_, _| unreachable!(),
        );
        assert_eq!(said, Ok(json!({ "shown": shown })), "{agent}");
    }

    super::super::ensure_catalog();
    for name in ["look_terminal", "type_terminal"] {
        assert!(tools("somebody").iter().all(|tool| tool["name"] != name));
        let asked = use_tool("somebody", name, json!({ "who": "anna", "key": "Esc" }));
        assert_eq!(asked, Err(OperationError::Forbidden));
    }
}

#[test]
fn a_zero_since_leaves_out_the_minutes() {
    let cases = [
        (
            "look_terminal",
            json!({ "agent": "mark", "who": "anna" }),
            json!({ "state": "shut", "since": 0 }),
            json!({ "done": "shut\n\n" }),
        ),
        (
            "look_terminal",
            json!({ "agent": "mark", "who": "anna" }),
            json!({ "text": "line\n> ", "state": "at_rest", "since": 0, "why": "question" }),
            json!({ "done": "at_rest, question\n\nline\n> " }),
        ),
        (
            "type_terminal",
            json!({ "agent": "mark", "who": "anna", "text": "yes", "key": "Enter" }),
            json!({ "screen": { "text": "Done", "state": "at_rest", "since": 0 } }),
            json!({ "done": "at_rest\n\nDone" }),
        ),
    ];
    for (op, input, seen, expected) in cases {
        let said = answer(&aboard(), op, &input, 1_800_000_000_000, &|asked, _| {
            if asked == "may" {
                Ok(json!({ "allowed": true }))
            } else {
                Ok(seen.clone())
            }
        });
        assert_eq!(said, Ok(expected), "{op}");
    }
}
