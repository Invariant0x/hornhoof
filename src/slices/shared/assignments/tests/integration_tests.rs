//! F07 D2: the server mark `integration` of a task with a repository (operation `integration`, called by
//! task-copies after its integrate and its send). The mark is the server's alone, follows the review's head,
//! is idempotent, and opens no acceptance while no source confirms the project's checks (D1/95/97).
//! Red: the operation (`integration::record`, `integration::stands`) is not written yet.
use super::*;
use serde_json::json;

const CONTRACT: &str = include_str!("../contract/operations.json");

/// `t1` approved by `r` over a reviewer's turn that carried the packet of `c1`: the stored review's head.
pub(super) fn reviewed() -> Value {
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

fn allowed(department: &str, repository: &str) -> bool {
    department == "d1" && repository == "r1"
}

fn revoked(_: &str, _: &str) -> bool {
    false
}

fn mark(head: &str, commit: &str, at: u64) -> Value {
    json!({"taskId": "t1", "repositoryId": "r1", "base": "main", "baseHead": "b0",
           "head": head, "commit": commit, "at": at})
}

fn sent(commit: &str, at: u64) -> Value {
    json!({"taskId": "t1", "sent": commit, "at": at})
}

fn put(board: &Value, input: &Value) -> Result<Option<Value>, &'static str> {
    integration::record(board, input, &allowed)
}

pub(super) fn marked() -> Value {
    put(&reviewed(), &mark("c1", "m1", 2000)).unwrap().unwrap()
}

/// `marked()` with the receipt of a run that passed for the mark's commit, as task-copies delivers it: the one
/// task whose checks are confirmed, so the one that can be accepted.
pub(super) fn confirmed() -> Value {
    let receipt = json!({"taskId": "t1", "checks": {"run": "a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1",
        "seq": 1, "commit": "m1", "result": "passed", "at": 3000}});
    put(&marked(), &receipt).unwrap().unwrap()
}

fn stored_mark(board: &Value) -> Value {
    board["items"][0]["integration"].clone()
}

#[test]
fn the_operation_is_the_one_way_call_of_task_copies_only() {
    let contract: Value = serde_json::from_str(CONTRACT).unwrap();
    let op = &contract["integration"];
    assert_eq!(op["callers"], json!(["shared/task-copies"]));
    assert_eq!(contract["review_state"]["callers"], op["callers"]);
    for field in [
        "taskId",
        "repositoryId",
        "base",
        "baseHead",
        "head",
        "commit",
        "at",
        "sent",
    ] {
        assert!(op["input"].get(field).is_some(), "{field}");
    }
    // A member and the author never write it; the platform keeps every other slice away by `callers`.
    let member = actor("a", false);
    assert!(matches!(
        super::super::super::operations::handle(&member, "integration", mark("c1", "m1", 1)),
        Err(app_platform::operations::OperationError::Forbidden)
    ));
}

#[test]
fn a_mark_of_the_reviewed_head_is_written_once_and_the_same_mark_again_is_unchanged() {
    // The board the mark is put on, kept: what comes back minus the mark is that very board, byte for byte
    // (`reviewed()` stamps the review's time from the clock, so a second call is not the same board).
    let base = reviewed();
    let board = put(&base, &mark("c1", "m1", 2000)).unwrap().unwrap();
    assert_eq!(
        stored_mark(&board),
        json!({"repositoryId": "r1", "base": "main", "baseHead": "b0", "head": "c1",
               "commit": "m1", "at": 2000})
    );
    // Nothing else of the board moves.
    let mut bare = board.clone();
    bare["items"][0]
        .as_object_mut()
        .unwrap()
        .remove("integration");
    assert_eq!(bare, base);
    assert_eq!(put(&board, &mark("c1", "m1", 2000)), Ok(None));
    // Sent again after a failed call, from a later clock: still the same mark.
    assert_eq!(put(&board, &mark("c1", "m1", 9000)), Ok(None));
    assert_eq!(stored_mark(&board)["at"], 2000);
}

#[test]
fn another_task_repository_or_head_is_refused_and_nothing_is_written() {
    let board = reviewed();
    let other_repository = {
        let mut m = mark("c1", "m1", 1);
        m["repositoryId"] = json!("r9");
        m
    };
    let other_task = {
        let mut m = mark("c1", "m1", 1);
        m["taskId"] = json!("t9");
        m
    };
    let ordinary = {
        let mut m = mark("c1", "m1", 1);
        m["taskId"] = json!("t2");
        m
    };
    for (input, why) in [
        (other_task, "no_task"),
        (ordinary, "not_development"),
        (other_repository, "other_repository"),
        (mark("c2", "m1", 1), "other_head"),
        (mark("", "m1", 1), "invalid_input"),
        (json!({"taskId": "t1", "at": 1}), "invalid_input"),
        (json!({"taskId": "t1", "sent": "m1"}), "invalid_input"),
    ] {
        assert_eq!(put(&board, &input), Err(why), "{input}");
    }
}

#[test]
fn a_task_without_an_approved_review_takes_no_mark() {
    for board in [
        stored(),
        saved(with_review(
            &stored(),
            0,
            json!({"reviewerId": "r", "status": "assigned"}),
        )),
        handed_out(),
    ] {
        assert_eq!(put(&board, &mark("c1", "m1", 1)), Err("no_review"));
    }
}

#[test]
fn a_department_that_withdrew_the_repository_takes_no_mark_and_no_sent() {
    let board = reviewed();
    assert_eq!(
        integration::record(&board, &mark("c1", "m1", 1), &revoked),
        Err("repository_revoked")
    );
    let marked = marked();
    assert_eq!(
        integration::record(&marked, &sent("m1", 3000), &revoked),
        Err("repository_revoked")
    );
    assert!(stored_mark(&marked).get("sent").is_none());
}

#[test]
fn a_late_mark_of_an_older_head_never_covers_the_review_of_a_newer_one() {
    // The mark of c1 is stored; the result changes, a new review approves c2 and its mark is stored.
    let first = marked();
    let mut next = first.clone();
    next["items"][0]["output"] = json!({"text": "Patch v2", "agentId": "a", "at": 4000});
    let old = save(&owner(), &first, next).unwrap().value;
    let mut second = old.clone();
    second["items"][0]["review"] = json!({"reviewerId": "r", "status": "approved",
        "version": {"resultHash": acceptance::normalize_and_hash("Patch v2"), "at": 4000, "commit": "c2"}});
    let second = put(&second, &mark("c2", "m2", 5000)).unwrap().unwrap();
    assert_eq!(stored_mark(&second)["head"], "c2");
    // A retry of the older mark arrives last, with the latest `at`: refused, the newer stays.
    assert_eq!(put(&second, &mark("c1", "m1", 9999)), Err("other_head"));
    assert_eq!(stored_mark(&second)["commit"], "m2");
}

#[test]
fn another_merge_of_the_same_head_does_not_replace_the_mark() {
    let board = marked();
    assert_eq!(put(&board, &mark("c1", "m2", 2500)), Err("mark_differs"));
    let mut other_base = mark("c1", "m1", 2500);
    other_base["baseHead"] = json!("b1");
    assert_eq!(put(&board, &other_base), Err("mark_differs"));
    assert_eq!(stored_mark(&board)["commit"], "m1");
}

#[test]
fn sent_names_the_commit_of_the_mark_and_is_taken_once() {
    assert_eq!(put(&reviewed(), &sent("m1", 3000)), Err("no_mark"));
    let board = marked();
    assert_eq!(put(&board, &sent("m9", 3000)), Err("sent_other_commit"));
    let after = put(&board, &sent("m1", 3000)).unwrap().unwrap();
    assert_eq!(
        stored_mark(&after)["sent"],
        json!({"commit": "m1", "at": 3000})
    );
    assert_eq!(put(&after, &sent("m1", 8000)), Ok(None));
    // The mark itself sent again later changes nothing either, `sent` stays.
    assert_eq!(put(&after, &mark("c1", "m1", 2000)), Ok(None));
    assert_eq!(stored_mark(&after)["sent"]["at"], 3000);
}

#[test]
fn the_mark_stands_only_for_the_head_of_the_review_now() {
    let board = marked();
    assert!(integration::stands(&board["items"][0]));
    assert!(!integration::stands(&reviewed()["items"][0]));
    // The result changes: the review is annulled and the mark of its old head opens nothing.
    let mut next = board.clone();
    next["items"][0]["output"] = json!({"text": "Patch v2", "agentId": "a", "at": 4000});
    let after = save(&owner(), &board, next).unwrap().value;
    assert!(!integration::stands(&after["items"][0]));
    // A review of another head is not the one the mark names.
    let mut other = board.clone();
    other["items"][0]["review"]["version"]["commit"] = json!("c2");
    assert!(!integration::stands(&other["items"][0]));
}

#[test]
fn a_client_cannot_write_change_or_drop_the_mark() {
    let held = |old: &Value, next: Value| match save(&owner(), old, next) {
        Err(_) => true,
        Ok(change) => stored_mark(&change.value) == stored_mark(old),
    };
    // Written by a client where none is stored.
    let base = reviewed();
    let mut forged = base.clone();
    forged["items"][0]["integration"] = mark("c1", "m1", 2000);
    assert!(held(&base, forged));
    // Changed, and dropped, where one is stored.
    let board = marked();
    let mut changed = board.clone();
    changed["items"][0]["integration"]["commit"] = json!("forged");
    assert!(held(&board, changed));
    let mut sent_by_hand = board.clone();
    sent_by_hand["items"][0]["integration"]["sent"] = json!({"commit": "m1", "at": 1});
    assert!(held(&board, sent_by_hand));
    let mut dropped = board.clone();
    dropped["items"][0]
        .as_object_mut()
        .unwrap()
        .remove("integration");
    assert!(held(&board, dropped));
}

#[test]
fn a_mark_that_stands_opens_no_acceptance_once_the_review_is_annulled() {
    // The mark was written while the review approved its head: it stands.
    let board = marked();
    assert!(integration::stands(&board["items"][0]));
    // The result changes: the review is annulled, the task is not accepted without a mark of the owner's
    // decision, and the mark of the old head covers nothing.
    let mut next = board.clone();
    next["items"][0]["output"] = json!({"text": "Patch v2", "agentId": "a", "at": 4000});
    let after = save(&owner(), &board, next).unwrap().value;
    assert_eq!(after["items"][0]["review"]["status"], "assigned");
    assert!(!integration::stands(&after["items"][0]));
    assert_eq!(
        save(&owner(), &after, accept(&after, None)).err(),
        Some(acceptance::REVIEW_REQUIRED)
    );
    // A model that ran since the verdict annuls it likewise, in the save that accepts too.
    let changed = world().reports("r", reported("gpt-5-mini", "journal"));
    let mut edit = board.clone();
    edit["items"][0]["detail"] = json!("unrelated edit");
    let annulled = save_in(&changed, &owner(), &board, edit).unwrap().value;
    assert_eq!(annulled["items"][0]["review"]["status"], "assigned");
    assert!(!integration::stands(&annulled["items"][0]));
    assert_eq!(
        save_in(&changed, &owner(), &board, accept(&board, None)).err(),
        Some(acceptance::REVIEW_REQUIRED)
    );
}

#[path = "checks_tests.rs"]
mod checks_tests;
#[path = "consumer_tests.rs"]
mod consumer_tests;
#[path = "round_tests.rs"]
mod round_tests;
