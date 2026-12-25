pub mod model;

use app_core::access::{Access, Principal};
use app_core::ship_crew::{self, CrewSummary};
use app_platform::documents::{self, Records};
use app_platform::storage::{SliceStore, Store, StoreError};
use axum::{
    Extension, Json, Router,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use model::{
    ARK_STATE_PATH, ActivePerson, ArkStore, ColonistStatus, CryoColonist, berth_summary,
    choose_safe_crew_id, compute_flight_metrics, living_counts, merge_active_crew, push_log,
    record_wreck, remember_awaken_request, state_payload,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

const SLICE_ID: &str = "directions/ship/ark";
type Failure = app_platform::access::ActionError;
type ProjectSnapshotFn = Arc<dyn Fn(&SliceStore) -> Option<ProjectContext> + Send + Sync>;
type CompanyElapsedFn = Arc<dyn Fn(&SliceStore, u64, bool) -> Option<u64> + Send + Sync>;
type CrewEnrollFn = Arc<
    dyn Fn(&Principal, &CryoColonist, &str, u64, u64, &str) -> Result<(), Failure> + Send + Sync,
>;
type CrewRemoveFn = Arc<dyn Fn(&Principal, &str) -> Result<(), Failure> + Send + Sync>;

#[derive(Clone, Debug)]
pub(super) struct ProjectContext {
    pub initialized: bool,
    pub modules: BTreeSet<u8>,
    pub active_crew: Vec<ActivePerson>,
    /// The record of `shared/goals`: the goal, and the one declared failed for good.
    pub goals: Value,
}

#[derive(Clone)]
struct Deps {
    store: Arc<dyn Fn() -> SliceStore + Send + Sync>,
    project: ProjectSnapshotFn,
    company_elapsed_ms: CompanyElapsedFn,
    enroll_crew: CrewEnrollFn,
    remove_crew: CrewRemoveFn,
    clock: Arc<dyn Fn() -> u64 + Send + Sync>,
    is_paused: Arc<dyn Fn() -> bool + Send + Sync>,
    seed_source: Arc<dyn Fn() -> u64 + Send + Sync>,
    publish_global: bool,
    lock: Arc<Mutex<()>>,
}

static LIVE_LOCK: Mutex<()> = Mutex::new(());

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn fresh_archive_seed() -> u64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(1);
    nanos ^ ((std::process::id() as u64).rotate_left(29))
}

/// A goal failed for good ends the voyage, once: the flight stands where it was and nobody of the crew
/// is aboard. A goal confirmed after it sails on.
fn settle_voyage(
    deps: &Deps,
    store: &SliceStore,
    project: &ProjectContext,
    doc: &mut ArkStore,
) -> bool {
    if doc.wreck.is_some() {
        return sail_again(deps, store, &project.goals, doc);
    }
    let failed = &project.goals["failed"];
    let (Some(goal), Some(at)) = (failed["title"].as_str(), failed["at"].as_u64()) else {
        return false;
    };
    // The record keeps a failure for good; the voyage answers each one once.
    if doc.failed_at == Some(at) {
        return false;
    }
    let (active_ms, distance_km) = current_flight(deps, store, doc, (deps.is_paused)());
    doc.failed_at = Some(at);
    record_wreck(doc, goal, (deps.clock)(), active_ms, distance_km);
    doc.revision += 1;
    true
}

/// What a goal confirmed after a wreck brings back, decided here alone: the same crew and ship, with
/// the flight counted from zero. The journal keeps the wreck.
fn sail_again(deps: &Deps, store: &SliceStore, goals: &Value, doc: &mut ArkStore) -> bool {
    let Some(wreck) = &doc.wreck else {
        return false;
    };
    let title = goals["title"].as_str().unwrap_or_default();
    if goals["confirmed"] == false || title.is_empty() || title == wreck.goal {
        return false;
    }
    let now = (deps.clock)();
    let company = (deps.company_elapsed_ms)(store, now, (deps.is_paused)());
    doc.flight_from_ms = company.unwrap_or_default();
    doc.active_flight_ms = 0;
    doc.distance_covered_km = 0;
    doc.wreck = None;
    doc.revision += 1;
    true
}

fn current_flight(deps: &Deps, store: &SliceStore, doc: &ArkStore, paused: bool) -> (u64, u64) {
    if let Some(wreck) = &doc.wreck {
        return (wreck.active_ms, wreck.distance_km);
    }
    let now = (deps.clock)();
    let company_ms = (deps.company_elapsed_ms)(store, now, paused);
    let flown = company_ms.map(|elapsed| elapsed.saturating_sub(doc.flight_from_ms));
    compute_flight_metrics(doc, flown)
}

fn role_display_name(role_key: &str) -> &'static str {
    match role_key {
        "cryo-steward" => "Cryo Steward",
        "hull-technician" => "Hull Technician",
        "botanist" => "Botanist",
        "medic" => "Medic",
        "engineer" => "Engineer",
        "navigator" => "Navigator",
        "chemist" => "Chemist",
        "geologist" => "Geologist",
        "hydroponist" => "Hydroponist",
        "architect" => "Habitat Architect",
        "comms-tech" => "Comms Specialist",
        "surveyor" => "Surface Surveyor",
        _ => "Crew Specialist",
    }
}

fn deterministic_avatar(seed: u64, id: &str) -> u64 {
    let mut h = seed ^ 0xcbf2_9ce4_8422_2325;
    for b in id.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h % 100
}

const CRYO_PROMPT_MARKER: &str = "Cryo-awakened crew member (";

fn enroll_in_workspace_crew(
    owner: &Principal,
    colonist: &CryoColonist,
    member_id: &str,
    archive_seed: u64,
    handbook_edition: u64,
    handbook_summary: &str,
) -> Result<(), Failure> {
    let id = member_id.to_string();
    let base_name = colonist.name.clone();
    let pod_code = colonist.pod_code.clone();
    let pod_marker = format!("pod {pod_code},");
    let role = role_display_name(&colonist.role_key).to_string();
    let avatar = deterministic_avatar(archive_seed, &id);
    let prompt: String = format!(
        "{CRYO_PROMPT_MARKER}level 1, pod {pod_code}, fresh memory, neutral relations). Shared Crew Handbook (Edition {handbook_edition}): {handbook_summary}"
    )
    .chars()
    .take(7_800)
    .collect();

    let member = json!({
        "id": id,
        "name": base_name,
        "kind": "agent",
        "role": role,
        "avatar": avatar,
        "prompt": prompt,
        "skills": [],
    });
    let answer = app_platform::operations::call(
        CREW,
        owner,
        "enroll_agent",
        json!({
            "member": member,
            "nameSuffix": pod_code,
            "originPrefix": CRYO_PROMPT_MARKER,
            "originContains": pod_marker,
        }),
        super::resources(),
    )
    .map_err(|_| unavailable("crew_enroll_failed"))?;
    match answer["outcome"].as_str() {
        // An existing agent of this very pod is an idempotent repeat; an unusable record changes nothing.
        Some("enrolled" | "exists" | "unchanged") => Ok(()),
        Some("collision") => Err((
            StatusCode::CONFLICT,
            format!("Crew member ID «{member_id}» is already held by another crew member."),
            "crew_id_collision",
        )),
        _ => Err(refusal(&answer, "crew_enroll_failed")),
    }
}

/// Removes an unsubscribed cryo-origin agent from `shared/crew`.
/// The crew slice never removes real human accounts, non-cryo hired employees, or any employee
/// linked to a real subscription (`subscriptionId`), preserving subscriptions and reporting.
fn remove_from_workspace_crew(owner: &Principal, person_id: &str) -> Result<(), Failure> {
    let answer = app_platform::operations::call(
        CREW,
        owner,
        "remove_unsubscribed_agent",
        json!({ "id": person_id, "promptPrefix": CRYO_PROMPT_MARKER }),
        super::resources(),
    )
    .map_err(|_| unavailable("crew_remove_failed"))?;
    match answer["outcome"].as_str() {
        Some("removed" | "not_removable") => Ok(()),
        _ => Err(refusal(&answer, "crew_remove_failed")),
    }
}

const CREW: &str = "shared/crew";

fn unavailable(code: &'static str) -> Failure {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        "The crew record is unavailable.".to_owned(),
        code,
    )
}

/// The crew slice's own refusal, with its status and text.
fn refusal(answer: &Value, code: &'static str) -> Failure {
    let status = answer["status"]
        .as_u64()
        .and_then(|s| u16::try_from(s).ok())
        .and_then(|s| StatusCode::from_u16(s).ok())
        .unwrap_or(StatusCode::BAD_GATEWAY);
    (
        status,
        answer["message"]
            .as_str()
            .unwrap_or("The crew record refused the change.")
            .to_owned(),
        code,
    )
}

fn crew_from_records(
    records: &Records,
    aboard: Option<Vec<app_core::aboard::Person>>,
) -> Vec<ActivePerson> {
    let mut crew = Vec::new();
    let people_known = aboard.is_some();
    for person in aboard.into_iter().flatten() {
        crew.push(ActivePerson {
            id: person.id,
            name: person.name,
            kind: if person.owner { "captain" } else { "human" }.to_string(),
            role_label: None,
            role_key: None,
            pod_code: None,
            woke_at_km: None,
        });
    }
    if let Some(doc) = records.values.get("shared/crew") {
        for member in doc["members"].as_array().into_iter().flatten() {
            let (Some(id), Some(name)) = (member["id"].as_str(), member["name"].as_str()) else {
                continue;
            };
            let kind = member["kind"].as_str().unwrap_or("human");
            if kind == "human" && people_known {
                continue;
            }
            if crew.iter().any(|existing| existing.id == id) {
                continue;
            }
            let role_label = member["role"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let mapped_kind = if kind == "agent" {
                "agent"
            } else if id == "captain" {
                "captain"
            } else {
                "human"
            };
            crew.push(ActivePerson {
                id: id.to_string(),
                name: name.to_string(),
                kind: mapped_kind.to_string(),
                role_label,
                role_key: None,
                pod_code: None,
                woke_at_km: None,
            });
        }
    }
    crew
}

fn read_live_project(_store: &SliceStore) -> Option<ProjectContext> {
    let records = documents::read_records(&["shared/crew", "shared/goals"])?;
    let initialized = records.values.contains_key("shared/crew")
        || records
            .values
            .get("shared/goals")
            .and_then(|g| g["onboarded"].as_bool())
            .unwrap_or(false);
    let active_crew = crew_from_records(&records, app_core::aboard::people());
    let goals = records.values.get("shared/goals").cloned();
    Some(ProjectContext {
        goals: goals.unwrap_or_default(),
        initialized,
        modules: records.modules,
        active_crew,
    })
}

fn publish_crew_summary(
    deps: &Deps,
    project: &ProjectContext,
    doc: &ArkStore,
    distance_covered_km: u64,
) {
    if !deps.publish_global {
        return;
    }
    let active = merge_active_crew(&project.active_crew, doc);
    let counts = living_counts(doc, &active);
    let first_sleeper_id = doc
        .colonists
        .iter()
        .find(|c| c.status == ColonistStatus::Sleeping)
        .map(|c| c.id.clone());
    let mut lost_ids = doc.lost_active_ids.clone();
    if doc.wreck.is_some() {
        lost_ids.extend(active.iter().map(|p| p.id.clone()));
    }
    ship_crew::publish_summary(CrewSummary {
        initialized: project.initialized,
        active_count: if doc.wreck.is_some() { 0 } else { counts.awake },
        sleeping_count: counts.sleeping,
        first_sleeper_id,
        distance_covered_km,
        lost_ids,
    });
}

impl Deps {
    fn production() -> Self {
        Self {
            store: Arc::new(|| {
                Store::configured()
                    .for_slice(SLICE_ID)
                    .unwrap_or_else(|e| panic!("{e}"))
            }),
            project: Arc::new(read_live_project),
            company_elapsed_ms: Arc::new(SliceStore::company_elapsed_ms),
            enroll_crew: Arc::new(enroll_in_workspace_crew),
            remove_crew: Arc::new(remove_from_workspace_crew),
            clock: Arc::new(now_ms),
            is_paused: Arc::new(app_core::pause::is_paused),
            seed_source: Arc::new(fresh_archive_seed),
            publish_global: true,
            lock: Arc::new(Mutex::new(())),
        }
    }
}

pub(super) fn router() -> Router {
    routes(Deps::production())
}

fn routes(deps: Deps) -> Router {
    Router::new()
        .route("/", get(get_state))
        .route("/awaken", post(awaken_colonist))
        .route("/record-loss", post(record_loss))
        .route("/events", post(append_event))
        .with_state(deps)
}

/// One-shot boot hook started via `boot.rs` (no parallel flight timer).
/// Publishes saved `lost_ids` immediately and finishes any interrupted cryo enrollment.
pub(super) fn start_live() {
    let deps = Deps::production();
    live_boot(&deps);
}

/// The boot loop's look: the captain's word reaches the deck with no page open.
pub(super) fn watch_voyage() {
    let failed = documents::read_records(&["shared/goals"]).is_some_and(|r| {
        r.values
            .get("shared/goals")
            .is_some_and(|g| g["failed"].is_object())
    });
    if failed {
        start_live();
    }
}

fn system_owner_principal() -> Principal {
    app_core::aboard::people()
        .into_iter()
        .flatten()
        .find(|p| p.owner)
        .map_or_else(
            || Principal {
                id: "captain".into(),
                name: "Ship Automation".into(),
                email: String::new(),
                owner: true,
            },
            |p| Principal {
                id: p.id,
                name: p.name,
                email: String::new(),
                owner: true,
            },
        )
}

/// Completes an interrupted cryo enrollment (crash between `ship-ark.json` write
/// and `shared/crew` commit). NEVER deletes foreign/subscribed crew members and
/// NEVER resurrects an awakened colonist that the owner later dismissed manually.
fn reconcile_crew_membership(deps: &Deps, project: &ProjectContext, doc: &mut ArkStore) -> bool {
    let owner = system_owner_principal();
    let mut doc_changed = false;
    let handbook = ship_crew::handbook();
    for c in &mut doc.colonists {
        if c.status != ColonistStatus::Awake || c.enrolled_in_crew {
            continue;
        }
        let member_id = c.crew_id().to_string();
        if doc.lost_active_ids.contains(&member_id) {
            c.enrolled_in_crew = true;
            doc_changed = true;
            continue;
        }
        if project.active_crew.iter().any(|p| p.id == member_id) {
            c.enrolled_in_crew = true;
            doc_changed = true;
            continue;
        }
        let edition = c.handbook_edition.unwrap_or(handbook.edition);
        let snapshot = c.clone();
        if (deps.enroll_crew)(
            &owner,
            &snapshot,
            &member_id,
            doc.archive_seed,
            edition,
            &handbook.summary,
        )
        .is_ok()
        {
            c.enrolled_in_crew = true;
            doc_changed = true;
        }
    }
    doc_changed
}

fn live_boot(deps: &Deps) {
    let _live = LIVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _guard = deps.lock.lock().unwrap_or_else(|e| e.into_inner());
    let store = (deps.store)();
    let Some(mut project) = (deps.project)(&store) else {
        return;
    };
    if !project.initialized {
        return;
    }
    let existed = store
        .read_json::<ArkStore>(ARK_STATE_PATH)
        .ok()
        .flatten()
        .is_some();
    let Ok(mut doc) = load_or_init(&store, deps, project.active_crew.len()) else {
        return;
    };
    let reconciled = reconcile_crew_membership(deps, &project, &mut doc);
    if reconciled && let Some(fresh) = (deps.project)(&store) {
        project = fresh;
    }
    let turned = settle_voyage(deps, &store, &project, &mut doc);
    let paused = (deps.is_paused)();
    let (_active_ms, distance_km) = current_flight(deps, &store, &doc, paused);
    if !existed || reconciled || turned {
        let _ = store.write_json(ARK_STATE_PATH, &doc);
    }
    publish_crew_summary(deps, &project, &doc, distance_km);
}

fn fail((status, message, code): Failure) -> Response {
    (status, Json(json!({ "error": message, "code": code }))).into_response()
}

fn storage_failure(err: StoreError) -> Failure {
    if matches!(err, StoreError::Quota) {
        return (
            StatusCode::INSUFFICIENT_STORAGE,
            "Not enough storage space to save ark state.".into(),
            "storage_quota",
        );
    }
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        "Failed to persist ark cryo-archive state.".into(),
        "storage_error",
    )
}

fn load_or_init(
    store: &SliceStore,
    deps: &Deps,
    initial_awake: usize,
) -> Result<ArkStore, Failure> {
    match store.read_json::<ArkStore>(ARK_STATE_PATH) {
        Ok(Some(doc)) => Ok(doc),
        Ok(None) => Ok(ArkStore::with_seed((deps.seed_source)(), initial_awake)),
        Err(_) => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            "Failed to read saved ark state.".to_string(),
            "storage_error",
        )),
    }
}

fn current_project(deps: &Deps, store: &SliceStore) -> ProjectContext {
    (deps.project)(store).unwrap_or_else(|| ProjectContext {
        goals: Value::Null,
        initialized: false,
        modules: BTreeSet::from([1]),
        active_crew: Vec::new(),
    })
}

const ACTION: app_platform::access::OwnerAction = app_platform::access::OwnerAction {
    paused: "Ark actions are disabled while the ship is paused.",
    sign_in: "Sign in to manage the ark cryo-archive.",
    denied: "Only the ship owner can issue ark commands.",
};

fn check_revision(doc: &ArkStore, expected: Option<u64>) -> Result<(), Failure> {
    app_platform::documents::check_revision(doc.revision, expected, |wanted, actual| {
        format!(
            "Ark state was updated concurrently (expected revision {wanted}, current {actual}). Refresh and try again."
        )
    })
}

fn require_owner_and_live(deps: &Deps, access: &Access) -> Result<Principal, Failure> {
    ACTION.authorize(access, (deps.is_paused)()).cloned()
}

async fn get_state(State(deps): State<Deps>) -> Response {
    let _live = LIVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _guard = deps.lock.lock().unwrap_or_else(|e| e.into_inner());
    let store = (deps.store)();
    let project = current_project(&deps, &store);
    let existed = store
        .read_json::<ArkStore>(ARK_STATE_PATH)
        .ok()
        .flatten()
        .is_some();
    let mut doc = match load_or_init(&store, &deps, project.active_crew.len()) {
        Ok(d) => d,
        Err(e) => return fail(e),
    };
    let turned = settle_voyage(&deps, &store, &project, &mut doc);
    let paused = (deps.is_paused)();
    if (!existed || turned)
        && project.initialized
        && let Err(err) = store.write_json(ARK_STATE_PATH, &doc)
    {
        return fail(storage_failure(err));
    }
    let (active_ms, distance_km) = current_flight(&deps, &store, &doc, paused);
    publish_crew_summary(&deps, &project, &doc, distance_km);
    Json(state_payload(
        &doc,
        &project.modules,
        &project.active_crew,
        paused,
        active_ms,
        distance_km,
    ))
    .into_response()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AwakenRequest {
    colonist_id: String,
    #[serde(default)]
    expected_revision: Option<u64>,
    #[serde(default)]
    confirmed: bool,
    #[serde(default)]
    confirm_pod_code: Option<String>,
    #[serde(default)]
    request_id: Option<String>,
}

async fn awaken_colonist(
    State(deps): State<Deps>,
    Extension(access): Extension<Access>,
    Json(body): Json<AwakenRequest>,
) -> Response {
    let owner = match require_owner_and_live(&deps, &access) {
        Ok(u) => u,
        Err(e) => return fail(e),
    };
    let actor = owner.name.clone();
    let target_id = body.colonist_id.trim().to_string();
    if target_id.is_empty() {
        return fail((
            StatusCode::UNPROCESSABLE_ENTITY,
            "colonistId is required.".to_string(),
            "invalid_request",
        ));
    }
    let confirm_pod = body
        .confirm_pod_code
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if !body.confirmed || confirm_pod.is_none() {
        return fail((
            StatusCode::UNPROCESSABLE_ENTITY,
            "Explicit captain confirmation with the matching pod code is required to awaken a colonist."
                .to_string(),
            "confirmation_required",
        ));
    }
    let request_id = body
        .request_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 96)
        .map(str::to_string);

    let _live = LIVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _guard = deps.lock.lock().unwrap_or_else(|e| e.into_inner());
    let store = (deps.store)();
    let project = current_project(&deps, &store);
    let mut doc = match load_or_init(&store, &deps, project.active_crew.len()) {
        Ok(d) => d,
        Err(e) => return fail(e),
    };
    if let Some(ref req_id) = request_id
        && doc
            .processed_awaken_requests
            .iter()
            .any(|seen| seen == req_id)
    {
        return fail((
            StatusCode::CONFLICT,
            "This awakening request was already processed.".to_string(),
            "duplicate_request",
        ));
    }
    if let Err(e) = check_revision(&doc, body.expected_revision) {
        return fail(e);
    }

    let (active_ms, km) = current_flight(&deps, &store, &doc, false);
    doc.active_flight_ms = active_ms;
    doc.distance_covered_km = km;

    let active_before = merge_active_crew(&project.active_crew, &doc);
    let counts_before = living_counts(&doc, &active_before);
    let berths = berth_summary(&project.modules, &active_before);
    let now = (deps.clock)();

    let Some(idx) = doc.colonists.iter().position(|c| c.id == target_id) else {
        return fail((
            StatusCode::NOT_FOUND,
            format!("Cryo pod «{target_id}» was not found in the archive."),
            "pod_not_found",
        ));
    };
    if doc.colonists[idx].status == ColonistStatus::Awake {
        return fail((
            StatusCode::CONFLICT,
            format!("«{}» is already awake.", doc.colonists[idx].name),
            "already_awake",
        ));
    }
    if doc.colonists[idx].status != ColonistStatus::Sleeping {
        return fail((
            StatusCode::CONFLICT,
            format!("«{}» is no longer in cryo stasis.", doc.colonists[idx].name),
            "not_sleeping",
        ));
    }
    if confirm_pod.is_some_and(|code| !code.eq_ignore_ascii_case(&doc.colonists[idx].pod_code)) {
        return fail((
            StatusCode::UNPROCESSABLE_ENTITY,
            "Confirmation pod code does not match the selected cryo pod.".to_string(),
            "confirmation_required",
        ));
    }
    if berths.available == 0 {
        return fail((
            StatusCode::CONFLICT,
            format!(
                "No free berth available ({}/{} occupied). Build Living Quarters (10) or Crew Quarters (25) first.",
                berths.occupied, berths.capacity
            ),
            "no_free_berth",
        ));
    }

    let handbook = ship_crew::handbook();
    let mut occupied_ids: Vec<String> = project.active_crew.iter().map(|p| p.id.clone()).collect();
    for id in &doc.lost_active_ids {
        occupied_ids.push(id.clone());
    }
    for existing in &doc.colonists {
        if let Some(ref cid) = existing.crew_member_id {
            occupied_ids.push(cid.clone());
        }
    }
    let member_id = choose_safe_crew_id(doc.archive_seed, &target_id, &occupied_ids);

    // Prepare canonical awakening record FIRST (`enrolled_in_crew = false` until crew commit finishes).
    // If writing `state/ship-ark.json` fails (e.g. disk full), `shared/crew` is never touched.
    let previous_doc = doc.clone();
    let candidate_snapshot = doc.colonists[idx].clone();
    let colonist = &mut doc.colonists[idx];
    colonist.status = ColonistStatus::Awake;
    colonist.level = 1;
    colonist.fresh_memory = true;
    colonist.shared_handbook_received = true;
    colonist.relations_state = Some("neutral".to_string());
    colonist.handbook_edition = Some(handbook.edition);
    colonist.woke_at_km = Some(km);
    colonist.woke_at_ms = Some(now);
    colonist.woke_by = Some(actor.clone());
    colonist.crew_member_id = Some(member_id.clone());
    colonist.enrolled_in_crew = false;
    let name = colonist.name.clone();
    let pod_code = colonist.pod_code.clone();
    let role_key = colonist.role_key.clone();

    if let Some(req_id) = request_id {
        remember_awaken_request(&mut doc, req_id);
    }

    let counts_after_tentative = {
        let active_tentative = merge_active_crew(&project.active_crew, &doc);
        living_counts(&doc, &active_tentative)
    };
    debug_assert_eq!(
        counts_before.total_living,
        counts_after_tentative.total_living
    );

    doc.revision += 1;
    push_log(
        &mut doc,
        "ark",
        "awakened",
        now,
        format!(
            "Awakened {name} ({pod_code}) at level 1 with handbook ed. {}; awake={}, sleeping={}, total={}",
            handbook.edition,
            counts_after_tentative.awake,
            counts_after_tentative.sleeping,
            counts_after_tentative.total_living
        ),
        json!({
            "colonistId": target_id,
            "crewMemberId": member_id,
            "name": name,
            "podCode": pod_code,
            "roleKey": role_key,
            "level": 1,
            "handbookEdition": handbook.edition,
            "actor": actor,
            "awake": counts_after_tentative.awake,
            "sleeping": counts_after_tentative.sleeping,
            "totalLiving": counts_after_tentative.total_living,
        }),
    );

    if let Err(err) = store.write_json(ARK_STATE_PATH, &doc) {
        return fail(storage_failure(err));
    }

    // Enroll into `shared/crew` using the safe non-colliding ID.
    // On synchronous failure, roll back `state/ship-ark.json` so zero half-born records remain.
    if let Err(err) = (deps.enroll_crew)(
        &owner,
        &candidate_snapshot,
        &member_id,
        doc.archive_seed,
        handbook.edition,
        &handbook.summary,
    ) {
        let _ = store.write_json(ARK_STATE_PATH, &previous_doc);
        return fail(err);
    }

    doc.colonists[idx].enrolled_in_crew = true;
    // Best-effort flag update: if disk fills up at this exact point, `live_boot` sees `member_id`
    // already present in `shared/crew` and flips `enrolled_in_crew = true` without duplicating.
    let _ = store.write_json(ARK_STATE_PATH, &doc);

    let project_after = current_project(&deps, &store);
    publish_crew_summary(&deps, &project_after, &doc, km);
    Json(state_payload(
        &doc,
        &project_after.modules,
        &project_after.active_crew,
        false,
        active_ms,
        km,
    ))
    .into_response()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordLossRequest {
    person_id: String,
    #[serde(default)]
    expected_revision: Option<u64>,
    #[serde(default)]
    slice: Option<String>,
    #[serde(default)]
    loss_kind: Option<String>,
    #[serde(default)]
    cause_key: Option<String>,
    #[serde(default)]
    detail: Option<String>,
}

struct ParsedLoss {
    person_id: String,
    slice: String,
    is_exile: bool,
    cause_key: String,
    detail: Option<String>,
}

fn parse_loss_request(body: &RecordLossRequest) -> Result<ParsedLoss, Failure> {
    let person_id = body.person_id.trim();
    if person_id.is_empty() || person_id.len() > 64 {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            "personId is required.".into(),
            "invalid_request",
        ));
    }
    let slice = body
        .slice
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 32)
        .unwrap_or("ark")
        .to_string();
    let is_exile = body.loss_kind.as_deref() == Some("exiled");
    let default_cause = if is_exile {
        "airlock-exile"
    } else {
        "incident-loss"
    };
    let cause_key = body
        .cause_key
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 64)
        .unwrap_or(default_cause)
        .to_string();
    let detail = body
        .detail
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(240).collect());
    Ok(ParsedLoss {
        person_id: person_id.to_string(),
        slice,
        is_exile,
        cause_key,
        detail,
    })
}

fn apply_loss(
    doc: &mut ArkStore,
    project: &ProjectContext,
    parsed: &ParsedLoss,
    actor: &str,
    now: u64,
) -> Result<bool, Failure> {
    if doc.lost_active_ids.contains(&parsed.person_id) {
        return Err((
            StatusCode::CONFLICT,
            "This person is already recorded as lost.".into(),
            "already_lost",
        ));
    }
    let active_before = merge_active_crew(&project.active_crew, doc);
    let Some(person) = active_before
        .iter()
        .find(|p| p.id == parsed.person_id)
        .cloned()
    else {
        return Err((
            StatusCode::NOT_FOUND,
            format!(
                "Active crew member «{}» was not found on board.",
                parsed.person_id
            ),
            "person_not_found",
        ));
    };
    doc.lost_active_ids.insert(parsed.person_id.clone());
    let mut is_cryo = false;
    if let Some(pod) = doc
        .colonists
        .iter_mut()
        .find(|c| c.status == ColonistStatus::Awake && c.crew_id() == parsed.person_id)
    {
        is_cryo = true;
        pod.status = if parsed.is_exile {
            ColonistStatus::Exiled
        } else {
            ColonistStatus::Deceased
        };
    }
    let after = merge_active_crew(&project.active_crew, doc);
    let counts = living_counts(doc, &after);
    doc.revision += 1;
    let kind = if parsed.is_exile {
        "person-exiled"
    } else {
        "person-lost"
    };
    push_log(
        doc,
        &parsed.slice,
        kind,
        now,
        format!(
            "{} lost from active crew ({}); awake={}, sleeping={}",
            person.name, parsed.cause_key, counts.awake, counts.sleeping
        ),
        json!({
            "personId": parsed.person_id,
            "name": person.name,
            "kind": person.kind,
            "causeKey": parsed.cause_key,
            "detail": parsed.detail,
            "actor": actor,
            "awake": counts.awake,
            "sleeping": counts.sleeping,
            "totalLiving": counts.total_living,
        }),
    );
    Ok(is_cryo)
}

async fn record_loss(
    State(deps): State<Deps>,
    Extension(access): Extension<Access>,
    Json(body): Json<RecordLossRequest>,
) -> Response {
    let owner = match require_owner_and_live(&deps, &access) {
        Ok(u) => u,
        Err(e) => return fail(e),
    };
    let parsed = match parse_loss_request(&body) {
        Ok(p) => p,
        Err(e) => return fail(e),
    };
    let _live = LIVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _guard = deps.lock.lock().unwrap_or_else(|e| e.into_inner());
    let store = (deps.store)();
    let project = current_project(&deps, &store);
    let mut doc = match load_or_init(&store, &deps, project.active_crew.len()) {
        Ok(d) => d,
        Err(e) => return fail(e),
    };
    if let Err(e) = check_revision(&doc, body.expected_revision) {
        return fail(e);
    }
    let (active_ms, km) = current_flight(&deps, &store, &doc, false);
    doc.active_flight_ms = active_ms;
    doc.distance_covered_km = km;
    let is_cryo = match apply_loss(&mut doc, &project, &parsed, &owner.name, (deps.clock)()) {
        Ok(v) => v,
        Err(e) => return fail(e),
    };
    if let Err(err) = store.write_json(ARK_STATE_PATH, &doc) {
        return fail(storage_failure(err));
    }
    if is_cryo {
        let _ = (deps.remove_crew)(&owner, &parsed.person_id);
    }
    let project_after = current_project(&deps, &store);
    publish_crew_summary(&deps, &project_after, &doc, km);
    Json(state_payload(
        &doc,
        &project_after.modules,
        &project_after.active_crew,
        false,
        active_ms,
        km,
    ))
    .into_response()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AppendEventRequest {
    slice: String,
    kind: String,
    summary: String,
    #[serde(default)]
    meta: Option<Value>,
}

async fn append_event(
    State(deps): State<Deps>,
    Extension(access): Extension<Access>,
    Json(body): Json<AppendEventRequest>,
) -> Response {
    if let Err(e) = require_owner_and_live(&deps, &access) {
        return fail(e);
    }
    let slice = body.slice.trim();
    let kind = body.kind.trim();
    let summary = body.summary.trim();
    if slice.is_empty()
        || slice.len() > 32
        || kind.is_empty()
        || kind.len() > 64
        || summary.is_empty()
        || summary.chars().count() > 280
    {
        return fail((
            StatusCode::UNPROCESSABLE_ENTITY,
            "Valid slice, kind, and summary are required.".to_string(),
            "invalid_request",
        ));
    }

    let _live = LIVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _guard = deps.lock.lock().unwrap_or_else(|e| e.into_inner());
    let store = (deps.store)();
    let project = current_project(&deps, &store);
    let mut doc = match load_or_init(&store, &deps, project.active_crew.len()) {
        Ok(d) => d,
        Err(e) => return fail(e),
    };
    let (active_ms, km) = current_flight(&deps, &store, &doc, false);
    doc.active_flight_ms = active_ms;
    doc.distance_covered_km = km;
    let now = (deps.clock)();
    push_log(
        &mut doc,
        slice,
        kind,
        now,
        summary.to_string(),
        body.meta.unwrap_or_else(|| json!({})),
    );
    if let Err(err) = store.write_json(ARK_STATE_PATH, &doc) {
        return fail(storage_failure(err));
    }
    Json(state_payload(
        &doc,
        &project.modules,
        &project.active_crew,
        false,
        active_ms,
        km,
    ))
    .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_platform::storage::disk_takes;
    use axum::body::{Body, to_bytes};
    use axum::http::Request;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use tower::ServiceExt;

    static SEQ: AtomicU64 = AtomicU64::new(0);

    #[derive(Clone, Copy)]
    struct Clock {
        elapsed: u64,
        start: Option<u64>,
    }

    struct Stand {
        dir: PathBuf,
        time: Arc<Mutex<Option<Clock>>>,
        now: Arc<AtomicU64>,
        paused: Arc<AtomicBool>,
        modules: Arc<Mutex<BTreeSet<u8>>>,
        crew: Arc<Mutex<Vec<ActivePerson>>>,
        fail_enroll: Arc<AtomicBool>,
        goals: Arc<Mutex<Value>>,
        deps: Deps,
        app: Router,
    }

    impl Stand {
        fn new(seed: u64, crew: Vec<ActivePerson>, modules: BTreeSet<u8>) -> Self {
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let dir =
                std::env::temp_dir().join(format!("hornhoof-ark-api-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let now = Arc::new(AtomicU64::new(10_000));
            let paused = Arc::new(AtomicBool::new(false));
            let modules_arc = Arc::new(Mutex::new(modules));
            let crew_arc = Arc::new(Mutex::new(crew));
            let fail_enroll = Arc::new(AtomicBool::new(false));

            let goals = Arc::new(Mutex::new(Value::Null));
            let goals_c = Arc::clone(&goals);
            let time = Arc::new(Mutex::new(None::<Clock>));
            let clock = Arc::clone(&time);
            let dir_c = dir.clone();
            let now_c = Arc::clone(&now);
            let paused_c = Arc::clone(&paused);
            let mod_c = Arc::clone(&modules_arc);
            let crew_read_c = Arc::clone(&crew_arc);
            let crew_enroll_c = Arc::clone(&crew_arc);
            let crew_remove_c = Arc::clone(&crew_arc);
            let fail_enroll_c = Arc::clone(&fail_enroll);

            let deps = Deps {
                store: Arc::new(move || {
                    Store::new(dir_c.clone(), 10 * 1024 * 1024)
                        .for_slice(SLICE_ID)
                        .unwrap()
                }),
                project: Arc::new(move |_| {
                    Some(ProjectContext {
                        goals: goals_c.lock().unwrap().clone(),
                        initialized: true,
                        modules: mod_c.lock().unwrap().clone(),
                        active_crew: crew_read_c.lock().unwrap().clone(),
                    })
                }),
                company_elapsed_ms: Arc::new(move |_, now, paused| {
                    let value = (*clock.lock().unwrap())?;
                    let delta = value
                        .start
                        .filter(|_| !paused)
                        .map_or(0, |t| now.saturating_sub(t));
                    Some(value.elapsed.saturating_add(delta))
                }),
                enroll_crew: Arc::new(move |_owner, colonist, member_id, _seed, _ed, _hb| {
                    if fail_enroll_c.load(Ordering::SeqCst) {
                        return Err((
                            StatusCode::INTERNAL_SERVER_ERROR,
                            "Simulated crew commit failure".to_string(),
                            "crew_enroll_failed",
                        ));
                    }
                    let mut list = crew_enroll_c.lock().unwrap();
                    if !list.iter().any(|p| p.id == member_id) {
                        list.push(ActivePerson {
                            id: member_id.to_string(),
                            name: colonist.name.clone(),
                            kind: "agent".to_string(),
                            role_label: Some(role_display_name(&colonist.role_key).to_string()),
                            role_key: Some(colonist.role_key.clone()),
                            pod_code: Some(colonist.pod_code.clone()),
                            woke_at_km: None,
                        });
                    }
                    Ok(())
                }),
                remove_crew: Arc::new(move |_owner, id| {
                    let mut list = crew_remove_c.lock().unwrap();
                    list.retain(|p| p.id != id || p.kind != "agent");
                    Ok(())
                }),
                clock: Arc::new(move || now_c.load(Ordering::SeqCst)),
                is_paused: Arc::new(move || paused_c.load(Ordering::SeqCst)),
                seed_source: Arc::new(move || seed),
                publish_global: false,
                lock: Arc::new(Mutex::new(())),
            };
            let app = routes(deps.clone());
            Self {
                dir,
                goals,
                time,
                now,
                paused,
                modules: modules_arc,
                crew: crew_arc,
                fail_enroll,
                deps,
                app,
            }
        }

        fn set_clock(&self, elapsed: u64, start: Option<u64>) {
            *self.time.lock().unwrap() = Some(Clock { elapsed, start });
        }
    }

    impl Drop for Stand {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn captain_crew() -> Vec<ActivePerson> {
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

    fn access(owner: bool) -> Access {
        Access {
            user: Some(Principal {
                id: if owner { "owner-1" } else { "member-1" }.into(),
                name: if owner { "Captain Aria" } else { "Deck Mate" }.into(),
                email: "captain@example.com".into(),
                owner,
            }),
            external: false,
            begin: Arc::new(|_| None),
            end: Arc::new(String::new),
        }
    }

    impl Stand {
        async fn call(
            &self,
            method: &str,
            uri: &str,
            body: Option<Value>,
            who: Option<Access>,
        ) -> (StatusCode, Value) {
            let mut b = Request::builder().method(method).uri(uri);
            if body.is_some() {
                b = b.header("content-type", "application/json");
            }
            let payload = body
                .map(|v| Body::from(v.to_string()))
                .unwrap_or_else(Body::empty);
            let mut req = b.body(payload).unwrap();
            if let Some(a) = who {
                req.extensions_mut().insert(a);
            }
            let res = self.app.clone().oneshot(req).await.unwrap();
            let status = res.status();
            let raw = to_bytes(res.into_body(), 1_000_000).await.unwrap();
            (status, serde_json::from_slice(&raw).unwrap_or(Value::Null))
        }
    }

    fn awaken_body(id: &str, pod: &str, rev: u64, req_id: &str) -> Value {
        json!({
            "colonistId": id,
            "expectedRevision": rev,
            "confirmed": true,
            "confirmPodCode": pod,
            "requestId": req_id
        })
    }

    fn write_legacy_save(stand: &Stand, legacy_phase: &str) {
        let mut raw = serde_json::to_value(ArkStore::with_seed(333, 1)).unwrap();
        raw["phase"] = json!(legacy_phase);
        raw["destinationKey"] = json!("new-horizon-basin");
        raw["targetDistanceKm"] = json!(4_500_000);
        raw["distanceCoveredKm"] = json!(4_500_000);
        raw["activeFlightMs"] = json!(43_690_000);
        raw["landingSummary"] = json!({
            "destinationKey": "new-horizon-basin",
            "landedAtMs": 99,
            "landedBy": "Captain Aria",
            "totalDistanceKm": 4_500_000,
            "totalActiveFlightMs": 43_690_000,
            "totalRescued": 11,
            "awakeAtLanding": 1,
            "cryoDelivered": 10,
            "captainNote": "Old save"
        });
        raw["journeyLog"].as_array_mut().unwrap().push(json!({
            "id": "legacy-evt",
            "slice": "ark",
            "kind": "landed",
            "atMs": 99,
            "atKm": 4_500_000,
            "summary": "Old landing record",
            "meta": {
                "destinationKey": "new-horizon-basin",
                "actor": "Captain Aria",
                "totalRescued": 11,
                "awakeAtLanding": 1,
                "cryoDelivered": 10
            }
        }));
        (stand.deps.store)()
            .write_json(ARK_STATE_PATH, &raw)
            .unwrap();
    }

    #[tokio::test]
    async fn flight_reads_company_clock_without_rewriting_disk() {
        let stand = Stand::new(9001, captain_crew(), BTreeSet::from([1]));
        stand.set_clock(0, Some(10_000));
        live_boot(&stand.deps);
        stand.now.store(14_000, Ordering::SeqCst);

        let (st, s0) = stand.call("GET", "/", None, Some(access(true))).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(s0["voyage"]["activeFlightMs"], 4_000);
        assert_eq!(s0["voyage"]["distanceCoveredKm"], 412);
        assert_eq!(s0["counts"]["sleeping"], 10);
        assert_eq!(s0["counts"]["awake"], 1);
        assert_eq!(s0["counts"]["totalLiving"], 11);
        assert_eq!(s0["berths"]["available"], 1);
        let on_disk = (stand.deps.store)()
            .read_json::<ArkStore>(ARK_STATE_PATH)
            .unwrap()
            .unwrap();
        assert_eq!(on_disk.distance_covered_km, 0);
    }

    #[tokio::test]
    async fn a_failed_goal_ends_the_voyage_once_and_a_new_goal_sails_on_with_the_same_crew() {
        let stand = Stand::new(9001, captain_crew(), BTreeSet::from([1]));
        stand.set_clock(0, Some(10_000));
        live_boot(&stand.deps);
        let failed = json!({ "title": "Shop", "at": 14_000 });
        let goal = |title: &str| json!({ "title": title, "confirmed": true, "failed": failed });
        *stand.goals.lock().unwrap() = goal("Shop");
        stand.now.store(14_000, Ordering::SeqCst);
        let (st, first) = stand.call("GET", "/", None, Some(access(true))).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(first["wreck"]["goal"], "Shop");
        stand.now.store(60_000, Ordering::SeqCst);
        live_boot(&stand.deps);
        let (_, later) = stand.call("GET", "/", None, Some(access(true))).await;
        assert_eq!(later["wreck"], first["wreck"]);
        assert_eq!(later["voyage"]["activeFlightMs"], 4_000);
        assert_eq!(later["voyage"]["distanceCoveredKm"], 412);
        assert_eq!(later["counts"]["lost"], 0);
        assert_eq!(stand.crew.lock().unwrap().len(), captain_crew().len());

        *stand.goals.lock().unwrap() = goal("Next");
        live_boot(&stand.deps);
        stand.now.store(63_000, Ordering::SeqCst);
        live_boot(&stand.deps);
        let (_, sailing) = stand.call("GET", "/", None, Some(access(true))).await;
        assert!(sailing["wreck"].is_null());
        assert_eq!(sailing["flightFromMs"], 50_000);
        assert_eq!(sailing["voyage"]["activeFlightMs"], 3_000);
        assert_eq!(sailing["activeCrew"], first["activeCrew"]);
        let journal = sailing["journeyLog"].as_array().unwrap();
        let wrecks = journal.iter().filter(|e| e["kind"] == "voyage-ended");
        assert_eq!(wrecks.count(), 1);
    }

    #[tokio::test]
    async fn awaken_rolls_back_on_error_dedups_requests_and_enforces_berths() {
        let stand = Stand::new(9001, captain_crew(), BTreeSet::from([1]));
        stand.fail_enroll.store(true, Ordering::SeqCst);
        let (st, err) = stand
            .call(
                "POST",
                "/awaken",
                Some(awaken_body("cryo-01", "POD-01", 0, "req-fail-first")),
                Some(access(true)),
            )
            .await;
        assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(err["code"], "crew_enroll_failed");
        let (_, clean) = stand.call("GET", "/", None, Some(access(true))).await;
        assert_eq!(clean["colonists"][0]["status"], "sleeping");

        stand.fail_enroll.store(false, Ordering::SeqCst);
        let (st, s1) = stand
            .call(
                "POST",
                "/awaken",
                Some(awaken_body("cryo-01", "POD-01", 0, "req-fail-first")),
                Some(access(true)),
            )
            .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(s1["counts"]["totalLiving"], 11);
        assert_eq!(s1["colonists"][0]["relationsState"], "neutral");
        assert_eq!(s1["colonists"][0]["sharedHandbookReceived"], true);

        let (st, dup) = stand
            .call(
                "POST",
                "/awaken",
                Some(awaken_body("cryo-02", "POD-02", 1, "req-fail-first")),
                Some(access(true)),
            )
            .await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert_eq!(dup["code"], "duplicate_request");

        let (st, full) = stand
            .call(
                "POST",
                "/awaken",
                Some(awaken_body("cryo-02", "POD-02", 1, "req-wake-2")),
                Some(access(true)),
            )
            .await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert_eq!(full["code"], "no_free_berth");

        stand.modules.lock().unwrap().insert(10);
        let (st, s2) = stand
            .call(
                "POST",
                "/awaken",
                Some(awaken_body("cryo-02", "POD-02", 1, "req-wake-3")),
                Some(access(true)),
            )
            .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(s2["counts"]["awake"], 3);
        assert_eq!(s2["counts"]["totalLiving"], 11);
    }

    #[tokio::test]
    async fn company_clock_continues_past_4_5m_km_freezes_on_pause_and_land_route_is_removed() {
        let stand = Stand::new(777, captain_crew(), BTreeSet::from([1]));
        stand.set_clock(49_990_000, Some(10_000));
        stand.now.store(20_000, Ordering::SeqCst);

        // 50,000 s * 103 km/s = 5,150,000 km (no 4,500,000 km cap, phase stays in-transit)
        let (st, beyond) = stand.call("GET", "/", None, Some(access(true))).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(beyond["phase"], "in-transit");
        assert_eq!(beyond["voyage"]["activeFlightMs"], 50_000_000);
        assert_eq!(beyond["voyage"]["distanceCoveredKm"], 5_150_000);
        assert!(beyond["voyage"].get("waypoints").is_none());
        assert!(beyond.get("landingSummary").is_none());

        // Freeze on pause even while wall clock advances
        stand.paused.store(true, Ordering::SeqCst);
        stand.set_clock(50_000_000, None);
        stand.now.store(99_000_000, Ordering::SeqCst);
        let (st, paused_state) = stand.call("GET", "/", None, Some(access(true))).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(paused_state["paused"], true);
        assert_eq!(paused_state["voyage"]["distanceCoveredKm"], 5_150_000);

        // Resume from stored elapsed_ms without counting paused wall time
        stand.paused.store(false, Ordering::SeqCst);
        stand.set_clock(50_000_000, Some(99_000_000));
        stand.now.store(99_005_000, Ordering::SeqCst);
        let (st, resumed) = stand.call("GET", "/", None, Some(access(true))).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(resumed["voyage"]["activeFlightMs"], 50_005_000);
        assert_eq!(resumed["voyage"]["distanceCoveredKm"], 5_150_515);

        // POST /land no longer exists (404)
        let (st, _) = stand
            .call(
                "POST",
                "/land",
                Some(json!({ "expectedRevision": 0, "note": "No landing" })),
                Some(access(true)),
            )
            .await;
        assert_eq!(st, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn legacy_landed_and_approach_saves_load_keep_history_and_allow_awakening() {
        for legacy_phase in ["landed", "approach-ready"] {
            let stand = Stand::new(333, Vec::new(), BTreeSet::from([1, 10]));
            write_legacy_save(&stand, legacy_phase);
            stand.set_clock(10_000, Some(10_000));
            stand.now.store(10_000, Ordering::SeqCst);

            let (st, state) = stand.call("GET", "/", None, None).await;
            assert_eq!(st, StatusCode::OK);
            assert_eq!(state["phase"], "in-transit");
            assert_eq!(state["voyage"]["distanceCoveredKm"], 1_030);
            assert!(state.get("landingSummary").is_none());
            assert_eq!(state["counts"]["awake"], 0);
            assert_eq!(state["colonists"].as_array().unwrap().len(), 10);
            assert!(
                state["journeyLog"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|e| e["id"] == "legacy-evt")
            );

            let req_id = format!("req-legacy-{legacy_phase}");
            let (st, woke) = stand
                .call(
                    "POST",
                    "/awaken",
                    Some(awaken_body("cryo-01", "POD-01", 0, &req_id)),
                    Some(access(true)),
                )
                .await;
            assert_eq!(st, StatusCode::OK);
            assert_eq!(woke["colonists"][0]["wokeAtKm"], 1_030);
            assert_eq!(woke["colonists"][0]["level"], 1);
            assert!(
                woke["journeyLog"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|e| e["id"] == "legacy-evt")
            );
        }
    }

    #[tokio::test]
    async fn id_collision_with_existing_agent_is_preserved_and_awakened_gets_safe_id() {
        let mut initial = captain_crew();
        // Pre-existing real hired agent whose ID collides with sleeping pod "cryo-01".
        initial.push(ActivePerson {
            id: "cryo-01".to_string(),
            name: "Mira Hired".to_string(),
            kind: "agent".to_string(),
            role_label: Some("First Officer".to_string()),
            role_key: None,
            pod_code: None,
            woke_at_km: None,
        });
        let stand = Stand::new(0x1234_5678, initial, BTreeSet::from([1, 10]));

        // live_boot MUST NOT delete the pre-existing agent "cryo-01"!
        live_boot(&stand.deps);
        live_boot(&stand.deps);
        assert!(stand.crew.lock().unwrap().iter().any(|p| p.id == "cryo-01"));

        // Awakening sleeping pod "cryo-01" picks a safe non-colliding ID and leaves Mira untouched.
        let (st, s1) = stand
            .call(
                "POST",
                "/awaken",
                Some(awaken_body("cryo-01", "POD-01", 0, "req-collision-safe")),
                Some(access(true)),
            )
            .await;
        assert_eq!(st, StatusCode::OK);
        let assigned_id = s1["colonists"][0]["crewMemberId"].as_str().unwrap();
        assert_ne!(assigned_id, "cryo-01");
        assert!(assigned_id.starts_with("ark-"));
        {
            let crew = stand.crew.lock().unwrap();
            assert_eq!(crew.len(), 3);
            assert!(
                crew.iter()
                    .any(|p| p.id == "cryo-01" && p.name == "Mira Hired")
            );
            assert!(crew.iter().any(|p| p.id == assigned_id));
        }

        // Game loss of non-cryo hired employee "cryo-01" MUST NOT call remove_crew or delete them.
        let (st, _) = stand
            .call(
                "POST",
                "/record-loss",
                Some(json!({ "personId": "cryo-01", "expectedRevision": 1, "slice": "ark" })),
                Some(access(true)),
            )
            .await;
        assert_eq!(st, StatusCode::OK);
        assert!(
            stand
                .crew
                .lock()
                .unwrap()
                .iter()
                .any(|p| p.id == "cryo-01" && p.name == "Mira Hired"),
            "Non-cryo hired employee must never be deleted from shared/crew by game loss"
        );
    }

    #[tokio::test]
    async fn manual_dismissal_by_owner_is_respected_and_never_resurrected_by_live_boot() {
        let stand = Stand::new(5555, captain_crew(), BTreeSet::from([1]));
        let (st, _) = stand
            .call(
                "POST",
                "/awaken",
                Some(awaken_body("cryo-01", "POD-01", 0, "req-dismiss")),
                Some(access(true)),
            )
            .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(stand.crew.lock().unwrap().len(), 2);

        // Owner manually fires/removes the awakened person from shared/crew.
        stand.crew.lock().unwrap().retain(|p| p.id != "cryo-01");

        // Multiple live_boots and GET / MUST respect dismissal and never re-enroll them.
        live_boot(&stand.deps);
        live_boot(&stand.deps);
        assert_eq!(stand.crew.lock().unwrap().len(), 1);

        let (st, after) = stand.call("GET", "/", None, Some(access(true))).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(after["counts"]["awake"], 1);
        assert_eq!(after["berths"]["available"], 1);
    }

    #[tokio::test]
    async fn a_disk_that_takes_nothing_protects_crew_on_awaken_and_record_loss_then_retry_succeeds()
    {
        let stand = Stand::new(8888, captain_crew(), BTreeSet::from([1]));
        let (st, _) = stand.call("GET", "/", None, Some(access(true))).await;
        assert_eq!(st, StatusCode::OK);

        // The disk takes nothing before awakening -> 500 storage_error, crew untouched.
        disk_takes(&stand.dir, false);
        let (st, err) = stand
            .call(
                "POST",
                "/awaken",
                Some(awaken_body("cryo-01", "POD-01", 0, "req-quota-retry")),
                Some(access(true)),
            )
            .await;
        assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(err["code"], "storage_error");
        assert_eq!(stand.crew.lock().unwrap().len(), 1);

        // Free disk -> retry succeeds with 1 member, zero duplicates.
        disk_takes(&stand.dir, true);
        let (st, ok) = stand
            .call(
                "POST",
                "/awaken",
                Some(awaken_body("cryo-01", "POD-01", 0, "req-quota-retry")),
                Some(access(true)),
            )
            .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(ok["counts"]["awake"], 2);
        assert_eq!(stand.crew.lock().unwrap().len(), 2);

        // The same before record_loss -> 500 storage_error, cryo-01 MUST NOT be removed from crew!
        disk_takes(&stand.dir, false);
        let (st, err) = stand
            .call(
                "POST",
                "/record-loss",
                Some(json!({ "personId": "cryo-01", "expectedRevision": 1, "slice": "ark" })),
                Some(access(true)),
            )
            .await;
        assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(err["code"], "storage_error");
        assert_eq!(stand.crew.lock().unwrap().len(), 2);
        disk_takes(&stand.dir, true);
    }
}
