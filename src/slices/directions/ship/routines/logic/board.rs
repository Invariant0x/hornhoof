//! Public snapshot of the assignments board and serialized F09 progression records.
//! F09 consumes only verified public `acceptance` records stamped by `shared/assignments`.

use super::super::biography::Biography;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub const LEVEL_THRESHOLDS: [u32; 10] = [0, 100, 250, 450, 700, 1000, 1350, 1750, 2200, 2700];

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct XpAward {
    pub id: String,
    pub at: f64,
    pub xp: u32,
    pub pool_xp: u32,
    pub reason: String,
    pub difficulty: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub difficulty_level: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal_title: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub participants: Vec<String>,
    #[serde(default)]
    pub capped: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PersonProgress {
    #[serde(default = "default_level")]
    pub level: u8,
    #[serde(default = "default_level")]
    pub tier: u8,
    #[serde(default)]
    pub xp: u32,
    #[serde(default)]
    pub accepted_tasks: u32,
    #[serde(default)]
    pub level_floor_xp: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_level_xp: Option<u32>,
    #[serde(default)]
    pub xp_in_level: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xp_to_next: Option<u32>,
    #[serde(default)]
    pub history: Vec<XpAward>,
}

fn default_level() -> u8 {
    1
}

pub fn level_info(xp: u32) -> (u8, u8, u32, Option<u32>, u32, Option<u32>) {
    let mut level: u8 = 1;
    for (idx, &threshold) in LEVEL_THRESHOLDS.iter().enumerate() {
        if xp >= threshold {
            level = (idx + 1) as u8;
        }
    }
    let tier = match level {
        1..=2 => 1,
        3..=5 => 2,
        6..=8 => 3,
        _ => 4,
    };
    let floor = LEVEL_THRESHOLDS[(level - 1) as usize];
    let next = LEVEL_THRESHOLDS.get(level as usize).copied();
    (
        level,
        tier,
        floor,
        next,
        xp.saturating_sub(floor),
        next.map(|n| n.saturating_sub(xp)),
    )
}

pub fn new_progress() -> PersonProgress {
    let (level, tier, level_floor_xp, next_level_xp, xp_in_level, xp_to_next) = level_info(0);
    PersonProgress {
        level,
        tier,
        xp: 0,
        accepted_tasks: 0,
        level_floor_xp,
        next_level_xp,
        xp_in_level,
        xp_to_next,
        history: Vec::new(),
    }
}

impl Default for PersonProgress {
    fn default() -> Self {
        new_progress()
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Career {
    pub biography: Biography,
    pub progress: PersonProgress,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TaskCredit {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal_id: Option<String>,
    #[serde(default)]
    pub weights: BTreeMap<String, u32>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct BoardContribution {
    pub member_id: String,
    pub share: u32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct BoardAcceptance {
    pub id: String,
    pub accepted_by: String,
    pub accepted_at: u64,
    pub result_hash: String,
    pub output_agent_id: String,
    pub output_at: u64,
    pub difficulty: Option<u8>,
    pub goal_id: Option<String>,
    pub contributions: Vec<BoardContribution>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct BoardTask {
    pub id: String,
    pub goal_id: Option<String>,
    pub title: String,
    pub owner_ids: Vec<String>,
    pub status: String,
    pub acceptance: Option<BoardAcceptance>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BoardSnapshot {
    pub scope: String,
    pub subgoals: BTreeMap<String, String>,
    pub tasks: Vec<BoardTask>,
}

fn non_empty_str<'a>(obj: &'a Value, key: &str) -> Option<&'a str> {
    obj.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn extract_acceptance(item: &Value) -> Option<BoardAcceptance> {
    let acc = item.get("acceptance").filter(|v| v.is_object())?;
    let id = non_empty_str(acc, "id")?;
    let accepted_by = non_empty_str(acc, "acceptedBy")?;
    let result_hash = non_empty_str(acc, "resultHash")?;
    let output_agent_id = non_empty_str(acc, "outputAgentId")?;
    let accepted_at = acc
        .get("acceptedAt")
        .and_then(Value::as_u64)
        .filter(|&v| v > 0)?;
    let output_at = acc
        .get("outputAt")
        .and_then(Value::as_u64)
        .filter(|&v| v > 0)?;
    let difficulty = match acc.get("difficulty") {
        None => None,
        Some(v) => {
            let n = v.as_u64().filter(|&n| (1..=10).contains(&n))?;
            Some(n as u8)
        }
    };
    let goal_id = match acc.get("goalId") {
        None => None,
        Some(v) => Some(v.as_str()?.trim().to_owned()).filter(|s| !s.is_empty()),
    };
    let raw_contribs = acc.get("contributions").and_then(Value::as_array)?;
    if raw_contribs.is_empty() {
        return None;
    }
    let mut seen = BTreeSet::new();
    let mut sum: u32 = 0;
    let mut contributions = Vec::with_capacity(raw_contribs.len());
    for entry in raw_contribs {
        let member_id = non_empty_str(entry, "memberId")?;
        let share = entry
            .get("share")
            .and_then(Value::as_u64)
            .filter(|&s| (1..=100).contains(&s))? as u32;
        if !seen.insert(member_id) {
            return None;
        }
        sum += share;
        contributions.push(BoardContribution {
            member_id: member_id.to_owned(),
            share,
        });
    }
    if sum != 100 {
        return None;
    }
    Some(BoardAcceptance {
        id: id.to_owned(),
        accepted_by: accepted_by.to_owned(),
        accepted_at,
        result_hash: result_hash.to_owned(),
        output_agent_id: output_agent_id.to_owned(),
        output_at,
        difficulty,
        goal_id,
        contributions,
    })
}

pub fn extract_board(assignments: &Value) -> Option<BoardSnapshot> {
    let scope = assignments["scope"].as_str()?.trim();
    if scope.is_empty() {
        return None;
    }
    let mut subgoals = BTreeMap::new();
    for g in assignments["subgoals"].as_array().into_iter().flatten() {
        if let (Some(id), Some(title)) = (g["id"].as_str(), g["title"].as_str()) {
            subgoals.insert(id.to_owned(), title.to_owned());
        }
    }
    let mut tasks = Vec::new();
    for item in assignments["items"].as_array().into_iter().flatten() {
        let (Some(id), Some(status)) = (item["id"].as_str(), item["status"].as_str()) else {
            continue;
        };
        let owner_ids = item["ownerIds"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        tasks.push(BoardTask {
            id: id.to_owned(),
            goal_id: item["goalId"].as_str().map(str::to_owned),
            title: item["title"].as_str().unwrap_or_default().to_owned(),
            owner_ids,
            status: status.to_owned(),
            acceptance: extract_acceptance(item),
        });
    }
    Some(BoardSnapshot {
        scope: scope.to_owned(),
        subgoals,
        tasks,
    })
}
