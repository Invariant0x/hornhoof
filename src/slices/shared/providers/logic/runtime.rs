//! Native Rust OpenCode runtime orchestrating endpoint validation, encrypted
//! private storage, loopback relay gateway, `opencode serve` sessions, and
//! read-only tmux terminal viewers. No Go sidecar, no NDJSON IPC, no unsafe Rust.
#[path = "runtime/endpoint.rs"]
pub(super) mod endpoint;
#[path = "runtime/filters.rs"]
pub(super) mod filters;
#[path = "runtime/fleet_chat.rs"]
pub(super) mod fleet_chat;
#[path = "runtime/gateway.rs"]
pub(super) mod gateway;
#[path = "runtime/opencode.rs"]
mod opencode;
#[path = "runtime/relay.rs"]
pub(super) mod relay;
#[path = "runtime/store.rs"]
mod store;
#[path = "runtime/terminal.rs"]
pub(super) mod terminal;
#[cfg(test)]
#[path = "../tests/runtime/tests.rs"]
pub(super) mod tests;

/// The slice's one way to the disk and the environment; the files below reach it as `super::resources`.
use super::super::{Dir, resources};
use super::profiles::Target;
use super::tags::Tags;
use app_core::{
    activity::{self, State},
    pause,
};
use axum::http::StatusCode;
use endpoint::{Endpoint, Kind, Protocol};
use filters::{Redactor, Secret, wipe};
use gateway::{Gateway, Upstream};
use opencode::Session;
use rand_core::{OsRng, RngCore};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::ErrorKind,
    path::PathBuf,
    sync::{Arc, LazyLock, Mutex as StdMutex},
    time::{Duration, Instant},
};
use store::{Checkpoints, Location, Roots, Store};
use tokio::{
    process::Child,
    sync::{Mutex, watch},
    time::timeout,
};

const DEFAULT_OPENCODE_BIN: &str = "/usr/local/bin/opencode";
/// The longest a check of a configured model takes.
pub(super) const PROBE_TIME: Duration = Duration::from_secs(300);
const IDLE_TTL: Duration = Duration::from_secs(5 * 60);

type Response = Result<Value, StatusCode>;

/// The kinds OpenCode runs (their chat, lane and terminal). Not `codex_api`: Codex runs its tasks.
pub(super) fn handles(kind: &str) -> bool {
    keeps(kind) && kind != "codex_api"
}

/// The kinds whose sealed endpoint the runtime keeps (configure, status, forget): those OpenCode runs and
/// `codex_api`, kept by the rules of `api`.
pub(super) fn keeps(kind: &str) -> bool {
    Kind::parse(kind).is_some()
}

fn hex(n: usize) -> String {
    let mut b = vec![0u8; n];
    OsRng.fill_bytes(&mut b);
    let out = hex_of(&b);
    wipe(&mut b);
    out
}

pub(super) use opencode::turn as opencode_turn;
pub(super) use store::hex as hex_of;

/// `HORNHOOF_OPENCODE_BIN` when it is set (and then only that), else the installed default: an absolute
/// executable regular file, or `FAILED_DEPENDENCY`.
pub(super) fn opencode_bin() -> Result<PathBuf, StatusCode> {
    let host = resources().env_path("HORNHOOF_OPENCODE_BIN").ok().flatten();
    if host.is_none() {
        let client = super::clients::Client::OpenCode;
        if let Some(bin) = super::clients::downloaded(client) {
            return Ok(bin);
        }
    }
    resources()
        .program(Some("HORNHOOF_OPENCODE_BIN"), &[DEFAULT_OPENCODE_BIN])
        .ok()
        .flatten()
        .filter(|bin| bin.is_absolute())
        .ok_or(StatusCode::FAILED_DEPENDENCY)
}

/// Resolves when the flag is set or its sender is gone.
pub(super) async fn fired(rx: &mut watch::Receiver<bool>) {
    loop {
        if *rx.borrow_and_update() || rx.changed().await.is_err() {
            return;
        }
    }
}

pub(super) fn reap_child_sync(child: &mut Child, wait: Duration) {
    let deadline = Instant::now() + wait;
    loop {
        match child.try_wait() {
            Ok(Some(_)) | Err(_) => return,
            Ok(None) if Instant::now() >= deadline => return,
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
}

struct Live {
    gateway: Option<Arc<Gateway>>,
    session: Option<Arc<Session>>,
    place: Option<super::capacity::Place>,
    /// The client's file this room was opened with.
    client: Option<PathBuf>,
}

struct Room {
    agent: String,
    kind: Kind,
    binding: Endpoint,
    /// The profile folder its tokens are counted to.
    spent: PathBuf,
    /// The profile its requests are made on.
    profile: String,
    archive: Checkpoints,
    life: watch::Sender<bool>,
    busy: Mutex<()>,
    live: Mutex<Live>,
    last: StdMutex<Instant>,
}

impl Room {
    fn new(
        agent: String,
        kind: Kind,
        binding: Endpoint,
        spent: PathBuf,
        profile: String,
        archive: Checkpoints,
    ) -> Self {
        let (life, _) = watch::channel(false);
        Self {
            agent,
            kind,
            binding,
            spent,
            profile,
            archive,
            life,
            busy: Mutex::new(()),
            live: Mutex::new(Live {
                gateway: None,
                session: None,
                place: None,
                client: None,
            }),
            last: StdMutex::new(Instant::now()),
        }
    }

    fn touch(&self) {
        *self.last.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now();
    }

    /// `None`: no server runs here, or it is starting or ending (a start is counted by `capacity::room`, and
    /// asks while it holds `live`). `Some(None)`: one does and is at work or watched; else how long it has
    /// stood idle.
    fn open_idle(&self) -> Option<Option<Duration>> {
        let live = self.live.try_lock().ok()?;
        let session = live.session.as_ref().filter(|s| !s.exited())?;
        let free = self.busy.try_lock().is_ok() && !terminal::watched(session.as_ref());
        let since = self.idle_since(&live).filter(|_| free);
        Some(since.map(|since| since.elapsed()))
    }

    /// Nothing went through it for [`IDLE_TTL`], and nobody looks at it.
    fn expired(&self, now: Instant) -> bool {
        let (Ok(_idle), Ok(live)) = (self.busy.try_lock(), self.live.try_lock()) else {
            return false;
        };
        let watched = |s: &Arc<Session>| terminal::watched(s.as_ref());
        self.idle_since(&live)
            .is_some_and(|since| now.saturating_duration_since(since) >= IDLE_TTL)
            && !live.session.as_ref().is_some_and(watched)
    }

    async fn ends_for(&self, why: &'static str) {
        let live = self.live.lock().await;
        self.keep(&live).await;
        if let Some(place) = &live.place {
            place.ends_for(why);
        }
    }

    /// What was typed into the terminal is in no letter: the next session goes on from it.
    async fn keep(&self, live: &Live) {
        let Some(session) = live.session.as_ref().filter(|s| !s.exited()) else {
            return;
        };
        if *self.life.borrow() || self.idle_since(live).is_none() {
            return;
        }
        // A server that hangs holds neither the clearing of the others nor the ship's stop.
        match timeout(super::places::OPENCODE_RUN, session.export()).await {
            Ok(Ok(mut snapshot)) => {
                if let Err(why) = self.archive.write(&snapshot) {
                    lost("checkpoint", why);
                }
                wipe(&mut snapshot);
            }
            Ok(Err(why)) => {
                lost("export", why);
            }
            Err(late) => {
                lost("export", late);
            }
        }
    }

    /// Since the last letter or the last request of a turn typed into the terminal; `None`: one is being
    /// answered.
    fn idle_since(&self, live: &Live) -> Option<Instant> {
        let last = *self.last.lock().unwrap_or_else(|e| e.into_inner());
        let Some(gateway) = &live.gateway else {
            return Some(last);
        };
        Some(gateway.idle_since()?.max(last))
    }

    async fn alive(&self) -> bool {
        if *self.life.borrow() {
            return false;
        }
        let live = self.live.lock().await;
        live.session.as_ref().is_none_or(|s| !s.exited())
    }

    fn redactor(&self, gw: &Gateway, session: &Session) -> Redactor {
        let privs = session.private_strings();
        Redactor::new(&[
            self.binding.key.as_str(),
            gw.token(),
            privs[0],
            privs[1],
            privs[2],
        ])
    }

    async fn open(
        &self,
        rt: &Runtime,
        work: &Dir,
    ) -> Result<(Arc<Gateway>, Arc<Session>), StatusCode> {
        let mut live = self.live.lock().await;
        if *self.life.borrow() {
            return Err(StatusCode::CONFLICT);
        }
        if let (Some(gw), Some(session)) = (&live.gateway, &live.session)
            && !session.exited()
        {
            return Ok((gw.clone(), session.clone()));
        }
        Self::end(&mut live).await;
        if pause::is_paused() {
            return Err(StatusCode::CONFLICT);
        }
        let bin = opencode_bin()?;
        super::room_to_launch().await?;
        let Some(place) = super::capacity::room(super::capacity::OPENCODE_LINE, true).await else {
            return Err(super::capacity::FULL);
        };
        let upstream = rt
            .upstream(&self.binding, self.kind == Kind::LocalModel)
            .await?;
        let gw = Arc::new(
            Gateway::start_checked(
                upstream,
                self.binding.clone(),
                self.archive.id(),
                rt.current_of(&self.profile),
            )
            .await
            .map_err(|why| lost("gateway", why))?,
        );
        gw.count_for(&self.spent);
        let mut model = gw.model_for(&self.agent);
        model.limits = gw.limits().await;
        let mut life_rx = self.life.subscribe();
        let tag = rt.tags.line((self.profile.clone(), self.agent.clone()));
        let opened = tokio::select! {
            res = timeout(
                super::places::CLIENT_START,
                Session::open(
                    &bin,
                    model,
                    &self.archive,
                    work,
                    &tag,
                ),
            ) => res,
            _ = fired(&mut life_rx) => return Err(StatusCode::CONFLICT),
        };
        let session = match opened {
            Ok(Ok(session)) => Arc::new(session),
            Ok(Err(why)) => return Err(lost("open", why)),
            Err(late) => return Err(lost("open", late)),
        };
        if *self.life.borrow() {
            session.stop().await;
            return Err(StatusCode::CONFLICT);
        }
        // The native TUI is part of the lane: it is there before anybody looks.
        if let Err(why) = terminal::start(session.as_ref(), 120, 36).await {
            session.stop().await;
            return Err(lost("terminal", why));
        }
        live.gateway = Some(gw.clone());
        live.session = Some(session.clone());
        place.started(&self.agent);
        live.place = Some(place);
        live.client = Some(bin);
        Ok((gw, session))
    }

    async fn prompt(
        &self,
        rt: &Runtime,
        work: &Dir,
        // The new words and, for a session that has seen nothing, the whole conversation.
        (text, whole): (&str, Option<&str>),
        system: Option<&str>,
        schema: Option<Arc<Value>>,
        sent: &mut super::replay::Sent<'_>,
    ) -> Response {
        if pause::is_paused() {
            activity::report(&self.agent, State::Cancelled);
            return Err(StatusCode::CONFLICT);
        }
        let Ok(_busy) = self.busy.try_lock() else {
            // The letter was not given: busy, so it waits, as for a line with no room.
            return Err(super::capacity::FULL);
        };
        self.touch();
        activity::report(&self.agent, State::Working);
        let mut cancel_activity = ActivityCancelGuard {
            subject: self.agent.clone(),
            active: true,
        };
        let answer = self
            .turn(rt, work, (text, whole), system, schema, sent)
            .await;
        cancel_activity.active = false;
        match &answer {
            Ok(_) => activity::report(&self.agent, State::Finished),
            Err(status) => report_agent_error(&self.agent, *status),
        }
        answer
    }

    /// The turn of [`Self::prompt`], which holds the room for it and tells how it ended.
    async fn turn(
        &self,
        rt: &Runtime,
        work: &Dir,
        // The new words and, for a session that has seen nothing, the whole conversation.
        (text, whole): (&str, Option<&str>),
        system: Option<&str>,
        schema: Option<Arc<Value>>,
        sent: &mut super::replay::Sent<'_>,
    ) -> Response {
        let pause_gen = pause::epoch();
        self.leave_old_client().await;
        let (gw, session) = self.open(rt, work).await?;
        if pause::paused_since(pause_gen) || *self.life.borrow() {
            return Err(StatusCode::CONFLICT);
        }

        // A session opened with no checkpoint has seen nothing: it gets the whole conversation the caller
        // also sent, not only what the caller's marks say is new.
        let unprimed = session.take_unprimed();
        let text = whole.filter(|_| unprimed).unwrap_or(text);
        let msg_id = format!("msg_{}", hex(16));
        sent(Some(super::replay::Trace {
            session: msg_id.clone(),
            offset: 0,
            store: Some(session.store().to_owned()),
        }))
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let (turn_cancel, turn_rx) = watch::channel(false);
        let response_schema = (self.kind == Kind::LocalModel
            && self.binding.protocol == Protocol::OpenAi)
            .then_some(schema)
            .flatten();
        gw.begin(turn_rx, response_schema);
        let since = app_platform::processes::now();
        let mut guard = TurnGuard {
            cancel: turn_cancel.clone(),
            life: self.life.clone(),
            gateway: gw.clone(),
            session: session.clone(),
            since,
            active: true,
        };

        let mut life_rx = self.life.subscribe();
        let prompt_result = tokio::select! {
            res = session.prompt(&msg_id, text, system) => Some(res),
            _ = fired(&mut life_rx) => None,
            // The turn watches the pause itself: it must end whoever waits for its answer.
            _ = app_platform::work::wait_paused_since(pause_gen) => None,
        };
        // The client records a turn it aborts, which a kill does not; asked before the provider is cut.
        if prompt_result.is_none() && pause::paused_since(pause_gen) {
            session.abort().await;
        }
        guard.active = false;
        turn_cancel.send_replace(true);
        let status = gw.end();

        if prompt_result.is_none() || *self.life.borrow() || pause::paused_since(pause_gen) {
            // A server whose turn did not end properly is not used again: a cut first turn leaves it
            // failing every prompt after. Killed here, so that no tool it started goes on.
            self.life.send_replace(true);
            session.stop().await;
            session.end_started(since);
            return Err(StatusCode::CONFLICT);
        }

        // The limit reached in the middle of a turn: what the turn did is kept.
        if status == 429
            && let Ok(mut snapshot) = session.export().await
        {
            let _ = self.archive.write(&snapshot);
            wipe(&mut snapshot);
        }
        // No model was asked: the server itself failed the turn. A provider's refusal has its own status.
        if status == 0 {
            self.life.send_replace(true);
        }
        if !(200..300).contains(&status) {
            return Err(endpoint::provider_error(status));
        }
        let model = match prompt_result {
            Some(Ok(model)) => model,
            failed => {
                self.life.send_replace(true);
                let why = failed.and_then(Result::err).map(|why| why.to_string());
                return Err(lost("prompt", why.unwrap_or_default()));
            }
        };

        let export_res = tokio::select! {
            res = session.export() => Some(res),
            _ = fired(&mut life_rx) => None,
        };
        if let Some(Err(why)) = &export_res {
            lost("export", why);
        }
        let Some(Ok(mut snapshot)) = export_res else {
            if *self.life.borrow() || pause::paused_since(pause_gen) {
                return Err(StatusCode::CONFLICT);
            }
            return Err(StatusCode::BAD_GATEWAY);
        };
        if *self.life.borrow() || pause::paused_since(pause_gen) {
            wipe(&mut snapshot);
            return Err(StatusCode::CONFLICT);
        }
        let save_res = self.archive.write(&snapshot);
        let answer = super::opencode_trial::reply_of(&snapshot, Some(&msg_id));
        wipe(&mut snapshot);
        if save_res.is_err() {
            return Err(StatusCode::INTERNAL_SERVER_ERROR);
        }
        let answer = answer
            .filter(|said| !said.trim().is_empty())
            .ok_or_else(|| lost("reply", "none in the export"))?;
        let clean = self.redactor(&gw, &session).scrub(answer.trim());
        if !filters::reply_within_bounds(&clean) {
            return Err(StatusCode::PAYLOAD_TOO_LARGE);
        }
        self.touch();
        Ok(json!({ "reply": clean, "unprimed": unprimed, "model": model }))
    }

    async fn stop(&self) {
        self.life.send_replace(true);
        let _busy = self.busy.lock().await;
        Self::end(&mut *self.live.lock().await).await;
    }

    /// What runs in the room ends; the room stays.
    async fn end(live: &mut Live) {
        if let Some(gw) = live.gateway.take() {
            gw.stop();
        }
        if let Some(session) = live.session.take() {
            session.stop().await;
        }
        live.place = None;
    }

    /// F94: a newer client was taken since the room was opened. Asked by a turn, which holds `busy`: no
    /// other one runs on what ends here.
    async fn leave_old_client(&self) {
        let Ok(now) = opencode_bin() else {
            return;
        };
        let mut live = self.live.lock().await;
        if live.client.as_ref().is_some_and(|was| *was != now) {
            self.keep(&live).await;
            Self::end(&mut live).await;
        }
    }

    fn stop_sync_live(live: &mut Live) {
        if let Some(gw) = live.gateway.take() {
            gw.stop();
        }
        if let Some(session) = live.session.take() {
            session.stop_sync();
        }
        live.place = None;
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        self.life.send_replace(true);
        Self::stop_sync_live(self.live.get_mut());
    }
}

struct ActivityCancelGuard {
    subject: String,
    active: bool,
}

impl Drop for ActivityCancelGuard {
    fn drop(&mut self) {
        if self.active {
            activity::report(&self.subject, State::Cancelled);
        }
    }
}

struct TurnGuard {
    cancel: watch::Sender<bool>,
    life: watch::Sender<bool>,
    gateway: Arc<Gateway>,
    session: Arc<Session>,
    /// When the turn began: a drop of it ends what was started since.
    since: u64,
    active: bool,
}

impl Drop for TurnGuard {
    fn drop(&mut self) {
        if self.active {
            self.cancel.send_replace(true);
            let _ = self.gateway.end();
            self.life.send_replace(true);
            // Here and not in the task: by then a later turn may run its own server under the same mark.
            self.session.kill_serve();
            self.session.end_started(self.since);
            let session = self.session.clone();
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                handle.spawn(async move { session.stop().await });
            }
        }
    }
}

#[derive(Default)]
struct ProfileRooms {
    rooms: Mutex<HashMap<String, Arc<Room>>>,
}

impl ProfileRooms {
    async fn shutdown_all(rooms: &mut HashMap<String, Arc<Room>>) {
        let active: Vec<Arc<Room>> = rooms.drain().map(|(_, r)| r).collect();
        for room in &active {
            room.life.send_replace(true);
        }
        for room in active {
            room.stop().await;
        }
    }
}

// A room works on no task's copy.
impl super::capacity::Lines for ProfileRooms {
    fn look(&self, task: bool) -> super::capacity::Step<'_, (bool, Option<Duration>)> {
        Box::pin(async move {
            if task {
                return (false, None);
            }
            // Rooms held by someone else right now are taken as running and not idle.
            let Ok(rooms) = self.rooms.try_lock() else {
                return (true, None);
            };
            let (runs, idlest) =
                super::capacity::idlest(rooms.iter().map(|(id, room)| (room.open_idle(), id)));
            (runs, idlest.map(|(idle, _)| idle))
        })
    }

    fn end_idlest(&self, task: bool) -> super::capacity::Step<'_, bool> {
        Box::pin(async move {
            if task {
                return false;
            }
            let found = {
                let Ok(mut rooms) = self.rooms.try_lock() else {
                    return false;
                };
                let lines = rooms
                    .iter()
                    .map(|(id, room)| (room.open_idle(), id.clone()));
                let (_, idlest) = super::capacity::idlest(lines);
                idlest.and_then(|(_, id)| rooms.remove(&id))
            };
            let Some(room) = found else {
                return false;
            };
            room.ends_for("memory").await;
            room.stop().await;
            true
        })
    }
}

#[derive(Default)]
pub(super) struct Runtime {
    /// Rooms by profile ID: the ID the crew record names (`profileId`), so the crew reconcile
    /// (`forget_agent_outside`) and the terminal mirror (`pane`) find the same rooms.
    profiles: StdMutex<HashMap<String, Arc<ProfileRooms>>>,
    /// The folder holding `private` and `data` (see [`Roots::under`]) when the store is not the slice's own: a
    /// fleet machine's session ([`Runtime::over`]) or a test.
    custom_roots: Option<Dir>,
    /// How this runtime reads the addresses of its points; `None`: as the process does.
    host: Option<endpoint::HostMode>,
    /// What the rooms' servers start is marked with.
    tags: Tags<(String, String)>,
    #[cfg(test)]
    mock_upstream: Option<gateway::MockHandler>,
}

/// Where the store's granted folders are found (the slice's own; a test's under its base).
type RootsOf = Arc<dyn Fn() -> Option<Roots> + Send + Sync>;

/// The slice's granted folders of the store.
fn granted_roots() -> Option<Roots> {
    let granted = resources();
    Some(Roots {
        runtime: granted.dir("runtime").ok()?,
        private: granted.dir("private").ok()?,
        legacy: granted.dir("data").ok(),
    })
}

/// The endpoint sealed for (`t`, `agent`) now; `None`: not connected (no machine key: nothing is created
/// for it), or it cannot be read.
fn sealed(roots_of: &RootsOf, t: &Target, agent: &str) -> Option<Endpoint> {
    let roots = roots_of()?;
    if !roots.runtime.stat("machine.key").is_ok_and(|s| s.is_file()) {
        return None;
    }
    let store = Store::open(roots).ok()?;
    let loc = store.location(t, agent)?;
    store.read(&loc, false).ok()
}

/// The members whose access has just ended, for the calls that have no room or line to be stopped with.
static FORGOTTEN: LazyLock<tokio::sync::broadcast::Sender<String>> =
    LazyLock::new(|| tokio::sync::broadcast::channel(64).0);

/// Resolves when a call for `agent` is to be broken off: work was paused since `pause_gen`, or the member's
/// access ended. No clock ends one.
pub(super) async fn called_off(pause_gen: u64, agent: &str) {
    let mut forgotten = FORGOTTEN.subscribe();
    let excluded = async move {
        use tokio::sync::broadcast::error::RecvError;
        loop {
            match forgotten.recv().await {
                Ok(gone) if gone == agent => return,
                Ok(_) | Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => return std::future::pending().await,
            }
        }
    };
    tokio::select! {
        () = app_platform::work::wait_paused_since(pause_gen) => {}
        () = excluded => {}
    }
}

/// The provider of a profile as a client that asks it itself is told of it.
pub(super) struct Direct {
    pub(super) endpoint: Endpoint,
    pub(super) limits: gateway::Limits,
    /// The file the key is in; `None`: the provider takes none.
    pub(super) key: Option<PathBuf>,
}

struct OpCtx<'a> {
    store: &'a Store,
    work: &'a Dir,
    entry: &'a ProfileRooms,
    loc: &'a Location,
    target: &'a Target,
    agent: &'a str,
    op: &'a str,
    data: &'a Value,
}
fn report_agent_error(agent: &str, status: StatusCode) {
    let state = match status {
        StatusCode::UNAUTHORIZED => State::SignIn,
        StatusCode::TOO_MANY_REQUESTS => State::Limit,
        StatusCode::GATEWAY_TIMEOUT => State::Timeout,
        StatusCode::CONFLICT | super::capacity::FULL => State::Cancelled,
        _ => State::Failure,
    };
    activity::report(agent, state);
}

fn endpoint_from_request(kind: Kind, data: &Value) -> Result<Endpoint, StatusCode> {
    let protocol = match data.get("protocol").and_then(Value::as_str) {
        Some(raw) if !raw.is_empty() => Protocol::parse(raw).ok_or(StatusCode::BAD_REQUEST)?,
        None | Some("") => match kind {
            Kind::Api => Protocol::OpenAi,
            Kind::Glm => Protocol::Anthropic,
            Kind::CustomApi | Kind::LocalModel => return Err(StatusCode::BAD_REQUEST),
        },
        _ => return Err(StatusCode::BAD_REQUEST),
    };
    let mut ep = Endpoint {
        model: data["model"].as_str().unwrap_or_default().to_string(),
        protocol,
        base_url: data["baseUrl"].as_str().unwrap_or_default().to_string(),
        key: Secret::new(data["key"].as_str().unwrap_or_default().to_string()),
        revision: String::new(),
        served: String::new(),
    };
    endpoint::normalize(kind, &mut ep).map_err(|_| StatusCode::BAD_REQUEST)?;
    Ok(ep)
}

impl Runtime {
    #[cfg(test)]
    pub(super) fn with_test_mock(handler: gateway::MockHandler) -> Self {
        Self {
            mock_upstream: Some(handler),
            ..Self::default()
        }
    }

    #[cfg(test)]
    pub(super) fn with_test_roots(base: &Dir, mock_upstream: Option<gateway::MockHandler>) -> Self {
        // A session takes its line of the vault, and a test's own process has no catalog yet.
        super::super::ensure_catalog();
        Self {
            custom_roots: Some(base.try_clone().expect("test roots")),
            mock_upstream,
            ..Self::default()
        }
    }

    /// F69 P3: a runtime over one folder of its own (its store, its work folder and its sessions below `root`,
    /// see [`Roots::under`]), for a fleet machine's session. Its point is the machine's relay in this very
    /// process, so its addresses are read as a native host reads them, in a container too: 127.0.0.1 stays
    /// 127.0.0.1. The slice's own runtime ([`Runtime::default`]) is not changed.
    pub(super) fn over(root: &Dir) -> std::io::Result<Self> {
        Ok(Self {
            custom_roots: Some(root.try_clone()?),
            host: Some(endpoint::HostMode::Native),
            ..Self::default()
        })
    }

    /// In a test: this runtime with the given stand-in for its upstream.
    #[cfg(test)]
    pub(super) fn with_upstream(mut self, mock: Option<gateway::MockHandler>) -> Self {
        self.mock_upstream = mock;
        self
    }

    /// The [`gateway::Current`] of a room's gateway: the profile is still there (`forget_ship` empties the folders
    /// without ending rooms). A fleet machine's session ([`Runtime::over`]) has no profile here.
    fn current_of(&self, profile: &str) -> Option<gateway::Current> {
        if self.host.is_some() {
            return None;
        }
        let profile = profile.to_owned();
        Some(Arc::new(move || super::profiles::exists(&profile)))
    }

    /// How this runtime reads the addresses of its points.
    fn mode(&self) -> endpoint::HostMode {
        self.host.unwrap_or_else(endpoint::host_mode)
    }

    /// The store's granted folders: agent-runtime and provider in the private folder (in the data folder
    /// when there is none), and data/provider for the old installation's profiles.
    fn roots(&self) -> Result<Roots, StatusCode> {
        (self.roots_of()?)().ok_or(StatusCode::INTERNAL_SERVER_ERROR)
    }

    /// What an earlier server left of its OpenCode sessions: their terminals and their folders, which hold
    /// the conversation in plain text. No other server uses them (`claim_server`). And the folders agents work
    /// in that nothing has started in for 30 days.
    pub(super) fn sweep_left(&self) {
        const KEPT_FOR: Duration = Duration::from_secs(30 * 24 * 60 * 60);
        let Ok((_, work)) = self.open_store() else {
            return;
        };
        // What an agent made there and has not put in git is all there is of it: a folder stays until it is
        // long out of use ([`super::places::used`]).
        if let Ok(desks) = work.sub(super::places::LANES) {
            for desk in desks.list("").unwrap_or_default() {
                let started = desks
                    .sub(&desk.name)
                    .ok()
                    .and_then(|folder| folder.stat("").ok());
                let started = started.and_then(|folder| folder.modified);
                if started.is_some_and(|at| at.elapsed().is_ok_and(|age| age >= KEPT_FOR)) {
                    let _ = desks.remove_dir_all(&desk.name);
                }
            }
        }
        for entry in work.list("").unwrap_or_default() {
            if !entry.name.to_string_lossy().starts_with("oc-") {
                continue;
            }
            if let Ok(folder) = work.sub(&entry.name)
                && folder.stat("tmux.sock").is_ok()
            {
                terminal::kill_left(&folder);
            }
            let _ = work.remove_dir_all(&entry.name);
        }
    }

    /// The private folder where the lines' temporary folders stand, each `lane-*` ([`Runtime::sweep_left`]).
    #[cfg(not(test))]
    pub(super) fn work_dir(&self) -> std::io::Result<Dir> {
        let (_, work) = self
            .open_store()
            .map_err(|_| std::io::Error::other("no store"))?;
        Ok(work)
    }

    fn open_store(&self) -> Result<(Store, Dir), StatusCode> {
        let store = Store::open_with(self.roots()?, self.mode())
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let work = store
            .work_dir()
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        Ok((store, work))
    }

    async fn upstream(&self, ep: &Endpoint, local: bool) -> Result<Upstream, StatusCode> {
        #[cfg(test)]
        if let Some(ref handler) = self.mock_upstream {
            return Ok(Upstream::Mock(handler.clone()));
        }
        let client = endpoint::client_for(ep, local, self.mode())
            .await
            .map_err(|_| lost("upstream", "no client for the address"))?;
        Ok(Upstream::Http(client))
    }

    fn profile_entry(&self, name: &str) -> Arc<ProfileRooms> {
        let mut map = self.profiles.lock().unwrap_or_else(|e| e.into_inner());
        map.entry(name.to_string())
            .or_insert_with(|| {
                let rooms = Arc::new(ProfileRooms::default());
                let held = Arc::downgrade(&rooms);
                super::capacity::register(move || Some(held.upgrade()?));
                rooms
            })
            .clone()
    }

    pub(super) async fn call(
        &self,
        target: &Target,
        agent: &str,
        op: &str,
        data: Value,
    ) -> Response {
        let mut unmarked = |_: Option<super::replay::Trace>| Ok::<(), String>(());
        self.call_marked(target, agent, op, data, &mut unmarked)
            .await
    }

    /// [`Runtime::call`] of a turn that marks its message just before the client is asked (F72).
    pub(super) async fn call_marked(
        &self,
        target: &Target,
        agent: &str,
        op: &str,
        data: Value,
        sent: &mut super::replay::Sent<'_>,
    ) -> Response {
        if !keeps(&target.kind) || !data.is_object() || !target.home.is_absolute() {
            return Err(StatusCode::BAD_REQUEST);
        }
        // Codex seam: of a profile OpenCode does not run, only its endpoint is kept here.
        if !handles(&target.kind) && !matches!(op, "configure" | "status" | "forget" | "export") {
            return Err(StatusCode::BAD_REQUEST);
        }
        if op == "chat" && !data["prompt"].as_str().is_some_and(filters::prompt) {
            return Err(StatusCode::BAD_REQUEST);
        }
        if op == "chat"
            && ["whole", "system"].iter().any(|key| {
                data.get(key)
                    .is_some_and(|w| !w.as_str().is_some_and(filters::prompt))
            })
        {
            return Err(StatusCode::BAD_REQUEST);
        }
        let schema = if op == "chat" {
            match data.get("responseSchema") {
                None => None,
                Some(v) if super::reply_schema::valid_schema(v) => Some(Arc::new(v.clone())),
                Some(_) => return Err(StatusCode::BAD_REQUEST),
            }
        } else {
            None
        };
        let (store, work) = self.open_store()?;
        let loc = store
            .location(target, agent)
            .ok_or(StatusCode::BAD_REQUEST)?;
        let entry = self.profile_entry(loc.profile());

        let seconds = match op {
            // Above the check of the model inside it.
            "configure" => PROBE_TIME.as_secs() + 40,
            _ => 12,
        };
        let ctx = OpCtx {
            store: &store,
            work: &work,
            entry: &entry,
            loc: &loc,
            target,
            agent,
            op,
            data: &data,
        };
        let work_fut = async {
            match op {
                "configure" | "status" | "forget" | "export" => self.manage(&ctx).await,
                "chat" => {
                    let room = self.bind(&ctx).await?;
                    let prompt = data["prompt"].as_str().unwrap_or_default();
                    let whole = data["whole"].as_str();
                    let system = data["system"].as_str();
                    room.prompt(self, &work, (prompt, whole), system, schema, sent)
                        .await
                }
                _ => Err(StatusCode::BAD_REQUEST),
            }
        };
        // F54: a turn has no term. The model answers, the client ends, or a person stops it.
        if op == "chat" {
            return work_fut.await;
        }
        timeout(Duration::from_secs(seconds), work_fut)
            .await
            .map_err(|_| StatusCode::GATEWAY_TIMEOUT)?
    }

    async fn manage(&self, ctx: &OpCtx<'_>) -> Response {
        // Every turn asks this first. It reads one file and touches no room: two turns that start together
        // are both answered.
        if ctx.op == "status" {
            return match ctx.store.read(ctx.loc, false) {
                Ok(_) => Ok(json!({ "connected": true })),
                Err(e) if e.kind() == ErrorKind::NotFound => Ok(json!({ "connected": false })),
                Err(_) => Err(StatusCode::INTERNAL_SERVER_ERROR),
            };
        }
        // F98: what the sealed file holds, for the move of this sign-in to another computer of the owner. It only
        // reads, under other agents' turns too.
        if ctx.op == "export" {
            let ep = ctx
                .store
                .read(ctx.loc, false)
                .map_err(|_| StatusCode::NOT_FOUND)?;
            return Ok(
                json!({"protocol": ep.protocol.name(), "baseUrl": ep.base_url,
                "model": ep.model, "key": ep.key.as_str()}),
            );
        }
        let Ok(mut rooms) = ctx.entry.rooms.try_lock() else {
            return Err(StatusCode::CONFLICT);
        };
        match ctx.op {
            "forget" => {
                ProfileRooms::shutdown_all(&mut rooms).await;
                ctx.store
                    .forget(ctx.loc)
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
                let profile = ctx.loc.profile();
                self.tags.end(|(p, _)| p == profile);
                Ok(json!({ "closed": true }))
            }
            "configure" => {
                if ctx.loc.legacy {
                    return Err(StatusCode::FORBIDDEN);
                }
                if pause::is_paused() {
                    return Err(StatusCode::CONFLICT);
                }
                let pause_gen = pause::epoch();
                let mut ep = endpoint_from_request(ctx.loc.kind, ctx.data)?;
                ctx.store
                    .ensure_profile_dir(ctx.loc)
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
                // Codex seam (Liza 3a): a `codex_api` endpoint is sealed without OpenCode's check, so no
                // request reaches its provider before a turn.
                let bin = if handles(&ctx.target.kind) {
                    Some(opencode_bin()?)
                } else {
                    None
                };
                super::room_to_launch().await?;
                // The window of an Ollama that would not take ours, to be said.
                let mut narrow = None;
                if let Some(bin) = bin {
                    let local = ctx.loc.kind == Kind::LocalModel;
                    let ollama = match self.upstream(&ep, local).await? {
                        Upstream::Http(client) if local => Some(client),
                        _ => None,
                    };
                    let mut refused = false;
                    if let Some(client) = &ollama {
                        refused = gateway::widen(client, &mut ep).await;
                    }
                    let upstream = self.upstream(&ep, local).await?;
                    let status = opencode::probe(&bin, &ep, upstream, ctx.work).await;
                    if status != 200 {
                        return Err(endpoint::provider_error(status));
                    }
                    // The turn above has loaded the model: its window can be asked.
                    if refused && let Some(client) = &ollama {
                        narrow = gateway::loaded(client, &ep).await;
                    }
                }
                if pause::paused_since(pause_gen) {
                    return Err(StatusCode::CONFLICT);
                }
                // Stop active rooms before committing the new sealed endpoint so
                // dropping this future at any await point never overwrites disk state.
                ProfileRooms::shutdown_all(&mut rooms).await;
                if pause::paused_since(pause_gen) {
                    return Err(StatusCode::CONFLICT);
                }
                if ctx.store.save(ctx.loc, &ep).is_err() {
                    return Err(StatusCode::INTERNAL_SERVER_ERROR);
                }
                let mut told = json!({ "connected": true });
                if let Some(window) = narrow {
                    told["window"] = json!(window);
                }
                Ok(told)
            }
            _ => Err(StatusCode::BAD_REQUEST),
        }
    }

    async fn bind(&self, ctx: &OpCtx<'_>) -> Result<Arc<Room>, StatusCode> {
        let mut rooms = ctx.entry.rooms.lock().await;
        let previous = rooms.get(ctx.agent).cloned();
        let mut model = match ctx.store.read(ctx.loc, true) {
            Ok(ep) => ep,
            Err(e) if e.kind() == ErrorKind::NotFound => {
                return Err(StatusCode::UNAUTHORIZED);
            }
            Err(_) => return Err(StatusCode::INTERNAL_SERVER_ERROR),
        };
        let requested_model = ctx.data["model"].as_str().unwrap_or_default();
        if !requested_model.is_empty() && ctx.loc.kind == Kind::Api {
            model.model = requested_model.to_string();
            endpoint::normalize(ctx.loc.kind, &mut model).map_err(|_| StatusCode::BAD_REQUEST)?;
        } else if let Some(prev) = previous.as_ref()
            && requested_model.is_empty()
            && ctx.loc.kind == Kind::Api
            && prev.binding.revision == model.revision
        {
            model.model = prev.binding.model.clone();
        } else if !requested_model.is_empty() && requested_model != model.model {
            return Err(StatusCode::BAD_REQUEST);
        }
        if let Some(prev) = previous {
            if prev.binding == model && prev.alive().await {
                prev.touch();
                return Ok(prev);
            }
            rooms.remove(ctx.agent);
            prev.stop().await;
        }
        let archive = ctx
            .store
            .archive(ctx.loc, ctx.agent, &model)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let room = Arc::new(Room::new(
            ctx.agent.to_string(),
            ctx.loc.kind,
            model,
            ctx.target.home.clone(),
            ctx.target.id.clone(),
            archive,
        ));
        rooms.insert(ctx.agent.to_string(), room.clone());
        Ok(room)
    }

    /// What Codex is told of a `codex_api` profile: the model, the address and the file its key is in.
    /// `None`: the profile is not connected.
    pub(super) fn codex_line(&self, t: &Target, agent: &str) -> Option<(String, String, PathBuf)> {
        let endpoint = self.profile_endpoint(t, agent)?;
        let store = Store::open((self.roots_of().ok()?)()?).ok()?;
        let location = store.location(t, agent)?;
        let key = store.key_file(&location, endpoint.key.as_str()).ok()?;
        let model = endpoint.called().to_owned();
        Some((model, endpoint.base_url, key))
    }

    /// F46 v2: the name of the model this profile's line runs with, never its key or address;
    /// `None` without a connected profile. What a card is told before the line starts. Nothing is
    /// created for it: with no machine key no profile was ever sealed.
    pub(super) fn profile_model(&self, t: &Target, agent: &str) -> Option<String> {
        let model = self.profile_endpoint(t, agent)?.model.clone();
        Some(model).filter(|m| !m.is_empty())
    }

    /// F69: the protocol and the model of the line this profile has for `agent`, as a fleet machine is told them
    /// (never the address or the key); `None` without a connected profile or a model.
    pub(super) fn profile_lane(&self, t: &Target, agent: &str) -> Option<(&'static str, String)> {
        let endpoint = self.profile_endpoint(t, agent)?;
        Some((endpoint.protocol.name(), endpoint.model.clone())).filter(|(_, m)| !m.is_empty())
    }

    /// F69: one model request of a fleet machine's line, sent to the point sealed for (`t`, `agent`) and answered
    /// whole ([`relay::send`]); the sealed model is the one asked, whatever the request says.
    pub(super) async fn relay(
        &self,
        t: &Target,
        agent: &str,
        request: &Value,
    ) -> Result<relay::Relayed, relay::Refused> {
        let endpoint = self
            .profile_endpoint(t, agent)
            .ok_or(relay::Refused::Unavailable)?;
        let upstream = self
            .upstream(&endpoint, t.kind == "local_model")
            .await
            .map_err(|_| relay::Refused::Unavailable)?;
        let relayed = tokio::select! {
            sent = relay::send(&upstream, &endpoint, request) => sent,
            () = called_off(pause::epoch(), agent) => Err(relay::Refused::Unavailable),
        }?;
        super::tokens::Meter::new(Some(&t.home)).push(relayed.body.as_bytes());
        Ok(relayed)
    }

    /// What the model of `endpoint` takes and answers, as the provider's own list says it.
    async fn limits_of(&self, endpoint: &Endpoint, local: bool) -> Option<gateway::Limits> {
        let upstream = self.upstream(endpoint, local).await.ok()?;
        let asking = Gateway::start(upstream, endpoint.clone(), "limits")
            .await
            .ok()?;
        let limits = asking.limits().await;
        asking.stop();
        Some(limits)
    }

    /// Z.ai's answer about the plan of a connected GLM profile, asked with its sealed key at Z.ai's own host, the
    /// key bare as the vendor's plugin sends it (zai-org/zai-coding-plugins). `None`: no answer. Nothing of it or
    /// of the key is logged.
    pub(super) async fn glm_usage(&self, t: &Target) -> Option<Value> {
        let endpoint = self.profile_endpoint(t, "limits")?;
        let client = endpoint::client_for(&endpoint, false, self.mode())
            .await
            .ok()?;
        let asked = client
            .get("https://api.z.ai/api/monitor/usage/quota/limit")
            .header("authorization", endpoint.key.as_str())
            .timeout(Duration::from_secs(30));
        let answer = asked.send().await.ok()?.error_for_status().ok()?;
        serde_json::from_slice(&answer.bytes().await.ok()?).ok()
    }

    /// What a line of the core's program asks this profile's provider with; `None`: not connected.
    pub(super) async fn direct(&self, t: &Target, agent: &str) -> Option<Direct> {
        let endpoint = self.profile_endpoint(t, agent)?;
        let limits = self.limits_of(&endpoint, t.kind == "local_model").await?;
        let mut key = None;
        if !endpoint.key.is_empty() {
            let store = Store::open((self.roots_of().ok()?)()?).ok()?;
            let location = store.location(t, agent)?;
            key = Some(store.key_file(&location, endpoint.key.as_str()).ok()?);
        }
        Some(Direct {
            endpoint,
            limits,
            key,
        })
    }

    /// The endpoint sealed for (`t`, `agent`) now, for the callers above that keep only what they name.
    fn profile_endpoint(&self, t: &Target, agent: &str) -> Option<Endpoint> {
        sealed(&self.roots_of().ok()?, t, agent)
    }

    /// Where the store's granted folders are found, for a reader that outlives this call (F65 G1).
    fn roots_of(&self) -> Result<RootsOf, StatusCode> {
        if let Some(ref base) = self.custom_roots {
            let base = base
                .try_clone()
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
            return Ok(Arc::new(move || Roots::under(&base).ok()));
        }
        Ok(Arc::new(granted_roots))
    }

    pub(super) async fn connected(&self, t: &Target) -> Result<bool, String> {
        self.call(t, "setup", "status", json!({}))
            .await
            .map(|v| v["connected"] == true)
            .map_err(|_| "OpenCode unavailable".into())
    }

    /// The employee's rooms of every profile end (the member was excluded from the crew).
    pub(super) async fn forget_agent(&self, agent: &str) {
        self.forget_agent_outside(agent, None).await;
    }

    /// The employee's rooms of every profile but `keep` end (the assignment moved to another profile).
    pub(super) async fn forget_agent_outside(&self, agent: &str, keep: Option<&str>) {
        if keep.is_none() {
            // Nobody listens when no call of theirs waits.
            let _ = FORGOTTEN.send(agent.to_owned());
        }
        for entry in self.entries(keep) {
            let room = entry.rooms.lock().await.remove(agent);
            if let Some(room) = room {
                room.stop().await;
            }
        }
    }

    /// The rooms of every profile but `keep`.
    fn entries(&self, keep: Option<&str>) -> Vec<Arc<ProfileRooms>> {
        self.profiles
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|(profile, _)| Some(profile.as_str()) != keep)
            .map(|(_, rooms)| rooms.clone())
            .collect()
    }

    /// The agent is removed: what its rooms left running goes too.
    pub(super) fn end_left(&self, agent: &str) {
        self.tags.end(|(_, a)| a == agent);
    }

    pub(super) async fn shutdown(&self) {
        for entry in self.entries(None) {
            let mut rooms = entry.rooms.lock().await;
            for room in rooms.values() {
                // A room that answers a letter is cut as it is.
                if let Ok(_idle) = room.busy.try_lock() {
                    room.keep(&*room.live.lock().await).await;
                }
            }
            ProfileRooms::shutdown_all(&mut rooms).await;
        }
    }

    pub(super) async fn reap(&self, now: Instant) {
        for entry in self.entries(None) {
            let expired: Vec<Arc<Room>> = {
                let Ok(mut rooms) = entry.rooms.try_lock() else {
                    continue;
                };
                rooms
                    .extract_if(|_, room| room.expired(now))
                    .map(|(_, room)| room)
                    .collect()
            };
            for room in expired {
                room.ends_for("idle").await;
                room.stop().await;
            }
        }
    }
}

/// The inbox keeps no reason of a failed turn: the log names where the turn of an API key or a local model was
/// lost. Neither the letter's text nor a key is told.
fn lost(place: &str, why: impl std::fmt::Display) -> StatusCode {
    eprintln!("lane: {place}: {why}");
    StatusCode::BAD_GATEWAY
}
