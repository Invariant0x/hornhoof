//! F07 (the machines): `review_state` names, for a valid review, the members whose work it covers: the assignees
//! of the task and the author of the reviewed result. Assignments says who; on which machine each one is, is not
//! its business (task-copies asks the platform for it), and no other outcome carries the list.
use super::*;
use serde_json::json;

const CONTRACT: &str = include_str!("../contract/operations.json");
const DOCUMENT: &str = include_str!("../logic/document.rs");

/// The valid board of the first test of review_state: the task `t1` of `stored()` (assignees a and b, the
/// result of a), handed out, reviewed by r, approved on the packet of c1.
fn valid_board() -> Value {
    let old = handed_out();
    save_checked(
        &owner(),
        &old,
        approve(&old),
        &|turn| world().models(turn),
        &packets(vec![("r", "t1", 3500, "c1", SHA_C1)]),
    )
    .unwrap()
    .value
}

fn executors(board: &Value) -> Value {
    let said = state(&world(), board, "t1");
    assert_eq!(said["outcome"], "valid", "{said}");
    said["executorIds"].clone()
}

#[test]
fn a_valid_review_names_the_assignees_and_the_author_once_each_in_order() {
    let board = valid_board();
    assert_eq!(executors(&board), json!(["a", "b"]));
    // Names from the stored task only: another assignee, the author among them or not, a name twice, an empty
    // one and what is no text are each taken or left out by that rule alone.
    let mut more = board.clone();
    more["items"][0]["ownerIds"] = json!(["stranger", "b", "b", "", 5, null]);
    assert_eq!(executors(&more), json!(["a", "b", "stranger"]));
    let mut none = board.clone();
    none["items"][0]["ownerIds"] = json!([]);
    assert_eq!(executors(&none), json!(["a"]), "the author alone");
    // The most the document allows: a hundred assignees and the author, nothing cut.
    let mut most = board;
    let names: Vec<String> = (0..100).map(|n| format!("m{n:03}")).collect();
    most["items"][0]["ownerIds"] = json!(names);
    let all = executors(&most);
    let all = all.as_array().unwrap();
    assert_eq!(all.len(), 101);
    assert!(all.windows(2).all(|w| w[0].as_str() < w[1].as_str()));
    assert!(all.iter().any(|id| id == "a") && all.iter().any(|id| id == "m099"));
}

#[test]
fn no_other_outcome_carries_the_list() {
    let board = valid_board();
    let changed = world().reports("r", reported("gpt-5-mini", "protocol"));
    let blind = World {
        crew: (vec![], vec![]),
        ..world()
    };
    let none = packets(vec![]);
    let no_packet = approved_with(&none, None);
    for (what, said) in [
        ("none", state(&world(), &stored(), "t1")),
        ("not_development", state(&world(), &stored(), "t2")),
        ("no_task", state(&world(), &stored(), "t9")),
        ("stale", state(&changed, &board, "t1")),
        ("model_unconfirmed (blind)", state(&blind, &board, "t1")),
        (
            "review_unverified",
            outcome_of(&no_packet, &none, &built(SHA_C1)),
        ),
    ] {
        assert_ne!(said["outcome"], "valid", "{what}: {said}");
        assert!(said.get("executorIds").is_none(), "{what}: {said}");
    }
}

#[test]
fn the_contract_says_what_the_list_is_and_that_no_machine_is_known_here() {
    let contract: Value = serde_json::from_str(CONTRACT).unwrap();
    let text = contract["review_state"]["output"]["executorIds"]
        .as_str()
        .expect("review_state output names executorIds");
    for word in [
        "when valid",
        "assignees",
        "author",
        "distinct",
        "sorted",
        "at most 101",
        "machine",
    ] {
        assert!(text.contains(word), "{word}: {text}");
    }
}

/// The list is made from the stored task and nothing else: not from the crew, not from a fact, not from a
/// machine, and only in the valid arm.
#[test]
fn the_list_is_made_from_the_stored_task_only_and_only_for_a_valid_review() {
    let at = DOCUMENT
        .find("fn executors_of(")
        .expect("document.rs has executors_of");
    let body = &DOCUMENT[at..at + DOCUMENT[at..].find("\n}\n").unwrap()];
    for needed in ["[\"ownerIds\"]", "[\"output\"][\"agentId\"]"] {
        assert!(body.contains(needed), "{needed}: {body}");
    }
    for never in [
        "crew",
        "facts",
        "read_records",
        "live_",
        "operations::",
        "machine",
        "documents::",
    ] {
        assert!(!body.contains(never), "{never}: {body}");
    }
    assert_eq!(DOCUMENT.matches("executors_of(").count(), 2);
    let state_at = DOCUMENT.find("fn review_state(").unwrap();
    let state_body = &DOCUMENT[state_at..state_at + DOCUMENT[state_at..].find("\n}\n").unwrap()];
    let (valid, call, unconfirmed) = (
        state_body.find("\"outcome\": \"valid\"").unwrap(),
        state_body.find("executors_of(").unwrap(),
        state_body.find("Ok(_) => serde_json::json!").unwrap(),
    );
    assert!(valid < call && call < unconfirmed, "only in the valid arm");
}
