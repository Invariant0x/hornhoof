//! Срез shared/canon-approval (P4.M03-7): правило канона утверждает только владелец всей системы, явным
//! подтверждением точной редакции. Подтверждение, действующая редакция и история лежат в системном хранилище
//! (`APP_SYSTEM_DIR`), вне проекта; отсюда они читаются и пишутся только этим срезом.

#[path = "chain.rs"]
pub(super) mod chain;
#[path = "pending.rs"]
mod pending;
#[path = "release.rs"]
pub(super) mod release;

use app_core::clock::now_secs;
use std::{
    io,
    sync::{Arc, Mutex},
};

use app_core::access::{Access, Delegated, Principal};
use app_platform::system::{self, System};
use axum::{
    Extension, Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, RawQuery, State},
    http::{HeaderValue, StatusCode, header},
    middleware,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};

use chain::Entry;
use release::Fault;

const MAX_BODY: usize = 4096;
/// Refusals one principal may leave in the history within the window; the rest is counted, not written.
const REFUSALS_PER_HOUR: usize = 20;
const WINDOW: u64 = 3600;

type SystemSource = Arc<dyn Fn() -> io::Result<Option<System>> + Send + Sync>;
type ClockSource = Arc<dyn Fn() -> u64 + Send + Sync>;
/// A folder of the system store this slice was granted: `canon` (read and write) or `evidence` (read only).
type DirSource = Arc<dyn Fn() -> io::Result<super::Dir> + Send + Sync>;

#[derive(Clone)]
struct Deps {
    system: SystemSource,
    clock: ClockSource,
    canon: DirSource,
    evidence: DirSource,
    /// Serialises the decisions.
    lock: Arc<Mutex<()>>,
}

impl Deps {
    fn production() -> Self {
        Self::new(
            Arc::new(System::configured),
            Arc::new(now_secs),
            Arc::new(|| super::resources().dir("canon")),
            Arc::new(|| super::resources().dir("evidence")),
        )
    }
    fn new(
        system: SystemSource,
        clock: ClockSource,
        canon: DirSource,
        evidence: DirSource,
    ) -> Self {
        Self {
            system,
            clock,
            canon,
            evidence,
            lock: Arc::default(),
        }
    }
}

pub(super) fn router() -> Router {
    routes(Deps::production())
}

fn routes(deps: Deps) -> Router {
    Router::new()
        .route("/", get(overview))
        .route("/diff", get(diff))
        .route(
            "/approve",
            post(approve).layer(DefaultBodyLimit::max(MAX_BODY)),
        )
        .route(
            "/decline",
            post(decline).layer(DefaultBodyLimit::max(MAX_BODY)),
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

struct Refusal {
    status: StatusCode,
    code: &'static str,
    message: &'static str,
}

const fn refusal(status: StatusCode, code: &'static str, message: &'static str) -> Refusal {
    Refusal {
        status,
        code,
        message,
    }
}

impl Refusal {
    fn reply(&self) -> Response {
        (
            self.status,
            Json(json!({ "error": self.message, "code": self.code })),
        )
            .into_response()
    }
}

/// Who asked and what the system is: nothing of the candidates is told before the three proofs are in.
struct Verified {
    /// `canon/` of the system store (grant `canon`).
    canon: super::Dir,
    user: Principal,
}

struct Denied {
    canon: Option<super::Dir>,
    who: Option<String>,
    refusal: Refusal,
}

/// The proofs of an owner of the system: a signed-in session of the installation (the user exists only when the
/// session table holds it), a request that is not delegated and not from the external listener, and the one principal
/// bound in `owner.json`. The role of the captain of a project gives nothing: the binding alone does. The `X-Hornhoof` header proves nothing and is not read.
fn gate(deps: &Deps, access: Option<Access>, delegated: bool) -> Result<Verified, Denied> {
    let (system, canon) = match ((deps.system)(), (deps.canon)()) {
        (Ok(Some(system)), Ok(canon)) => (system, canon),
        _ => {
            return Err(Denied {
                canon: None,
                who: None,
                refusal: refusal(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "system_unavailable",
                    "Хранилище системы не настроено",
                ),
            });
        }
    };
    let who = access
        .as_ref()
        .and_then(|a| a.user.as_ref())
        .map(|u| u.id.clone());
    let deny = |refusal| Denied {
        canon: canon.try_clone().ok(),
        who: who.clone(),
        refusal,
    };
    let interactive = access
        .as_ref()
        .is_some_and(|a| a.user.is_some() && !a.external)
        && !delegated;
    let Some(user) = access.and_then(|a| a.user).filter(|_| interactive) else {
        return Err(deny(refusal(
            StatusCode::FORBIDDEN,
            "not_interactive",
            "Нужен вход владельца системы в интерфейсе",
        )));
    };
    match system.owner() {
        Ok(Some(owner)) if owner.principal_id == user.id => Ok(Verified { canon, user }),
        _ => Err(deny(refusal(
            StatusCode::FORBIDDEN,
            "not_system_owner",
            "Это может только владелец системы",
        ))),
    }
}

/// Leaves a refusal in the history without the body of the request; over the hourly limit of one principal the
/// refusals are counted and written as one `suppressed` link.
fn note(deps: &Deps, canon: &super::Dir, who: Option<&str>, release: Option<&str>, code: &str) {
    let Ok(chain) = chain::read(canon) else {
        return;
    };
    let at = (deps.clock)();
    let key = who.unwrap_or("-");
    let recent: Vec<&chain::Line> = chain
        .lines
        .iter()
        .filter(|l| {
            l.kind == "refuse"
                && l.principal_id.as_deref().unwrap_or("-") == key
                && l.at + WINDOW > at
        })
        .collect();
    let plain = recent
        .iter()
        .filter(|l| l.code.as_deref() != Some("suppressed"))
        .count();
    let write = |entry: Entry| {
        let _ = chain::append(canon, at, entry);
    };
    let entry = |code: &str, count: Option<u64>, release: Option<&str>| Entry {
        kind: "refuse",
        release_id: release
            .filter(|id| release::valid_id(id))
            .map(str::to_owned),
        principal_id: who.map(str::to_owned),
        code: Some(code.to_owned()),
        count,
        ..Entry::default()
    };
    let mut counts = pending::load(canon);
    if plain < REFUSALS_PER_HOUR {
        if recent.is_empty()
            && let Some(count) = counts.remove(key).filter(|n| *n > 0)
        {
            write(entry("suppressed", Some(count), None));
            let _ = pending::store(canon, &counts);
        }
        write(entry(code, None, release));
    } else {
        if !recent
            .iter()
            .any(|l| l.code.as_deref() == Some("suppressed"))
        {
            write(entry("suppressed", Some(0), None));
        }
        *counts.entry(key.to_owned()).or_default() += 1;
        let _ = pending::store(canon, &counts);
    }
}

/// At the start of the server (`boot.rs`).
pub(super) fn flush_pending_at_start() {
    if let Ok(Some(_)) = System::configured()
        && let Ok(canon) = super::resources().dir("canon")
    {
        flush_pending(&canon, now_secs());
    }
}

/// Writes every count that waits in `pending.json` as a `suppressed` link of its principal (at the start of the server).
fn flush_pending(canon: &super::Dir, at: u64) {
    let mut counts = pending::load(canon);
    while let Some((principal, count)) = counts.first_key_value() {
        let who = (principal != "-").then(|| principal.clone());
        if chain::append(
            canon,
            at,
            Entry {
                kind: "refuse",
                principal_id: who,
                code: Some("suppressed".to_owned()),
                count: Some(*count),
                ..Entry::default()
            },
        )
        .is_err()
        {
            return;
        }
        // Written is written: it leaves the file at once, so a failure of the next one does not write it again.
        counts.pop_first();
        let _ = pending::store(canon, &counts);
    }
}

fn denied(deps: &Deps, d: Denied) -> Response {
    if let Some(canon) = &d.canon {
        note(deps, canon, d.who.as_deref(), None, d.refusal.code);
    }
    d.refusal.reply()
}

fn lock(deps: &Deps) -> std::sync::MutexGuard<'_, ()> {
    deps.lock.lock().unwrap_or_else(|e| e.into_inner())
}

fn broken_reply(b: &chain::Broken) -> Response {
    (
        StatusCode::CONFLICT,
        Json(json!({ "error": "История подтверждений нарушена: решения не принимаются", "code": b.code, "line": b.line, "reason": b.reason })),
    )
        .into_response()
}

fn read_active(canon: &super::Dir) -> Result<Option<Value>, Refusal> {
    let unreadable = || {
        refusal(
            StatusCode::CONFLICT,
            "active_unreadable",
            "Действующая редакция не читается",
        )
    };
    match canon.read("active.json") {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| unreadable()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(unreadable()),
    }
}

/// Mode of a decision record: as the system helpers left it under the usual umask (readable by the check).
const RECORD_MODE: u32 = 0o644;

fn approval_of(id: &str) -> String {
    format!("approvals/{id}.json")
}

/// Whether `rel` in `canon/` is a regular file.
fn is_file(canon: &super::Dir, rel: &str) -> bool {
    canon.stat(rel).is_ok_and(|s| s.is_file())
}

fn active_id(active: &Option<Value>) -> Option<String> {
    active
        .as_ref()
        .and_then(|a| a["release_id"].as_str())
        .map(str::to_owned)
}

/// The last decision the history holds about a release: a refusal decides nothing.
fn last_decision<'a>(chain: &'a chain::Chain, id: &str) -> Option<&'a chain::Line> {
    chain
        .lines
        .iter()
        .rev()
        .find(|l| l.kind != "refuse" && l.release_id.as_deref() == Some(id))
}

/// Puts the edition of an approval record into force: the one place `active.json` is written.
fn activate(canon: &super::Dir, record: &Value) -> io::Result<()> {
    let active = json!({
        "release_id": record["release_id"], "since": record["approved_at"],
        "approved_by": record["approved_by"], "history_line": record["history_line"],
    });
    system::replace_file(
        &canon.join("active.json")?,
        &serde_json::to_vec_pretty(&active).map_err(io::Error::other)?,
    )
}

/// The answer to an approval that has just taken effect.
fn approved(done: io::Result<Value>) -> Response {
    match done {
        Ok(record) => (
            StatusCode::CREATED,
            Json(json!({ "approval": record, "already": false })),
        )
            .into_response(),
        Err(_) => refusal(
            StatusCode::INTERNAL_SERVER_ERROR,
            "write_failed",
            "Не удалось записать подтверждение",
        )
        .reply(),
    }
}

fn hash_mismatch() -> Refusal {
    refusal(
        StatusCode::CONFLICT,
        "hash_mismatch",
        "Хеш редакции не совпал: она подменена",
    )
}

fn stale_active() -> Refusal {
    refusal(
        StatusCode::CONFLICT,
        "stale_active",
        "Действующая редакция уже сменилась: откройте экран заново",
    )
}

fn fault(f: Fault) -> Refusal {
    match f {
        Fault::Unknown => refusal(
            StatusCode::NOT_FOUND,
            "unknown_release",
            "Такого выпуска нет в системе",
        ),
        Fault::Tampered => refusal(
            StatusCode::CONFLICT,
            "release_tampered",
            "Файлы выпуска изменены: он не совпадает со своим хешем",
        ),
    }
}

fn gate_for(
    deps: &Deps,
    access: Option<Extension<Access>>,
    delegated: Option<Extension<Delegated>>,
) -> Result<Verified, Denied> {
    gate(deps, access.map(|Extension(a)| a), delegated.is_some())
}

async fn overview(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    delegated: Option<Extension<Delegated>>,
) -> Response {
    let _turn = lock(&deps);
    let who = match gate_for(&deps, access, delegated) {
        Ok(v) => v,
        Err(d) => return denied(&deps, d),
    };
    let canon = &who.canon;
    let integrity = match chain::verified(canon) {
        Ok(chain) => json!({ "ok": true, "lines": chain.lines.len() }),
        Err(b) => json!({ "ok": false, "line": b.line, "reason": b.reason, "code": b.code }),
    };
    let active = match read_active(canon) {
        Ok(active) => active,
        Err(r) => return r.reply(),
    };
    let candidates: Vec<Value> = release::list(canon)
        .into_iter()
        .map(|id| {
            let approved = is_file(canon, &approval_of(&id));
            match release::load(canon, &id) {
                Ok((m, hash)) => json!({ "release_id": id, "version": m.version, "sha256": hash, "parent": m.parent, "verified": true, "approved": approved }),
                Err(f) => json!({ "release_id": id, "verified": false, "approved": approved, "code": fault(f).code }),
            }
        })
        .collect();
    Json(json!({ "active": active, "candidates": candidates, "integrity": integrity, "principal_id": who.user.id })).into_response()
}

async fn diff(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    delegated: Option<Extension<Delegated>>,
    RawQuery(query): RawQuery,
) -> Response {
    let _turn = lock(&deps);
    let who = match gate_for(&deps, access, delegated) {
        Ok(v) => v,
        Err(d) => return denied(&deps, d),
    };
    let canon = &who.canon;
    let wanted = query
        .as_deref()
        .and_then(|q| q.split('&').find_map(|pair| pair.strip_prefix("release=")))
        .unwrap_or("")
        .to_owned();
    let (manifest, hash) = match release::load(canon, &wanted) {
        Ok(found) => found,
        Err(f) => return fault(f).reply(),
    };
    let active = match read_active(canon) {
        Ok(active) => active,
        Err(r) => return r.reply(),
    };
    let active_id = active_id(&active);
    let before = match &active_id {
        Some(id) => match release::load(canon, id).map_err(fault).and_then(|(m, _)| {
            release::rules(canon, &m).map_err(|_| {
                refusal(
                    StatusCode::CONFLICT,
                    "release_tampered",
                    "Правила действующей редакции не сходятся с её манифестом",
                )
            })
        }) {
            Ok(rules) => Some(rules),
            Err(r) => return r.reply(),
        },
        None => None,
    };
    let after = match release::rules(canon, &manifest) {
        Ok(rules) => rules,
        Err(_) => return fault(Fault::Tampered).reply(),
    };
    let change = release::compare(before.as_ref(), &after);
    let projects = active_id
        .as_deref()
        .map(|id| release::pinned_to((deps.evidence)().ok().as_ref(), id))
        .unwrap_or_default();
    Json(json!({
        "release_id": manifest.release_id,
        "version": manifest.version,
        "sha256": hash,
        "parent": manifest.parent,
        "active": active_id,
        "rules": change,
        "projects": projects,
        // A rule added or changed is checked from the first check on: every pinned project meets it.
        "becomes_errors": { "rules": change.added.len() + change.changed.len(), "removed": change.removed.len() },
        "migration": manifest.migration,
        "compat": manifest.compat,
    }))
    .into_response()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApproveBody {
    release_id: String,
    sha256: String,
    expected_active: Option<String>,
    confirm: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeclineBody {
    release_id: String,
    sha256: String,
    expected_active: Option<String>,
}

async fn approve(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    delegated: Option<Extension<Delegated>>,
    body: Bytes,
) -> Response {
    let _turn = lock(&deps);
    let who = match gate_for(&deps, access, delegated) {
        Ok(v) => v,
        Err(d) => return denied(&deps, d),
    };
    let Ok(body) = serde_json::from_slice::<ApproveBody>(&body) else {
        return refusal(
            StatusCode::BAD_REQUEST,
            "bad_request",
            "Запрос составлен неверно",
        )
        .reply();
    };
    let at = (deps.clock)();
    let canon = &who.canon;
    let chain = match chain::verified(canon) {
        Ok(chain) => chain,
        Err(b) => return broken_reply(&b),
    };
    let id = body.release_id.clone();
    let fail = |r: Refusal| {
        note(&deps, canon, Some(&who.user.id), Some(&id), r.code);
        r.reply()
    };
    let (manifest, hash) = match release::load(canon, &id) {
        Ok(found) => found,
        Err(f) => return fail(fault(f)),
    };
    if body.confirm != id {
        return fail(refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "confirm_mismatch",
            "Идентификатор введён неверно",
        ));
    }
    if body.sha256 != hash {
        return fail(hash_mismatch());
    }
    let approval_file = approval_of(&id);
    if let Ok(bytes) = canon.read(&approval_file) {
        let Ok(record) = serde_json::from_slice::<Value>(&bytes) else {
            return fail(refusal(
                StatusCode::CONFLICT,
                "approval_unreadable",
                "Запись подтверждения не читается",
            ));
        };
        if record["sha256"] != json!(hash) {
            return fail(hash_mismatch());
        }
        // A stop or a failed write between the record and `active.json` leaves the edition approved and not in
        // force: the record of the last approval, over the edition it was to replace, is finished now.
        let last = chain.lines.iter().rev().find(|l| l.kind == "approve");
        let newest = last.and_then(|l| chain.anchor(l.seq));
        if newest.is_some() && chain::anchor_of(&record) == newest {
            let current = match read_active(canon) {
                Ok(active) => active_id(&active),
                Err(r) => return fail(r),
            };
            if record["previous_active"] == json!(current) {
                if body.expected_active != current {
                    return fail(stale_active());
                }
                return approved(activate(canon, &record).map(|()| record));
            }
        }
        return Json(json!({ "approval": record, "already": true })).into_response();
    }
    let active = match read_active(canon) {
        Ok(active) => active,
        Err(r) => return fail(r),
    };
    let current = active_id(&active);
    if body.expected_active != current {
        return fail(stale_active());
    }
    // A link a crash left without its record is the one the retry takes, unless a later decision about this release
    // came after it; otherwise the link is written first, so the record can carry it.
    let reuse = last_decision(&chain, &id).filter(|l| {
        l.kind == "approve" && l.sha256.as_deref() == Some(&hash) && l.expected_active == current
    });
    let write = || -> io::Result<Value> {
        let anchor = match reuse.and_then(|l| chain.anchor(l.seq)) {
            Some(anchor) => anchor,
            None => {
                chain::append(
                    canon,
                    at,
                    Entry {
                        kind: "approve",
                        release_id: Some(id.clone()),
                        sha256: Some(hash.clone()),
                        principal_id: Some(who.user.id.clone()),
                        expected_active: current.clone(),
                        ..Entry::default()
                    },
                )
                .map_err(|b| io::Error::other(b.reason))?
                .1
            }
        };
        let record = json!({
            "release_id": id, "version": manifest.version, "sha256": hash, "approved_by": who.user.id,
            "approved_at": at, "previous_active": current, "decision": "approved", "history_line": anchor,
        });
        canon.write_new(
            &approval_file,
            &serde_json::to_vec_pretty(&record).map_err(io::Error::other)?,
            RECORD_MODE,
        )?;
        activate(canon, &record)?;
        Ok(record)
    };
    approved(write())
}

async fn decline(
    State(deps): State<Deps>,
    access: Option<Extension<Access>>,
    delegated: Option<Extension<Delegated>>,
    body: Bytes,
) -> Response {
    let _turn = lock(&deps);
    let who = match gate_for(&deps, access, delegated) {
        Ok(v) => v,
        Err(d) => return denied(&deps, d),
    };
    let Ok(body) = serde_json::from_slice::<DeclineBody>(&body) else {
        return refusal(
            StatusCode::BAD_REQUEST,
            "bad_request",
            "Запрос составлен неверно",
        )
        .reply();
    };
    let at = (deps.clock)();
    let canon = &who.canon;
    let chain = match chain::verified(canon) {
        Ok(chain) => chain,
        Err(b) => return broken_reply(&b),
    };
    let id = body.release_id.clone();
    let fail = |r: Refusal| {
        note(&deps, canon, Some(&who.user.id), Some(&id), r.code);
        r.reply()
    };
    let (_, hash) = match release::load(canon, &id) {
        Ok(found) => found,
        Err(f) => return fail(fault(f)),
    };
    if body.sha256 != hash {
        return fail(hash_mismatch());
    }
    let active = match read_active(canon) {
        Ok(active) => active,
        Err(r) => return fail(r),
    };
    if body.expected_active != active_id(&active) {
        return fail(stale_active());
    }
    if is_file(canon, &approval_of(&id)) {
        return fail(refusal(
            StatusCode::CONFLICT,
            "already_approved",
            "Выпуск уже утверждён",
        ));
    }
    let declined_file = format!("declines/{id}.json");
    let record_of = |line: &chain::Line, anchor: chain::Anchor| {
        json!({
            "release_id": id, "sha256": hash, "declined_by": line.principal_id, "declined_at": line.at,
            "decision": "declined", "history_line": anchor,
        })
    };
    let store = |record: &Value| -> io::Result<()> {
        canon.write(
            &declined_file,
            &serde_json::to_vec_pretty(record).map_err(io::Error::other)?,
            RECORD_MODE,
        )
    };
    if let Some(line) = last_decision(&chain, &id).filter(|l| l.kind == "decline") {
        // The same decline again writes no new link; a record a crash left unwritten is written now.
        if !is_file(canon, &declined_file)
            && let Some(anchor) = chain.anchor(line.seq)
        {
            let _ = store(&record_of(line, anchor));
        }
        return Json(json!({ "decline": line, "already": true })).into_response();
    }
    match chain::append(
        canon,
        at,
        Entry {
            kind: "decline",
            release_id: Some(id.clone()),
            sha256: Some(hash.clone()),
            principal_id: Some(who.user.id.clone()),
            expected_active: active_id(&active),
            ..Entry::default()
        },
    ) {
        Ok((line, anchor)) => {
            if store(&record_of(&line, anchor)).is_err() {
                return refusal(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "write_failed",
                    "Не удалось записать отклонение",
                )
                .reply();
            }
            Json(json!({ "decline": line, "already": false })).into_response()
        }
        Err(b) => broken_reply(&b),
    }
}

#[cfg(test)]
#[path = "../tests/tests.rs"]
mod tests;
