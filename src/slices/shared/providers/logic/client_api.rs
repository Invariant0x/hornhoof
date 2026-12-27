//! F94: the versions of the CLIs as the owner sees them, the button that takes a newer one, and the run that
//! takes them by itself (`contract/clients.json`).
use super::super::resources;
use super::client_trial;
use super::client_update::{DOWNLOAD, Trial, Updater, Verdict};
use super::clients::{self, Client, Downloading, triple};
use super::lane::Cli;
use super::{Shared, fail, lane, profiles, read_object};
use app_platform::documents;
use axum::{
    Json,
    body::Body,
    extract::{Extension, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};
use std::{collections::HashMap, path::PathBuf, time::Duration};

pub(super) const REGISTRY: &str = "https://registry.npmjs.org";
const AGAIN: Duration = Duration::from_secs(24 * 60 * 60);

/// Whether a newer version of the client can be taken here; Antigravity publishes no checksums.
fn updatable(client: Client) -> bool {
    client != Client::Antigravity
}

/// What runs Kimi.
pub(super) fn node() -> PathBuf {
    resources()
        .env_path("HORNHOOF_NODE_BIN")
        .ok()
        .flatten()
        .unwrap_or_else(|| "/usr/local/bin/node".into())
}

fn room(bytes: u64) -> bool {
    app_platform::storage::Store::configured().disk_has(bytes)
}

fn trial() -> Trial {
    |client, file| {
        Box::pin(async move {
            match clients::shelf() {
                Some(shelf) => {
                    client_trial::run(&shelf, client, &file, &node(), client_trial::SCREEN).await
                }
                None => Verdict::Silent,
            }
        })
    }
}

fn updater() -> Option<Updater> {
    Some(Updater {
        shelf: clients::shelf()?,
        registry: REGISTRY.into(),
        room,
        trial: trial(),
        image: Client::image,
        node: node(),
    })
}

fn lane_of(client: Client) -> Option<Cli> {
    match client {
        Client::Claude => Some(Cli::Claude),
        Client::Kimi => Some(Cli::Kimi),
        Client::OpenCode => Some(Cli::OpenCode),
        Client::Antigravity => Some(Cli::Antigravity),
        // A Codex line on another file is ended by its own reaper once it is at no turn.
        Client::Codex => None,
    }
}

/// Whether a line or a sign-in of the client would find no file to start.
pub(super) fn missing(client: Client) -> bool {
    resources().in_container() && updater().is_some_and(|u| !u.present(client))
}

/// The client is there for a line or a sign-in: one the image does not hold is fetched from its publisher
/// first. Outside the container the clients are the host's own. `Err`: the code of what went wrong.
pub(super) async fn ready(client: Client) -> Result<(), &'static str> {
    if !missing(client) {
        return Ok(());
    }
    let updater = updater().ok_or(DOWNLOAD)?;
    updater
        .ensure(client, clients::pin(client).ok_or(DOWNLOAD)?)
        .await
}

/// The answer to a sign-in whose client is not here yet: it is being fetched, or that failed.
pub(super) fn coming(client: Client) -> Response {
    let told = updater()
        .zip(clients::pin(client))
        .ok_or(DOWNLOAD)
        .and_then(|(updater, pin)| {
            let version = pin.version.clone();
            updater.coming(client, pin).map(|_| version)
        });
    match told {
        Ok(version) => {
            Json(json!({"status": "fetching", "client": client.name(), "version": version}))
                .into_response()
        }
        Err(code) => not_fetched(code),
    }
}

/// What the person is told when [`ready`] failed.
pub(super) fn not_fetched(code: &str) -> Response {
    refused(
        StatusCode::BAD_GATEWAY,
        code,
        "Could not download the provider's program. Try again.",
    )
}

/// Lanes of the client still on another file than the one in use serve no further turn.
async fn renew(state: &Shared, client: Client) {
    if let (Some(cli), Some(file)) = (lane_of(client), clients::downloaded(client)) {
        state.lanes.renew_client(cli, &file).await;
    }
}

/// One client, under the `Downloading` the caller took: its newest release asked, taken when newer, and the
/// lanes on an older file replaced.
async fn take_newest(state: &Shared, updater: &Updater, client: Client, _downloading: Downloading) {
    if let Some(release) = updater.latest(client).await {
        // The record keeps why it was not taken.
        let _ = updater.take(client, release).await;
    }
    renew(state, client).await;
}

/// Which clients a connected subscription runs: only those are downloaded by themselves.
fn wanted() -> Vec<Client> {
    let kinds = profiles::connected_kinds();
    Client::ALL
        .into_iter()
        .filter(|c| updatable(*c))
        .filter(|c| kinds.iter().any(|k| Client::of_profile(k) == *c))
        .collect()
}

/// [`Updater::drop_former`] of the installed server's clients.
pub(super) fn drop_former() {
    if let Some(updater) = updater() {
        updater.drop_former();
    }
}

/// In the installed server: what was downloaded before is checked and put in use, then every day the
/// publisher is asked and newer versions of the clients in use are taken.
pub(super) fn keep_current(state: &Shared) {
    if !resources().in_container() || cfg!(test) {
        return;
    }
    let weak = std::sync::Arc::downgrade(state);
    tokio::spawn(async move {
        let Some(updater) = updater() else { return };
        for client in Client::ALL {
            let image = updater.image_version(client).await;
            let pinned = clients::pin(client).filter(|_| image.is_none());
            drop(updater.load(client, image, pinned.map(|p| p.version)).await);
        }
        // The clients of the subscriptions here that the image does not hold, before anyone asks for a line.
        for kind in profiles::kinds_in_use() {
            let _ = ready(Client::of_profile(&kind)).await;
        }
        while let Some(state) = weak.upgrade() {
            for client in wanted() {
                if let Some(downloading) = updater.shelf.start(client) {
                    take_newest(&state, &updater, client, downloading).await;
                }
            }
            drop(state);
            tokio::time::sleep(AGAIN).await;
        }
    });
}

async fn row(updater: &Updater, client: Client) -> Value {
    let record = updater.shelf.record(client);
    let in_use = updater.in_use(client).await;
    let newer = record.available.as_deref().and_then(triple) > in_use.as_deref().and_then(triple);
    let state = match () {
        // Also the first download of a client the image does not hold, which is no update.
        _ if updater.shelf.busy(client) => "downloading",
        // With nothing newer and a version in use, there is nothing an old error stands for.
        _ if record.error.is_some() && (newer || in_use.is_none()) => "failed",
        _ if !updatable(client) => "unsupported",
        _ if newer => "available",
        _ => "current",
    };
    json!({
        "client": client.name(),
        "inUse": in_use,
        "available": record.available,
        "state": state,
        "error": record.error.filter(|_| state == "failed"),
    })
}

fn captain(
    delegated: Option<Extension<app_core::access::Delegated>>,
    access: Option<Extension<app_core::access::Access>>,
) -> Result<(), Response> {
    let owner = delegated.is_none() && app_platform::access::captain(access).is_ok();
    match owner {
        true => Ok(()),
        false => Err(fail(
            StatusCode::FORBIDDEN,
            "Client versions are available only to the owner",
        )),
    }
}

fn refused(status: StatusCode, code: &str, error: &str) -> Response {
    (status, Json(json!({ "error": error, "code": code }))).into_response()
}

fn unavailable() -> Response {
    fail(
        StatusCode::SERVICE_UNAVAILABLE,
        "Client updates are unavailable",
    )
}

/// What the agent's running line was started with.
async fn line(state: &Shared, updater: &Updater, agent: &str) -> Value {
    let Some(client) = client_of(agent) else {
        return Value::Null;
    };
    let current = clients::downloaded(client).unwrap_or_else(|| (updater.image)(client));
    let running = match lane_of(client) {
        Some(cli) => state.lanes.line(agent, cli, Some(&current)).await,
        None => state.codex.line(agent, &current),
    };
    let Some(file) = running else {
        return Value::Null;
    };
    let version = match updater.shelf.version_at(&file) {
        Some(version) => Some(version),
        None => updater.image_version(client).await,
    };
    json!({ "client": client.name(), "version": version })
}

pub(super) async fn versions(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
    delegated: Option<Extension<app_core::access::Delegated>>,
    access: Option<Extension<app_core::access::Access>>,
) -> Response {
    if let Err(no) = captain(delegated, access) {
        return no;
    }
    let Some(updater) = updater() else {
        return unavailable();
    };
    let mut rows = Vec::new();
    for client in Client::ALL {
        rows.push(row(&updater, client).await);
    }
    let mut answer = json!({ "clients": rows });
    if let Some(agent) = query.get("agentId") {
        answer["line"] = line(&state, &updater, agent).await;
    }
    Json(answer).into_response()
}

/// The client of the agent's subscription.
fn client_of(agent: &str) -> Option<Client> {
    let crew = documents::read_records(&["shared/crew"])?;
    let assigned = lane::assignment::assignment(crew.values.get("shared/crew")?, agent)?;
    let target = profiles::confirmed(&assigned.profile_id).ok()?;
    Some(Client::of_profile(&target.kind))
}

pub(super) async fn update(
    State(state): State<Shared>,
    delegated: Option<Extension<app_core::access::Delegated>>,
    access: Option<Extension<app_core::access::Access>>,
    body: Body,
) -> Response {
    if let Err(no) = captain(delegated, access) {
        return no;
    }
    let value = match read_object(body).await {
        Ok(v) => v,
        Err(e) => return e,
    };
    let agent = value["agentId"].as_str().unwrap_or_default().to_owned();
    let Some(client) = client_of(&agent) else {
        return refused(
            StatusCode::NOT_FOUND,
            "agent_without_client",
            "The member has no subscription with a client",
        );
    };
    match updater() {
        Some(updater) => answer(state, updater, client).await,
        None => unavailable(),
    }
}

/// The publisher is asked behind the answer: what became of it is read by `client-versions`, which shows
/// `downloading` from this answer on.
async fn answer(state: Shared, updater: Updater, client: Client) -> Response {
    // The one button to try again.
    if resources().in_container() && !updater.present(client) {
        let shown = updater.shelf.start(client);
        tokio::spawn(async move {
            let _shown = shown;
            let _ = ready(client).await;
        });
    } else if updatable(client) {
        let Some(downloading) = updater.shelf.start(client) else {
            return refused(
                StatusCode::CONFLICT,
                "client_update_busy",
                "This client is already downloading",
            );
        };
        tokio::spawn(async move { take_newest(&state, &updater, client, downloading).await });
    }
    Json(json!({})).into_response()
}

#[cfg(test)]
#[path = "../tests/client_api_tests.rs"]
mod tests;
