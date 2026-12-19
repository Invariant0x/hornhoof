//! Доменная модель среза worlds/ship/pathfinding (F59):
//! - Разведка маршрута перед развилкой: сравнение времени пути, угроз и возможных находок;
//! - Выделенный пост разведки (отсек 08 «Разведка» в верфи) заранее открывает дополнительную
//!   ветку маршрута и повышает достоверность данных;
//! - При нехватке сведений явно указывается неопределённость (интервалы, неизвестный риск,
//!   отсутствие выдуманных «точных» чисел);
//! - Окончательный выбор ветки запускает реальное прохождение участка по времени активного
//!   полёта (F27: 103 км/с, без изменения общей скорости корабля); разные ветки занимают разное
//!   время полёта и приводят к разным следующим секторам/развилкам;
//! - На паузе полёт замирает, при перезагрузке прогресс сохраняется, мгновенный перескок
//!   через развилки заблокирован (`409 leg_in_transit`);
//! - При потере поста разведки (08) дополнительная ветка блокируется, а базовый маршрут
//!   всегда остаётся проходимым.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

/// Номер отсека «Разведка» в каталоге верфи (`worlds/ship/shipyard`).
pub const SCOUT_POST_MODULE_ID: u8 = 8;
/// Скорость корабля в мире Hornhoof (F27): 103 км за секунду активного полёта.
pub const SHIP_SPEED_KM_PER_SEC: u64 = 103;
pub const MAX_HISTORY: usize = 64;
pub const MAX_EVENT_LOG: usize = 80;
pub const MAX_NOTE_CHARS: usize = 240;
pub const MAX_TIME_SCALE: u64 = 3_600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PathPhase {
    AtFork,
    InTransit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WatchMode {
    SharedBridge,
    DedicatedScoutPost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ScoutStatus {
    Unassigned,
    Active,
    Departed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum IntelConfidence {
    Incomplete,
    Partial,
    Verified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HazardLevel {
    Unknown,
    Low,
    Moderate,
    Elevated,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BranchKind {
    BaseCorridor,
    FastDrift,
    ScoutBypass,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewData {
    #[serde(default)]
    pub members: Vec<MemberRow>,
    #[serde(default)]
    pub subscriptions: Vec<SubscriptionRow>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemberRow {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub subscription_id: Option<String>,
    #[serde(default)]
    pub machine_id: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionRow {
    pub id: String,
    #[serde(default)]
    pub profile_id: Option<String>,
    #[serde(default)]
    pub machine_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HiredScout {
    pub id: String,
    pub name: String,
    pub role: String,
    pub subscription_id: String,
    pub profile_id: Option<String>,
    pub machine_id: Option<String>,
}

impl CrewData {
    pub fn from_value(val: Option<Value>) -> Self {
        val.and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default()
    }

    pub fn hired_scouts(&self) -> Vec<HiredScout> {
        self.members
            .iter()
            .filter(|m| m.kind == "agent" && !m.id.trim().is_empty())
            .map(|m| {
                let sub = m
                    .subscription_id
                    .as_deref()
                    .and_then(|sid| self.subscriptions.iter().find(|s| s.id == sid));
                HiredScout {
                    id: m.id.clone(),
                    name: if m.name.trim().is_empty() {
                        m.id.clone()
                    } else {
                        m.name.clone()
                    },
                    role: m.role.clone(),
                    subscription_id: m.subscription_id.clone().unwrap_or_default(),
                    profile_id: sub.and_then(|s| s.profile_id.clone()),
                    machine_id: m
                        .machine_id
                        .clone()
                        .or_else(|| sub.and_then(|s| s.machine_id.clone())),
                }
            })
            .collect()
    }

    pub fn active_scout(&self, id: &str) -> Option<HiredScout> {
        self.hired_scouts().into_iter().find(|s| s.id == id)
    }

    pub fn scout_status(&self, scout_id: Option<&str>) -> ScoutStatus {
        match scout_id {
            None => ScoutStatus::Unassigned,
            Some(id) if self.active_scout(id).is_some() => ScoutStatus::Active,
            Some(_) => ScoutStatus::Departed,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EtaEstimate {
    pub min_minutes: u32,
    pub max_minutes: u32,
    pub exact_minutes: Option<u32>,
    pub uncertain: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteBranch {
    pub id: String,
    pub kind: BranchKind,
    pub title: String,
    pub destination_node: String,
    #[serde(default)]
    pub destination_sector_key: String,
    pub destination_sector: String,
    pub requires_scout_post: bool,
    pub available: bool,
    pub is_base_route: bool,
    pub confidence: IntelConfidence,
    pub eta: EtaEstimate,
    /// Фактическая длительность прохождения ветки (мс активного полёта), строго внутри `[min_minutes, max_minutes]`.
    #[serde(skip_serializing)]
    pub actual_duration_ms: u64,
    pub estimated_distance_km: u64,
    pub hazard_level: HazardLevel,
    pub hazard_summary: String,
    pub findings_summary: String,
    pub uncertainty_note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScoutReport {
    pub scout_id: String,
    pub scout_name: String,
    pub scouted_at: u64,
    pub with_scout_post: bool,
    pub confidence: IntelConfidence,
    pub summary: String,
    #[serde(default)]
    pub inbox_letter_id: Option<String>,
    #[serde(default)]
    pub deduplicated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CourseForkView {
    pub id: String,
    pub index: u64,
    pub route_node: String,
    pub sector_key: String,
    pub sector_name: String,
    pub distance_marker_km: u64,
    pub scout_report: Option<ScoutReport>,
    pub branches: Vec<RouteBranch>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveTransitLeg {
    pub decision_id: String,
    pub fork_id: String,
    pub fork_index: u64,
    pub origin_node: String,
    #[serde(default)]
    pub origin_sector_key: String,
    pub origin_sector: String,
    pub destination_node: String,
    #[serde(default)]
    pub destination_sector_key: String,
    pub destination_sector: String,
    pub branch_id: String,
    pub branch_kind: BranchKind,
    pub branch_title: String,
    pub started_at_ms: u64,
    pub planned_duration_ms: u64,
    pub planned_distance_km: u64,
    pub elapsed_flight_ms: u64,
    #[serde(default)]
    pub last_tick_at_ms: Option<u64>,
    #[serde(default)]
    pub post_lost_in_transit: bool,
}

impl ActiveTransitLeg {
    pub fn remaining_flight_ms(&self) -> u64 {
        self.planned_duration_ms.saturating_sub(self.elapsed_flight_ms)
    }

    pub fn traveled_distance_km(&self) -> u64 {
        let km = (self.elapsed_flight_ms / 1_000).saturating_mul(SHIP_SPEED_KM_PER_SEC);
        km.min(self.planned_distance_km)
    }

    pub fn remaining_distance_km(&self) -> u64 {
        self.planned_distance_km
            .saturating_sub(self.traveled_distance_km())
    }

    pub fn progress_pct(&self) -> u8 {
        if self.planned_duration_ms == 0 {
            return 100;
        }
        let pct = self
            .elapsed_flight_ms
            .saturating_mul(100)
            .checked_div(self.planned_duration_ms)
            .unwrap_or(100);
        u8::try_from(pct.min(100)).unwrap_or(100)
    }

    pub fn is_arrived(&self) -> bool {
        self.elapsed_flight_ms >= self.planned_duration_ms
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForkDecision {
    pub id: String,
    pub fork_id: String,
    pub fork_index: u64,
    #[serde(default)]
    pub origin_sector_key: String,
    pub sector_name: String,
    #[serde(default)]
    pub destination_sector_key: String,
    #[serde(default)]
    pub destination_sector: String,
    pub branch_id: String,
    pub branch_kind: BranchKind,
    pub branch_title: String,
    pub decided_by: String,
    pub decided_at: u64,
    #[serde(default)]
    pub arrived_at: Option<u64>,
    #[serde(default)]
    pub completed: bool,
    #[serde(default)]
    pub planned_duration_ms: u64,
    #[serde(default)]
    pub planned_distance_km: u64,
    pub scouted_by: Option<String>,
    pub intel_confidence: IntelConfidence,
    pub scout_post_built: bool,
    pub was_base_fallback: bool,
    pub captain_note: String,
    pub eta_summary: String,
    pub hazard_summary: String,
    pub findings_summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PathfindingLogEntry {
    pub id: String,
    pub at: u64,
    pub kind: String,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PathfindingStore {
    pub revision: u64,
    #[serde(default)]
    pub flight_revision: u64,
    #[serde(default = "default_fork_index")]
    pub current_fork_index: u64,
    #[serde(default = "default_route_node")]
    pub current_node: String,
    #[serde(default)]
    pub total_flight_ms: u64,
    #[serde(default)]
    pub total_distance_km: u64,
    #[serde(default)]
    pub scout_id: Option<String>,
    #[serde(default)]
    pub current_report: Option<ScoutReport>,
    #[serde(default)]
    pub active_leg: Option<ActiveTransitLeg>,
    #[serde(default)]
    pub last_scout_post_built: Option<bool>,
    #[serde(default)]
    pub post_lost_pending_notice: bool,
    #[serde(default)]
    pub history: Vec<ForkDecision>,
    #[serde(default)]
    pub event_log: Vec<PathfindingLogEntry>,
}

fn default_fork_index() -> u64 {
    1
}

fn default_route_node() -> String {
    "kepler-origin".to_string()
}

impl Default for PathfindingStore {
    fn default() -> Self {
        Self {
            revision: 0,
            flight_revision: 0,
            current_fork_index: 1,
            current_node: default_route_node(),
            total_flight_ms: 0,
            total_distance_km: 0,
            scout_id: None,
            current_report: None,
            active_leg: None,
            last_scout_post_built: None,
            post_lost_pending_notice: false,
            history: Vec::new(),
            event_log: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelError {
    Validation(String),
    ScoutNotFound(String),
    ScoutRequired(String),
    ScoutDeparted(String),
    ScoutPostRequired(String),
    ForkMismatch(String),
    BranchNotFound(String),
    LegInTransit(String),
}

impl ModelError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Validation(_) => "validation_error",
            Self::ScoutNotFound(_) => "scout_not_found",
            Self::ScoutRequired(_) => "scout_required",
            Self::ScoutDeparted(_) => "scout_departed",
            Self::ScoutPostRequired(_) => "scout_post_required",
            Self::ForkMismatch(_) => "fork_already_decided",
            Self::BranchNotFound(_) => "branch_not_found",
            Self::LegInTransit(_) => "leg_in_transit",
        }
    }

    pub fn message(self) -> String {
        match self {
            Self::Validation(m)
            | Self::ScoutNotFound(m)
            | Self::ScoutRequired(m)
            | Self::ScoutDeparted(m)
            | Self::ScoutPostRequired(m)
            | Self::ForkMismatch(m)
            | Self::BranchNotFound(m)
            | Self::LegInTransit(m) => m,
        }
    }
}

pub fn has_scout_post(modules: &BTreeSet<u8>) -> bool {
    modules.contains(&SCOUT_POST_MODULE_ID)
}

pub fn watch_mode(scout_post_built: bool) -> WatchMode {
    if scout_post_built {
        WatchMode::DedicatedScoutPost
    } else {
        WatchMode::SharedBridge
    }
}

pub fn require_active_scout(
    scout_id: Option<&str>,
    crew: &CrewData,
) -> Result<HiredScout, ModelError> {
    let Some(id) = scout_id.map(str::trim).filter(|s| !s.is_empty()) else {
        return Err(ModelError::ScoutRequired(
            "Назначьте действующего разведчика из экипажа перед отправкой на разведку маршрута."
                .into(),
        ));
    };
    crew.active_scout(id).ok_or_else(|| {
        ModelError::ScoutDeparted(format!(
            "Назначенный разведчик ({id}) больше не числится в экипаже. Переназначьте сотрудника."
        ))
    })
}

pub fn fork_id(index: u64, route_node: &str) -> String {
    format!("fork-{index}-{route_node}")
}

fn node_hash(node: &str, index: u64) -> u64 {
    let mut h: u64 = 14_695_981_039_346_656_037;
    for b in node.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(1_099_511_628_211);
    }
    h ^ index.wrapping_mul(0x9e37_79b9_7f4a_7c15)
}

pub fn sector_key(node: &str, index: u64) -> &'static str {
    match node {
        "kepler-origin" => "kepler-origin",
        n if n.starts_with("corridor-") => {
            const KEYS: &[&str] = &[
                "inner-beacon",
                "solstice-relay",
                "aurelia-main",
                "polaris-outer",
            ];
            KEYS[usize::try_from(node_hash(n, index)).unwrap_or(0) % KEYS.len()]
        }
        n if n.starts_with("drift-") => {
            const KEYS: &[&str] = &[
                "shear-ridge",
                "vespera-trench",
                "caldera-belt",
                "pyre-shoals",
            ];
            KEYS[usize::try_from(node_hash(n, index)).unwrap_or(0) % KEYS.len()]
        }
        n if n.starts_with("bypass-") => {
            const KEYS: &[&str] = &[
                "quiet-slipstream",
                "halcyon-saddle",
                "cygni-alcove",
                "boreal-gap",
            ];
            KEYS[usize::try_from(node_hash(n, index)).unwrap_or(0) % KEYS.len()]
        }
        _ => "helios-rim",
    }
}

pub fn sector_label(node: &str, index: u64) -> String {
    let base = match sector_key(node, index) {
        "kepler-origin" => "Kepler Drift Junction",
        "inner-beacon" => "Inner Beacon Basin",
        "solstice-relay" => "Solstice Relay Spine",
        "aurelia-main" => "Aurelia Main Channel",
        "polaris-outer" => "Polaris Outer Lane",
        "shear-ridge" => "Shear Ridge Crossing",
        "vespera-trench" => "Vespera Gravity Trench",
        "caldera-belt" => "Caldera Thermal Belt",
        "pyre-shoals" => "Pyre Dust Shoals",
        "quiet-slipstream" => "Quiet Slipstream Pocket",
        "halcyon-saddle" => "Halcyon Shadow Saddle",
        "cygni-alcove" => "Cygni Drift Alcove",
        "boreal-gap" => "Boreal Shelter Gap",
        _ => "Helios Rim Approach",
    };
    format!("{base} · Leg #{index}")
}

fn next_node(current_node: &str, next_index: u64, kind: BranchKind) -> String {
    let tag = (node_hash(current_node, next_index) % 97) + 1;
    match kind {
        BranchKind::BaseCorridor => format!("corridor-{next_index}-{tag:02}"),
        BranchKind::FastDrift => format!("drift-{next_index}-{tag:02}"),
        BranchKind::ScoutBypass => format!("bypass-{next_index}-{tag:02}"),
    }
}

/// Строит текущую развилку маршрута на основании номера развилки, текущего узла маршрута,
/// пройденного пути, наличия поста разведки (08) и результатов последней разведки.
/// Разные ветки имеют существенно разное время прохождения и ведут в разные следующие сектора!
pub fn build_fork(
    index: u64,
    route_node: &str,
    total_distance_km: u64,
    scout_post_built: bool,
    report: Option<&ScoutReport>,
) -> CourseForkView {
    let idx = index.max(1);
    let next_idx = idx.saturating_add(1);
    let h = node_hash(route_node, idx);

    // Детерминированные длительности прохождения веток (в минутах активного полёта на 103 км/с):
    // - BaseCorridor: 48..54 мин (надёжный длинный коридор)
    // - FastDrift:    30..35 мин (заметно быстрее, но повышенная угроза)
    // - ScoutBypass:  38..42 мин (сбалансированный обход поста разведки 08)
    let base_exact_min = 48 + u32::try_from(h % 7).unwrap_or(0);
    let fast_exact_min = 30 + u32::try_from((h / 7) % 6).unwrap_or(0);
    let bypass_exact_min = 38 + u32::try_from((h / 43) % 5).unwrap_or(0);

    let base_dest_node = next_node(route_node, next_idx, BranchKind::BaseCorridor);
    let fast_dest_node = next_node(route_node, next_idx, BranchKind::FastDrift);
    let bypass_dest_node = next_node(route_node, next_idx, BranchKind::ScoutBypass);

    let base_dest_key = sector_key(&base_dest_node, next_idx).to_string();
    let fast_dest_key = sector_key(&fast_dest_node, next_idx).to_string();
    let bypass_dest_key = sector_key(&bypass_dest_node, next_idx).to_string();

    let base_dest_sector = sector_label(&base_dest_node, next_idx);
    let fast_dest_sector = sector_label(&fast_dest_node, next_idx);
    let bypass_dest_sector = sector_label(&bypass_dest_node, next_idx);

    let base_duration_ms = u64::from(base_exact_min) * 60_000;
    let fast_duration_ms = u64::from(fast_exact_min) * 60_000;
    let bypass_duration_ms = u64::from(bypass_exact_min) * 60_000;

    let base_distance_km = (base_duration_ms / 1_000).saturating_mul(SHIP_SPEED_KM_PER_SEC);
    let fast_distance_km = (fast_duration_ms / 1_000).saturating_mul(SHIP_SPEED_KM_PER_SEC);
    let bypass_distance_km = (bypass_duration_ms / 1_000).saturating_mul(SHIP_SPEED_KM_PER_SEC);

    let base_confidence = match report {
        None => IntelConfidence::Incomplete,
        Some(r) if r.with_scout_post && scout_post_built => IntelConfidence::Verified,
        Some(_) => IntelConfidence::Partial,
    };

    let base_branch = match base_confidence {
        IntelConfidence::Incomplete => RouteBranch {
            id: "standard-corridor".into(),
            kind: BranchKind::BaseCorridor,
            title: "Standard Navigation Corridor".into(),
            destination_node: base_dest_node,
            destination_sector_key: base_dest_key,
            destination_sector: base_dest_sector,
            requires_scout_post: false,
            available: true,
            is_base_route: true,
            confidence: IntelConfidence::Incomplete,
            eta: EtaEstimate {
                min_minutes: base_exact_min.saturating_sub(8),
                max_minutes: base_exact_min + 12,
                exact_minutes: None,
                uncertain: true,
            },
            actual_duration_ms: base_duration_ms,
            estimated_distance_km: base_distance_km,
            hazard_level: HazardLevel::Unknown,
            hazard_summary: "Unscouted corridor: baseline beacon chart only; micro-debris density unverified.".into(),
            findings_summary: "Uncertain: no scout sweep yet; possible routine salvage markers along main lane.".into(),
            uncertainty_note: Some(
                "Incomplete intel (wide ETA spread, hazard level unverified). Assign a scout or proceed cautiously on base corridor.".into(),
            ),
        },
        IntelConfidence::Partial => RouteBranch {
            id: "standard-corridor".into(),
            kind: BranchKind::BaseCorridor,
            title: "Standard Navigation Corridor".into(),
            destination_node: base_dest_node,
            destination_sector_key: base_dest_key,
            destination_sector: base_dest_sector,
            requires_scout_post: false,
            available: true,
            is_base_route: true,
            confidence: IntelConfidence::Partial,
            eta: EtaEstimate {
                min_minutes: base_exact_min.saturating_sub(3),
                max_minutes: base_exact_min + 4,
                exact_minutes: None,
                uncertain: true,
            },
            actual_duration_ms: base_duration_ms,
            estimated_distance_km: base_distance_km,
            hazard_level: HazardLevel::Low,
            hazard_summary: "Bridge sweep confirms low debris profile; outer shadow pockets remain partially obscured.".into(),
            findings_summary: "Possible minor beacon cache (unconfirmed until close pass).".into(),
            uncertainty_note: Some(
                "Partial intel from shared bridge sensors (±3–4 min margin). Build Scout Post (08) for deep-range confirmation.".into(),
            ),
        },
        IntelConfidence::Verified => RouteBranch {
            id: "standard-corridor".into(),
            kind: BranchKind::BaseCorridor,
            title: "Standard Navigation Corridor".into(),
            destination_node: base_dest_node,
            destination_sector_key: base_dest_key,
            destination_sector: base_dest_sector,
            requires_scout_post: false,
            available: true,
            is_base_route: true,
            confidence: IntelConfidence::Verified,
            eta: EtaEstimate {
                min_minutes: base_exact_min,
                max_minutes: base_exact_min,
                exact_minutes: Some(base_exact_min),
                uncertain: false,
            },
            actual_duration_ms: base_duration_ms,
            estimated_distance_km: base_distance_km,
            hazard_level: HazardLevel::Low,
            hazard_summary: "Verified low hazard: clear lane confirmed by Scout Post (08) telemetry.".into(),
            findings_summary: "Probable drift marker with minor hull plating salvage (possible, not guaranteed).".into(),
            uncertainty_note: None,
        },
    };

    let fast_branch = match base_confidence {
        IntelConfidence::Incomplete => RouteBranch {
            id: "fast-drift".into(),
            kind: BranchKind::FastDrift,
            title: "Direct Gravity Drift".into(),
            destination_node: fast_dest_node,
            destination_sector_key: fast_dest_key,
            destination_sector: fast_dest_sector,
            requires_scout_post: false,
            available: true,
            is_base_route: false,
            confidence: IntelConfidence::Incomplete,
            eta: EtaEstimate {
                min_minutes: fast_exact_min.saturating_sub(5),
                max_minutes: fast_exact_min + 14,
                exact_minutes: None,
                uncertain: true,
            },
            actual_duration_ms: fast_duration_ms,
            estimated_distance_km: fast_distance_km,
            hazard_level: HazardLevel::Unknown,
            hazard_summary: "Unverified short-cut across ridge shear: dust squalls or thermal spikes possible.".into(),
            findings_summary: "Unknown: dense belt could hide ore pockets or nothing at all.".into(),
            uncertainty_note: Some(
                "High uncertainty: fast estimate could stretch by +14 min if debris forces evasive burns.".into(),
            ),
        },
        IntelConfidence::Partial => RouteBranch {
            id: "fast-drift".into(),
            kind: BranchKind::FastDrift,
            title: "Direct Gravity Drift".into(),
            destination_node: fast_dest_node,
            destination_sector_key: fast_dest_key,
            destination_sector: fast_dest_sector,
            requires_scout_post: false,
            available: true,
            is_base_route: false,
            confidence: IntelConfidence::Partial,
            eta: EtaEstimate {
                min_minutes: fast_exact_min.saturating_sub(2),
                max_minutes: fast_exact_min + 5,
                exact_minutes: None,
                uncertain: true,
            },
            actual_duration_ms: fast_duration_ms,
            estimated_distance_km: fast_distance_km,
            hazard_level: HazardLevel::Elevated,
            hazard_summary: "Bridge sweep detected elevated particulate shear; hull shielding advisable.".into(),
            findings_summary: "Possible high-yield mineral fragment cluster (probability moderate, unconfirmed).".into(),
            uncertainty_note: Some(
                "Partial intel: ridge far-side cannot be resolved without Scout Post (08).".into(),
            ),
        },
        IntelConfidence::Verified => RouteBranch {
            id: "fast-drift".into(),
            kind: BranchKind::FastDrift,
            title: "Direct Gravity Drift".into(),
            destination_node: fast_dest_node,
            destination_sector_key: fast_dest_key,
            destination_sector: fast_dest_sector,
            requires_scout_post: false,
            available: true,
            is_base_route: false,
            confidence: IntelConfidence::Verified,
            eta: EtaEstimate {
                min_minutes: fast_exact_min,
                max_minutes: fast_exact_min + 2,
                exact_minutes: None,
                uncertain: true,
            },
            actual_duration_ms: fast_duration_ms,
            estimated_distance_km: fast_distance_km,
            hazard_level: HazardLevel::Elevated,
            hazard_summary: "Verified elevated debris stream with mapped safe slip-windows.".into(),
            findings_summary: "Mapped metallic shard field — likely salvageable components (subject to transit window).".into(),
            uncertainty_note: Some(
                "Small ±2 min variance remains due to active drift turbulence.".into(),
            ),
        },
    };

    let scout_branch = if !scout_post_built {
        RouteBranch {
            id: "scout-bypass".into(),
            kind: BranchKind::ScoutBypass,
            title: "Charted Slipstream Bypass (Scout Post 08)".into(),
            destination_node: bypass_dest_node,
            destination_sector_key: bypass_dest_key,
            destination_sector: bypass_dest_sector,
            requires_scout_post: true,
            available: false,
            is_base_route: false,
            confidence: IntelConfidence::Incomplete,
            eta: EtaEstimate {
                min_minutes: bypass_exact_min.saturating_sub(6),
                max_minutes: bypass_exact_min + 10,
                exact_minutes: None,
                uncertain: true,
            },
            actual_duration_ms: bypass_duration_ms,
            estimated_distance_km: bypass_distance_km,
            hazard_level: HazardLevel::Unknown,
            hazard_summary: "Locked: requires dedicated Scout Post (module 08) to chart hidden slipstream vectors ahead of the fork.".into(),
            findings_summary: "Uncharted: potential quiet-sector caches cannot be resolved from shared bridge sensors.".into(),
            uncertainty_note: Some(
                "Unavailable without Scout Post (08). Base corridor remains fully passable.".into(),
            ),
        }
    } else if matches!(report, Some(r) if r.with_scout_post) {
        RouteBranch {
            id: "scout-bypass".into(),
            kind: BranchKind::ScoutBypass,
            title: "Charted Slipstream Bypass (Scout Post 08)".into(),
            destination_node: bypass_dest_node,
            destination_sector_key: bypass_dest_key,
            destination_sector: bypass_dest_sector,
            requires_scout_post: true,
            available: true,
            is_base_route: false,
            confidence: IntelConfidence::Verified,
            eta: EtaEstimate {
                min_minutes: bypass_exact_min,
                max_minutes: bypass_exact_min,
                exact_minutes: Some(bypass_exact_min),
                uncertain: false,
            },
            actual_duration_ms: bypass_duration_ms,
            estimated_distance_km: bypass_distance_km,
            hazard_level: HazardLevel::Moderate,
            hazard_summary: "Scout Post (08) plotted sheltered flank: moderate cross-current, avoids main ridge debris.".into(),
            findings_summary: "Likely derelict relay pod & survey telemetry cache (possible bonus find on approach).".into(),
            uncertainty_note: None,
        }
    } else {
        RouteBranch {
            id: "scout-bypass".into(),
            kind: BranchKind::ScoutBypass,
            title: "Charted Slipstream Bypass (Scout Post 08)".into(),
            destination_node: bypass_dest_node,
            destination_sector_key: bypass_dest_key,
            destination_sector: bypass_dest_sector,
            requires_scout_post: true,
            available: true,
            is_base_route: false,
            confidence: IntelConfidence::Incomplete,
            eta: EtaEstimate {
                min_minutes: bypass_exact_min.saturating_sub(4),
                max_minutes: bypass_exact_min + 7,
                exact_minutes: None,
                uncertain: true,
            },
            actual_duration_ms: bypass_duration_ms,
            estimated_distance_km: bypass_distance_km,
            hazard_level: HazardLevel::Unknown,
            hazard_summary: "Extra branch detected by Scout Post (08) optics, but scout sweep has not yet verified hazards.".into(),
            findings_summary: "Weak anomaly signature detected — send assigned scout to verify possible findings.".into(),
            uncertainty_note: Some(
                "Scout Post (08) revealed this branch early, but intel is still incomplete until scout sweep completes.".into(),
            ),
        }
    };

    CourseForkView {
        id: fork_id(idx, route_node),
        index: idx,
        route_node: route_node.to_string(),
        sector_key: sector_key(route_node, idx).to_string(),
        sector_name: sector_label(route_node, idx),
        distance_marker_km: total_distance_km,
        scout_report: report.cloned(),
        branches: vec![base_branch, fast_branch, scout_branch],
    }
}

/// Продвигает активный перелёт по выбранной ветке на `delta_active_ms` активного полётного времени.
/// Возвращает `true`, если состояние изменилось (прогресс или прибытие на следующую развилку).
pub fn advance_active_leg(
    doc: &mut PathfindingStore,
    now_ms: u64,
    paused: bool,
    last_resumed_at_ms: Option<u64>,
    scout_post_built: bool,
    time_scale: u64,
) -> bool {
    let mut changed = false;

    if let Some(leg) = doc.active_leg.as_mut()
        && !scout_post_built
        && !leg.post_lost_in_transit
        && doc.last_scout_post_built == Some(true)
    {
        leg.post_lost_in_transit = true;
        changed = true;
    }

    if paused {
        if let Some(leg) = doc.active_leg.as_mut()
            && leg.last_tick_at_ms.is_some()
        {
            leg.last_tick_at_ms = None;
            changed = true;
        }
        return changed;
    }

    let Some(leg) = doc.active_leg.as_mut() else {
        return changed;
    };

    let scale = time_scale.clamp(1, MAX_TIME_SCALE);
    match leg.last_tick_at_ms {
        None => {
            leg.last_tick_at_ms = Some(now_ms);
            changed = true;
        }
        Some(prev_tick) => {
            // Если между тиками была пауза/возобновление — не засчитываем паузное время!
            let effective_prev = match last_resumed_at_ms {
                Some(resumed) if resumed > prev_tick => resumed,
                _ => prev_tick,
            };
            let wall_delta = now_ms.saturating_sub(effective_prev);
            if wall_delta > 0 {
                let flight_delta = wall_delta.saturating_mul(scale);
                leg.elapsed_flight_ms = leg
                    .elapsed_flight_ms
                    .saturating_add(flight_delta)
                    .min(leg.planned_duration_ms);
                leg.last_tick_at_ms = Some(now_ms);
                changed = true;
            }
        }
    }

    if doc.active_leg.as_ref().is_some_and(ActiveTransitLeg::is_arrived) {
        let arrived = doc.active_leg.take().unwrap();
        doc.total_flight_ms = doc
            .total_flight_ms
            .saturating_add(arrived.planned_duration_ms);
        doc.total_distance_km = doc
            .total_distance_km
            .saturating_add(arrived.planned_distance_km);
        doc.current_fork_index = arrived.fork_index.saturating_add(1);
        doc.current_node = arrived.destination_node.clone();
        doc.current_report = None;

        if let Some(entry) = doc
            .history
            .iter_mut()
            .find(|h| h.id == arrived.decision_id)
        {
            entry.completed = true;
            entry.arrived_at = Some(now_ms);
        }

        push_log_with_meta(
            doc,
            now_ms,
            "leg-arrived",
            format!(
                "Arrived at {} via {} ({} min active flight · {} km at 103 km/s)",
                arrived.destination_sector,
                arrived.branch_title,
                arrived.planned_duration_ms / 60_000,
                arrived.planned_distance_km
            ),
            Some(serde_json::json!({
                "destinationSectorKey": arrived.destination_sector_key,
                "destinationLeg": arrived.fork_index.saturating_add(1),
                "branchKind": arrived.branch_kind,
                "durationMin": arrived.planned_duration_ms / 60_000,
                "distanceKm": arrived.planned_distance_km,
            })),
        );
        changed = true;
    }

    changed
}

pub fn format_eta_summary(eta: &EtaEstimate) -> String {
    if let Some(exact) = eta.exact_minutes {
        format!("{exact} min (verified)")
    } else {
        format!("{}-{} min (uncertain)", eta.min_minutes, eta.max_minutes)
    }
}

pub fn make_scout_request_id(fork_id: &str, scout_id: &str, scout_post_built: bool) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"hornhoof:pathfinding:scout:v1:");
    hasher.update(fork_id.as_bytes());
    hasher.update(b":");
    hasher.update(scout_id.as_bytes());
    hasher.update(b":");
    hasher.update(if scout_post_built { "post" } else { "bridge" }.as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(24);
    for b in &digest[..12] {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    format!("path-scout-{hex}")
}

pub fn format_scout_inbox_text(
    fork: &CourseForkView,
    scout: &HiredScout,
    scout_post_built: bool,
) -> String {
    let mode = if scout_post_built {
        "Dedicated Scout Post (module 08) — extra bypass branch visible"
    } else {
        "Shared bridge console — base corridor & direct drift only"
    };
    format!(
        "In-world route scouting brief (no external calls)\n\
         Fork: {} ({})\n\
         Assigned scout: {} ({})\n\
         Sensors: {}\n\
         Task: Compare ETA ranges, hazards, and possible findings ahead of the fork; explicitly mark remaining uncertainty. Final course decision belongs to the captain.",
        fork.sector_name, fork.id, scout.name, scout.role, mode
    )
}

pub fn push_history(doc: &mut PathfindingStore, decision: ForkDecision) {
    doc.history.insert(0, decision);
    if doc.history.len() > MAX_HISTORY {
        doc.history.truncate(MAX_HISTORY);
    }
}

pub fn push_log(doc: &mut PathfindingStore, now_ms: u64, kind: &str, summary: String) {
    push_log_with_meta(doc, now_ms, kind, summary, None);
}

pub fn push_log_with_meta(
    doc: &mut PathfindingStore,
    now_ms: u64,
    kind: &str,
    summary: String,
    meta: Option<Value>,
) {
    let id = format!("plog-{now_ms}-{}", doc.event_log.len() + 1);
    doc.event_log.insert(
        0,
        PathfindingLogEntry {
            id,
            at: now_ms,
            kind: kind.to_string(),
            summary,
            meta,
        },
    );
    if doc.event_log.len() > MAX_EVENT_LOG {
        doc.event_log.truncate(MAX_EVENT_LOG);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn different_branches_have_distinct_durations_distances_and_destination_sectors() {
        let fork = build_fork(1, "kepler-origin", 0, true, None);
        let base = &fork.branches[0];
        let fast = &fork.branches[1];
        let bypass = &fork.branches[2];

        assert!(fast.actual_duration_ms < bypass.actual_duration_ms);
        assert!(bypass.actual_duration_ms < base.actual_duration_ms);
        assert!(fast.estimated_distance_km < bypass.estimated_distance_km);
        assert!(bypass.estimated_distance_km < base.estimated_distance_km);
        // Каждый выбор ведёт в свой уникальный узел и сектор!
        assert_ne!(base.destination_node, fast.destination_node);
        assert_ne!(base.destination_node, bypass.destination_node);
        assert_ne!(fast.destination_node, bypass.destination_node);
        assert_ne!(base.destination_sector, fast.destination_sector);
        assert_ne!(base.destination_sector, bypass.destination_sector);
        // Фактическая длительность строго внутри обещанного диапазона неопределённости
        for b in [&base, &fast, &bypass] {
            let mins = u32::try_from(b.actual_duration_ms / 60_000).unwrap();
            assert!(mins >= b.eta.min_minutes && mins <= b.eta.max_minutes);
            assert_eq!(
                b.estimated_distance_km,
                (b.actual_duration_ms / 1_000) * SHIP_SPEED_KM_PER_SEC
            );
        }
    }

    #[test]
    fn active_transit_advances_only_during_play_and_freezes_on_pause() {
        let fork = build_fork(1, "kepler-origin", 0, false, None);
        let fast = &fork.branches[1];
        let mut doc = PathfindingStore {
            active_leg: Some(ActiveTransitLeg {
                decision_id: "dec-1".into(),
                fork_id: fork.id.clone(),
                fork_index: 1,
                origin_node: "kepler-origin".into(),
                origin_sector_key: fork.sector_key.clone(),
                origin_sector: fork.sector_name.clone(),
                destination_node: fast.destination_node.clone(),
                destination_sector_key: fast.destination_sector_key.clone(),
                destination_sector: fast.destination_sector.clone(),
                branch_id: fast.id.clone(),
                branch_kind: fast.kind,
                branch_title: fast.title.clone(),
                started_at_ms: 1_000,
                planned_duration_ms: fast.actual_duration_ms,
                planned_distance_km: fast.estimated_distance_km,
                elapsed_flight_ms: 0,
                last_tick_at_ms: Some(1_000),
                post_lost_in_transit: false,
            }),
            ..Default::default()
        };

        // 10 секунд активного полёта на ускорении 60x -> +10 мин активного полёта
        assert!(advance_active_leg(&mut doc, 11_000, false, None, false, 60));
        assert_eq!(doc.active_leg.as_ref().unwrap().elapsed_flight_ms, 600_000);
        assert_eq!(
            doc.active_leg.as_ref().unwrap().traveled_distance_km(),
            600 * SHIP_SPEED_KM_PER_SEC
        );

        // Пауза на 1 час — прогресс замирает полностью!
        assert!(advance_active_leg(&mut doc, 3_611_000, true, None, false, 60));
        assert_eq!(doc.active_leg.as_ref().unwrap().elapsed_flight_ms, 600_000);
        assert!(doc.active_leg.as_ref().unwrap().last_tick_at_ms.is_none());

        // Возобновление — первый тик только фиксирует опору без догона пропущенного часа
        assert!(advance_active_leg(
            &mut doc,
            3_612_000,
            false,
            Some(3_612_000),
            false,
            60
        ));
        assert_eq!(doc.active_leg.as_ref().unwrap().elapsed_flight_ms, 600_000);

        // Долетаем до конца ветки -> прибываем в целевой узел fast-drift!
        assert!(advance_active_leg(
            &mut doc,
            3_660_000,
            false,
            Some(3_612_000),
            false,
            60
        ));
        assert!(doc.active_leg.is_none());
        assert_eq!(doc.current_fork_index, 2);
        assert_eq!(doc.current_node, fast.destination_node);
        assert_eq!(doc.total_flight_ms, fast.actual_duration_ms);
        assert_eq!(doc.total_distance_km, fast.estimated_distance_km);
    }

    #[test]
    fn scout_post_unlocks_extra_branch_and_loss_keeps_base_route_passable() {
        let report = ScoutReport {
            scout_id: "scout-lena".into(),
            scout_name: "Lena Voss".into(),
            scouted_at: 1000,
            with_scout_post: true,
            confidence: IntelConfidence::Verified,
            summary: "Full sweep".into(),
            inbox_letter_id: Some("ltr-1".into()),
            deduplicated: false,
        };
        let with_post = build_fork(1, "kepler-origin", 0, true, Some(&report));
        assert!(with_post.branches[2].available);
        assert_eq!(with_post.branches[2].confidence, IntelConfidence::Verified);
        assert!(with_post.branches[2].eta.exact_minutes.is_some());

        let after_loss = build_fork(1, "kepler-origin", 0, false, Some(&report));
        assert!(!after_loss.branches[2].available);
        assert!(after_loss.branches[0].is_base_route);
        assert!(after_loss.branches[0].available);
        assert_eq!(after_loss.branches[0].confidence, IntelConfidence::Partial);
    }
}
