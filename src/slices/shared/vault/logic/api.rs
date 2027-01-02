//! The vault of the project: every key and password, each sealed with a key of this ship. A secret is
//! written here and never shown again. The log keeps who did what with which entry.
use super::Dir;
use app_platform::storage::{SliceStore, Store, seal};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, State},
    http::StatusCode,
    routing::{get, put},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex, OnceLock};

#[path = "lines.rs"]
mod lines;

const SLICE_ID: &str = "shared/vault";
const BOOK: &str = "vault/entries.json";
/// In the slice's private folder, away from the entries it seals.
const KEY: &str = "vault.key";
const PURPOSE: &str = "hornhoof/vault/v1";
/// Past so many lines the oldest takings go: a key is taken at every exchange with a repository, and who
/// added and changed an entry stays.
const MAX_LOG: usize = 5000;
const MAX_SECRET: usize = 32 * 1024;

#[derive(Default, Serialize, Deserialize)]
struct Book {
    entries: Vec<Entry>,
    log: Vec<Line>,
}

/// An entry as it is kept. It never goes to a screen: see [`Entry::shown`].
#[derive(Clone, Serialize, Deserialize)]
struct Entry {
    id: String,
    name: String,
    site: String,
    login: String,
    secret: String,
}

impl Entry {
    fn shown(&self) -> Value {
        json!({ "id": self.id, "name": self.name, "site": self.site, "login": self.login })
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Line {
    entry: String,
    /// Seconds since 1970.
    at: u64,
    kind: String,
    /// The agent; none is the owner.
    #[serde(skip_serializing_if = "Option::is_none")]
    agent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    task: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    name: String,
    site: String,
    #[serde(default)]
    login: String,
    /// Empty in a change keeps the one kept.
    #[serde(default)]
    secret: String,
}

type Failure = (StatusCode, Json<Value>);

fn fail(status: StatusCode, why: &str) -> Failure {
    (status, Json(json!({ "error": why })))
}

fn refused(why: &str) -> Failure {
    fail(StatusCode::UNPROCESSABLE_ENTITY, why)
}

fn unavailable() -> Failure {
    fail(
        StatusCode::INTERNAL_SERVER_ERROR,
        "The vault is unavailable: entries were not read or saved",
    )
}

fn missing() -> Failure {
    fail(StatusCode::NOT_FOUND, "There is no such entry")
}

pub(super) struct Vault {
    store: SliceStore,
    secret: Option<Dir>,
    writing: Mutex<()>,
    /// The lines of the agents: whose a token is.
    lines: Arc<app_platform::access::lines::Lines>,
    /// Where the lines take from when this installation joined a ship: the book above is then not theirs.
    ship: Box<Ship>,
}

type Ship = dyn Fn(Value) -> Option<app_platform::ports::ship_vault::Answer> + Send + Sync;

impl Vault {
    fn new(store: SliceStore, secret: Option<Dir>) -> Self {
        Self {
            store,
            secret,
            writing: Mutex::new(()),
            lines: app_platform::access::lines::ship(),
            ship: Box::new(app_platform::ports::ship_vault::ask),
        }
    }

    fn book(&self) -> Result<Book, Failure> {
        let book = self.store.read_json::<Book>(BOOK);
        Ok(book.map_err(|_| unavailable())?.unwrap_or_default())
    }

    /// One change of the book at a time, written whole.
    fn change<T>(&self, act: impl FnOnce(&mut Book) -> Result<T, Failure>) -> Result<T, Failure> {
        let _one = self.writing.lock().map_err(|_| unavailable())?;
        let mut book = self.book()?;
        let done = act(&mut book)?;
        let mut over = book.log.len().saturating_sub(MAX_LOG);
        book.log.retain(|line| {
            let dropped = over > 0 && line.kind == "taken";
            over -= usize::from(dropped);
            !dropped
        });
        self.store
            .write_json(BOOK, &book)
            .map_err(|_| unavailable())?;
        Ok(done)
    }

    /// The key of this ship, made once. A key already there is never overwritten.
    fn key(&self) -> Option<Vec<u8>> {
        let dir = self.secret.as_ref()?;
        if matches!(dir.stat(KEY), Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
            let mut key = [0u8; 32];
            OsRng.try_fill_bytes(&mut key).ok()?;
            // Refused when another call made it first: that one is read below.
            let _ = dir.write_new(KEY, STANDARD.encode(key).as_bytes(), 0o600);
        }
        STANDARD.decode(dir.read_to_string(KEY).ok()?.trim()).ok()
    }

    fn sealed(&self, id: &str, secret: &str) -> Option<String> {
        let aad = format!("{PURPOSE}/{id}");
        let sealed = seal::seal(&self.key()?, aad.as_bytes(), secret.as_bytes())?;
        Some(STANDARD.encode(sealed))
    }

    fn opened(&self, entry: &Entry) -> Option<String> {
        let aad = format!("{PURPOSE}/{}", entry.id);
        let sealed = STANDARD.decode(&entry.secret).ok()?;
        String::from_utf8(seal::open(&self.key()?, aad.as_bytes(), &sealed)?).ok()
    }

    /// The text with every secret replaced by the name of its entry; the longer first, so that one inside
    /// another leaves nothing of it. A secret shorter than 6 characters is an ordinary word.
    fn named(&self, text: &str) -> Option<String> {
        let entries = self.book().ok()?.entries;
        let mut secrets = Vec::new();
        for entry in &entries {
            // One that does not open cannot be taken by anyone either.
            let Some(secret) = self.opened(entry) else {
                continue;
            };
            if secret.trim().len() >= 6 {
                secrets.push((secret.trim().to_owned(), &entry.name));
            }
        }
        secrets.sort_by_key(|(secret, _)| std::cmp::Reverse(secret.len()));
        let named = secrets
            .iter()
            .fold(text.to_owned(), |text, (secret, name)| {
                text.replace(secret, &format!("[{name}]"))
            });
        Some(named)
    }

    fn add(&self, written: Written, agent: Option<String>) -> Result<Value, Failure> {
        let mut id = [0u8; 8];
        OsRng.try_fill_bytes(&mut id).map_err(|_| unavailable())?;
        let id = app_platform::ports::linking::hex(&id);
        let written = checked(written)?;
        if written.secret.is_empty() {
            return Err(refused("Enter a password or key"));
        }
        let secret = self.sealed(&id, &written.secret).ok_or_else(unavailable)?;
        self.change(|book| {
            free(book, &written.name, &id)?;
            let entry = Entry {
                id: id.clone(),
                name: written.name,
                site: written.site,
                login: written.login,
                secret,
            };
            let shown = entry.shown();
            book.entries.push(entry);
            book.log.push(Line {
                agent,
                ..line(&id, "created")
            });
            Ok(shown)
        })
    }

    fn replace(
        &self,
        id: &str,
        written: Written,
        agent: Option<String>,
    ) -> Result<Value, Failure> {
        let written = checked(written)?;
        let secret = match written.secret.as_str() {
            "" => None,
            new => Some(self.sealed(id, new).ok_or_else(unavailable)?),
        };
        self.change(|book| {
            free(book, &written.name, id)?;
            let entry = book.entries.iter_mut().find(|e| e.id == id);
            let entry = entry.ok_or_else(missing)?;
            entry.name = written.name;
            entry.site = written.site;
            entry.login = written.login;
            if let Some(secret) = secret {
                entry.secret = secret;
            }
            let shown = entry.shown();
            book.log.push(Line {
                agent,
                ..line(id, "changed")
            });
            Ok(shown)
        })
    }

    fn remove(&self, id: &str) -> Result<Value, Failure> {
        self.change(|book| {
            let at = book.entries.iter().position(|e| e.id == id);
            book.entries.remove(at.ok_or_else(missing)?);
            book.log.push(line(id, "removed"));
            Ok(json!({}))
        })
    }
}

fn line(entry: &str, kind: &str) -> Line {
    Line {
        entry: entry.to_owned(),
        at: app_core::clock::now_secs(),
        kind: kind.to_owned(),
        agent: None,
        task: None,
        reason: None,
    }
}

fn checked(mut written: Written) -> Result<Written, Failure> {
    written.name = written.name.trim().to_owned();
    written.site = written.site.trim().to_owned();
    written.login = written.login.trim().to_owned();
    let fits = |text: &str, max: usize| text.chars().count() <= max;
    if written.name.is_empty() || written.site.is_empty() {
        return Err(refused("Give the name and the site or service"));
    }
    if !fits(&written.name, 80) || !fits(&written.site, 2048) || !fits(&written.login, 320) {
        return Err(refused("The value is too long"));
    }
    // Whole key files: .p8, .pem, SSH, Google's JSON.
    if !fits(&written.secret, MAX_SECRET) {
        return Err(refused(
            "The password or key is longer than 32768 characters",
        ));
    }
    Ok(written)
}

/// An entry is taken by its name, so no two have the same.
fn free(book: &Book, name: &str, but: &str) -> Result<(), Failure> {
    let name = name.to_lowercase();
    let taken = book
        .entries
        .iter()
        .any(|e| e.id != but && e.name.to_lowercase() == name);
    if taken {
        return Err(refused("An entry with this name already exists"));
    }
    Ok(())
}

/// One vault of the process: the screen's routes and the lines of the agents share it.
fn vault() -> Arc<Vault> {
    static VAULT: OnceLock<Arc<Vault>> = OnceLock::new();
    VAULT
        .get_or_init(|| {
            let store = Store::configured()
                .for_slice(SLICE_ID)
                .unwrap_or_else(|e| panic!("{e}"));
            let secret = super::resources().dir("secret").ok();
            Arc::new(Vault::new(store, secret))
        })
        .clone()
}

pub(super) fn router() -> Router {
    let vault = vault();
    vault.lines.serve("vault", lines::app(vault.clone()));
    routes(vault)
}

/// What an agent on another computer of the fleet takes, for `operations.rs`.
pub(super) fn asked(
    agent: &str,
    task: Option<String>,
    name: &str,
    reason: &str,
) -> Value {
    lines::asked(&vault(), agent, task, name, reason)
}

/// The tools of the agents, for `operations.rs`: the list without any key, one key saved and one taken.
pub(super) fn keys() -> Value {
    match entries(&vault()) {
        Ok(list) => serde_json::json!({ "done": list["entries"].to_string() }),
        Err((_, Json(why))) => serde_json::json!({ "refused": why["error"] }),
    }
}

pub(super) fn save_key(agent: &str, input: &Value) -> Value {
    lines::saved(&vault(), agent, input)
}

pub(super) fn take_key(agent: &str, name: &str, reason: &str) -> Value {
    lines::tool(&vault(), agent, name, reason)
}

/// The id of the entry named, for `operations.rs`.
pub(super) fn entry_id(name: &str) -> Option<String> {
    id_of(&vault(), name)
}

fn id_of(vault: &Vault, name: &str) -> Option<String> {
    let entries = vault.book().ok()?.entries;
    let wanted = name.trim().to_lowercase();
    let mut found = entries.into_iter();
    found
        .find(|e| e.id == name || e.name.to_lowercase() == wanted)
        .map(|e| e.id)
}

/// A text as another slice may keep it, for `operations.rs`.
pub(super) fn named(text: &str) -> Option<String> {
    vault().named(text)
}

/// An entry's key taken for the owner, written in its log like every taking.
pub(super) fn secret_for_owner(entry: &str, reason: &str) -> Option<Value> {
    lines::for_owner(&vault(), entry, reason)
}

/// The list as a screen and an agent are told it: no entry carries its secret.
fn entries(vault: &Vault) -> Result<Value, Failure> {
    let entries: Vec<Value> = vault.book()?.entries.iter().map(Entry::shown).collect();
    Ok(json!({ "entries": entries }))
}

fn routes(vault: Arc<Vault>) -> Router {
    Router::new()
        .route(
            "/",
            get(|State(vault): State<Arc<Vault>>| async move { entries(&vault).map(Json) }).post(
                |State(vault): State<Arc<Vault>>, Json(written): Json<Written>| async move {
                    vault.add(written, None).map(Json)
                },
            ),
        )
        .route(
            "/{id}",
            put(
                |State(vault): State<Arc<Vault>>,
                 Path(id): Path<String>,
                 Json(written): Json<Written>| async move {
                    vault.replace(&id, written, None).map(Json)
                },
            )
            .delete(
                |State(vault): State<Arc<Vault>>, Path(id): Path<String>| async move {
                    vault.remove(&id).map(Json)
                },
            ),
        )
        .route(
            "/{id}/log",
            get(
                |State(vault): State<Arc<Vault>>, Path(id): Path<String>| async move {
                    let mut lines = vault.book()?.log;
                    lines.retain(|line| line.entry == id);
                    lines.reverse();
                    Ok::<_, Failure>(Json(json!({ "log": lines })))
                },
            ),
        )
        .layer(DefaultBodyLimit::max(256 * 1024))
        .with_state(vault)
}

#[cfg(test)]
#[path = "../tests/api.rs"]
mod tests;
