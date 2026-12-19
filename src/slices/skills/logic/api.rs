//! Срез workspace/skills (F06): каталог блоков игры, сборка навыков из
//! сигнала/условия/действия/ограничений, проекция промпта и детерминированная проверка.

#[path = "model.rs"]
pub(super) mod model;

use std::{
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

use app_core::access::Access;
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{HeaderValue, StatusCode, header},
    middleware,
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use serde::Deserialize;
use serde_json::{Value, json};

use app_platform::storage::{SliceStore, Store, StoreError};
use model::{
    EvalInput, GAME_ID, Lang, MAX_SKILLS, ModelError, SkillDraft, SkillsStore, catalog,
    compile_prompt, evaluate_skill, make_skill_id, templates, validate_draft,
};

const SLICE_ID: &str = "workspace/skills";
const STORE_PATH: &str = "state/skills.json";
const MAX_BODY: usize = 64 * 1024;
static STORE_LOCK: Mutex<()> = Mutex::new(());

type StoreSource = Arc<dyn Fn() -> SliceStore + Send + Sync>;
type ClockSource = Arc<dyn Fn() -> u64 + Send + Sync>;
type PauseSource = Arc<dyn Fn() -> bool + Send + Sync>;

#[derive(Clone)]
struct Deps {
    store: StoreSource,
    clock: ClockSource,
    paused: PauseSource,
}

impl Deps {
    fn production() -> Self {
        Self {
            store: Arc::new(|| {
                Store::configured()
                    .for_slice(SLICE_ID)
                    .unwrap_or_else(|e| panic!("{e}"))
            }),
            clock: Arc::new(now_ms),
            paused: Arc::new(app_core::pause::is_paused),
        }
    }
}

type Failure = (StatusCode, String);

pub(super) fn router() -> Router {
    routes(Deps::production())
}

fn routes(deps: Deps) -> Router {
    Router::new()
        .route("/", get(get_state))
        .route("/prompt", get(get_prompt))
        .route(
            "/skills",
            post(create_skill).layer(DefaultBodyLimit::max(MAX_BODY)),
        )
        .route(
            "/skills/{id}",
            put(update_skill)
                .delete(delete_skill)
                .layer(DefaultBodyLimit::max(MAX_BODY)),
        )
        .route(
            "/evaluate",
            post(run_evaluate).layer(DefaultBodyLimit::max(MAX_BODY)),
        )
        .layer(middleware::map_response(no_store))
        .with_state(deps)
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

/// The one answer of every slice to a change requested during a company pause.
fn paused_response() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({ "error": "Работа на паузе", "code": "paused" })),
    )
        .into_response()
}

fn fail((status, message): Failure) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

fn map_store_error(err: StoreError) -> Failure {
    match err {
        StoreError::Quota => (
            StatusCode::INSUFFICIENT_STORAGE,
            "Недостаточно места в хранилище проекта".into(),
        ),
        StoreError::OwnershipDenied(_) | StoreError::Io(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Не удалось сохранить навыки".into(),
        ),
    }
}

fn map_model_error(err: ModelError) -> Failure {
    let status = match &err {
        ModelError::ForeignGame { .. }
        | ModelError::UnknownBlock { .. }
        | ModelError::WrongBlockKind { .. }
        | ModelError::Validation(_) => StatusCode::BAD_REQUEST,
        ModelError::NotFound(_) => StatusCode::NOT_FOUND,
        ModelError::LimitReached(_) => StatusCode::CONFLICT,
    };
    (status, err.message())
}

fn require_user(access: Option<Extension<Access>>) -> Result<app_core::access::Principal, Failure> {
    let Some(Extension(access)) = access else {
        return Err((StatusCode::UNAUTHORIZED, "Войдите в проект".into()));
    };
    let Some(user) = access.user else {
        return Err((StatusCode::UNAUTHORIZED, "Войдите в проект".into()));
    };
    Ok(user)
}

fn require_owner(
    access: Option<Extension<Access>>,
) -> Result<app_core::access::Principal, Failure> {
    let user = require_user(access)?;
    if !user.owner {
        return Err((
            StatusCode::FORBIDDEN,
            "Изменять блоки навыков может только капитан (владелец)".into(),
        ));
    }
    Ok(user)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn load_store(store: &SliceStore) -> Result<SkillsStore, Failure> {
    match store.read_json::<SkillsStore>(STORE_PATH) {
        Ok(Some(value)) => Ok(value),
        Ok(None) => Ok(SkillsStore::default()),
        Err(err) => Err(map_store_error(StoreError::Io(err))),
    }
}

pub(super) fn load_for_compile(store: &Store) -> Result<SkillsStore, &'static str> {
    let _guard = STORE_LOCK
        .lock()
        .map_err(|_| "skills store lock unavailable")?;
    match store.read_json::<SkillsStore>(STORE_PATH) {
        Ok(Some(value)) => Ok(value),
        Ok(None) => Ok(SkillsStore::default()),
        Err(_) => Err("skills store is unreadable"),
    }
}

fn save_store(store: &SliceStore, data: &SkillsStore) -> Result<(), Failure> {
    store.write_json(STORE_PATH, data).map_err(map_store_error)
}

fn check_revision(expected: Option<u64>, actual: u64) -> Result<(), Failure> {
    if let Some(exp) = expected
        && exp != actual
    {
        return Err((
            StatusCode::CONFLICT,
            format!(
                "Навыки были изменены в другом окне (ожидалась ревизия {exp}, текущая {actual}). Обновите данные."
            ),
        ));
    }
    Ok(())
}

fn state_payload(saved: &SkillsStore, paused: bool) -> Value {
    json!({
        "revision": saved.revision,
        "gameId": GAME_ID,
        "paused": paused,
        "catalog": catalog(),
        "templates": templates(),
        "skills": saved.skills,
    })
}

async fn get_state(State(deps): State<Deps>, access: Option<Extension<Access>>) -> Response {
    if let Err(err) = require_user(access) {
        return fail(err);
    }
    let paused = (deps.paused)();
    let res = tokio::task::spawn_blocking(move || -> Result<Value, Failure> {
        let _guard = STORE_LOCK.lock().map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Хранилище навыков недоступно".into(),
            )
        })?;
        let store = (deps.store)();
        let saved = load_store(&store)?;
        Ok(state_payload(&saved, paused))
    })
    .await;

    match res {
        Ok(Ok(value)) => Json(value).into_response(),
        Ok(Err(err)) => fail(err),
        Err(_) => fail((
            StatusCode::INTERNAL_SERVER_ERROR,
            "Не удалось загрузить навыки".into(),
        )),
    }
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PromptQuery {
    agent_id: Option<String>,
    lang: Option<String>,
}

async fn get_prompt(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    Query(query): Query<PromptQuery>,
) -> Response {
    if let Err(err) = require_user(access) {
        return fail(err);
    }
    let agent_id = query
        .agent_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("")
        .to_string();
    let lang = Lang::parse(query.lang.as_deref());

    let res = tokio::task::spawn_blocking(move || -> Result<Value, Failure> {
        let _guard = STORE_LOCK.lock().map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Хранилище навыков недоступно".into(),
            )
        })?;
        let store = (deps.store)();
        let saved = load_store(&store)?;
        let projection = compile_prompt(&saved.skills, &agent_id, lang);
        serde_json::to_value(projection).map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Не удалось собрать проекцию запроса".into(),
            )
        })
    })
    .await;

    match res {
        Ok(Ok(value)) => Json(value).into_response(),
        Ok(Err(err)) => fail(err),
        Err(_) => fail((
            StatusCode::INTERNAL_SERVER_ERROR,
            "Не удалось собрать проекцию запроса".into(),
        )),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SaveSkillRequest {
    #[serde(default)]
    expected_revision: Option<u64>,
    skill: SkillDraft,
}

async fn create_skill(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    Json(req): Json<SaveSkillRequest>,
) -> Response {
    let user = match require_owner(access) {
        Ok(u) => u,
        Err(err) => return fail(err),
    };
    if (deps.paused)() {
        return paused_response();
    }

    let res = tokio::task::spawn_blocking(move || -> Result<Value, Failure> {
        let _guard = STORE_LOCK.lock().map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Хранилище навыков недоступно".into(),
            )
        })?;
        let store = (deps.store)();
        let mut saved = load_store(&store)?;
        check_revision(req.expected_revision, saved.revision)?;
        if saved.skills.len() >= MAX_SKILLS {
            return Err(map_model_error(ModelError::LimitReached(format!(
                "Достигнут предел количества навыков ({MAX_SKILLS})."
            ))));
        }
        let id = make_skill_id(&req.skill.name, &saved.skills);
        let now = (deps.clock)();
        let created =
            validate_draft(&req.skill, id, false, now, &user.id).map_err(map_model_error)?;
        saved.skills.push(created.clone());
        saved.revision = saved.revision.saturating_add(1);
        save_store(&store, &saved)?;
        Ok(json!({
            "revision": saved.revision,
            "skill": created,
            "skills": saved.skills,
        }))
    })
    .await;

    match res {
        Ok(Ok(value)) => (StatusCode::CREATED, Json(value)).into_response(),
        Ok(Err(err)) => fail(err),
        Err(_) => fail((
            StatusCode::INTERNAL_SERVER_ERROR,
            "Не удалось создать навык".into(),
        )),
    }
}

async fn update_skill(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    Path(id): Path<String>,
    Json(req): Json<SaveSkillRequest>,
) -> Response {
    let user = match require_owner(access) {
        Ok(u) => u,
        Err(err) => return fail(err),
    };
    if (deps.paused)() {
        return paused_response();
    }

    let res = tokio::task::spawn_blocking(move || -> Result<Value, Failure> {
        let _guard = STORE_LOCK.lock().map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Хранилище навыков недоступно".into(),
            )
        })?;
        let store = (deps.store)();
        let mut saved = load_store(&store)?;
        check_revision(req.expected_revision, saved.revision)?;
        let Some(pos) = saved.skills.iter().position(|s| s.id == id) else {
            return Err(map_model_error(ModelError::NotFound(format!(
                "Навык «{id}» не найден."
            ))));
        };
        let built_in = saved.skills[pos].built_in;
        let now = (deps.clock)();
        let updated =
            validate_draft(&req.skill, id, built_in, now, &user.id).map_err(map_model_error)?;
        saved.skills[pos] = updated.clone();
        saved.revision = saved.revision.saturating_add(1);
        save_store(&store, &saved)?;
        Ok(json!({
            "revision": saved.revision,
            "skill": updated,
            "skills": saved.skills,
        }))
    })
    .await;

    match res {
        Ok(Ok(value)) => Json(value).into_response(),
        Ok(Err(err)) => fail(err),
        Err(_) => fail((
            StatusCode::INTERNAL_SERVER_ERROR,
            "Не удалось обновить навык".into(),
        )),
    }
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeleteQuery {
    expected_revision: Option<u64>,
}

async fn delete_skill(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    Path(id): Path<String>,
    Query(query): Query<DeleteQuery>,
) -> Response {
    if let Err(err) = require_owner(access) {
        return fail(err);
    }
    if (deps.paused)() {
        return paused_response();
    }

    let res = tokio::task::spawn_blocking(move || -> Result<Value, Failure> {
        let _guard = STORE_LOCK.lock().map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Хранилище навыков недоступно".into(),
            )
        })?;
        let store = (deps.store)();
        let mut saved = load_store(&store)?;
        check_revision(query.expected_revision, saved.revision)?;
        let Some(pos) = saved.skills.iter().position(|s| s.id == id) else {
            return Err(map_model_error(ModelError::NotFound(format!(
                "Навык «{id}» не найден."
            ))));
        };
        if saved.skills[pos].built_in {
            return Err((
                StatusCode::BAD_REQUEST,
                "Базовый навык старпома нельзя удалить — его блоки можно отключить.".into(),
            ));
        }
        saved.skills.remove(pos);
        saved.revision = saved.revision.saturating_add(1);
        save_store(&store, &saved)?;
        Ok(json!({
            "revision": saved.revision,
            "skills": saved.skills,
        }))
    })
    .await;

    match res {
        Ok(Ok(value)) => Json(value).into_response(),
        Ok(Err(err)) => fail(err),
        Err(_) => fail((
            StatusCode::INTERNAL_SERVER_ERROR,
            "Не удалось удалить навык".into(),
        )),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EvaluateRequest {
    #[serde(default)]
    skill_id: Option<String>,
    #[serde(default)]
    draft: Option<SkillDraft>,
    input: EvalInput,
    #[serde(default)]
    lang: Option<String>,
}

async fn run_evaluate(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    Json(req): Json<EvaluateRequest>,
) -> Response {
    if let Err(err) = require_user(access) {
        return fail(err);
    }
    let lang = Lang::parse(req.lang.as_deref());

    let res = tokio::task::spawn_blocking(move || -> Result<Value, Failure> {
        let _guard = STORE_LOCK.lock().map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Хранилище навыков недоступно".into(),
            )
        })?;
        let skill = if let Some(draft) = req.draft {
            validate_draft(&draft, "draft".into(), false, 0, "preview").map_err(map_model_error)?
        } else if let Some(skill_id) = req.skill_id {
            let store = (deps.store)();
            let saved = load_store(&store)?;
            saved
                .skills
                .into_iter()
                .find(|s| s.id == skill_id)
                .ok_or_else(|| {
                    map_model_error(ModelError::NotFound(format!(
                        "Навык «{skill_id}» не найден."
                    )))
                })?
        } else {
            return Err((
                StatusCode::BAD_REQUEST,
                "Укажите skillId или черновик навыка для проверки.".into(),
            ));
        };

        let report = evaluate_skill(&skill, &req.input, lang).map_err(map_model_error)?;
        serde_json::to_value(report).map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Не удалось сформировать результат проверки".into(),
            )
        })
    })
    .await;

    match res {
        Ok(Ok(value)) => Json(value).into_response(),
        Ok(Err(err)) => fail(err),
        Err(_) => fail((
            StatusCode::INTERNAL_SERVER_ERROR,
            "Не удалось выполнить проверку навыка".into(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::access::Principal;
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicBool, AtomicU64, Ordering},
    };
    use tower::ServiceExt;

    static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "hornhoof-skills-{label}-{}-{seq}",
                std::process::id()
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn store(&self) -> SliceStore {
            Store::new(self.0.clone(), 16 * 1024 * 1024)
                .for_slice(SLICE_ID)
                .unwrap()
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn access(owner: bool, logged_in: bool) -> Access {
        Access {
            user: logged_in.then(|| Principal {
                id: if owner { "captain" } else { "crew-1" }.into(),
                name: "User".into(),
                email: "user@example.test".into(),
                owner,
            }),
            external: false,
            begin: Arc::new(|_| None),
            end: Arc::new(String::new),
        }
    }

    fn test_router(dir: &TempDir, paused: Arc<AtomicBool>) -> Router {
        let path = dir.0.clone();
        routes(Deps {
            store: Arc::new(move || {
                Store::new(path.clone(), 16 * 1024 * 1024)
                    .for_slice(SLICE_ID)
                    .unwrap()
            }),
            clock: Arc::new(|| 1_700_000_000_000),
            paused: Arc::new(move || paused.load(Ordering::Acquire)),
        })
    }

    async fn read_json(resp: Response) -> Value {
        let bytes = to_bytes(resp.into_body(), 1024 * 1024).await.unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    #[tokio::test]
    async fn full_crud_prompt_and_deterministic_eval_flow() {
        let dir = TempDir::new("crud");
        let paused = Arc::new(AtomicBool::new(false));
        let app = test_router(&dir, paused.clone());

        // 1. Initial GET returns catalog, templates, and empty skills list (no fictitious recipient)
        let mut req = Request::builder().uri("/").body(Body::empty()).unwrap();
        req.extensions_mut().insert(access(true, true));
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let initial = read_json(resp).await;
        assert_eq!(initial["gameId"], GAME_ID);
        assert!(initial["catalog"].as_array().unwrap().len() >= 15);
        assert!(initial["templates"].as_array().unwrap().len() >= 5);
        assert!(initial["skills"].as_array().unwrap().is_empty());

        // 2. Reject foreign-game block on POST
        let bad_body = json!({
            "expectedRevision": 0,
            "skill": {
                "gameId": "foreign-game",
                "name": "Foreign skill",
                "signal": { "blockId": "sig-task-blocked", "gameId": "foreign-game", "enabled": true },
                "condition": { "blockId": "cond-always", "enabled": true },
                "action": { "blockId": "act-escalate-blocker", "enabled": true },
                "constraints": [{ "blockId": "cst-captain-approval", "enabled": true }]
            }
        });
        let mut req = Request::builder()
            .method("POST")
            .uri("/skills")
            .header("content-type", "application/json")
            .body(Body::from(bad_body.to_string()))
            .unwrap();
        req.extensions_mut().insert(access(true, true));
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

        // 3. Create valid composable skill
        let create_body = json!({
            "expectedRevision": 0,
            "skill": {
                "name": "Blocker triage",
                "description": "Escalate repeated blockers",
                "agentId": "mira",
                "enabled": true,
                "signal": { "blockId": "sig-task-blocked", "enabled": true },
                "condition": { "blockId": "cond-blocked-count-gte", "enabled": true, "threshold": 2 },
                "action": { "blockId": "act-escalate-blocker", "enabled": true },
                "constraints": [
                    { "blockId": "cst-captain-approval", "enabled": true },
                    { "blockId": "cst-respect-pause", "enabled": true }
                ],
                "instructionBlocks": [
                    { "id": "blk-1", "title": "Blocker format", "text": "Always cite blocking task ID.", "enabled": true }
                ],
                "customInstruction": "Keep under 5 bullets."
            }
        });
        let mut req = Request::builder()
            .method("POST")
            .uri("/skills")
            .header("content-type", "application/json")
            .body(Body::from(create_body.to_string()))
            .unwrap();
        req.extensions_mut().insert(access(true, true));
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::CREATED);
        let created = read_json(resp).await;
        let skill_id = created["skill"]["id"].as_str().unwrap().to_string();
        assert_eq!(created["revision"], 1);

        // 4. Stale revision returns 409 Conflict
        let mut req = Request::builder()
            .method("POST")
            .uri("/skills")
            .header("content-type", "application/json")
            .body(Body::from(create_body.to_string()))
            .unwrap();
        req.extensions_mut().insert(access(true, true));
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::CONFLICT);

        // 5. Prompt includes block while enabled, excludes immediately after disabling
        let mut req = Request::builder()
            .uri("/prompt?agentId=mira&lang=en")
            .body(Body::empty())
            .unwrap();
        req.extensions_mut().insert(access(true, true));
        let p1 = read_json(app.clone().oneshot(req).await.unwrap()).await;
        assert!(
            p1["compiledText"]
                .as_str()
                .unwrap()
                .contains("Always cite blocking task ID.")
        );

        let disable_body = json!({
            "expectedRevision": 1,
            "skill": {
                "name": "Blocker triage",
                "description": "Escalate repeated blockers",
                "agentId": "mira",
                "enabled": true,
                "signal": { "blockId": "sig-task-blocked", "enabled": true },
                "condition": { "blockId": "cond-blocked-count-gte", "enabled": true, "threshold": 2 },
                "action": { "blockId": "act-escalate-blocker", "enabled": true },
                "constraints": [
                    { "blockId": "cst-captain-approval", "enabled": true },
                    { "blockId": "cst-respect-pause", "enabled": true }
                ],
                "instructionBlocks": [
                    { "id": "blk-1", "title": "Blocker format", "text": "Always cite blocking task ID.", "enabled": false }
                ],
                "customInstruction": "Keep under 5 bullets."
            }
        });
        let mut req = Request::builder()
            .method("PUT")
            .uri(format!("/skills/{skill_id}"))
            .header("content-type", "application/json")
            .body(Body::from(disable_body.to_string()))
            .unwrap();
        req.extensions_mut().insert(access(true, true));
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);

        let mut req = Request::builder()
            .uri("/prompt?agentId=mira&lang=en")
            .body(Body::empty())
            .unwrap();
        req.extensions_mut().insert(access(true, true));
        let p2 = read_json(app.clone().oneshot(req).await.unwrap()).await;
        assert!(
            !p2["compiledText"]
                .as_str()
                .unwrap()
                .contains("Always cite blocking task ID.")
        );

        // 6. Deterministic evaluation returns identical output twice
        let eval_body = json!({
            "skillId": skill_id,
            "lang": "en",
            "input": {
                "signalId": "sig-task-blocked",
                "severity": 4,
                "blockedCount": 3,
                "paused": false,
                "hasEvidence": true,
                "requestedItems": 1,
                "contextNote": "Relay check"
            }
        });
        let mut req1 = Request::builder()
            .method("POST")
            .uri("/evaluate")
            .header("content-type", "application/json")
            .body(Body::from(eval_body.to_string()))
            .unwrap();
        req1.extensions_mut().insert(access(true, true));
        let e1 = read_json(app.clone().oneshot(req1).await.unwrap()).await;

        let mut req2 = Request::builder()
            .method("POST")
            .uri("/evaluate")
            .header("content-type", "application/json")
            .body(Body::from(eval_body.to_string()))
            .unwrap();
        req2.extensions_mut().insert(access(true, true));
        let e2 = read_json(app.clone().oneshot(req2).await.unwrap()).await;
        assert_eq!(e1, e2);
        assert_eq!(e1["status"], "proposed");
        assert_eq!(e1["requiresCaptainApproval"], true);

        // 7. Pause blocks mutations
        paused.store(true, Ordering::Release);
        let mut req = Request::builder()
            .method("DELETE")
            .uri(format!("/skills/{skill_id}?expectedRevision=2"))
            .body(Body::empty())
            .unwrap();
        req.extensions_mut().insert(access(true, true));
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = read_json(resp).await;
        assert_eq!(body["code"], "paused");
        let mut req = Request::builder()
            .method("POST")
            .uri("/skills")
            .header("content-type", "application/json")
            .body(Body::from(create_body.to_string()))
            .unwrap();
        req.extensions_mut().insert(access(true, true));
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);

        // 8. Non-owner cannot mutate, but can read
        paused.store(false, Ordering::Release);
        let mut req = Request::builder()
            .method("DELETE")
            .uri(format!("/skills/{skill_id}?expectedRevision=2"))
            .body(Body::empty())
            .unwrap();
        req.extensions_mut().insert(access(false, true));
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);

        // 9. Owner deletes custom skill
        let mut req = Request::builder()
            .method("DELETE")
            .uri(format!("/skills/{skill_id}?expectedRevision=2"))
            .body(Body::empty())
            .unwrap();
        req.extensions_mut().insert(access(true, true));
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);

        // 10. Reload from fresh Store sees persisted state
        let reloaded = load_store(&dir.store()).unwrap();
        assert_eq!(reloaded.revision, 3);
        assert!(reloaded.skills.is_empty());
    }
}
