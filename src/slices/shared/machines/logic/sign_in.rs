//! F98: a person moves their own subscription's sign-in between computers of the fleet (`local` is the ship itself). The ship
//! only carries it: from the answer of one computer into the order to another, through memory, never into a record or a log.
//! The copy nobody works by any more is taken off by the screen, once its record says so.
use super::{DataResult, Error, Result, Service, Shared, ask_newer, policy, same_version};
use app_core::access::{Access, Delegated};
use axum::{Extension, Json, extract::State, http::StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};

const LOCAL: &str = "local";
/// The person the ship's own computer belongs to.
const CAPTAIN: &str = "captain";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Move {
    from: String,
    to: String,
    profile_id: String,
    /// Nobody stays at `from` to work by the subscription.
    last: bool,
}

/// The person of a computer; the ship's own is the captain's.
fn person_of(dir: &Shared, machine: &str) -> Result<String> {
    if machine == LOCAL {
        return Ok(CAPTAIN.to_owned());
    }
    dir.read(|book| book.fleet.machines.get(machine).map(|m| m.owner_id.clone()))?
        .ok_or(Error::INVALID)
}

/// A person carries their own subscription to their own computer, the captain too: whose it is says the record
/// of the crew, or, for a sign-in the record does not have, the computer it is on.
fn own_move(dir: &Shared, who: &str, wanted: &Move) -> Result<()> {
    let crew = dir.crew()?.read().ok_or(Error::STORAGE)?;
    let recorded = crew.subscriptions.iter().find(|s| {
        let at = s["machineId"].as_str().filter(|at| !at.is_empty());
        s["profileId"] == wanted.profile_id.as_str() && at.unwrap_or(LOCAL) == wanted.from
    });
    let person = match recorded.and_then(|s| s["ownerId"].as_str()) {
        Some(owner) => owner.to_owned(),
        None => person_of(dir, &wanted.from)?,
    };
    if person != who || person_of(dir, &wanted.to)? != who {
        return Err(Error::DENIED);
    }
    Ok(())
}

/// An order to the profiles of one computer. A refusal of another computer is its own answer, passed on as it is.
async fn on(dir: &Shared, machine: &str, body: Value) -> DataResult {
    if machine == LOCAL {
        let port = dir.port().ok_or(Error::RUNTIME_NOT_READY)?;
        let done = policy::invoke(&port, "profiles", Some(body)).await?;
        return Ok((StatusCode::OK, Json(done)));
    }
    let told = ask_newer(dir, machine, "profiles", body).await?;
    // A version without this order refuses it as a wrong one.
    if told.0 == StatusCode::BAD_REQUEST && !same_version(dir, machine)? {
        return Err(Error::MACHINE_OUTDATED);
    }
    Ok(told)
}

/// The id of the copy: that of the source, so that a repeat overwrites it. Every installation has a `main`, so the
/// copy of one gets a name of its own, in the shape a profile id has (`p` and up to 39 hex digits).
fn copy_id(from: &str, profile: &str) -> String {
    match (profile, from) {
        ("main", LOCAL) => "pa0".to_owned(),
        ("main", _) => format!("pa{}", &from[..from.len().min(30)]),
        _ => profile.to_owned(),
    }
}

/// `POST /sign-in` `{from, to, profileId, last}` → `{profileId}`: the sign-in of `profileId` of `from` stands on `to`
/// too. The record of the crew is the screen's to rewrite.
pub(super) async fn carry(
    State(dir): State<Service>,
    Extension(access): Extension<Access>,
    delegated: Option<Extension<Delegated>>,
    Json(wanted): Json<Move>,
) -> DataResult {
    let who = super::fleet_api::person(&access, &delegated)?;
    if wanted.from == wanted.to || wanted.profile_id.is_empty() {
        return Err(Error::INVALID);
    }
    let dir = dir.ok_or(Error::STORAGE)?;
    own_move(&dir, &who.id, &wanted)?;
    // Nothing is stopped or taken for a computer that is not there.
    if wanted.to != LOCAL {
        dir.read(|book| book.fleet.at_hand(&wanted.to))??;
    }
    let take = json!({"action": "take", "id": wanted.profile_id, "last": wanted.last});
    let (status, Json(mut sign_in)) = on(&dir, &wanted.from, take).await?;
    if !status.is_success() {
        return Ok((status, Json(sign_in)));
    }
    let id = copy_id(&wanted.from, &wanted.profile_id);
    sign_in["action"] = json!("put");
    sign_in["id"] = json!(id);
    let (status, told) = on(&dir, &wanted.to, sign_in).await?;
    if !status.is_success() {
        return Ok((status, told));
    }
    // The line of the journal: which subscription went where and who moved it.
    eprintln!(
        "sign-in moved: subscription {} from {} to {} by {}",
        wanted.profile_id, wanted.from, wanted.to, who.id
    );
    Ok((StatusCode::OK, Json(json!({ "profileId": id }))))
}
