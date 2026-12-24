//! The ship's repository: its link, its branch and which entry of the vault is its key. Saving asks the
//! repository itself and says plainly what is wrong. Git of an agent's line goes to the real link and takes
//! the key from the vault when it asks for it.
use app_platform::storage::{SliceStore, Store};
use axum::{Json, Router, extract::State, http::StatusCode, routing::get};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

const SLICE_ID: &str = "shared/repository";
const RECORD: &str = "repository/record.json";
const ASK: Duration = Duration::from_secs(30);
/// The most an advertisement of refs may weigh.
const MAX_REFS: usize = 4 << 20;
/// The account of the key, beside the record: an earlier version reads the record as it always did.
const AUTHOR: &str = "repository/author.json";

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    url: String,
    branch: String,
    /// The vault's entry that holds the key.
    entry: String,
    /// The branch of the repository the ship's own base went to, when its base would not take it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    aside: Option<String>,
    /// What the repository said when it would not take what the ship had kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    refused: Option<String>,
}

/// Who commits and pushes are made by: the account whose key the repository is reached with.
#[derive(Clone, Serialize, Deserialize)]
struct Author {
    /// The repository it was asked for; none when the ship told it to this computer.
    url: Option<String>,
    name: String,
    email: String,
}

/// The login (it may be empty) and the key of an entry, taken for a reason the vault writes down.
type Keys = fn(&str, &str) -> Option<(String, String)>;

type Failure = (StatusCode, Json<Value>);

fn fail(status: StatusCode, why: &str) -> Failure {
    (status, Json(json!({ "error": why })))
}

fn refused(why: &str) -> Failure {
    fail(StatusCode::UNPROCESSABLE_ENTITY, why)
}

#[derive(Clone)]
struct Ship {
    store: Arc<SliceStore>,
    keys: Keys,
    /// Where the account of a key is asked for, by the repository's link; none when its host tells none.
    accounts: fn(&reqwest::Url) -> Option<String>,
}

fn accounts(url: &reqwest::Url) -> Option<String> {
    (url.host_str() == Some("github.com")).then(|| "https://api.github.com/user".to_owned())
}

/// Asks who the key is of and keeps the answer; without one the next start asks again.
async fn ask_account(ship: &Ship, url: &reqwest::Url, record: &str, key: &str) -> Option<()> {
    let said: Value = client()?
        .get((ship.accounts)(url)?)
        .bearer_auth(key)
        .header(reqwest::header::USER_AGENT, "hornhoof")
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?
        .json()
        .await
        .ok()?;
    let login = said["login"].as_str()?;
    let author = Author {
        url: Some(record.to_owned()),
        name: login.to_owned(),
        email: format!("{}+{login}@users.noreply.github.com", said["id"].as_u64()?),
    };
    ship.store.write_json(AUTHOR, &author).ok()
}

/// The account of the repository named now, or the one the ship told.
fn account_of(store: &SliceStore) -> Option<(String, String)> {
    let author = store.read_json::<Author>(AUTHOR).ok().flatten()?;
    let asked_for = author.url.as_ref();
    asked_for
        .is_none_or(|url| load(store).is_some_and(|record| record.url == *url))
        .then_some((author.name, author.email))
}

/// The account the ship signs with, told with its turns to a computer that joined it, for `operations.rs`.
pub(super) fn told(said: &Value) -> Option<()> {
    let author = Author {
        url: None,
        name: said["name"].as_str()?.to_owned(),
        email: said["email"].as_str()?.to_owned(),
    };
    store().write_json(AUTHOR, &author).ok()
}

/// A repository named before its account was asked for: asked once, at the start.
pub(super) async fn learn_account() {
    let ship = configured();
    let Some(record) = load(&ship.store) else {
        return;
    };
    let Some(url) = link(&record.url) else {
        return;
    };
    if account_of(&ship.store).is_some() || (ship.accounts)(&url).is_none() {
        return;
    }
    let reason = format!("commit author {}", url.host_str().unwrap_or_default());
    if let Some((_, key)) = (ship.keys)(&record.entry, &reason) {
        ask_account(&ship, &url, &record.url, &key).await;
    }
}

/// git takes these over whatever a config says.
fn with_author(mut env: Value, account: Option<(String, String)>) -> Value {
    let (name, email) = account.unwrap_or_else(|| {
        let (name, email) = app_core::git_ref::NOBODY;
        (name.to_owned(), email.to_owned())
    });
    for who in ["AUTHOR", "COMMITTER"] {
        env[format!("GIT_{who}_NAME")] = json!(name);
        env[format!("GIT_{who}_EMAIL")] = json!(email);
    }
    env
}

fn store() -> SliceStore {
    Store::configured()
        .for_slice(SLICE_ID)
        .unwrap_or_else(|e| panic!("{e}"))
}

fn vault_keys(entry: &str, reason: &str) -> Option<(String, String)> {
    let who = app_platform::documents::crew_principal("repository", "Service");
    let got = app_platform::operations::call(
        "shared/vault",
        &who,
        "secret",
        json!({ "entry": entry, "reason": reason }),
        super::resources(),
    )
    .ok()?;
    Some((
        got["login"].as_str()?.to_owned(),
        got["secret"].as_str()?.to_owned(),
    ))
}

fn configured() -> Ship {
    Ship {
        store: Arc::new(store()),
        keys: vault_keys,
        accounts,
    }
}

pub(super) fn router() -> Router {
    routes(configured())
}

fn routes(ship: Ship) -> Router {
    Router::new()
        .route(
            "/",
            get(|State(ship): State<Ship>| async move {
                kept(&ship.store).map(Json).ok_or_else(|| {
                    fail(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "Could not read the repository",
                    )
                })
            })
            .put(
                |State(ship): State<Ship>, Json(record): Json<Record>| async move {
                    save(&ship, record).await
                },
            ),
        )
        .with_state(ship)
}

fn load(store: &SliceStore) -> Option<Record> {
    store.read_json::<Record>(RECORD).ok().flatten()
}

/// `https`, or plain `http` to this very computer; no name or password in the link.
fn link(url: &str) -> Option<reqwest::Url> {
    let parsed = reqwest::Url::parse(url.trim().trim_end_matches('/')).ok()?;
    let local = matches!(parsed.host_str(), Some("127.0.0.1" | "localhost"));
    let fits = (parsed.scheme() == "https" || parsed.scheme() == "http" && local)
        && parsed.host_str().is_some()
        && parsed.username().is_empty()
        && parsed.password().is_none()
        && parsed.query().is_none()
        && parsed.fragment().is_none();
    fits.then_some(parsed)
}

/// A client that follows a move only within the same host: the key goes nowhere else.
fn client() -> Option<reqwest::Client> {
    let same_host = reqwest::redirect::Policy::custom(|attempt| {
        let from = attempt.previous().first().and_then(|u| u.host_str());
        if from == attempt.url().host_str() && attempt.previous().len() < 5 {
            attempt.follow()
        } else {
            attempt.stop()
        }
    });
    reqwest::Client::builder()
        .redirect(same_host)
        .timeout(ASK)
        .build()
        .ok()
}

/// Asks the repository for its refs with the key.
async fn asked(url: &str, branch: &str, login: &str, key: &str) -> Result<(), &'static str> {
    let unreachable = "The repository does not answer: check the link and the network";
    let login = if login.is_empty() {
        "x-access-token"
    } else {
        login
    };
    let mut answer = client()
        .ok_or(unreachable)?
        .get(format!("{url}/info/refs?service=git-upload-pack"))
        .basic_auth(login, Some(key))
        .send()
        .await
        .map_err(|_| unreachable)?;
    match answer.status().as_u16() {
        200 => {}
        401 | 403 => return Err("The key does not fit the repository"),
        404 => return Err("Repository not found: check the link and the key's permissions"),
        300..=399 => return Err("The repository has moved: give the new link"),
        _ => return Err(unreachable),
    }
    let advertised = answer
        .headers()
        .get("content-type")
        .is_some_and(|t| t == "application/x-git-upload-pack-advertisement");
    if !advertised {
        return Err("There is no git repository at this link");
    }
    let mut refs = Vec::new();
    while let Some(part) = answer.chunk().await.map_err(|_| unreachable)? {
        if refs.len() + part.len() > MAX_REFS {
            return Err("The repository has too many branches");
        }
        refs.extend_from_slice(&part);
    }
    let refs = String::from_utf8_lossy(&refs);
    // A repository with no commit yet has no branch to name.
    let empty = !refs.contains(" refs/");
    let named = format!(" refs/heads/{branch}");
    let there = refs
        .split('\n')
        .any(|line| line.split('\0').next().is_some_and(|l| l.ends_with(&named)));
    if empty || there {
        Ok(())
    } else {
        Err("The repository has no such branch")
    }
}

async fn save(ship: &Ship, record: Record) -> Result<Json<Value>, Failure> {
    let parsed = link(&record.url).ok_or_else(|| refused("A link like https://… is needed"))?;
    let record = Record {
        url: record.url.trim().trim_end_matches('/').to_owned(),
        branch: record.branch.trim().to_owned(),
        entry: record.entry,
        aside: None,
        refused: None,
    };
    let branch = &record.branch;
    if branch.is_empty() || branch.len() > 200 || branch.chars().any(|c| c.is_control() || c == ' ')
    {
        return Err(refused("Give the branch"));
    }
    let reason = format!(
        "checking repository {}",
        parsed.host_str().unwrap_or_default()
    );
    let (login, key) = (ship.keys)(&record.entry, &reason)
        .ok_or_else(|| refused("Choose a vault entry with the key"))?;
    asked(&record.url, branch, &login, &key)
        .await
        .map_err(refused)?;
    ship.store.write_json(RECORD, &record).map_err(|_| {
        fail(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not save the repository",
        )
    })?;
    // The account of a key that was here before signs nothing more.
    let _ = ship.store.remove(AUTHOR);
    ask_account(ship, &parsed, &record.url, &key).await;
    Ok(Json(json!(record)))
}

/// What the address made of what the ship had kept before it was named, for `operations.rs`; the page says
/// it until the next save.
pub(super) fn pushed(said: &Value) -> Option<()> {
    let store = store();
    let Some(mut record) = store.read_json::<Record>(RECORD).ok()? else {
        return Some(());
    };
    if said["url"].as_str() != Some(&record.url) {
        return Some(());
    }
    record.aside = said["aside"].as_str().map(str::to_owned);
    record.refused = said["refused"].as_str().map(str::to_owned);
    store.write_json(RECORD, &record).ok()
}

/// The record, or `{}` when the ship has no repository; nothing when the record cannot be read.
fn kept(store: &SliceStore) -> Option<Value> {
    let record = store.read_json::<Record>(RECORD).ok()?;
    Some(record.map_or_else(|| json!({}), |record| json!(record)))
}

/// Where the ship's repository is, for `operations.rs`.
pub(super) fn source() -> Option<Value> {
    kept(&store())
}

/// What an agent's line is given, for `operations.rs`: who its commits are made by, and for the ship's
/// repository its link and branch, and git told to ask the vault for the key of that one host.
pub(super) fn line_env() -> Value {
    let store = store();
    let env = load(&store).map_or_else(|| json!({}), |record| env_of(&record));
    with_author(env, account_of(&store))
}

fn env_of(record: &Record) -> Value {
    let Some(url) = link(&record.url) else {
        return json!({});
    };
    let origin = url.origin().ascii_serialization();
    let host = url.host_str().unwrap_or_default();
    // The entry is named by its id: it stays when the entry is renamed, and has no character a shell reads.
    let entry: String = record
        .entry
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    let helper = format!(
        r#"!f() {{ test "$1" = get && curl -fsS -H "Authorization: Bearer $HORNHOOF_VAULT_LINE" -H "Content-Type: application/json" -d "{{\"name\":\"{entry}\",\"reason\":\"git: {host}\",\"git\":true}}" "$HORNHOOF_VAULT/take"; }}; f"#
    );
    let key = format!("credential.{origin}.helper");
    // GIT_CONFIG_PARAMETERS and not GIT_CONFIG_KEY_n: Codex hides variables named *KEY* from its commands.
    // The empty helper first: the computer's own helpers are not asked about this host.
    json!({
        "HORNHOOF_REPOSITORY": record.url,
        "HORNHOOF_REPOSITORY_BRANCH": record.branch,
        "GIT_CONFIG_PARAMETERS": format!("'{key}=' '{key}={helper}'"),
    })
}

#[cfg(test)]
#[path = "../tests/api.rs"]
mod tests;
