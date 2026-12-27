use super::*;
use progression::{
    BoardAcceptance, BoardSnapshot, BoardTask, DEFAULT_SCALE,
    board::{BoardContribution, LEVEL_THRESHOLDS},
    level_info,
};
use std::sync::Arc;

fn cat() -> Arc<Catalog> {
    Arc::new(Catalog::parse(include_str!("places.json")))
}

fn member(id: &str, name: &str, _kind: &str) -> Member {
    Member {
        id: id.into(),
        name: name.into(),
    }
}

/// The world at second `to`, everything decided by then carried out.
fn advance(st: &mut State, cx: &Context, to: f64) {
    st.t = to;
    run(st, cx, to);
}

fn to_persisted(st: &State) -> serde_json::Value {
    serde_json::to_value(st).unwrap()
}

fn from_persisted(value: serde_json::Value) -> Result<State, String> {
    serde_json::from_value(value).map_err(|e| e.to_string())
}

fn ctx_with(members: Vec<Member>, board: Option<BoardSnapshot>) -> Context {
    let mut cx = Context::new(cat());
    cx.members = members;
    cx.board = board;
    cx.settle()
}

fn accepted_task(
    scope: &str,
    id: &str,
    goal_id: Option<&str>,
    difficulty: Option<u8>,
    result_hash: &str,
    author: &str,
    contributions: &[(&str, u32)],
) -> BoardTask {
    let owner_ids: Vec<String> = contributions.iter().map(|(m, _)| (*m).to_owned()).collect();
    BoardTask {
        id: id.into(),
        goal_id: goal_id.map(str::to_owned),
        title: format!("Task {id}"),
        owner_ids,
        status: "done".into(),
        acceptance: Some(BoardAcceptance {
            id: format!("acc:{}:{scope}:{id}", scope.len()),
            accepted_by: "owner-1".into(),
            accepted_at: 200,
            result_hash: result_hash.into(),
            output_agent_id: author.into(),
            output_at: 100,
            difficulty,
            goal_id: goal_id.map(str::to_owned),
            contributions: contributions
                .iter()
                .map(|(m, share)| BoardContribution {
                    member_id: (*m).to_owned(),
                    share: *share,
                })
                .collect(),
        }),
    }
}

fn open_task(id: &str, goal_id: Option<&str>, status: &str, owners: &[&str]) -> BoardTask {
    BoardTask {
        id: id.into(),
        goal_id: goal_id.map(str::to_owned),
        title: format!("Task {id}"),
        owner_ids: owners.iter().map(|s| (*s).to_owned()).collect(),
        status: status.into(),
        acceptance: None,
    }
}

fn board(scope: &str, subgoals: &[(&str, &str)], tasks: Vec<BoardTask>) -> BoardSnapshot {
    BoardSnapshot {
        scope: scope.into(),
        subgoals: subgoals
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        tasks,
    }
}

fn xp_of(st: &State, id: &str) -> u32 {
    st.people.iter().find(|p| p.id == id).unwrap().progress.xp
}

#[test]
fn f05_biography_persists_across_rename_restart_and_temporary_absence_not_inherited_by_new_id() {
    let mut st = State::new(42);
    let b = board(
        "goal-a",
        &[("g1", "Course")],
        vec![accepted_task(
            "goal-a",
            "t1",
            Some("g1"),
            Some(6),
            "h-t1",
            "m0",
            &[("m0", 100)],
        )],
    );
    let cx = ctx_with(vec![member("m0", "Ada", "agent")], Some(b.clone()));
    advance(&mut st, &cx, 1.0);
    let orig_bio = st.people[0].biography.clone();
    let orig_traits = st.people[0].traits.clone();
    assert!(!orig_bio.origin.is_empty());
    assert!(!orig_bio.motivation.is_empty());
    assert!(!orig_bio.temperament.is_empty());
    assert!(!orig_bio.wardrobe_style.is_empty());
    assert!(
        orig_bio
            .memory
            .iter()
            .any(|m| m.key == "memory.task_done" && m.title.as_deref() == Some("Task t1"))
    );

    let saved = to_persisted(&st);
    let mut st = from_persisted(saved).unwrap();
    let cx_renamed = ctx_with(vec![member("m0", "Ada Prime", "agent")], Some(b.clone()));
    advance(&mut st, &cx_renamed, 5.0);
    assert_eq!(st.people[0].name, "Ada Prime");
    assert_eq!(st.people[0].traits, orig_traits);
    assert_eq!(st.people[0].biography, orig_bio);
    assert_eq!(
        st.people[0].progress.xp,
        60 + DEFAULT_SCALE.subgoal_bonus_pool
    );

    let cx_away = ctx_with(vec![], Some(b.clone()));
    advance(&mut st, &cx_away, 50.0);
    advance(&mut st, &cx_away, 85.0);
    assert!(st.people.is_empty());
    advance(&mut st, &cx_renamed, 90.0);
    assert_eq!(st.people[0].biography, orig_bio);
    assert_eq!(
        st.people[0].progress.xp,
        60 + DEFAULT_SCALE.subgoal_bonus_pool
    );

    let mut cx_lost = ctx_with(vec![], Some(b));
    cx_lost.lost.insert("m0".into());
    advance(&mut st, &cx_lost, 95.0);
    assert!(st.people.is_empty() && st.ledger.careers.contains_key("m0"));
    let cx_new = ctx_with(vec![member("m1", "Newcomer", "agent")], None);
    advance(&mut st, &cx_new, 100.0);
    let newcomer = &st.people[0];
    assert_eq!(newcomer.id, "m1");
    assert!(newcomer.biography.memory.is_empty());
    assert_eq!(newcomer.progress.level, 1);
    assert_eq!(newcomer.progress.xp, 0);
}

#[test]
fn f05_memory_is_bounded() {
    let mut st = State::new(3);
    advance(
        &mut st,
        &ctx_with(vec![member("m0", "Ada", "agent")], None),
        1.0,
    );
    for n in 0..40 {
        biography::record_memory(
            &mut st.people[0].biography,
            biography::MemoryEntry {
                id: format!("ev-{n}"),
                at: n as f64,
                kind: "life".into(),
                key: "memory.evacuated".into(),
                ..biography::MemoryEntry::default()
            },
        );
    }
    assert_eq!(
        st.people[0].biography.memory.len(),
        biography::MAX_MEMORY_ENTRIES
    );
}

#[test]
fn f09_all_ten_levels_and_thresholds_match_specification() {
    for (idx, &threshold) in LEVEL_THRESHOLDS.iter().enumerate() {
        let want_level = (idx + 1) as u8;
        let (lvl, tier, floor, next, in_lvl, to_next) = level_info(threshold);
        assert_eq!(lvl, want_level);
        assert_eq!(floor, threshold);
        assert_eq!(in_lvl, 0);
        let expected_tier = match want_level {
            1..=2 => 1,
            3..=5 => 2,
            6..=8 => 3,
            _ => 4,
        };
        assert_eq!(tier, expected_tier);
        if want_level < 10 {
            assert_eq!(next, Some(LEVEL_THRESHOLDS[idx + 1]));
            assert_eq!(to_next, Some(LEVEL_THRESHOLDS[idx + 1] - threshold));
        } else {
            assert_eq!(next, None);
            assert_eq!(to_next, None);
        }
    }
    assert_eq!(level_info(5000).0, 10);
    assert_eq!(level_info(5000).3, None);
}

#[test]
fn f09_anti_splitting_dampens_but_never_locks_level_ten() {
    // Free project (0 subgoals) reaches Level 10 cleanly with dampening above unlinked budget.
    let mut free_st = State::new(9);
    let people = vec![member("a", "A", "agent")];
    let free_tasks: Vec<BoardTask> = (0..60)
        .map(|n| {
            accepted_task(
                "free",
                &format!("u{n}"),
                None,
                Some(10),
                &format!("hf-{n}"),
                "a",
                &[("a", 100)],
            )
        })
        .collect();
    advance(
        &mut free_st,
        &ctx_with(people.clone(), Some(board("free", &[], free_tasks))),
        1.0,
    );
    let fp = &free_st.people[0].progress;
    assert_eq!(fp.level, 10);
    assert!(fp.xp >= LEVEL_THRESHOLDS[9]);
    assert!(
        fp.xp < 60 * 100,
        "dampening must reduce overflow below linear"
    );
    assert!(fp.history.iter().any(|h| h.capped));
    assert_eq!(DEFAULT_SCALE.xp_per_difficulty, 10);

    // Single-subgoal project also reaches Level 10 cleanly without permanent 0-XP lock.
    let mut one_st = State::new(10);
    let sub_tasks: Vec<BoardTask> = (0..110)
        .map(|n| {
            accepted_task(
                "one",
                &format!("t{n}"),
                Some("g1"),
                Some(10),
                &format!("hs-{n}"),
                "a",
                &[("a", 100)],
            )
        })
        .collect();
    advance(
        &mut one_st,
        &ctx_with(people, Some(board("one", &[("g1", "Only")], sub_tasks))),
        1.0,
    );
    let sp = &one_st.people[0].progress;
    assert_eq!(sp.level, 10);
    assert!(sp.xp >= LEVEL_THRESHOLDS[9]);
    assert!(sp.xp < 110 * 100);
    assert!(sp.history.iter().any(|h| h.capped));
}

#[path = "progression_tests.rs"]
mod progression_tests;
