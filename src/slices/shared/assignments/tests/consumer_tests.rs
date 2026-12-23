//! F07 (97, 103): the acceptance of a task with a repository stands on the server mark of its integration
//! and, while nothing confirms the project's checks (tests are not run by the executor), is closed; a task
//! without a repository is accepted as before (`an_ordinary_task_is_accepted_as_before`). The order of
//! refusals: those of the review and of the reason first, then `not_integrated`, then `tests_unconfirmed`,
//! then `manual_closed` (the owner's reason is no way round the review).
use super::*;
use serde_json::json;

fn accepted_with(board: &Value) -> Result<Change, &'static str> {
    save(&owner(), board, accept(board, None))
}

/// `marked()` whose mark names a head the review has left.
fn marked_of_another_head() -> Value {
    let mut board = reviewed();
    board["items"][0]["integration"] = json!({"repositoryId": "r1", "base": "main",
        "baseHead": "b0", "head": "c0", "commit": "m0", "at": 1500});
    board
}

#[test]
fn without_a_mark_the_acceptance_is_not_integrated() {
    assert_eq!(
        accepted_with(&reviewed()).err(),
        Some(acceptance::NOT_INTEGRATED)
    );
    // The mark of a head the review has left covers nothing.
    assert_eq!(
        accepted_with(&marked_of_another_head()).err(),
        Some(acceptance::NOT_INTEGRATED)
    );
}

#[test]
fn with_a_mark_but_unconfirmed_checks_the_acceptance_is_refused_and_the_work_stays() {
    let board = marked();
    assert_eq!(
        accepted_with(&board).err(),
        Some(acceptance::TESTS_UNCONFIRMED)
    );
    // The premise stands as the save found it: a mark of the head of the approved review.
    assert!(integration::stands(&board["items"][0]));
}

/// `marked()` (t1: a mark, no receipt) with a second development task t2 on the same board: its own mark and
/// a delivered passed receipt (written by hand: a stored board, the operation is tested on its own).
fn board_with_a_confirmed_other_task() -> Value {
    let mut board = marked();
    let mut other = confirmed()["items"][0].clone();
    other["id"] = json!("t2");
    other["review"]["version"]["commit"] = json!("c2");
    other["integration"]["head"] = json!("c2");
    other["integration"]["commit"] = json!("m2");
    other["integration"]["checks"]["commit"] = json!("m2");
    board["items"][1] = other;
    board
}

#[test]
fn the_receipt_of_another_task_does_not_stand_for_this_one() {
    let board = board_with_a_confirmed_other_task();
    let confirmed_for = |index: usize| {
        let task = &board["items"][index];
        integration::checks_confirmed_for(
            Some(task),
            Some(&task["review"]),
            task["repository"]["repositoryId"].as_str(),
        )
    };
    // t2's mark stands with its passed receipt; t1's mark has none: nothing of t2 is t1's.
    assert!(confirmed_for(1));
    assert!(!confirmed_for(0));
    assert_eq!(
        accepted_with(&board).err(),
        Some(acceptance::TESTS_UNCONFIRMED)
    );
    // The mark of t1 stands all the same: it is only the receipt that is missing.
    assert!(integration::stands(&board["items"][0]));
}

#[test]
fn a_standing_mark_and_confirmed_checks_accept_the_task_once() {
    let board = confirmed();
    let after = accepted_with(&board).unwrap().value;
    let acc = &after["items"][0]["acceptance"];
    assert_eq!(acc["review"]["reviewerId"], "r");
    assert!(acc.get("acceptedWithoutReview").is_none());
    assert_eq!(
        after["items"][0]["integration"],
        board["items"][0]["integration"]
    );
    // The shares: equal by default, as the owner gave them otherwise.
    assert_eq!(
        acc["contributions"],
        json!([{"memberId": "a", "share": 50}, {"memberId": "b", "share": 50}])
    );
    let mut shared = accept(&board, None);
    shared["items"][0]["acceptance"]["contributions"] =
        json!([{"memberId": "a", "share": 60}, {"memberId": "b", "share": 40}]);
    let by_shares = save(&owner(), &board, shared).unwrap().value;
    assert_eq!(
        by_shares["items"][0]["acceptance"]["contributions"],
        json!([{"memberId": "a", "share": 60}, {"memberId": "b", "share": 40}])
    );
    // Saved again, it stays what it was: one acceptance, the same record.
    let again = save(&owner(), &after, after.clone()).unwrap().value;
    assert_eq!(again["items"][0]["acceptance"], *acc);
    // A second acceptance does not rewrite the first.
    assert!(save(&owner(), &after, accept(&after, None)).is_err());
    let mut other = after.clone();
    other["items"][0]["acceptance"]["contributions"] =
        json!([{"memberId": "a", "share": 90}, {"memberId": "b", "share": 10}]);
    assert!(save(&owner(), &after, other).is_err());
}

#[test]
fn a_task_with_a_repository_is_never_accepted_by_hand_past_the_review() {
    // A result changed under a standing mark: the review is stale, the owner's reason is not a way round.
    let mut stale = confirmed();
    stale["items"][0]["output"] = json!({"text": "Patch v2", "agentId": "a", "at": 2000});
    assert_eq!(
        save(&owner(), &stale, accept(&stale, Some("Checked by hand"))).err(),
        Some(acceptance::MANUAL_CLOSED)
    );
    // Without a mark and without a valid review the first refusal is the missing integration.
    let plain = stored();
    assert_eq!(
        save(&owner(), &plain, accept(&plain, Some("Checked by hand"))).err(),
        Some(acceptance::NOT_INTEGRATED)
    );
    // A valid review needs no reason: without a mark and without a reason the missing integration is
    // the refusal; with a reason, the reason is refused before the gate (it is not needed).
    let approved = saved(approved());
    assert_eq!(
        accepted_with(&approved).err(),
        Some(acceptance::NOT_INTEGRATED)
    );
    assert_eq!(
        save(
            &owner(),
            &approved,
            accept(&approved, Some("Checked by hand"))
        )
        .err(),
        Some(acceptance::MARK_NOT_NEEDED)
    );
}

#[test]
fn a_flag_of_confirmed_checks_from_a_client_is_not_taken() {
    for field in [
        "confirmed",
        "testsConfirmed",
        "testsPassed",
        "checksConfirmed",
    ] {
        let mut board = marked();
        board["items"][0][field] = json!(true);
        assert!(
            save(&owner(), &marked(), board.clone()).is_err(),
            "{field} on the task"
        );
        let mut accepted = accept(&board, None);
        accepted["items"][0]["acceptance"][field] = json!(true);
        assert!(
            save(&owner(), &marked(), accepted).is_err(),
            "{field} in the acceptance"
        );
    }
    // And none of them opens the acceptance of the saved task.
    assert_eq!(
        accepted_with(&marked()).err(),
        Some(acceptance::TESTS_UNCONFIRMED)
    );
}

/// Whether `word` stands in `text` as a whole name (`TESTS_UNCONFIRMED` is not `CONFIRMED`).
fn has_word(text: &str, word: &str) -> bool {
    let name = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices(word).any(|(at, _)| {
        !text[..at].chars().next_back().is_some_and(name)
            && !text[at + word.len()..].chars().next().is_some_and(name)
    })
}

#[test]
fn the_only_source_of_the_confirmation_is_the_mark_the_operation_wrote() {
    let sources = [
        ("acceptance.rs", include_str!("../logic/acceptance.rs")),
        ("api.rs", include_str!("../logic/api.rs")),
        ("boot.rs", include_str!("../logic/boot.rs")),
        ("document.rs", include_str!("../logic/document.rs")),
        ("facts.rs", include_str!("../logic/facts.rs")),
        ("integration.rs", include_str!("../logic/integration.rs")),
        ("operations.rs", include_str!("../logic/operations.rs")),
        ("review.rs", include_str!("../logic/review.rs")),
        ("tasks.rs", include_str!("../logic/tasks.rs")),
    ];
    for (name, source) in sources {
        // No test fixture, flag or test-only source of the confirmation anywhere in what a delivery carries.
        for word in [
            "confirm_checks",
            "CONFIRMED",
            "fixture",
            "checks_confirmed_of",
        ] {
            assert!(!has_word(source, word), "{name} has {word}");
        }
        // The receipt is written into a mark in one place: the operation's record.
        if name != "integration.rs" {
            assert!(!source.contains("[\"checks\"] ="), "{name} writes checks");
        }
    }
    let own = include_str!("../logic/integration.rs");
    assert!(
        !own.contains("#[cfg(test)]"),
        "a test-only source in integration.rs"
    );
    assert_eq!(own.matches("[\"checks\"] =").count(), 1);
    // `checks_confirmed_for` reads the stored mark, the review and the repository the save leaves, and nothing
    // else: not a thread-local, not a clock, not another file.
    let at = own
        .find("fn checks_confirmed_for(")
        .expect("the confirmation");
    let body = &own[at..at + own[at..].find("\n}\n").unwrap()];
    assert!(
        body.contains("stands(&task)") && body.contains("[\"checks\"][\"result\"] == \"passed\"")
    );
    for foreign in ["TOLD", "thread_local", "now", "read_json", "operations::"] {
        assert!(!has_word(body, foreign), "{foreign}");
    }
    // The acceptance asks the flag the document sets from it, once, and has no source of its own.
    let document = include_str!("../logic/document.rs");
    assert_eq!(
        document
            .matches("integration::checks_confirmed_for(")
            .count(),
        1
    );
    let acceptance = include_str!("../logic/acceptance.rs");
    assert_eq!(acceptance.matches("input.checks_confirmed").count(), 1);
    assert!(!acceptance.contains("integration::checks_confirmed"));
}

#[test]
fn the_mark_goes_with_the_repository_of_the_task() {
    let old = marked();
    let before = integration::items_of(&old);
    let mut moved = old["items"][0].clone();
    moved["repository"]["repositoryId"] = json!("r2");
    integration::settle(&before, &mut moved);
    assert!(moved.get("integration").is_none());
    let mut forged = old["items"][0].clone();
    forged["integration"] = json!({"head": "c9"});
    integration::settle(&before, &mut forged);
    assert_eq!(forged["integration"], old["items"][0]["integration"]);
}

#[test]
fn a_git_task_accepted_on_its_review_is_saved_again_with_its_board() {
    let after = accepted_with(&confirmed()).unwrap().value;
    // The client sends the board back whole: the stored acceptance, with the review the server wrote
    // into it, and any other task edited.
    let again = save(&owner(), &after, after.clone()).unwrap().value;
    assert_eq!(
        again["items"][0]["acceptance"],
        after["items"][0]["acceptance"]
    );
    let mut edited = after.clone();
    edited["items"][1]["detail"] = json!("changed");
    let kept = save(&owner(), &after, edited).unwrap().value;
    assert_eq!(kept["items"][1]["detail"], "changed");
    assert_eq!(
        kept["items"][0]["acceptance"],
        after["items"][0]["acceptance"]
    );
    // The review of an acceptance is the server's: what a client wrote into a new one is not stored.
    let board = confirmed();
    let mut forged = accept(&board, None);
    forged["items"][0]["acceptance"]["review"] =
        json!({"reviewerId": "forged", "version": {"resultHash": "x", "at": 1}});
    let taken = save(&owner(), &board, forged).unwrap().value;
    assert_eq!(taken["items"][0]["acceptance"]["review"]["reviewerId"], "r");
}

#[test]
fn a_client_cannot_change_the_review_of_a_stored_acceptance() {
    let after = accepted_with(&confirmed()).unwrap().value;
    let kept = after["items"][0]["acceptance"].clone();
    for (path, value) in [
        ("reviewerId", json!("forged")),
        ("version", json!({"at": 1})),
    ] {
        let mut tampered = after.clone();
        tampered["items"][0]["acceptance"]["review"][path] = value;
        assert_eq!(
            save(&owner(), &after, tampered).err(),
            Some("Подтверждённую приёмку изменить или удалить нельзя"),
            "{path}"
        );
    }
    let mut dropped = after.clone();
    dropped["items"][0]["acceptance"]
        .as_object_mut()
        .unwrap()
        .remove("review");
    assert_eq!(
        save(&owner(), &after, dropped).err(),
        Some("Подтверждённую приёмку изменить или удалить нельзя")
    );
    assert_eq!(after["items"][0]["acceptance"], kept);
}

#[test]
fn a_branch_that_was_kept_is_accepted_as_it_is_and_never_without_its_review() {
    let mut board = reviewed();
    let head = board["items"][0]["review"]["packet"]["commit"].clone();
    assert!(head.is_string());
    board["items"][0]["decision"] = json!({"value": "keep", "by": "owner", "head": head});
    assert!(accepted_with(&board).unwrap().value["items"][0]["acceptance"].is_object());
    // Asked to merge, the integration is still waited for.
    let mut merge = board.clone();
    merge["items"][0]["decision"]["value"] = json!("merge");
    assert_eq!(
        accepted_with(&merge).err(),
        Some(acceptance::NOT_INTEGRATED)
    );
    // Kept, then the result changed: the review is stale and nothing stands for it.
    board["items"][0]["output"] = json!({"text": "Patch v2", "agentId": "a", "at": 2000});
    assert!(accepted_with(&board).is_err());
    assert!(save(&owner(), &board, accept(&board, Some("Checked by hand"))).is_err());
}

#[test]
fn a_decision_said_with_the_verdict_is_kept_for_the_commit_the_save_names() {
    let old = handed_out();
    let mut next = approve(&old);
    next["items"][0]["decision"] = json!({"value": "merge", "by": "r"});
    let tick = Principal {
        id: TICK_ACTOR.into(),
        ..owner()
    };
    let saved = save_checked(
        &tick,
        &old,
        next,
        &|turn| world().models(turn),
        &packets(vec![("r", "t1", 3500, "c1", SHA_C1)]),
    )
    .unwrap()
    .value;
    assert_eq!(
        saved["items"][0]["decision"],
        json!({"value": "merge", "by": "r", "head": "c1"})
    );
}
