//! shared/project-tools (F88): JS modules of one project. A module that ran is on; the dashboard that is on is shown on
//! the bridge display, run again while somebody looks. Runs are outside the store lock.

#[path = "model.rs"]
mod model;
#[path = "module.rs"]
mod module;
#[cfg(test)]
#[path = "../tests/tests.rs"]
mod tests;

use app_core::{
    access::{Access, Principal},
    clock::now_ms,
    slug::Slug,
};
use app_platform::{
    errors::ApiErr,
    storage::{SliceStore, Store, StoreError},
};
use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post},
};
use model::{Report, Tool, ToolKind, ToolsStore, Version};
use serde_json::{Value, json};
use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

const SLICE_ID: &str = "shared/project-tools";
const STORE_PATH: &str = "state/project-tools.json";
/// A look finds a result this old good enough.
const FRESH_MS: u64 = 10_000;
/// A result this old is said to be old, also when no run failed: during a pause none is made.
const OLD_MS: u64 = 60_000;
/// A look waits this long for a run, then takes what there is.
const LOOK_WAITS: Duration = Duration::from_secs(2);
const TOOL_ID: Slug<'static> = Slug {
    prefix: "",
    max: 28,
    fallback: "tool",
};
/// The one lock of the production store, and the one run of the display at a time.
static PROCESS_STORE_LOCK: LazyLock<Arc<Mutex<()>>> = LazyLock::new(Default::default);
static PROCESS_RUN_LOCK: LazyLock<Arc<tokio::sync::Mutex<()>>> = LazyLock::new(Default::default);

type RunnerFn = Arc<
    dyn Fn(String, Value) -> Pin<Box<dyn Future<Output = Result<Value, String>> + Send>>
        + Send
        + Sync,
>;

#[derive(Clone)]
struct Deps {
    store: Arc<dyn Fn() -> Result<SliceStore, StoreError> + Send + Sync>,
    /// Serialises the read-modify-write of this store.
    lock: Arc<Mutex<()>>,
    running: Arc<tokio::sync::Mutex<()>>,
    clock: Arc<dyn Fn() -> u64 + Send + Sync>,
    paused: Arc<dyn Fn() -> bool + Send + Sync>,
    runner: RunnerFn,
    /// What a module is given of the project.
    project: Arc<dyn Fn() -> Value + Send + Sync>,
}

impl Deps {
    fn production() -> Self {
        Self {
            store: Arc::new(|| Store::configured().for_slice(SLICE_ID)),
            lock: PROCESS_STORE_LOCK.clone(),
            running: PROCESS_RUN_LOCK.clone(),
            clock: Arc::new(now_ms),
            paused: Arc::new(app_core::pause::is_paused),
            runner: Arc::new(|source, input| {
                Box::pin(async move {
                    app_platform::work::module_runner::execute(&source, &input).await
                })
            }),
            project: Arc::new(board),
        }
    }

    fn locked(&self) -> MutexGuard<'_, ()> {
        self.lock.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn load(&self) -> Result<(SliceStore, ToolsStore), ApiErr> {
        let storage = (self.store)()?;
        let data = storage.read_json(STORE_PATH).map_err(StoreError::Io)?;
        Ok((storage, data.unwrap_or_default()))
    }

    /// One change of the store.
    fn change<T>(
        &self,
        change: impl FnOnce(&SliceStore, &mut ToolsStore) -> Result<T, ApiErr>,
    ) -> Result<T, ApiErr> {
        let _guard = self.locked();
        let (storage, mut data) = self.load()?;
        let done = change(&storage, &mut data)?;
        storage.write_json(STORE_PATH, &data)?;
        Ok(done)
    }

    fn source(&self, id: &str, number: u32) -> Result<String, ApiErr> {
        let _guard = self.locked();
        let (storage, mut data) = self.load()?;
        let tool = data.tool(id).ok_or_else(|| missing("Tool not found"))?;
        let version = tool.versions.iter().find(|v| v.version == number);
        let version = version.ok_or_else(|| missing("Version not found"))?;
        module::load_source(&storage, &version.source_file)
            .map_err(StoreError::Io)?
            .ok_or_else(|| missing("The module source file is not found"))
    }

    async fn run(&self, source: String) -> Result<Report, String> {
        let output = (self.runner)(source, (self.project)()).await?;
        module::report_of(&output, (self.clock)())
    }
}

/// The board of the project, as its owner gives it.
fn board() -> Value {
    let ship = Principal {
        id: "project-tools".into(),
        name: "Project tools".into(),
        email: String::new(),
        owner: true,
    };
    let told = app_platform::operations::call(
        "shared/assignments",
        &ship,
        "read_board",
        json!({}),
        super::resources(),
    );
    let board = told
        .ok()
        .and_then(|t| serde_json::from_str(t["done"].as_str()?).ok());
    module::input_of(&board.unwrap_or_default())
}

fn error(status: StatusCode, code: &'static str, message: impl Into<String>) -> ApiErr {
    ApiErr {
        status,
        code,
        message: message.into(),
    }
}

fn missing(what: &'static str) -> ApiErr {
    error(StatusCode::NOT_FOUND, "not_found", what)
}

fn invalid(why: &'static str) -> ApiErr {
    error(StatusCode::UNPROCESSABLE_ENTITY, "invalid_input", why)
}

/// Runs version `number` and, if it ran, turns it on. The one that was on stays otherwise.
async fn turn_on(
    deps: &Deps,
    id: &str,
    number: u32,
    kind: Option<ToolKind>,
) -> Result<Report, ApiErr> {
    if (deps.paused)() {
        return Err(error(
            StatusCode::SERVICE_UNAVAILABLE,
            "paused",
            "Work is paused",
        ));
    }
    let report = deps.run(deps.source(id, number)?).await;
    let report =
        report.map_err(|why| error(StatusCode::UNPROCESSABLE_ENTITY, "module_run_failed", why))?;
    deps.change(|_, data| {
        let tool = data.tool(id).ok_or_else(|| missing("Tool not found"))?;
        let version = tool.versions.iter_mut().find(|v| v.version == number);
        version
            .ok_or_else(|| missing("Version not found"))?
            .activated_at = Some(report.checked_at);
        tool.active_version = Some(number);
        tool.kind = kind.unwrap_or(tool.kind);
        tool.ran_at = Some(report.checked_at);
        tool.last_good_result = Some(report.clone());
        tool.last_run_error = None;
        Ok(report)
    })
}

fn turn_off(deps: &Deps, id: &str) -> Result<(), ApiErr> {
    deps.change(|_, data| {
        data.tool(id)
            .ok_or_else(|| missing("Tool not found"))?
            .active_version = None;
        Ok(())
    })
}

/// Keeps `source` as the next version of the module `name`, a new one when there is none.
fn keep(
    deps: &Deps,
    actor: &str,
    name: &str,
    kind: Option<ToolKind>,
    source: &str,
) -> Result<(String, u32), ApiErr> {
    module::check_source(source).map_err(invalid)?;
    let now = (deps.clock)();
    deps.change(|storage, data| {
        let id = match data.named(name) {
            Some(known) => known.id.clone(),
            None => {
                let id = TOOL_ID.free_id(name, |id| data.tools.iter().any(|t| t.id == id));
                data.tools.push(Tool {
                    id: id.clone(),
                    name: name.to_owned(),
                    kind: kind.unwrap_or_default(),
                    active_version: None,
                    versions: Vec::new(),
                    last_good_result: None,
                    last_run_error: None,
                    ran_at: None,
                    rest: Default::default(),
                });
                id
            }
        };
        let tool = data.tool(&id).ok_or_else(|| missing("Tool not found"))?;
        let number = tool.versions.iter().map(|v| v.version).max().unwrap_or(0) + 1;
        let source_file = module::source_path(&id, number);
        module::save_source(storage, &source_file, source)?;
        tool.versions.push(Version {
            version: number,
            created_at: now,
            created_by: actor.to_owned(),
            source_file,
            activated_at: None,
            rest: Default::default(),
        });
        Ok((id, number))
    })
}

const NAME: &str = "Give the module a name (up to 80 characters)";

fn fits(name: &str) -> bool {
    !name.is_empty() && name.chars().count() <= 80 && !name.chars().any(char::is_control)
}

fn rename(deps: &Deps, name: &str, to: &str) -> Result<Value, ApiErr> {
    if !fits(to) {
        return Err(invalid(NAME));
    }
    deps.change(|_, data| {
        let id = data.named(name).map(|t| t.id.clone());
        let id = id.ok_or_else(|| missing("Tool not found"))?;
        if data.named(to).is_some_and(|other| other.id != id) {
            return Err(invalid("A module of this name is there"));
        }
        let tool = data.tool(&id).ok_or_else(|| missing("Tool not found"))?;
        to.clone_into(&mut tool.name);
        Ok(json!({ "done": format!("{name} is now {to}") }))
    })
}

/// The first officer's `set_module`: new code, an earlier version again, or off.
pub(super) fn set(actor: &str, input: Value) -> Result<Value, ApiErr> {
    let deps = Deps::production();
    app_platform::aicore::wait(set_with(&deps, actor, input)).unwrap_or_else(|| {
        Err(error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "failed",
            "The module was not run",
        ))
    })
}

async fn set_with(deps: &Deps, actor: &str, input: Value) -> Result<Value, ApiErr> {
    let name = input["name"].as_str().unwrap_or_default().trim();
    if !fits(name) {
        return Err(invalid(NAME));
    }
    if let Some(to) = input["rename"].as_str() {
        return rename(deps, name, to.trim());
    }
    let kind = serde_json::from_value::<Option<ToolKind>>(input["kind"].clone())
        .map_err(|_| invalid("Unknown kind of module"))?;
    let known = {
        let _guard = deps.locked();
        let (_, data) = deps.load()?;
        let names = || {
            data.tools
                .iter()
                .map(|t| t.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };
        data.named(name)
            .map(|t| (t.id.clone(), t.active_version))
            .ok_or_else(names)
    };
    let was_on = known.as_ref().ok().and_then(|(_, on)| *on);
    let (id, number) = match (input["source"].as_str(), input["version"].as_u64(), known) {
        (Some(source), _, _) => keep(deps, actor, name, kind, source)?,
        (None, Some(number), Ok((id, _))) => (id, u32::try_from(number).unwrap_or(u32::MAX)),
        (None, Some(_), Err(names)) => {
            let why = format!("There is no module of this name. There are: {names}");
            return Err(error(StatusCode::NOT_FOUND, "not_found", why));
        }
        (None, None, _) => return Err(invalid("Give source or version")),
    };
    if number == 0 {
        turn_off(deps, &id)?;
        return Ok(json!({ "done": format!("{name} is off") }));
    }
    match turn_on(deps, &id, number, kind).await {
        Ok(report) => Ok(json!({
            "done": format!("{name} v{number} is on"),
            "summary": report.summary,
            "rows": report.rows,
        })),
        Err(mut failed) => {
            let on =
                was_on.map_or_else(|| "nothing is on".to_owned(), |v| format!("v{v} stays on"));
            failed.message = format!("v{number}: {}; {on}", failed.message);
            Err(failed)
        }
    }
}

/// Runs the module of the display again when its result is not fresh. One run at a time: a look during it takes what
/// there is.
async fn refresh(deps: Deps) {
    let Ok(_running) = deps.running.try_lock() else {
        return;
    };
    if (deps.paused)() {
        return;
    }
    let stale = {
        let _guard = deps.locked();
        let Ok((_, data)) = deps.load() else {
            return;
        };
        let fresh = |t: &&Tool| {
            t.ran_at
                .is_some_and(|at| (deps.clock)().saturating_sub(at) < FRESH_MS)
        };
        let shown = data.shown().filter(|t| !fresh(t));
        shown.and_then(|t| Some((t.id.clone(), t.active_version?)))
    };
    let Some((id, number)) = stale else {
        return;
    };
    let outcome = match deps.source(&id, number) {
        Ok(source) => deps.run(source).await,
        Err(why) => Err(why.message),
    };
    let now = (deps.clock)();
    // Turned off or changed meanwhile: this run says nothing about what is on now.
    let _ = deps.change(|_, data| {
        if let Some(tool) = data.tool(&id).filter(|t| t.active_version == Some(number)) {
            tool.ran_at = Some(now);
            match outcome {
                Ok(report) => (tool.last_good_result, tool.last_run_error) = (Some(report), None),
                Err(why) => tool.last_run_error = Some(why),
            }
        }
        Ok(())
    });
}

pub(super) fn router() -> Router {
    routes(Deps::production())
}

fn routes(deps: Deps) -> Router {
    Router::new()
        .route("/", get(get_state))
        .route("/display", get(get_display))
        .route("/{id}/versions/{version}/source", get(get_source))
        .route("/{id}/versions/{version}/on", post(post_on))
        .route("/{id}/off", post(post_off))
        .with_state(deps)
}

fn signed_in(access: Option<Extension<Access>>) -> Result<Access, ApiErr> {
    let access = access.map(|Extension(a)| a).filter(|a| a.user.is_some());
    access.ok_or_else(|| {
        error(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Only a signed-in member has access",
        )
    })
}

fn local_member(access: Option<Extension<Access>>) -> Result<(), ApiErr> {
    let access = signed_in(access)?;
    if access.outsider() {
        return Err(error(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Only a signed-in local member has access",
        ));
    }
    Ok(())
}

fn captain(access: Option<Extension<Access>>) -> Result<(), ApiErr> {
    let refused = |_| {
        error(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Only the captain can manage the project tools",
        )
    };
    app_platform::access::captain(access)
        .map(|_| ())
        .map_err(refused)
}

async fn get_state(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
) -> Result<Json<Value>, ApiErr> {
    local_member(access)?;
    let _guard = deps.locked();
    let (_, data) = deps.load()?;
    Ok(Json(
        json!({ "paused": (deps.paused)(), "tools": data.tools }),
    ))
}

/// What the bridge display shows, for every member of the ship.
async fn get_display(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
) -> Result<Json<Value>, ApiErr> {
    signed_in(access)?;
    let run = tokio::spawn(refresh(deps.clone()));
    let _ = tokio::time::timeout(LOOK_WAITS, run).await;
    let _guard = deps.locked();
    let (_, data) = deps.load()?;
    let display = data.shown().and_then(|tool| {
        let result = tool.last_good_result.as_ref()?;
        let old = (deps.clock)().saturating_sub(result.checked_at) > OLD_MS;
        Some(json!({
            "name": tool.name,
            "summary": result.summary,
            "rows": result.rows,
            "checkedAt": result.checked_at,
            "stale": old || tool.last_run_error.is_some(),
        }))
    });
    Ok(Json(json!({ "display": display })))
}

async fn get_source(
    State(deps): State<Deps>,
    Path((id, version)): Path<(String, u32)>,
    access: Option<Extension<Access>>,
) -> Result<Json<Value>, ApiErr> {
    local_member(access)?;
    Ok(Json(json!({ "source": deps.source(&id, version)? })))
}

async fn post_on(
    State(deps): State<Deps>,
    Path((id, version)): Path<(String, u32)>,
    access: Option<Extension<Access>>,
) -> Result<Json<Value>, ApiErr> {
    captain(access)?;
    turn_on(&deps, &id, version, None).await?;
    Ok(Json(json!({})))
}

async fn post_off(
    State(deps): State<Deps>,
    Path(id): Path<String>,
    access: Option<Extension<Access>>,
) -> Result<Json<Value>, ApiErr> {
    captain(access)?;
    turn_off(&deps, &id)?;
    Ok(Json(json!({})))
}
