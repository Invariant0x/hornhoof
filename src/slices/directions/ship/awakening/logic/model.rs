use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const AWAKENING_STATE_PATH: &str = "state/ship-awakening.json";
pub const MAX_HANDBOOK_ENTRIES: usize = 24;
pub const MAX_HANDBOOK_TITLE_CHARS: usize = 80;
pub const MAX_HANDBOOK_BODY_CHARS: usize = 320;
/// Legacy suspension reason retained solely to recognize and release old saves.
pub const SUSPENDED_TASK_REASON: &str =
    "Suspended automatically: zero active crew aboard. Awaken a colonist to resume.";

fn is_false(v: &bool) -> bool {
    !*v
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HandbookEntry {
    pub id: String,
    pub builtin: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    pub added_by: String,
    pub added_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AwakenedOnboarding {
    pub colonist_id: String,
    pub crew_member_id: String,
    pub pod_code: String,
    pub name: String,
    pub role_key: String,
    pub level: u8,
    pub memory_state: String,
    pub relations_state: String,
    pub handbook_attached: bool,
    pub handbook_edition: u64,
    pub awakened_at_ms: u64,
    pub awakened_at_km: u64,
    pub awakened_by: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SuspendedTaskRecord {
    pub task_id: String,
    pub title: String,
    pub previous_status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AwakeningStore {
    pub revision: u64,
    pub handbook_edition: u64,
    pub handbook: Vec<HandbookEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emergency_status: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub tasks_suspended: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub suspended_tasks: Vec<SuspendedTaskRecord>,
}

impl Default for AwakeningStore {
    fn default() -> Self {
        Self {
            revision: 0,
            handbook_edition: 1,
            handbook: vec![
                HandbookEntry {
                    id: "hb-watch-basics".to_string(),
                    builtin: true,
                    topic_key: Some("watch-basics".to_string()),
                    title: None,
                    body: None,
                    added_by: "ship".to_string(),
                    added_at_ms: 0,
                },
                HandbookEntry {
                    id: "hb-core-safety".to_string(),
                    builtin: true,
                    topic_key: Some("core-safety".to_string()),
                    title: None,
                    body: None,
                    added_by: "ship".to_string(),
                    added_at_ms: 0,
                },
                HandbookEntry {
                    id: "hb-cryo-orientation".to_string(),
                    builtin: true,
                    topic_key: Some("cryo-orientation".to_string()),
                    title: None,
                    body: None,
                    added_by: "ship".to_string(),
                    added_at_ms: 0,
                },
            ],
            emergency_status: None,
            tasks_suspended: false,
            suspended_tasks: Vec::new(),
        }
    }
}

pub fn has_legacy_suspension(doc: &AwakeningStore) -> bool {
    doc.tasks_suspended
        || !doc.suspended_tasks.is_empty()
        || doc
            .emergency_status
            .as_deref()
            .is_some_and(|s| s != "normal")
}

pub fn clear_legacy_suspension(doc: &mut AwakeningStore) {
    doc.tasks_suspended = false;
    doc.emergency_status = None;
    doc.revision += 1;
}

pub fn handbook_summary(doc: &AwakeningStore) -> String {
    let mut sections = Vec::new();
    for entry in &doc.handbook {
        let piece = if let Some(topic) = entry.topic_key.as_deref() {
            match topic {
                "watch-basics" => {
                    "Watch Routine & Handover: Verify cabin pressure, log shift observations cleanly, and hand over open tasks before rest."
                        .to_string()
                }
                "core-safety" => {
                    "Protected Core & Airlock Discipline: Core module 01 anchors the cryo-archive and cannot be detached."
                        .to_string()
                }
                "cryo-orientation" => {
                    "Post-Cryo Orientation: Begin at level 1 with fresh personal memory and neutral relations."
                        .to_string()
                }
                other => other.to_string(),
            }
        } else {
            let title = entry.title.as_deref().unwrap_or("Guidance").trim();
            let body = entry.body.as_deref().unwrap_or("").trim();
            if body.is_empty() {
                title.to_string()
            } else {
                format!("{title}: {body}")
            }
        };
        if !piece.is_empty() {
            sections.push(piece);
        }
    }
    sections.join(" | ").chars().take(3_000).collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArkSnapshot {
    pub revision: u64,
    pub archive_seed: u64,
    pub phase: String,
    pub distance_covered_km: u64,
    pub active_count: usize,
    pub sleeping_count: usize,
    pub total_living: usize,
    pub berth_capacity: usize,
    pub berth_occupied: usize,
    pub berth_available: usize,
    pub active_crew: Vec<Value>,
    pub sleepers: Vec<SleeperCandidate>,
    pub onboardings: Vec<AwakenedOnboarding>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SleeperCandidate {
    pub id: String,
    pub pod_code: String,
    pub name: String,
    pub role_key: String,
    pub dossier_key: String,
    pub trait_keys: Vec<String>,
    pub starting_level: u8,
    pub fresh_memory: bool,
    pub fresh_relations: bool,
    pub handbook_available: bool,
}

const DOSSIER_KEYS: &[&str] = &[
    "orbital-botany",
    "field-triage",
    "hull-diagnostics",
    "deep-navigation",
    "closed-loop-chem",
    "core-geology",
    "hydro-systems",
    "habitat-design",
    "signal-relay",
    "surface-mapping",
];

const TRAIT_KEYS: &[&str] = &[
    "methodical",
    "calm-under-pressure",
    "resourceful",
    "observant",
    "collaborative",
    "steady-hands",
    "curious",
    "pragmatic",
];

fn hash_str(seed: u64, text: &str) -> u64 {
    let mut h = seed ^ 0xcbf2_9ce4_8422_2325;
    for b in text.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

pub fn build_dossier(seed: u64, id: &str, role_key: &str) -> (String, Vec<String>) {
    let h1 = hash_str(seed, id);
    let h2 = hash_str(h1, role_key);
    let dossier = DOSSIER_KEYS[(h1 as usize) % DOSSIER_KEYS.len()].to_string();
    let t1_idx = (h2 as usize) % TRAIT_KEYS.len();
    let t2_idx = (t1_idx + 1 + ((h2 >> 16) as usize % (TRAIT_KEYS.len() - 1))) % TRAIT_KEYS.len();
    (
        dossier,
        vec![
            TRAIT_KEYS[t1_idx].to_string(),
            TRAIT_KEYS[t2_idx].to_string(),
        ],
    )
}

pub fn parse_ark_snapshot(raw: &Value) -> Option<ArkSnapshot> {
    let revision = raw["revision"].as_u64()?;
    let archive_seed = raw["archiveSeed"].as_u64().unwrap_or(1);
    let phase = raw["phase"].as_str().unwrap_or("in-transit").to_string();
    let distance_covered_km = raw["voyage"]["distanceCoveredKm"].as_u64().unwrap_or(0);
    let active_count = raw["counts"]["awake"].as_u64().unwrap_or(0) as usize;
    let sleeping_count = raw["counts"]["sleeping"].as_u64().unwrap_or(0) as usize;
    let total_living = raw["counts"]["totalLiving"]
        .as_u64()
        .unwrap_or((active_count + sleeping_count) as u64) as usize;
    let berth_capacity = raw["berths"]["capacity"].as_u64().unwrap_or(2) as usize;
    let berth_occupied = raw["berths"]["occupied"]
        .as_u64()
        .unwrap_or(active_count as u64) as usize;
    let berth_available = raw["berths"]["available"]
        .as_u64()
        .unwrap_or(berth_capacity.saturating_sub(berth_occupied) as u64)
        as usize;
    let active_crew = raw["activeCrew"].as_array().cloned().unwrap_or_default();

    let mut sleepers = Vec::new();
    let mut onboardings = Vec::new();
    for pod in raw["colonists"].as_array().into_iter().flatten() {
        let Some(status) = pod["status"].as_str() else {
            continue;
        };
        let (Some(id), Some(pod_code), Some(name), Some(role_key)) = (
            pod["id"].as_str(),
            pod["podCode"].as_str(),
            pod["name"].as_str(),
            pod["roleKey"].as_str(),
        ) else {
            continue;
        };
        if status == "sleeping" {
            let (dossier_key, trait_keys) = build_dossier(archive_seed, id, role_key);
            sleepers.push(SleeperCandidate {
                id: id.to_string(),
                pod_code: pod_code.to_string(),
                name: name.to_string(),
                role_key: role_key.to_string(),
                dossier_key,
                trait_keys,
                starting_level: 1,
                fresh_memory: true,
                fresh_relations: true,
                handbook_available: true,
            });
        } else if status == "awake" || pod["wokeAtMs"].as_u64().is_some() {
            let fresh_memory = pod["freshMemory"].as_bool().unwrap_or(true);
            onboardings.push(AwakenedOnboarding {
                colonist_id: id.to_string(),
                crew_member_id: pod["crewMemberId"].as_str().unwrap_or(id).to_string(),
                pod_code: pod_code.to_string(),
                name: name.to_string(),
                role_key: role_key.to_string(),
                level: pod["level"].as_u64().unwrap_or(1) as u8,
                memory_state: if fresh_memory {
                    "fresh".to_string()
                } else {
                    "retained".to_string()
                },
                relations_state: pod["relationsState"]
                    .as_str()
                    .unwrap_or("neutral")
                    .to_string(),
                handbook_attached: pod["sharedHandbookReceived"].as_bool().unwrap_or(true),
                handbook_edition: pod["handbookEdition"].as_u64().unwrap_or(1),
                awakened_at_ms: pod["wokeAtMs"].as_u64().unwrap_or(0),
                awakened_at_km: pod["wokeAtKm"].as_u64().unwrap_or(0),
                awakened_by: pod["wokeBy"].as_str().unwrap_or("ship").to_string(),
            });
        }
    }
    onboardings.sort_by_key(|item| item.awakened_at_ms);

    Some(ArkSnapshot {
        revision,
        archive_seed,
        phase,
        distance_covered_km,
        active_count,
        sleeping_count,
        total_living,
        berth_capacity,
        berth_occupied,
        berth_available,
        active_crew,
        sleepers,
        onboardings,
    })
}

pub fn response_payload(doc: &AwakeningStore, ark: &ArkSnapshot, paused: bool) -> Value {
    json!({
        "revision": doc.revision,
        "arkRevision": ark.revision,
        "paused": paused,
        "phase": ark.phase,
        "counts": {
            "sleeping": ark.sleeping_count,
            "awake": ark.active_count,
            "totalLiving": ark.total_living,
        },
        "berths": {
            "capacity": ark.berth_capacity,
            "occupied": ark.berth_occupied,
            "available": ark.berth_available,
        },
        "handbook": {
            "edition": doc.handbook_edition,
            "entries": doc.handbook,
        },
        "activeCrew": ark.active_crew,
        "candidates": ark.sleepers,
        "onboardings": ark.onboardings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_suspension_flags_are_detected_and_cleared_cleanly() {
        let legacy: AwakeningStore = serde_json::from_value(json!({
            "revision": 3,
            "handbookEdition": 2,
            "handbook": [],
            "emergencyStatus": "tasks-suspended-propose-awakening",
            "tasksSuspended": true,
            "proposedCandidateId": "cryo-01",
            "emergencyEventLogged": true,
            "suspendedTasks": [
                { "taskId": "t-1", "title": "Repair", "previousStatus": "active" }
            ]
        }))
        .unwrap();
        assert!(has_legacy_suspension(&legacy));

        let mut cleared = legacy;
        cleared.suspended_tasks.clear();
        clear_legacy_suspension(&mut cleared);
        assert!(!has_legacy_suspension(&cleared));
        assert_eq!(cleared.revision, 4);
        assert_eq!(cleared.emergency_status, None);
        assert!(!cleared.tasks_suspended);
    }

    #[test]
    fn parse_ark_snapshot_derives_canonical_onboardings_and_response_omits_emergency() {
        let raw = json!({
            "revision": 4,
            "archiveSeed": 77,
            "phase": "landed",
            "counts": { "sleeping": 1, "awake": 2, "totalLiving": 3 },
            "berths": { "capacity": 2, "occupied": 2, "available": 0 },
            "voyage": { "distanceCoveredKm": 4200 },
            "activeCrew": [],
            "colonists": [
                {
                    "id": "cryo-01",
                    "podCode": "POD-01",
                    "name": "Nadia Okafor",
                    "roleKey": "botanist",
                    "status": "awake",
                    "level": 1,
                    "freshMemory": true,
                    "sharedHandbookReceived": true,
                    "relationsState": "neutral",
                    "handbookEdition": 2,
                    "resolvedEmergency": true,
                    "wokeAtKm": 4200,
                    "wokeAtMs": 12345,
                    "wokeBy": "Captain Aria"
                },
                {
                    "id": "cryo-02",
                    "podCode": "POD-02",
                    "name": "Kenji Sato",
                    "roleKey": "medic",
                    "status": "sleeping"
                }
            ]
        });
        let snap = parse_ark_snapshot(&raw).unwrap();
        assert_eq!(snap.sleepers.len(), 1);
        assert_eq!(snap.onboardings.len(), 1);
        assert_eq!(snap.onboardings[0].colonist_id, "cryo-01");
        assert_eq!(snap.onboardings[0].handbook_edition, 2);

        let payload = response_payload(&AwakeningStore::default(), &snap, false);
        assert!(payload.get("emergency").is_none());
        assert!(payload["onboardings"][0].get("resolvedEmergency").is_none());
    }
}
