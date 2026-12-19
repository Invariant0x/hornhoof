//! Versioned single-installation records. A slice validates its own input,
//! owns its own key and can publish one-time rewards. A single atomic write
//! commits the revision and the material ledger, including on a quota error.
use crate::storage::Store;
use app_core::access::{Access, Principal};
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::put,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Mutex,
};

const PATH: &str = "state/project.json";
const COMMIT_ATTEMPTS: usize = 8;
static LOCK: Mutex<()> = Mutex::new(());

#[derive(Default, Serialize, Deserialize)]
struct Document {
    revision: u64,
    value: Value,
    #[serde(default)]
    grants: BTreeMap<String, u32>,
    #[serde(default)]
    spent: u32,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    milestones: BTreeSet<String>,
}
#[derive(Default, Serialize, Deserialize)]
struct Project {
    revision: u64,
    records: BTreeMap<String, Document>,
}
impl Project {
    fn milestones(&self) -> usize {
        self.records.values().map(|doc| doc.milestones.len()).sum()
    }
    // Compare an editor's inventory with the last committed build, never with a client balance.
    fn modules(&self) -> BTreeSet<u8> {
        crate::catalog::get().ship_modules(&self.view())
    }
    fn view(&self) -> crate::facts::View<'_> {
        crate::facts::View::new(
            self.records
                .iter()
                .map(|(id, doc)| (id.as_str(), &doc.value)),
        )
    }
    fn balance(&self) -> Option<u32> {
        let mut credit = 0u32;
        let mut cost = 0u32;
        for doc in self.records.values() {
            for amount in doc.grants.values() {
                credit = credit.checked_add(*amount)?;
            }
            cost = cost.checked_add(doc.spent)?;
        }
        credit.checked_sub(cost)
    }
}
#[derive(Default)]
pub struct Change {
    pub value: Value,
    pub grants: Vec<(String, u32)>,
    pub cost: u32,
    pub milestones: Vec<String>,
    pub min_milestones: usize,
    pub expected_modules: Option<BTreeSet<u8>>,
}
impl Change {
    pub fn set(value: Value) -> Self {
        Self {
            value,
            ..Self::default()
        }
    }
}
pub type Rule = fn(&Principal, &Value, Value) -> Result<Change, &'static str>;
#[derive(Clone, Copy)]
struct Record {
    key: &'static str,
    rule: Rule,
}
pub fn resource(key: &'static str, rule: Rule) -> Router {
    Router::new()
        .route("/state", put(change))
        .layer(DefaultBodyLimit::max(2_000_000))
        .with_state(Record { key, rule })
}

type Failure = (StatusCode, Json<Value>);
fn fail(status: StatusCode, message: &str) -> Failure {
    (status, Json(json!({"error":message})))
}
fn unavailable() -> Failure {
    fail(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Не удалось прочитать состояние проекта",
    )
}
fn read(store: &Store) -> Result<Project, Failure> {
    store
        .read_json(PATH)
        .map(Option::unwrap_or_default)
        .map_err(|_| unavailable())
}

/// Operational view of the current project. Excludes prompts, transcripts,
/// connection details, account records, attachments and private documents.
#[allow(dead_code)]
pub fn working_set() -> Option<Value> {
    working_set_from(&Store::configured())
}

#[allow(dead_code)]
fn working_set_from(store: &Store) -> Option<Value> {
    let project = read(store).ok()?;
    let view = project.view();
    let mut set = crate::catalog::get().working_set(&view)?;
    set["revision"] = json!(project.revision);
    Some(set)
}

/// Principals whose id starts with this prefix act for a crew member inside a
/// server worker. HTTP sessions never carry it: `change` and `transaction`
/// reject such ids, so only in-process callers of [`commit_as`] can use it.
pub const CREW_PREFIX: &str = "crew:";

/// The crew member a worker acts for, if this principal is a crew actor.
pub fn crew_actor(user: &Principal) -> Option<&str> {
    user.id
        .strip_prefix(CREW_PREFIX)
        .filter(|id| !id.is_empty())
}

/// A non-owner principal for a crew member acting through a world worker.
pub fn crew_principal(member_id: &str, name: &str) -> Principal {
    Principal {
        id: format!("{CREW_PREFIX}{member_id}"),
        name: name.to_owned(),
        email: String::new(),
        owner: false,
    }
}

/// Read-only view of public records for in-process workers.
#[derive(Clone, Debug, Default)]
pub struct Records {
    pub revision: u64,
    pub values: BTreeMap<String, Value>,
    pub revisions: BTreeMap<String, u64>,
    /// Built ship modules as committed by the shipyard (at least the cabin).
    pub modules: BTreeSet<u8>,
}

/// Values of the requested public records. Private records are never returned.
pub fn read_records(keys: &[&str]) -> Option<Records> {
    read_records_from(&Store::configured(), keys)
}

fn read_records_from(store: &Store, keys: &[&str]) -> Option<Records> {
    let project = read(store).ok()?;
    let mut values = BTreeMap::new();
    let mut revisions = BTreeMap::new();
    for key in keys {
        if is_private_record(key) {
            continue;
        }
        if let Some(doc) = project.records.get(*key) {
            values.insert((*key).to_owned(), doc.value.clone());
            revisions.insert((*key).to_owned(), doc.revision);
        }
    }
    Some(Records {
        revision: project.revision,
        values,
        revisions,
        modules: project.modules(),
    })
}

/// Change one record on behalf of `user` through that record's own rule
/// (`document.rs` of the owning slice). `edit` receives the committed value and
/// returns the proposed value, or `None` for no change. The owning slice still
/// validates the transition, rights and ship inventory; a concurrent revision
/// conflict is retried against the fresh value up to a bounded limit. Returns
/// the new revision, if written.
pub fn commit_as(
    key: &str,
    user: &Principal,
    edit: impl Fn(&Value) -> Option<Value>,
) -> Result<Option<u64>, (StatusCode, String)> {
    commit_as_in(&Store::configured(), key, user, edit)
}

fn commit_as_in(
    store: &Store,
    key: &str,
    user: &Principal,
    edit: impl Fn(&Value) -> Option<Value>,
) -> Result<Option<u64>, (StatusCode, String)> {
    let (key, rule) = crate::catalog::get()
        .document_rule(key)
        .ok_or_else(|| (StatusCode::BAD_REQUEST, "Неизвестный документ".to_owned()))?;
    commit_with(store, Record { key, rule }, user, edit)
}

fn commit_with(
    store: &Store,
    record: Record,
    user: &Principal,
    edit: impl Fn(&Value) -> Option<Value>,
) -> Result<Option<u64>, (StatusCode, String)> {
    let text = |(status, Json(body)): Failure| {
        (
            status,
            body["error"].as_str().unwrap_or_default().to_owned(),
        )
    };
    for attempt in 0..COMMIT_ATTEMPTS {
        let project = read(store).map_err(text)?;
        let (revision, value) = project
            .records
            .get(record.key)
            .map(|doc| (doc.revision, doc.value.clone()))
            .unwrap_or((0, Value::Null));
        let Some(next) = edit(&value) else {
            return Ok(None);
        };
        match apply_checked(
            store,
            vec![(
                record,
                Update {
                    revision,
                    value: next,
                },
            )],
            user,
        ) {
            Ok(receipt) => return Ok(receipt.revisions.get(record.key).copied()),
            Err(ApplyError::RevisionConflict(_)) if attempt + 1 < COMMIT_ATTEMPTS => continue,
            Err(err) => return Err(text(err.into_failure())),
        }
    }
    Err((
        StatusCode::CONFLICT,
        "Данные обновлены другим участником.".to_owned(),
    ))
}

/// Private in-process snapshot of crew bindings for `crate::work::Dispatch`.
/// Excludes credentials, vault records, transcripts, and unrelated slices.
#[derive(Clone, Debug)]
pub struct CrewSnapshot {
    pub members: Vec<Value>,
    pub subscriptions: Vec<Value>,
    pub locale: Option<String>,
}

pub fn ship_modules(store: &Store) -> BTreeSet<u8> {
    store
        .read_json::<Project>(PATH)
        .ok()
        .flatten()
        .map(|project| project.modules())
        .unwrap_or_else(|| BTreeSet::from([1]))
}

pub fn crew_snapshot(store: &Store) -> Result<Option<CrewSnapshot>, StatusCode> {
    let project: Option<Project> = store
        .read_json(PATH)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(project.and_then(|project| crate::catalog::get().crew_view(&project.view())))
}

fn is_private_record(id: &str) -> bool {
    crate::catalog::get().is_private(id)
}

fn snapshot_from(store: &Store, since: Option<u64>) -> Result<Option<Value>, Failure> {
    let project = read(store)?;
    if since == Some(project.revision) {
        return Ok(None);
    }
    let records: BTreeMap<_, _> = project
        .records
        .iter()
        .filter(|(id, _)| !is_private_record(id))
        .map(|(id, doc)| (id, json!({"revision":doc.revision,"value":doc.value})))
        .collect();
    Ok(Some(json!({
        "revision": project.revision,
        "records": records,
        "credits": project.balance().unwrap_or(0),
        "milestones": project.milestones()
    })))
}

#[derive(Deserialize)]
pub struct Cursor {
    since: Option<u64>,
}
pub async fn snapshot(Query(query): Query<Cursor>) -> Result<Response, Failure> {
    tokio::task::spawn_blocking(
        move || match snapshot_from(&Store::configured(), query.since)? {
            None => Ok(StatusCode::NO_CONTENT.into_response()),
            Some(body) => Ok(Json(body).into_response()),
        },
    )
    .await
    .map_err(|_| unavailable())?
}
#[derive(Deserialize)]
pub struct Update {
    revision: u64,
    value: Value,
}
#[derive(Serialize)]
struct Receipt {
    revisions: BTreeMap<&'static str, u64>,
    credits: u32,
    milestones: usize,
}

async fn change(
    State(record): State<Record>,
    Extension(access): Extension<Access>,
    Json(update): Json<Update>,
) -> Result<Json<Value>, Failure> {
    let user = access
        .user
        .filter(|user| crew_actor(user).is_none())
        .ok_or_else(|| fail(StatusCode::UNAUTHORIZED, "Войдите в проект"))?;
    let receipt = tokio::task::spawn_blocking(move || {
        apply(&Store::configured(), vec![(record, update)], &user)
    })
    .await
    .map_err(|_| unavailable())??;
    Ok(Json(
        json!({"revision":receipt.revisions[record.key],"credits":receipt.credits,"milestones":receipt.milestones}),
    ))
}

/// No in-process requests, no calls across slices. Each participating
/// directory supplies a pure validator through the feature build convention.
pub async fn transaction(
    Extension(access): Extension<Access>,
    Json(updates): Json<BTreeMap<String, Update>>,
) -> Result<Response, Failure> {
    let owner = access
        .user
        .filter(|user| user.owner && crew_actor(user).is_none())
        .ok_or_else(|| fail(StatusCode::FORBIDDEN, "Только для владельца"))?;
    if updates.is_empty() {
        return Err(fail(StatusCode::BAD_REQUEST, "Нет данных для сохранения"));
    }
    let mut batch = Vec::new();
    for (id, update) in updates {
        let (key, rule) = crate::catalog::get()
            .document_rule(&id)
            .ok_or_else(|| fail(StatusCode::BAD_REQUEST, "Неизвестный документ"))?;
        batch.push((Record { key, rule }, update));
    }
    let receipt = tokio::task::spawn_blocking(move || apply(&Store::configured(), batch, &owner))
        .await
        .map_err(|_| unavailable())??;
    Ok(Json(receipt).into_response())
}

enum ApplyError {
    RevisionConflict(Failure),
    Other(Failure),
}

impl ApplyError {
    fn into_failure(self) -> Failure {
        match self {
            Self::RevisionConflict(failure) | Self::Other(failure) => failure,
        }
    }
}

fn apply(
    store: &Store,
    batch: Vec<(Record, Update)>,
    user: &Principal,
) -> Result<Receipt, Failure> {
    apply_checked(store, batch, user).map_err(ApplyError::into_failure)
}

fn apply_checked(
    store: &Store,
    batch: Vec<(Record, Update)>,
    user: &Principal,
) -> Result<Receipt, ApplyError> {
    let _lock = LOCK.lock().unwrap_or_else(|poisoned| {
        LOCK.clear_poison();
        poisoned.into_inner()
    });
    let mut project = read(store).map_err(ApplyError::Other)?;
    let mut revisions = BTreeMap::new();
    let mut minimum = 0usize;
    let mut expected = Vec::new();
    for (record, update) in batch {
        let doc = project.records.entry(record.key.to_owned()).or_default();
        if doc.revision != update.revision {
            return Err(ApplyError::RevisionConflict(fail(
                StatusCode::CONFLICT,
                "Данные обновлены другим участником. Проверьте изменения.",
            )));
        }
        let next = (record.rule)(user, &doc.value, update.value)
            .map_err(|text| ApplyError::Other(fail(StatusCode::UNPROCESSABLE_ENTITY, text)))?;
        minimum = minimum.max(next.min_milestones);
        expected.extend(next.expected_modules);
        doc.milestones.extend(next.milestones);
        for (id, amount) in next.grants {
            let entry = doc.grants.entry(id).or_insert(0);
            *entry = amount.max(*entry);
        }
        doc.spent = doc
            .spent
            .checked_add(next.cost)
            .ok_or_else(|| ApplyError::Other(unavailable()))?;
        doc.value = next.value;
        doc.revision += 1;
        revisions.insert(record.key, doc.revision);
    }
    let milestones = project.milestones();
    if minimum > milestones {
        return Err(ApplyError::Other(fail(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Complete more objectives to unlock this module.",
        )));
    }
    if expected.iter().any(|modules| *modules != project.modules()) {
        return Err(ApplyError::Other(fail(
            StatusCode::CONFLICT,
            "The ship has changed. Reopen the layout.",
        )));
    }
    let credits = project.balance().ok_or_else(|| {
        ApplyError::Other(fail(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Недостаточно материалов",
        ))
    })?;
    project.revision += 1;
    store.write_json(PATH, &project).map_err(|_| {
        ApplyError::Other(fail(
            StatusCode::INSUFFICIENT_STORAGE,
            "Не удалось сохранить проект. Проверьте свободное место.",
        ))
    })?;
    Ok(Receipt {
        revisions,
        credits,
        milestones,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
    };

    static SEQ: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        dir: PathBuf,
    }

    impl TempDir {
        fn new() -> Self {
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let dir =
                std::env::temp_dir().join(format!("hornhoof-docs-test-{}-{n}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            Self { dir }
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn snapshot_and_working_set_exclude_private_material_and_do_not_create_dir() {
        let fresh = TempDir::new();
        let store = Store::new(fresh.dir.clone(), 4 * 1024 * 1024);
        assert!(snapshot_from(&store, None).unwrap().is_some());
        assert!(working_set_from(&store).is_none());
        assert!(crew_snapshot(&store).unwrap().is_none());
        assert!(
            !fresh.dir.exists(),
            "reading fresh store must not create dir"
        );

        store
            .write_json(
                "state/installation.json",
                &json!({"id": "b".repeat(64), "secret": "never-leak"}),
            )
            .unwrap();
        store
            .write_json(
                PATH,
                &json!({
                    "revision": 3,
                    "records": {
                        "workspace/crew": {
                            "revision": 2,
                            "value": {
                                "members": [{
                                    "id": "a1",
                                    "name": "Mira",
                                    "role": "Officer",
                                    "kind": "agent",
                                    "subscriptionId": "s1",
                                    "prompt": "Secret prompt",
                                    "skills": ["ops-work-planning", "custom-1"],
                                    "customSkills": [{"id": "custom-1", "label": "Check", "instruction": "Verify"}],
                                    "photo": "data:image/png;base64,AAA",
                                    "token": "bad-secret"
                                }],
                                "subscriptions": [{
                                    "id": "s1",
                                    "profileId": "prof-1",
                                    "provider": "Codex",
                                    "ownerId": "owner-1",
                                    "machineId": "local",
                                    "enabled": true,
                                    "limits": {"week": 10}
                                }],
                                "machines": [{"id": "local", "online": true}]
                            },
                            "grants": {"task-1": 100},
                            "spent": 25
                        },
                        "workspace/vault": {
                            "revision": 1,
                            "value": {"ciphertext": "private-vault-blob"}
                        },
                        "workspace/membership": {
                            "revision": 1,
                            "value": {"inviteCode": "private-invite"}
                        }
                    }
                }),
            )
            .unwrap();

        let snap = snapshot_from(&store, None).unwrap().unwrap();
        assert_eq!(snap["revision"], 3);
        assert_eq!(snap["credits"], 75);
        assert!(snap["records"].get("workspace/crew").is_some());
        assert!(snap["records"].get("workspace/vault").is_none());
        assert!(snap["records"].get("workspace/membership").is_none());
        assert!(snap["records"]["workspace/crew"].get("grants").is_none());
        assert!(snap["records"]["workspace/crew"].get("spent").is_none());
        let serialized = snap.to_string();
        assert!(!serialized.contains("private-vault-blob"));
        assert!(!serialized.contains("private-invite"));
        assert!(!serialized.contains("never-leak"));
        assert!(snapshot_from(&store, Some(3)).unwrap().is_none());

        let ws = working_set_from(&store).unwrap();
        let ws_text = ws.to_string();
        assert!(!ws_text.contains("Secret prompt"));
        assert!(!ws_text.contains("customSkills"));
        assert!(!ws_text.contains("prof-1"));
        assert!(!ws_text.contains("bad-secret"));
        assert!(!ws_text.contains("data:image/png"));

        let crew = crew_snapshot(&store).unwrap().unwrap();
        assert_eq!(crew.members.len(), 1);
        assert_eq!(crew.members[0]["customSkills"][0]["id"], "custom-1");
        assert!(crew.members[0].get("photo").is_none());
        assert!(crew.members[0].get("token").is_none());
        assert!(crew.subscriptions[0].get("limits").is_none());
    }

    fn guarded(user: &Principal, old: &Value, value: Value) -> Result<Change, &'static str> {
        if value["n"].as_u64().unwrap_or(0) < old["n"].as_u64().unwrap_or(0) {
            return Err("counter cannot go back");
        }
        if crew_actor(user).is_none() && !user.owner {
            return Err("owner or crew only");
        }
        Ok(Change::set(value))
    }

    #[test]
    fn crew_commit_runs_owning_rule_and_records_are_read_only_and_public() {
        let temp = TempDir::new();
        let store = Store::new(temp.dir.clone(), 4 * 1024 * 1024);
        let record = Record {
            key: "worlds/ship/test",
            rule: guarded,
        };
        let crew = crew_principal("a1", "Mira");
        assert_eq!(crew_actor(&crew), Some("a1"));
        assert!(!crew.owner);
        assert_eq!(
            crew_actor(&Principal {
                id: "crew:".into(),
                ..crew.clone()
            }),
            None
        );

        assert_eq!(
            commit_with(&store, record, &crew, |_| Some(json!({"n": 1}))).unwrap(),
            Some(1)
        );
        assert_eq!(commit_with(&store, record, &crew, |_| None).unwrap(), None);
        let refused = commit_with(&store, record, &crew, |_| Some(json!({"n": 0}))).unwrap_err();
        assert_eq!(refused.0, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(refused.1, "counter cannot go back");
        let stranger = Principal {
            id: "u2".into(),
            name: "U".into(),
            email: "".into(),
            owner: false,
        };
        assert!(
            commit_with(&store, record, &stranger, |old| Some(
                json!({"n": old["n"].as_u64().unwrap() + 1})
            ))
            .is_err()
        );
        assert_eq!(
            commit_with(&store, record, &crew, |old| Some(
                json!({"n": old["n"].as_u64().unwrap() + 1})
            ))
            .unwrap(),
            Some(2)
        );

        store
            .write_json(
                PATH,
                &json!({"revision": 9, "records": {
                    "worlds/ship/test": {"revision": 2, "value": {"n": 2}},
                    "workspace/vault": {"revision": 1, "value": {"blob": "private"}}
                }}),
            )
            .unwrap();
        let records =
            read_records_from(&store, &["worlds/ship/test", "workspace/vault", "missing"]).unwrap();
        assert_eq!(records.revision, 9);
        assert_eq!(records.values["worlds/ship/test"]["n"], 2);
        assert_eq!(records.revisions["worlds/ship/test"], 2);
        assert!(!records.values.contains_key("workspace/vault"));
        assert_eq!(records.modules, BTreeSet::from([1]));
    }

    #[test]
    fn an_old_project_with_records_of_removed_slices_still_opens_and_keeps_every_record() {
        let dir = TempDir::new();
        let store = Store::new(dir.dir.clone(), 4 * 1024 * 1024);
        store
            .write_json(
                PATH,
                &json!({
                    "revision": 5,
                    "records": {
                        "workspace/crew": {"revision": 2, "value": {"members": [], "subscriptions": [], "machines": []}},
                        "workspace/trading-score": {"revision": 1, "value": {"demoNetCents": 5400}, "grants": {"old-1": 40}},
                        "workspace/testnet": {"revision": 1, "value": {"anything": true}}
                    }
                }),
            )
            .unwrap();
        let snap = snapshot_from(&store, None).unwrap().unwrap();
        assert_eq!(snap["revision"], 5);
        assert_eq!(snap["credits"], 40, "an earlier grant stays");
        assert!(snap["records"].get("workspace/crew").is_some());
        // The private record of the removed testnet slice is still not handed to anyone.
        assert!(snap["records"].get("workspace/testnet").is_none());
        let read = read_records_from(&store, &["workspace/testnet", "workspace/crew"]).unwrap();
        assert!(!read.values.contains_key("workspace/testnet"));
        assert!(read.values.contains_key("workspace/crew"));
        assert_eq!(
            snap["records"]["workspace/trading-score"]["value"]["demoNetCents"],
            5400
        );
        // A write to a removed record is refused, the others still work.
        let user = Principal {
            id: "o".into(),
            name: "O".into(),
            email: String::new(),
            owner: true,
        };
        assert!(
            commit_as_in(&store, "workspace/trading-score", &user, |_| Some(
                json!({})
            ))
            .is_err()
        );
        assert!(commit_as_in(&store, "workspace/testnet", &user, |_| Some(json!({}))).is_err());
        let after = snapshot_from(&store, None).unwrap().unwrap();
        assert_eq!(
            after["records"]["workspace/trading-score"],
            snap["records"]["workspace/trading-score"]
        );
    }

    fn charged_rule(_: &Principal, _: &Value, value: Value) -> Result<Change, &'static str> {
        Ok(Change {
            value,
            grants: vec![("starter".into(), 10)],
            cost: 4,
            ..Change::default()
        })
    }

    fn module_gated_rule(_: &Principal, _: &Value, value: Value) -> Result<Change, &'static str> {
        Ok(Change {
            value,
            expected_modules: Some(BTreeSet::from([99])),
            ..Change::default()
        })
    }

    fn panicking_rule(_: &Principal, _: &Value, _: Value) -> Result<Change, &'static str> {
        panic!("simulated slice validator panic");
    }

    fn owner_principal() -> Principal {
        Principal {
            id: "captain".into(),
            name: "Owner".into(),
            email: "owner@example.test".into(),
            owner: true,
        }
    }

    #[test]
    fn command_retry_and_two_window_race_prevent_lost_updates_and_double_spend() {
        let dir = TempDir::new();
        let store = Store::new(dir.dir.clone(), 4 * 1024 * 1024);
        let owner = owner_principal();
        let rec_a = Record {
            key: "workspace/a",
            rule: charged_rule,
        };

        let first = apply(
            &store,
            vec![(
                rec_a,
                Update {
                    revision: 0,
                    value: json!({"step": 1}),
                },
            )],
            &owner,
        )
        .unwrap();
        assert_eq!((first.revisions["workspace/a"], first.credits), (1, 6));

        let replay = apply(
            &store,
            vec![(
                rec_a,
                Update {
                    revision: 0,
                    value: json!({"step": 1}),
                },
            )],
            &owner,
        );
        assert_eq!(replay.err().unwrap().0, StatusCode::CONFLICT);
        let snap = snapshot_from(&store, None).unwrap().unwrap();
        assert_eq!(snap["records"]["workspace/a"]["revision"], 1);
        assert_eq!(snap["credits"], 6);

        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        let handles: Vec<_> = (1..=2u64)
            .map(|win| {
                let (s, o, b) = (store.clone(), owner.clone(), barrier.clone());
                std::thread::spawn(move || {
                    b.wait();
                    apply(
                        &s,
                        vec![(
                            rec_a,
                            Update {
                                revision: 1,
                                value: json!({"winner": win}),
                            },
                        )],
                        &o,
                    )
                })
            })
            .collect();
        let outcomes: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        assert_eq!(outcomes.iter().filter(|r| r.is_ok()).count(), 1);
        assert_eq!(
            outcomes
                .iter()
                .filter(|r| matches!(r, Err((StatusCode::CONFLICT, _))))
                .count(),
            1
        );
        let after_race = snapshot_from(&store, None).unwrap().unwrap();
        assert_eq!(after_race["records"]["workspace/a"]["revision"], 2);
        assert_eq!(after_race["credits"], 2);
    }

    #[test]
    fn transaction_rolls_back_atomically_and_recovers_after_quota_error() {
        let dir = TempDir::new();
        let store = Store::new(dir.dir.clone(), 4 * 1024 * 1024);
        let owner = owner_principal();
        let rec_a = Record {
            key: "workspace/a",
            rule: charged_rule,
        };
        let rec_b = Record {
            key: "workspace/b",
            rule: guarded,
        };

        let rollback = apply(
            &store,
            vec![
                (
                    rec_a,
                    Update {
                        revision: 0,
                        value: json!({"step": 99}),
                    },
                ),
                (
                    rec_b,
                    Update {
                        revision: 5,
                        value: json!({"n": 1}),
                    },
                ),
            ],
            &owner,
        );
        assert_eq!(rollback.err().unwrap().0, StatusCode::CONFLICT);
        assert!(
            snapshot_from(&store, None).unwrap().unwrap()["records"]
                .get("workspace/a")
                .is_none()
        );

        let tiny_store = Store::new(dir.dir.clone(), 8);
        let quota_err = apply(
            &tiny_store,
            vec![(
                rec_b,
                Update {
                    revision: 0,
                    value: json!({"n": 1}),
                },
            )],
            &owner,
        );
        assert_eq!(quota_err.err().unwrap().0, StatusCode::INSUFFICIENT_STORAGE);

        let reopened = Store::new(dir.dir.clone(), 4 * 1024 * 1024);
        assert!(
            snapshot_from(&reopened, None).unwrap().unwrap()["records"]
                .get("workspace/b")
                .is_none()
        );
        let recovered = apply(
            &reopened,
            vec![(
                rec_b,
                Update {
                    revision: 0,
                    value: json!({"n": 1}),
                },
            )],
            &owner,
        )
        .unwrap();
        assert_eq!(recovered.revisions["workspace/b"], 1);
    }

    #[test]
    fn commit_with_converges_under_contention_and_skips_retry_on_module_conflict() {
        let dir = TempDir::new();
        let store = Store::new(dir.dir.clone(), 4 * 1024 * 1024);
        let owner = owner_principal();
        let record = Record {
            key: "worlds/ship/counter",
            rule: guarded,
        };

        let barrier = std::sync::Arc::new(std::sync::Barrier::new(4));
        let handles: Vec<_> = (0..4)
            .map(|_| {
                let (s, o, b) = (store.clone(), owner.clone(), barrier.clone());
                std::thread::spawn(move || {
                    let first_read = std::sync::atomic::AtomicBool::new(true);
                    commit_with(&s, record, &o, |old| {
                        if first_read.swap(false, Ordering::SeqCst) {
                            b.wait();
                        }
                        Some(json!({"n": old["n"].as_u64().unwrap_or(0) + 1}))
                    })
                })
            })
            .collect();
        for h in handles {
            assert!(h.join().unwrap().is_ok());
        }
        let snap = snapshot_from(&store, None).unwrap().unwrap();
        assert_eq!(snap["records"]["worlds/ship/counter"]["revision"], 4);
        assert_eq!(snap["records"]["worlds/ship/counter"]["value"]["n"], 4);

        let gated = Record {
            key: "worlds/ship/gated",
            rule: module_gated_rule,
        };
        let calls = std::sync::atomic::AtomicUsize::new(0);
        let err = commit_with(&store, gated, &owner, |_| {
            calls.fetch_add(1, Ordering::SeqCst);
            Some(json!({"ok": true}))
        })
        .unwrap_err();
        assert_eq!(err.0, StatusCode::CONFLICT);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn documents_lock_recovers_after_validator_panic() {
        let dir = TempDir::new();
        let store = Store::new(dir.dir.clone(), 4 * 1024 * 1024);
        let owner = owner_principal();
        let bad = Record {
            key: "worlds/ship/counter",
            rule: panicking_rule,
        };
        let good = Record {
            key: "worlds/ship/counter",
            rule: guarded,
        };
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = apply(
                &store,
                vec![(
                    bad,
                    Update {
                        revision: 0,
                        value: json!({"n": 1}),
                    },
                )],
                &owner,
            );
        }));
        assert!(panicked.is_err());

        let recovered = apply(
            &store,
            vec![(
                good,
                Update {
                    revision: 0,
                    value: json!({"n": 1}),
                },
            )],
            &owner,
        )
        .expect("documents LOCK must recover cleanly after a validator panic");
        assert_eq!(recovered.revisions["worlds/ship/counter"], 1);
    }

    #[tokio::test]
    async fn http_change_and_transaction_reject_crew_and_unauthorized_callers() {
        use axum::{body::Body, http::Request as HttpRequest, routing::post};
        use tower::ServiceExt;

        let make_access = |user: Option<Principal>| Access {
            user,
            external: false,
            begin: std::sync::Arc::new(|_| None),
            end: std::sync::Arc::new(String::new),
        };
        let app = Router::new()
            .nest("/doc", resource("workspace/a", charged_rule))
            .route("/tx", post(transaction));

        // 1. crew: principal and anonymous are rejected on PUT /state with 401.
        for user in [None, Some(crew_principal("mira", "Mira"))] {
            let mut req = HttpRequest::put("/doc/state")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"revision":0,"value":{}}"#))
                .unwrap();
            req.extensions_mut().insert(make_access(user));
            assert_eq!(
                app.clone().oneshot(req).await.unwrap().status(),
                StatusCode::UNAUTHORIZED
            );
        }

        // 2. Non-owner, crew: principal, and anonymous are rejected on POST /tx with 403.
        let member = Principal {
            id: "u2".into(),
            name: "Member".into(),
            email: "m@example.test".into(),
            owner: false,
        };
        for user in [None, Some(member), Some(crew_principal("mira", "Mira"))] {
            let mut req = HttpRequest::post("/tx")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"workspace/a":{"revision":0,"value":{}}}"#))
                .unwrap();
            req.extensions_mut().insert(make_access(user));
            assert_eq!(
                app.clone().oneshot(req).await.unwrap().status(),
                StatusCode::FORBIDDEN
            );
        }

        // 3. Empty transaction batch from owner is rejected with 400.
        let owner = Principal {
            id: "captain".into(),
            name: "Owner".into(),
            email: "o@example.test".into(),
            owner: true,
        };
        let mut empty_tx = HttpRequest::post("/tx")
            .header("content-type", "application/json")
            .body(Body::from("{}"))
            .unwrap();
        empty_tx.extensions_mut().insert(make_access(Some(owner)));
        assert_eq!(
            app.oneshot(empty_tx).await.unwrap().status(),
            StatusCode::BAD_REQUEST
        );
    }
}
