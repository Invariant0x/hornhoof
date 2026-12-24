#[path = "decisions.rs"]
pub(super) mod decisions;
#[cfg(test)]
use super::document;
use app_core::access::{Access, Principal};
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, State, rejection::JsonRejection},
    http::StatusCode,
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeSet, sync::Arc};

/// Reads the committed `shared/crew` value.
type Read = Arc<dyn Fn() -> Option<Value> + Send + Sync>;
/// Writes it through the record's own rule (`document::save`) as the given principal.
type Commit = Arc<
    dyn Fn(
            &Principal,
            &dyn Fn(&Value) -> Option<Value>,
        ) -> Result<Option<u64>, (StatusCode, String)>
        + Send
        + Sync,
>;
type Publish = Arc<dyn Fn(BTreeSet<String>) + Send + Sync>;
#[derive(Clone)]
struct Ports {
    read: Read,
    commit: Commit,
    publish: Publish,
    now: Arc<dyn Fn() -> u64 + Send + Sync>,
}

fn live() -> Ports {
    Ports {
        read: Arc::new(|| {
            app_platform::documents::read_records(&[KEY]).and_then(|r| r.values.get(KEY).cloned())
        }),
        commit: Arc::new(|user, edit| app_platform::documents::commit_as(KEY, user, edit)),
        publish: Arc::new(app_core::exclusion::publish_excluded),
        now: Arc::new(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(1, |d| d.as_millis() as u64)
                .max(1)
        }),
    }
}
const KEY: &str = "shared/crew";

pub(super) fn router() -> Router {
    routes(live())
}
fn routes(ports: Ports) -> Router {
    Router::new()
        .route("/", get(capabilities))
        .route("/exclude", post(exclude))
        .route("/reset-memory", post(decisions::reset))
        .layer(DefaultBodyLimit::max(2048))
        .with_state(ports)
}

/// The ids of every excluded member of a crew document.
pub(super) fn excluded_ids(value: &Value) -> BTreeSet<String> {
    value["members"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m.get("excluded").is_some_and(Value::is_object))
        .filter_map(|m| m["id"].as_str().map(str::to_owned))
        .collect()
}
/// At boot: the stored record is the truth, other slices mirror it through `app_core::exclusion`.
/// Whether the record was read.
pub(super) fn publish_stored() -> bool {
    if let Some(records) = app_platform::documents::read_records(&[KEY]) {
        let ids = records
            .values
            .get(KEY)
            .map(excluded_ids)
            .unwrap_or_default();
        if let Some(crew) = records.values.get(KEY) {
            decisions::publish(crew);
        }
        app_core::exclusion::publish_excluded(ids);
        return true;
    }
    false
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Request {
    member_id: String,
    request_id: String,
    /// F76: the next first officer, when the first officer is excluded.
    successor: Option<String>,
}
type Failure = (StatusCode, Json<Value>);
fn fail(status: StatusCode, message: &str) -> Failure {
    (status, Json(json!({"error": message})))
}
fn sound(text: &str) -> bool {
    !text.is_empty()
        && text.trim() == text
        && text.len() <= 96
        && !text.chars().any(char::is_control)
}
enum Plan {
    Already(Value),
    Set,
}
fn plan(old: &Value, member: &str, owner: &Principal) -> Result<Plan, Failure> {
    let row = old["members"]
        .as_array()
        .and_then(|rows| rows.iter().find(|m| m["id"] == member))
        .ok_or_else(|| fail(StatusCode::NOT_FOUND, "Участник не найден"))?;
    if let Some(done) = row.get("excluded").filter(|e| e.is_object()) {
        return Ok(Plan::Already(done.clone()));
    }
    if row["kind"] != "agent" || member == owner.id {
        return Err(fail(
            StatusCode::BAD_REQUEST,
            "Исключить из команды можно только агента",
        ));
    }
    Ok(Plan::Set)
}

/// The record with `member` excluded and, for the first officer, `successor` in the place.
fn without(
    old: &Value,
    member: &str,
    mark: &Value,
    successor: Option<&str>,
) -> Result<Value, String> {
    let mut next = old.clone();
    if let Some(row) = next["members"]
        .as_array_mut()
        .into_iter()
        .flatten()
        .find(|m| m["id"] == member)
        .and_then(Value::as_object_mut)
    {
        row.insert("excluded".to_owned(), mark.clone());
        row.remove("memoryVotes");
    }
    super::document::officer::succeed(old, &mut next, member, successor)?;
    Ok(next)
}

/// Held while the set of excluded members is read and published.
static PUBLISHING: std::sync::Mutex<()> = std::sync::Mutex::new(());

async fn exclude(
    State(ports): State<Ports>,
    Extension(access): Extension<Access>,
    body: Result<Json<Request>, JsonRejection>,
) -> Result<Json<Value>, Failure> {
    let Ok(user) = &app_platform::access::captain(Some(Extension(access.clone()))) else {
        return Err(fail(
            StatusCode::FORBIDDEN,
            "Исключить из команды может только владелец",
        ));
    };
    let Json(body) = body.map_err(|_| fail(StatusCode::BAD_REQUEST, "Неверный запрос"))?;
    if !sound(&body.member_id)
        || !sound(&body.request_id)
        || body.successor.as_deref().is_some_and(|id| !sound(id))
    {
        return Err(fail(StatusCode::BAD_REQUEST, "Неверный запрос"));
    }
    // The exclusion is not work that starts: it is allowed during a company pause.
    let read = || {
        (ports.read)().ok_or_else(|| {
            fail(
                StatusCode::SERVICE_UNAVAILABLE,
                "Не удалось прочитать экипаж",
            )
        })
    };
    let before = read()?;
    let (done, already) = match plan(&before, &body.member_id, user)? {
        Plan::Already(done) => (done, true),
        Plan::Set => {
            let mark = json!({"at": (ports.now)(), "by": user.id});
            let successor = body.successor.as_deref();
            without(&before, &body.member_id, &mark, successor)
                .map_err(|why| fail(StatusCode::CONFLICT, &why))?;
            let edit = |current: &Value| -> Option<Value> {
                // Re-checked against the fresh value: a repeat or a lost race changes nothing.
                if !matches!(plan(current, &body.member_id, user), Ok(Plan::Set)) {
                    return None;
                }
                without(current, &body.member_id, &mark, successor).ok()
            };
            super::document::allow_exclusion(|| (ports.commit)(user, &edit))
                .map_err(|(status, text)| fail(status, &text))?;
            match plan(&read()?, &body.member_id, user)? {
                Plan::Already(done) => (done, false),
                Plan::Set => return Err(fail(StatusCode::CONFLICT, "Исключение не записано")),
            }
        }
    };
    // The platform replaces the whole set on publish: the fresh read and the publish go under one lock,
    // so a later exclusion is never overwritten by an earlier one that was slower to publish.
    {
        let _one_at_a_time = PUBLISHING.lock().unwrap_or_else(|e| e.into_inner());
        (ports.publish)(excluded_ids(&read()?));
    }
    Ok(Json(
        json!({"memberId": body.member_id, "excluded": done, "already": already}),
    ))
}

async fn capabilities() -> Json<Value> {
    Json(json!({
        "mode": "installed",
        "providers":super::document::PROVIDERS,
        "confirmedProfileRequired":true,
        "memberKinds": ["human", "agent"],
        "connectionOwner": "human",
        "multipleAssignees": true,
        "machinePriority": ["connection"], "agentAssignmentOnly": true,
        "usage": { "unit": "percentUsed", "periods": ["5h", "7d"], "optional": true }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn describes_shared_installed_connections() {
        let Json(info) = capabilities().await;
        assert_eq!(info["mode"], "installed");
        assert_eq!(info["confirmedProfileRequired"], true);
        assert_eq!(
            info["providers"],
            json!([
                "Claude",
                "Codex",
                "Kimi",
                "GLM",
                "Antigravity",
                "API",
                "Local model"
            ])
        );
        assert_eq!(info["connectionOwner"], "human");
        assert_eq!(info["multipleAssignees"], true);
    }

    use axum::{body::Body, http::Request};
    use std::sync::Mutex;
    use tower::ServiceExt;

    fn crew() -> Value {
        json!({
            "members": [
                {"id": "cap", "kind": "human", "name": "Captain", "role": "Captain"},
                {"id": "guest", "kind": "human", "name": "Guest", "role": "Guest"},
                {"id": "mira", "kind": "agent", "name": "Mira", "role": "Coordinator",
                 "subscriptionId": "s1", "machineId": "m1", "model": "x", "effort": "high", "profile": "p"},
                {"id": "ada", "kind": "agent", "name": "Ada", "role": "Analyst", "subscriptionId": "s1"},
                {"id": "lead", "kind": "agent", "name": "Lead", "role": "Orchestrator"}
            ],
            "machines": [{"id": "m1", "name": "Mac", "platform": "macOS", "online": true, "ownerId": "cap"}],
            "subscriptions": [{"id": "s1", "name": "Main", "provider": "Claude", "ownerId": "cap", "machineId": "m1", "profileId": "p1", "enabled": true}]
        })
    }
    struct Harness {
        record: Arc<Mutex<Value>>,
        writes: Arc<Mutex<u32>>,
        published: Arc<Mutex<Vec<BTreeSet<String>>>>,
        app: Router,
    }
    fn harness() -> Harness {
        let record = Arc::new(Mutex::new(crew()));
        let writes = Arc::new(Mutex::new(0));
        let published = Arc::new(Mutex::new(vec![]));
        let (r1, r2, w, p) = (
            record.clone(),
            record.clone(),
            writes.clone(),
            published.clone(),
        );
        let slow = std::sync::atomic::AtomicBool::new(false);
        let ports = Ports {
            read: Arc::new(move || Some(r1.lock().unwrap().clone())),
            commit: Arc::new(move |user, edit| {
                let mut value = r2.lock().unwrap();
                let Some(next) = edit(&value) else {
                    return Ok(None);
                };
                let change = super::document::save(user, &value, next)
                    .map_err(|e| (StatusCode::BAD_REQUEST, e.to_owned()))?;
                *value = change.value;
                *w.lock().unwrap() += 1;
                Ok(Some(2))
            }),
            publish: Arc::new(move |ids| {
                // A slow publish, like a platform that replaces the whole set.
                // Only the first publish is slow, so a later one overtakes it.
                if p.lock().unwrap().is_empty()
                    && !slow.swap(true, std::sync::atomic::Ordering::SeqCst)
                {
                    std::thread::sleep(std::time::Duration::from_millis(200));
                }
                p.lock().unwrap().push(ids)
            }),
            now: Arc::new(|| 1_700_000_000_000),
        };
        Harness {
            record,
            writes,
            published,
            app: routes(ports),
        }
    }
    fn who(owner: bool, external: bool) -> Access {
        Access {
            user: Some(Principal {
                id: if owner { "cap" } else { "guest" }.into(),
                name: "Captain".into(),
                email: "x@example.test".into(),
                owner,
            }),
            external,
            begin: Arc::new(|_| None),
            end: Arc::new(String::new),
        }
    }
    #[tokio::test]
    async fn reset_is_local_explicit_and_stale_tabs_cannot_replace_it() {
        let h = harness();
        let send = |id: &str, access: Access| {
            let mut request = Request::post("/reset-memory")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"memberId":id,"expectedResetAt":0}).to_string(),
                ))
                .unwrap();
            request.extensions_mut().insert(access);
            h.app.clone().oneshot(request)
        };
        assert_eq!(
            send("ada", who(false, false)).await.unwrap().status(),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            send("ada", who(false, true)).await.unwrap().status(),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            send("cap", who(true, false)).await.unwrap().status(),
            StatusCode::BAD_REQUEST
        );
        for _ in 0..2 {
            assert_eq!(
                send("ada", who(true, false)).await.unwrap().status(),
                StatusCode::OK
            );
        }
        assert_eq!(*h.writes.lock().unwrap(), 1);
        let saved = h.record.lock().unwrap().clone();
        let mut stale = crew();
        stale["members"][3]["memoryResetAt"] = json!(1);
        let after = super::document::save(&who(true, false).user.unwrap(), &saved, stale)
            .unwrap()
            .value;
        assert_eq!(after["members"][3]["memoryResetAt"], 1_700_000_000_000_u64);
        assert_eq!(after["members"][2], crew()["members"][2]);
        assert_eq!(after["subscriptions"], crew()["subscriptions"]);
    }

    async fn call(h: &Harness, access: Access, member: &str, request: &str) -> (StatusCode, Value) {
        let mut req = Request::post("/exclude")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"memberId": member, "requestId": request}).to_string(),
            ))
            .unwrap();
        req.extensions_mut().insert(access);
        let res = h.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
            .await
            .unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn two_exclusions_at_once_never_publish_a_smaller_set_last() {
        let h = Arc::new(harness());
        let first = {
            let h = h.clone();
            tokio::spawn(async move { call(&h, who(true, false), "mira", "r1").await.0 })
        };
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        let second = {
            let h = h.clone();
            tokio::spawn(async move { call(&h, who(true, false), "ada", "r2").await.0 })
        };
        assert_eq!(first.await.unwrap(), 200);
        assert_eq!(second.await.unwrap(), 200);
        let published = h.published.lock().unwrap();
        let last = published.last().unwrap();
        assert!(
            last.contains("mira") && last.contains("ada"),
            "last published: {last:?}"
        );
    }

    #[tokio::test]
    async fn only_the_owner_excludes_an_agent_and_the_rest_is_refused() {
        let h = harness();
        assert_eq!(call(&h, who(false, false), "ada", "r1").await.0, 403);
        assert_eq!(call(&h, who(false, true), "ada", "r1").await.0, 403);
        assert_eq!(
            call(&h, who(true, false), "cap", "r1").await.0,
            400,
            "the captain stays"
        );
        assert_eq!(
            call(&h, who(true, false), "guest", "r1").await.0,
            400,
            "people are not excluded"
        );
        assert_eq!(call(&h, who(true, false), "ghost", "r1").await.0, 404);
        assert_eq!(call(&h, who(true, false), "ada", "").await.0, 400);
        assert_eq!(*h.writes.lock().unwrap(), 0);
        assert_eq!(*h.record.lock().unwrap(), crew(), "nothing was touched");
    }

    #[tokio::test]
    async fn exclusion_keeps_every_other_field_and_a_repeat_changes_nothing() {
        let h = harness();
        let (status, first) = call(&h, who(true, false), "mira", "r1").await;
        assert_eq!(status, 200);
        assert_eq!(first["already"], false);
        let mut expected = crew();
        expected["members"][2]["excluded"] = json!({"at": 1_700_000_000_000u64, "by": "cap"});
        assert_eq!(
            *h.record.lock().unwrap(),
            expected,
            "only `excluded` was added"
        );
        let (status, again) = call(&h, who(true, false), "mira", "r2").await;
        assert_eq!(status, 200);
        assert_eq!(again["already"], true);
        assert_eq!(again["excluded"], first["excluded"]);
        assert_eq!(*h.writes.lock().unwrap(), 1, "no second write");
        assert!(
            h.published
                .lock()
                .unwrap()
                .iter()
                .all(|set| *set == BTreeSet::from(["mira".to_owned()]))
        );
        assert_eq!(h.published.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn the_first_officer_goes_only_with_the_next_one_appointed() {
        let h = harness();
        h.record.lock().unwrap()["members"][3]["managerId"] = json!("lead");
        h.record.lock().unwrap()["members"].as_array_mut().unwrap().push(
            json!({"id": "tess", "kind": "agent", "name": "Tess", "role": "Tester", "managerId": "lead"}),
        );
        h.record.lock().unwrap()["members"][3]
            .as_object_mut()
            .unwrap()
            .remove("skills");
        let send = |successor: Option<&str>| {
            let mut body = json!({"memberId": "lead", "requestId": "r1"});
            if let Some(id) = successor {
                body["successor"] = json!(id);
            }
            let mut request = Request::post("/exclude")
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap();
            request.extensions_mut().insert(who(true, false));
            h.app.clone().oneshot(request)
        };
        for none in [None, Some("lead"), Some("guest"), Some("ghost")] {
            assert_eq!(send(none).await.unwrap().status(), StatusCode::CONFLICT);
        }
        assert_eq!(*h.writes.lock().unwrap(), 0);
        assert_eq!(send(Some("ada")).await.unwrap().status(), StatusCode::OK);
        assert_eq!(*h.writes.lock().unwrap(), 1);
        let saved = h.record.lock().unwrap().clone();
        assert!(saved["members"][4]["excluded"].is_object());
        assert_eq!(saved["members"][3]["role"], "Orchestrator");
        assert!(super::document::officer::is_first(&saved, "ada"));
        assert!(saved["members"][3].get("managerId").is_none());
        assert_eq!(saved["members"][5]["managerId"], "ada");
        assert_eq!(saved["members"][3]["profiles"], json!(["coordination"]));
        assert_eq!(saved["members"][3]["skills"], json!(["mission-dialogue"]));
    }

    #[tokio::test]
    async fn a_company_pause_does_not_block_the_exclusion() {
        let _pause = app_platform::work::pause_test_guard().await;
        app_core::pause::set(true);
        let h = harness();
        let status = call(&h, who(true, false), "ada", "r1").await.0;
        app_core::pause::set(false);
        assert_eq!(status, 200);
        assert_eq!(*h.writes.lock().unwrap(), 1);
    }

    #[test]
    fn a_stale_tab_neither_restores_changes_nor_drops_an_excluded_member() {
        let owner = Principal {
            id: "cap".into(),
            name: "N".into(),
            email: String::new(),
            owner: true,
        };
        let mut stored = crew();
        stored["members"][2]["excluded"] = json!({"at": 5, "by": "cap"});
        // An old tab saves its edit of the card; it has no `excluded`.
        let mut stale = crew();
        stale["members"][2]["role"] = json!("Navigator");
        let saved = super::document::save(&owner, &stored, stale).unwrap().value;
        assert_eq!(
            saved["members"][2]["excluded"],
            json!({"at": 5, "by": "cap"})
        );
        assert_eq!(saved["members"][2]["role"], "Navigator");
        assert_eq!(excluded_ids(&saved), BTreeSet::from(["mira".to_owned()]));
        // Clearing or changing it, dropping the member, or setting it by an ordinary write: refused.
        let mut cleared = stored.clone();
        cleared["members"][2]["excluded"] = Value::Null;
        assert!(super::document::save(&owner, &stored, cleared).is_err());
        let mut changed = stored.clone();
        changed["members"][2]["excluded"] = json!({"at": 6, "by": "cap"});
        assert!(super::document::save(&owner, &stored, changed).is_err());
        let mut dropped = stored.clone();
        dropped["members"].as_array_mut().unwrap().remove(2);
        assert!(super::document::save(&owner, &stored, dropped).is_err());
        let mut sneaky = crew();
        sneaky["members"][3]["excluded"] = json!({"at": 6, "by": "cap"});
        assert!(super::document::save(&owner, &crew(), sneaky).is_err());
    }

    #[test]
    fn a_restart_publishes_the_stored_set() {
        let mut stored = crew();
        stored["members"][3]["excluded"] = json!({"at": 7, "by": "cap"});
        assert_eq!(excluded_ids(&stored), BTreeSet::from(["ada".to_owned()]));
        assert!(excluded_ids(&crew()).is_empty());
        assert!(excluded_ids(&Value::Null).is_empty());
    }
}

#[path = "hire.rs"]
pub(super) mod hire;
