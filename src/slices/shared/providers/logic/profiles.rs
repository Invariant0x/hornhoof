//! The subscriptions of the ship: id, name, kind and the chosen one. Each is a profile of the core under the same id;
//! the sign-in, its home and its keys are the core's.
use super::{
    super::Dir,
    core::{Known, signed_in},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io::ErrorKind,
    sync::{Mutex, MutexGuard},
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_PROFILES: usize = 10;
const MAIN: &str = "main";

#[derive(Serialize, Deserialize, Clone)]
pub(super) struct Profile {
    pub id: String,
    pub name: String,
    pub kind: String,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Meta {
    pub active: String,
    pub profiles: Vec<Profile>,
}

const STORAGE: &str = "Storage path unavailable";

fn data() -> Result<Dir, String> {
    super::super::resources()
        .dir("data")
        .map_err(|_| STORAGE.to_owned())
}

/// F101: the ship put this computer out: the profiles and the copies of its work here go.
pub(super) fn forget_files() -> Result<(), String> {
    for grant in ["data", "runtime"] {
        let dir = super::super::resources()
            .dir(grant)
            .map_err(|_| STORAGE.to_owned())?;
        dir.empty().map_err(|_| STORAGE.to_owned())?;
    }
    Ok(())
}

/// The client of the core that a kind of subscription works on.
pub(super) fn program(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "plan" | "codex_api" => "codex",
        "claude" => "claude",
        "kimi" => "kimi",
        "antigravity" => "antigravity",
        "grok" => "grok",
        "api" | "glm" | "custom_api" | "local_model" => "opencode",
        _ => return None,
    })
}

/// A kind that is connected by a form, with a key or an address: nobody signs it in at the provider's page.
pub(super) fn by_form(kind: &str) -> bool {
    kind == "codex_api" || program(kind) == Some("opencode")
}

pub(super) fn safe_id(id: &str) -> bool {
    id == MAIN
        || id.strip_prefix('p').is_some_and(|hex| {
            (1..=39).contains(&hex.len()) && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        })
}

const META: &str = "profiles.json";

/// The profiles file has no lock of its own, and each writer reads it, changes it and writes it whole. This is
/// the one lock of the process: a writer holds it from its read to its write. Nobody awaits while holding it.
static WRITING: Mutex<()> = Mutex::new(());

fn writing() -> MutexGuard<'static, ()> {
    WRITING.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) fn load() -> Result<Meta, String> {
    let mut m: Meta = match data()?.read(META) {
        Ok(b) => serde_json::from_slice(&b).map_err(|_| "The profiles file is damaged")?,
        Err(e) if e.kind() == ErrorKind::NotFound => Meta {
            active: MAIN.into(),
            profiles: vec![],
        },
        Err(_) => return Err("Could not read the profiles file".into()),
    };
    m.profiles.retain(|p| safe_id(&p.id) && program(&p.kind).is_some());
    if !m.profiles.iter().any(|p| p.id == MAIN) {
        let main = Profile {
            id: MAIN.into(),
            name: "Main profile".into(),
            kind: "plan".into(),
        };
        m.profiles.insert(0, main);
    }
    if !m.profiles.iter().any(|p| p.id == m.active) {
        m.active = MAIN.into();
    }
    Ok(m)
}

/// The one way the file is changed.
pub(super) fn update(change: impl FnOnce(&mut Meta)) -> Result<Meta, String> {
    let _held = writing();
    let mut m = load()?;
    change(&mut m);
    let bytes = serde_json::to_vec_pretty(&m).map_err(|_| "Could not serialize the profiles")?;
    // Written whole beside the old file and renamed into place.
    data()?
        .write(META, &bytes, 0o600)
        .map_err(|_| "Could not save the profiles file")?;
    Ok(m)
}

/// The list the page is shown: only the subscriptions whose sign-in the core has, and the one just being added.
pub(super) fn view(m: &Meta, core: &Known, added: Option<&Profile>) -> Value {
    let kept = m.profiles.iter().filter(|p| signed_in(core, &p.id));
    let listed: Vec<&Profile> = kept.chain(added).collect();
    let chosen = added.map_or(m.active.as_str(), |p| p.id.as_str());
    let active = match listed.iter().any(|p| p.id == chosen) {
        true => chosen,
        false => "",
    };
    let rows: Vec<_> = listed
        .iter()
        .map(|p| {
            let mut row = json!({"id":p.id,"kind":p.kind,"name":p.name});
            // Whose sign-in it is, as far as the core tells.
            for field in ["account", "mail", "plan"] {
                if let Some(said) = core.get(&p.id).and_then(|told| told[field].as_str()) {
                    row[field] = json!(said);
                }
            }
            row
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

/// Why a change of a profile that is not in the file is refused.
pub(super) const GONE: &str = "Profile not found";

/// One more subscription fits: a profile that is signed out takes no place.
pub(super) fn room(m: &Meta, core: &Known) -> Result<(), &'static str> {
    let kept = m.profiles.iter().filter(|p| signed_in(core, &p.id));
    match kept.count() < MAX_PROFILES {
        true => Ok(()),
        false => Err("No more than 10 profiles can be created"),
    }
}

pub(super) fn new_id(m: &Meta) -> String {
    let mut n = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(1, |d| d.as_nanos());
    loop {
        let id = format!("p{n:x}");
        if !m.profiles.iter().any(|p| p.id == id) {
            return id;
        }
        n += 1;
    }
}

#[cfg(test)]
#[path = "../tests/profiles_tests.rs"]
mod tests;
