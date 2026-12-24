//! F98: a subscription's sign-in moves between the computers of one owner: `take` reads it out of its profile, `put` writes
//! it into a profile of another installation. Only another installation's signed order asks either (never a browser).
//! A sign-in in files runs nothing: a client that renewed it here or there would leave the other copy dead. A key
//! does not change by itself, so the provider is asked once from here, as at connecting.
use super::super::runtime::endpoint::own_computer;
use super::super::setup;
use super::{
    MAX_PROFILES, Profile, Runtime, Target, granted, load, now_week, runtime, safe_id, save,
    target_for, writing,
};
use axum::http::StatusCode;
use serde_json::{Map, Value, json};

/// The most a sign-in's file holds: tokens and keys are a few kilobytes.
const MOST: u64 = 32 * 1024;
/// Where Antigravity keeps its sign-in without a keyring, as V1 found it: the files whose names say so.
const AGY_DIRS: [&str; 2] = [".gemini/antigravity-cli", ".config/antigravity"];
const FAILED: &str = "Не удалось перенести вход";
pub(in super::super) const NOT_CONNECTED: &str = "Подключение на этом компьютере не ответило";
pub(in super::super) const KEY_REFUSED: &str = "Провайдер не принял ключ с этого компьютера";
/// An address of the computer itself means another program, or nothing, on the next one.
pub(in super::super) const LOCAL_ADDRESS: &str =
    "Адрес модели указывает на этот компьютер: на другом он не заработает";

/// Whether `name` (from the profile's home) is a file of the sign-in of this kind, and nothing else is.
fn login_file(kind: &str, name: &str) -> bool {
    match kind {
        "claude" => matches!(name, "claude-oauth-token" | ".credentials.json"),
        "plan" => name == "auth.json",
        "antigravity" => AGY_DIRS.iter().any(|dir| {
            name.strip_prefix(dir)
                .and_then(|rest| rest.strip_prefix('/'))
                .is_some_and(|file| {
                    let lower = file.to_ascii_lowercase();
                    !file.contains('/')
                        && !file.starts_with('.')
                        && ["token", "secret", "cred", "oauth"]
                            .iter()
                            .any(|word| lower.contains(word))
                })
        }),
        _ => false,
    }
}

/// The sign-in's files that are there.
fn read_files(t: &Target) -> Result<Map<String, Value>, String> {
    let (dir, rel) = granted(&t.home).ok_or(FAILED)?;
    let mut names: Vec<String> = ["claude-oauth-token", ".credentials.json", "auth.json"]
        .map(str::to_owned)
        .to_vec();
    for folder in AGY_DIRS {
        if dir.stat(rel.join(folder)).is_ok_and(|s| s.is_dir()) {
            for entry in dir.list(rel.join(folder)).map_err(|_| FAILED)? {
                names.push(format!("{folder}/{}", entry.name.to_string_lossy()));
            }
        }
    }
    let mut files = Map::new();
    for name in names.into_iter().filter(|name| login_file(&t.kind, name)) {
        let path = rel.join(&name);
        if dir.stat(&path).is_ok_and(|s| s.is_file() && s.len <= MOST) {
            let text = dir.read_to_string(path).map_err(|_| FAILED)?;
            files.insert(name, Value::String(text));
        }
    }
    Ok(files)
}

pub(in super::super) async fn take(id: &str, runtime: &Runtime) -> Result<Value, String> {
    let m = load()?;
    let profile = m
        .profiles
        .iter()
        .find(|p| p.id == id && p.confirmed == Some(true))
        .ok_or("Профиль не найден")?;
    let t = target_for(profile)?;
    let mut out = json!({"kind": profile.kind, "name": profile.name, "limit": profile.limit});
    if runtime::keeps(&t.kind) {
        let settings = runtime
            .call(&t, "setup", "export", json!({}))
            .await
            .map_err(|_| FAILED)?;
        if own_computer(settings["baseUrl"].as_str().unwrap_or_default()) {
            return Err(LOCAL_ADDRESS.into());
        }
        out["settings"] = settings;
    } else {
        let files = read_files(&t)?;
        if files.is_empty() {
            return Err("Файлы входа не найдены: этот вид входа пока не переносится".into());
        }
        out["files"] = Value::Object(files);
    }
    Ok(out)
}

/// Writes the sign-in into the new home: whole or not at all. An error is the step that failed, for the log.
async fn fill(t: &Target, body: &Value, runtime: &Runtime) -> Result<(), &'static str> {
    let (dir, rel) = granted(&t.home).ok_or("folder")?;
    if runtime::keeps(&t.kind) {
        let settings = setup::settings(&body["settings"]);
        // The check of a connection, as when it is made: this computer reaches the provider before the old one
        // gives the key up.
        return match runtime.call(t, "setup", "configure", settings).await {
            Ok(data) if data["connected"] == true => Ok(()),
            Err(StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) => Err("key"),
            _ => Err("check"),
        };
    }
    let files = body["files"]
        .as_object()
        .filter(|f| !f.is_empty())
        .ok_or("files")?;
    for (name, text) in files {
        let text = text.as_str().filter(|_| login_file(&t.kind, name));
        let path = rel.join(name);
        if let Some(parent) = path.parent() {
            dir.create_dir_all(parent, 0o700).map_err(|_| "folder")?;
        }
        dir.write(&path, text.ok_or("files")?.as_bytes(), 0o600)
            .map_err(|_| "write")?;
    }
    Ok(())
}

/// What a failed `put` made goes; a home that stays is said aloud, it may hold the sign-in.
fn undo(t: &Target) {
    let removed = granted(&t.home).map(|(dir, rel)| dir.remove_dir_all(rel));
    if !matches!(removed, Some(Ok(_))) {
        eprintln!("sign-in not moved: the folder of profile {} stayed", t.id);
    }
}

/// `id` is the ship's, made of where the sign-in came from: a repeat writes the same profile again, never one more. The
/// owner's selection here stays.
pub(in super::super) async fn put(body: &Value, runtime: &Runtime) -> Result<(), String> {
    let field = |key: &str| body[key].as_str().unwrap_or_default().to_owned();
    let (id, kind, name) = (field("id"), field("kind"), field("name"));
    if !safe_id(&id) || id == "main" || name.is_empty() || name.chars().count() > 40 {
        return Err(FAILED.into());
    }
    let (there, count) = {
        let m = load()?;
        (m.profiles.iter().any(|p| p.id == id), m.profiles.len())
    };
    if !there && count >= MAX_PROFILES {
        return Err("Можно создать не более 10 профилей".into());
    }
    let profile = Profile {
        id,
        name,
        kind,
        calls: 0,
        limit: body["limit"].as_u64().unwrap_or(0),
        week: now_week(),
        confirmed: Some(true),
    };
    let t = target_for(&profile)?;
    super::super::session::private_dir(t.home.parent().ok_or(FAILED)?)?;
    super::super::session::private_dir(&t.home)?;
    if let Err(step) = fill(&t, body, runtime).await {
        eprintln!("sign-in not moved: profile {} failed at {step}", t.id);
        if !there {
            undo(&t);
        }
        let why = match step {
            "key" => KEY_REFUSED,
            "check" => NOT_CONNECTED,
            _ => FAILED,
        };
        return Err(why.into());
    }
    let _held = writing();
    let mut m = load()?;
    m.profiles.retain(|p| p.id != profile.id);
    m.profiles.push(profile);
    save(&m)
}

/// Takes the sign-in off this computer once it is at work on another: the profile goes whole; the main one stays in the
/// list, without its files, to be signed in again.
pub(in super::super) async fn drop_sign_in(id: &str, runtime: &Runtime) -> Result<(), String> {
    if id != "main" {
        let delete = json!({"action": "delete", "id": id});
        return super::change(&delete, &mut None, runtime, true)
            .await
            .map(|_| ());
    }
    let m = load()?;
    let profile = m
        .profiles
        .iter()
        .find(|p| p.id == id)
        .ok_or("Профиль не найден")?;
    let t = target_for(profile)?;
    let (dir, rel) = granted(&t.home).ok_or(FAILED)?;
    for name in read_files(&t)?.keys() {
        dir.remove_file(rel.join(name)).map_err(|_| FAILED)?;
    }
    super::set_connected(id, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_of_the_computer_itself_stays_on_it() {
        for url in [
            "http://localhost:11434/v1",
            "http://127.1.2.3/v1",
            "http://[::1]:8/v1",
            "http://host.docker.internal:1234/v1",
        ] {
            assert!(own_computer(url), "{url}");
        }
    }

    #[test]
    fn an_address_in_the_network_moves() {
        for url in [
            "https://localhost.example.com/v1",
            "http://192.168.1.20:11434/v1",
            "",
        ] {
            assert!(!own_computer(url), "{url}");
        }
    }

    #[test]
    fn only_the_files_of_the_sign_in_move() {
        assert!(login_file("plan", "auth.json"));
        assert!(login_file("claude", "claude-oauth-token"));
        assert!(login_file(
            "antigravity",
            ".gemini/antigravity-cli/oauth_creds.json"
        ));
        for (kind, name) in [
            ("plan", "../auth.json"),
            ("plan", "config.toml"),
            ("claude", ".claude.json"),
            ("antigravity", ".gemini/antigravity-cli/settings.json"),
            ("antigravity", ".gemini/antigravity-cli/brain/token"),
            ("antigravity", ".gemini/antigravity-cli-token"),
            ("kimi", "credentials/kimi"),
        ] {
            assert!(!login_file(kind, name), "{kind} {name}");
        }
    }
}
