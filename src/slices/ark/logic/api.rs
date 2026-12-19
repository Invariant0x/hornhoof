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
    ARK_STATE_PATH, ActivePerson, ArkStore, ColonistStatus, CryoColonist, LandingSummary,
    MAX_LANDING_NOTE_CHARS, VoyagePhase, advance_voyage, berth_summary, choose_safe_crew_id,
    living_counts, merge_active_crew, push_log, remember_awaken_request, state_payload,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const SLICE_ID: &str = "worlds/ship/ark";
type Failure = (StatusCode, String, &'static str);
type ProjectSnapshotFn = Arc<dyn Fn(&SliceStore) -> Option<ProjectContext> + Send + Sync>;
type CrewEnrollFn = Arc<
    dyn Fn(&Principal, &CryoColonist, &str, u64, u64, &str) -> Result<(), Failure> + Send + Sync,
>;
type CrewRemoveFn = Arc<dyn Fn(&Principal, &str) -> Result<(), Failure> + Send + Sync>;

#[derive(Clone, Debug)]
pub(super) struct ProjectContext {
    pub initialized: bool,
    pub modules: BTreeSet<u8>,
    pub active_crew: Vec<ActivePerson>,
}

#[derive(Clone)]
struct Deps {
    store: Arc<dyn Fn() -> SliceStore + Send + Sync>,
    project: ProjectSnapshotFn,
    enroll_crew: CrewEnrollFn,
    remove_crew: CrewRemoveFn,
    clock: Arc<dyn Fn() -> u64 + Send + Sync>,
    is_paused: Arc<dyn Fn() -> bool + Send + Sync>,
    last_resumed_at: Arc<dyn Fn() -> Option<u64> + Send + Sync>,
    seed_source: Arc<dyn Fn() -> u64 + Send + Sync>,
    publish_global: bool,
    time_scale: u64,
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

fn configured_time_scale() -> u64 {
    std::env::var("HORNHOOF_ARK_TIME_SCALE")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map(|v| v.clamp(1, 100_000))
        .unwrap_or(1)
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

/// Removes an unsubscribed cryo-origin agent from `workspace/crew`.
/// The crew slice never removes real human accounts, non-cryo hired employees, or any employee
/// linked to a real subscription (`subscriptionId`), preserving subscriptions and reporting.
fn remove_from_workspace_crew(owner: &Principal, person_id: &str) -> Result<(), Failure> {
    let answer = app_platform::operations::call(
        CREW,
        owner,
        "remove_unsubscribed_agent",
        json!({ "id": person_id, "promptPrefix": CRYO_PROMPT_MARKER }),
    )
    .map_err(|_| unavailable("crew_remove_failed"))?;
    match answer["outcome"].as_str() {
        Some("removed" | "not_removable") => Ok(()),
        _ => Err(refusal(&answer, "crew_remove_failed")),
    }
}

const CREW: &str = "workspace/crew";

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
    if let Some(doc) = records.values.get("workspace/crew") {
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
    let records = documents::read_records(&["workspace/crew", "workspace/goals"])?;
    let initialized = records.values.contains_key("workspace/crew")
        || records
            .values
            .get("workspace/goals")
            .and_then(|g| g["onboarded"].as_bool())
            .unwrap_or(false);
    let active_crew = crew_from_records(&records, app_core::aboard::people());
    Some(ProjectContext {
        initialized,
        modules: records.modules,
        active_crew,
    })
}

fn publish_crew_summary(deps: &Deps, project: &ProjectContext, doc: &ArkStore) {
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
    ship_crew::publish_summary(CrewSummary {
        initialized: project.initialized,
        active_count: counts.awake,
        sleeping_count: counts.sleeping,
        first_sleeper_id,
        distance_covered_km: doc.distance_covered_km,
        lost_ids: doc.lost_active_ids.clone(),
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
            enroll_crew: Arc::new(enroll_in_workspace_crew),
            remove_crew: Arc::new(remove_from_workspace_crew),
            clock: Arc::new(now_ms),
            is_paused: Arc::new(app_core::pause::is_paused),
            last_resumed_at: Arc::new(app_core::pause::last_resumed_at_ms),
            seed_source: Arc::new(fresh_archive_seed),
            publish_global: true,
            time_scale: configured_time_scale(),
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
        .route("/land", post(land_ark))
        .with_state(deps)
}

/// Live background voyage ticker started via `boot.rs` (never runs in unit tests).
/// Publishes saved lost_ids immediately on boot and advances flight as soon as
/// the ship exists in Play — before anyone ever opens the Ark screen.
pub(super) fn start_live() {
    let deps = Deps::production();
    // Publish persisted lost_ids immediately before first tick so restart keeps lost people off deck.
    live_tick(&deps);
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_millis(500));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            let deps_c = deps.clone();
            let _ = tokio::task::spawn_blocking(move || live_tick(&deps_c)).await;
        }
    });
}

fn system_owner_principal() -> Principal {
    if let Some(person) = app_core::aboard::people()
        .into_iter()
        .flatten()
        .find(|p| p.owner)
    {
        return Principal {
            id: person.id,
            name: person.name,
            email: String::new(),
            owner: true,
        };
    }
    Principal {
        id: "captain".into(),
        name: "Ship Automation".into(),
        email: String::new(),
        owner: true,
    }
}

/// Completes an interrupted cryo enrollment (crash between `ship-ark.json` write
/// and `workspace/crew` commit). NEVER deletes foreign/subscribed crew members and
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

fn live_tick(deps: &Deps) {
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
    let paused = (deps.is_paused)();
    let resumed = (deps.last_resumed_at)();
    let now = (deps.clock)();
    let changed = advance_voyage(&mut doc, now, paused, resumed, deps.time_scale);
    if !existed || changed || reconciled {
        let _ = store.write_json(ARK_STATE_PATH, &doc);
    }
    publish_crew_summary(deps, &project, &doc);
}

fn fail((status, message, code): Failure) -> Response {
    (
        status,
        Json(json!({
            "error": message,
            "code": code,
        })),
    )
        .into_response()
}

fn storage_failure(err: StoreError) -> Failure {
    match err {
        StoreError::Quota => (
            StatusCode::INSUFFICIENT_STORAGE,
            "Not enough storage space to save ark state.".to_string(),
            "storage_quota",
        ),
        _ => (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Failed to persist ark cryo-archive state.".to_string(),
            "storage_error",
        ),
    }
}

fn load_or_init(store: &SliceStore, deps: &Deps, initial_awake: usize) -> Result<ArkStore, Failure> {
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
        initialized: false,
        modules: BTreeSet::from([1]),
        active_crew: Vec::new(),
    })
}

fn check_revision(doc: &ArkStore, expected: Option<u64>) -> Result<(), Failure> {
    if let Some(exp) = expected
        && exp != doc.revision
    {
        return Err((
            StatusCode::CONFLICT,
            format!(
                "Ark state was updated concurrently (expected revision {exp}, current {}). Refresh and try again.",
                doc.revision
            ),
            "revision_conflict",
        ));
    }
    Ok(())
}

fn require_owner_and_live(deps: &Deps, access: &Access) -> Result<Principal, Failure> {
    if (deps.is_paused)() {
        return Err((
            StatusCode::SERVICE_UNAVAILABLE,
            "Ark actions are disabled while the ship is paused.".to_string(),
            "paused",
        ));
    }
    let Some(user) = &access.user else {
        return Err((
            StatusCode::UNAUTHORIZED,
            "Sign in to manage the ark cryo-archive.".to_string(),
            "unauthorized",
        ));
    };
    if !user.owner {
        return Err((
            StatusCode::FORBIDDEN,
            "Only the ship owner can issue ark commands.".to_string(),
            "owner_required",
        ));
    }
    Ok(user.clone())
}

fn sync_flight(deps: &Deps, store: &SliceStore, doc: &mut ArkStore) -> Result<(), Failure> {
    let paused = (deps.is_paused)();
    let resumed = (deps.last_resumed_at)();
    let now = (deps.clock)();
    let changed = advance_voyage(doc, now, paused, resumed, deps.time_scale);
    if changed {
        store
            .write_json(ARK_STATE_PATH, doc)
            .map_err(storage_failure)?;
    }
    Ok(())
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
    let paused = (deps.is_paused)();
    let resumed = (deps.last_resumed_at)();
    let now = (deps.clock)();
    let changed = if project.initialized {
        advance_voyage(&mut doc, now, paused, resumed, deps.time_scale)
    } else {
        false
    };
    if (changed || (!existed && project.initialized))
        && let Err(err) = store.write_json(ARK_STATE_PATH, &doc)
    {
        return fail(storage_failure(err));
    }
    publish_crew_summary(&deps, &project, &doc);
    Json(state_payload(
        &doc,
        &project.modules,
        &project.active_crew,
        paused,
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
    if let Err(e) = sync_flight(&deps, &store, &mut doc) {
        return fail(e);
    }
    if doc.phase == VoyagePhase::Landed {
        return fail((
            StatusCode::CONFLICT,
            "The ark has already landed; cryo pods are already accounted for in the landing manifest."
                .to_string(),
            "already_landed",
        ));
    }

    let active_before = merge_active_crew(&project.active_crew, &doc);
    let counts_before = living_counts(&doc, &active_before);
    let was_zero_active = active_before.is_empty();
    let berths = berth_summary(&project.modules, &active_before);
    let now = (deps.clock)();
    let km = doc.distance_covered_km;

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
    // If writing `state/ship-ark.json` fails (e.g. disk full), `workspace/crew` is never touched.
    let previous_doc = doc.clone();
    let candidate_snapshot = doc.colonists[idx].clone();
    let colonist = &mut doc.colonists[idx];
    colonist.status = ColonistStatus::Awake;
    colonist.level = 1;
    colonist.fresh_memory = true;
    colonist.shared_handbook_received = true;
    colonist.relations_state = Some("neutral".to_string());
    colonist.handbook_edition = Some(handbook.edition);
    colonist.resolved_emergency = was_zero_active;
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

    // Enroll into `workspace/crew` using the safe non-colliding ID.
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
    // Best-effort flag update: if disk fills up at this exact point, `live_tick` sees `member_id`
    // already present in `workspace/crew` and flips `enrolled_in_crew = true` without duplicating.
    let _ = store.write_json(ARK_STATE_PATH, &doc);

    let project_after = current_project(&deps, &store);
    publish_crew_summary(&deps, &project_after, &doc);
    Json(state_payload(
        &doc,
        &project_after.modules,
        &project_after.active_crew,
        false,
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

async fn record_loss(
    State(deps): State<Deps>,
    Extension(access): Extension<Access>,
    Json(body): Json<RecordLossRequest>,
) -> Response {
    let owner = match require_owner_and_live(&deps, &access) {
        Ok(u) => u,
        Err(e) => return fail(e),
    };
    let actor = owner.name.clone();
    let person_id = body.person_id.trim().to_string();
    if person_id.is_empty() || person_id.len() > 64 {
        return fail((
            StatusCode::UNPROCESSABLE_ENTITY,
            "personId is required.".to_string(),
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
    let cause_key = body
        .cause_key
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 64)
        .unwrap_or(if is_exile {
            "airlock-exile"
        } else {
            "incident-loss"
        })
        .to_string();
    let detail = body
        .detail
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(240).collect::<String>());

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
    if let Err(e) = sync_flight(&deps, &store, &mut doc) {
        return fail(e);
    }
    if doc.lost_active_ids.contains(&person_id) {
        return fail((
            StatusCode::CONFLICT,
            "This person is already recorded as lost.".to_string(),
            "already_lost",
        ));
    }

    let active_before = merge_active_crew(&project.active_crew, &doc);
    let Some(person) = active_before.iter().find(|p| p.id == person_id).cloned() else {
        return fail((
            StatusCode::NOT_FOUND,
            format!("Active crew member «{person_id}» was not found on board."),
            "person_not_found",
        ));
    };

    doc.lost_active_ids.insert(person_id.clone());
    let mut is_cryo_colonist = false;
    if let Some(pod) = doc
        .colonists
        .iter_mut()
        .find(|c| c.status == ColonistStatus::Awake && c.crew_id() == person_id)
    {
        is_cryo_colonist = true;
        pod.status = if is_exile {
            ColonistStatus::Exiled
        } else {
            ColonistStatus::Deceased
        };
    }

    let active_after_loss = merge_active_crew(&project.active_crew, &doc);
    let counts_after = living_counts(&doc, &active_after_loss);
    let now = (deps.clock)();
    doc.revision += 1;
    push_log(
        &mut doc,
        &slice,
        if is_exile {
            "person-exiled"
        } else {
            "person-lost"
        },
        now,
        format!(
            "{} lost from active crew ({cause_key}); awake={}, sleeping={}",
            person.name, counts_after.awake, counts_after.sleeping
        ),
        json!({
            "personId": person_id,
            "name": person.name,
            "kind": person.kind,
            "causeKey": cause_key,
            "detail": detail,
            "actor": actor,
            "awake": counts_after.awake,
            "sleeping": counts_after.sleeping,
            "totalLiving": counts_after.total_living,
        }),
    );

    // Persist the canonical loss fact FIRST; if disk write fails, workspace/crew is untouched.
    if let Err(err) = store.write_json(ARK_STATE_PATH, &doc) {
        return fail(storage_failure(err));
    }
    // Only remove unsubscribed cryo-origin agents from workspace/crew.
    // Real humans, non-cryo hired employees, and subscribed agents keep their crew record & reporting intact.
    if is_cryo_colonist {
        let _ = (deps.remove_crew)(&owner, &person_id);
    }
    let project_after = current_project(&deps, &store);
    publish_crew_summary(&deps, &project_after, &doc);
    Json(state_payload(
        &doc,
        &project_after.modules,
        &project_after.active_crew,
        false,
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
    ))
    .into_response()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LandRequest {
    #[serde(default)]
    expected_revision: Option<u64>,
    #[serde(default)]
    note: Option<String>,
}

async fn land_ark(
    State(deps): State<Deps>,
    Extension(access): Extension<Access>,
    Json(body): Json<LandRequest>,
) -> Response {
    let owner = match require_owner_and_live(&deps, &access) {
        Ok(u) => u,
        Err(e) => return fail(e),
    };
    let actor = owner.name;

    let note = body
        .note
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    if let Some(ref text) = note
        && text.chars().count() > MAX_LANDING_NOTE_CHARS
    {
        return fail((
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("Landing note must be at most {MAX_LANDING_NOTE_CHARS} characters."),
            "note_too_long",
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
    if let Err(e) = check_revision(&doc, body.expected_revision) {
        return fail(e);
    }
    if let Err(e) = sync_flight(&deps, &store, &mut doc) {
        return fail(e);
    }

    if doc.phase == VoyagePhase::Landed {
        return fail((
            StatusCode::CONFLICT,
            "The ark has already completed landing.".to_string(),
            "already_landed",
        ));
    }
    if doc.distance_covered_km < doc.target_distance_km || doc.phase != VoyagePhase::ApproachReady {
        return fail((
            StatusCode::CONFLICT,
            format!(
                "Landing target has not been reached yet ({} km remaining).",
                doc.target_distance_km
                    .saturating_sub(doc.distance_covered_km)
            ),
            "target_not_reached",
        ));
    }

    let now = (deps.clock)();
    let active_now = merge_active_crew(&project.active_crew, &doc);
    let counts = living_counts(&doc, &active_now);
    let total_rescued = counts.total_living;
    let awake_at_landing = counts.awake;
    let cryo_delivered = counts.sleeping;

    doc.phase = VoyagePhase::Landed;
    doc.last_tick_at_ms = None;
    doc.revision += 1;
    doc.landing_summary = Some(LandingSummary {
        destination_key: doc.destination_key.clone(),
        landed_at_ms: now,
        landed_by: actor.clone(),
        total_distance_km: doc.distance_covered_km,
        total_active_flight_ms: doc.active_flight_ms,
        total_rescued,
        awake_at_landing,
        cryo_delivered,
        captain_note: note.clone(),
    });
    let destination_key = doc.destination_key.clone();
    push_log(
        &mut doc,
        "ark",
        "landed",
        now,
        format!(
            "Ark landed at {destination_key} with {total_rescued} rescued ({awake_at_landing} awake, {cryo_delivered} cryo)"
        ),
        json!({
            "destinationKey": destination_key,
            "actor": actor,
            "totalRescued": total_rescued,
            "awakeAtLanding": awake_at_landing,
            "cryoDelivered": cryo_delivered,
            "captainNote": note,
        }),
    );

    if let Err(err) = store.write_json(ARK_STATE_PATH, &doc) {
        return fail(storage_failure(err));
    }
    publish_crew_summary(&deps, &project, &doc);
    Json(state_payload(
        &doc,
        &project.modules,
        &project.active_crew,
        false,
    ))
    .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::{Body, to_bytes};
    use axum::http::Request;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use tower::ServiceExt;

    static SEQ: AtomicU64 = AtomicU64::new(0);

    struct Stand {
        dir: PathBuf,
        now: Arc<AtomicU64>,
        paused: Arc<AtomicBool>,
        resumed_at: Arc<AtomicU64>,
        quota: Arc<AtomicU64>,
        modules: Arc<Mutex<BTreeSet<u8>>>,
        crew: Arc<Mutex<Vec<ActivePerson>>>,
        fail_enroll: Arc<AtomicBool>,
        deps: Deps,
        app: Router,
    }

    impl Stand {
        fn new(time_scale: u64, seed: u64, crew: Vec<ActivePerson>, modules: BTreeSet<u8>) -> Self {
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let dir =
                std::env::temp_dir().join(format!("hornhoof-ark-api-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let now = Arc::new(AtomicU64::new(10_000));
            let paused = Arc::new(AtomicBool::new(false));
            let resumed_at = Arc::new(AtomicU64::new(0));
            let quota = Arc::new(AtomicU64::new(10 * 1024 * 1024));
            let modules_arc = Arc::new(Mutex::new(modules));
            let crew_arc = Arc::new(Mutex::new(crew));
            let fail_enroll = Arc::new(AtomicBool::new(false));

            let dir_c = dir.clone();
            let now_c = Arc::clone(&now);
            let paused_c = Arc::clone(&paused);
            let resumed_c = Arc::clone(&resumed_at);
            let quota_c = Arc::clone(&quota);
            let mod_c = Arc::clone(&modules_arc);
            let crew_read_c = Arc::clone(&crew_arc);
            let crew_enroll_c = Arc::clone(&crew_arc);
            let crew_remove_c = Arc::clone(&crew_arc);
            let fail_enroll_c = Arc::clone(&fail_enroll);

            let deps = Deps {
                store: Arc::new(move || {
                    Store::new(dir_c.clone(), quota_c.load(Ordering::SeqCst))
                        .for_slice(SLICE_ID)
                        .unwrap()
                }),
                project: Arc::new(move |_| {
                    Some(ProjectContext {
                        initialized: true,
                        modules: mod_c.lock().unwrap().clone(),
                        active_crew: crew_read_c.lock().unwrap().clone(),
                    })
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
                last_resumed_at: Arc::new(move || {
                    let v = resumed_c.load(Ordering::SeqCst);
                    (v > 0).then_some(v)
                }),
                seed_source: Arc::new(move || seed),
                publish_global: false,
                time_scale,
                lock: Arc::new(Mutex::new(())),
            };
            let app = routes(deps.clone());
            Self {
                dir,
                now,
                paused,
                resumed_at,
                quota,
                modules: modules_arc,
                crew: crew_arc,
                fail_enroll,
                deps,
                app,
            }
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

    async fn call(
        app: &Router,
        method: &str,
        uri: &str,
        body: Option<Value>,
        who: Option<Access>,
    ) -> (StatusCode, Value) {
        let mut builder = Request::builder().method(method).uri(uri);
        if body.is_some() {
            builder = builder.header("content-type", "application/json");
        }
        let req_body = body
            .map(|v| Body::from(v.to_string()))
            .unwrap_or_else(Body::empty);
        let mut req = builder.body(req_body).unwrap();
        if let Some(a) = who {
            req.extensions_mut().insert(a);
        }
        let res = app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = to_bytes(res.into_body(), 1_000_000).await.unwrap();
        let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, json)
    }

    #[tokio::test]
    async fn voyage_ticks_before_first_visit_enforces_real_crew_berths_confirmation_and_landing() {
        let stand = Stand::new(1, 9001, captain_crew(), BTreeSet::from([1]));

        live_tick(&stand.deps);
        stand.now.store(14_000, Ordering::SeqCst);
        live_tick(&stand.deps);

        let (st, s0) = call(&stand.app, "GET", "/", None, Some(access(true))).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(s0["voyage"]["activeFlightMs"], 4_000);
        assert_eq!(s0["voyage"]["distanceCoveredKm"], 412);
        assert_eq!(s0["counts"]["sleeping"], 10);
        assert_eq!(s0["counts"]["awake"], 1);
        assert_eq!(s0["counts"]["totalLiving"], 11);
        assert_eq!(s0["berths"]["available"], 1);

        // Simulated crew-enrollment failure must NOT leave a half-born awakened colonist in Ark!
        stand.fail_enroll.store(true, Ordering::SeqCst);
        let (st, err) = call(
            &stand.app,
            "POST",
            "/awaken",
            Some(json!({
                "colonistId": "cryo-01",
                "expectedRevision": 0,
                "confirmed": true,
                "confirmPodCode": "POD-01",
                "requestId": "req-fail-first"
            })),
            Some(access(true)),
        )
        .await;
        assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(err["code"], "crew_enroll_failed");
        let (_, still_clean) = call(&stand.app, "GET", "/", None, Some(access(true))).await;
        assert_eq!(still_clean["counts"]["sleeping"], 10);
        assert_eq!(still_clean["counts"]["awake"], 1);
        assert_eq!(still_clean["colonists"][0]["status"], "sleeping");

        // Retry after recovery succeeds cleanly with ONE enrolled member and ONE awakening record!
        stand.fail_enroll.store(false, Ordering::SeqCst);
        let (st, s1) = call(
            &stand.app,
            "POST",
            "/awaken",
            Some(json!({
                "colonistId": "cryo-01",
                "expectedRevision": 0,
                "confirmed": true,
                "confirmPodCode": "POD-01",
                "requestId": "req-fail-first"
            })),
            Some(access(true)),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(s1["counts"]["sleeping"], 9);
        assert_eq!(s1["counts"]["awake"], 2);
        assert_eq!(s1["counts"]["totalLiving"], 11);
        assert_eq!(s1["colonists"][0]["level"], 1);
        assert_eq!(s1["colonists"][0]["relationsState"], "neutral");
        assert_eq!(s1["colonists"][0]["sharedHandbookReceived"], true);
        assert_eq!(stand.crew.lock().unwrap().len(), 2);

        // Duplicate request rejected (409) and zero berth rejected (409)
        let (st, err) = call(
            &stand.app,
            "POST",
            "/awaken",
            Some(json!({
                "colonistId": "cryo-02",
                "expectedRevision": 1,
                "confirmed": true,
                "confirmPodCode": "POD-02",
                "requestId": "req-wake-2"
            })),
            Some(access(true)),
        )
        .await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert_eq!(err["code"], "no_free_berth");

        // Building Living Quarters (10) adds 4 berths
        stand.modules.lock().unwrap().insert(10);
        let (st, s2) = call(
            &stand.app,
            "POST",
            "/awaken",
            Some(json!({
                "colonistId": "cryo-02",
                "expectedRevision": 1,
                "confirmed": true,
                "confirmPodCode": "POD-02",
                "requestId": "req-wake-3"
            })),
            Some(access(true)),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(s2["counts"]["sleeping"], 8);
        assert_eq!(s2["counts"]["awake"], 3);
        assert_eq!(s2["counts"]["totalLiving"], 11);
    }

    #[tokio::test]
    async fn pause_freezes_flight_and_landing_records_rescued_people() {
        let stand = Stand::new(50_000, 777, captain_crew(), BTreeSet::from([1]));
        let (st, _) = call(&stand.app, "GET", "/", None, Some(access(true))).await;
        assert_eq!(st, StatusCode::OK);

        stand.paused.store(true, Ordering::SeqCst);
        let (st, _) = call(&stand.app, "GET", "/", None, Some(access(true))).await;
        assert_eq!(st, StatusCode::OK);
        stand.now.store(50_000, Ordering::SeqCst);
        let (st, paused_state) = call(&stand.app, "GET", "/", None, Some(access(true))).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(paused_state["voyage"]["distanceCoveredKm"], 0);

        stand.paused.store(false, Ordering::SeqCst);
        stand.resumed_at.store(50_000, Ordering::SeqCst);
        stand.now.store(51_000, Ordering::SeqCst);
        let (st, arrived) = call(&stand.app, "GET", "/", None, Some(access(true))).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(arrived["phase"], "approach-ready");

        let (st, landed) = call(
            &stand.app,
            "POST",
            "/land",
            Some(json!({ "expectedRevision": 0, "note": "Safe touchdown on Basin Rim" })),
            Some(access(true)),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(landed["phase"], "landed");
        assert_eq!(landed["landingSummary"]["totalRescued"], 11);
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
        let stand = Stand::new(1, 0x1234_5678, initial, BTreeSet::from([1, 10]));

        // live_tick MUST NOT delete the pre-existing agent "cryo-01"!
        live_tick(&stand.deps);
        live_tick(&stand.deps);
        assert!(stand.crew.lock().unwrap().iter().any(|p| p.id == "cryo-01"));

        // Awakening sleeping pod "cryo-01" picks a safe non-colliding ID and leaves Mira untouched.
        let (st, s1) = call(
            &stand.app,
            "POST",
            "/awaken",
            Some(json!({
                "colonistId": "cryo-01",
                "expectedRevision": 0,
                "confirmed": true,
                "confirmPodCode": "POD-01",
                "requestId": "req-collision-safe"
            })),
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
        let (st, _) = call(
            &stand.app,
            "POST",
            "/record-loss",
            Some(json!({
                "personId": "cryo-01",
                "expectedRevision": 1,
                "slice": "ark"
            })),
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
            "Non-cryo hired employee must never be deleted from workspace/crew by game loss"
        );
    }

    #[tokio::test]
    async fn manual_dismissal_by_owner_is_respected_and_never_resurrected_by_live_tick() {
        let stand = Stand::new(1, 5555, captain_crew(), BTreeSet::from([1]));
        let (st, _) = call(
            &stand.app,
            "POST",
            "/awaken",
            Some(json!({
                "colonistId": "cryo-01",
                "expectedRevision": 0,
                "confirmed": true,
                "confirmPodCode": "POD-01",
                "requestId": "req-dismiss"
            })),
            Some(access(true)),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(stand.crew.lock().unwrap().len(), 2);

        // Owner manually fires/removes the awakened person from workspace/crew.
        stand.crew.lock().unwrap().retain(|p| p.id != "cryo-01");

        // Multiple live_ticks and GET / MUST respect dismissal and never re-enroll them.
        live_tick(&stand.deps);
        live_tick(&stand.deps);
        assert_eq!(stand.crew.lock().unwrap().len(), 1);

        let (st, after) = call(&stand.app, "GET", "/", None, Some(access(true))).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(after["counts"]["awake"], 1);
        assert_eq!(after["berths"]["available"], 1);
    }

    #[tokio::test]
    async fn full_disk_quota_error_protects_crew_on_awaken_and_record_loss_then_retry_succeeds() {
        let stand = Stand::new(1, 8888, captain_crew(), BTreeSet::from([1]));
        let (st, _) = call(&stand.app, "GET", "/", None, Some(access(true))).await;
        assert_eq!(st, StatusCode::OK);

        // Simulate full disk (quota = 1 byte) before awakening -> 507 storage_quota, crew untouched.
        stand.quota.store(1, Ordering::SeqCst);
        let (st, err) = call(
            &stand.app,
            "POST",
            "/awaken",
            Some(json!({
                "colonistId": "cryo-01",
                "expectedRevision": 0,
                "confirmed": true,
                "confirmPodCode": "POD-01",
                "requestId": "req-quota-retry"
            })),
            Some(access(true)),
        )
        .await;
        assert_eq!(st, StatusCode::INSUFFICIENT_STORAGE);
        assert_eq!(err["code"], "storage_quota");
        assert_eq!(stand.crew.lock().unwrap().len(), 1);

        // Free disk -> retry succeeds with 1 member, zero duplicates.
        stand.quota.store(10 * 1024 * 1024, Ordering::SeqCst);
        let (st, ok) = call(
            &stand.app,
            "POST",
            "/awaken",
            Some(json!({
                "colonistId": "cryo-01",
                "expectedRevision": 0,
                "confirmed": true,
                "confirmPodCode": "POD-01",
                "requestId": "req-quota-retry"
            })),
            Some(access(true)),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(ok["counts"]["awake"], 2);
        assert_eq!(stand.crew.lock().unwrap().len(), 2);

        // Full disk before record_loss -> 507 storage_quota, cryo-01 MUST NOT be removed from crew!
        stand.quota.store(1, Ordering::SeqCst);
        let (st, err) = call(
            &stand.app,
            "POST",
            "/record-loss",
            Some(json!({
                "personId": "cryo-01",
                "expectedRevision": 1,
                "slice": "ark"
            })),
            Some(access(true)),
        )
        .await;
        assert_eq!(st, StatusCode::INSUFFICIENT_STORAGE);
        assert_eq!(err["code"], "storage_quota");
        assert_eq!(stand.crew.lock().unwrap().len(), 2);
    }
}
