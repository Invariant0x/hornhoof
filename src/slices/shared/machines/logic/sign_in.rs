//! F98: the owner moves a subscription's sign-in between computers of the fleet (`local` is the ship itself). The ship
//! only carries it: from the answer of one computer into the order to another, through memory, never into a record or a log.
use super::{
    DataResult, Error, Result, Service, Shared, ask_newer, ask_node, policy, same_version,
};
use app_core::access::{Access, Delegated, Principal};
use app_platform::work::written_machine;
use axum::{Extension, Json, extract::State, http::StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;

const LOCAL: &str = "local";
/// The person the ship's own computer belongs to.
const CAPTAIN: &str = "captain";
/// The longest the new computer is waited for before anything of the sign-in is taken.
const ANSWERS_WITHIN: Duration = Duration::from_secs(10);
/// How often a copy that a computer could not take off yet is tried again.
const RELEASE_AGAIN: Duration = Duration::from_secs(10);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Move {
    from: String,
    to: String,
    profile_id: String,
    /// Who moves with it (`""`: nobody), so that the source waits for those turns alone. An earlier computer does not
    /// read it and waits for everyone.
    agent: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Release {
    machine: String,
    profile_id: String,
    /// Where the subscription lives now.
    into: Option<Place>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Place {
    machine: String,
    profile_id: String,
}

/// The captain, from their computer, a phone or the published address alike; no agent and no paired machine.
fn the_captain(access: &Access, delegated: &Option<Extension<Delegated>>) -> Result<Principal> {
    if delegated.is_some() {
        return Err(Error::DENIED);
    }
    app_platform::access::captain(Some(Extension(access.clone()))).map_err(|_| Error::DENIED)
}

/// A subscription stands only on the computers of its own person: its owner by the record of the crew, or, for a
/// sign-in the record does not have, the person of the computer it is on.
fn of_one_person(dir: &Shared, from: &str, profile: &str, to: &str) -> Result<()> {
    let person_of = |machine: &str| -> Result<String> {
        if machine == LOCAL {
            return Ok(CAPTAIN.to_owned());
        }
        dir.read(|book| book.fleet.machines.get(machine).map(|m| m.owner_id.clone()))?
            .ok_or(Error::INVALID)
    };
    let crew = dir.crew()?.read().ok_or(Error::STORAGE)?;
    let recorded = crew.subscriptions.iter().find(|s| {
        let at = written_machine(s, &Value::Null);
        s["profileId"] == profile && at.as_deref().unwrap_or(LOCAL) == from
    });
    let person = match recorded.and_then(|s| s["ownerId"].as_str()) {
        Some(owner) => owner.to_owned(),
        None => person_of(from)?,
    };
    if person_of(to)? != person {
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
    if !super::protocol::valid_id(machine) {
        return Err(Error::INVALID);
    }
    let told = ask_newer(dir, machine, "profiles", body).await?;
    // A version without this order refuses it as a wrong one.
    if told.0 == StatusCode::BAD_REQUEST && !same_version(dir, machine)? {
        return Err(Error::MACHINE_OUTDATED);
    }
    Ok(told)
}

/// A computer that has just gone still counts as online, and an order to it would stand for the whole term of a call:
/// it is asked for its list of subscriptions first, and one that says nothing is offline.
async fn answers_now(dir: &Shared, machine: &str) -> Result<()> {
    let within = dir.call_wait().min(ANSWERS_WITHIN);
    let asked = ask_node(dir, machine, "profiles", Value::Null);
    match tokio::time::timeout(within, asked).await {
        Ok(Err(refused)) if refused != Error::TIMEOUT => Err(refused),
        Ok(Ok(_)) => Ok(()),
        _ => Err(Error::MACHINE_OFFLINE),
    }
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

/// `POST /sign-in` `{from, to, profileId, agent}` → `{profileId}`: the sign-in of `profileId` of `from` stands on `to`
/// too. The record of the crew is the screen's to rewrite, and the copy left at `from` is taken off by `/sign-in/release`
/// after that. Refused before anything is taken: a computer that does not
/// answer, or one of another person than the subscription's.
pub(super) async fn copy(
    State(dir): State<Service>,
    Extension(access): Extension<Access>,
    delegated: Option<Extension<Delegated>>,
    Json(wanted): Json<Move>,
) -> DataResult {
    let who = the_captain(&access, &delegated)?;
    if wanted.from == wanted.to || wanted.profile_id.is_empty() {
        return Err(Error::INVALID);
    }
    let dir = dir.ok_or(Error::STORAGE)?;
    of_one_person(&dir, &wanted.from, &wanted.profile_id, &wanted.to)?;
    if wanted.to != LOCAL {
        answers_now(&dir, &wanted.to).await?;
    }
    let take = json!({"action": "take", "id": wanted.profile_id, "agent": wanted.agent});
    let (status, Json(mut sign_in)) = on(&dir, &wanted.from, take).await?;
    if !status.is_success() {
        return Ok((status, Json(sign_in)));
    }
    let id = copy_id(&wanted.from, &wanted.profile_id);
    // A copy put where one is still to be taken off stays.
    let (left, heir) = forget(&dir, &wanted.to, &id)?;
    sign_in["action"] = json!("put");
    sign_in["id"] = json!(id);
    let put = on(&dir, &wanted.to, sign_in).await;
    if !matches!(&put, Ok((status, _)) if status.is_success()) {
        // Nothing was put there: what was to be taken off still is.
        dir.update(|book| {
            let there = (wanted.to.clone(), id.clone());
            if left && !book.leftovers.contains(&there) {
                book.leftovers.push(there);
            }
            if let Some(heir) = heir {
                book.heirs.insert(heir_of(&wanted.to, &id), heir);
            }
            Ok(())
        })?;
    }
    let (status, told) = put?;
    if !status.is_success() {
        return Ok((status, told));
    }
    eprintln!(
        "sign-in moved: subscription {} from {} to {} by {}",
        wanted.profile_id, wanted.from, wanted.to, who.id
    );
    Ok((StatusCode::OK, Json(json!({ "profileId": id }))))
}

/// `POST /sign-in/release` `{machine, profileId, into}`: the copy that nobody works on any more is taken off. It is kept in
/// the book until the computer has done it, so a busy or absent one is asked again by the ship, after a restart too.
pub(super) async fn release(
    State(dir): State<Service>,
    Extension(access): Extension<Access>,
    delegated: Option<Extension<Delegated>>,
    Json(wanted): Json<Release>,
) -> DataResult {
    the_captain(&access, &delegated)?;
    let dir = dir.ok_or(Error::STORAGE)?;
    let left = (wanted.machine, wanted.profile_id);
    let into = wanted.into.map(|to| (to.machine, to.profile_id));
    dir.update(|book| {
        if !book.leftovers.contains(&left) {
            book.leftovers.push(left.clone());
        }
        if let Some(into) = &into {
            // Moved on before an earlier copy was taken off: what that one spent follows.
            let earlier = book.heirs.values_mut().filter(|heir| **heir == left);
            earlier.for_each(|heir| heir.clone_from(into));
            book.heirs.insert(heir_of(&left.0, &left.1), into.clone());
        }
        Ok(())
    })?;
    take_off(&dir, &left.0, &left.1).await?;
    Ok((StatusCode::OK, Json(json!({}))))
}

fn heir_of(machine: &str, profile: &str) -> String {
    format!("{machine}/{profile}")
}

/// The copy is no longer to be taken off. Given back: whether it was, and where its sums were to go.
fn forget(dir: &Shared, machine: &str, profile: &str) -> Result<(bool, Option<(String, String)>)> {
    dir.update(|book| {
        let before = book.leftovers.len();
        book.leftovers
            .retain(|kept| kept.0 != machine || kept.1 != profile);
        let heir = book.heirs.remove(&heir_of(machine, profile));
        Ok((book.leftovers.len() < before, heir))
    })
}

fn still_left(dir: &Shared, machine: &str, profile: &str) -> Result<bool> {
    dir.read(|book| {
        book.leftovers
            .iter()
            .any(|k| k.0 == machine && k.1 == profile)
    })
}

/// Whether a subscription of the crew is this very copy again. `None`: the crew cannot be read.
fn works_there(dir: &Shared, machine: &str, profile: &str) -> Option<bool> {
    let crew = dir.crew().ok()?.read()?;
    Some(crew.subscriptions.iter().any(|s| {
        let at = written_machine(s, &Value::Null);
        s["profileId"] == profile && at.as_deref().unwrap_or(LOCAL) == machine
    }))
}

/// Takes one kept copy off, unless the crew works on it again. It stays kept until the computer answers with success.
async fn take_off(dir: &Shared, machine: &str, profile: &str) -> Result<()> {
    // The list of a round is old by now: a copy put here since is no longer in the book.
    if !still_left(dir, machine, profile)? {
        return Ok(());
    }
    match works_there(dir, machine, profile) {
        None => return Ok(()),
        Some(false) => {
            // Asked again after the sums have travelled: a sign-in put back meanwhile stays.
            if !carry_spent(dir, machine, profile).await || !still_left(dir, machine, profile)? {
                return Ok(());
            }
            let done = on(dir, machine, json!({"action": "drop", "id": profile})).await;
            if !matches!(done, Ok((status, _)) if status.is_success()) {
                return Ok(());
            }
        }
        Some(true) => {}
    }
    forget(dir, machine, profile)?;
    Ok(())
}

/// F97: what the left copy spent goes to where the subscription lives now, before the copy's folder goes.
/// `false`: asked again at the next round. A computer of an earlier version gives and takes none.
async fn carry_spent(dir: &Shared, machine: &str, profile: &str) -> bool {
    // The place the screen named, while the crew is still there; the copy of a sign-in has another name than its
    // source (`main`), and a sign-in made by hand on each computer has nothing in common with the other.
    let key = heir_of(machine, profile);
    let named = dir.read(|book| book.heirs.get(&key).cloned()).ok();
    let named = named
        .flatten()
        .filter(|(to, id)| works_there(dir, to, id) == Some(true));
    let found = named.or_else(|| {
        let id = copy_id(machine, profile);
        lives_at(dir, machine, &id).map(|to| (to, id))
    });
    // Gone from the crew altogether: there is nowhere to carry to.
    let Some((to, id)) = found else {
        return true;
    };
    let earlier = |told: &DataResult| matches!(told, Err(e) if *e == Error::MACHINE_OUTDATED);
    let read = on(dir, machine, json!({"action": "spent", "id": profile})).await;
    let spent = match &read {
        Ok((status, Json(told))) if status.is_success() => told["spent"].clone(),
        _ => return earlier(&read),
    };
    if spent.as_object().is_none_or(|spent| spent.is_empty()) {
        return true;
    }
    let add = json!({"action": "add-spent", "id": id, "spent": spent});
    let added = on(dir, &to, add).await;
    matches!(&added, Ok((status, _)) if status.is_success()) || earlier(&added)
}

/// The computer, other than `left`, where a subscription of the crew is on the profile `id`.
fn lives_at(dir: &Shared, left: &str, id: &str) -> Option<String> {
    let crew = dir.crew().ok()?.read()?;
    crew.subscriptions.iter().find_map(|s| {
        let at = written_machine(s, &Value::Null);
        let at = at.as_deref().unwrap_or(LOCAL);
        (s["profileId"] == id && at != left).then(|| at.to_owned())
    })
}

pub(super) async fn release_kept(dir: &Shared) {
    for (machine, profile) in dir.read(|book| book.leftovers.clone()).unwrap_or_default() {
        // What it came to is in the book.
        let _ = take_off(dir, &machine, &profile).await;
    }
}

/// The ship's own round over the copies still to be taken off.
pub(in super::super) async fn keep_releasing() {
    let mut ticker = tokio::time::interval(RELEASE_AGAIN);
    loop {
        ticker.tick().await;
        if let Some(dir) = super::operating() {
            release_kept(&dir).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    // Carrying a sign-in and taking a copy off are the captain's: a member who is not changes only their own record.
    #[tokio::test]
    async fn a_member_who_is_not_the_captain_carries_no_sign_in_and_takes_none_off() {
        let access = || {
            Extension(Access {
                user: Some(Principal {
                    id: "guest".into(),
                    name: "Guest".into(),
                    email: String::new(),
                    owner: false,
                }),
                external: false,
                begin: Arc::new(|_| None),
                end: Arc::new(String::new),
            })
        };
        let wanted = Move {
            from: LOCAL.into(),
            to: "f".repeat(64),
            profile_id: "p1".into(),
            agent: None,
        };
        let carried = copy(State(None), access(), None, Json(wanted)).await;
        assert_eq!(carried.err(), Some(Error::DENIED));
        let taken = Release {
            machine: LOCAL.into(),
            profile_id: "p1".into(),
            into: None,
        };
        let released = release(State(None), access(), None, Json(taken)).await;
        assert_eq!(released.err(), Some(Error::DENIED));
    }

    #[tokio::test]
    async fn the_captain_carries_a_sign_in_through_the_published_address_too() {
        let access = |owner| {
            Extension(Access {
                user: Some(Principal {
                    id: "cap".into(),
                    name: "Captain".into(),
                    email: String::new(),
                    owner,
                }),
                external: true,
                begin: Arc::new(|_| None),
                end: Arc::new(String::new),
            })
        };
        let release_as = |owner| {
            let wanted = Release {
                machine: LOCAL.into(),
                profile_id: "p1".into(),
                into: None,
            };
            release(State(None), access(owner), None, Json(wanted))
        };
        // Past the check there is no fleet here to work with.
        assert_eq!(release_as(true).await.err(), Some(Error::STORAGE));
        assert_eq!(release_as(false).await.err(), Some(Error::DENIED));
    }

    #[test]
    fn a_copy_is_named_as_a_profile_may_be() {
        let machine = "f".repeat(64);
        for from in [LOCAL, machine.as_str()] {
            let id = copy_id(from, "main");
            let hex = id.strip_prefix('p').unwrap();
            assert!((1..=39).contains(&hex.len()), "{id}");
            assert!(hex.bytes().all(|b| b.is_ascii_hexdigit()), "{id}");
        }
        assert_eq!(copy_id(LOCAL, "p1f"), "p1f");
    }
}
