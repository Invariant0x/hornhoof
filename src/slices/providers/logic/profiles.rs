use super::runtime::{self, Runtime};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    io::ErrorKind,
    os::unix::fs::DirBuilderExt,
    path::PathBuf,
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

fn root(name: &str) -> Result<Option<PathBuf>, String> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(|v| std::path::absolute(v).map_err(|_| "Storage path unavailable".to_owned()))
        .transpose()
}
pub(super) fn data_root() -> Result<PathBuf, String> {
    root("APP_DATA_DIR")?.map(Ok).unwrap_or_else(|| {
        std::env::current_dir()
            .map(|p| p.join("target/local-data"))
            .map_err(|_| "Storage path unavailable".into())
    })
}
pub(super) fn private_root() -> Result<PathBuf, String> {
    root("HORNHOOF_PRIVATE_DIR")?
        .map(Ok)
        .unwrap_or_else(data_root)
}
fn base() -> Result<PathBuf, String> {
    Ok(data_root()?.join("provider"))
}

pub(super) fn supported(kind: &str) -> bool {
    runtime::handles(kind) || matches!(kind, "plan" | "claude" | "kimi" | "antigravity")
}

pub(super) fn safe_id(id: &str) -> bool {
    runtime::filters::profile_id(id)
}

fn dir_of(id: &str) -> Result<PathBuf, String> {
    if !safe_id(id) {
        return Err("Недопустимый идентификатор профиля".into());
    }
    let b = base()?;
    Ok(if id == "main" {
        b.join("codex")
    } else {
        b.join("profiles").join(id)
    })
}

fn meta_path() -> Result<PathBuf, String> {
    Ok(base()?.join("profiles.json"))
}

fn load() -> Result<Meta, String> {
    let w = now_week();
    let mut m: Meta = match fs::read(meta_path()?) {
        Ok(b) => serde_json::from_slice(&b).map_err(|_| "Файл профилей повреждён")?,
        Err(e) if e.kind() == ErrorKind::NotFound => Meta {
            active: "main".into(),
            profiles: vec![],
        },
        Err(_) => return Err("Не удалось прочитать файл профилей".into()),
    };
    m.profiles.retain(|p| safe_id(&p.id) && supported(&p.kind));
    if !m.profiles.iter().any(|p| p.id == "main") {
        m.profiles.insert(
            0,
            Profile {
                id: "main".into(),
                name: "Основной".into(),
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
    let path = meta_path()?;
    if let Some(dir) = path.parent() {
        super::session::private_dir(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    let data = serde_json::to_vec_pretty(m).map_err(|_| "Не удалось сериализовать профили")?;
    fs::write(&tmp, data).map_err(|_| "Не удалось записать файл профилей")?;
    fs::rename(&tmp, &path).map_err(|_| "Не удалось сохранить файл профилей".into())
}

fn view(m: &Meta, pending: Option<&Profile>) -> Value {
    let listed = m.profiles.iter().filter(|p| p.confirmed == Some(true));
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

fn name_of(body: &Value) -> Result<String, String> {
    let n = body
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if n.is_empty() || n.chars().count() > 40 || n.chars().any(char::is_control) {
        return Err("Имя профиля: от 1 до 40 символов".into());
    }
    Ok(n)
}

fn find<'a>(m: &'a mut Meta, body: &Value) -> Result<&'a mut Profile, String> {
    let id = body.get("id").and_then(Value::as_str).unwrap_or("");
    m.profiles
        .iter_mut()
        .find(|p| p.id == id)
        .ok_or_else(|| "Профиль не найден".to_string())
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
    let home = if profile.kind == "plan"
        || (profile.kind == "api" && legacy.try_exists().map_err(|_| "Profile unavailable")?)
    {
        legacy
    } else {
        private_root()?
            .join("provider")
            .join(&profile.kind)
            .join(&profile.id)
    };
    if runtime::handles(&profile.kind) {
        super::session::private_dir(&base()?)?;
        super::session::private_dir(&base()?.join("profiles"))?;
        super::session::private_dir(&private_root()?.join("provider"))?;
        if home.exists() {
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
        .ok_or("Профиль не найден")?;
    target_for(profile)
}

pub(super) fn confirmed(id: &str) -> Result<Target, String> {
    let m = load()?;
    let profile = m
        .profiles
        .iter()
        .find(|p| p.id == id && p.confirmed == Some(true))
        .ok_or("Profile unavailable")?;
    target_for(profile)
}

async fn migrated(runtime: &Runtime) -> Result<Meta, String> {
    let mut m = load()?;
    let mut changed = false;
    for p in &mut m.profiles {
        if p.confirmed.is_some() {
            continue;
        }
        let t = target_for(p)?;
        match t.home.try_exists() {
            Ok(true) => {
                if let Ok(connected) = super::session::signed_in(&t, runtime).await {
                    p.confirmed = Some(connected);
                    changed = true;
                }
            }
            Ok(false) => p.confirmed = Some(false),
            Err(_) => {}
        }
    }
    if changed {
        save(&m)?
    }
    Ok(m)
}

pub(super) async fn list(runtime: &Runtime) -> Result<Value, String> {
    Ok(view(&migrated(runtime).await?, None))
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
        match id {
            Some(id) => self.profile.id == id,
            // A standalone POST /login {} always uses the saved profile.
            // An unrelated in-progress wizard must not intercept it.
            None => false,
        }
    }
    pub(super) fn target(&mut self) -> Result<Target, String> {
        let t = target_for(&self.profile)?;
        if self.owned.is_none() {
            super::session::private_dir(t.home.parent().ok_or("Папка недоступна")?)?;
            fs::DirBuilder::new()
                .mode(0o700)
                .create(&t.home)
                .map_err(|_| "Не удалось создать профиль")?;
            self.owned = Some(t.home.clone());
        }
        Ok(t)
    }
}
impl Drop for Draft {
    fn drop(&mut self) {
        if let Some(home) = self.owned.take() {
            let _ = fs::remove_dir_all(home);
        }
    }
}

pub(super) fn confirm(id: &str, draft: &mut Option<Draft>) -> Result<(), String> {
    if draft.as_ref().is_some_and(|d| d.matches(Some(id))) {
        let mut staged = draft.take().expect("matched candidate");
        let mut m = load()?;
        if m.profiles.iter().any(|p| p.id == id) {
            return Err("Профиль уже существует".into());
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
    let mut m = load()?;
    let p = m
        .profiles
        .iter_mut()
        .find(|p| p.id == id)
        .ok_or("Профиль не найден")?;
    if p.confirmed == Some(connected) {
        return Ok(());
    }
    p.confirmed = Some(connected);
    save(&m)
}

/// A delegated machine may only select a profile or stage a new one: the same boundary as
/// `providers/logic/facts.rs` (anything but `select`/`add` is refused by the port).
pub(super) const DELEGATED_DENIED: &str = "Not available from a remote machine";

pub(super) async fn change(
    body: &Value,
    draft: &mut Option<Draft>,
    runtime: &Runtime,
    delegated: bool,
) -> Result<Value, String> {
    let action = body.get("action").and_then(Value::as_str).unwrap_or("");
    if delegated && !matches!(action, "select" | "add") {
        return Err(DELEGATED_DENIED.into());
    }
    let mut m = migrated(runtime).await?;
    match action {
        "add" => {
            let kind = body["kind"]
                .as_str()
                .filter(|k| supported(k))
                .ok_or("Unknown provider")?;
            let name = name_of(body)?;
            if m.profiles
                .iter()
                .filter(|p| p.confirmed != Some(false))
                .count()
                >= MAX_PROFILES
            {
                return Err("Можно создать не более 10 профилей".into());
            }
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
                .ok_or_else(|| "Лимит: целое число от 0 до 10000".to_string())?;
            find(&mut m, body)?.limit = l;
        }
        "delete" => {
            let t = target_for(find(&mut m, body)?)?;
            if t.id == "main" {
                return Err("Основной профиль удалить нельзя".into());
            }
            if runtime::handles(&t.kind) {
                runtime
                    .call(&t, "setup", "forget", json!({}))
                    .await
                    .map_err(|_| "OpenCode profile unavailable")?;
            }
            let Target { id, home, .. } = t;
            match fs::remove_dir_all(&home) {
                Ok(_) => {}
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Err(_) => return Err("Не удалось удалить папку профиля".into()),
            }
            m.profiles.retain(|p| p.id != id);
            if m.active == id {
                m.active = "main".into();
            }
        }
        _ => return Err("Неизвестное действие".into()),
    }
    save(&m)?;
    *draft = None;
    Ok(view(&m, None))
}

pub(super) fn charge(id: &str) -> Result<(), String> {
    let mut m = load()?;
    let p = m
        .profiles
        .iter_mut()
        .find(|p| p.id == id)
        .ok_or("Профиль не найден")?;
    if p.limit > 0 && p.calls >= p.limit {
        return Err(format!(
            "Недельный лимит профиля «{}» исчерпан ({}/{})",
            p.name, p.calls, p.limit
        ));
    }
    p.calls += 1;
    // The caller verified CLI status before charging. A restored legacy
    // assignment can chat before anyone opens the profile picker.
    p.confirmed = Some(true);
    save(&m)
}
