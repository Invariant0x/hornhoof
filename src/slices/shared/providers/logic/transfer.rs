//! F98: a subscription's sign-in moves between the computers of one owner: `take` reads it out of its profile, `put` writes
//! it into a profile of another installation. Only another installation's signed order asks either (never a browser).
//! A sign-in in files runs nothing: a client that renewed it here or there would leave the other copy dead. A key
//! does not change by itself, so the provider is asked once from here, as at connecting.
use super::super::runtime::endpoint::own_computer;
use super::super::setup;
use super::{
    Profile, Runtime, Target, granted, load, room, runtime, safe_id, save, target_for, writing,
};
use axum::http::StatusCode;
use serde_json::{Map, Value, json};

/// The most a sign-in's file holds: tokens and keys are a few kilobytes.
const MOST: u64 = 32 * 1024;
/// Where Antigravity keeps its sign-in without a keyring, as V1 found it: the files whose names say so.
const AGY_DIRS: [&str; 2] = [".gemini/antigravity-cli", ".config/antigravity"];
const FAILED: &str = "Could not move the sign-in";
pub(in super::super) const NOT_CONNECTED: &str = "The connection on this computer did not answer";
pub(in super::super) const KEY_REFUSED: &str =
    "The provider did not accept the key from this computer";
/// An address of the computer itself means another program, or nothing, on the next one.
pub(in super::super) const LOCAL_ADDRESS: &str =
    "The model's address points to this computer: it will not work on another one";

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
        .ok_or("Profile not found")?;
    let t = target_for(profile)?;
    let mut out = json!({"kind": profile.kind, "name": profile.name});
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
            return Err("No sign-in files found: this kind of sign-in cannot be moved yet".into());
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
    let before = load()?;
    let there = before.profiles.iter().any(|p| p.id == id);
    if !there {
        room(&before)?;
    }
    let profile = Profile {
        id,
        name,
        kind,
        calls: 0,
        limit: 0,
        week: 0,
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

/// Takes the sign-in off this computer once it is at work on another, as a deletion does.
pub(in super::super) async fn drop_sign_in(id: &str, runtime: &Runtime) -> Result<(), String> {
    let delete = json!({"action": "delete", "id": id});
    super::change(&delete, &mut None, runtime, true)
        .await
        .map(|_| ())
}

/// The profile without the files of its sign-in: signed out it takes no place, and its folder stays.
pub(super) fn sign_out(id: &str) -> Result<(), String> {
    let m = load()?;
    let profile = m.profiles.iter().find(|p| p.id == id);
    let t = target_for(profile.ok_or("Profile not found")?)?;
    let (dir, rel) = granted(&t.home).ok_or(FAILED)?;
    for name in read_files(&t)?.keys() {
        dir.remove_file(rel.join(name)).map_err(|_| FAILED)?;
    }
    // Kimi's sign-in does not move between computers, so `read_files` leaves it out.
    if t.kind == "kimi" {
        match dir.remove_dir_all(rel.join("credentials")) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(FAILED.into()),
            _ => {}
        }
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
