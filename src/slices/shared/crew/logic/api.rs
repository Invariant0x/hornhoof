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

/// What the assignment route asks of the fleet, on behalf of the person it asks for (the machines slice answers; the tests give a fixed fleet).
#[derive(Clone)]
struct FleetLookup(Arc<AskFound>);
type AskFound = dyn Fn(&Principal, &str) -> Option<super::document::Found> + Send + Sync;
impl FleetLookup {
    fn live() -> Self {
        Self(Arc::new(super::document::ask_fleet))
    }
}

/// What `GET /assign` asks of the fleet: every machine, on behalf of the person it asks for (the tests give a fixed fleet).
#[derive(Clone)]
struct FleetList(Arc<AskList>);
type AskList = dyn Fn(&Principal) -> Option<Vec<super::document::Listed>> + Send + Sync;
impl FleetList {
    fn live() -> Self {
        Self(Arc::new(super::document::list_fleet))
    }
}

pub(super) fn router() -> Router {
    routes(live())
        .layer(Extension(FleetLookup::live()))
        .layer(Extension(FleetList::live()))
}
fn routes(ports: Ports) -> Router {
    Router::new()
        .route("/", get(capabilities))
        .route("/exclude", post(exclude))
        .route("/reset-memory", post(decisions::reset))
        .route("/assign", post(assign).get(machines))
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

/// Held while the set of excluded members is read and published.
static PUBLISHING: std::sync::Mutex<()> = std::sync::Mutex::new(());

async fn exclude(
    State(ports): State<Ports>,
    Extension(access): Extension<Access>,
    body: Result<Json<Request>, JsonRejection>,
) -> Result<Json<Value>, Failure> {
    let Some(user) = access.user.as_ref().filter(|u| u.owner && !access.external) else {
        return Err(fail(
            StatusCode::FORBIDDEN,
            "Исключить из команды может только владелец",
        ));
    };
    let Json(body) = body.map_err(|_| fail(StatusCode::BAD_REQUEST, "Неверный запрос"))?;
    if !sound(&body.member_id) || !sound(&body.request_id) {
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
    let (done, already) = match plan(&read()?, &body.member_id, user)? {
        Plan::Already(done) => (done, true),
        Plan::Set => {
            let mark = json!({"at": (ports.now)(), "by": user.id});
            let edit = |current: &Value| -> Option<Value> {
                // Re-checked against the fresh value: a repeat or a lost race changes nothing.
                if !matches!(plan(current, &body.member_id, user), Ok(Plan::Set)) {
                    return None;
                }
                let mut next = current.clone();
                let member = next["members"]
                    .as_array_mut()?
                    .iter_mut()
                    .find(|m| m["id"] == body.member_id)?;
                member["excluded"] = mark.clone();
                member.as_object_mut()?.remove("memoryVotes");
                Some(next)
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Assignment {
    member_id: String,
    /// The 64-hex id of a machine of the fleet, or null: back on `local`.
    machine_id: Option<String>,
    request_id: String,
}
enum Assigned {
    /// The agent is where the request puts her: nothing to write.
    Already(Option<String>),
    /// The record with her there, and what the fleet said of the machine (once, to this route).
    Set(Value, Option<super::document::Found>),
}
/// The subscription an agent of the record is bound to, when the record has it.
fn subscription_of<'a>(doc: &'a Value, agent: &Value) -> Option<&'a Value> {
    let id = agent["subscriptionId"].as_str()?;
    doc["subscriptions"]
        .as_array()?
        .iter()
        .find(|s| s["id"] == id)
}
/// The route works only with agents on a `local` subscription: one on a subscription of another computer is where that computer is.
fn on_local(doc: &Value, agent: &Value) -> bool {
    subscription_of(doc, agent).is_some_and(|s| s["machineId"] == "local")
}
/// The machine of the fleet an agent is on in the record: a 64-hex `machineId` of an agent on a `local` subscription; none for `local`,
/// none at all, an agent on a subscription of another computer and an agent that is not there.
fn machine_of(doc: &Value, member: &str) -> Option<String> {
    let agent = doc["members"]
        .as_array()?
        .iter()
        .find(|m| m["id"] == member)?;
    if !on_local(doc, agent) {
        return None;
    }
    agent["machineId"]
        .as_str()
        .filter(|id| super::document::is_machine_id(id))
        .map(str::to_owned)
}
/// A person of the crew: a member of the record by the id of the person who signed in.
fn of_the_crew(doc: &Value, user: &Principal) -> bool {
    doc["members"]
        .as_array()
        .is_some_and(|rows| rows.iter().any(|m| m["id"] == user.id))
}

/// What the request may do with the record as it is now: who may, and what the target must be. The right is the one to edit an agent in
/// the crew: the owner of the project (403 for anybody else, the owner of the machine too). Then the agent, where she sits, the machine.
fn assignment(
    doc: &Value,
    body: &Assignment,
    user: &Principal,
    fleet: &FleetLookup,
) -> Result<Assigned, Failure> {
    let ask = |id: &str| (fleet.0)(user, id);
    let member = doc["members"]
        .as_array()
        .and_then(|rows| rows.iter().find(|m| m["id"] == body.member_id));
    if !user.owner {
        return Err(fail(StatusCode::FORBIDDEN, "denied"));
    }
    let agent = member.ok_or_else(|| fail(StatusCode::NOT_FOUND, "member-not-found"))?;
    if agent["kind"] != "agent" {
        return Err(fail(StatusCode::BAD_REQUEST, "not-an-agent"));
    }
    if agent.get("excluded").is_some_and(Value::is_object) {
        return Err(fail(StatusCode::CONFLICT, "excluded"));
    }
    // One without a subscription cannot be put on a machine (409), but the owner
    // may take her off the machine she was left on (none): then it is her own `machineId` that says where she is.
    let subscription = subscription_of(doc, agent);
    if subscription.is_none() && body.machine_id.is_some() {
        return Err(fail(StatusCode::CONFLICT, "no-subscription"));
    }
    let now = match subscription {
        Some(_) => machine_of(doc, &body.member_id),
        None => agent["machineId"]
            .as_str()
            .filter(|id| super::document::is_machine_id(id))
            .map(str::to_owned),
    };
    if now == body.machine_id {
        return Ok(Assigned::Already(now));
    }
    let mut told = None;
    if let Some(machine) = &body.machine_id {
        let found = ask(machine).ok_or_else(|| fail(StatusCode::NOT_FOUND, "machine-not-found"))?;
        if found.revoked {
            return Err(fail(StatusCode::CONFLICT, "revoked"));
        }
        told = Some(found);
    }
    let said = |id: &str| {
        told.clone()
            .filter(|_| body.machine_id.as_deref() == Some(id))
    };
    super::document::assign_in(doc, &body.member_id, body.machine_id.as_deref(), &said)
        .map(|next| Assigned::Set(next, told.clone()))
        .map_err(|_| fail(StatusCode::CONFLICT, "conflict"))
}

/// `POST /assign` `{memberId, machineId | null, requestId}`: puts an agent on a machine of the fleet, or (null) back on `local`. Entry and
/// role first (403), then the body (400), then `assignment` on the record as it is, and again on the fresh value inside the write; the
/// answer is what the record says after the write, so a lost race is never told as done.
async fn assign(
    State(ports): State<Ports>,
    Extension(access): Extension<Access>,
    Extension(fleet): Extension<FleetLookup>,
    body: Result<Json<Assignment>, JsonRejection>,
) -> Result<Json<Value>, Failure> {
    let denied = || fail(StatusCode::FORBIDDEN, "denied");
    let Some(user) = access.user.as_ref().filter(|_| !access.external) else {
        return Err(denied());
    };
    let read = || {
        (ports.read)().ok_or_else(|| {
            fail(
                StatusCode::SERVICE_UNAVAILABLE,
                "Не удалось прочитать экипаж",
            )
        })
    };
    let first = read()?;
    if !user.owner && !of_the_crew(&first, user) {
        return Err(denied());
    }
    let Json(body) = body.map_err(|_| fail(StatusCode::BAD_REQUEST, "Неверный запрос"))?;
    if !sound(&body.member_id)
        || !sound(&body.request_id)
        || body
            .machine_id
            .as_deref()
            .is_some_and(|id| !super::document::is_machine_id(id))
    {
        return Err(fail(StatusCode::BAD_REQUEST, "Неверный запрос"));
    }
    let (machine, already) = match assignment(&first, &body, user, &fleet)? {
        Assigned::Already(machine) => (machine, true),
        Assigned::Set(_, found) => {
            let edit = |current: &Value| match assignment(current, &body, user, &fleet) {
                Ok(Assigned::Set(next, _)) => Some(next),
                _ => None,
            };
            let expected = super::document::Expected {
                member: body.member_id.clone(),
                machine: body.machine_id.clone(),
                found,
            };
            // The rule runs on this thread inside the guard: nothing is awaited between the guard and the end of the write.
            super::document::allow_assignment(expected, || (ports.commit)(user, &edit))
                .map_err(|(status, text)| fail(status, &text))?;
            let machine = machine_of(&read()?, &body.member_id);
            if machine != body.machine_id {
                return Err(fail(StatusCode::CONFLICT, "conflict"));
            }
            (machine, false)
        }
    };
    Ok(Json(
        json!({"memberId": body.member_id, "machineId": machine, "already": already}),
    ))
}

/// `GET /assign` `{machines: [{id, name, ownerId, revoked}]}`: the machines of the fleet an agent may be put on, for the owner of the
/// project alone (not external); the ended ones are in it, marked. The crew record is not written and no lock of the documents is taken.
async fn machines(
    Extension(access): Extension<Access>,
    Extension(fleet): Extension<FleetList>,
) -> Result<Json<Value>, Failure> {
    let Some(user) = access.user.as_ref().filter(|u| u.owner && !access.external) else {
        return Err(fail(StatusCode::FORBIDDEN, "denied"));
    };
    // A fleet that cannot be asked is not an empty one: the owner is told, and the server is not offered as the only place.
    let Some(listed) = (fleet.0)(user) else {
        return Err(fail(StatusCode::SERVICE_UNAVAILABLE, "fleet-unavailable"));
    };
    let machines: Vec<Value> = listed
        .into_iter()
        .map(|machine| {
            json!({"id": machine.id, "name": machine.name, "ownerId": machine.owner, "revoked": machine.revoked})
        })
        .collect();
    Ok(Json(json!({"machines": machines})))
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
                {"id": "ada", "kind": "agent", "name": "Ada", "role": "Analyst", "subscriptionId": "s1"}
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
            send("ada", who(true, true)).await.unwrap().status(),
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
        assert_eq!(call(&h, who(true, true), "ada", "r1").await.0, 403);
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

#[cfg(test)]
#[path = "../tests/assign_tests.rs"]
mod assign_tests;

#[cfg(test)]
#[path = "../tests/assign_list_tests.rs"]
mod assign_list_tests;

#[path = "hire.rs"]
pub(super) mod hire;
