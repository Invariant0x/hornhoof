use std::collections::HashSet;
use std::process::Stdio;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout};
use tokio::time::timeout;

use super::session;

const INIT: &str =
    r#"{"id":1,"method":"initialize","params":{"clientInfo":{"name":"hornhoof","version":"2"}}}"#;
const READ: &str = r#"{"id":2,"method":"account/rateLimits/read"}"#;
const MAX_LINE: u64 = 1 << 20;
const WAIT: Duration = Duration::from_secs(40);

async fn line(r: &mut BufReader<ChildStdout>) -> Option<Value> {
    let mut s = String::new();
    match (&mut *r).take(MAX_LINE).read_line(&mut s).await {
        Ok(n) if n > 0 => serde_json::from_str(&s).ok(),
        _ => None,
    }
}

async fn send(w: &mut ChildStdin, msg: &str) -> Result<(), String> {
    w.write_all(format!("{msg}\n").as_bytes())
        .await
        .map_err(|_| "Codex is not accepting commands".to_string())
}

fn window(v: &Value) -> Option<Value> {
    let percent = v["usedPercent"]
        .as_f64()
        .filter(|p| (0.0..=100.0).contains(p))?;
    let minutes = v["windowDurationMins"].as_i64().filter(|m| *m > 0)?;
    let reset = v["resetsAt"].as_i64().filter(|r| *r > 0);
    Some(json!({"minutes": minutes, "percent": percent, "reset": reset}))
}

fn spawn(
    target: &super::profiles::Target,
) -> Result<(Child, ChildStdin, BufReader<ChildStdout>), String> {
    let mut cmd = session::cli(target)?;
    cmd.args(session::APP_SERVER)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let mut child = cmd
        .spawn()
        .map_err(|_| "Could not start Codex CLI".to_string())?;
    match (child.stdin.take(), child.stdout.take()) {
        (Some(w), Some(r)) => Ok((child, w, BufReader::new(r))),
        _ => Err("Codex CLI is unavailable".to_string()),
    }
}

async fn query(target: &super::profiles::Target) -> Result<Value, String> {
    let (_child, mut w, mut r) = spawn(target)?;
    send(&mut w, INIT).await?;
    loop {
        let m = line(&mut r)
            .await
            .ok_or("Codex exited without returning the limits")?;
        if m.get("error").is_some_and(|e| !e.is_null()) {
            return Err("Codex refused to read the limits. Sign in again".to_string());
        }
        match m["id"].as_i64() {
            Some(1) => {
                send(&mut w, r#"{"method":"initialized"}"#).await?;
                send(&mut w, READ).await?;
            }
            Some(2) => {
                let limits = &m["result"]["rateLimits"];
                let windows: Vec<Value> = ["primary", "secondary"]
                    .iter()
                    .filter_map(|k| window(&limits[*k]))
                    .collect();
                if windows.is_empty() {
                    return Err("The limits are unavailable now".to_string());
                }
                return Ok(json!({"available":true,"windows": windows}));
            }
            _ => {}
        }
    }
}

pub(super) async fn read(target: &super::profiles::Target) -> Result<Value, String> {
    timeout(WAIT, query(target))
        .await
        .map_err(|_| "Codex did not return the limits in 12 seconds".to_string())?
}

const MAX_PAGES: i64 = 10;
const MAX_MODELS: usize = 120;

fn list_request(id: i64, cursor: Option<&str>) -> String {
    let mut params = json!({"limit": 60, "includeHidden": false});
    if let Some(c) = cursor {
        params["cursor"] = json!(c);
    }
    json!({"id": id, "method": "model/list", "params": params}).to_string()
}

async fn list_models(target: &super::profiles::Target) -> Result<Value, String> {
    let (_child, mut w, mut r) = spawn(target)?;
    send(&mut w, INIT).await?;
    let mut out: Vec<Value> = Vec::new();
    let mut ids: HashSet<String> = HashSet::new();
    let mut cursors: HashSet<String> = HashSet::new();
    let mut page: i64 = 0;
    loop {
        let m = line(&mut r)
            .await
            .ok_or("Codex exited without returning the models")?;
        if m.get("error").is_some_and(|e| !e.is_null()) {
            return Err("Codex refused to list the models. Sign in again".to_string());
        }
        let Some(id) = m["id"].as_i64() else {
            continue;
        };
        if id == 1 {
            send(&mut w, r#"{"method":"initialized"}"#).await?;
            send(&mut w, &list_request(2, None)).await?;
            continue;
        }
        if id != 2 + page {
            continue;
        }
        for mut o in super::options::codex(&m["result"]) {
            let key = o["id"].as_str().unwrap_or("").to_string();
            if out.len() >= MAX_MODELS || key.is_empty() || !ids.insert(key) {
                continue;
            }
            if o["default"] == true && out.iter().any(|x| x["default"] == true) {
                o["default"] = json!(false);
            }
            out.push(o);
        }
        let next = m["result"]["nextCursor"]
            .as_str()
            .filter(|c| !c.is_empty())
            .map(str::to_string);
        match next {
            Some(c)
                if page + 1 < MAX_PAGES && out.len() < MAX_MODELS && cursors.insert(c.clone()) =>
            {
                page += 1;
                send(&mut w, &list_request(2 + page, Some(&c))).await?;
            }
            _ => break,
        }
    }
    if out.is_empty() {
        return Err("Codex returned no available models".to_string());
    }
    Ok(json!({"models": out}))
}

pub(super) async fn models(target: &super::profiles::Target) -> Result<Value, String> {
    timeout(WAIT, list_models(target))
        .await
        .map_err(|_| "Codex did not return the models in 12 seconds".to_string())?
}
