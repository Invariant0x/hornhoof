//! F94: the versions of the CLIs as the owner sees them, the button that takes a newer one, and the run that
//! takes them by itself (`contract/clients.json`).
use super::super::resources;
use super::client_trial;
use super::client_update::{DOWNLOAD, Trial, Updater, Verdict};
use super::clients::{self, Client, triple};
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

// Off until the whole-turn trial (client_turn.rs) has passed on the real clients:
// `f94_the_real_clients_pass_the_trial` in client_trial_tests.rs.
const UPDATES: bool = false;

/// Whether a newer version of the client can be taken here; Antigravity publishes no checksums.
fn updatable(client: Client) -> bool {
    UPDATES && client != Client::Antigravity
}

fn node() -> PathBuf {
    resources()
        .env_path("HORNHOOF_NODE_BIN")
        .ok()
        .flatten()
        .unwrap_or_else(|| "/usr/local/bin/node".into())
}

fn room(bytes: u64) -> bool {
    app_platform::storage::Store::configured()
        .ensure_headroom(bytes)
        .is_ok()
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
        // A task's Codex line ends by its idle time and the next one takes the new version.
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
        "Не удалось скачать программу провайдера. Повторите.",
    )
}

/// Lanes of the client still on another file than the one in use serve no further turn.
async fn renew(state: &Shared, client: Client) {
    if let (Some(cli), Some(file)) = (lane_of(client), clients::downloaded(client)) {
        state.lanes.renew_client(cli, &file).await;
    }
}

/// One client: its newest release asked, taken when newer, and the lanes on the old one replaced.
async fn take_newest(state: &Shared, updater: &Updater, client: Client) {
    let Some(_downloading) = updater.shelf.start(client) else {
        return;
    };
    let Some(release) = updater.latest(client).await else {
        return;
    };
    // The record keeps why it was not taken.
    if updater.take(client, release).await == Ok(true) {
        renew(state, client).await;
    }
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
            let shelf = updater.shelf.clone();
            let _ = tokio::task::spawn_blocking(move || {
                shelf.load(client, image.as_deref());
                if let (None, Some(pin)) = (image, clients::pin(client)) {
                    shelf.drop_older(client, &pin.version);
                }
            })
            .await;
        }
        // The clients of the subscriptions here that the image does not hold, before anyone asks for a line.
        for kind in profiles::kinds_in_use() {
            let _ = ready(Client::of_profile(&kind)).await;
        }
        while let Some(state) = weak.upgrade() {
            for client in wanted() {
                take_newest(&state, &updater, client).await;
            }
            drop(state);
            tokio::time::sleep(AGAIN).await;
        }
    });
}

async fn row(updater: &Updater, client: Client) -> Value {
    let record = updater.shelf.record(client);
    let in_use = updater.in_use(client).await;
    let source = match updater.shelf.placed(client) {
        Some(_) => "downloaded",
        None => "image",
    };
    let newer = record.available.as_deref().and_then(triple) > in_use.as_deref().and_then(triple);
    // A client that is not there yet is shown as its download stands, updates or no updates.
    let missing = missing(client);
    let state = match () {
        _ if missing && updater.shelf.busy(client) => "downloading",
        _ if missing && record.error.is_some() => "failed",
        _ if !updatable(client) => "unsupported",
        _ if updater.shelf.busy(client) => "downloading",
        _ if record.error.is_some() => "failed",
        _ if newer => "available",
        _ => "current",
    };
    json!({
        "client": client.name(),
        "inUse": in_use,
        "source": source,
        "available": record.available,
        "state": state,
        "error": record.error.filter(|_| state == "failed"),
        "checkedAt": record.checked,
    })
}

fn local_owner(
    delegated: Option<Extension<app_core::access::Delegated>>,
    access: Option<Extension<app_core::access::Access>>,
) -> Result<(), Response> {
    let owner = delegated.is_none()
        && access.is_some_and(|Extension(a)| !a.external && a.user.is_some_and(|u| u.owner));
    match owner {
        true => Ok(()),
        false => Err(fail(
            StatusCode::FORBIDDEN,
            "Версии клиентов доступны только владельцу",
        )),
    }
}

fn refused(status: StatusCode, code: &str, error: &str) -> Response {
    (status, Json(json!({ "error": error, "code": code }))).into_response()
}

fn unavailable() -> Response {
    fail(
        StatusCode::SERVICE_UNAVAILABLE,
        "Обновление клиентов недоступно",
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
    let Some((file, busy)) = running else {
        return Value::Null;
    };
    let version = match updater.shelf.version_at(&file) {
        Some(version) => Some(version),
        None => updater.image_version(client).await,
    };
    json!({ "client": client.name(), "version": version, "busy": busy })
}

pub(super) async fn versions(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
    delegated: Option<Extension<app_core::access::Delegated>>,
    access: Option<Extension<app_core::access::Access>>,
) -> Response {
    if let Err(no) = local_owner(delegated, access) {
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
    if let Err(no) = local_owner(delegated, access) {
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
            "У сотрудника нет подписки с клиентом",
        );
    };
    match updater() {
        Some(updater) => answer(state, updater, client, &agent).await,
        None => unavailable(),
    }
}

/// The publisher is asked at once; a newer version is taken behind the answer.
async fn answer(state: Shared, updater: Updater, client: Client, agent: &str) -> Response {
    let mut lane = "none";
    // The one button to try again: the download goes on behind the answer.
    if missing(client) {
        tokio::spawn(ready(client));
        let mut row = row(&updater, client).await;
        row["state"] = "downloading".into();
        row["lane"] = lane.into();
        return Json(row).into_response();
    }
    if updatable(client) {
        let Some(downloading) = updater.shelf.start(client) else {
            return refused(
                StatusCode::CONFLICT,
                "client_update_busy",
                "Этот клиент уже скачивается",
            );
        };
        let release = updater.latest(client).await;
        let in_use = updater.in_use(client).await;
        let unfit = updater.shelf.record(client).unfit;
        let newer = release.filter(|r| {
            triple(&r.version) > in_use.as_deref().and_then(triple)
                && unfit.as_ref() != Some(&r.version)
        });
        let cli = lane_of(client);
        if let Some(release) = newer {
            let has = match cli {
                Some(cli) => state.lanes.has(agent, cli).await,
                None => false,
            };
            let mut row = row(&updater, client).await;
            row["lane"] = if has { "pending" } else { "none" }.into();
            tokio::spawn(async move {
                let _downloading = downloading;
                if updater.take(client, release).await == Ok(true) {
                    renew(&state, client).await;
                }
            });
            return Json(row).into_response();
        }
        drop(downloading);
        if let (Some(cli), Some(file)) = (cli, clients::downloaded(client)) {
            lane = match state.lanes.behind(agent, cli, &file).await {
                Some(true) => "after_turn",
                Some(false) => "restarted",
                None => "none",
            };
            renew(&state, client).await;
        }
    }
    let mut row = row(&updater, client).await;
    row["lane"] = lane.into();
    Json(row).into_response()
}

#[cfg(test)]
#[path = "../tests/client_api_tests.rs"]
mod tests;
