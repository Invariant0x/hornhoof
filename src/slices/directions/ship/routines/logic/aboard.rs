//! One independent ship per installation. The package, the world, is outside the web root.
//! This slice alone translates membership, completed construction and the project clock.
use app_core::access::Access;
use app_core::pause;
use app_platform::{access::person, documents, work::stopping};
use axum::{
    Extension, Json, Router,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::LazyLock,
    time::Duration,
};
use tokio::{
    sync::{Notify, watch},
    time::sleep,
};

#[path = "ship_port.rs"]
mod port;
#[path = "ship_process.rs"]
mod process;
#[path = "walk.rs"]
pub(crate) mod walk;

use super::model::crew::Member;

type Failure = &'static str;
type Result<T> = std::result::Result<T, Failure>;
static SYNC: Notify = Notify::const_new();
static RETRY: Notify = Notify::const_new();
static ALIASES: std::sync::RwLock<BTreeMap<String, String>> =
    std::sync::RwLock::new(BTreeMap::new());
static FACES: std::sync::RwLock<BTreeMap<String, String>> =
    std::sync::RwLock::new(BTreeMap::new());

#[derive(Clone)]
struct Link {
    ship: String,
    steps: tokio::sync::mpsc::Sender<walk::Request>,
    port: u16,
    key: String,
    version: String,
}

static LINK: LazyLock<watch::Sender<Result<Link>>> =
    LazyLock::new(|| watch::channel(Err("starting")).0);

pub fn enabled() -> bool {
    app_platform::ports::update::world().is_some()
}

pub(crate) fn ready() -> bool {
    LINK.borrow().is_ok()
}

pub fn routes() -> Router {
    Router::new()
        .route("/scene/live", get(port::live))
        .route("/scene/{*file}", get(port::asset))
}

pub async fn status(access: Option<Extension<Access>>) -> Response {
    if let Err(error) = person(access) {
        return error.into_response();
    }
    let body = if !enabled() {
        json!({"enabled":false})
    } else {
        match &*LINK.borrow() {
            Ok(link) => json!({"enabled":true,"ready":true,"version":link.version,
                "aliases": &*ALIASES.read().unwrap_or_else(|e| e.into_inner()),
                "faces": &*FACES.read().unwrap_or_else(|e| e.into_inner())}),
            // "starting" is also a world on its way: one that did not come says why instead.
            Err(reason) => waiting(
                app_platform::ports::update::world_failure().unwrap_or(reason),
                app_platform::ports::update::world_percent(),
            ),
        }
    };
    Json(body).into_response()
}

/// No world to show yet. While it is downloaded the page is told how far that is.
fn waiting(reason: &str, percent: Option<u8>) -> Value {
    let mut body = json!({"enabled":true,"ready":false,"reason":reason});
    if let Some(percent) = percent {
        body["percent"] = percent.into();
    }
    body
}

/// The bridge's "try again": a world that did not come is downloaded anew.
pub async fn again(access: Option<Extension<Access>>) -> Response {
    if let Err(error) = person(access) {
        return error.into_response();
    }
    app_platform::ports::update::world_again();
    // Wakes a world that stopped to wait; one that runs is not listening.
    RETRY.notify_waiters();
    StatusCode::NO_CONTENT.into_response()
}

fn current() -> std::result::Result<Link, StatusCode> {
    LINK.borrow()
        .clone()
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)
}

pub fn start() {
    let Some(root) = app_platform::ports::update::world() else {
        return;
    };
    pause::on_set(|| SYNC.notify_one());
    // Somebody who has just come may be written to at once, and is told who they are with that letter.
    app_platform::ports::crew::on_saved("shared/crew", |_, _| {
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn_blocking(read_crew);
        }
    });
    let mut stop = stopping::watch();
    tokio::spawn(async move {
        awaited(&root, &mut stop, || {
            let _ = read_crew();
        })
        .await;
        let mut delay = 1;
        while !*stop.borrow() {
            let result = process::run(&root, &mut stop).await;
            let message = result.err().unwrap_or("offline");
            if LINK.send_replace(Err(message)).is_ok() {
                delay = 1;
            }
            if *stop.borrow() {
                break;
            }
            eprintln!("Ship scene unavailable: {message}");
            // Opening an incompatible save over and over would also rotate its last good backup.
            // So these wait for the person's "try again".
            if matches!(message, "plan" | "saved_plan" | "yard" | "package" | "save") {
                tokio::select! {
                    _ = stop.changed() => break,
                    _ = RETRY.notified() => {}
                }
                let _ = LINK.send_replace(Err("starting"));
                continue;
            }
            tokio::select! {
                _ = stop.changed() => break,
                _ = sleep(Duration::from_secs(delay)) => {}
            }
            delay = (delay * 2).min(30);
        }
    });
}

/// Until the world has come the reason stays "starting": the bridge says that it loads. A member has their character
/// without it, so the crew is read meanwhile.
async fn awaited(root: &Path, stop: &mut watch::Receiver<bool>, meanwhile: fn()) {
    while !root.is_dir() && !*stop.borrow() {
        let _ = tokio::task::spawn_blocking(meanwhile).await;
        tokio::select! {
            _ = stop.changed() => {}
            _ = sleep(Duration::from_secs(2)) => {}
        }
    }
}

/// Who has which body, by their id in the package.
type Bodies = BTreeMap<String, String>;

#[derive(PartialEq)]
struct Project {
    bodies: Bodies,
    /// Who is aboard, as the package reads it.
    crew: Value,
    plan: Value,
    flying: bool,
}

/// The body of the package's own person.
const OWN: &str = "ivan";

/// The bodies of the package that fit a member. New ones go to the end.
fn family(member: &Value) -> &'static [&'static str] {
    let family = member["avatar"]
        .as_u64()
        .filter(|n| *n < 100)
        .map(|portrait| {
            if app_core::character::portrait_is_female(portrait) {
                "female"
            } else {
                "male"
            }
        })
        .or_else(|| member["gender"].as_str());
    match family {
        Some("female") => &[
            "f02", "f04", "f05", "f06", "f07", "f08", "f10", "f14", "f16",
        ],
        Some("male") => &["m01", "m03", "m06"],
        _ => &[
            "f02", "f04", "m01", "m03", "f05", "m06", "f06", "f07", "f08", "f10", "f14", "f16",
        ],
    }
}

/// The body of each agent of the crew, aboard or lost with the ship. Who has one in `before` keeps it, whatever they
/// are called now. A new one gets the body of their family that the fewest wear. The package holds one person of its
/// own: whoever is called so takes that body while nobody has it.
fn bodies(crew: &Value, before: &Bodies) -> Bodies {
    let all = super::ship::members(crew, &mut BTreeSet::new());
    let record = |id: &str| {
        let mut members = crew["members"].as_array().into_iter().flatten();
        members.find(|m| m["id"] == id).unwrap_or(&Value::Null)
    };
    let mut worn = Bodies::new();
    for member in &all {
        let id = physical_id(&member.id);
        let fits = |body: &str| body == OWN || family(record(&member.id)).contains(&body);
        if let Some(body) = before.get(&id).filter(|body| fits(body)) {
            worn.insert(id, body.clone());
        }
    }
    for member in &all {
        let id = physical_id(&member.id);
        let wearing = |body: &str| worn.values().filter(|b| *b == body).count();
        let body = if member.name == "Ivan" && wearing(OWN) == 0 {
            Some(OWN)
        } else if worn.contains_key(&id) {
            None
        } else {
            family(record(&member.id)).iter().copied().min_by_key(|body| wearing(body))
        };
        if let Some(body) = body {
            worn.insert(id, body.to_owned());
        }
    }
    worn
}

/// The package reserves its own captain and supplies his seat. Do not add a substitute mind
/// or an idle script for a person while the agent transport is disconnected.
fn resident(member: &Member, bodies: &Bodies) -> Value {
    let id = physical_id(&member.id);
    json!({"id":id,"name":member.name,"body":bodies[&id],"at":1})
}

/// The portrait the installed package has for a body, as a file below its assets.
fn face(world: &Path, body: &str) -> Option<String> {
    let file = format!("people/{body}.webp");
    world.join("app/assets").join(&file).is_file().then_some(file)
}

/// The package seats the member with this role in the pilot's chair, in their own face and clothes: here
/// the first officer.
fn take_the_helm(record: &mut Value, id: &str, crew: &Value) {
    if documents::officer_of(crew) == Some(id) {
        record["role"] = json!("captain");
    }
}

// The product permits longer identifiers and Unicode. The package uses short ASCII identifiers.
// Reserve the alias namespace so that an original ID cannot collide with a translated one.
fn physical_id(id: &str) -> String {
    use sha2::{Digest, Sha256};
    if !id.is_empty()
        && id.len() <= 64
        && !id.starts_with("hh.")
        && !matches!(id, "captain" | "helm" | "ship" | "alarm" | "roster")
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.:-".contains(&b))
    {
        return id.into();
    }
    let hash = format!("{:x}", Sha256::digest(id.as_bytes()));
    format!("hh.{}", &hash[..48])
}

/// The crew as the records have it now. What the character of each member is goes out to the work instructions.
fn read_crew() -> Result<(documents::Records, super::model::Context)> {
    let keys = ["shared/crew", "shared/goals", "shared/assignments"];
    let saved = documents::read_records(&keys).ok_or("project")?;
    let shared = super::service::shared();
    let catalog = shared.lock().map_err(|_| "crew")?.ctx.catalog.clone();
    let ctx = super::ship::context_from(
        &|key| saved.values.get(key).cloned(),
        saved.modules.clone(),
        catalog,
    );
    let crew = saved.values.get("shared/crew").unwrap_or(&Value::Null);
    app_core::character::set_decisions(crew["characterDecisions"] == true);
    if let Some(cards) = shared.lock().map_err(|_| "crew")?.take_in(&ctx) {
        app_core::character::publish(cards);
    }
    Ok((saved, ctx))
}

/// `before`: the bodies given so far.
fn project(before: &Bodies) -> Result<Project> {
    let (saved, ctx) = read_crew()?;
    let crew = saved.values.get("shared/crew").unwrap_or(&Value::Null);
    let mut people = Vec::new();
    let world = app_platform::ports::update::world();
    let mut aliases = BTreeMap::new();
    let mut faces = BTreeMap::new();
    let bodies = bodies(crew, before);
    for member in &ctx.members {
        let mut record = resident(member, &bodies);
        take_the_helm(&mut record, &member.id, crew);
        if let Some(world) = &world {
            if let Some(file) = record["body"].as_str().and_then(|body| face(world, body)) {
                faces.insert(member.id.clone(), file);
            }
            record["mind"] = walk::binding(&member.id);
        }
        if record["id"] != member.id {
            aliases.insert(member.id.clone(), physical_id(&member.id));
        }
        people.push(record);
    }
    *ALIASES.write().map_err(|_| "crew")? = aliases;
    *FACES.write().map_err(|_| "crew")? = faces;
    let goal = saved.values.get("shared/goals").unwrap_or(&Value::Null);
    let flying = !ctx.aimless && goal["title"].as_str().is_some_and(|s| !s.trim().is_empty());
    let plan = app_platform::operations::call(
        "directions/ship/shipyard",
        &documents::crew_principal("world", "World"),
        "installed_plan",
        json!({}),
        super::super::resources(),
    )
    .map_err(|_| "yard")?;
    // The initial record is the pilot cabin. The issuer supplies all other rooms via plan.
    let missing: Vec<_> = (2..=26).collect();
    Ok(Project {
        bodies,
        crew: json!({"installation":"hornhoof","people":people,"missing":missing}),
        plan,
        flying,
    })
}

#[cfg(test)]
#[path = "../tests/aboard_tests.rs"]
mod tests;
