use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeSet, VecDeque};

pub const ARK_STATE_PATH: &str = "state/ship-ark.json";
pub const PROTECTED_CORE_MODULE_ID: u8 = 1;
pub const LIVING_QUARTERS_MODULE_ID: u8 = 10;
pub const CRYO_GALLERY_MODULE_ID: u8 = 16;
pub const CREW_QUARTERS_MODULE_ID: u8 = 25;
pub const CORE_BERTHS: usize = 2;
pub const QUARTERS_BERTHS: usize = 4;
pub const SHIP_SPEED_KM_PER_SEC: u64 = 103;
pub const TARGET_DISTANCE_KM: u64 = 4_500_000;
pub const MAX_JOURNEY_LOG: usize = 160;
pub const MAX_PROCESSED_REQUESTS: usize = 64;
pub const MAX_LANDING_NOTE_CHARS: usize = 240;
pub const DEFAULT_POD_COUNT: usize = 10;
/// Cap any single tick so pauses or server downtime never create a catch-up jump.
pub const MAX_TICK_DELTA_MS: u64 = 5_000;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum VoyagePhase {
    InTransit,
    ApproachReady,
    Landed,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum ColonistStatus {
    Sleeping,
    Awake,
    Deceased,
    Exiled,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CryoColonist {
    pub id: String,
    pub pod_code: String,
    pub name: String,
    pub role_key: String,
    pub status: ColonistStatus,
    #[serde(default = "default_level")]
    pub level: u8,
    #[serde(default)]
    pub fresh_memory: bool,
    #[serde(default)]
    pub shared_handbook_received: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relations_state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handbook_edition: Option<u64>,
    #[serde(default)]
    pub resolved_emergency: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub woke_at_km: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub woke_at_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub woke_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crew_member_id: Option<String>,
    #[serde(default)]
    pub enrolled_in_crew: bool,
}

impl CryoColonist {
    pub fn crew_id(&self) -> &str {
        self.crew_member_id.as_deref().unwrap_or(self.id.as_str())
    }
}

fn default_level() -> u8 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ActivePerson {
    pub id: String,
    pub name: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pod_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub woke_at_km: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RouteWaypoint {
    pub key: String,
    pub distance_km: u64,
    pub is_final: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct JourneyLogEntry {
    pub id: String,
    #[serde(default = "default_slice")]
    pub slice: String,
    pub kind: String,
    pub at_ms: u64,
    pub at_km: u64,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<Value>,
}

fn default_slice() -> String {
    "ark".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LandingSummary {
    pub destination_key: String,
    pub landed_at_ms: u64,
    pub landed_by: String,
    pub total_distance_km: u64,
    pub total_active_flight_ms: u64,
    pub total_rescued: usize,
    pub awake_at_landing: usize,
    pub cryo_delivered: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub captain_note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ArkStore {
    pub revision: u64,
    #[serde(default)]
    pub archive_seed: u64,
    pub phase: VoyagePhase,
    pub destination_key: String,
    pub target_distance_km: u64,
    pub distance_covered_km: u64,
    pub active_flight_ms: u64,
    #[serde(default)]
    pub last_tick_at_ms: Option<u64>,
    #[serde(default)]
    pub reached_waypoints: BTreeSet<String>,
    #[serde(default)]
    pub lost_active_ids: BTreeSet<String>,
    pub colonists: Vec<CryoColonist>,
    #[serde(default)]
    pub processed_awaken_requests: VecDeque<String>,
    #[serde(default)]
    pub landing_summary: Option<LandingSummary>,
    #[serde(default)]
    pub journey_log: Vec<JourneyLogEntry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BerthSummary {
    pub capacity: usize,
    pub occupied: usize,
    pub available: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LivingCounts {
    pub sleeping: usize,
    pub awake: usize,
    pub total_living: usize,
}

const FIRST_NAMES: &[&str] = &[
    "Nadia", "Kenji", "Maren", "Diego", "Amina", "Lukas", "Sora", "Elena", "Tariq", "Claire",
    "Mateo", "Hana", "Idris", "Freya", "Rohan", "Celine", "Yuki", "Soren", "Leila", "Bram", "Ines",
    "Dario", "Mei", "Oskar",
];

const LAST_NAMES: &[&str] = &[
    "Okafor",
    "Sato",
    "Lindqvist",
    "Morales",
    "Haddad",
    "Novak",
    "Takahashi",
    "Popescu",
    "Mansour",
    "Moreau",
    "Silva",
    "Kowalski",
    "Bauer",
    "Diallo",
    "Reyes",
    "Chen",
    "Nordin",
    "Alvarez",
    "Petrov",
    "Costa",
    "Varga",
    "Kato",
    "Farah",
    "Dumont",
];

const ROLE_KEYS: &[&str] = &[
    "botanist",
    "medic",
    "engineer",
    "navigator",
    "chemist",
    "geologist",
    "hydroponist",
    "architect",
    "comms-tech",
    "surveyor",
    "cryo-steward",
    "hull-technician",
];

fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

pub fn generate_sleepers(seed: u64, count: usize) -> Vec<CryoColonist> {
    let mut rng = if seed == 0 {
        0x517c_c1b7_2722_0a95
    } else {
        seed
    };

    let mut first_idx: Vec<usize> = (0..FIRST_NAMES.len()).collect();
    let mut last_idx: Vec<usize> = (0..LAST_NAMES.len()).collect();
    let mut role_idx: Vec<usize> = (0..ROLE_KEYS.len()).collect();

    for slice in [&mut first_idx, &mut last_idx, &mut role_idx] {
        for i in (1..slice.len()).rev() {
            let j = (splitmix64(&mut rng) as usize) % (i + 1);
            slice.swap(i, j);
        }
    }

    let total = count.min(FIRST_NAMES.len()).min(LAST_NAMES.len());
    let mut pods = Vec::with_capacity(total);
    for i in 0..total {
        let pod_num = i + 1;
        let name = format!("{} {}", FIRST_NAMES[first_idx[i]], LAST_NAMES[last_idx[i]]);
        let role_key = ROLE_KEYS[role_idx[i % role_idx.len()]];
        pods.push(CryoColonist {
            id: format!("cryo-{pod_num:02}"),
            pod_code: format!("POD-{pod_num:02}"),
            name,
            role_key: role_key.to_string(),
            status: ColonistStatus::Sleeping,
            level: 1,
            fresh_memory: true,
            shared_handbook_received: false,
            relations_state: None,
            handbook_edition: None,
            resolved_emergency: false,
            woke_at_km: None,
            woke_at_ms: None,
            woke_by: None,
            crew_member_id: None,
            enrolled_in_crew: false,
        });
    }
    pods
}

impl ArkStore {
    pub fn with_seed(seed: u64, initial_awake: usize) -> Self {
        let colonists = generate_sleepers(seed, DEFAULT_POD_COUNT);
        let sleeping = colonists.len();
        let total = initial_awake + sleeping;
        let mut store = Self {
            revision: 0,
            archive_seed: seed,
            phase: VoyagePhase::InTransit,
            destination_key: "new-horizon-basin".to_string(),
            target_distance_km: TARGET_DISTANCE_KM,
            distance_covered_km: 0,
            active_flight_ms: 0,
            last_tick_at_ms: None,
            reached_waypoints: BTreeSet::new(),
            lost_active_ids: BTreeSet::new(),
            colonists,
            processed_awaken_requests: VecDeque::new(),
            landing_summary: None,
            journey_log: Vec::new(),
        };
        push_log(
            &mut store,
            "ark",
            "voyage-started",
            0,
            format!(
                "Ark departed with {initial_awake} active and {sleeping} sleeping in protected core 01"
            ),
            json!({
                "awake": initial_awake,
                "sleeping": sleeping,
                "totalLiving": total,
                "destinationKey": "new-horizon-basin",
            }),
        );
        store
    }
}

pub fn game_waypoints() -> Vec<RouteWaypoint> {
    vec![
        RouteWaypoint {
            key: "cinder-relay".to_string(),
            distance_km: 750_000,
            is_final: false,
        },
        RouteWaypoint {
            key: "vesper-well".to_string(),
            distance_km: 1_800_000,
            is_final: false,
        },
        RouteWaypoint {
            key: "aurora-shelf".to_string(),
            distance_km: 3_150_000,
            is_final: false,
        },
        RouteWaypoint {
            key: "new-horizon-basin".to_string(),
            distance_km: TARGET_DISTANCE_KM,
            is_final: true,
        },
    ]
}

pub fn berth_capacity(built_modules: &BTreeSet<u8>) -> usize {
    let mut cap = CORE_BERTHS;
    if built_modules.contains(&LIVING_QUARTERS_MODULE_ID) {
        cap += QUARTERS_BERTHS;
    }
    if built_modules.contains(&CREW_QUARTERS_MODULE_ID) {
        cap += QUARTERS_BERTHS;
    }
    cap
}

/// Selects a crew member ID that never collides with any existing entry in `workspace/crew`.
/// Uses `base_id` when unoccupied; otherwise derives a deterministic `ark-<seed>-<base_id>` ID.
pub fn choose_safe_crew_id(seed: u64, base_id: &str, occupied_ids: &[String]) -> String {
    if !occupied_ids.iter().any(|id| id == base_id) {
        return base_id.to_string();
    }
    let prefix = format!("ark-{:08x}-{base_id}", seed as u32);
    if !occupied_ids.iter().any(|id| id == &prefix) {
        return prefix;
    }
    for n in 2u32.. {
        let candidate = format!("{prefix}-{n}");
        if !occupied_ids.iter().any(|id| id == &candidate) {
            return candidate;
        }
    }
    prefix
}

pub fn merge_active_crew(project_crew: &[ActivePerson], doc: &ArkStore) -> Vec<ActivePerson> {
    let mut list: Vec<ActivePerson> = project_crew
        .iter()
        .filter(|p| !doc.lost_active_ids.contains(&p.id))
        .cloned()
        .collect();
    for c in &doc.colonists {
        let cid = c.crew_id();
        if c.status == ColonistStatus::Awake && !doc.lost_active_ids.contains(cid) {
            if let Some(existing) = list.iter_mut().find(|p| p.id == cid) {
                existing.kind = "awakened".to_string();
                existing.role_key = Some(c.role_key.clone());
                existing.pod_code = Some(c.pod_code.clone());
                existing.woke_at_km = c.woke_at_km;
            } else if !c.enrolled_in_crew {
                // Only keep an un-enrolled awake colonist while crash recovery finishes enrollment.
                // Once `enrolled_in_crew == true`, absence from `workspace/crew` means the owner
                // manually dismissed them — respect dismissal and never resurrect them.
                list.push(ActivePerson {
                    id: cid.to_string(),
                    name: c.name.clone(),
                    kind: "awakened".to_string(),
                    role_label: None,
                    role_key: Some(c.role_key.clone()),
                    pod_code: Some(c.pod_code.clone()),
                    woke_at_km: c.woke_at_km,
                });
            }
        }
    }
    list
}

pub fn living_counts(doc: &ArkStore, active_crew: &[ActivePerson]) -> LivingCounts {
    let sleeping = doc
        .colonists
        .iter()
        .filter(|c| c.status == ColonistStatus::Sleeping)
        .count();
    let awake = active_crew.len();
    LivingCounts {
        sleeping,
        awake,
        total_living: sleeping + awake,
    }
}

pub fn berth_summary(built_modules: &BTreeSet<u8>, active_crew: &[ActivePerson]) -> BerthSummary {
    let capacity = berth_capacity(built_modules);
    let occupied = active_crew.len();
    BerthSummary {
        capacity,
        occupied,
        available: capacity.saturating_sub(occupied),
    }
}

pub fn push_log(
    doc: &mut ArkStore,
    slice: &str,
    kind: &str,
    at_ms: u64,
    summary: String,
    meta: Value,
) {
    let id = format!("ark-evt-{}-{}", at_ms, doc.journey_log.len() + 1);
    doc.journey_log.push(JourneyLogEntry {
        id,
        slice: slice.to_string(),
        kind: kind.to_string(),
        at_ms,
        at_km: doc.distance_covered_km,
        summary,
        meta: Some(meta),
    });
    if doc.journey_log.len() > MAX_JOURNEY_LOG {
        let excess = doc.journey_log.len() - MAX_JOURNEY_LOG;
        doc.journey_log.drain(0..excess);
    }
}

pub fn remember_awaken_request(doc: &mut ArkStore, request_id: String) {
    doc.processed_awaken_requests.push_back(request_id);
    while doc.processed_awaken_requests.len() > MAX_PROCESSED_REQUESTS {
        doc.processed_awaken_requests.pop_front();
    }
}

/// Advances voyage distance during unpaused Play without modifying global ship speed.
/// Freezes cleanly on pause and caps each step at `MAX_TICK_DELTA_MS` so pauses or
/// server downtime never cause catch-up jumps.
pub fn advance_voyage(
    doc: &mut ArkStore,
    now_ms: u64,
    paused: bool,
    last_resumed_at_ms: Option<u64>,
    time_scale: u64,
) -> bool {
    if doc.phase != VoyagePhase::InTransit {
        if doc.last_tick_at_ms.is_some() {
            doc.last_tick_at_ms = None;
            return true;
        }
        return false;
    }

    if paused {
        if doc.last_tick_at_ms.is_some() {
            doc.last_tick_at_ms = None;
            return true;
        }
        return false;
    }

    let scale = time_scale.clamp(1, 100_000);
    let anchor = match (doc.last_tick_at_ms, last_resumed_at_ms) {
        (Some(prev), Some(resumed)) => prev.max(resumed),
        (Some(prev), None) => prev,
        (None, Some(resumed)) => resumed.min(now_ms),
        (None, None) => {
            doc.last_tick_at_ms = Some(now_ms);
            return true;
        }
    };

    let raw_delta_ms = now_ms.saturating_sub(anchor);
    if raw_delta_ms == 0 {
        if doc.last_tick_at_ms != Some(now_ms) {
            doc.last_tick_at_ms = Some(now_ms);
            return true;
        }
        return false;
    }

    let real_delta_ms = raw_delta_ms.min(MAX_TICK_DELTA_MS);
    let scaled_delta_ms = real_delta_ms.saturating_mul(scale);
    let next_flight_ms = doc.active_flight_ms.saturating_add(scaled_delta_ms);
    let total_km_from_flight = (next_flight_ms / 1_000).saturating_mul(SHIP_SPEED_KM_PER_SEC);
    let next_distance_km = total_km_from_flight
        .max(doc.distance_covered_km)
        .min(doc.target_distance_km);

    doc.active_flight_ms = next_flight_ms;
    doc.distance_covered_km = next_distance_km;
    doc.last_tick_at_ms = Some(now_ms);

    for wp in game_waypoints() {
        if !wp.is_final
            && doc.distance_covered_km >= wp.distance_km
            && doc.reached_waypoints.insert(wp.key.clone())
        {
            push_log(
                doc,
                "ark",
                "waypoint-reached",
                now_ms,
                format!("Passed waypoint {} at {} km", wp.key, wp.distance_km),
                json!({
                    "waypointKey": wp.key,
                    "distanceKm": wp.distance_km,
                }),
            );
        }
    }

    if doc.distance_covered_km >= doc.target_distance_km {
        doc.distance_covered_km = doc.target_distance_km;
        doc.phase = VoyagePhase::ApproachReady;
        doc.last_tick_at_ms = None;
        if doc.reached_waypoints.insert(doc.destination_key.clone()) {
            let destination_key = doc.destination_key.clone();
            let target_distance_km = doc.target_distance_km;
            push_log(
                doc,
                "ark",
                "approach-reached",
                now_ms,
                format!("Reached orbital approach at {destination_key} ({target_distance_km} km)"),
                json!({
                    "destinationKey": destination_key,
                    "distanceKm": target_distance_km,
                }),
            );
        }
    }

    true
}

pub fn nearest_target(doc: &ArkStore) -> Value {
    let waypoints = game_waypoints();
    let target = waypoints
        .iter()
        .find(|wp| doc.distance_covered_km < wp.distance_km)
        .or_else(|| waypoints.last());

    match target {
        Some(wp) => {
            let remaining = wp.distance_km.saturating_sub(doc.distance_covered_km);
            json!({
                "key": wp.key,
                "distanceKm": wp.distance_km,
                "remainingKm": remaining,
                "isFinal": wp.is_final,
            })
        }
        None => json!({
            "key": doc.destination_key,
            "distanceKm": doc.target_distance_km,
            "remainingKm": doc.target_distance_km.saturating_sub(doc.distance_covered_km),
            "isFinal": true,
        }),
    }
}

pub fn state_payload(
    doc: &ArkStore,
    built_modules: &BTreeSet<u8>,
    project_crew: &[ActivePerson],
    paused: bool,
) -> Value {
    let active_crew = merge_active_crew(project_crew, doc);
    let counts = living_counts(doc, &active_crew);
    let berths = berth_summary(built_modules, &active_crew);
    let remaining_km = doc
        .target_distance_km
        .saturating_sub(doc.distance_covered_km);
    let progress_pct = if doc.target_distance_km == 0 {
        100u8
    } else {
        ((doc.distance_covered_km.saturating_mul(100)) / doc.target_distance_km).min(100) as u8
    };
    let waypoints: Vec<Value> = game_waypoints()
        .into_iter()
        .map(|wp| {
            let reached = doc.distance_covered_km >= wp.distance_km
                || doc.reached_waypoints.contains(&wp.key);
            json!({
                "key": wp.key,
                "distanceKm": wp.distance_km,
                "isFinal": wp.is_final,
                "reached": reached,
            })
        })
        .collect();

    json!({
        "revision": doc.revision,
        "archiveSeed": doc.archive_seed,
        "phase": doc.phase,
        "paused": paused,
        "core": {
            "moduleId": PROTECTED_CORE_MODULE_ID,
            "code": "01",
            "key": "pilot-cabin",
            "protected": true,
            "detachable": false,
            "cryoGalleryBuilt": built_modules.contains(&CRYO_GALLERY_MODULE_ID),
        },
        "berths": {
            "capacity": berths.capacity,
            "occupied": berths.occupied,
            "available": berths.available,
        },
        "counts": {
            "sleeping": counts.sleeping,
            "awake": counts.awake,
            "lost": doc.lost_active_ids.len(),
            "totalLiving": counts.total_living,
        },
        "lostIds": doc.lost_active_ids,
        "activeCrew": active_crew,
        "voyage": {
            "speedKmPerSec": SHIP_SPEED_KM_PER_SEC,
            "distanceCoveredKm": doc.distance_covered_km,
            "targetDistanceKm": doc.target_distance_km,
            "remainingDistanceKm": remaining_km,
            "progressPct": progress_pct,
            "activeFlightMs": doc.active_flight_ms,
            "destinationKey": doc.destination_key,
            "destinationDefinedBy": "game",
            "nearestTarget": nearest_target(doc),
            "waypoints": waypoints,
        },
        "colonists": doc.colonists,
        "landingSummary": doc.landing_summary,
        "journeyLog": doc.journey_log,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn captain_only() -> Vec<ActivePerson> {
        vec![ActivePerson {
            id: "captain".to_string(),
            name: "Captain Aria".to_string(),
            kind: "captain".to_string(),
            role_label: Some("Captain".to_string()),
            role_key: None,
            pod_code: None,
            woke_at_km: None,
        }]
    }

    #[test]
    fn different_seeds_generate_distinct_stable_sleepers_without_fake_active_crew() {
        let a1 = ArkStore::with_seed(101, 1);
        let a2 = ArkStore::with_seed(101, 1);
        let b = ArkStore::with_seed(202, 1);

        assert_eq!(a1.colonists, a2.colonists, "same seed must be stable");
        assert_ne!(
            a1.colonists
                .iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>(),
            b.colonists
                .iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>(),
            "different installations must receive distinct cryo rosters"
        );
        assert!(
            a1.colonists
                .iter()
                .all(|c| c.status == ColonistStatus::Sleeping),
            "fresh archive must contain zero invented active crew"
        );
    }

    #[test]
    fn awakening_preserves_total_living_with_real_captain_and_respects_berth_capacity() {
        let mut doc = ArkStore::with_seed(42, 1);
        let base_crew = captain_only();
        let active0 = merge_active_crew(&base_crew, &doc);
        let c0 = living_counts(&doc, &active0);
        assert_eq!(c0.sleeping, 10);
        assert_eq!(c0.awake, 1);
        assert_eq!(c0.total_living, 11);

        let core_only = BTreeSet::from([1]);
        let b0 = berth_summary(&core_only, &active0);
        assert_eq!(b0.capacity, 2);
        assert_eq!(b0.occupied, 1);
        assert_eq!(b0.available, 1);

        doc.colonists[0].status = ColonistStatus::Awake;
        let active1 = merge_active_crew(&base_crew, &doc);
        let c1 = living_counts(&doc, &active1);
        assert_eq!(c1.sleeping, 9);
        assert_eq!(c1.awake, 2);
        assert_eq!(c1.total_living, c0.total_living);

        let b1 = berth_summary(&core_only, &active1);
        assert_eq!(b1.available, 0);

        let with_quarters = BTreeSet::from([1, 10]);
        let b2 = berth_summary(&with_quarters, &active1);
        assert_eq!(b2.capacity, 6);
        assert_eq!(b2.available, 4);
    }

    #[test]
    fn voyage_advances_during_play_freezes_on_pause_and_reaches_approach() {
        let mut doc = ArkStore::with_seed(7, 1);
        assert!(advance_voyage(&mut doc, 1_000, false, None, 10_000));
        assert_eq!(doc.distance_covered_km, 0);

        // 1s real * 10_000x = 10_000s -> 1_030_000 km
        assert!(advance_voyage(&mut doc, 2_000, false, None, 10_000));
        assert_eq!(doc.distance_covered_km, 1_030_000);
        assert!(doc.reached_waypoints.contains("cinder-relay"));
        assert_eq!(nearest_target(&doc)["key"], "vesper-well");

        // Pause freezes progress and drops anchor so resume never back-counts paused time
        assert!(advance_voyage(&mut doc, 3_000, true, None, 10_000));
        assert!(doc.last_tick_at_ms.is_none());
        assert!(!advance_voyage(&mut doc, 60_000, true, None, 10_000));
        assert_eq!(doc.distance_covered_km, 1_030_000);

        // Resume at 60_000, tick at 64_000 -> +40_000s * 103 km/s -> clamps at 4_500_000 km
        assert!(advance_voyage(
            &mut doc,
            64_000,
            false,
            Some(60_000),
            10_000
        ));
        assert_eq!(doc.distance_covered_km, TARGET_DISTANCE_KM);
        assert_eq!(doc.phase, VoyagePhase::ApproachReady);
        assert!(doc.reached_waypoints.contains("new-horizon-basin"));
    }
}
