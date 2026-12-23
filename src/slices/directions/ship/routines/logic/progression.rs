//! F09: 10-level server-side XP progression driven strictly by verified public
//! `shared/assignments` acceptance records. Configurable `10 * difficulty` scale,
//! idempotent across task/acceptance/result keys, dampened against splitting with no 0-XP lock.

use super::{
    Person, State,
    biography::{self, Biography, MemoryEntry, record_memory, trim_title},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[path = "board.rs"]
pub mod board;
pub use board::{
    BoardAcceptance, BoardSnapshot, BoardTask, Career, PersonProgress, TaskCredit, XpAward,
    extract_board, level_info, new_progress,
};

/// Flattened F05/F09 state ledger persisted at the top level of `state/ship-routines.json`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Ledger {
    #[serde(default)]
    pub careers: BTreeMap<String, Career>,
    #[serde(default)]
    pub awarded_tasks: BTreeSet<String>,
    #[serde(default)]
    pub awarded_results: BTreeSet<String>,
    #[serde(default)]
    pub awarded_goals: BTreeSet<String>,
    #[serde(default)]
    pub subgoal_xp_spent: BTreeMap<String, u32>,
    #[serde(default)]
    pub unlinked_xp_spent: BTreeMap<String, u32>,
    #[serde(default)]
    pub task_goal_home: BTreeMap<String, String>,
    #[serde(default)]
    pub task_credits: BTreeMap<String, TaskCredit>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProgressionScale {
    pub xp_per_difficulty: u32,
    pub default_difficulty: u8,
    pub subgoal_bonus_pool: u32,
    pub subgoal_full_budget: u32,
    pub subgoal_diminished_pct: u32,
    pub unlinked_full_budget: u32,
    pub unlinked_diminished_pct: u32,
    pub min_diminished_xp: u32,
}

pub const DEFAULT_SCALE: ProgressionScale = ProgressionScale {
    xp_per_difficulty: 10,
    default_difficulty: 5,
    subgoal_bonus_pool: 90,
    subgoal_full_budget: 240,
    subgoal_diminished_pct: 25,
    unlinked_full_budget: 240,
    unlinked_diminished_pct: 50,
    min_diminished_xp: 5,
};

pub const MAX_XP_HISTORY: usize = 30;

pub fn recompute_progress(p: &mut PersonProgress) {
    let (level, tier, floor, next, in_level, to_next) = level_info(p.xp);
    p.level = level;
    p.tier = tier;
    p.level_floor_xp = floor;
    p.next_level_xp = next;
    p.xp_in_level = in_level;
    p.xp_to_next = to_next;
}

/// Ensures loaded legacy states have deterministic biography and up-to-date derived XP fields.
pub fn ensure_profiles(st: &mut State) {
    let seed = st.seed;
    for p in &mut st.people {
        refresh_person(p, seed);
    }
}

pub fn refresh_person(p: &mut Person, seed: u64) {
    biography::ensure_biography(p, seed);
    recompute_progress(&mut p.progress);
}

pub fn archive_career(
    careers: &mut BTreeMap<String, Career>,
    id: &str,
    biography: Biography,
    progress: PersonProgress,
    permanently_lost: bool,
) {
    if permanently_lost {
        careers.remove(id);
    } else {
        careers.insert(
            id.to_owned(),
            Career {
                biography,
                progress,
            },
        );
    }
}

pub fn restore_or_init_profile(
    careers: &mut BTreeMap<String, Career>,
    seed: u64,
    id: &str,
    traits: &super::Traits,
    now: f64,
) -> (Biography, PersonProgress) {
    let (bio, mut progress) = match careers.remove(id) {
        Some(career) => (career.biography, career.progress),
        None => (
            biography::biography_for(seed, id, traits, now),
            new_progress(),
        ),
    };
    recompute_progress(&mut progress);
    (bio, progress)
}

fn split_proportional(weights: &[(String, u32)], pool: u32) -> Vec<(String, u32)> {
    let total: u64 = weights.iter().map(|(_, w)| u64::from(*w)).sum();
    if total == 0 {
        return Vec::new();
    }
    let mut parts: Vec<(String, u32, u64)> = weights
        .iter()
        .map(|(id, w)| {
            let numer = u64::from(pool) * u64::from(*w);
            (id.clone(), (numer / total) as u32, numer % total)
        })
        .collect();
    let used: u32 = parts.iter().map(|(_, share, _)| *share).sum();
    let mut left = pool.saturating_sub(used);
    let mut order: Vec<usize> = (0..parts.len()).collect();
    order.sort_by(|&a, &b| {
        parts[b]
            .2
            .cmp(&parts[a].2)
            .then(parts[a].0.cmp(&parts[b].0))
    });
    for idx in order {
        if left == 0 {
            break;
        }
        parts[idx].1 += 1;
        left -= 1;
    }
    parts
        .into_iter()
        .map(|(id, share, _)| (id, share))
        .collect()
}

fn contribution_reason(acc: &BoardAcceptance, member_id: &str, share: u32) -> &'static str {
    if acc.contributions.len() == 1 {
        return "task_lead";
    }
    let max_share = acc.contributions.iter().map(|c| c.share).max().unwrap_or(0);
    let min_share = acc.contributions.iter().map(|c| c.share).min().unwrap_or(0);
    if max_share.saturating_sub(min_share) <= 1 {
        return "task_coauthor";
    }
    let lead_id = acc
        .contributions
        .iter()
        .filter(|c| c.share == max_share)
        .max_by_key(|c| {
            (
                c.member_id == acc.output_agent_id,
                std::cmp::Reverse(c.member_id.as_str()),
            )
        })
        .map(|c| c.member_id.as_str());
    if lead_id == Some(member_id) && share == max_share {
        "task_lead"
    } else {
        "task_support"
    }
}

fn spend_task_pool(
    st: &mut State,
    board: &BoardSnapshot,
    goal_id: Option<&str>,
    scope_key: &str,
    base_pool: u32,
    scale: &ProgressionScale,
) -> (u32, bool, Option<String>) {
    let (spent_slot, budget, pct, goal_title) = match goal_id {
        Some(gid) => {
            let goal_key = format!("{}:{}:goal:{gid}", board.scope.len(), board.scope);
            (
                st.ledger.subgoal_xp_spent.entry(goal_key).or_insert(0),
                scale.subgoal_full_budget,
                scale.subgoal_diminished_pct,
                board.subgoals.get(gid).cloned(),
            )
        }
        None => (
            st.ledger
                .unlinked_xp_spent
                .entry(scope_key.to_owned())
                .or_insert(0),
            scale.unlinked_full_budget,
            scale.unlinked_diminished_pct,
            None,
        ),
    };
    let full_part = base_pool.min(budget.saturating_sub(*spent_slot));
    let overflow = base_pool.saturating_sub(full_part);
    let diminished_part = if overflow == 0 {
        0
    } else {
        ((overflow * pct + 50) / 100).max(scale.min_diminished_xp.min(overflow))
    };
    let pool = full_part + diminished_part;
    *spent_slot = spent_slot.saturating_add(full_part);
    (pool, pool < base_pool, goal_title)
}

fn grant_xp(
    st: &mut State,
    person_id: &str,
    award: XpAward,
    mem_key: &str,
    mem_kind: &str,
    accepted_inc: u32,
) {
    let Some(person) = st.people.iter_mut().find(|p| p.id == person_id) else {
        return;
    };
    let old_level = person.progress.level;
    person.progress.accepted_tasks += accepted_inc;
    person.progress.xp = person.progress.xp.saturating_add(award.xp);
    recompute_progress(&mut person.progress);
    let new_level = person.progress.level;
    let at = award.at;
    let title = award
        .task_title
        .clone()
        .or_else(|| award.goal_title.clone());
    let goal = award.goal_title.clone();
    let mem_id = format!("{mem_key}:{}:{person_id}", award.id);
    let peers: Vec<String> = award
        .participants
        .iter()
        .filter(|id| *id != person_id)
        .cloned()
        .collect();
    if award.xp > 0 {
        person.progress.history.push(award);
        let extra = person.progress.history.len().saturating_sub(MAX_XP_HISTORY);
        if extra > 0 {
            person.progress.history.drain(..extra);
        }
    }
    record_memory(
        &mut person.biography,
        MemoryEntry {
            id: mem_id,
            at,
            kind: mem_kind.into(),
            key: mem_key.into(),
            title,
            goal,
            with: peers,
            ..MemoryEntry::default()
        },
    );
    if new_level > old_level {
        for lvl in (old_level + 1)..=new_level {
            record_memory(
                &mut person.biography,
                MemoryEntry {
                    id: format!("lvl:{person_id}:{lvl}"),
                    at,
                    kind: "milestone".into(),
                    key: "memory.level_up".into(),
                    level: Some(lvl),
                    ..MemoryEntry::default()
                },
            );
        }
    }
}

fn award_single_task(
    st: &mut State,
    board: &BoardSnapshot,
    task: &BoardTask,
    acc: &BoardAcceptance,
    now: f64,
    scale: &ProgressionScale,
) -> bool {
    let scope_len = board.scope.len();
    let scope_key = format!("{scope_len}:{}", board.scope);
    let task_key = format!("{scope_len}:{}:{}", board.scope, task.id);
    let acc_key = format!("acc_seen:{}", acc.id);
    if st.ledger.awarded_tasks.contains(&task_key) || st.ledger.awarded_tasks.contains(&acc_key) {
        return false;
    }
    let result_key = format!("{scope_len}:{}:res:{}", board.scope, acc.result_hash);
    if st.ledger.awarded_results.contains(&result_key) {
        st.ledger.awarded_tasks.insert(task_key);
        st.ledger.awarded_tasks.insert(acc_key);
        return true;
    }
    if !acc
        .contributions
        .iter()
        .any(|c| st.people.iter().any(|p| p.id == c.member_id))
    {
        return false;
    }
    st.ledger.awarded_tasks.insert(task_key.clone());
    st.ledger.awarded_tasks.insert(acc_key);
    st.ledger.awarded_results.insert(result_key);
    let eff_diff = acc
        .difficulty
        .unwrap_or(scale.default_difficulty)
        .clamp(1, 10);
    let base_pool = u32::from(eff_diff) * scale.xp_per_difficulty;
    let pairs: Vec<(String, u32)> = acc
        .contributions
        .iter()
        .map(|c| (c.member_id.clone(), c.share))
        .collect();
    let weights: BTreeMap<String, u32> =
        split_proportional(&pairs, base_pool).into_iter().collect();
    st.ledger.task_credits.insert(
        task_key.clone(),
        TaskCredit {
            goal_id: acc.goal_id.clone(),
            weights,
        },
    );
    if let Some(gid) = &acc.goal_id {
        st.ledger.task_goal_home.insert(task_key, gid.clone());
    }
    let (pool, capped, goal_title) = spend_task_pool(
        st,
        board,
        acc.goal_id.as_deref(),
        &scope_key,
        base_pool,
        scale,
    );
    let shares = split_proportional(&pairs, pool);
    let participants: Vec<String> = pairs.into_iter().map(|(id, _)| id).collect();
    let task_title = trim_title(&task.title);
    let goal_title = goal_title.as_deref().and_then(trim_title);
    for (pid, xp) in shares {
        let raw_share = acc
            .contributions
            .iter()
            .find(|c| c.member_id == pid)
            .map_or(0, |c| c.share);
        let award = XpAward {
            id: acc.id.clone(),
            at: now,
            xp,
            pool_xp: base_pool,
            reason: contribution_reason(acc, &pid, raw_share).into(),
            difficulty: "standard".into(),
            difficulty_level: acc.difficulty,
            task_id: Some(task.id.clone()),
            task_title: task_title.clone(),
            goal_id: acc.goal_id.clone(),
            goal_title: goal_title.clone(),
            participants: participants.clone(),
            capped,
        };
        grant_xp(st, &pid, award, "memory.task_done", "decision", 1);
    }
    true
}

fn award_tasks(st: &mut State, board: &BoardSnapshot, now: f64, scale: &ProgressionScale) -> bool {
    let mut changed = false;
    for task in &board.tasks {
        if task.status == "done"
            && let Some(acc) = task.acceptance.as_ref()
        {
            changed |= award_single_task(st, board, task, acc, now, scale);
        }
    }
    changed
}

fn award_subgoals(
    st: &mut State,
    board: &BoardSnapshot,
    now: f64,
    scale: &ProgressionScale,
) -> bool {
    let mut changed = false;
    let scope_len = board.scope.len();
    let mut by_goal: BTreeMap<&str, Vec<&BoardTask>> = BTreeMap::new();
    for task in &board.tasks {
        if let Some(gid) = task.goal_id.as_deref() {
            by_goal.entry(gid).or_default().push(task);
        }
    }
    for (gid, items) in by_goal {
        let goal_key = format!("{scope_len}:{}:goal:{gid}", board.scope);
        if st.ledger.awarded_goals.contains(&goal_key) || !board.subgoals.contains_key(gid) {
            continue;
        }
        if !items
            .iter()
            .all(|t| matches!(t.status.as_str(), "done" | "cancelled"))
        {
            continue;
        }
        let has_origin_done = items.iter().filter(|t| t.status == "done").any(|t| {
            let key = format!("{scope_len}:{}:{}", board.scope, t.id);
            st.ledger
                .task_credits
                .get(&key)
                .is_some_and(|c| c.goal_id.as_deref() == Some(gid))
        });
        if !has_origin_done {
            continue;
        }
        let scope_prefix = format!("{scope_len}:{}:", board.scope);
        let mut stage_weights: BTreeMap<String, u32> = BTreeMap::new();
        for (key, credit) in &st.ledger.task_credits {
            if key.starts_with(&scope_prefix) && credit.goal_id.as_deref() == Some(gid) {
                for (pid, &w) in &credit.weights {
                    *stage_weights.entry(pid.clone()).or_insert(0) += w;
                }
            }
        }
        if stage_weights.is_empty() {
            continue;
        }
        st.ledger.awarded_goals.insert(goal_key.clone());
        let weights: Vec<(String, u32)> = stage_weights.into_iter().collect();
        let participants: Vec<String> = weights.iter().map(|(id, _)| id.clone()).collect();
        let goal_title = board.subgoals.get(gid).and_then(|t| trim_title(t));
        for (pid, xp) in split_proportional(&weights, scale.subgoal_bonus_pool) {
            let award = XpAward {
                id: goal_key.clone(),
                at: now,
                xp,
                pool_xp: scale.subgoal_bonus_pool,
                reason: "subgoal_completed".into(),
                difficulty: "milestone".into(),
                goal_id: Some(gid.to_owned()),
                goal_title: goal_title.clone(),
                participants: participants.clone(),
                ..XpAward::default()
            };
            grant_xp(st, &pid, award, "memory.subgoal_done", "milestone", 0);
        }
        changed = true;
    }
    changed
}

/// Processes newly verified `acceptance` records and closed subgoals exactly once.
pub fn sync_board(st: &mut State, board: &BoardSnapshot, now: f64) {
    let t_changed = award_tasks(st, board, now, &DEFAULT_SCALE);
    let g_changed = award_subgoals(st, board, now, &DEFAULT_SCALE);
    if t_changed || g_changed {
        st.revision += 1;
    }
}
