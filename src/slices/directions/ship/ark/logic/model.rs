use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeSet, VecDeque};

pub const ARK_STATE_PATH: &str = "state/ship-ark.json";
const PROTECTED_CORE_MODULE_ID: u8 = 1;
const LIVING_QUARTERS_MODULE_ID: u8 = 10;
const CRYO_GALLERY_MODULE_ID: u8 = 16;
const CREW_QUARTERS_MODULE_ID: u8 = 25;
const CORE_BERTHS: usize = 2;
const QUARTERS_BERTHS: usize = 4;
const SHIP_SPEED_KM_PER_SEC: u64 = 103;
const MAX_JOURNEY_LOG: usize = 160;
const MAX_PROCESSED_REQUESTS: usize = 64;
const DEFAULT_POD_COUNT: usize = 10;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum ColonistStatus {
    Sleeping,
    /// An old save may call a colonist who is gone `deceased` or `exiled`: its id is in `lost_active_ids`.
    #[serde(alias = "deceased", alias = "exiled")]
    Awake,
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

/// The end of the voyage: the goal that failed for good, and where the flight stopped.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Wreck {
    pub goal: String,
    pub at_ms: u64,
    pub active_ms: u64,
    pub distance_km: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ArkStore {
    pub revision: u64,
    #[serde(default)]
    pub archive_seed: u64,
    #[serde(default)]
    pub distance_covered_km: u64,
    #[serde(default)]
    pub active_flight_ms: u64,
    #[serde(default)]
    pub lost_active_ids: BTreeSet<String>,
    pub colonists: Vec<CryoColonist>,
    #[serde(default)]
    pub processed_awaken_requests: VecDeque<String>,
    #[serde(default)]
    pub journey_log: Vec<JourneyLogEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wreck: Option<Wreck>,
    /// The company's clock when the flight now counted began.
    #[serde(default)]
    pub flight_from_ms: u64,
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
            distance_covered_km: 0,
            active_flight_ms: 0,
            lost_active_ids: BTreeSet::new(),
            colonists,
            processed_awaken_requests: VecDeque::new(),
            journey_log: Vec::new(),
            wreck: None,
            flight_from_ms: 0,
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
            }),
        );
        store
    }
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

/// Selects a crew member ID that never collides with any existing entry in `shared/crew`.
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
                // Once `enrolled_in_crew == true`, absence from `shared/crew` means the owner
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

/// Where the flight stopped, kept for good and written into the journey.
pub fn record_wreck(doc: &mut ArkStore, goal: &str, at_ms: u64, active_ms: u64, distance_km: u64) {
    doc.distance_covered_km = distance_km;
    push_log(
        doc,
        "ark",
        "voyage-ended",
        at_ms,
        format!("The ship was wrecked: the goal «{goal}» failed"),
        json!({ "goal": goal }),
    );
    doc.wreck = Some(Wreck {
        goal: goal.to_owned(),
        at_ms,
        active_ms,
        distance_km,
    });
}

/// Computes `(active_flight_ms, distance_covered_km)` from the single company clock.
/// When `state/control.json` exists, distance is strictly `elapsed_s * 103 km/s` with no cap
/// and no addition to any legacy `distance_covered_km`.
/// When `state/control.json` is absent, falls back to the persisted fields without ticking.
pub fn compute_flight_metrics(doc: &ArkStore, company_elapsed_ms: Option<u64>) -> (u64, u64) {
    if let Some(elapsed_ms) = company_elapsed_ms {
        let distance_km = (elapsed_ms / 1_000).saturating_mul(SHIP_SPEED_KM_PER_SEC);
        (elapsed_ms, distance_km)
    } else {
        let active_ms = doc.active_flight_ms;
        let distance_km = (active_ms / 1_000)
            .saturating_mul(SHIP_SPEED_KM_PER_SEC)
            .max(doc.distance_covered_km);
        (active_ms, distance_km)
    }
}

pub fn state_payload(
    doc: &ArkStore,
    built_modules: &BTreeSet<u8>,
    project_crew: &[ActivePerson],
    paused: bool,
    active_flight_ms: u64,
    distance_covered_km: u64,
) -> Value {
    let active_crew = merge_active_crew(project_crew, doc);
    let counts = living_counts(doc, &active_crew);
    let berths = berth_summary(built_modules, &active_crew);
    // A colonist who is gone is not in the archive any more.
    let colonists: Vec<&CryoColonist> = doc
        .colonists
        .iter()
        .filter(|c| {
            c.status == ColonistStatus::Sleeping || !doc.lost_active_ids.contains(c.crew_id())
        })
        .collect();

    json!({
        "revision": doc.revision,
        "archiveSeed": doc.archive_seed,
        "phase": "in-transit",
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
            "distanceCoveredKm": distance_covered_km,
            "activeFlightMs": active_flight_ms,
        },
        "colonists": colonists,
        "journeyLog": doc.journey_log,
        "wreck": doc.wreck,
        "flightFromMs": doc.flight_from_ms,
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
    fn an_old_save_with_a_colonist_who_is_gone_loads_and_does_not_show_them() {
        for word in ["deceased", "exiled"] {
            let mut saved = serde_json::to_value(ArkStore::with_seed(42, 1)).unwrap();
            saved["colonists"][0]["status"] = json!(word);
            saved["lostActiveIds"] = json!(["cryo-01"]);
            let doc: ArkStore = serde_json::from_value(saved).unwrap();
            let shown = state_payload(&doc, &BTreeSet::from([1]), &captain_only(), false, 0, 0);
            assert_eq!(shown["counts"]["awake"], 1);
            assert_eq!(shown["counts"]["sleeping"], 9);
            assert_eq!(shown["colonists"].as_array().unwrap().len(), 9);
        }
    }

    #[test]
    fn flight_metrics_use_company_clock_without_cap_or_double_counting_and_fall_back_when_absent() {
        let mut doc = ArkStore::with_seed(7, 1);
        assert_eq!(compute_flight_metrics(&doc, None), (0, 0));
        assert_eq!(compute_flight_metrics(&doc, Some(4_000)), (4_000, 412));

        // Beyond former 4,500,000 km limit: 50,000 s * 103 km/s = 5,150,000 km (no cap!)
        assert_eq!(
            compute_flight_metrics(&doc, Some(50_000_000)),
            (50_000_000, 5_150_000)
        );

        // Legacy saved distance is NOT added on top of the unified company clock.
        doc.distance_covered_km = 1_234_567;
        doc.active_flight_ms = 20_000;
        assert_eq!(compute_flight_metrics(&doc, Some(10_000)), (10_000, 1_030));

        // Without state/control.json, falls back to persisted legacy values without ticking.
        assert_eq!(compute_flight_metrics(&doc, None), (20_000, 1_234_567));

        let payload = state_payload(
            &doc,
            &BTreeSet::from([1]),
            &captain_only(),
            false,
            50_000_000,
            5_150_000,
        );
        assert_eq!(payload["phase"], "in-transit");
        assert_eq!(payload["voyage"]["speedKmPerSec"], 103);
        assert_eq!(payload["voyage"]["distanceCoveredKm"], 5_150_000);
        assert_eq!(payload["voyage"]["activeFlightMs"], 50_000_000);
        assert!(payload["voyage"].get("targetDistanceKm").is_none());
        assert!(payload["voyage"].get("waypoints").is_none());
        assert!(payload["voyage"].get("nearestTarget").is_none());
        assert!(payload.get("landingSummary").is_none());
    }
}
