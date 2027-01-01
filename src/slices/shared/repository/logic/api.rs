//! The ship's repository: its link, its branch and which entry of the vault is its key. Saving asks the
//! repository itself and says plainly what is wrong. Git of an agent's line goes to the real link and takes
//! the key from the vault when it asks for it.
use app_platform::storage::{SliceStore, Store};
use axum::{Json, Router, extract::State, http::StatusCode, routing::get};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::Arc, time::Duration};

const SLICE_ID: &str = "shared/repository";
const RECORD: &str = "repository/record.json";
/// The departments that have a repository of their own, by department id. One with no address is kept on the ship.
const DEPARTMENTS: &str = "repository/departments.json";
/// Two namings at once lose neither.
static NAMING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
const ASK: Duration = Duration::from_secs(30);
/// The most an advertisement of refs may weigh.
const MAX_REFS: usize = 4 << 20;
/// The account of the key, beside the record: an earlier version reads the record as it always did.
const AUTHOR: &str = "repository/author.json";

#[derive(Clone, PartialEq, Serialize, Deserialize)]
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
                    save(&ship, record, "").await
                },
            ),
        )
        .with_state(ship)
}

fn load(store: &SliceStore) -> Option<Record> {
    store.read_json::<Record>(RECORD).ok().flatten()
}

/// An address as it is kept and compared.
fn trimmed(url: &str) -> &str {
    url.trim().trim_end_matches('/')
}

fn link(url: &str) -> Option<reqwest::Url> {
    app_platform::git_address::parse(trimmed(url))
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

/// The record as it is kept, its link and the key it was asked with, when the repository answers that key.
/// `by` is who asked, for the vault's journal: empty for the page.
async fn checked(
    ship: &Ship,
    record: Record,
    by: &str,
) -> Result<(Record, reqwest::Url, String), Failure> {
    let (record, parsed) = formed(record)?;
    let reason = format!(
        "checking repository {}{by}",
        parsed.host_str().unwrap_or_default()
    );
    let (login, key) = (ship.keys)(&record.entry, &reason)
        .ok_or_else(|| refused("Choose a vault entry with the key"))?;
    asked(&record.url, &record.branch, &login, &key)
        .await
        .map_err(refused)?;
    Ok((record, parsed, key))
}

/// The link and the branch as they are kept, and nothing asked of the repository.
fn formed(record: Record) -> Result<(Record, reqwest::Url), Failure> {
    let parsed = link(&record.url).ok_or_else(|| refused("A link like https://… is needed"))?;
    let record = Record {
        url: trimmed(&record.url).to_owned(),
        branch: record.branch.trim().to_owned(),
        entry: record.entry,
        aside: None,
        refused: None,
    };
    if !app_core::git_ref::valid_branch(&record.branch) {
        return Err(refused("Give the branch"));
    }
    Ok((record, parsed))
}

fn unsaved() -> Failure {
    fail(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Could not save the repository",
    )
}

async fn save(ship: &Ship, record: Record, by: &str) -> Result<Json<Value>, Failure> {
    let (record, parsed, key) = checked(ship, record, by).await?;
    ship.store
        .write_json(RECORD, &record)
        .map_err(|_| unsaved())?;
    // The account of a key that was here before signs nothing more.
    let _ = ship.store.remove(AUTHOR);
    ask_account(ship, &parsed, &record.url, &key).await;
    Ok(Json(json!(record)))
}

/// Operation `connect`, for the tool `repository` of shared/settings, which refuses a member itself.
/// With `url` the ship's repository is saved as the page saves it, without it the one there is now is told. Blocks.
pub(super) fn connect(input: &Value) -> Value {
    let ids = |name: &str| {
        let who = app_platform::documents::crew_principal("repository", "Service");
        let ask = json!({ "name": name });
        app_platform::operations::call("shared/vault", &who, "entry", ask, super::resources())
            .ok()
            .and_then(|said| said["id"].as_str().map(str::to_owned))
    };
    let agent = input["agent"].as_str().unwrap_or_default();
    let agent = app_platform::documents::stored_member_name("shared/crew", agent);
    let by = format!(", asked by {agent}");
    app_platform::tools::waited(connected(&configured(), input, &by, ids))
}

async fn connected(
    ship: &Ship,
    input: &Value,
    by: &str,
    ids: impl Fn(&str) -> Option<String>,
) -> Value {
    let word = |key: &str| input[key].as_str().unwrap_or_default().trim();
    if word("url").is_empty() {
        return match kept(&ship.store) {
            Some(record) if record["url"].is_string() => json!({ "done": record.to_string() }),
            Some(_) => json!({ "done": "No outside repository is connected." }),
            None => json!({ "refused": "Could not read the repository" }),
        };
    }
    let Some(entry) = ids(word("key")) else {
        let why = format!("There is no record named \"{}\" in the vault.", word("key"));
        return json!({ "refused": why });
    };
    let branch = match word("branch") {
        "" => "main",
        branch => branch,
    };
    let record = Record {
        url: word("url").to_owned(),
        branch: branch.to_owned(),
        entry,
        aside: None,
        refused: None,
    };
    match save(ship, record, by).await {
        Ok(Json(record)) => {
            let url = record["url"].as_str().unwrap_or_default();
            let branch = record["branch"].as_str().unwrap_or_default();
            json!({ "done": format!("The ship's repository is {url}, branch {branch}.") })
        }
        Err((_, Json(why))) => json!({ "refused": why["error"] }),
    }
}

/// The repository of a department: at an address, asked as the ship's own is; with none, kept on the ship.
/// Without a vault entry none is put in, save the one the same address already had. An address with no key is
/// not kept, `true`: what the department has stays, and one with nothing gets a repository on the ship.
async fn name(ship: &Ship, department: &str, mut record: Record) -> Result<bool, Failure> {
    let _one = NAMING.lock().await;
    let mut all = departments(&ship.store).ok_or_else(unsaved)?;
    record.url = trimmed(&record.url).to_owned();
    if record.url.is_empty() {
        record.entry.clear();
    } else if record.entry.is_empty()
        && let Some(had) = all.get(department).filter(|had| had.url == record.url)
    {
        record.entry.clone_from(&had.entry);
    }
    let keyless = !record.url.is_empty() && record.entry.is_empty();
    if keyless {
        record = formed(record)?.0;
        if all.contains_key(department) {
            return Ok(true);
        }
        record.url.clear();
    } else if !record.url.is_empty() {
        record = checked(ship, record, "").await?.0;
    }
    if record.url.is_empty() {
        // Whatever branch was named, the ship starts its own repositories on main.
        record.branch = "main".to_owned();
    }
    all.insert(department.to_owned(), record);
    ship.store
        .write_json(DEPARTMENTS, &all)
        .map_err(|_| unsaved())?;
    Ok(keyless)
}

/// `None`: the record cannot be read now.
fn departments(store: &SliceStore) -> Option<BTreeMap<String, Record>> {
    let all = store.read_json(DEPARTMENTS).ok()?;
    Some(all.unwrap_or_default())
}

/// Operation `name`, on a thread that may wait: `{}`, that it has no key, or why it was not taken.
pub(super) fn named(input: &Value) -> Option<Value> {
    let word = |key: &str| input[key].as_str().unwrap_or_default().trim().to_owned();
    let department = word("department");
    if department.is_empty() {
        return None;
    }
    let branch = word("branch");
    let record = Record {
        url: word("url"),
        branch: if branch.is_empty() {
            "main".to_owned()
        } else {
            branch
        },
        entry: word("entry"),
        aside: None,
        refused: None,
    };
    let ship = configured();
    let done =
        tokio::runtime::Handle::try_current()
            .ok()?
            .block_on(name(&ship, &department, record));
    Some(match done {
        Ok(false) => json!({}),
        Ok(true) => json!({ "outcome": "keyless" }),
        Err((_, Json(why))) => json!({ "outcome": "refused", "message": why["error"] }),
    })
}

/// The departments as `shared/departments` tells them; `None` when it cannot be asked.
fn roster() -> Option<Value> {
    let who = app_platform::documents::crew_principal("repository", "Service");
    let asked = app_platform::operations::call(
        "shared/departments",
        &who,
        "roster",
        json!({}),
        super::resources(),
    );
    match asked {
        Ok(rows) => Some(rows),
        Err(app_platform::operations::OperationError::UnknownOwner) => Some(json!([])),
        Err(_) => None,
    }
}

/// What the address made of what the ship had kept before it was named, for `operations.rs`: the ship's page
/// says it, or the letters do for a department's, until the next naming.
pub(super) fn pushed(said: &Value) -> Option<()> {
    let store = store();
    let Some(url) = said["url"].as_str() else {
        return Some(());
    };
    let note = |record: &mut Record| {
        if let Some(aside) = said.get("aside") {
            record.aside = aside.as_str().map(str::to_owned);
        }
        record.refused = said["refused"].as_str().map(str::to_owned);
    };
    let ship = store.read_json::<Record>(RECORD).ok()?;
    if let Some(mut record) = ship.filter(|record| record.url == url) {
        let was = record.clone();
        note(&mut record);
        return if record == was {
            Some(())
        } else {
            store.write_json(RECORD, &record).ok()
        };
    }
    let _one = NAMING.blocking_lock();
    let mut all = departments(&store)?;
    let was = all.clone();
    all.values_mut().filter(|r| r.url == url).for_each(note);
    if all == was {
        return Some(());
    }
    store.write_json(DEPARTMENTS, &all).ok()
}

/// The record, or `{}` when the ship has no repository; nothing when the record cannot be read.
fn kept(store: &SliceStore) -> Option<Value> {
    let record = store.read_json::<Record>(RECORD).ok()?;
    Some(record.map_or_else(|| json!({}), |record| json!(record)))
}

/// Where a task works, for `operations.rs`. With `department`, that department's own repository or `{}`; with
/// `agent`, the one of their department, named beside it, or else the ship's; with `url`, the one at that
/// address or `{}`; with `all`, every department's and the ship's; with none of these, the ship's.
pub(super) fn source(input: &Value) -> Option<Value> {
    source_in(&store(), input, roster)
}

fn source_in(
    store: &SliceStore,
    input: &Value,
    roster: impl Fn() -> Option<Value>,
) -> Option<Value> {
    let own = departments(store)?;
    let told = |id: &str| {
        let record = own.get(id)?;
        let mut told = json!(record);
        told["department"] = json!(id);
        Some(told)
    };
    if input["all"] == true {
        // A roster that cannot be asked leaves them without names.
        let rows = (!own.is_empty()).then(&roster).flatten();
        let rows = rows.as_ref().and_then(Value::as_array);
        let mut all = serde_json::Map::new();
        for (id, record) in &own {
            let mut told = json!(record);
            if let Some(row) = rows.into_iter().flatten().find(|r| r["id"] == id.as_str()) {
                told["name"] = row["name"].clone();
            }
            all.insert(id.clone(), told);
        }
        return Some(json!({ "departments": all, "ship": kept(store)? }));
    }
    if let Some(url) = input["url"].as_str() {
        let at = |record: &Value| record["url"] == url;
        let ship = kept(store).filter(at);
        let found = ship.or_else(|| own.values().map(|r| json!(r)).find(at));
        return Some(found.unwrap_or_else(|| json!({})));
    }
    if let Some(id) = input["department"].as_str() {
        return Some(told(id).unwrap_or_else(|| json!({})));
    }
    if let Some(agent) = input["agent"].as_str().filter(|_| !own.is_empty()) {
        let rows = roster()?;
        let in_it = |row: &&Value| {
            let agents = row["agentIds"].as_array();
            agents.is_some_and(|a| a.iter().any(|id| id == agent))
        };
        let mine = rows.as_array().into_iter().flatten().find(in_it);
        if let Some(found) = mine.and_then(|row| told(row["id"].as_str()?)) {
            return Some(found);
        }
    }
    kept(store)
}

/// What an agent's line is given, for `operations.rs`: who its commits are made by, the link and branch of
/// the repository of `agent`'s department or else of the ship's, and the file of git's settings that ask the
/// vault for the key of each address the ship knows. The file is written anew each time, so an address named
/// later needs no new line.
pub(super) fn line_env(input: &Value) -> Value {
    let store = store();
    let (mut env, settings) = lines_in(&store, input, roster);
    if let Some(file) = written(&settings) {
        include(&mut env, &file);
    }
    with_author(env, account_of(&store))
}

/// Named as git's command line names it, read after the system's, the agent's and the repository's settings:
/// their helpers are cleared for the addresses of the ship.
fn include(env: &mut Value, file: &str) {
    let file = file.replace('\'', r"'\''");
    env["GIT_CONFIG_PARAMETERS"] = json!(format!("'include.path={file}'"));
}

/// One file for all the agents: what it says is of the ship. No key is in it.
fn written(settings: &str) -> Option<String> {
    let folder = super::resources().scratch("git").ok()?;
    folder.write("config", settings.as_bytes(), 0o600).ok()?;
    Some(folder.path().join("config").to_str()?.to_owned())
}

fn lines_in(
    store: &SliceStore,
    input: &Value,
    roster: impl Fn() -> Option<Value>,
) -> (Value, String) {
    let mine = source_in(store, input, roster).unwrap_or_default();
    let ship = load(store);
    let own = departments(store).unwrap_or_default();
    env_of(&mine, ship.iter().chain(own.values()))
}

/// A value of a git settings file.
fn quoted(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The link and branch of `mine` when it has a link, and git's settings for the addresses. A helper stands
/// for each address, with and without `.git`, so two repositories of one host may have two keys; and for each
/// host, the first record's key, for what else is there. git takes the last one that matches: the order of
/// the map puts a host before its addresses.
fn env_of<'a>(mine: &Value, records: impl Iterator<Item = &'a Record>) -> (Value, String) {
    let mut helpers = BTreeMap::new();
    for record in records {
        if let Some(url) = link(&record.url) {
            let helper = helper(record, url.host_str().unwrap_or_default());
            // As git compares it: the host in small letters however it was typed.
            let base = url.as_str().trim_end_matches('/').trim_end_matches(".git");
            let origin = url.origin().ascii_serialization();
            for at in [origin, base.to_owned(), format!("{base}.git")] {
                helpers.entry(at).or_insert_with(|| helper.clone());
            }
        }
    }
    let mut env = json!({});
    if let Some(url) = mine["url"].as_str().filter(|url| !url.is_empty()) {
        env["HORNHOOF_REPOSITORY"] = json!(url);
        env["HORNHOOF_REPOSITORY_BRANCH"] = mine["branch"].clone();
    }
    let mut settings = String::new();
    // The empty helper first: helpers named before are not asked about this address.
    for (url, helper) in helpers {
        settings.push_str(&format!(
            "[credential {}]\n\thelper =\n\thelper = {}\n",
            quoted(&url),
            quoted(&helper)
        ));
    }
    (env, settings)
}

fn helper(record: &Record, host: &str) -> String {
    // Built as JSON and single-quoted for sh: an entry id or name with spaces, hyphens, or Unicode stays intact.
    let body = json!({
        "name": record.entry,
        "reason": format!("git: {host}"),
        "git": true,
    })
    .to_string()
    .replace('\'', r"'\''");
    format!(
        r#"!f() {{ test "$1" = get && curl -fsS -H "Authorization: Bearer $(cat "$HORNHOOF_VAULT_LINE_FILE")" -H "Content-Type: application/json" -d '{body}' "$HORNHOOF_VAULT/take"; }}; f"#
    )
}

#[cfg(test)]
#[path = "../tests/api.rs"]
mod tests;
