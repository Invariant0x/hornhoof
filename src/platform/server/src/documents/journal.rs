//! Schema version validation, canonical request hashing and bounded idempotency
//! journal persisted inside the single project state document.

use app_core::{
    access::Principal,
    protocol::{CommandId, SchemaVersion, VersionPolicy},
};
use axum::http::{HeaderMap, StatusCode};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub(super) const MAX_JOURNAL_ENTRIES: usize = 256;
pub(super) const IDEMPOTENCY_HEADER: &str = "idempotency-key";

const SCOPE_DOMAIN: &[u8] = b"hornhoof/documents/scope/v1";
const REQUEST_DOMAIN: &[u8] = b"hornhoof/documents/req/v1";

pub(super) const SCHEMA_VERSION: SchemaVersion = match SchemaVersion::new(1, 0) {
    Some(version) => version,
    None => panic!("invalid documents schema version"),
};
pub(super) const SCHEMA_POLICY: VersionPolicy = VersionPolicy::exact(SCHEMA_VERSION);

/// Persisted representation of `schema_version` inside the project state file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum StoredSchema {
    #[default]
    LegacyMissing,
    Present(String),
    Malformed,
}

impl StoredSchema {
    pub(super) fn is_legacy_missing(&self) -> bool {
        matches!(self, Self::LegacyMissing)
    }

    pub(super) fn current() -> Self {
        Self::Present(SCHEMA_POLICY.supported().to_string())
    }

    pub(super) fn validate(&self) -> Result<(), &'static str> {
        match self {
            Self::LegacyMissing => Ok(()),
            Self::Present(raw) => SCHEMA_POLICY
                .parse_and_check(raw)
                .map(|_| ())
                .map_err(|_| "The project schema version is not compatible"),
            Self::Malformed => Err("The project schema version is not valid"),
        }
    }
}

/// Validates `schema_version` on the raw JSON envelope before deserializing `Project`,
/// so future incompatible shapes return 409 Conflict rather than a body decode error.
pub(super) fn validate_raw(raw: &Value) -> Result<(), &'static str> {
    let Some(map) = raw.as_object() else {
        return Ok(());
    };
    let Some(value) = map.get("schema_version") else {
        return Ok(());
    };
    match value {
        Value::String(version) => StoredSchema::Present(version.clone()).validate(),
        _ => Err("The project schema version is not valid"),
    }
}

impl Serialize for StoredSchema {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::LegacyMissing => serializer.serialize_none(),
            Self::Present(raw) => serializer.serialize_str(raw),
            Self::Malformed => Err(serde::ser::Error::custom("malformed schema_version")),
        }
    }
}

impl<'de> Deserialize<'de> for StoredSchema {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        Ok(match value {
            Value::String(raw) => Self::Present(raw),
            _ => Self::Malformed,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct StoredReceipt {
    pub(super) revisions: BTreeMap<String, u64>,
    pub(super) credits: u32,
    pub(super) milestones: usize,
    /// What a record now holds, only where that differs from what the writer sent. Part of the answer, never of the
    /// journal: it is filled from the stored documents after the receipt is recorded.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) values: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct JournalEntry {
    pub(super) seq: u64,
    pub(super) scope_hash: String,
    pub(super) request_hash: String,
    pub(super) project_revision: u64,
    pub(super) receipt: StoredReceipt,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct IdempotencyRequest {
    pub(super) scope_hash: String,
    pub(super) request_hash: String,
}

pub(super) fn is_zero(value: &u64) -> bool {
    *value == 0
}

pub(super) fn parse_idempotency_key(
    headers: &HeaderMap,
) -> Result<Option<CommandId>, (StatusCode, axum::Json<Value>)> {
    let mut values = headers.get_all(IDEMPOTENCY_HEADER).iter();
    let Some(first) = values.next() else {
        return Ok(None);
    };
    if values.next().is_some() {
        return Err((
            StatusCode::BAD_REQUEST,
            axum::Json(json!({ "error": "The Idempotency-Key header was sent more than once" })),
        ));
    }
    let raw = first.to_str().map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            axum::Json(json!({ "error": "Invalid Idempotency-Key header" })),
        )
    })?;
    let id = CommandId::parse(raw.trim()).ok_or_else(|| {
        (
            StatusCode::BAD_REQUEST,
            axum::Json(json!({ "error": "Invalid Idempotency-Key header" })),
        )
    })?;
    Ok(Some(id))
}

fn hash_bytes(hasher: &mut Sha256, bytes: &[u8]) {
    hasher.update((bytes.len() as u64).to_be_bytes());
    hasher.update(bytes);
}

fn hash_canonical_json(hasher: &mut Sha256, value: &Value) {
    match value {
        Value::Null => hasher.update(b"n"),
        Value::Bool(true) => hasher.update(b"b1"),
        Value::Bool(false) => hasher.update(b"b0"),
        Value::Number(num) => {
            hasher.update(b"u");
            hash_bytes(hasher, num.to_string().as_bytes());
        }
        Value::String(text) => {
            hasher.update(b"s");
            hash_bytes(hasher, text.as_bytes());
        }
        Value::Array(items) => {
            hasher.update(b"a");
            hasher.update((items.len() as u64).to_be_bytes());
            for item in items {
                hash_canonical_json(hasher, item);
            }
        }
        Value::Object(map) => {
            let mut sorted: Vec<(&str, &Value)> =
                map.iter().map(|(k, v)| (k.as_str(), v)).collect();
            sorted.sort_by(|(a, _), (b, _)| a.cmp(b));
            hasher.update(b"o");
            hasher.update((sorted.len() as u64).to_be_bytes());
            for (key, item) in sorted {
                hash_bytes(hasher, key.as_bytes());
                hash_canonical_json(hasher, item);
            }
        }
    }
}

fn digest_hex(hasher: Sha256) -> String {
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub(super) fn build_request(
    user: &Principal,
    op_scope: &str,
    command_id: &CommandId,
    items: &[(&str, u64, &Value)],
) -> IdempotencyRequest {
    let op_scope = super::scope_keys::journal_operation(op_scope);
    let mut scope_hasher = Sha256::new();
    hash_bytes(&mut scope_hasher, SCOPE_DOMAIN);
    hash_bytes(&mut scope_hasher, user.id.as_bytes());
    hash_bytes(&mut scope_hasher, if user.owner { b"1" } else { b"0" });
    hash_bytes(&mut scope_hasher, op_scope.as_bytes());
    hash_bytes(&mut scope_hasher, command_id.as_str().as_bytes());

    let mut ordered: Vec<_> = items
        .iter()
        .map(|(key, rev, value)| (super::scope_keys::journal_id(key), *rev, *value))
        .collect();
    ordered.sort_by(|(a, rev_a, _), (b, rev_b, _)| a.cmp(b).then_with(|| rev_a.cmp(rev_b)));

    let mut req_hasher = Sha256::new();
    hash_bytes(&mut req_hasher, REQUEST_DOMAIN);
    hash_bytes(&mut req_hasher, op_scope.as_bytes());
    req_hasher.update((ordered.len() as u64).to_be_bytes());
    for (key, revision, value) in ordered {
        hash_bytes(&mut req_hasher, key.as_bytes());
        req_hasher.update(revision.to_be_bytes());
        hash_canonical_json(&mut req_hasher, value);
    }

    IdempotencyRequest {
        scope_hash: digest_hex(scope_hasher),
        request_hash: digest_hex(req_hasher),
    }
}

pub(super) fn lookup(
    journal: &[JournalEntry],
    req: &IdempotencyRequest,
) -> Result<Option<StoredReceipt>, &'static str> {
    let Some(entry) = journal
        .iter()
        .rev()
        .find(|e| e.scope_hash == req.scope_hash)
    else {
        return Ok(None);
    };
    if entry.request_hash == req.request_hash {
        Ok(Some(entry.receipt.clone()))
    } else {
        Err("The idempotency key is already used with other data")
    }
}

pub(super) fn record(
    journal_seq: &mut u64,
    journal: &mut Vec<JournalEntry>,
    req: IdempotencyRequest,
    project_revision: u64,
    receipt: StoredReceipt,
) {
    let floor = journal.iter().map(|e| e.seq).max().unwrap_or(0);
    *journal_seq = (*journal_seq).max(floor).saturating_add(1);
    journal.push(JournalEntry {
        seq: *journal_seq,
        scope_hash: req.scope_hash,
        request_hash: req.request_hash,
        project_revision,
        receipt,
    });
    if journal.len() > MAX_JOURNAL_ENTRIES {
        let excess = journal.len() - MAX_JOURNAL_ENTRIES;
        journal.drain(0..excess);
    }
}
