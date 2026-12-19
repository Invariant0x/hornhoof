use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const AWAKENING_STATE_PATH: &str = "state/ship-awakening.json";
pub const MAX_HANDBOOK_ENTRIES: usize = 24;
pub const MAX_HANDBOOK_TITLE_CHARS: usize = 80;
pub const MAX_HANDBOOK_BODY_CHARS: usize = 320;
pub const SUSPENDED_TASK_REASON: &str =
    "Suspended automatically: zero active crew aboard. Awaken a colonist to resume.";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum EmergencyStatus {
    Normal,
    TasksSuspendedProposeAwakening,
    CrewExhausted,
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
    pub resolved_emergency: bool,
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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ExhaustionOutcome {
    pub recorded_at_ms: u64,
    pub at_km: u64,
    pub reason_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AwakeningStore {
    pub revision: u64,
    pub handbook_edition: u64,
    pub handbook: Vec<HandbookEntry>,
    pub emergency_status: EmergencyStatus,
    pub tasks_suspended: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposed_candidate_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exhaustion_outcome: Option<ExhaustionOutcome>,
    #[serde(default)]
    pub emergency_event_logged: bool,
    #[serde(default)]
    pub exhaustion_event_logged: bool,
    #[serde(default)]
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
            emergency_status: EmergencyStatus::Normal,
            tasks_suspended: false,
            proposed_candidate_id: None,
            exhaustion_outcome: None,
            emergency_event_logged: false,
            exhaustion_event_logged: false,
            suspended_tasks: Vec::new(),
        }
    }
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
            // Canonical awakening fact recorded once in Ark — identical whether awakened via F26 or F41.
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
                resolved_emergency: pod["resolvedEmergency"].as_bool().unwrap_or(false),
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

/// Identifies real game tasks (`active` / `pending`) in `workspace/assignments`
/// that have not yet been captured for emergency suspension.
pub fn collect_tasks_to_suspend(
    assignments: &Value,
    already_suspended: &[SuspendedTaskRecord],
) -> Vec<SuspendedTaskRecord> {
    let mut fresh = Vec::new();
    for item in assignments["items"].as_array().into_iter().flatten() {
        let (Some(id), Some(status)) = (item["id"].as_str(), item["status"].as_str()) else {
            continue;
        };
        if !matches!(status, "active" | "pending") {
            continue;
        }
        if already_suspended.iter().any(|rec| rec.task_id == id) {
            continue;
        }
        fresh.push(SuspendedTaskRecord {
            task_id: id.to_string(),
            title: item["title"].as_str().unwrap_or(id).to_string(),
            previous_status: status.to_string(),
            previous_reason: item["reason"].as_str().map(str::to_string),
        });
    }
    fresh
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmergencyTransition {
    None,
    EnteredAwakenProposal,
    EnteredCrewExhausted,
}

/// Evaluates zero-active-crew automation against live counts (used by both
/// background `boot.rs` automation and HTTP handlers).
pub fn reconcile_emergency_from_counts(
    store: &mut AwakeningStore,
    active_count: usize,
    sleeping_count: usize,
    first_sleeper_id: Option<&str>,
    distance_covered_km: u64,
    now_ms: u64,
) -> (bool, EmergencyTransition) {
    let mut changed = false;
    let mut transition = EmergencyTransition::None;

    if active_count == 0 {
        if sleeping_count > 0 {
            let proposed = first_sleeper_id.map(str::to_string);
            if store.emergency_status != EmergencyStatus::TasksSuspendedProposeAwakening
                || !store.tasks_suspended
                || store.proposed_candidate_id != proposed
            {
                store.emergency_status = EmergencyStatus::TasksSuspendedProposeAwakening;
                store.tasks_suspended = true;
                store.proposed_candidate_id = proposed;
                store.exhaustion_outcome = None;
                changed = true;
            }
            if !store.emergency_event_logged {
                transition = EmergencyTransition::EnteredAwakenProposal;
            }
        } else {
            if store.emergency_status != EmergencyStatus::CrewExhausted || !store.tasks_suspended {
                store.emergency_status = EmergencyStatus::CrewExhausted;
                store.tasks_suspended = true;
                store.proposed_candidate_id = None;
                store.exhaustion_outcome = Some(ExhaustionOutcome {
                    recorded_at_ms: now_ms,
                    at_km: distance_covered_km,
                    reason_key: "no-active-and-no-sleepers".to_string(),
                });
                changed = true;
            }
            if !store.exhaustion_event_logged {
                transition = EmergencyTransition::EnteredCrewExhausted;
            }
        }
    } else if store.emergency_status != EmergencyStatus::Normal
        || store.tasks_suspended
        || store.proposed_candidate_id.is_some()
        || store.emergency_event_logged
    {
        store.emergency_status = EmergencyStatus::Normal;
        store.tasks_suspended = false;
        store.proposed_candidate_id = None;
        store.emergency_event_logged = false;
        changed = true;
    }

    (changed, transition)
}

pub fn reconcile_emergency(
    store: &mut AwakeningStore,
    ark: &ArkSnapshot,
    now_ms: u64,
) -> (bool, EmergencyTransition) {
    reconcile_emergency_from_counts(
        store,
        ark.active_count,
        ark.sleeping_count,
        ark.sleepers.first().map(|s| s.id.as_str()),
        ark.distance_covered_km,
        now_ms,
    )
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
        "emergency": {
            "status": doc.emergency_status,
            "tasksSuspended": doc.tasks_suspended,
            "suspendedTaskCount": doc.suspended_tasks.len(),
            "suspendedTasks": doc.suspended_tasks,
            "proposedCandidateId": doc.proposed_candidate_id,
            "exhaustionOutcome": doc.exhaustion_outcome,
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

    fn snap(active: usize, sleepers: usize) -> ArkSnapshot {
        let pods = (1..=sleepers)
            .map(|i| SleeperCandidate {
                id: format!("cryo-{i:02}"),
                pod_code: format!("POD-{i:02}"),
                name: format!("Colonist {i}"),
                role_key: "botanist".to_string(),
                dossier_key: "orbital-botany".to_string(),
                trait_keys: vec!["methodical".to_string(), "observant".to_string()],
                starting_level: 1,
                fresh_memory: true,
                fresh_relations: true,
                handbook_available: true,
            })
            .collect();
        ArkSnapshot {
            revision: 1,
            archive_seed: 42,
            phase: "in-transit".to_string(),
            distance_covered_km: 12_000,
            active_count: active,
            sleeping_count: sleepers,
            total_living: active + sleepers,
            berth_capacity: 2,
            berth_occupied: active,
            berth_available: 2usize.saturating_sub(active),
            active_crew: Vec::new(),
            sleepers: pods,
            onboardings: Vec::new(),
        }
    }

    #[test]
    fn zero_active_with_sleepers_suspends_tasks_and_proposes_awakening_then_clears_when_awakened() {
        let mut store = AwakeningStore::default();
        let (changed, tr) = reconcile_emergency(&mut store, &snap(0, 3), 5_000);
        assert!(changed);
        assert_eq!(tr, EmergencyTransition::EnteredAwakenProposal);
        assert_eq!(
            store.emergency_status,
            EmergencyStatus::TasksSuspendedProposeAwakening
        );
        assert!(store.tasks_suspended);
        assert_eq!(store.proposed_candidate_id.as_deref(), Some("cryo-01"));

        let (changed2, tr2) = reconcile_emergency(&mut store, &snap(1, 2), 6_000);
        assert!(changed2);
        assert_eq!(tr2, EmergencyTransition::None);
        assert_eq!(store.emergency_status, EmergencyStatus::Normal);
        assert!(!store.tasks_suspended);
        assert!(store.proposed_candidate_id.is_none());
    }

    #[test]
    fn zero_active_and_zero_sleepers_triggers_distinct_crew_exhaustion_outcome() {
        let mut store = AwakeningStore::default();
        let (changed, tr) = reconcile_emergency(&mut store, &snap(0, 0), 9_000);
        assert!(changed);
        assert_eq!(tr, EmergencyTransition::EnteredCrewExhausted);
        assert_eq!(store.emergency_status, EmergencyStatus::CrewExhausted);
        assert!(store.tasks_suspended);
        assert!(store.proposed_candidate_id.is_none());
        let outcome = store.exhaustion_outcome.as_ref().unwrap();
        assert_eq!(outcome.reason_key, "no-active-and-no-sleepers");
        assert_eq!(outcome.at_km, 12_000);
    }

    #[test]
    fn tasks_to_suspend_are_captured_with_their_earlier_status_and_reason() {
        let board = json!({
            "scope": "voyage",
            "items": [
                { "id": "t-1", "title": "Repair scrubber", "detail": "", "ownerIds": ["captain"], "status": "active" },
                { "id": "t-2", "title": "Chart relay", "detail": "", "ownerIds": [], "status": "pending", "reason": "Waiting for telemetry" },
                { "id": "t-3", "title": "Finished check", "detail": "", "ownerIds": [], "status": "done" }
            ]
        });
        let captured = collect_tasks_to_suspend(&board, &[]);
        assert_eq!(captured.len(), 2);
        assert_eq!(captured[0].task_id, "t-1");
        assert_eq!(captured[0].previous_status, "active");
        assert_eq!(captured[1].task_id, "t-2");
        assert_eq!(
            captured[1].previous_reason.as_deref(),
            Some("Waiting for telemetry")
        );
    }

    #[test]
    fn parse_ark_snapshot_derives_canonical_onboardings_from_ark_colonists() {
        let raw = json!({
            "revision": 4,
            "archiveSeed": 77,
            "phase": "in-transit",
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
        assert!(snap.onboardings[0].resolved_emergency);
    }
}
