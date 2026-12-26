//! Versioned single-installation records. A slice validates its own input,
//! owns its own key and can publish one-time rewards. A single atomic write
//! commits the schema version, revision, bounded idempotency journal and
//! material ledger, including on a quota error.

mod cache;
mod journal;
mod scope_keys;
#[cfg(test)]
mod tests;

use crate::storage::{Store, StoreError};
use app_core::access::{Access, Principal};
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::put,
};
use journal::{IdempotencyRequest, JournalEntry, StoredReceipt, StoredSchema};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
};

const PATH: &str = "state/project.json";
const COMMIT_ATTEMPTS: usize = 8;
static LOCK: Mutex<()> = Mutex::new(());

#[derive(Clone, Default, Serialize, Deserialize)]
struct Document {
    revision: u64,
    value: Value,
    #[serde(default)]
    grants: BTreeMap<String, u32>,
    #[serde(default)]
    spent: u32,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Project {
    #[serde(default, skip_serializing_if = "StoredSchema::is_legacy_missing")]
    schema_version: StoredSchema,
    revision: u64,
    #[serde(default, skip_serializing_if = "journal::is_zero")]
    journal_seq: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    journal: Vec<JournalEntry>,
    records: BTreeMap<String, Document>,
}

impl Project {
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
    pub expected_modules: Option<BTreeSet<u8>>,
    /// Rows that leave the record for a file of their own, `state/<folder>/<revision>.json`, written before the
    /// record is saved without them and never again.
    pub aside: Option<(&'static str, Vec<Value>)>,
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
        .layer(DefaultBodyLimit::max(crate::BODY_BYTES))
        .with_state(Record { key, rule })
}

/// Check an optional optimistic version before applying a change. The caller supplies its own text.
pub fn check_revision(
    current: u64,
    expected: Option<u64>,
    describe: impl FnOnce(u64, u64) -> String,
) -> Result<(), crate::access::ActionError> {
    if let Some(wanted) = expected
        && wanted != current
    {
        return Err((
            StatusCode::CONFLICT,
            describe(wanted, current),
            "revision_conflict",
        ));
    }
    Ok(())
}

type Failure = (StatusCode, Json<Value>);

fn fail(status: StatusCode, message: &str) -> Failure {
    (status, Json(json!({"error": message})))
}

fn unavailable() -> Failure {
    fail(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Could not read the project state",
    )
}

fn parse(data: &[u8]) -> Result<Project, Failure> {
    let raw: Value = serde_json::from_slice(data).map_err(|_| unavailable())?;
    journal::validate_raw(&raw).map_err(|msg| fail(StatusCode::CONFLICT, msg))?;
    let project: Project = serde_json::from_value(raw).map_err(|_| unavailable())?;
    project
        .schema_version
        .validate()
        .map_err(|msg| fail(StatusCode::CONFLICT, msg))?;
    scope_keys::current(project)
}

fn read(store: &Store) -> Result<Arc<Project>, Failure> {
    cache::load(store).map(Option::unwrap_or_default)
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
    /// Materials in stock.
    pub credits: u32,
}

/// The first officer as a crew record names it; the crew slice writes the name there.
pub fn officer_of(crew: &Value) -> Option<&str> {
    crew["firstOfficer"].as_str()
}

/// [`officer_of`] the stored crew record, named by the slice that asks.
pub fn first_officer(crew: &str) -> Option<String> {
    let records = read_records(&[crew])?;
    officer_of(records.values.get(crew)?).map(str::to_owned)
}

/// F102: who keeps the team's board: the agent aboard who holds the task manager's duty, else `officer`.
pub fn keeper_of<'a>(
    members: impl IntoIterator<Item = &'a Value>,
    gone: impl Fn(&str) -> bool,
    officer: Option<&'a str>,
) -> Option<&'a str> {
    let holds = |m: &&Value| {
        m["excluded"].is_null()
            && m["subscriptionId"].is_string()
            && m["skills"]
                .as_array()
                .is_some_and(|s| s.iter().any(|s| s == "ops-task-manager"))
    };
    let mut holders = members.into_iter().filter(holds);
    holders
        .find_map(|m| m["id"].as_str().filter(|id| !gone(id)))
        .or(officer)
}

/// A member's name as a crew record has it.
pub fn member_name<'a>(crew: &'a Value, id: &str) -> Option<&'a str> {
    let members = crew["members"].as_array()?;
    members.iter().find(|m| m["id"] == id)?["name"].as_str()
}

/// [`member_name`] in the stored crew record, named by the slice that asks; the id when there is no name.
pub fn stored_member_name(crew: &str, id: &str) -> String {
    read_records(&[crew])
        .and_then(|records| member_name(records.values.get(crew)?, id).map(str::to_owned))
        .unwrap_or_else(|| id.to_owned())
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
            values.insert((*key).to_owned(), read_as(key, &doc.value));
            revisions.insert((*key).to_owned(), doc.revision);
        }
    }
    Some(Records {
        revision: project.revision,
        values,
        revisions,
        modules: project.modules(),
        credits: project.balance().unwrap_or(0),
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
        .ok_or_else(|| (StatusCode::BAD_REQUEST, "Unknown document".to_owned()))?;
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
            None,
        ) {
            Ok(receipt) => return Ok(receipt.revisions.get(record.key).copied()),
            Err(ApplyError::RevisionConflict(_)) if attempt + 1 < COMMIT_ATTEMPTS => continue,
            Err(err) => return Err(text(err.into_failure())),
        }
    }
    Err((
        StatusCode::CONFLICT,
        "Someone else has updated the data.".to_owned(),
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

/// Whose agent it is: the owner of the subscription it works on, of its own one while it is on a reserve. The crew
/// record, which only the captain changes.
pub fn agent_owner<'a>(
    members: &'a [Value],
    subscriptions: &'a [Value],
    agent: &str,
) -> Option<&'a str> {
    let member = members.iter().find(|m| m["id"] == agent)?;
    let bound = member.get("boundSubscriptionId");
    let bound = bound.unwrap_or(&member["subscriptionId"]).as_str()?;
    let own = subscriptions.iter().find(|s| s["id"] == bound)?;
    own["ownerId"].as_str()
}

/// A ship of the pilot's cabin alone: it is drawn as one whole, so its furniture is part of it and does not move.
pub fn cabin_alone(modules: &BTreeSet<u8>) -> bool {
    modules.len() == 1
}

pub fn ship_modules(store: &Store) -> BTreeSet<u8> {
    cache::load(store)
        .ok()
        .flatten()
        .map(|project| project.modules())
        .unwrap_or_else(|| BTreeSet::from([1]))
}

pub fn crew_snapshot(store: &Store) -> Result<Option<CrewSnapshot>, StatusCode> {
    let Some(project) = cache::load(store).map_err(|(status, _)| status)? else {
        return Ok(None);
    };
    Ok(crate::catalog::get().crew_view(&project.view()))
}

fn read_as(key: &str, stored: &Value) -> Value {
    crate::catalog::get().read_as(key, stored)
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
        .map(|(id, doc)| {
            (
                id,
                json!({"revision": doc.revision, "value": read_as(id, &doc.value)}),
            )
        })
        .collect();
    Ok(Some(json!({
        "revision": project.revision,
        "records": records,
        "credits": project.balance().unwrap_or(0)
    })))
}

#[derive(Deserialize)]
pub struct Cursor {
    since: Option<u64>,
}

pub async fn snapshot(Query(query): Query<Cursor>) -> Result<Response, Failure> {
    snapshot_in(Store::configured(), query).await
}

async fn snapshot_in(store: Store, query: Cursor) -> Result<Response, Failure> {
    tokio::task::spawn_blocking(move || match snapshot_from(&store, query.since)? {
        None => Ok(StatusCode::NO_CONTENT.into_response()),
        Some(body) => Ok(Json(body).into_response()),
    })
    .await
    .map_err(|_| unavailable())?
}

#[derive(Deserialize)]
pub struct Update {
    revision: u64,
    value: Value,
}

async fn change(
    State(record): State<Record>,
    Extension(access): Extension<Access>,
    headers: HeaderMap,
    Json(update): Json<Update>,
) -> Result<Json<Value>, Failure> {
    change_in(Store::configured(), record, access, headers, update).await
}

async fn change_in(
    store: Store,
    record: Record,
    access: Access,
    headers: HeaderMap,
    update: Update,
) -> Result<Json<Value>, Failure> {
    let user = access
        .user
        .filter(|user| crew_actor(user).is_none())
        .ok_or_else(|| fail(StatusCode::UNAUTHORIZED, "Sign in to the project"))?;
    let command_id = journal::parse_idempotency_key(&headers)?;
    let idem = command_id.as_ref().map(|id| {
        let op_scope = format!("put:{}", record.key);
        journal::build_request(
            &user,
            &op_scope,
            id,
            &[(record.key, update.revision, &update.value)],
        )
    });
    let mut receipt =
        tokio::task::spawn_blocking(move || apply(&store, vec![(record, update)], &user, idem))
            .await
            .map_err(|_| unavailable())??;
    let revision = receipt
        .revisions
        .get(record.key)
        .copied()
        .ok_or_else(unavailable)?;
    let mut answer = json!({
        "revision": revision,
        "credits": receipt.credits
    });
    if let Some(value) = receipt.values.remove(record.key) {
        answer["value"] = value;
    }
    Ok(Json(answer))
}

/// No in-process requests, no calls across slices. Each participating
/// directory supplies a pure validator through the feature build convention.
pub async fn transaction(
    Extension(access): Extension<Access>,
    headers: HeaderMap,
    Json(updates): Json<BTreeMap<String, Update>>,
) -> Result<Response, Failure> {
    transaction_in(
        Store::configured(),
        |id| crate::catalog::get().document_rule(id),
        access,
        headers,
        updates,
    )
    .await
}

async fn transaction_in(
    store: Store,
    resolve_rule: impl Fn(&str) -> Option<(&'static str, Rule)>,
    access: Access,
    headers: HeaderMap,
    updates: BTreeMap<String, Update>,
) -> Result<Response, Failure> {
    let owner = access
        .user
        .filter(|user| user.owner && crew_actor(user).is_none())
        .ok_or_else(|| fail(StatusCode::FORBIDDEN, "Only for the owner"))?;
    if updates.is_empty() {
        return Err(fail(StatusCode::BAD_REQUEST, "Nothing to save"));
    }
    let mut batch = Vec::new();
    for (id, update) in updates {
        let (key, rule) =
            resolve_rule(&id).ok_or_else(|| fail(StatusCode::BAD_REQUEST, "Unknown document"))?;
        batch.push((Record { key, rule }, update));
    }
    let command_id = journal::parse_idempotency_key(&headers)?;
    let idem = command_id.as_ref().map(|id| {
        let items: Vec<(&str, u64, &Value)> = batch
            .iter()
            .map(|(record, update)| (record.key, update.revision, &update.value))
            .collect();
        journal::build_request(&owner, "post:project", id, &items)
    });
    let receipt = tokio::task::spawn_blocking(move || apply(&store, batch, &owner, idem))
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
    idempotency: Option<IdempotencyRequest>,
) -> Result<StoredReceipt, Failure> {
    apply_checked(store, batch, user, idempotency).map_err(ApplyError::into_failure)
}

fn apply_checked(
    store: &Store,
    batch: Vec<(Record, Update)>,
    user: &Principal,
    idempotency: Option<IdempotencyRequest>,
) -> Result<StoredReceipt, ApplyError> {
    let _lock = LOCK.lock().unwrap_or_else(|poisoned| {
        LOCK.clear_poison();
        poisoned.into_inner()
    });
    let current = read(store).map_err(ApplyError::Other)?;
    if let Some(ref req) = idempotency {
        match journal::lookup(&current.journal, req) {
            Ok(Some(mut receipt)) => {
                for (record, update) in &batch {
                    if let Some(doc) = current.records.get(record.key)
                        && receipt.revisions.get(record.key) == Some(&doc.revision)
                    {
                        note_stored(&mut receipt, record.key, &doc.value, &update.value);
                    }
                }
                return Ok(receipt);
            }
            Ok(None) => {}
            Err(msg) => return Err(ApplyError::Other(fail(StatusCode::CONFLICT, msg))),
        }
    }
    // Changed apart from the shared copy, which readers keep until the file holds the change.
    let mut project = Project::clone(&current);
    drop(current);
    let mut revisions = BTreeMap::new();
    let mut sent = Vec::new();
    let mut expected = Vec::new();
    let mut aside = Vec::new();
    for (record, update) in batch {
        let doc = project.records.entry(record.key.to_owned()).or_default();
        if doc.revision != update.revision {
            return Err(ApplyError::RevisionConflict(crate::errors::refusal(
                StatusCode::CONFLICT,
                "revision_conflict",
                "Someone else has updated the data. Check the changes.",
            )));
        }
        sent.push((record.key, update.value.clone()));
        let next = (record.rule)(user, &doc.value, update.value)
            .map_err(|text| ApplyError::Other(fail(StatusCode::UNPROCESSABLE_ENTITY, text)))?;
        expected.extend(next.expected_modules);
        aside.extend(next.aside);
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
        revisions.insert(record.key.to_owned(), doc.revision);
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
            "Not enough materials",
        ))
    })?;
    project.revision += 1;
    project.schema_version = StoredSchema::current();
    let mut receipt = StoredReceipt {
        revisions,
        credits,
        values: BTreeMap::new(),
    };
    if let Some(req) = idempotency {
        journal::record(
            &mut project.journal_seq,
            &mut project.journal,
            req,
            project.revision,
            receipt.clone(),
        );
    }
    for (folder, rows) in aside {
        let path = format!("state/{folder}/{}.json", project.revision);
        store
            .write_json(&path, &rows)
            .map_err(|error| ApplyError::Other(not_saved(error)))?;
    }
    // The journal has the receipt without values; a failed write throws this one away.
    for (key, value) in sent {
        if let Some(doc) = project.records.get(key) {
            note_stored(&mut receipt, key, &doc.value, &value);
        }
    }
    cache::save(store, project).map_err(|error| ApplyError::Other(not_saved(error)))?;
    Ok(receipt)
}

/// Only a full disk answers 507: a client waits it out. Anything else would be waited for without end.
fn not_saved(error: StoreError) -> Failure {
    if let StoreError::Quota = error {
        return fail(
            StatusCode::INSUFFICIENT_STORAGE,
            "Could not save the project. Check the free space.",
        );
    }
    eprintln!("project not saved: {error}");
    fail(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Could not save the project.",
    )
}

/// A writer is told what a record holds when its rule stored something else than was sent; a private record is not
/// given out here any more than in a snapshot.
fn note_stored(receipt: &mut StoredReceipt, key: &str, stored: &Value, sent: &Value) {
    if is_private_record(key) {
        return;
    }
    let read = read_as(key, stored);
    if read != *sent {
        receipt.values.insert(key.to_owned(), read);
    }
}
