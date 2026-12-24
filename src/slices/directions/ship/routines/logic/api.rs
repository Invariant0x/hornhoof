//! Crew life service: persistence (`state/ship-routines.json`), HTTP routes and the
//! tick shared with `boot.rs`. The simulation itself lives in `model.rs`.
//!
//! Routes (mounted at `/api/directions/ship/routines`):
//! - `GET /?since=<revision>` snapshot, or 204 when nothing changed
//! - `POST /initiative {enabled}`, `/revert {id}`, `/hold {id, hold}` (owner only)

use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use app_core::access::{Access, Principal};
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, Query, State, rejection::JsonRejection},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};

use app_platform::{
    origin,
    storage::{SliceStore, Store},
};

#[path = "model.rs"]
pub(super) mod model;
#[path = "visibility.rs"]
pub(super) mod visibility;
use model::{Catalog, Context, Effect, Member, Placement, State as Life};

const SLICE_ID: &str = "directions/ship/routines";
const PATH: &str = "state/ship-routines.json";
const SAVE_EVERY: Duration = Duration::from_secs(1);
/// Life seconds that may pass without a save even when nothing changed.
const MAX_UNSAVED: f64 = 5.0;
const MAX_BODY: usize = 4 * 1024;
pub(super) const DECOR: &str = "directions/ship/decor";

type Failure = (StatusCode, String);
pub(super) type Shared = Arc<Mutex<Service>>;
/// Asks the decor slice (the owner of the furniture record) to do an operation on behalf of a principal.
type Decor = Arc<dyn Fn(&Principal, &str, Value) -> Result<Value, Failure> + Send + Sync>;

pub(super) struct Service {
    store: SliceStore,
    pub(super) state: Life,
    pub(super) watch: visibility::Watch,
    ctx: Context,
    paused: bool,
    saved_revision: u64,
    /// Life time (seconds) of the last successful save: a quiet night changes no revision but time still moves.
    saved_t: f64,
    last_save: Option<Instant>,
    layout_key: String,
    decor: Decor,
    /// What was last published for work agents (`app_core::character`).
    published: Vec<(String, [String; 3])>,
}

/// The saved state, `None` if there is none yet. A file that cannot be used is kept under
/// `state/ship-routines.broken-<unix>.json` (readable JSON) or described there (unreadable), never silently dropped.
fn load_or_preserve(store: &SliceStore, catalog: &Catalog) -> Option<Life> {
    let unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let broken = format!("state/ship-routines.broken-{unix}.json");
    let (reason, copy) = match store.read_json::<Value>(PATH) {
        Ok(None) => return None,
        Err(e) => (e.to_string(), json!({ "unreadable": e.to_string() })),
        Ok(Some(value)) => match model::from_persisted(value.clone()) {
            Err(e) => (e, value),
            Ok(mut state) => match model::check(&state, catalog) {
                Ok(()) => {
                    model::ensure_profiles(&mut state);
                    return Some(state);
                }
                Err(first) => {
                    // The catalog changed under a living state: relay items, keep the life.
                    let moved = model::migrate(&mut state, catalog);
                    match model::check(&state, catalog) {
                        Ok(()) => {
                            model::ensure_profiles(&mut state);
                            eprintln!(
                                "routines: catalog changed ({first}); moved {moved} items and kept the life"
                            );
                            return Some(state);
                        }
                        Err(e) => (e, value),
                    }
                }
            },
        },
    };
    eprintln!(
        "routines: {PATH} is unusable ({reason}); saved a copy as {broken} and starting a new life"
    );
    let _ = store.write_json(&broken, &copy);
    None
}

fn fresh_seed() -> u64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(1);
    nanos ^ ((std::process::id() as u64) << 32)
}

pub(super) fn live_decor() -> Decor {
    Arc::new(|who, op, input| {
        app_platform::operations::call(DECOR, who, op, input, super::resources()).map_err(|e| {
            let (status, text) = match e {
                app_platform::operations::OperationError::Forbidden => {
                    (StatusCode::FORBIDDEN, "Нет права менять расстановку")
                }
                app_platform::operations::OperationError::Invalid(_) => {
                    (StatusCode::BAD_REQUEST, "Некорректная перестановка")
                }
                _ => (
                    StatusCode::SERVICE_UNAVAILABLE,
                    "Расстановка мебели недоступна",
                ),
            };
            failure(status, text)
        })
    })
}

/// A crew move through the decor slice: `Ok` when written, otherwise the reason it was not.
pub(super) fn crew_move(
    decor: &Decor,
    who: &Principal,
    code: u32,
    to: &Placement,
) -> Result<(), String> {
    let answer = decor(who, "crew_move", json!({ "code": code, "to": to }))
        .map_err(|(_, message)| message)?;
    match answer["outcome"].as_str() {
        Some("written") => Ok(()),
        Some("refused") => Err(answer["message"]
            .as_str()
            .unwrap_or("Перестановка отклонена")
            .to_owned()),
        _ => Err("Перестановка ничего не изменила".to_owned()),
    }
}

impl Service {
    pub(super) fn open(store: SliceStore, catalog: Arc<Catalog>, seed: u64, decor: Decor) -> Self {
        let loaded = load_or_preserve(&store, &catalog);
        let fresh = loaded.is_none();
        let state = loaded.unwrap_or_else(|| Life::new(seed));
        let mut service = Service {
            store,
            saved_revision: state.revision,
            saved_t: state.t,
            state,
            watch: visibility::Watch::default(),
            ctx: Context::new(catalog),
            paused: false,
            last_save: None,
            layout_key: String::new(),
            decor,
            published: vec![],
        };
        service.raise_saved_alarm();
        if fresh {
            service.save();
        }
        service
    }

    /// An evacuation that was in force when the state was saved is raised again (it lives in memory only).
    fn raise_saved_alarm(&mut self) {
        let Some(a) = self.state.alarm.clone() else {
            return;
        };
        if app_core::alarm::current().is_some() {
            return;
        }
        match app_core::alarm::raise(a.rooms.clone(), a.safe, &a.reason, &a.by) {
            Some(id) => self.state.alarm = Some(model::Alarm { id, ..a }),
            None => self.state.alarm = None,
        }
    }

    /// The people's character lines when they differ from what was last published.
    pub(super) fn characters_changed(&mut self) -> Option<Vec<app_core::character::Character>> {
        let now = model::voice_lines(&self.state);
        if now == self.published || (self.published.is_empty() && now.is_empty()) {
            return None;
        }
        self.published = now.clone();
        Some(
            now.into_iter()
                .map(|(id, lines)| app_core::character::Character { id, lines })
                .collect(),
        )
    }

    fn save(&mut self) {
        // A failed write is retried on the next change; the simulation keeps running.
        if self
            .store
            .write_json(PATH, &model::to_persisted(&self.state))
            .is_ok()
        {
            self.saved_revision = self.state.revision;
            self.saved_t = self.state.t;
            self.last_save = Some(Instant::now());
        }
    }

    fn pause(&mut self, paused: bool) {
        if self.paused != paused {
            self.paused = paused;
            self.state.revision += 1;
        }
    }

    fn observe(&mut self, now: Instant, epoch: u64, paused: bool) {
        self.watch.visit(now, epoch, paused);
        self.pause(paused);
        if !paused {
            model::skip_unseen(&mut self.state, self.watch.take_gap());
        }
    }

    /// An unattended installation only updates records relevant to agent
    /// work. Keep the last layout until the next visible, complete read.
    fn background(&mut self, mut ctx: Context) {
        let roster = self.ctx.members != ctx.members
            || self.ctx.lost != ctx.lost
            || self.ctx.modules != ctx.modules
            || self.state.people.iter().any(|p| p.absent_since.is_some());
        ctx.layout = std::mem::take(&mut self.ctx.layout);
        if roster || self.ctx.board != ctx.board || self.state.alarm != ctx.alarm {
            model::skip_unseen(&mut self.state, self.watch.take_gap());
            if roster || self.state.alarm != ctx.alarm {
                model::sync_crew(&mut self.state, &ctx);
            }
            if let Some(board) = &ctx.board {
                let t = self.state.t;
                model::progression::sync_board(&mut self.state, board, t);
            }
        }
        self.ctx = ctx;
    }

    pub(super) fn poll(
        &mut self,
        ctx: Option<Context>,
        now: Instant,
        epoch: u64,
        paused: bool,
    ) -> Vec<Effect> {
        let step = self.watch.sample(now, epoch, paused);
        self.pause(paused);
        if !paused && let Some(ctx) = ctx {
            if let Some(dt) = step {
                model::skip_unseen(&mut self.state, self.watch.take_gap());
                return self.tick(dt, false, ctx, now);
            }
            self.background(ctx);
        }
        // Flush the last visible frame and any new credits, never an idle heartbeat.
        if self.state.revision != self.saved_revision || self.state.t != self.saved_t {
            self.save();
        }
        vec![]
    }

    /// One simulation step of `dt` seconds. Paused: nothing advances.
    pub(super) fn tick(
        &mut self,
        dt: f64,
        paused: bool,
        ctx: Context,
        now: Instant,
    ) -> Vec<Effect> {
        let key = serde_json::to_string(&ctx.layout).unwrap_or_default();
        if key != self.layout_key {
            self.layout_key = key;
            self.state.revision += 1;
        }
        self.ctx = ctx;
        let mut effects = vec![];
        if paused != self.paused {
            self.pause(paused);
            self.save();
        }
        if !paused {
            let to = self.state.t + dt.max(0.0);
            effects = model::advance(&mut self.state, &self.ctx, to);
        }
        let due = self
            .last_save
            .is_none_or(|t| now.duration_since(t) >= SAVE_EVERY);
        let drifted = self.state.t - self.saved_t > MAX_UNSAVED;
        if (self.state.revision != self.saved_revision || drifted) && due {
            self.save();
        }
        effects
    }

    /// A cancelled move never reached decor. Do not log it as a failed
    /// rearrangement or block the room for an entire day.
    pub(super) fn discard(&mut self, id: &str) {
        self.state.pending.retain(|p| p.id != id);
        self.save();
    }

    pub(super) fn apply(&mut self, id: &str, result: Result<(), String>) {
        model::apply_furniture_result(&mut self.state, id, result);
        self.save();
    }

    pub(super) fn decor(&self) -> Decor {
        Arc::clone(&self.decor)
    }

    pub(super) fn catalog(&self) -> Arc<Catalog> {
        Arc::clone(&self.ctx.catalog)
    }

    fn snapshot(&self) -> Value {
        json!(model::snapshot(&self.state, &self.ctx, self.paused))
    }
}

/// Only AI employees occupy places or handle inventory. Human membership stays in the workspace.
pub(super) fn context_from(
    values: &dyn Fn(&str) -> Option<Value>,
    modules: BTreeSet<u8>,
    catalog: Arc<Catalog>,
) -> Context {
    let mut ctx = Context::new(catalog);
    ctx.modules = modules;
    ctx.lost = app_core::ship_crew::lost_ids();
    if let Some(crew) = values("shared/crew") {
        for m in crew["members"].as_array().into_iter().flatten() {
            let (Some(id), Some(name)) = (m["id"].as_str(), m["name"].as_str()) else {
                continue;
            };
            if m.get("excluded").is_some_and(Value::is_object) {
                ctx.lost.insert(id.to_owned());
                ctx.members.retain(|x| x.id != id);
                continue;
            }
            let Some("agent") = m["kind"].as_str() else {
                continue;
            };
            if ctx.lost.contains(id) || ctx.members.iter().any(|x| x.id == id) {
                continue;
            }
            ctx.members.push(Member {
                id: id.into(),
                name: name.into(),
                kind: "agent".into(),
            });
        }
    }
    if let Some(work) = values("shared/assignments") {
        ctx.board = model::progression::extract_board(&work);
        for item in work["items"].as_array().into_iter().flatten() {
            if item["status"] == "active" {
                for owner in item["ownerIds"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_str())
                {
                    if ctx.lost.contains(owner) {
                        continue;
                    }
                    ctx.working.insert(owner.to_owned());
                    if let Some(id) = item["id"].as_str() {
                        ctx.tasks
                            .entry(owner.to_owned())
                            .or_insert_with(|| id.to_owned());
                    }
                }
            }
        }
    }
    if let Some(decor) = values(DECOR) {
        for entry in decor["items"].as_array().into_iter().flatten() {
            if let Ok(p) = serde_json::from_value::<Placement>(entry.clone()) {
                ctx.layout.push(p);
            }
        }
    }
    ctx
}

/// The evacuation currently in force, as the simulation sees it.
pub(super) fn current_alarm() -> Option<model::Alarm> {
    app_core::alarm::current().map(|e| model::Alarm {
        id: e.id,
        rooms: e.rooms,
        safe: e.safe,
        reason: e.reason,
        by: e.by,
    })
}

pub(super) fn shared() -> Shared {
    static SHARED: OnceLock<Shared> = OnceLock::new();
    Arc::clone(SHARED.get_or_init(|| {
        Arc::new(Mutex::new(Service::open(
            Store::configured()
                .for_slice(SLICE_ID)
                .unwrap_or_else(|e| panic!("{e}")),
            Arc::new(Catalog::load()),
            fresh_seed(),
            live_decor(),
        )))
    }))
}

pub(super) fn router() -> Router {
    routes(shared())
}

fn routes(shared: Shared) -> Router {
    Router::new()
        .route("/", get(snapshot))
        .route("/initiative", post(post_initiative))
        .route("/revert", post(post_revert))
        .route("/hold", post(post_hold))
        .route("/character/{id}", get(get_character))
        .route("/muster", post(post_muster))
        .route("/muster/clear", post(post_muster_clear))
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .layer(axum::middleware::map_response(no_store))
        .with_state(shared)
}

async fn no_store(mut res: Response) -> Response {
    let headers = res.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    res
}

fn fail((status, message): Failure) -> Response {
    let code = message.starts_with("Игра на паузе").then_some("paused");
    (status, Json(json!({ "error": message, "code": code }))).into_response()
}
fn failure(status: StatusCode, message: &str) -> Failure {
    (status, message.to_owned())
}

fn authorize(
    headers: &HeaderMap,
    access: Option<Extension<Access>>,
    mutate: bool,
) -> Result<Principal, Failure> {
    let user = access.and_then(|Extension(a)| a.user.map(|u| (u, a.external)));
    let Some((user, external)) = user else {
        return Err(failure(StatusCode::UNAUTHORIZED, "Войдите в проект"));
    };
    if origin::cross_site(headers) {
        return Err(failure(StatusCode::FORBIDDEN, "Доступ закрыт"));
    }
    if mutate {
        if !user.owner || external {
            return Err(failure(
                StatusCode::FORBIDDEN,
                "Распоряжаться бытом экипажа может только владелец",
            ));
        }
        if headers.get("x-hornhoof").and_then(|v| v.to_str().ok()) != Some("bridge") {
            return Err(failure(
                StatusCode::FORBIDDEN,
                "Запрос отклонён: нет заголовка X-Hornhoof",
            ));
        }
    }
    Ok(user)
}

fn lock(shared: &Shared) -> Result<std::sync::MutexGuard<'_, Service>, Failure> {
    shared.lock().map_err(|_| {
        failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Состояние быта недоступно",
        )
    })
}

#[derive(Deserialize)]
struct Since {
    since: Option<u64>,
}

async fn snapshot(
    State(shared): State<Shared>,
    method: Method,
    headers: HeaderMap,
    access: Option<Extension<Access>>,
    Query(q): Query<Since>,
) -> Response {
    if let Err(e) = authorize(&headers, access, false) {
        return fail(e);
    }
    let mut guard = match lock(&shared) {
        Ok(g) => g,
        Err(e) => return fail(e),
    };
    // A 204 confirms a live viewer too. HEAD and failed requests do not.
    if method == Method::GET {
        let epoch = app_core::pause::epoch();
        guard.observe(Instant::now(), epoch, app_core::pause::paused_since(epoch));
    }
    if q.since == Some(guard.state.revision) {
        return StatusCode::NO_CONTENT.into_response();
    }
    Json(guard.snapshot()).into_response()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InitiativeBody {
    enabled: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RevertBody {
    id: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HoldBody {
    id: String,
    hold: bool,
}

#[derive(Deserialize)]
struct CharacterQuery {
    lang: Option<String>,
}

/// The character as the card shows it, under the header of the block in the work instructions.
/// Readable by the owner and by the member themself.
async fn get_character(
    State(shared): State<Shared>,
    headers: HeaderMap,
    access: Option<Extension<Access>>,
    axum::extract::Path(id): axum::extract::Path<String>,
    Query(q): Query<CharacterQuery>,
) -> Response {
    let run = || -> Result<Value, Failure> {
        let user = authorize(&headers, access, false)?;
        if !user.owner && user.id != id {
            return Err(failure(
                StatusCode::FORBIDDEN,
                "Характер виден владельцу и самому участнику",
            ));
        }
        let guard = lock(&shared)?;
        let kind = guard
            .state
            .people
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.kind.clone())
            .unwrap_or_default();
        let lang = q.lang.unwrap_or_else(|| "en".into());
        let card = model::character_lines(&guard.state)
            .into_iter()
            .find(|(of, _)| *of == id && kind == "agent")
            .map(|(id, lines)| app_core::character::Character { id, lines });
        let text = card.map_or_else(String::new, |c| {
            super::instructions::headed(&lang, c.line(&lang))
        });
        Ok(json!({ "id": id, "lang": lang, "text": text }))
    };
    run().map(|v| Json(v).into_response()).unwrap_or_else(fail)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MusterBody {
    rooms: Vec<u8>,
    safe: Option<u8>,
}

/// The captain's general muster: everybody leaves `rooms` for `safe` (or the nearest other room).
async fn post_muster(
    State(shared): State<Shared>,
    headers: HeaderMap,
    access: Option<Extension<Access>>,
    raw: Result<Json<MusterBody>, JsonRejection>,
) -> Response {
    let run = || -> Result<Value, Failure> {
        let owner = authorize(&headers, access, true)?;
        let req = body(raw, "Ожидается JSON вида {rooms, safe?}")?;
        let mut guard = lock(&shared)?;
        if guard.paused || app_core::pause::is_paused() {
            return Err(failure(
                StatusCode::CONFLICT,
                "Игра на паузе: общий сбор объявить нельзя",
            ));
        }
        let rooms: BTreeSet<u8> = req.rooms.iter().copied().collect();
        let known = |r: u8| r == 1 || guard.ctx.modules.contains(&r);
        if rooms.is_empty()
            || !rooms.iter().all(|r| known(*r))
            || req.safe.is_some_and(|s| !known(s) || rooms.contains(&s))
        {
            return Err(failure(
                StatusCode::UNPROCESSABLE_ENTITY,
                "Укажите существующие помещения; безопасное не может быть в списке эвакуации",
            ));
        }
        // Somebody has to be able to go somewhere: a built room that is not being evacuated (the safe one, if named).
        let somewhere = std::iter::once(1u8)
            .chain(guard.ctx.modules.iter().copied())
            .any(|r| !rooms.contains(&r) && req.safe.is_none_or(|s| s == r));
        if !somewhere {
            return Err(failure(
                StatusCode::UNPROCESSABLE_ENTITY,
                "Собраться некуда: нет другого помещения",
            ));
        }
        let by = owner.name.clone();
        let Some(id) = app_core::alarm::raise(rooms.clone(), req.safe, "muster", &by) else {
            return Err(failure(
                StatusCode::UNPROCESSABLE_ENTITY,
                "Общий сбор не принят",
            ));
        };
        guard.state.revision += 1;
        // The answer shows the alarm that was raised (the crew reacts on the next tick).
        let mut snapshot = guard.snapshot();
        snapshot["alarm"] = json!(model::LifeAlarm {
            id,
            rooms: rooms.iter().copied().collect(),
            safe: req.safe,
            reason: "muster".into(),
            by
        });
        Ok(snapshot)
    };
    run().map(|v| Json(v).into_response()).unwrap_or_else(fail)
}

async fn post_muster_clear(
    State(shared): State<Shared>,
    headers: HeaderMap,
    access: Option<Extension<Access>>,
) -> Response {
    let run = || -> Result<Value, Failure> {
        authorize(&headers, access, true)?;
        let mut guard = lock(&shared)?;
        if guard.paused || app_core::pause::is_paused() {
            return Err(failure(
                StatusCode::CONFLICT,
                "Игра на паузе: отбой дать нельзя",
            ));
        }
        let Some(current) = app_core::alarm::current() else {
            return Err(failure(StatusCode::CONFLICT, "Тревоги нет"));
        };
        app_core::alarm::clear(current.id);
        guard.state.revision += 1;
        Ok(guard.snapshot())
    };
    run().map(|v| Json(v).into_response()).unwrap_or_else(fail)
}

fn body<T>(raw: Result<Json<T>, JsonRejection>, shape: &str) -> Result<T, Failure> {
    raw.map(|Json(v)| v)
        .map_err(|_| failure(StatusCode::UNPROCESSABLE_ENTITY, shape))
}

async fn post_initiative(
    State(shared): State<Shared>,
    headers: HeaderMap,
    access: Option<Extension<Access>>,
    raw: Result<Json<InitiativeBody>, JsonRejection>,
) -> Response {
    let run = || -> Result<Value, Failure> {
        authorize(&headers, access, true)?;
        let req = body(raw, "Ожидается JSON вида {enabled}")?;
        let mut guard = lock(&shared)?;
        model::set_initiative(&mut guard.state, req.enabled);
        guard.save();
        Ok(guard.snapshot())
    };
    run().map(|v| Json(v).into_response()).unwrap_or_else(fail)
}

async fn post_hold(
    State(shared): State<Shared>,
    headers: HeaderMap,
    access: Option<Extension<Access>>,
    raw: Result<Json<HoldBody>, JsonRejection>,
) -> Response {
    let run = || -> Result<Value, Failure> {
        authorize(&headers, access, true)?;
        let req = body(raw, "Ожидается JSON вида {id, hold}")?;
        let mut guard = lock(&shared)?;
        if !model::set_hold(&mut guard.state, &req.id, req.hold) {
            return Err(failure(StatusCode::NOT_FOUND, "Такого члена экипажа нет"));
        }
        guard.save();
        Ok(guard.snapshot())
    };
    run().map(|v| Json(v).into_response()).unwrap_or_else(fail)
}

async fn post_revert(
    State(shared): State<Shared>,
    headers: HeaderMap,
    access: Option<Extension<Access>>,
    raw: Result<Json<RevertBody>, JsonRejection>,
) -> Response {
    let run = || -> Result<Value, Failure> {
        let owner = authorize(&headers, access, true)?;
        let req = body(raw, "Ожидается JSON вида {id}")?;
        let (code, from, to, decor) = {
            let guard = lock(&shared)?;
            let (code, from, to) =
                model::revert_target(&guard.state, &req.id).map_err(|(status, msg)| {
                    (
                        StatusCode::from_u16(status).unwrap_or(StatusCode::CONFLICT),
                        msg.to_owned(),
                    )
                })?;
            (code, from, to, Arc::clone(&guard.decor))
        };
        // The lock is not held while the decor record is written.
        let answer = decor(
            &owner,
            "revert",
            json!({ "code": code, "from": from, "to": to }),
        )?;
        match answer["outcome"].as_str() {
            Some("written" | "unchanged") => {}
            Some("mismatch") => {
                return Err(failure(
                    StatusCode::CONFLICT,
                    "Мебель уже сдвинули после перестановки экипажа",
                ));
            }
            _ => {
                let status = answer["status"]
                    .as_u64()
                    .and_then(|s| u16::try_from(s).ok());
                return Err(failure(
                    status
                        .and_then(|s| StatusCode::from_u16(s).ok())
                        .unwrap_or(StatusCode::CONFLICT),
                    answer["message"]
                        .as_str()
                        .unwrap_or("Перестановка отклонена"),
                ));
            }
        }
        let mut guard = lock(&shared)?;
        model::mark_reverted(&mut guard.state, &req.id);
        guard.save();
        Ok(guard.snapshot())
    };
    run().map(|v| Json(v).into_response()).unwrap_or_else(fail)
}

#[cfg(test)]
#[path = "../tests/api_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "../tests/progression_api_tests.rs"]
mod progression_api_tests;
