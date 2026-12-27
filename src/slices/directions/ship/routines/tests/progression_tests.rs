use super::super::*;
use super::{
    accepted_task, advance, board, ctx_with, from_persisted, member, open_task, to_persisted, xp_of,
};
use progression::{BoardTask, DEFAULT_SCALE, extract_board};
use serde_json::json;

fn solo_task(
    scope: &str,
    id: &str,
    goal: Option<&str>,
    diff: Option<u8>,
    hash: &str,
    who: &str,
) -> BoardTask {
    accepted_task(scope, id, goal, diff, hash, who, &[(who, 100)])
}

#[test]
fn f09_scales_xp_by_difficulty_and_defaults_to_fifty() {
    let mut st = State::new(13);
    let people = vec![member("a", "A", "agent")];
    let tasks = vec![
        solo_task("s", "d1", None, Some(1), "h1", "a"),
        solo_task("s", "d5", None, Some(5), "h5", "a"),
        solo_task("s", "d10", None, Some(10), "h10", "a"),
        solo_task("s", "dNone", None, None, "hn", "a"),
    ];
    advance(
        &mut st,
        &ctx_with(people, Some(board("s", &[], tasks))),
        1.0,
    );
    assert_eq!(xp_of(&st, "a"), 10 + 50 + 100 + 50);
    let levels: Vec<Option<u8>> = st.people[0]
        .progress
        .history
        .iter()
        .map(|h| h.difficulty_level)
        .collect();
    assert_eq!(levels, vec![Some(1), Some(5), Some(10), None]);
}

#[test]
fn f09_bare_done_and_unverified_output_award_zero_xp() {
    let raw = json!({
        "scope": "gate",
        "subgoals": [],
        "items": [
            { "id": "bare-done", "status": "done", "ownerIds": ["a"], "title": "Manual" },
            {
                "id": "output-no-acc",
                "status": "done",
                "ownerIds": ["a"],
                "title": "Output only",
                "output": { "text": "Ready", "agentId": "a", "at": 100 }
            },
            {
                "id": "bad-shares",
                "status": "done",
                "ownerIds": ["a"],
                "title": "Bad",
                "acceptance": {
                    "id": "acc:4:gate:bad-shares",
                    "acceptedBy": "owner",
                    "acceptedAt": 200,
                    "resultHash": "h-bad",
                    "outputAgentId": "a",
                    "outputAt": 100,
                    "contributions": [{ "memberId": "a", "share": 90 }]
                }
            }
        ]
    });
    let snap = extract_board(&raw).unwrap();
    let mut st = State::new(17);
    advance(
        &mut st,
        &ctx_with(vec![member("a", "A", "agent")], Some(snap)),
        1.0,
    );
    assert_eq!(xp_of(&st, "a"), 0);
    assert_eq!(st.people[0].progress.accepted_tasks, 0);
    assert!(st.ledger.awarded_tasks.is_empty());
}

#[test]
fn f09_team_shares_equal_custom_and_roles() {
    let mut st = State::new(19);
    let people = vec![
        member("a", "A", "agent"),
        member("b", "B", "agent"),
        member("c", "C", "human"),
    ];
    let tasks = vec![
        accepted_task(
            "sh",
            "t-custom",
            None,
            Some(10),
            "hc",
            "a",
            &[("a", 70), ("b", 30)],
        ),
        accepted_task(
            "sh",
            "t-equal",
            None,
            Some(10),
            "he",
            "a",
            &[("a", 34), ("b", 33), ("c", 33)],
        ),
    ];
    advance(
        &mut st,
        &ctx_with(people, Some(board("sh", &[], tasks))),
        1.0,
    );
    assert_eq!(
        (xp_of(&st, "a"), xp_of(&st, "b"), xp_of(&st, "c")),
        (70 + 34, 30 + 33, 33)
    );
    let reason_of = |id: &str, tid: &str| {
        st.people
            .iter()
            .find(|p| p.id == id)
            .unwrap()
            .progress
            .history
            .iter()
            .find(|h| h.task_id.as_deref() == Some(tid))
            .unwrap()
            .reason
            .clone()
    };
    assert_eq!(reason_of("a", "t-custom"), "task_lead");
    assert_eq!(reason_of("b", "t-custom"), "task_support");
    assert_eq!(reason_of("a", "t-equal"), "task_coauthor");
    assert_eq!(reason_of("b", "t-equal"), "task_coauthor");
    assert_eq!(reason_of("c", "t-equal"), "task_coauthor");
}

#[test]
fn f09_dedupes_task_key_acceptance_id_and_result_hash_and_preserves_legacy_state() {
    let mut st = State::new(21);
    let people = vec![member("a", "A", "agent"), member("b", "B", "agent")];
    let t1 = solo_task("dup", "t1", Some("g1"), Some(6), "same-hash", "a");
    let mut t2_dup_hash = solo_task("dup", "t2", Some("g2"), Some(8), "same-hash", "b");
    t2_dup_hash.acceptance.as_mut().unwrap().id = "acc:other".into();
    let mut t3_dup_acc = solo_task("dup", "t3", None, Some(8), "unique-hash", "b");
    t3_dup_acc.acceptance.as_mut().unwrap().id = t1.acceptance.as_ref().unwrap().id.clone();

    let b = board(
        "dup",
        &[("g1", "One"), ("g2", "Two")],
        vec![t1, t2_dup_hash, t3_dup_acc],
    );
    advance(&mut st, &ctx_with(people.clone(), Some(b)), 1.0);
    assert_eq!(xp_of(&st, "a"), 60 + DEFAULT_SCALE.subgoal_bonus_pool);
    assert_eq!(xp_of(&st, "b"), 0);
    assert!(!st.ledger.awarded_goals.contains("3:dup:goal:g2"));

    // Legacy state with already-awarded task_key stays intact and never double-awards.
    st.ledger.awarded_tasks.insert("3:dup:legacy-1".into());
    let legacy = solo_task("dup", "legacy-1", None, Some(10), "h-legacy", "b");
    let mut restored = from_persisted(to_persisted(&st)).unwrap();
    advance(
        &mut restored,
        &ctx_with(people, Some(board("dup", &[], vec![legacy]))),
        5.0,
    );
    assert_eq!(xp_of(&restored, "a"), 60 + DEFAULT_SCALE.subgoal_bonus_pool);
    assert_eq!(xp_of(&restored, "b"), 0);
}

#[test]
fn f09_frozen_credits_survive_exclusion_reassignment_and_move() {
    let mut st = State::new(29);
    let people1 = vec![
        member("ada", "Ada", "agent"),
        member("bo", "Bo", "agent"),
        member("newcomer", "New", "agent"),
    ];
    let t1 = solo_task("s-frz", "t1", Some("g1"), Some(6), "h1", "ada");
    let b1 = board(
        "s-frz",
        &[("g1", "Stage")],
        vec![t1.clone(), open_task("t2", Some("g1"), "active", &["bo"])],
    );
    advance(&mut st, &ctx_with(people1, Some(b1)), 1.0);
    assert_eq!(xp_of(&st, "ada"), 60);

    let t1_moved = BoardTask {
        goal_id: Some("g2".into()),
        owner_ids: vec!["newcomer".into()],
        ..t1
    };
    let t2_done = solo_task("s-frz", "t2", Some("g1"), Some(6), "h2", "bo");
    let b2 = board(
        "s-frz",
        &[("g1", "Stage"), ("g2", "Moved")],
        vec![t1_moved, t2_done],
    );
    let mut cx2 = ctx_with(
        vec![
            member("bo", "Bo", "agent"),
            member("newcomer", "New", "agent"),
        ],
        Some(b2),
    );
    cx2.lost.insert("ada".into());
    advance(&mut st, &cx2, 5.0);

    assert_eq!(xp_of(&st, "newcomer"), 0);
    assert_eq!(xp_of(&st, "bo"), 60 + 45);
    assert!(!st.ledger.awarded_goals.contains("5:s-frz:goal:g2"));
    let milestone = st
        .people
        .iter()
        .find(|p| p.id == "bo")
        .unwrap()
        .progress
        .history
        .iter()
        .find(|h| h.reason == "subgoal_completed")
        .unwrap();
    assert_eq!(
        milestone.participants,
        vec!["ada".to_owned(), "bo".to_owned()]
    );
}

#[test]
fn f09_deleting_awarded_accepted_task_preserves_xp_and_blocks_re_award() {
    let mut st = State::new(31);
    let people = vec![member("ada", "Ada", "agent"), member("bo", "Bo", "agent")];
    let t1 = solo_task("s-del", "t1", Some("g1"), Some(6), "hd1", "ada");
    let b1 = board(
        "s-del",
        &[("g1", "Stage")],
        vec![t1.clone(), open_task("t2", Some("g1"), "active", &["bo"])],
    );
    advance(&mut st, &ctx_with(people.clone(), Some(b1)), 1.0);
    assert_eq!(xp_of(&st, "ada"), 60);

    // Delete t1 from the board while closing g1 with t2: ada keeps XP and stage split stays 45/45.
    let t2_done = solo_task("s-del", "t2", Some("g1"), Some(6), "hd2", "bo");
    advance(
        &mut st,
        &ctx_with(
            people.clone(),
            Some(board("s-del", &[("g1", "Stage")], vec![t2_done.clone()])),
        ),
        5.0,
    );
    assert_eq!(xp_of(&st, "ada"), 60 + 45);
    assert_eq!(xp_of(&st, "bo"), 60 + 45);

    // Restoring or re-submitting deleted t1 never double-awards XP.
    advance(
        &mut st,
        &ctx_with(
            people,
            Some(board("s-del", &[("g1", "Stage")], vec![t1, t2_done])),
        ),
        10.0,
    );
    assert_eq!(xp_of(&st, "ada"), 60 + 45);
    assert_eq!(xp_of(&st, "bo"), 60 + 45);
}
