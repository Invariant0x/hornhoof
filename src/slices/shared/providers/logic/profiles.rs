use super::super::Dir;
use super::clients::Client;
use super::runtime::{self, Runtime};
use super::staging::granted;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_PROFILES: usize = 10;
const MAX_LIMIT: u64 = 10_000;

#[derive(Serialize, Deserialize, Clone)]
struct Profile {
    id: String,
    name: String,
    kind: String,
    calls: u64,
    limit: u64,
    week: u64,
    // Existing installations lack this field. Probe those homes once
    // through their own CLI without inspecting the credential files.
    #[serde(default)]
    confirmed: Option<bool>,
}

#[derive(Serialize, Deserialize)]
struct Meta {
    active: String,
    profiles: Vec<Profile>,
}

fn now_week() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() / 604_800)
        .unwrap_or(0)
}

const STORAGE: &str = "Storage path unavailable";

/// F101: the ship put this computer out: the profiles with their sign-ins and the rooms of its agents go.
/// The downloaded clients stay.
pub(in super::super) fn forget_ship() -> Result<(), String> {
    for grant in ["data", "private", "runtime"] {
        let dir = super::super::resources()
            .dir(grant)
            .map_err(|_| STORAGE.to_owned())?;
        dir.empty().map_err(|_| STORAGE.to_owned())?;
    }
    Ok(())
}

/// The provider's data folder: the `data` grant, `<data>/provider`, by its real path.
fn data() -> Result<Dir, String> {
    super::super::resources()
        .dir("data")
        .map_err(|_| STORAGE.to_owned())
}
/// The provider's private folder: the `private` grant, `<private>/provider` (the data folder's when no private
/// folder is configured), by its real path.
fn private() -> Result<Dir, String> {
    super::super::resources()
        .dir("private")
        .map_err(|_| STORAGE.to_owned())
}
fn base() -> Result<PathBuf, String> {
    Ok(data()?.path().to_path_buf())
}

/// Whether a profile home (a path built from a granted folder) is there; a link counts, as a name that is taken.
fn present(path: &Path) -> Result<bool, String> {
    let (dir, rel) = granted(path).ok_or("The profile is unavailable")?;
    match dir.stat(&rel) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(_) => Err("The profile is unavailable".into()),
    }
}

pub(super) fn supported(kind: &str) -> bool {
    runtime::keeps(kind) || matches!(kind, "plan" | "claude" | "kimi" | "antigravity")
}

pub(super) fn safe_id(id: &str) -> bool {
    runtime::filters::profile_id(id)
}

fn dir_of(id: &str) -> Result<PathBuf, String> {
    if !safe_id(id) {
        return Err("The profile identifier is not allowed".into());
    }
    let b = base()?;
    Ok(if id == "main" {
        b.join("codex")
    } else {
        b.join("profiles").join(id)
    })
}

const META: &str = "profiles.json";

/// The profiles file has no lock of its own, and each writer reads it, changes it and writes it whole. This is
/// the one lock of the process: a writer holds it from its read to its write, so two of them on two threads do
/// not drop each other's change. A read that writes nothing does not take it. Nobody awaits while holding it (a
/// std guard cannot be held over an await): the writers do their awaiting first and read the file after.
static WRITING: Mutex<()> = Mutex::new(());

fn writing() -> MutexGuard<'static, ()> {
    WRITING.lock().unwrap_or_else(|e| e.into_inner())
}

fn load() -> Result<Meta, String> {
    let w = now_week();
    let mut m: Meta = match data()?.read(META) {
        Ok(b) => serde_json::from_slice(&b).map_err(|_| "The profiles file is damaged")?,
        Err(e) if e.kind() == ErrorKind::NotFound => Meta {
            active: "main".into(),
            profiles: vec![],
        },
        Err(_) => return Err("Could not read the profiles file".into()),
    };
    m.profiles.retain(|p| safe_id(&p.id) && supported(&p.kind));
    if !m.profiles.iter().any(|p| p.id == "main") {
        m.profiles.insert(
            0,
            Profile {
                id: "main".into(),
                name: "Main profile".into(),
                kind: "plan".into(),
                calls: 0,
                limit: 0,
                week: w,
                confirmed: None,
            },
        );
    }
    for p in &mut m.profiles {
        if p.id == "main" {
            p.kind = "plan".into();
        }
        if p.week != w {
            p.week = w;
            p.calls = 0;
        }
    }
    if !m.profiles.iter().any(|p| p.id == m.active) {
        m.active = "main".into();
    }
    Ok(m)
}

fn save(m: &Meta) -> Result<(), String> {
    let dir = data()?;
    super::session::private_dir(dir.path())?;
    let bytes = serde_json::to_vec_pretty(m).map_err(|_| "Could not serialize the profiles")?;
    // Written whole beside the old file and renamed into place, as before.
    dir.write(META, &bytes, 0o600)
        .map_err(|_| "Could not save the profiles file".into())
}

/// The profile has a home, and its program is not on this computer yet: nobody can be asked whether its sign-in holds.
fn awaited(p: &Profile) -> bool {
    target_for(p).is_ok_and(|t| present(&t.home) == Ok(true))
        && super::client_api::missing(Client::of_profile(&p.kind))
}

fn view(m: &Meta, pending: Option<&Profile>) -> Value {
    view_with(m, pending, awaited)
}

fn view_with(m: &Meta, pending: Option<&Profile>, awaited: impl Fn(&Profile) -> bool) -> Value {
    // A subscription not probed yet (after a restore) does not vanish while its program is being fetched.
    let listed = m
        .profiles
        .iter()
        .filter(|p| p.confirmed == Some(true) || (p.confirmed.is_none() && awaited(p)))
        .collect::<Vec<_>>()
        .into_iter();
    let active = pending
        .map(|p| p.id.as_str())
        .or_else(|| {
            listed
                .clone()
                .any(|p| p.id == m.active)
                .then_some(m.active.as_str())
        })
        .unwrap_or("");
    let rows: Vec<_> = listed
        .chain(pending)
        .map(|p| {
            json!({
                "id":p.id,"kind":p.kind,"name":p.name,"calls":p.calls,"limit":p.limit,"week":p.week
            })
        })
        .collect();
    json!({ "active": active, "profiles": rows })
}

pub(super) fn name_of(body: &Value) -> Result<String, &'static str> {
    let n = body
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if n.is_empty() || n.chars().count() > 40 || n.chars().any(char::is_control) {
        return Err("Profile name: 1 to 40 characters");
    }
    Ok(n)
}

fn find<'a>(m: &'a mut Meta, body: &Value) -> Result<&'a mut Profile, String> {
    let id = body.get("id").and_then(Value::as_str).unwrap_or("");
    m.profiles
        .iter_mut()
        .find(|p| p.id == id)
        .ok_or_else(|| "Profile not found".to_string())
}

/// One more subscription fits: a profile that is signed out takes no place.
fn room(m: &Meta) -> Result<(), String> {
    let kept = m.profiles.iter().filter(|p| p.confirmed != Some(false));
    match kept.count() < MAX_PROFILES {
        true => Ok(()),
        false => Err("No more than 10 profiles can be created".into()),
    }
}

fn new_id(m: &Meta) -> String {
    let mut n = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(1);
    loop {
        let id = format!("p{:x}", n);
        if !m.profiles.iter().any(|p| p.id == id) {
            return id;
        }
        n += 1;
    }
}

// A profile binding is an opaque ID. Only this module resolves it into
// a private directory, never a caller-provided path or a fallback account.
#[derive(Clone)]
pub(super) struct Target {
    pub id: String,
    pub kind: String,
    pub home: PathBuf,
}

fn target_for(profile: &Profile) -> Result<Target, String> {
    if !safe_id(&profile.id) || !supported(&profile.kind) {
        return Err("Unknown profile".into());
    }
    let legacy = dir_of(&profile.id)?;
    // Every home is named from a granted folder's real path (on a Mac `/private/var/…`), so the runtime store
    // and the staging folders find the same profile under the same name.
    let home = if profile.kind == "plan" || (profile.kind == "api" && present(&legacy)?) {
        legacy
    } else {
        private()?
            .join(Path::new(&profile.kind).join(&profile.id))
            .map_err(|_| "Unknown profile")?
    };
    if runtime::keeps(&profile.kind) {
        super::session::private_dir(&base()?)?;
        super::session::private_dir(&base()?.join("profiles"))?;
        super::session::private_dir(private()?.path())?;
        if matches!(present(&home), Ok(true)) {
            super::session::private_dir(home.parent().ok_or("Storage path unavailable")?)?;
            super::session::private_dir(&home)?;
        }
    }
    Ok(Target {
        id: profile.id.clone(),
        kind: profile.kind.clone(),
        home,
    })
}

pub(super) fn target(id: Option<&str>) -> Result<Target, String> {
    let m = load()?;
    let selected = id.unwrap_or(&m.active);
    let profile = m
        .profiles
        .iter()
        .find(|p| p.id == selected)
        .ok_or("Profile not found")?;
    target_for(profile)
}

/// The kinds of the profiles whose sign-in is confirmed.
pub(super) fn connected_kinds() -> Vec<String> {
    load().map_or_else(
        |_| vec![],
        |m| {
            let connected = m.profiles.into_iter().filter(|p| p.confirmed == Some(true));
            connected.map(|p| p.kind).collect()
        },
    )
}

/// The kinds of the subscriptions that are connected, or not yet probed since a restore.
pub(super) fn kinds_in_use() -> Vec<String> {
    load().map_or_else(
        |_| vec![],
        |m| {
            let kept = m
                .profiles
                .into_iter()
                .filter(|p| p.confirmed != Some(false));
            kept.map(|p| p.kind).collect()
        },
    )
}

/// The profile `id` when its sign-in is confirmed. `None` is "not probed yet", so not confirmed (`settle` probes it).
pub(super) fn confirmed(id: &str) -> Result<Target, String> {
    let m = load()?;
    let profile = m
        .profiles
        .iter()
        .find(|p| p.id == id && p.confirmed == Some(true))
        .ok_or("The profile is unavailable")?;
    target_for(profile)
}

/// The probe of one profile whose state is not known (`confirmed` is `None`): its own CLI's status check, never a
/// turn and never a call beyond it, and only for a home that is there (none: not signed in, and not kept). The
/// CLI answers in seconds, and the file has no lock, so the answer is written by `record`, which reads the file
/// again. The answer is returned for the caller's own view of the profile.
async fn probe(p: &Profile, runtime: &Runtime) -> Result<Option<bool>, String> {
    let t = target_for(p)?;
    match present(&t.home) {
        Ok(true) => match super::session::signed_in(&t, runtime).await {
            Ok(connected) => {
                record(&p.id, connected)?;
                Ok(Some(connected))
            }
            Err(_) => Ok(None),
        },
        Ok(false) => Ok(Some(false)),
        Err(_) => Ok(None),
    }
}

/// Writes what a probe found for `id`: the file is read again, and only when `id` is still there and still
/// unknown does it get the answer. Nothing else is touched and there is no await between the read and the
/// write, so what others wrote while the CLI answered stays; an `id` that went is not written back.
fn record(id: &str, connected: bool) -> Result<(), String> {
    let _held = writing();
    let mut m = load()?;
    match m
        .profiles
        .iter_mut()
        .find(|p| p.id == id && p.confirmed.is_none())
    {
        Some(p) => {
            p.confirmed = Some(connected);
            save(&m)
        }
        None => Ok(()),
    }
}

async fn migrated(runtime: &Runtime) -> Result<Meta, String> {
    let unknown: Vec<Profile> = load()?
        .profiles
        .into_iter()
        .filter(|p| p.confirmed.is_none())
        .collect();
    let mut answers = Vec::new();
    for p in &unknown {
        if let Some(connected) = probe(p, runtime).await? {
            answers.push((&p.id, connected));
        }
    }
    // What the file holds now, with the answers: a profile written meanwhile is in it.
    let mut m = load()?;
    for (id, connected) in answers {
        if let Some(p) = m
            .profiles
            .iter_mut()
            .find(|p| p.id == *id && p.confirmed.is_none())
        {
            p.confirmed = Some(connected);
        }
    }
    Ok(m)
}

/// The saved profile `id` is written down as not signed in.
pub(super) fn signed_out(id: &str) -> bool {
    load().is_ok_and(|m| {
        m.profiles
            .iter()
            .any(|p| p.id == id && p.confirmed == Some(false))
    })
}

/// Before a chat turn or a read of limits: the profile `id`, when nobody has probed it yet, is probed now by the
/// same check a list makes (`probe`), so work with no list opened before it still finds a restored profile.
/// A draft, a removed profile and one already probed are left as they are.
/// `Err`: the program the check needs could not be fetched, its code.
pub(super) async fn settle(id: &str, runtime: &Runtime) -> Result<(), &'static str> {
    settle_with(id, runtime, super::client_api::ready).await
}

async fn settle_with(
    id: &str,
    runtime: &Runtime,
    ready: impl AsyncFn(Client) -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    let Ok(m) = load() else { return Ok(()) };
    if let Some(p) = m
        .profiles
        .iter()
        .find(|p| p.id == id && p.confirmed.is_none())
    {
        // Work sent before the program is here fetches it and waits.
        ready(Client::of_profile(&p.kind)).await?;
        let _ = probe(p, runtime).await;
    }
    Ok(())
}

pub(super) async fn list(runtime: &Runtime) -> Result<Value, String> {
    let meta = migrated(runtime).await?;
    let mut listed = view(&meta, None);
    // F100: whose account each listed sign-in is, where it tells.
    for row in listed["profiles"].as_array_mut().into_iter().flatten() {
        let Some(row) = row.as_object_mut() else {
            continue;
        };
        let profile = meta.profiles.iter().find(|p| row["id"] == p.id.as_str());
        if let Some(Ok(target)) = profile.map(target_for) {
            super::account::describe(&target, row);
        }
    }
    Ok(listed)
}

// The form receives the opaque ID it needs to continue, but the candidate
// never occupies a saved profile slot until the CLI acknowledges login.
pub(super) struct Draft {
    // Staged by a delegated machine: confirming must keep the owner's saved active profile.
    keep_active: bool,
    profile: Profile,
    owned: Option<PathBuf>,
}
impl Draft {
    pub(super) fn matches(&self, id: Option<&str>) -> bool {
        id == Some(self.profile.id.as_str())
    }
    pub(super) fn target(&mut self) -> Result<Target, String> {
        let t = target_for(&self.profile)?;
        if self.owned.is_none() {
            super::session::private_dir(t.home.parent().ok_or("The folder is unavailable")?)?;
            // A new folder only: a home that is already there is not taken over.
            let (dir, rel) = granted(&t.home).ok_or("Could not create the profile")?;
            if dir.exists(&rel) {
                return Err("Could not create the profile".into());
            }
            dir.create_dir_all(&rel, 0o700)
                .map_err(|_| "Could not create the profile")?;
            self.owned = Some(t.home.clone());
        }
        Ok(t)
    }
}
impl Drop for Draft {
    fn drop(&mut self) {
        if let Some((dir, rel)) = self.owned.take().as_deref().and_then(granted) {
            let _ = dir.remove_dir_all(rel);
        }
    }
}

pub(super) fn confirm(id: &str, draft: &mut Option<Draft>) -> Result<(), String> {
    if draft.as_ref().is_some_and(|d| d.matches(Some(id))) {
        let mut staged = draft.take().expect("matched candidate");
        let _held = writing();
        let mut m = load()?;
        if m.profiles.iter().any(|p| p.id == id) {
            return Err("The profile already exists".into());
        }
        staged.profile.confirmed = Some(true);
        if !staged.keep_active {
            m.active = id.to_owned();
        }
        m.profiles.push(staged.profile.clone());
        save(&m)?;
        staged.owned = None;
        Ok(())
    } else {
        set_connected(id, true)
    }
}

pub(super) fn set_connected(id: &str, connected: bool) -> Result<(), String> {
    let _held = writing();
    let mut m = load()?;
    let p = m
        .profiles
        .iter_mut()
        .find(|p| p.id == id)
        .ok_or("Profile not found")?;
    if p.confirmed == Some(connected) {
        return Ok(());
    }
    p.confirmed = Some(connected);
    save(&m)
}

/// A delegated machine may only select, stage, sign out or release a profile: the same boundary as
/// `providers/logic/facts.rs` (anything else is refused by the port).
pub(super) const DELEGATED_DENIED: &str = "Not available from a remote machine";

/// What a delete does before the file is written (it awaits OpenCode, so it cannot hold the lock): the profile's
/// OpenCode state and its folder go. The id of the profile removed.
async fn remove_home(m: &mut Meta, body: &Value, runtime: &Runtime) -> Result<String, String> {
    // Gone already (taken out in the sign-in window, or deleted before the record could be saved): deleted.
    let asked = body["id"].as_str().unwrap_or_default();
    if !m.profiles.iter().any(|p| p.id == asked) {
        return Ok(asked.to_owned());
    }
    // The main one stays in the list, signed out, for another sign-in.
    if asked == "main" {
        transfer::sign_out("main")?;
        return Ok(asked.to_owned());
    }
    let t = target_for(find(m, body)?)?;
    if runtime::keeps(&t.kind) {
        runtime
            .call(&t, "setup", "forget", json!({}))
            .await
            .map_err(|_| "OpenCode profile unavailable")?;
    }
    let Target { id, home, .. } = t;
    let (dir, rel) = granted(&home).ok_or("Could not delete the profile's folder")?;
    match dir.remove_dir_all(&rel) {
        Ok(_) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(_) => return Err("Could not delete the profile's folder".into()),
    }
    Ok(id)
}

pub(super) async fn change(
    body: &Value,
    draft: &mut Option<Draft>,
    runtime: &Runtime,
    delegated: bool,
) -> Result<Value, String> {
    let action = body.get("action").and_then(Value::as_str).unwrap_or("");
    if delegated && !matches!(action, "select" | "add" | "delete" | "sign-out") {
        return Err(DELEGATED_DENIED.into());
    }
    // The probes of the profiles nobody has probed (awaited) come first; the file is read again after them, under
    // the lock, and written before it is let go, so that what others wrote meanwhile stays.
    let mut seen = migrated(runtime).await?;
    let removed = if action == "delete" {
        Some(remove_home(&mut seen, body, runtime).await?)
    } else {
        None
    };
    if action == "sign-out" {
        transfer::sign_out(body["id"].as_str().unwrap_or_default())?;
    }
    let _held = writing();
    let mut m = load()?;
    match action {
        "add" => {
            let kind = body["kind"]
                .as_str()
                .filter(|k| supported(k))
                .ok_or("Unknown provider")?;
            let name = name_of(body)?;
            room(&m)?;
            let id = new_id(&m);
            let profile = Profile {
                id: id.clone(),
                name,
                kind: kind.into(),
                calls: 0,
                limit: 0,
                week: now_week(),
                confirmed: Some(false),
            };
            let staged = Draft {
                keep_active: delegated,
                profile,
                owned: None,
            };
            let reply = view(&m, Some(&staged.profile));
            *draft = Some(staged);
            return Ok(reply);
        }
        "select" => {
            let id = find(&mut m, body)?.id.clone();
            m.active = id;
            if delegated {
                return Ok(view(&m, None));
            }
        }
        "rename" => {
            let n = name_of(body)?;
            find(&mut m, body)?.name = n;
        }
        "limit" => {
            let l = body
                .get("limit")
                .and_then(Value::as_u64)
                .filter(|l| *l <= MAX_LIMIT)
                .ok_or_else(|| "Limit: a whole number from 0 to 10000".to_string())?;
            find(&mut m, body)?.limit = l;
        }
        "delete" => {
            let id = removed.expect("the removed profile of a delete");
            m.profiles.retain(|p| p.id != id || id == "main");
            if m.active == id {
                m.active = "main".into();
            }
        }
        // Done above: it takes the lock itself.
        "sign-out" => {}
        _ => return Err("Unknown action".into()),
    }
    save(&m)?;
    *draft = None;
    Ok(view(&m, None))
}

pub(super) fn charge(id: &str) -> Result<(), String> {
    let _held = writing();
    let mut m = load()?;
    let p = m
        .profiles
        .iter_mut()
        .find(|p| p.id == id)
        .ok_or("Profile not found")?;
    if p.limit > 0 && p.calls >= p.limit {
        return Err(format!(
            "The weekly limit of the profile \"{}\" is used up ({}/{})",
            p.name, p.calls, p.limit
        ));
    }
    p.calls += 1;
    // The caller verified CLI status before charging. A restored legacy
    // assignment is probed (`settle`) at its first turn, with no picker opened before it.
    p.confirmed = Some(true);
    save(&m)
}

/// Gives back a call [`charge`] counted for a turn marked at `at` (ms), only while the count is still of that week.
/// A write that fails leaves it counted.
pub(super) fn uncharge(id: &str, at: u64) {
    let _held = writing();
    let Ok(mut m) = load() else {
        return;
    };
    let week = at / 1000 / 604_800;
    let counted = m
        .profiles
        .iter_mut()
        .find(|p| p.id == id && p.week == week && p.calls > 0);
    if let Some(p) = counted {
        p.calls -= 1;
        let _ = save(&m);
    }
}

#[path = "transfer.rs"]
pub(super) mod transfer;

#[cfg(test)]
#[path = "../tests/profiles_tests.rs"]
mod tests;
