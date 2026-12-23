//! F07: a task integrated again after the remote moved carries a `round` (the number of its merge in
//! task-copies' record, 1 and up; without it 1). A greater round of the same head replaces the mark and drops
//! its checks; a smaller one is `stale_round`; the same round with another commit or base is `mark_differs`;
//! after `sent` nothing is replaced.
use super::*;
use serde_json::json;

fn round(n: Value, base_head: &str, commit: &str, at: u64) -> Value {
    let mut input = mark("c1", commit, at);
    input["baseHead"] = json!(base_head);
    input["round"] = n;
    input
}

/// The task marked in round 1 (given, not defaulted) by the head `c1`.
fn first() -> Value {
    put(&reviewed(), &round(json!(1), "b0", "m1", 2000))
        .unwrap()
        .unwrap()
}

#[test]
fn a_greater_round_of_the_same_head_replaces_the_mark_and_drops_its_checks() {
    let base = reviewed();
    let mut board = put(&base, &round(json!(1), "b0", "m1", 2000))
        .unwrap()
        .unwrap();
    assert_eq!(stored_mark(&board)["round"], 1);
    // What a later step writes under the mark (the checks of round 1) goes with it.
    board["items"][0]["integration"]["checks"] =
        json!({"run": "a".repeat(32), "commit": "m1", "result": "passed", "at": 2100});
    let after = put(&board, &round(json!(2), "b1", "m2", 3000))
        .unwrap()
        .expect("written");
    assert_eq!(
        stored_mark(&after),
        json!({"repositoryId": "r1", "base": "main", "baseHead": "b1", "head": "c1",
               "commit": "m2", "at": 3000, "round": 2})
    );
    assert!(integration::stands(&after["items"][0]));
    // Nothing else of the board moves.
    let mut bare = after.clone();
    bare["items"][0]
        .as_object_mut()
        .unwrap()
        .remove("integration");
    assert_eq!(bare, base);
}

#[test]
fn a_late_smaller_round_is_stale_and_changes_nothing() {
    let board = put(&first(), &round(json!(2), "b1", "m2", 3000))
        .unwrap()
        .unwrap();
    assert_eq!(
        put(&board, &round(json!(1), "b0", "m1", 2000)),
        Err("stale_round")
    );
    // Not even the same mark of the old round is taken again as new.
    assert_eq!(stored_mark(&board)["commit"], "m2");
    // The call without a round is round 1.
    assert_eq!(put(&board, &mark("c1", "m1", 2000)), Err("stale_round"));
}

#[test]
fn the_same_round_is_the_same_mark_or_a_different_one() {
    let board = put(&first(), &round(json!(2), "b1", "m2", 3000))
        .unwrap()
        .unwrap();
    assert_eq!(put(&board, &round(json!(2), "b1", "m2", 9000)), Ok(None));
    assert_eq!(
        put(&board, &round(json!(2), "b1", "m3", 3000)),
        Err("mark_differs")
    );
    assert_eq!(
        put(&board, &round(json!(2), "b2", "m2", 3000)),
        Err("mark_differs")
    );
    // A call without a round and a call with round 1 are the same round.
    assert_eq!(put(&first(), &mark("c1", "m1", 2000)), Ok(None));
    assert_eq!(put(&first(), &mark("c1", "m9", 2000)), Err("mark_differs"));
}

#[test]
fn after_sent_no_round_replaces_the_mark() {
    let sent_board = put(&first(), &sent("m1", 2500)).unwrap().unwrap();
    assert_eq!(
        put(&sent_board, &round(json!(2), "b1", "m2", 3000)),
        Err("mark_differs")
    );
    assert_eq!(stored_mark(&sent_board)["commit"], "m1");
    assert_eq!(stored_mark(&sent_board)["sent"]["at"], 2500);
    // The mark itself again is still unchanged.
    assert_eq!(
        put(&sent_board, &round(json!(1), "b0", "m1", 2000)),
        Ok(None)
    );
}

#[test]
fn a_round_that_is_not_a_whole_number_from_one_is_not_a_mark() {
    let board = reviewed();
    for bad in [
        json!(0),
        json!(-1),
        json!(1.5),
        json!("2"),
        json!(null),
        json!(true),
    ] {
        assert_eq!(
            put(&board, &round(bad.clone(), "b0", "m1", 1)),
            Err("invalid_input"),
            "{bad}"
        );
    }
    // And a round on a sent call is not part of it.
    let mut sent_with_round = sent("m1", 1);
    sent_with_round["round"] = json!(1);
    assert_eq!(put(&first(), &sent_with_round), Err("invalid_input"));
}

#[test]
fn the_contract_names_the_round_and_its_reason() {
    let contract: Value = serde_json::from_str(CONTRACT).unwrap();
    let op = &contract["integration"];
    assert!(op["input"].get("round").is_some());
    assert!(
        op["output"]["reason"]
            .as_str()
            .unwrap()
            .contains("stale_round")
    );
}
