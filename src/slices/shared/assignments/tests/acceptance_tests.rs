use super::*;
use serde_json::json;

/// The board's rule with no crew record to read: who answers is then the captain.
fn save(actor: &Principal, old: &Value, value: Value) -> Result<Change, &'static str> {
    save_with(actor, old, value, || Value::Null)
}

fn actor(id: &str, owner: bool) -> Principal {
    Principal {
        id: id.into(),
        name: id.into(),
        email: String::new(),
        owner,
    }
}

fn base_board() -> Value {
    json!({
        "scope": "ship",
        "subgoals": [
            {"id": "g1", "title": "Nav", "reason": "r1"},
            {"id": "g2", "title": "Hull", "reason": "r2"}
        ],
        "items": [{
            "id": "t1",
            "goalId": "g1",
            "title": "Calibrate",
            "detail": "Check drift",
            "ownerIds": ["a", "b"],
            "status": "active",
            "difficulty": 7,
            "acceptanceCriteria": "Report signed drift delta"
        }]
    })
}

fn with_stored_output() -> Value {
    let mut b = base_board();
    b["items"][0]["output"] = json!({"text": "  Drift   OK \n", "agentId": "a", "at": 1});
    save(&actor("owner-1", true), &base_board(), b)
        .unwrap()
        .value
}

fn accept_req(out_agent: &str, out_at: u64, contributions: Value) -> Value {
    json!({
        "id": "forged-id",
        "acceptedBy": "forged-by",
        "acceptedAt": 123,
        "resultHash": "forged-hash",
        "outputAgentId": out_agent,
        "outputAt": out_at,
        "difficulty": 10,
        "goalId": "g2",
        "contributions": contributions
    })
}

fn accept_task(base: &Value, index: usize, agent: &str, contributions: Value) -> Value {
    let out_at = base["items"][index]["output"]["at"].as_u64().unwrap();
    let mut next = base.clone();
    next["items"][index]["status"] = json!("done");
    next["items"][index]["acceptance"] = accept_req(agent, out_at, contributions);
    next
}

#[test]
fn difficulty_and_criteria_validate_strictly() {
    let owner = actor("owner-1", true);
    for ok in [1, 7, 10] {
        let mut b = base_board();
        b["items"][0]["difficulty"] = json!(ok);
        assert_eq!(
            save(&owner, &Value::Null, b).unwrap().value["items"][0]["difficulty"],
            ok
        );
    }
    for bad in [
        json!(0),
        json!(11),
        json!(-1),
        json!(3.5),
        json!("5"),
        json!(null),
    ] {
        let mut b = base_board();
        b["items"][0]["difficulty"] = bad.clone();
        assert!(save(&owner, &Value::Null, b).is_err(), "bad={bad}");
    }
    for (criteria, ok) in [
        (json!("a".repeat(2000)), true),
        (json!("a".repeat(2001)), false),
        (json!("bad\u{0007}text"), false),
        (json!(null), false),
    ] {
        let mut b = base_board();
        b["items"][0]["acceptanceCriteria"] = criteria;
        assert_eq!(save(&owner, &Value::Null, b).is_ok(), ok);
    }
}

#[test]
fn legacy_and_plain_done_never_fabricate_acceptance() {
    let owner = actor("owner-1", true);
    let legacy = json!({
        "scope": "ship",
        "items": [{"id": "old", "title": "Old", "detail": "", "ownerIds": ["a"], "status": "done"}]
    });
    let saved = save(&owner, &Value::Null, legacy).unwrap().value;
    assert!(saved["items"][0].get("acceptance").is_none());
    assert!(saved["items"][0].get("difficulty").is_none());
    assert!(saved["items"][0].get("acceptanceCriteria").is_none());
    assert!(saved.get("retiredAcceptances").is_none());

    let stored = with_stored_output();
    let mut plain_done = stored.clone();
    plain_done["items"][0]["status"] = json!("done");
    let saved_done = save(&owner, &stored, plain_done).unwrap().value;
    assert!(saved_done["items"][0].get("acceptance").is_none());
}

#[test]
fn acceptance_rejects_unauthorized_or_forged_requests() {
    let stored = with_stored_output();
    let valid = accept_task(&stored, 0, "a", json!([]));
    assert!(save(&actor("a", false), &stored, valid.clone()).is_err());
    assert!(save(&actor("", false), &stored, valid.clone()).is_err());
    assert!(save(&actor("owner-1", true), &base_board(), valid).is_err());

    let mut active_acc = stored.clone();
    let out_at = stored["items"][0]["output"]["at"].as_u64().unwrap();
    active_acc["items"][0]["acceptance"] = accept_req("a", out_at, json!([]));
    assert!(save(&actor("owner-1", true), &stored, active_acc).is_err());
}

#[test]
fn acceptance_rejects_mismatched_output_and_invalid_shares() {
    let owner = actor("owner-1", true);
    let stored = with_stored_output();
    let out_at = stored["items"][0]["output"]["at"].as_u64().unwrap();
    let try_acc = |req: Value| {
        let mut next = stored.clone();
        next["items"][0]["status"] = json!("done");
        next["items"][0]["acceptance"] = req;
        save(&owner, &stored, next)
    };
    assert!(try_acc(accept_req("b", out_at, json!([]))).is_err());
    assert!(try_acc(accept_req("a", out_at + 1, json!([]))).is_err());
    for shares in [
        json!([{"memberId": "a", "share": 90}]),
        json!([{"memberId": "a", "share": 100}, {"memberId": "b", "share": 0}]),
        json!([{"memberId": "a", "share": 50}, {"memberId": "stranger", "share": 50}]),
        json!([{"memberId": "a", "share": 50}, {"memberId": "a", "share": 50}]),
    ] {
        assert!(
            try_acc(accept_req("a", out_at, shares.clone())).is_err(),
            "shares={shares}"
        );
    }
}

#[test]
fn acceptance_stamps_authoritatively_is_immutable_and_blocks_duplicate_hash() {
    let owner = actor("owner-1", true);
    let stored = with_stored_output();
    let req = accept_task(
        &stored,
        0,
        "a",
        json!([{"memberId": "a", "share": 70}, {"memberId": "b", "share": 30}]),
    );
    let accepted = save(&owner, &stored, req).unwrap().value;
    let acc = &accepted["items"][0]["acceptance"];
    assert_eq!(acc["id"], "acc:4:ship:t1");
    assert_eq!(acc["acceptedBy"], "owner-1");
    assert!(acc["acceptedAt"].as_u64().unwrap() > 0);
    assert_eq!(
        acc["resultHash"],
        acceptance::normalize_and_hash("drift ok")
    );
    assert_eq!(acc["difficulty"], 7);
    assert_eq!(acc["goalId"], "g1");
    assert_eq!(
        acc["contributions"],
        json!([{"memberId": "a", "share": 70}, {"memberId": "b", "share": 30}])
    );

    // Modifying or removing acceptance on a retained task fails (even for owner).
    let mut tampered = accepted.clone();
    tampered["items"][0]["acceptance"]["difficulty"] = json!(10);
    assert!(save(&owner, &accepted, tampered).is_err());
    let mut removed = accepted.clone();
    removed["items"][0]
        .as_object_mut()
        .unwrap()
        .remove("acceptance");
    assert!(save(&owner, &accepted, removed).is_err());

    // Reopening / changing difficulty / moving subgoal preserves frozen acceptance untouched.
    let mut edited = accepted.clone();
    edited["items"][0]["status"] = json!("active");
    edited["items"][0]["difficulty"] = json!(2);
    edited["items"][0]["goalId"] = json!("g2");
    let after_edit = save(&owner, &accepted, edited).unwrap().value;
    assert_eq!(after_edit["items"][0]["acceptance"], *acc);

    // Duplicate normalized resultHash on a second task cannot be accepted.
    let mut with_t2 = after_edit.clone();
    with_t2["items"].as_array_mut().unwrap().push(json!({
        "id": "t2",
        "title": "Dup",
        "detail": "",
        "ownerIds": ["b"],
        "status": "active",
        "output": {"text": "drift OK", "agentId": "b", "at": 1}
    }));
    let saved_t2 = save(&owner, &after_edit, with_t2).unwrap().value;
    assert!(save(&owner, &saved_t2, accept_task(&saved_t2, 1, "b", json!([]))).is_err());
}

#[test]
fn owner_can_delete_accepted_task_without_allowing_reacceptance_or_hash_reuse() {
    let owner = actor("owner-1", true);
    let stored = with_stored_output();
    let accepted = save(&owner, &stored, accept_task(&stored, 0, "a", json!([])))
        .unwrap()
        .value;
    let old_acc = accepted["items"][0]["acceptance"].clone();

    // Non-owner still cannot delete an accepted task.
    let mut deleted = accepted.clone();
    deleted["items"] = json!([]);
    assert_eq!(
        save(&actor("a", false), &accepted, deleted.clone()).err(),
        Some("Only the project owner deletes a task")
    );

    // Owner deleting accepted task succeeds and records server-owned retiredAcceptances.
    let after_del = save(&owner, &accepted, deleted).unwrap().value;
    assert!(after_del["items"].as_array().unwrap().is_empty());
    assert_eq!(after_del["retiredAcceptances"]["taskIds"], json!(["t1"]));
    assert_eq!(
        after_del["retiredAcceptances"]["resultHashes"],
        json!([old_acc["resultHash"]])
    );

    // Client clearing retiredAcceptances is ignored by the server.
    let mut wiped = after_del.clone();
    wiped["retiredAcceptances"] = json!({"taskIds": [], "resultHashes": []});
    let kept = save(&owner, &after_del, wiped).unwrap().value;
    assert_eq!(kept["retiredAcceptances"], after_del["retiredAcceptances"]);

    // Recreating deleted task ID with fresh output or copied acceptance cannot be re-accepted.
    let mut recreated = after_del.clone();
    recreated["items"] = json!([{
        "id": "t1",
        "title": "Recreated",
        "detail": "",
        "ownerIds": ["a"],
        "status": "active",
        "output": {"text": "Brand new text", "agentId": "a", "at": 1}
    }]);
    let saved_re = save(&owner, &after_del, recreated).unwrap().value;
    assert!(save(&owner, &saved_re, accept_task(&saved_re, 0, "a", json!([]))).is_err());

    let mut copied = saved_re.clone();
    copied["items"][0]["status"] = json!("done");
    copied["items"][0]["acceptance"] = old_acc;
    assert!(save(&owner, &saved_re, copied).is_err());

    // Brand-new task ID reusing deleted deliverable text is also rejected.
    let mut dup_hash = after_del.clone();
    dup_hash["items"] = json!([{
        "id": "t-dup",
        "title": "Reused",
        "detail": "",
        "ownerIds": ["b"],
        "status": "active",
        "output": {"text": "DRIFT ok", "agentId": "b", "at": 1}
    }]);
    let saved_dup = save(&owner, &after_del, dup_hash).unwrap().value;
    assert!(
        save(
            &owner,
            &saved_dup,
            accept_task(&saved_dup, 0, "b", json!([]))
        )
        .is_err()
    );

    // Brand-new task with fresh output succeeds and can be accepted (unblocks 500-item board cap).
    let mut fresh = after_del.clone();
    fresh["items"] = json!([{
        "id": "t-new",
        "title": "Next",
        "detail": "",
        "ownerIds": ["b"],
        "status": "active",
        "output": {"text": "Unique new deliverable", "agentId": "b", "at": 1}
    }]);
    let saved_fresh = save(&owner, &after_del, fresh).unwrap().value;
    let accepted_fresh = save(
        &owner,
        &saved_fresh,
        accept_task(&saved_fresh, 0, "b", json!([])),
    )
    .unwrap()
    .value;
    assert_eq!(
        accepted_fresh["items"][0]["acceptance"]["id"],
        "acc:4:ship:t-new"
    );
}

// A task that closed long ago leaves a full board by itself, and its result stays accepted.
#[test]
fn a_result_is_not_accepted_again_after_its_task_left_a_full_board() {
    let owner = actor("owner-1", true);
    let stored = with_stored_output();
    let accepted = accept_task(&stored, 0, "a", json!([]));
    let mut full = save(&owner, &stored, accepted).unwrap().value;
    full["items"][0]["since"] = json!(1);
    let closed = |n: u64| json!({"id": format!("n{n}"), "title": "Closed", "detail": "", "ownerIds": ["b"], "status": "done", "since": 1000 + n});
    let rows = full["items"].as_array_mut().unwrap();
    rows.extend((0..300).map(closed));
    let left = save(&owner, &full, full.clone()).unwrap().value;
    assert!(
        left["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["id"] != "t1")
    );

    let mut again = left.clone();
    let index = left["items"].as_array().unwrap().len();
    again["items"].as_array_mut().unwrap().push(json!({
        "id": "t2",
        "title": "Dup",
        "detail": "",
        "ownerIds": ["b"],
        "status": "active",
        "output": {"text": "drift ok", "agentId": "b", "at": 1}
    }));
    let again = save(&owner, &left, again).unwrap().value;
    assert_eq!(
        save(&owner, &again, accept_task(&again, index, "b", json!([]))).err(),
        Some("This result is already accepted in another task")
    );
}

#[test]
fn equal_default_contributions_put_remainder_on_author() {
    let owner = actor("owner-1", true);
    let old = json!({
        "scope": "ship",
        "items": [{
            "id": "t3",
            "title": "Joint",
            "detail": "",
            "ownerIds": ["b", "c", "a"],
            "status": "active",
            "output": {"text": "Three-way", "agentId": "a", "at": 1}
        }]
    });
    let saved = save(&owner, &Value::Null, old).unwrap().value;
    let acc = &save(&owner, &saved, accept_task(&saved, 0, "a", json!([])))
        .unwrap()
        .value["items"][0]["acceptance"];
    assert_eq!(
        acc["contributions"],
        json!([
            {"memberId": "a", "share": 34},
            {"memberId": "b", "share": 33},
            {"memberId": "c", "share": 33}
        ])
    );
}

/// F07 end to end on the server rule, in the order a team lives it: an order with difficulty 1-10 for two
/// people, waiting only with a reason, the agent's result, acceptance only by the owner through the one
/// ledger, the reward key once, removal only by the owner, and no second acceptance after removal.
#[test]
fn an_order_goes_from_assignment_to_accepted_report_and_stays_settled_after_removal() {
    let owner = actor("owner-1", true);
    let anna = actor("a", false);
    let order = |difficulty: Value| {
        json!({"scope": "ship", "items": [{
            "id": "t1", "title": "Calibrate", "detail": "", "ownerIds": ["a", "b"],
            "status": "pending", "difficulty": difficulty
        }]})
    };
    // 1. Difficulty outside 1-10 is refused by the server; inside it is stored.
    assert!(save(&owner, &Value::Null, order(json!(11))).is_err());
    let assigned = save(&owner, &Value::Null, order(json!(7))).unwrap().value;
    assert_eq!(assigned["items"][0]["ownerIds"], json!(["a", "b"]));
    // 2-3. A member waits only with a reason.
    let mut waiting = assigned.clone();
    waiting["items"][0]["status"] = json!("blocked");
    assert_eq!(
        save(&anna, &assigned, waiting.clone()).err(),
        Some("Give the reason for waiting")
    );
    waiting["items"][0]["reason"] = json!("Waiting for the drift log");
    let waited = save(&anna, &assigned, waiting).unwrap().value;
    // 4. The result is stamped by the server; a member writes their own as its doer, never another's.
    let mut reported = waited.clone();
    reported["items"][0]["status"] = json!("active");
    reported["items"][0]["output"] = json!({"text": "Drift is 0.2", "agentId": "a", "at": 1});
    assert!(save(&actor("b", false), &waited, reported.clone()).is_err());
    let reported = save(&owner, &waited, reported).unwrap();
    assert!(reported.grants.is_empty(), "a result alone pays nothing");
    let reported = reported.value;
    assert!(reported["items"][0]["output"]["at"].as_u64().unwrap() > 1);
    // 5. Only the owner accepts; the ledger keeps the difficulty, the author and both shares.
    let request = accept_task(&reported, 0, "a", json!([]));
    assert!(save(&anna, &reported, request.clone()).is_err());
    let accepted = save(&owner, &reported, request).unwrap();
    assert_eq!(accepted.grants, vec![("4:ship:t1".to_owned(), 3)]);
    let accepted = accepted.value;
    let ledger = accepted["items"][0]["acceptance"].clone();
    assert_eq!(ledger["difficulty"], 7);
    assert_eq!(ledger["outputAgentId"], "a");
    assert_eq!(
        ledger["contributions"],
        json!([{"memberId": "a", "share": 50}, {"memberId": "b", "share": 50}])
    );
    // 6. A member returns and closes it again: the same reward key, the ledger untouched.
    let mut reopened = accepted.clone();
    reopened["items"][0]["status"] = json!("active");
    let reopened = save(&anna, &accepted, reopened).unwrap().value;
    let mut closed = reopened.clone();
    closed["items"][0]["status"] = json!("done");
    let closed = save(&anna, &reopened, closed).unwrap();
    assert_eq!(closed.grants, vec![("4:ship:t1".to_owned(), 3)]);
    assert_eq!(closed.value["items"][0]["acceptance"], ledger);
    let closed = closed.value;
    // 7-8. Only the owner removes it; the ledger remembers it, so it is never accepted twice.
    let mut removed = closed.clone();
    removed["items"] = json!([]);
    assert!(save(&anna, &closed, removed.clone()).is_err());
    let removed = save(&owner, &closed, removed).unwrap().value;
    assert_eq!(removed["retiredAcceptances"]["taskIds"], json!(["t1"]));
    let mut again = removed.clone();
    again["items"] = json!([{
        "id": "t1", "title": "Calibrate", "detail": "", "ownerIds": ["a"], "status": "active",
        "difficulty": 10, "output": {"text": "Drift is 0.2", "agentId": "a", "at": 1}
    }]);
    let again = save(&owner, &removed, again).unwrap().value;
    assert_eq!(
        save(&owner, &again, accept_task(&again, 0, "a", json!([]))).err(),
        Some("A result of this task was already accepted")
    );
}

/// What an earlier version wrote for a task with a repository of a department: the fields are read and
/// saved as they are, the task is returned and accepted as any other, and an acceptance of that time
/// stays as it was.
#[test]
fn a_task_of_an_earlier_version_keeps_its_fields_and_is_accepted_as_any_other() {
    let mut board = with_stored_output();
    let row = &mut board["items"][0];
    row["repository"] = json!({"departmentId": "d1", "repositoryId": "r1"});
    row["review"] = json!({"reviewerId": "r", "status": "approved", "packet": {"commit": "abc"}});
    row["integration"] = json!({"head": "abc", "commit": "def"});
    row["decision"] = json!({"value": "keep", "head": "abc"});
    row["returns"] = json!(2);
    row["turnAt"] = json!(7);
    row["turnAt"] = json!(7);
    let boss = actor("captain", true);
    let saved = save(&boss, &board, board.clone()).unwrap().value;
    for key in [
        "repository",
        "review",
        "integration",
        "decision",
        "returns",
        "turnAt",
        "turnAt",
    ] {
        assert_eq!(saved["items"][0][key], board["items"][0][key], "{key}");
    }

    let agent = saved["items"][0]["output"]["agentId"]
        .as_str()
        .unwrap()
        .to_owned();
    let accepted = accept_task(&saved, 0, &agent, json!([]));
    let accepted = save(&boss, &saved, accepted).unwrap().value;
    assert!(accepted["items"][0]["acceptance"]["id"].is_string());

    let mut old = accepted.clone();
    old["items"][0]["acceptance"]["review"] = json!({"reviewerId": "r"});
    old["items"][0]["acceptance"]["acceptedWithoutReview"] = json!({"reason": "urgent"});
    let kept = save(&boss, &old, old.clone()).unwrap().value;
    assert_eq!(
        kept["items"][0]["acceptance"],
        old["items"][0]["acceptance"]
    );
    let mut changed = old.clone();
    changed["items"][0]["acceptance"]["acceptedWithoutReview"]["reason"] = json!("other");
    assert!(save(&boss, &old, changed).is_err());
}
