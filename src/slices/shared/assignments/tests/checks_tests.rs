//! F07 8: the receipt of the project's checks, told by task-copies after the check-project run (`integration`
//! with `checks`: { run, seq, commit, result, at }), is kept in the server mark of the task. It needs the mark
//! and the repository the department allows, names the mark's commit, is ordered by its `seq` (never by `at`),
//! and is the one thing that confirms the checks of the acceptance: a mark that stands for the review's head
//! whose `checks.commit` is the mark's commit and whose `checks.result` is `passed`.
use super::*;
use serde_json::json;

const RUN1: &str = "a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1";
const RUN2: &str = "b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2";

fn checks(run: &str, seq: u64, commit: &str, result: &str, at: u64) -> Value {
    json!({"taskId": "t1", "checks": {"run": run, "seq": seq, "commit": commit,
           "result": result, "at": at}})
}

/// `marked()` with the receipt of the run `RUN1` (1), for the mark's commit, with `result`.
fn with(result: &str) -> Value {
    put(&marked(), &checks(RUN1, 1, "m1", result, 3000))
        .unwrap()
        .unwrap()
}

#[test]
fn a_receipt_is_kept_in_the_mark_and_the_same_again_changes_nothing() {
    let before = marked();
    let after = put(&before, &checks(RUN1, 1, "m1", "passed", 3000))
        .unwrap()
        .expect("written");
    let mut mark = stored_mark(&after);
    assert_eq!(
        mark["checks"],
        json!({"run": RUN1, "seq": 1, "commit": "m1", "result": "passed", "at": 3000})
    );
    // The rest of the mark is what it was.
    mark.as_object_mut().unwrap().remove("checks");
    assert_eq!(mark, stored_mark(&before));
    assert_eq!(
        put(&after, &checks(RUN1, 1, "m1", "passed", 3000)),
        Ok(None)
    );
    // The clock of the caller is not part of what makes it the same run.
    assert_eq!(
        put(&after, &checks(RUN1, 1, "m1", "passed", 9999)),
        Ok(None)
    );
}

#[test]
fn the_order_of_runs_is_their_number_and_never_the_clock() {
    let failed = with("failed");
    // The same run with another result.
    assert_eq!(
        put(&failed, &checks(RUN1, 1, "m1", "passed", 4000)),
        Err("checks_differ")
    );
    // A later run replaces it, and an earlier one never replaces a later one, whatever `at` says.
    let later = put(&failed, &checks(RUN2, 2, "m1", "passed", 1))
        .unwrap()
        .expect("a run with a greater number replaces");
    assert_eq!(stored_mark(&later)["checks"]["run"], RUN2);
    assert_eq!(
        put(&later, &checks(RUN1, 1, "m1", "failed", 99_999)),
        Err("stale_run")
    );
    // Two runs cannot share a number.
    assert_eq!(
        put(&later, &checks(RUN1, 2, "m1", "passed", 5000)),
        Err("checks_differ")
    );
    // A timeout or an error does not close the task: a new run follows.
    for result in ["timeout", "error"] {
        let board = put(&marked(), &checks(RUN1, 1, "m1", result, 3000))
            .unwrap()
            .unwrap();
        let next = put(&board, &checks(RUN2, 2, "m1", "passed", 3500))
            .unwrap()
            .unwrap();
        assert_eq!(stored_mark(&next)["checks"]["result"], "passed");
    }
}

#[test]
fn a_receipt_needs_the_mark_the_repository_and_the_marks_own_commit() {
    assert_eq!(
        put(&reviewed(), &checks(RUN1, 1, "m1", "passed", 3000)),
        Err("no_mark")
    );
    assert_eq!(
        put(&marked(), &checks(RUN1, 1, "m9", "passed", 3000)),
        Err("checks_other_commit")
    );
    assert_eq!(
        integration::record(&marked(), &checks(RUN1, 1, "m1", "passed", 3000), &revoked),
        Err("repository_revoked")
    );
    let mut other = checks(RUN1, 1, "m1", "passed", 3000);
    other["taskId"] = json!("t9");
    assert_eq!(put(&marked(), &other), Err("no_task"));
    let mut ordinary = marked();
    ordinary["items"][0]["repository"] = Value::Null;
    assert_eq!(
        put(&ordinary, &checks(RUN1, 1, "m1", "passed", 3000)),
        Err("not_development")
    );
}

#[test]
fn a_malformed_receipt_is_invalid() {
    let mut cases: Vec<Value> = Vec::new();
    for (key, value) in [
        ("run", json!("A1A1A1A1A1A1A1A1A1A1A1A1A1A1A1A1")),
        ("run", json!("a1a1")),
        ("run", json!(7)),
        ("seq", json!(0)),
        ("seq", json!("1")),
        ("commit", json!("")),
        ("result", json!("ok")),
        ("result", json!("Passed")),
        ("at", json!("3000")),
    ] {
        let mut input = checks(RUN1, 1, "m1", "passed", 3000);
        input["checks"][key] = value;
        cases.push(input);
    }
    for key in ["run", "seq", "commit", "result", "at"] {
        let mut input = checks(RUN1, 1, "m1", "passed", 3000);
        input["checks"].as_object_mut().unwrap().remove(key);
        cases.push(input);
    }
    for (key, value) in [
        ("extra", json!(1)),
        ("at", json!(3000)),
        ("sent", json!("m1")),
        ("repositoryId", json!("r1")),
        ("round", json!(1)),
    ] {
        let mut input = checks(RUN1, 1, "m1", "passed", 3000);
        input[key] = value;
        cases.push(input);
    }
    let mut extra_inside = checks(RUN1, 1, "m1", "passed", 3000);
    extra_inside["checks"]["note"] = json!("x");
    cases.push(extra_inside);
    cases.push(json!({"taskId": "t1", "checks": "passed"}));
    cases.push(json!({"taskId": "t1", "checks": null}));
    for input in cases {
        assert_eq!(put(&marked(), &input), Err("invalid_input"), "{input}");
    }
}

#[test]
fn a_new_round_drops_the_checks_and_the_old_receipt_is_for_the_old_commit() {
    let board = confirmed();
    let mut second = mark("c1", "m2", 5000);
    second["baseHead"] = json!("b1");
    second["round"] = json!(2);
    let next = put(&board, &second)
        .unwrap()
        .expect("a later round replaces");
    assert!(
        stored_mark(&next).get("checks").is_none(),
        "{}",
        stored_mark(&next)
    );
    assert_eq!(
        put(&next, &checks(RUN1, 1, "m1", "passed", 6000)),
        Err("checks_other_commit")
    );
    let again = put(&next, &checks(RUN2, 1, "m2", "passed", 6000))
        .unwrap()
        .unwrap();
    assert_eq!(stored_mark(&again)["checks"]["commit"], "m2");
}

#[test]
fn the_send_keeps_the_receipt_and_a_late_receipt_after_the_send_is_kept_too() {
    let sent_after = put(&confirmed(), &sent("m1", 4000)).unwrap().unwrap();
    assert_eq!(stored_mark(&sent_after)["checks"]["result"], "passed");
    assert_eq!(stored_mark(&sent_after)["sent"]["commit"], "m1");
    let late = put(&sent_after, &checks(RUN2, 2, "m1", "failed", 5000))
        .unwrap()
        .unwrap();
    assert_eq!(stored_mark(&late)["checks"]["run"], RUN2);
    assert_eq!(stored_mark(&late)["sent"]["commit"], "m1");
}

#[test]
fn a_client_save_never_writes_changes_or_drops_the_receipt() {
    let old = confirmed();
    let before = integration::items_of(&old);
    let mut forged = old["items"][0].clone();
    forged["integration"]["checks"] =
        json!({"run": RUN2, "seq": 9, "commit": "m1", "result": "passed", "at": 1});
    integration::settle(&before, &mut forged);
    assert_eq!(forged["integration"], old["items"][0]["integration"]);
    let mut dropped = old["items"][0].clone();
    dropped["integration"]
        .as_object_mut()
        .unwrap()
        .remove("checks");
    integration::settle(&before, &mut dropped);
    assert_eq!(dropped["integration"], old["items"][0]["integration"]);
    let mut on_a_marked = marked()["items"][0].clone();
    on_a_marked["integration"]["checks"] =
        json!({"run": RUN1, "seq": 1, "commit": "m1", "result": "passed", "at": 1});
    integration::settle(&integration::items_of(&marked()), &mut on_a_marked);
    assert!(on_a_marked["integration"].get("checks").is_none());
}

#[test]
fn the_checks_count_as_confirmed_only_when_they_passed_for_the_marks_commit_under_a_standing_mark()
{
    let confirmed_for = |board: &Value| {
        let task = &board["items"][0];
        integration::checks_confirmed_for(
            Some(task),
            Some(&task["review"]),
            task["repository"]["repositoryId"].as_str(),
        )
    };
    assert!(confirmed_for(&confirmed()));
    for result in ["failed", "timeout", "error"] {
        assert!(!confirmed_for(&with(result)), "{result}");
    }
    assert!(!confirmed_for(&marked()), "a mark without a receipt");
    // A receipt of another commit than the mark's (by hand: the operation refuses to write one).
    let mut other = confirmed();
    other["items"][0]["integration"]["checks"]["commit"] = json!("m9");
    assert!(!confirmed_for(&other));
    // The mark does not stand (the review left its head): nothing is confirmed.
    let mut left = confirmed();
    left["items"][0]["integration"]["head"] = json!("c0");
    assert!(!confirmed_for(&left));
}

#[test]
fn the_acceptance_opens_on_a_delivered_passed_receipt_and_on_nothing_else() {
    let board = confirmed();
    assert!(accepted_with(&board).is_ok());
    for result in ["failed", "timeout", "error"] {
        assert_eq!(
            accepted_with(&with(result)).err(),
            Some(acceptance::TESTS_UNCONFIRMED),
            "{result}"
        );
    }
    assert_eq!(
        accepted_with(&marked()).err(),
        Some(acceptance::TESTS_UNCONFIRMED)
    );
    // A receipt of the earlier round does not carry over to the next merge.
    let mut second = mark("c1", "m2", 5000);
    second["baseHead"] = json!("b1");
    second["round"] = json!(2);
    let next = put(&board, &second).unwrap().unwrap();
    assert_eq!(
        accepted_with(&next).err(),
        Some(acceptance::TESTS_UNCONFIRMED)
    );
}

fn accepted_with(board: &Value) -> Result<Change, &'static str> {
    save(&owner(), board, accept(board, None))
}
