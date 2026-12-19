//! Native Rust OpenCode runtime orchestrating endpoint validation, encrypted
//! private storage, loopback relay gateway, `opencode serve` sessions, and
//! read-only tmux terminal viewers. No Go sidecar, no NDJSON IPC, no unsafe Rust.
#[path = "runtime/endpoint.rs"]
pub(super) mod endpoint;
#[path = "runtime/filters.rs"]
pub(super) mod filters;
#[path = "runtime/gateway.rs"]
pub(super) mod gateway;
#[path = "runtime/opencode.rs"]
mod opencode;
#[path = "runtime/store.rs"]
mod store;
#[path = "runtime/terminal.rs"]
pub(super) mod terminal;
#[cfg(test)]
#[path = "../tests/runtime/tests.rs"]
pub(super) mod tests;

use super::profiles::{self, Target};
use app_core::{
    activity::{self, Source, State},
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
    env,
    io::ErrorKind,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex as StdMutex},
    time::{Duration, Instant},
};
use store::{Checkpoints, Location, Store};
use terminal::Viewer;
use tokio::{
    sync::{Mutex, watch},
    time::timeout,
};

const DEFAULT_OPENCODE_BIN: &str = "/usr/local/bin/opencode";
const IDLE_TTL: Duration = Duration::from_secs(5 * 60);
const REAP_INTERVAL: Duration = Duration::from_secs(15);
const LAUNCH_HEADROOM_BYTES: u64 = 4 * 1024 * 1024;

type Response = Result<Value, StatusCode>;

pub(super) fn handles(kind: &str) -> bool {
    Kind::parse(kind).is_some()
}

fn hex(n: usize) -> String {
    let mut b = vec![0u8; n];
    OsRng.fill_bytes(&mut b);
    let out = b.iter().map(|x| format!("{x:02x}")).collect();
    wipe(&mut b);
    out
}

fn opencode_bin() -> Result<PathBuf, StatusCode> {
    let bin = env::var_os("HORNHOOF_OPENCODE_BIN")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_OPENCODE_BIN));
    if !bin.is_absolute()
        || !bin.is_file()
        || !std::fs::metadata(&bin).is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
    {
        return Err(StatusCode::FAILED_DEPENDENCY);
    }
    Ok(bin)
}

async fn fired(rx: &mut watch::Receiver<bool>) {
    loop {
        if *rx.borrow_and_update() || rx.changed().await.is_err() {
            return;
        }
    }
}

struct Live {
    gateway: Option<Arc<Gateway>>,
    session: Option<Arc<Session>>,
    pane: Option<Arc<Viewer>>,
}

struct Room {
    agent: String,
    kind: Kind,
    binding: Endpoint,
    archive: Checkpoints,
    life: watch::Sender<bool>,
    busy: Mutex<()>,
    live: Mutex<Live>,
    last: StdMutex<Instant>,
}

impl Room {
    fn new(agent: String, kind: Kind, binding: Endpoint, archive: Checkpoints) -> Self {
        let (life, _) = watch::channel(false);
        Self {
            agent,
            kind,
            binding,
            archive,
            life,
            busy: Mutex::new(()),
            live: Mutex::new(Live {
                gateway: None,
                session: None,
                pane: None,
            }),
            last: StdMutex::new(Instant::now()),
        }
    }

    fn touch(&self) {
        *self.last.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now();
    }

    fn last_used(&self) -> Instant {
        *self.last.lock().unwrap_or_else(|e| e.into_inner())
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
        work: &Path,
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
        if let Some(old_pane) = live.pane.take() {
            old_pane.close().await;
        }
        if let Some(old_gw) = live.gateway.take() {
            old_gw.stop();
        }
        if let Some(old_session) = live.session.take() {
            old_session.stop().await;
        }
        if pause::is_paused() {
            return Err(StatusCode::CONFLICT);
        }
        let bin = opencode_bin()?;
        rt.ensure_headroom().await?;
        let upstream = rt
            .upstream(&self.binding, self.kind == Kind::LocalModel)
            .await?;
        let gw = Arc::new(
            Gateway::start(upstream, self.binding.clone(), self.archive.id())
                .await
                .map_err(|_| StatusCode::BAD_GATEWAY)?,
        );
        let model = gw.model_for(&self.agent);
        let life_check = self.life.subscribe();
        let mut life_rx = self.life.subscribe();
        let open_res = tokio::select! {
            res = timeout(
                Duration::from_secs(45),
                Session::open(&bin, self.archive.id(), model, &self.archive, work, &life_check),
            ) => Some(res),
            _ = fired(&mut life_rx) => None,
        };
        let session = match open_res {
            Some(Ok(Ok(s))) => Arc::new(s),
            None => {
                gw.stop();
                return Err(StatusCode::CONFLICT);
            }
            _ => {
                gw.stop();
                return Err(StatusCode::BAD_GATEWAY);
            }
        };
        if *self.life.borrow() {
            gw.stop();
            session.stop().await;
            return Err(StatusCode::CONFLICT);
        }
        // The native TUI is part of the lane: it is there before anybody looks.
        if terminal::start(session.as_ref(), 120, 36).await.is_err() {
            gw.stop();
            session.stop().await;
            return Err(StatusCode::BAD_GATEWAY);
        }
        live.gateway = Some(gw.clone());
        live.session = Some(session.clone());
        Ok((gw, session))
    }

    async fn prompt(
        &self,
        rt: &Runtime,
        work: &Path,
        text: &str,
        schema: Option<Arc<Value>>,
    ) -> Response {
        if pause::is_paused() {
            activity::report(Source::Agent, &self.agent, State::Cancelled);
            return Err(StatusCode::CONFLICT);
        }
        let pause_gen = pause::epoch();
        let Ok(_busy) = self.busy.try_lock() else {
            return Err(StatusCode::CONFLICT);
        };
        self.touch();
        activity::report(Source::Agent, &self.agent, State::Working);
        let mut cancel_activity = ActivityCancelGuard {
            source: Source::Agent,
            subject: self.agent.clone(),
            active: true,
        };
        let (gw, session) = match self.open(rt, work).await {
            Ok(pair) => pair,
            Err(status) => {
                cancel_activity.active = false;
                report_agent_error(&self.agent, status);
                return Err(status);
            }
        };
        if pause::paused_since(pause_gen) || *self.life.borrow() {
            cancel_activity.active = false;
            activity::report(Source::Agent, &self.agent, State::Cancelled);
            return Err(StatusCode::CONFLICT);
        }

        let msg_id = format!("msg_{}", hex(16));
        let (turn_cancel, turn_rx) = watch::channel(false);
        let response_schema = (self.kind == Kind::LocalModel
            && self.binding.protocol == Protocol::OpenAi)
            .then_some(schema)
            .flatten();
        gw.begin(turn_rx, response_schema);
        let mut guard = TurnGuard {
            cancel: turn_cancel.clone(),
            life: self.life.clone(),
            gateway: gw.clone(),
            session: session.clone(),
            active: true,
        };

        let mut life_rx = self.life.subscribe();
        let prompt_result = tokio::select! {
            res = session.prompt(&msg_id, text) => Some(res),
            _ = fired(&mut life_rx) => None,
        };
        guard.active = false;
        turn_cancel.send_replace(true);
        let status = gw.end();

        if prompt_result.is_none() || *self.life.borrow() || pause::paused_since(pause_gen) {
            if !*self.life.borrow()
                && !matches!(
                    timeout(Duration::from_secs(3), session.abort()).await,
                    Ok(Ok(()))
                )
            {
                self.life.send_replace(true);
            }
            cancel_activity.active = false;
            activity::report(Source::Agent, &self.agent, State::Cancelled);
            return Err(StatusCode::CONFLICT);
        }

        if !(200..300).contains(&status) {
            let code = endpoint::provider_error(status);
            cancel_activity.active = false;
            report_agent_error(&self.agent, code);
            return Err(code);
        }
        if prompt_result.is_none_or(|r| r.is_err()) {
            cancel_activity.active = false;
            activity::report(Source::Agent, &self.agent, State::Failure);
            return Err(StatusCode::BAD_GATEWAY);
        }

        let export_res = tokio::select! {
            res = session.export() => Some(res),
            _ = fired(&mut life_rx) => None,
        };
        let Some(Ok(mut snapshot)) = export_res else {
            cancel_activity.active = false;
            if *self.life.borrow() || pause::paused_since(pause_gen) {
                activity::report(Source::Agent, &self.agent, State::Cancelled);
                return Err(StatusCode::CONFLICT);
            }
            activity::report(Source::Agent, &self.agent, State::Failure);
            return Err(StatusCode::BAD_GATEWAY);
        };
        if *self.life.borrow() || pause::paused_since(pause_gen) {
            wipe(&mut snapshot);
            cancel_activity.active = false;
            activity::report(Source::Agent, &self.agent, State::Cancelled);
            return Err(StatusCode::CONFLICT);
        }
        let save_res = self.archive.write(&snapshot);
        let answer = opencode::archive_reply(&snapshot, &msg_id);
        wipe(&mut snapshot);
        if save_res.is_err() {
            cancel_activity.active = false;
            activity::report(Source::Agent, &self.agent, State::Failure);
            return Err(StatusCode::INTERNAL_SERVER_ERROR);
        }
        let answer = match answer {
            Ok(text) => text,
            Err(opencode::ReplyError::TooLarge) => {
                cancel_activity.active = false;
                activity::report(Source::Agent, &self.agent, State::Failure);
                return Err(StatusCode::PAYLOAD_TOO_LARGE);
            }
            Err(opencode::ReplyError::Missing) => {
                cancel_activity.active = false;
                activity::report(Source::Agent, &self.agent, State::Failure);
                return Err(StatusCode::BAD_GATEWAY);
            }
        };
        let clean = self.redactor(&gw, &session).scrub(&answer);
        if !filters::reply_within_bounds(&clean) {
            cancel_activity.active = false;
            activity::report(Source::Agent, &self.agent, State::Failure);
            return Err(StatusCode::PAYLOAD_TOO_LARGE);
        }
        self.touch();
        cancel_activity.active = false;
        activity::report(Source::Agent, &self.agent, State::Finished);
        Ok(json!({ "reply": clean }))
    }

    /// The old attach/read/resize/detach protocol, kept for the tests of the viewer itself.
    #[cfg(test)]
    async fn terminal(&self, rt: &Runtime, work: &Path, op: &str, data: &Value) -> Response {
        self.touch();
        if op == "attach" {
            let (gw, session) = match self.open(rt, work).await {
                Ok(pair) => pair,
                Err(status) => {
                    activity::report(Source::Terminal, &self.agent, State::Failure);
                    return Err(status);
                }
            };
            let takeover = data["takeover"].as_bool().unwrap_or(false);
            let cols = data["cols"]
                .as_u64()
                .and_then(|n| u16::try_from(n).ok())
                .unwrap_or(0);
            let rows = data["rows"]
                .as_u64()
                .and_then(|n| u16::try_from(n).ok())
                .unwrap_or(0);
            let mut live = self.live.lock().await;
            if *self.life.borrow() {
                activity::report(Source::Terminal, &self.agent, State::Failure);
                return Err(StatusCode::NOT_FOUND);
            }
            if let Some(existing) = &live.pane {
                if !takeover && !existing.stale(Instant::now()) {
                    return Err(StatusCode::CONFLICT);
                }
                if let Some(old) = live.pane.take() {
                    old.close().await;
                }
            }
            let redactor = self.redactor(&gw, &session);
            let viewer =
                match Viewer::attach(session.clone(), cols, rows, redactor, self.life.subscribe())
                    .await
                {
                    Ok(v) => Arc::new(v),
                    Err(status) => {
                        activity::report(Source::Terminal, &self.agent, State::Failure);
                        return Err(status);
                    }
                };
            let id = viewer.id().to_string();
            let (c, r) = viewer.dimensions();
            live.pane = Some(viewer);
            activity::report(Source::Terminal, &self.agent, State::Working);
            return Ok(json!({
                "connectionId": id,
                "cursor": 0,
                "data": "",
                "write": false,
                "closed": false,
                "cols": c,
                "rows": r,
            }));
        }

        let conn_id = data["connectionId"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or(StatusCode::BAD_REQUEST)?;
        let viewer = {
            let mut live = self.live.lock().await;
            if *self.life.borrow() || live.session.is_none() {
                return Err(StatusCode::NOT_FOUND);
            }
            if op == "detach" {
                let Some(existing) = live.pane.as_ref().filter(|v| v.id() == conn_id) else {
                    return Err(StatusCode::NOT_FOUND);
                };
                let id = existing.id().to_string();
                let taken = live.pane.take();
                drop(live);
                if let Some(v) = taken {
                    v.close().await;
                }
                activity::report(Source::Terminal, &self.agent, State::Finished);
                return Ok(json!({ "closed": true, "connectionId": id, "write": false }));
            }
            live.pane
                .as_ref()
                .filter(|v| v.id() == conn_id)
                .cloned()
                .ok_or(StatusCode::NOT_FOUND)?
        };

        if op == "read" {
            let cursor = data["cursor"].as_i64().ok_or(StatusCode::BAD_REQUEST)?;
            let packet = viewer.read(cursor).await?;
            self.touch();
            if packet.closed {
                let mut live = self.live.lock().await;
                if live.pane.as_ref().is_some_and(|v| v.id() == viewer.id()) {
                    live.pane = None;
                }
                activity::report(Source::Terminal, &self.agent, State::Offline);
            }
            return serde_json::to_value(&packet).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR);
        }

        if op == "resize" {
            let cols = data["cols"]
                .as_u64()
                .and_then(|n| u16::try_from(n).ok())
                .ok_or(StatusCode::BAD_REQUEST)?;
            let rows = data["rows"]
                .as_u64()
                .and_then(|n| u16::try_from(n).ok())
                .ok_or(StatusCode::BAD_REQUEST)?;
            let (c, r) = viewer.resize(cols, rows).await?;
            self.touch();
            return Ok(json!({
                "connectionId": viewer.id(),
                "cols": c,
                "rows": r,
                "write": false,
                "closed": false,
            }));
        }

        Err(StatusCode::BAD_REQUEST)
    }

    async fn stop(&self) {
        self.life.send_replace(true);
        let _busy = self.busy.lock().await;
        let mut live = self.live.lock().await;
        if let Some(pane) = live.pane.take() {
            pane.close().await;
        }
        if let Some(gw) = live.gateway.take() {
            gw.stop();
        }
        if let Some(session) = live.session.take() {
            session.stop().await;
        }
    }

    fn stop_sync_live(live: &mut Live) {
        live.pane = None;
        if let Some(gw) = live.gateway.take() {
            gw.stop();
        }
        if let Some(session) = live.session.take() {
            session.stop_sync();
        }
    }

    fn stop_sync(&self) {
        self.life.send_replace(true);
        if let Ok(mut live) = self.live.try_lock() {
            Self::stop_sync_live(&mut live);
        }
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        self.life.send_replace(true);
        Self::stop_sync_live(self.live.get_mut());
    }
}

struct ActivityCancelGuard {
    source: Source,
    subject: String,
    active: bool,
}

impl Drop for ActivityCancelGuard {
    fn drop(&mut self) {
        if self.active {
            activity::report(self.source, &self.subject, State::Cancelled);
        }
    }
}

struct TurnGuard {
    cancel: watch::Sender<bool>,
    life: watch::Sender<bool>,
    gateway: Arc<Gateway>,
    session: Arc<Session>,
    active: bool,
}

impl Drop for TurnGuard {
    fn drop(&mut self) {
        if self.active {
            self.cancel.send_replace(true);
            let _ = self.gateway.end();
            let session = self.session.clone();
            let life = self.life.clone();
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                handle.spawn(async move {
                    if !matches!(
                        timeout(Duration::from_secs(3), session.abort()).await,
                        Ok(Ok(()))
                    ) {
                        life.send_replace(true);
                    }
                });
            }
        }
    }
}

struct ProfileRooms {
    rooms: Mutex<HashMap<String, Arc<Room>>>,
}

impl ProfileRooms {
    fn new() -> Self {
        Self {
            rooms: Mutex::new(HashMap::new()),
        }
    }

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

pub(super) struct Runtime {
    /// Rooms by profile ID: the ID the crew record names (`profileId`), so the crew reconcile
    /// (`forget_agent_outside`) and the terminal mirror (`pane`) find the same rooms.
    profiles: StdMutex<HashMap<String, Arc<ProfileRooms>>>,
    last_reap: StdMutex<Instant>,
    #[cfg(test)]
    custom_roots: Option<(PathBuf, PathBuf)>,
    #[cfg(test)]
    mock_upstream: Option<gateway::MockHandler>,
}

impl Default for Runtime {
    fn default() -> Self {
        Self {
            profiles: StdMutex::new(HashMap::new()),
            last_reap: StdMutex::new(Instant::now()),
            #[cfg(test)]
            custom_roots: None,
            #[cfg(test)]
            mock_upstream: None,
        }
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        let entries: Vec<Arc<ProfileRooms>> = self
            .profiles
            .get_mut()
            .unwrap_or_else(|e| e.into_inner())
            .drain()
            .map(|(_, entry)| entry)
            .collect();
        for mut entry in entries {
            if let Some(entry_mut) = Arc::get_mut(&mut entry) {
                for (_, room) in entry_mut.rooms.get_mut().drain() {
                    room.stop_sync();
                }
            } else if let Ok(mut rooms) = entry.rooms.try_lock() {
                for (_, room) in rooms.drain() {
                    room.stop_sync();
                }
            }
        }
    }
}

struct OpCtx<'a> {
    store: &'a Store,
    work: &'a Path,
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
        StatusCode::CONFLICT => State::Cancelled,
        _ => State::Failure,
    };
    activity::report(Source::Agent, agent, state);
}

fn report_subscription_error(profile: &str, status: StatusCode) {
    let state = match status {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => State::SignIn,
        StatusCode::TOO_MANY_REQUESTS => State::Limit,
        StatusCode::GATEWAY_TIMEOUT => State::Timeout,
        StatusCode::CONFLICT => State::Cancelled,
        _ => State::Failure,
    };
    activity::report(Source::Subscription, profile, state);
}

fn has_disallowed_config_fields(data: &Value) -> bool {
    ["key", "protocol", "baseUrl"].iter().any(|k| {
        data.get(*k)
            .is_some_and(|v| !v.is_null() && v.as_str() != Some(""))
    })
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
    };
    endpoint::normalize(kind, &mut ep).map_err(|_| StatusCode::BAD_REQUEST)?;
    Ok(ep)
}

impl Runtime {
    #[cfg(test)]
    pub(super) fn with_test_mock(handler: gateway::MockHandler) -> Self {
        Self {
            profiles: StdMutex::new(HashMap::new()),
            last_reap: StdMutex::new(Instant::now()),
            custom_roots: None,
            mock_upstream: Some(handler),
        }
    }

    #[cfg(test)]
    pub(super) fn with_test_roots(
        private: PathBuf,
        data: PathBuf,
        mock_upstream: Option<gateway::MockHandler>,
    ) -> Self {
        Self {
            profiles: StdMutex::new(HashMap::new()),
            last_reap: StdMutex::new(Instant::now()),
            custom_roots: Some((private, data)),
            mock_upstream,
        }
    }

    fn roots(&self) -> Result<(PathBuf, PathBuf), StatusCode> {
        #[cfg(test)]
        if let Some((ref private, ref data)) = self.custom_roots {
            return Ok((private.clone(), data.clone()));
        }
        let private = profiles::private_root().map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let data = profiles::data_root().map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        Ok((private, data))
    }

    fn open_store(&self) -> Result<(Store, PathBuf), StatusCode> {
        let (private, data) = self.roots()?;
        let store = Store::open(&private, &data).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let work = store
            .work_dir()
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        Ok((store, work))
    }

    async fn ensure_headroom(&self) -> Result<(), StatusCode> {
        #[cfg(test)]
        if let Some((ref private, ref data)) = self.custom_roots {
            let private = private.clone();
            let data = data.clone();
            let quota = env::var("APP_DATA_QUOTA_BYTES")
                .ok()
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(app_platform::storage::DEFAULT_QUOTA_BYTES);
            return tokio::task::spawn_blocking(move || {
                app_platform::storage::Store::new(data, quota)
                    .with_private_dir(private)
                    .ensure_headroom(LAUNCH_HEADROOM_BYTES)
            })
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
            .map(|_| ())
            .map_err(|e| {
                if e.is_quota() {
                    StatusCode::INSUFFICIENT_STORAGE
                } else {
                    StatusCode::INTERNAL_SERVER_ERROR
                }
            });
        }
        tokio::task::spawn_blocking(|| {
            app_platform::storage::Store::configured().ensure_headroom(LAUNCH_HEADROOM_BYTES)
        })
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .map(|_| ())
        .map_err(|e| {
            if e.is_quota() {
                StatusCode::INSUFFICIENT_STORAGE
            } else {
                StatusCode::INTERNAL_SERVER_ERROR
            }
        })
    }

    async fn upstream(&self, ep: &Endpoint, local: bool) -> Result<Upstream, StatusCode> {
        #[cfg(test)]
        if let Some(ref handler) = self.mock_upstream {
            return Ok(Upstream::Mock(handler.clone()));
        }
        let client = endpoint::client(ep, local)
            .await
            .map_err(|_| StatusCode::BAD_GATEWAY)?;
        Ok(Upstream::Http(client))
    }

    fn profile_entry(&self, name: &str) -> Arc<ProfileRooms> {
        let mut map = self.profiles.lock().unwrap_or_else(|e| e.into_inner());
        map.entry(name.to_string())
            .or_insert_with(|| Arc::new(ProfileRooms::new()))
            .clone()
    }

    fn maybe_reap(&self) {
        let now = Instant::now();
        let should_reap = {
            let mut last = self.last_reap.lock().unwrap_or_else(|e| e.into_inner());
            if now.saturating_duration_since(*last) >= REAP_INTERVAL {
                *last = now;
                true
            } else {
                false
            }
        };
        if !should_reap {
            return;
        }
        let entries: Vec<Arc<ProfileRooms>> = self
            .profiles
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .cloned()
            .collect();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                reap_entries(entries, now).await;
            });
        }
    }

    pub(super) async fn call(
        &self,
        target: &Target,
        agent: &str,
        op: &str,
        data: Value,
    ) -> Response {
        if !handles(&target.kind) || !data.is_object() || !target.home.is_absolute() {
            return Err(StatusCode::BAD_REQUEST);
        }
        if op == "input" {
            return Err(StatusCode::FORBIDDEN);
        }
        if op != "configure" && has_disallowed_config_fields(&data) {
            return Err(StatusCode::BAD_REQUEST);
        }
        if op == "chat" && !data["prompt"].as_str().is_some_and(filters::prompt) {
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
        self.maybe_reap();
        let (store, work) = self.open_store()?;
        let loc = store
            .location(target, agent)
            .ok_or(StatusCode::BAD_REQUEST)?;
        let entry = self.profile_entry(loc.profile());

        let seconds = match op {
            "chat" => app_core::deadlines::MODEL_SECS,
            "configure" => 100,
            "attach" => 45,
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
                "configure" | "status" | "forget" | "close" => self.manage(&ctx).await,
                #[cfg(test)]
                "attach" | "read" | "resize" | "detach" => {
                    let room = self.bind(&ctx).await?;
                    room.terminal(self, &work, op, &data).await
                }
                "chat" => {
                    let room = self.bind(&ctx).await?;
                    let prompt = data["prompt"].as_str().unwrap_or_default();
                    room.prompt(self, &work, prompt, schema).await
                }
                _ => Err(StatusCode::BAD_REQUEST),
            }
        };
        timeout(Duration::from_secs(seconds), work_fut)
            .await
            .map_err(|_| {
                if op == "chat" {
                    activity::report(Source::Agent, agent, State::Timeout);
                } else if op == "configure" {
                    activity::report(Source::Subscription, &target.id, State::Timeout);
                }
                StatusCode::GATEWAY_TIMEOUT
            })?
    }

    async fn manage(&self, ctx: &OpCtx<'_>) -> Response {
        let Ok(mut rooms) = ctx.entry.rooms.try_lock() else {
            return Err(StatusCode::CONFLICT);
        };
        match ctx.op {
            "status" => match ctx.store.read(ctx.loc, false) {
                Ok(_) => Ok(json!({ "connected": true })),
                Err(e) if e.kind() == ErrorKind::NotFound => Ok(json!({ "connected": false })),
                Err(_) => Err(StatusCode::INTERNAL_SERVER_ERROR),
            },
            "close" => {
                if let Some(room) = rooms.remove(ctx.agent) {
                    room.stop().await;
                    activity::report(Source::Terminal, ctx.agent, State::Finished);
                }
                Ok(json!({ "closed": true }))
            }
            "forget" => {
                ProfileRooms::shutdown_all(&mut rooms).await;
                ctx.store
                    .forget(ctx.loc)
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
                activity::report(Source::Subscription, &ctx.target.id, State::Offline);
                Ok(json!({ "closed": true }))
            }
            "configure" => {
                if ctx.loc.legacy {
                    return Err(StatusCode::FORBIDDEN);
                }
                if pause::is_paused() {
                    activity::report(Source::Subscription, &ctx.target.id, State::Cancelled);
                    return Err(StatusCode::CONFLICT);
                }
                let pause_gen = pause::epoch();
                let ep = endpoint_from_request(ctx.loc.kind, ctx.data)?;
                ctx.store
                    .ensure_profile_dir(ctx.loc)
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
                let bin = opencode_bin()?;
                self.ensure_headroom().await?;
                activity::report(Source::Subscription, &ctx.target.id, State::Waiting);
                let mut cancel_activity = ActivityCancelGuard {
                    source: Source::Subscription,
                    subject: ctx.target.id.clone(),
                    active: true,
                };
                let upstream = match self.upstream(&ep, ctx.loc.kind == Kind::LocalModel).await {
                    Ok(u) => u,
                    Err(code) => {
                        cancel_activity.active = false;
                        report_subscription_error(&ctx.target.id, code);
                        return Err(code);
                    }
                };
                let status = opencode::probe(&bin, &ep, upstream, ctx.work).await;
                if status != 200 {
                    let code = endpoint::provider_error(status);
                    cancel_activity.active = false;
                    report_subscription_error(&ctx.target.id, code);
                    return Err(code);
                }
                if pause::paused_since(pause_gen) {
                    cancel_activity.active = false;
                    activity::report(Source::Subscription, &ctx.target.id, State::Cancelled);
                    return Err(StatusCode::CONFLICT);
                }
                // Stop active rooms before committing the new sealed endpoint so
                // dropping this future at any await point never overwrites disk state.
                ProfileRooms::shutdown_all(&mut rooms).await;
                if pause::paused_since(pause_gen) {
                    cancel_activity.active = false;
                    activity::report(Source::Subscription, &ctx.target.id, State::Cancelled);
                    return Err(StatusCode::CONFLICT);
                }
                if ctx.store.save(ctx.loc, &ep).is_err() {
                    cancel_activity.active = false;
                    activity::report(Source::Subscription, &ctx.target.id, State::Failure);
                    return Err(StatusCode::INTERNAL_SERVER_ERROR);
                }
                cancel_activity.active = false;
                activity::report(Source::Subscription, &ctx.target.id, State::Finished);
                Ok(json!({ "connected": true }))
            }
            _ => Err(StatusCode::BAD_REQUEST),
        }
    }

    async fn bind(&self, ctx: &OpCtx<'_>) -> Result<Arc<Room>, StatusCode> {
        let mut rooms = ctx.entry.rooms.lock().await;
        let previous = rooms.get(ctx.agent).cloned();
        if ctx.op != "chat" && ctx.op != "attach" {
            let Some(prev) = previous else {
                return Err(StatusCode::NOT_FOUND);
            };
            prev.touch();
            return Ok(prev);
        }
        let mut model = match ctx.store.read(ctx.loc, true) {
            Ok(ep) => ep,
            Err(e) if e.kind() == ErrorKind::NotFound => {
                activity::report(Source::Subscription, &ctx.target.id, State::SignIn);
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
            archive,
        ));
        rooms.insert(ctx.agent.to_string(), room.clone());
        Ok(room)
    }

    /// What the mirror shows for this work: the lane's own TUI. Looking never starts anything.
    pub(super) async fn pane(&self, profile: &str, agent: &str) -> Option<super::mirror::Pane> {
        let entry = self
            .profiles
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(profile)
            .cloned()?;
        let room = entry.rooms.lock().await.get(agent).cloned()?;
        if *room.life.borrow() {
            return None;
        }
        let (gw, session) = {
            let live = room.live.try_lock().ok()?;
            (live.gateway.clone()?, live.session.clone()?)
        };
        if session.exited() {
            return None;
        }
        Some(super::mirror::Pane {
            redactor: room.redactor(&gw, &session),
            life: room.life.subscribe(),
            model: Some(room.binding.model.clone()),
            effort: None,
            busy: room.busy.try_lock().is_err(),
            target: session,
        })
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
        let entries: Vec<Arc<ProfileRooms>> = self
            .profiles
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|(profile, _)| Some(profile.as_str()) != keep)
            .map(|(_, rooms)| rooms.clone())
            .collect();
        for entry in entries {
            let room = entry.rooms.lock().await.remove(agent);
            if let Some(room) = room {
                room.life.send_replace(true);
                room.stop().await;
            }
        }
    }

    /// The agent's room; held by the caller, so a replaced room is never mistaken for a kept one.
    #[cfg(test)]
    #[allow(private_interfaces)] // `Room` stays private: only a test holds it, and only to compare identity
    pub(super) async fn room_for_test(&self, target: &Target, agent: &str) -> Option<Arc<Room>> {
        let (store, _) = self.open_store().ok()?;
        let loc = store.location(target, agent)?;
        let entry = self.profile_entry(loc.profile());
        let rooms = entry.rooms.lock().await;
        rooms.get(agent).cloned()
    }

    #[cfg(test)]
    pub(super) async fn shutdown(&self) {
        let entries: Vec<Arc<ProfileRooms>> = self
            .profiles
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .cloned()
            .collect();
        for entry in entries {
            let mut rooms = entry.rooms.lock().await;
            ProfileRooms::shutdown_all(&mut rooms).await;
        }
    }

    #[cfg(test)]
    pub(super) async fn reap(&self, now: Instant) {
        let entries: Vec<Arc<ProfileRooms>> = self
            .profiles
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .cloned()
            .collect();
        reap_entries(entries, now).await;
    }

    #[cfg(test)]
    pub(super) async fn age_viewer_for_test(
        &self,
        target: &Target,
        agent: &str,
        age: Duration,
    ) -> bool {
        let Ok((store, _)) = self.open_store() else {
            return false;
        };
        let Some(loc) = store.location(target, agent) else {
            return false;
        };
        let entry = self.profile_entry(loc.profile());
        let rooms = entry.rooms.lock().await;
        let Some(room) = rooms.get(agent) else {
            return false;
        };
        let live = room.live.lock().await;
        let Some(pane) = live.pane.as_ref() else {
            return false;
        };
        pane.set_last_active_for_test(Instant::now().checked_sub(age).unwrap_or_else(Instant::now));
        true
    }
}

async fn reap_entries(entries: Vec<Arc<ProfileRooms>>, now: Instant) {
    for entry in entries {
        let (expired_rooms, stale_panes) = {
            let Ok(mut rooms) = entry.rooms.try_lock() else {
                continue;
            };
            let expired_ids: Vec<String> = rooms
                .iter()
                .filter_map(|(id, room)| {
                    if now.saturating_duration_since(room.last_used()) < IDLE_TTL {
                        return None;
                    }
                    room.busy.try_lock().ok().map(|_| id.clone())
                })
                .collect();
            let mut expired_rooms = Vec::with_capacity(expired_ids.len());
            for id in expired_ids {
                if let Some(room) = rooms.remove(&id) {
                    expired_rooms.push(room);
                }
            }
            let mut stale_panes = Vec::new();
            for room in rooms.values() {
                if let Ok(mut live) = room.live.try_lock()
                    && live.pane.as_ref().is_some_and(|p| p.stale(now))
                    && let Some(pane) = live.pane.take()
                {
                    stale_panes.push((room.agent.clone(), pane));
                }
            }
            (expired_rooms, stale_panes)
        };
        for (agent, pane) in stale_panes {
            pane.close().await;
            activity::report(Source::Terminal, &agent, State::Offline);
        }
        for room in expired_rooms {
            room.stop().await;
        }
    }
}
