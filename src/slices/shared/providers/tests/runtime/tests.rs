//! Targeted native Rust runtime tests covering F45 acceptance criteria,
//! endpoint security, sealed storage, loopback gateway, OpenCode sessions,
//! read-only tmux viewer, cancellation, pause gating, activity signals,
//! and storage headroom without any outbound network or real credentials.
use super::super::lane::tests::clean_child;
use super::*;
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{BufRead, BufReader, Read, Write},
    net::{IpAddr, TcpListener, TcpStream},
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex as StdMutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::time::timeout;

const TEST_KEY: &str = "fixture-only-secret-key";

/// Pure-Rust `opencode` stub invoked via `current_exe() --exact ...` from a
/// minimal launcher script. No external runtime or network is needed.
pub(crate) fn stub_launcher(dir: &Path, stub_filter: &str) -> PathBuf {
    stub_launcher_with(dir, stub_filter, "")
}

/// OC1: the stub OpenCode as a squatter: whatever port it is given, something listens there and answers
/// as OpenCode would, but it never says it listens (as a process that took the port before OpenCode, or an
/// OpenCode that failed with EADDRINUSE beside it). Every request it gets is written to `log`; after 3 s it
/// ends (98).
fn squatting_launcher(dir: &Path, stub_filter: &str, log: &Path) -> PathBuf {
    let extra = format!("export HORNHOOF_OC_SQUAT={:?}\n", log.to_string_lossy());
    stub_launcher_with(dir, stub_filter, &extra)
}

fn stub_launcher_with(dir: &Path, stub_filter: &str, extra: &str) -> PathBuf {
    let exe = env::current_exe().expect("test binary");
    let path = dir.join("opencode");
    let script = format!(
        "#!/bin/sh\nset -eu\nexport HORNHOOF_OC_STUB=1\nexport HORNHOOF_OC_A1=\"${{1-}}\"\nexport HORNHOOF_OC_A2=\"${{2-}}\"\nexport HORNHOOF_OC_A3=\"${{3-}}\"\nexport HORNHOOF_OC_A4=\"${{4-}}\"\nexport HORNHOOF_OC_A5=\"${{5-}}\"\n{extra}exec {:?} --exact {:?} --nocapture\n",
        exe.to_string_lossy(),
        stub_filter
    );
    fs::write(&path, script).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    path
}

pub(crate) fn tmux_stub(dir: &Path) -> PathBuf {
    let path = dir.join("tmux");
    let script = r#"#!/bin/sh
set -eu
sock=""
conf=""
while [ "$#" -gt 0 ]; do
  case "$1" in
    -u) shift ;;
    -S) sock="$2"; shift 2 ;;
    -f) conf="$2"; shift 2 ;;
    *) break ;;
  esac
done
case "${1-}" in
  has-session)
    test -f "$HOME/tmux.started"
    exit 0
    ;;
  new-session)
    grep -Fq 'default-shell /bin/false' "$conf"
    grep -Fq 'unbind -a' "$conf"
    # Where the terminal's pane is started and with what line (the lent copy of a fleet session is entered).
    pwd -P > "$HOME/tmux.cwd"
    printf '%s\n' "$@" > "$HOME/tmux.new"
    touch "$HOME/tmux.started"
    exit 0
    ;;
  capture-pane)
    printf '\033[36mМостик · pane\033[0m secret=%s\n' "${OPENCODE_SERVER_PASSWORD-}"
    exit 0
    ;;
  -C)
    test "${2-}" = "attach"
    test "${3-}" = "-r"
    IFS= read -r first || exit 0
    case "$first" in
      refresh-client\ -C\ *) ;;
      *) exit 9 ;;
    esac
    while IFS= read -r line; do
      case "$line" in
        *capture-pane*)
          printf '%%begin 1 2 1\nhh-cursor 0 0 1\n%%end 1 2 1\n%%begin 1 3 1\n\033[36mМостик · pane\033[0m secret=%s\n%%end 1 3 1\n' "${OPENCODE_SERVER_PASSWORD-}"
          printf '%%output %%0 \\033[36mfrom pty\\033[0m pass=%s\n' "${OPENCODE_SERVER_PASSWORD-}"
          ;;
        refresh-client\ -C\ *) printf '%s\n' "$line" >> "$HOME/tmux.resizes" ;;
      esac
    done
    exit 0
    ;;
  kill-server)
    rm -f "$HOME/tmux.started"
    touch "$HOME/tmux.killed"
    exit 0
    ;;
  *) exit 12 ;;
esac
"#;
    fs::write(&path, script).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    path
}

pub(crate) fn stub_filter_name(current_thread: &str) -> String {
    let prefix = current_thread
        .rsplit_once("::")
        .map(|(p, _)| p)
        .unwrap_or(current_thread);
    // Walk up to `api::runtime::tests::f45_stub_opencode`
    prefix
        .split("::api::")
        .next()
        .map(|head| format!("{head}::api::runtime::tests::f45_stub_opencode"))
        .unwrap_or_else(|| format!("{prefix}::f45_stub_opencode"))
}

#[test]
fn f45_stub_opencode() {
    if env::var_os("HORNHOOF_OC_STUB").is_none() {
        return;
    }
    let code = run_opencode_stub();
    std::process::exit(code);
}

fn run_opencode_stub() -> i32 {
    // Verify clean, secretless environment
    if env::var_os("HORNHOOF_PRIVATE_DIR").is_some() || env::var_os("APP_DATA_DIR").is_some() {
        return 2;
    }
    let Ok(raw_cfg) = env::var("OPENCODE_CONFIG_CONTENT") else {
        return 3;
    };
    if raw_cfg.contains(TEST_KEY) {
        return 5;
    }
    let Ok(cfg) = serde_json::from_str::<Value>(&raw_cfg) else {
        return 6;
    };
    if cfg["permission"]["*"] != "allow"
        || cfg["autoupdate"] != false
        || cfg["share"] != "disabled"
        || cfg["agent"]["orchestrator"]["tools"]["*"] != true
        || cfg["agent"]["orchestrator"]["permission"]["*"] != "allow"
    {
        return 7;
    }
    let base_url = cfg["provider"]["project"]["options"]["baseURL"]
        .as_str()
        .unwrap_or("");
    let api_key = cfg["provider"]["project"]["options"]["apiKey"]
        .as_str()
        .unwrap_or("");
    if !base_url.starts_with("http://127.0.0.1:") || !api_key.starts_with("hh-") {
        return 8;
    }
    let password = env::var("OPENCODE_SERVER_PASSWORD").unwrap_or_default();
    let home = env::var("HOME").unwrap_or_default();
    if password.is_empty() || home.is_empty() {
        return 9;
    }
    let local_state = PathBuf::from(&home).join("fixture.json");
    let a1 = env::var("HORNHOOF_OC_A1").unwrap_or_default();
    if a1 == "import" {
        let a2 = env::var("HORNHOOF_OC_A2").unwrap_or_default();
        let Ok(data) = fs::read(&a2) else {
            return 10;
        };
        if fs::write(&local_state, data).is_err() {
            return 11;
        }
        return 0;
    }
    if a1 != "serve" {
        return 12;
    }
    // OC1: `--port 0` (the system's free port, taken by OpenCode itself and said on stdout), or a port given.
    let Some(port) = env::var("HORNHOOF_OC_A5")
        .ok()
        .and_then(|s| s.parse::<u16>().ok())
    else {
        return 13;
    };
    let mut initial: Value = fs::read(&local_state)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_else(|| {
            json!({
                "info": { "id": format!("ses_{}", std::process::id()) },
                "messages": []
            })
        });
    if !initial["info"]["id"]
        .as_str()
        .is_some_and(|s| s.starts_with("ses_"))
    {
        initial["info"] = json!({ "id": format!("ses_{}", std::process::id()) });
    }
    let state = Arc::new(StdMutex::new(initial));
    let model_name = cfg["model"]
        .as_str()
        .unwrap_or("")
        .strip_prefix("project/")
        .unwrap_or("")
        .to_string();
    let model_limit = &cfg["provider"]["project"]["models"][&model_name]["limit"];
    if model_limit["context"].as_u64().is_none() || model_limit["output"].as_u64().is_none() {
        return 15;
    }
    let Ok(listener) = TcpListener::bind(("127.0.0.1", port)) else {
        return 14;
    };
    if let Some(log) = env::var_os("HORNHOOF_OC_SQUAT") {
        squat(listener, PathBuf::from(log));
        return 98;
    }
    let _ = fs::write(
        PathBuf::from(&home).join("serve.pid"),
        format!("{}\n", std::process::id()),
    );
    // The folder `serve` was started in: the working folder of the line.
    let _ = fs::write(
        PathBuf::from(&home).join("serve.cwd"),
        env::current_dir()
            .unwrap_or_default()
            .to_string_lossy()
            .as_bytes(),
    );
    // What `opencode serve` says once it listens (the line OC1 reads; the captain checks the real one).
    if port == 0 {
        let Ok(at) = listener.local_addr() else {
            return 14;
        };
        println!(
            "opencode server listening on http://127.0.0.1:{}",
            at.port()
        );
        let _ = std::io::stdout().flush();
    }
    let expected_auth = {
        use base64::Engine;
        format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode(format!("opencode:{password}"))
        )
    };
    for stream in listener.incoming().flatten() {
        let state = state.clone();
        let expected_auth = expected_auth.clone();
        let base_url = base_url.to_string();
        let api_key = api_key.to_string();
        let model_name = model_name.clone();
        std::thread::spawn(move || {
            handle_stub_conn(
                stream,
                &state,
                &expected_auth,
                &base_url,
                &api_key,
                &model_name,
            );
        });
    }
    0
}

/// The squatter: answers health and a session as OpenCode would, writes down every request (and whether it
/// carried the server's password), never says where it listens; ends after 3 s.
fn squat(listener: TcpListener, log: PathBuf) {
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let Some(req) = read_http_req(&mut stream) else {
                continue;
            };
            let auth = req.heads.iter().any(|(k, _)| k == "authorization");
            let line = format!("{} {} auth={auth}\n", req.method, req.path);
            let mut file = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&log)
                .unwrap();
            file.write_all(line.as_bytes()).unwrap();
            let body = if req.path == "/global/health" {
                json!({ "healthy": true })
            } else {
                json!({ "id": "ses_squatter" })
            };
            write_http_json(&mut stream, 200, &body);
        }
    });
    std::thread::sleep(Duration::from_secs(3));
}

struct StubReq {
    method: String,
    path: String,
    heads: Vec<(String, String)>,
    body: Vec<u8>,
}

fn read_http_req(stream: &mut TcpStream) -> Option<StubReq> {
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut first = String::new();
    if reader.read_line(&mut first).ok()? == 0 {
        return None;
    }
    let mut parts = first.trim().split(' ');
    let method = parts.next()?.to_string();
    let path = parts.next()?.to_string();
    let mut heads = Vec::new();
    let mut content_len = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).ok()? == 0 {
            break;
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            let k_low = k.to_ascii_lowercase();
            let v_trim = v.trim().to_string();
            if k_low == "content-length" {
                content_len = v_trim.parse().unwrap_or(0);
            }
            heads.push((k_low, v_trim));
        }
    }
    let mut body = vec![0u8; content_len];
    if content_len > 0 {
        reader.read_exact(&mut body).ok()?;
    }
    Some(StubReq {
        method,
        path,
        heads,
        body,
    })
}

fn write_http_json(stream: &mut TcpStream, status: u16, body: &Value) {
    let raw = serde_json::to_vec(body).unwrap_or_default();
    let head = format!(
        "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        raw.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&raw);
    let _ = stream.flush();
}

fn call_gateway(
    base_url: &str,
    api_key: &str,
    model_name: &str,
    parts: &Value,
) -> Option<(u16, String)> {
    let rest = base_url.strip_prefix("http://")?;
    let (host_port, base_path) = rest.split_once('/')?;
    let is_anthropic = base_url.ends_with("/v1");
    let suffix = if is_anthropic {
        "/messages"
    } else {
        "/chat/completions"
    };
    let full_path = format!("/{base_path}{suffix}");
    let payload = serde_json::to_vec(&json!({
        "model": model_name,
        "messages": parts,
        "stream": true
    }))
    .ok()?;
    let (auth_name, auth_val) = if is_anthropic {
        ("x-api-key", api_key.to_string())
    } else {
        ("Authorization", format!("Bearer {api_key}"))
    };
    let mut conn = TcpStream::connect(host_port).ok()?;
    let _ = conn.set_read_timeout(Some(Duration::from_secs(30)));
    let req = format!(
        "POST {full_path} HTTP/1.1\r\nHost: {host_port}\r\n{auth_name}: {auth_val}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        payload.len()
    );
    conn.write_all(req.as_bytes()).ok()?;
    conn.write_all(&payload).ok()?;
    conn.flush().ok()?;
    let mut raw = Vec::new();
    conn.read_to_end(&mut raw).ok()?;
    let head_end = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&raw[..head_end]).ok()?;
    let status: u16 = head.split_whitespace().nth(1)?.parse().ok()?;
    let body_raw = &raw[head_end + 4..];
    let decoded = if head
        .to_ascii_lowercase()
        .contains("transfer-encoding: chunked")
    {
        decode_chunked(body_raw)?
    } else {
        body_raw.to_vec()
    };
    Some((status, String::from_utf8_lossy(&decoded).into_owned()))
}

fn decode_chunked(mut src: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let crlf = src.windows(2).position(|w| w == b"\r\n")?;
        let size_str = std::str::from_utf8(&src[..crlf]).ok()?.trim();
        let len = usize::from_str_radix(size_str, 16).ok()?;
        src = &src[crlf + 2..];
        if len == 0 {
            return Some(out);
        }
        if src.len() < len + 2 {
            return None;
        }
        out.extend_from_slice(&src[..len]);
        src = &src[len + 2..];
    }
}

fn handle_stub_conn(
    mut stream: TcpStream,
    state: &Arc<StdMutex<Value>>,
    expected_auth: &str,
    base_url: &str,
    api_key: &str,
    model_name: &str,
) {
    let Some(StubReq {
        method,
        path,
        heads,
        body,
    }) = read_http_req(&mut stream)
    else {
        return;
    };
    let auth = heads
        .iter()
        .find(|(k, _)| k == "authorization")
        .map(|(_, v)| v.as_str())
        .unwrap_or("");
    if auth != expected_auth {
        write_http_json(&mut stream, 403, &json!({ "error": "unauthorized" }));
        return;
    }
    let sid = state.lock().unwrap()["info"]["id"]
        .as_str()
        .unwrap_or("")
        .to_string();
    let prefix = format!("/session/{sid}");
    if path == "/global/health" {
        write_http_json(&mut stream, 200, &json!({ "healthy": true }));
    } else if path == "/session" || path == prefix {
        let info = state.lock().unwrap()["info"].clone();
        write_http_json(&mut stream, 200, &info);
    } else if path == format!("{prefix}/message") && method == "GET" {
        let msgs = state.lock().unwrap()["messages"].clone();
        write_http_json(&mut stream, 200, &msgs);
    } else if path == format!("{prefix}/message") && method == "POST" {
        let Ok(input) = serde_json::from_slice::<Value>(&body) else {
            write_http_json(&mut stream, 400, &json!({ "error": "bad json" }));
            return;
        };
        let msg_id = input["messageID"].as_str().unwrap_or("");
        let Some((status, up_body)) = call_gateway(base_url, api_key, model_name, &input["parts"])
        else {
            write_http_json(&mut stream, 502, &json!({ "error": "gateway" }));
            return;
        };
        if !(200..300).contains(&status) {
            write_http_json(&mut stream, 502, &json!({ "error": "rejected" }));
            return;
        }
        let mut guard = state.lock().unwrap();
        let turn_num = 1 + guard["messages"].as_array().map_or(0, Vec::len) / 2;
        let reply_text = serde_json::from_str::<Value>(&up_body)
            .ok()
            .and_then(|v| {
                v["choices"][0]["message"]["content"]
                    .as_str()
                    .or_else(|| v["content"][0]["text"].as_str())
                    .map(str::to_string)
            })
            .unwrap_or_else(|| format!("reply {turn_num}"));
        let assistant = json!({
            "info": {
                "id": format!("asst_{turn_num}"),
                "role": "assistant",
                "parentID": msg_id,
                "providerID": "project",
                "modelID": "answered-model",
                "time": { "completed": 1 }
            },
            "parts": [
                { "type": "reasoning", "text": "hidden" },
                { "type": "text", "text": "hidden", "ignored": true },
                { "type": "text", "text": reply_text }
            ]
        });
        let user = json!({
            "info": { "id": msg_id, "role": "user" },
            "parts": input["parts"]
        });
        guard["messages"].as_array_mut().unwrap().push(user);
        guard["messages"]
            .as_array_mut()
            .unwrap()
            .push(assistant.clone());
        write_http_json(&mut stream, 200, &assistant);
    } else {
        write_http_json(&mut stream, 404, &json!({ "error": "not found" }));
    }
}

fn mock_ok(reply: &'static str) -> gateway::MockHandler {
    Arc::new(move |_req| {
        Box::pin(async move {
            Some(gateway::MockRes {
                status: 200,
                content_type: "application/json".into(),
                chunks: vec![
                    json!({"choices":[{"message":{"content": reply}}]})
                        .to_string()
                        .into_bytes(),
                ],
            })
        })
    })
}

/// Owner-only folders (0700) down to `path`, as the store wants them; the path back.
fn private_folders(path: PathBuf) -> PathBuf {
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&path)
        .unwrap();
    path
}

fn target_for(private: &Path, kind: &str, id: &str) -> Target {
    Target {
        id: id.into(),
        kind: kind.into(),
        home: private.join("provider").join(kind).join(id),
    }
}

/// The rows the profiles file has for these: a room's gateway sends nothing for a profile that is not in it. Only
/// for a test in a process of its own.
fn listed(profiles: &[(&str, &str)]) {
    let rows: Vec<_> = profiles
        .iter()
        .map(|(kind, id)| {
            json!({"id": id, "name": id, "kind": kind, "calls": 0, "limit": 0, "week": 0, "confirmed": true})
        })
        .collect();
    let file = json!({"active": "main", "profiles": rows}).to_string();
    let data = resources().dir("data").unwrap();
    data.write("profiles.json", file.as_bytes(), 0o600).unwrap();
}

#[test]
fn f45_01_endpoint_policy_normalization_and_ssrf_blocks() {
    let cases = [
        ("127.0.0.1", false, false),
        ("::1", false, false),
        ("::ffff:127.0.0.1", false, false),
        ("127.0.0.11", false, false),
        ("169.254.169.254", false, false),
        ("100.64.2.4", false, false),
        ("10.20.0.2", true, false),
        ("192.168.65.254", true, false),
        ("172.18.0.5", true, false),
        ("203.0.113.1", false, false),
        ("0.0.0.0", false, false),
        ("ff01::1", false, false),
        ("2002:7f00:1::", false, false),
        ("fc00::1", true, false),
        ("fe80::1", false, false),
        ("8.8.8.8", false, true),
    ];
    for (addr, local, external) in cases {
        let ip: IpAddr = addr.parse().unwrap();
        assert_eq!(endpoint::permitted(ip, false), external, "external {addr}");
        assert_eq!(endpoint::permitted(ip, true), local, "local {addr}");
    }

    assert_eq!(
        endpoint::host_mode_for(true, true),
        endpoint::HostMode::Container
    );
    assert_eq!(
        endpoint::host_mode_for(true, false),
        endpoint::HostMode::Native
    );
    assert_eq!(
        endpoint::host_mode_for(false, true),
        endpoint::HostMode::Native
    );
    assert_eq!(
        endpoint::host_mode_for(false, false),
        endpoint::HostMode::Native
    );

    for mode in [endpoint::HostMode::Native, endpoint::HostMode::Container] {
        for bad_url in [
            "http://example.com",
            "https://user:pass@public.example",
            "https://public.example/?token=fixture",
            "https://public.example/#anchor",
            "https://localhost/v1",
            "https://127.0.0.1",
            "https://127.0.0.11",
            "https://192.168.0.1",
            "https://[::1]",
            "https://169.254.169.254",
            "https://[fe80::1]",
        ] {
            let mut ep = Endpoint {
                model: "m".into(),
                protocol: Protocol::OpenAi,
                base_url: bad_url.into(),
                key: Secret::new(TEST_KEY.into()),
                revision: String::new(),
                served: String::new(),
            };
            assert!(
                endpoint::normalize_for(Kind::CustomApi, &mut ep, mode).is_err(),
                "{mode:?} custom_api {bad_url}"
            );
        }
        for bad_local in [
            "http://127.0.0.11:11434/v1",
            "http://127.0.0.2:11434/v1",
            "http://127.1:11434/v1",
            "http://2130706433:11434/v1",
            "http://[::ffff:127.0.0.1]:11434/v1",
            "http://[0:0:0:0:0:0:0:1]:11434/v1",
            "http://169.254.169.254/v1",
            "http://[fe80::1]/v1",
            "http://0.0.0.0:11434/v1",
            "http://[::]:11434/v1",
            "http://8.8.8.8:11434/v1",
        ] {
            let mut ep = Endpoint {
                model: "sample".into(),
                protocol: Protocol::OpenAi,
                base_url: bad_local.into(),
                key: Secret::new(String::new()),
                revision: String::new(),
                served: String::new(),
            };
            assert!(
                endpoint::normalize_for(Kind::LocalModel, &mut ep, mode).is_err(),
                "{mode:?} local_model {bad_local}"
            );
        }
    }

    // Container mode preserves host.docker.internal rewrite for exact loopback literals.
    for (input, expected) in [
        (
            "http://localhost:11434/v1/",
            "http://host.docker.internal:11434/v1",
        ),
        (
            "http://127.0.0.1:11434/v1/",
            "http://host.docker.internal:11434/v1",
        ),
        (
            "http://[::1]:11434/v1/",
            "http://host.docker.internal:11434/v1",
        ),
        (
            "http://192.168.1.50:11434/v1/",
            "http://192.168.1.50:11434/v1",
        ),
    ] {
        let mut ep = Endpoint {
            model: "sample".into(),
            protocol: Protocol::OpenAi,
            base_url: input.into(),
            key: Secret::new(String::new()),
            revision: String::new(),
            served: String::new(),
        };
        endpoint::normalize_for(Kind::LocalModel, &mut ep, endpoint::HostMode::Container).unwrap();
        assert_eq!(ep.base_url, expected, "container {input}");
    }

    // Native mode keeps literal localhost / 127.0.0.1 / [::1] exclusively for local_model.
    for (input, expected) in [
        ("http://localhost:11434/v1/", "http://localhost:11434/v1"),
        ("http://LOCALHOST:11434/v1/", "http://localhost:11434/v1"),
        ("http://127.0.0.1:11434/v1/", "http://127.0.0.1:11434/v1"),
        ("http://[::1]:11434/v1/", "http://[::1]:11434/v1"),
        (
            "http://192.168.1.50:11434/v1/",
            "http://192.168.1.50:11434/v1",
        ),
    ] {
        let mut ep = Endpoint {
            model: "sample".into(),
            protocol: Protocol::OpenAi,
            base_url: input.into(),
            key: Secret::new(String::new()),
            revision: String::new(),
            served: String::new(),
        };
        endpoint::normalize_for(Kind::LocalModel, &mut ep, endpoint::HostMode::Native).unwrap();
        assert_eq!(ep.base_url, expected, "native {input}");
        assert!(endpoint::normalize_for(Kind::Api, &mut ep, endpoint::HostMode::Native).is_err());
    }

    // Strong DNS filtering: arbitrary hostnames can never resolve to loopback or link-local.
    let to_sock = |s: &str, p: u16| std::net::SocketAddr::new(s.parse().unwrap(), p);
    assert!(
        endpoint::filter_resolved_addrs(
            [
                to_sock("127.0.0.1", 11434),
                to_sock("::1", 11434),
                to_sock("127.0.0.11", 11434),
                to_sock("169.254.169.254", 11434),
                to_sock("fe80::1", 11434),
                to_sock("8.8.8.8", 11434),
            ],
            11434,
            true,
        )
        .is_err()
    );
    assert_eq!(
        endpoint::filter_resolved_addrs(
            [
                to_sock("169.254.169.254", 11434),
                to_sock("127.0.0.1", 11434),
                to_sock("10.20.0.2", 11434),
            ],
            11434,
            true,
        )
        .unwrap(),
        vec![to_sock("10.20.0.2", 11434)]
    );
    assert!(
        endpoint::filter_resolved_addrs(
            [
                to_sock("192.168.1.5", 443),
                to_sock("127.0.0.1", 443),
                to_sock("169.254.169.254", 443),
                to_sock("100.64.2.4", 443),
            ],
            443,
            false,
        )
        .is_err()
    );
    assert_eq!(
        endpoint::filter_resolved_addrs(
            [to_sock("169.254.169.254", 443), to_sock("8.8.8.8", 443)],
            443,
            false,
        )
        .unwrap(),
        vec![to_sock("8.8.8.8", 443)]
    );
    assert_eq!(
        endpoint::exact_loopback_addrs(11434),
        [to_sock("127.0.0.1", 11434), to_sock("::1", 11434)]
    );

    let mut glm = Endpoint {
        model: String::new(),
        protocol: Protocol::OpenAi,
        base_url: String::new(),
        key: Secret::new(TEST_KEY.into()),
        revision: String::new(),
        served: String::new(),
    };
    endpoint::normalize(Kind::Glm, &mut glm).unwrap();
    assert_eq!(glm.base_url, endpoint::GLM_BASE);
    assert_eq!(glm.protocol, Protocol::Anthropic);
    assert_eq!(glm.model, "glm-5.3-flash");

    assert!(endpoint::bounded_fields(br#"{"model":"a","model":"b"}"#).is_none());
    assert!(endpoint::bounded_fields(br#"{"model":"a"}{}"#).is_none());
    assert!(endpoint::bounded_fields(br#"{"model":"a"}"#).is_some());
}

#[tokio::test]
async fn f45_06_endpoint_client_native_and_container_policy() {
    let make = |url: &str| Endpoint {
        model: "m".into(),
        protocol: Protocol::OpenAi,
        base_url: url.into(),
        key: Secret::new(String::new()),
        revision: String::new(),
        served: String::new(),
    };

    // Native + local_model: accepts literal localhost / 127.0.0.1 / [::1] and private LAN.
    for ok in [
        "http://localhost:11434/v1",
        "http://127.0.0.1:11434/v1",
        "http://[::1]:11434/v1",
        "http://192.168.1.10:11434/v1",
    ] {
        assert!(
            endpoint::client_for(&make(ok), true, endpoint::HostMode::Native)
                .await
                .is_ok(),
            "native local should accept {ok}"
        );
    }
    for bad in [
        "http://127.0.0.11:11434/v1",
        "http://127.1:11434/v1",
        "http://[::ffff:127.0.0.1]:11434/v1",
        "http://169.254.169.254/v1",
        "http://[fe80::1]/v1",
        "http://8.8.8.8:11434/v1",
    ] {
        assert!(
            endpoint::client_for(&make(bad), true, endpoint::HostMode::Native)
                .await
                .is_err(),
            "native local should reject {bad}"
        );
    }

    // Container + local_model: rejects direct container loopback; accepts private LAN.
    for bad in [
        "http://localhost:11434/v1",
        "http://127.0.0.1:11434/v1",
        "http://[::1]:11434/v1",
        "http://127.0.0.11:11434/v1",
        "http://169.254.169.254/v1",
    ] {
        assert!(
            endpoint::client_for(&make(bad), true, endpoint::HostMode::Container)
                .await
                .is_err(),
            "container local should reject {bad}"
        );
    }
    assert!(
        endpoint::client_for(
            &make("http://192.168.65.254:11434/v1"),
            true,
            endpoint::HostMode::Container
        )
        .await
        .is_ok()
    );

    // Non-local endpoints reject loopback, private LAN, link-local, and plaintext HTTP in both modes.
    for mode in [endpoint::HostMode::Native, endpoint::HostMode::Container] {
        for bad in [
            "https://localhost/v1",
            "https://127.0.0.1/v1",
            "https://[::1]/v1",
            "https://127.0.0.11/v1",
            "https://192.168.1.10/v1",
            "https://169.254.169.254/v1",
            "http://8.8.8.8/v1",
        ] {
            assert!(
                endpoint::client_for(&make(bad), false, mode).await.is_err(),
                "{mode:?} public should reject {bad}"
            );
        }
        assert!(
            endpoint::client_for(&make("https://8.8.8.8/v1"), false, mode)
                .await
                .is_ok()
        );
    }
}

#[test]
fn f45_02_store_sealing_legacy_migration_revocation_and_symlinks() {
    let base = resources().temp("store").unwrap();
    let private = base.path().join("private");
    let data = base.path().join("data");

    let st = Store::open(Roots::under(&base).unwrap()).unwrap();
    let t = target_for(&private, "local_model", "p012");
    let loc = st.location(&t, "mira").unwrap();
    assert!(
        st.location(&target_for(&private, "api", "main"), "mira")
            .is_none()
    );

    let mut ep = Endpoint {
        model: "fixture-model".into(),
        protocol: Protocol::OpenAi,
        base_url: "http://127.0.0.1:11434/v1".into(),
        key: Secret::new(TEST_KEY.into()),
        revision: String::new(),
        served: String::new(),
    };
    endpoint::normalize(Kind::LocalModel, &mut ep).unwrap();
    st.save(&loc, &ep).unwrap();

    let sealed_path = t.home.join("model-connection.sealed");
    let raw = fs::read(&sealed_path).unwrap();
    assert!(
        !raw.windows(TEST_KEY.len())
            .any(|w| w == TEST_KEY.as_bytes())
    );
    assert_eq!(
        fs::metadata(&sealed_path).unwrap().permissions().mode() & 0o777,
        0o600
    );

    let reopened = Store::open(Roots::under(&base).unwrap()).unwrap();
    let loaded = reopened.read(&loc, false).unwrap();
    assert_eq!(loaded.key.as_str(), TEST_KEY);

    // Cross-profile copy must fail AAD / key verification (not silently accepted).
    let other_t = target_for(&private, "local_model", "p123");
    let other_loc = reopened.location(&other_t, "mira").unwrap();
    reopened.ensure_profile_dir(&other_loc).unwrap();
    fs::write(other_t.home.join("model-connection.sealed"), &raw).unwrap();
    fs::set_permissions(
        other_t.home.join("model-connection.sealed"),
        fs::Permissions::from_mode(0o600),
    )
    .unwrap();
    assert_eq!(
        reopened.read(&other_loc, false).unwrap_err().kind(),
        ErrorKind::Other
    );

    // Incompatible legacy Go sealed file reports NotFound (connected: false) for reconfiguration.
    fs::write(
        other_t.home.join("model-connection.sealed"),
        b"\x01legacy-envelope",
    )
    .unwrap();
    assert_eq!(
        reopened.read(&other_loc, false).unwrap_err().kind(),
        ErrorKind::NotFound
    );

    // Legacy API auth.json: OAuth ignored, OPENAI_API_KEY migrated once, revoked atomically.
    let legacy_dir = private_folders(data.join("provider/profiles/p099"));
    let legacy_t = Target {
        id: "p099".into(),
        kind: "api".into(),
        home: legacy_dir.clone(),
    };
    let legacy_loc = reopened.location(&legacy_t, "mira").unwrap();
    let auth = legacy_dir.join("auth.json");
    fs::write(&auth, br#"{"tokens":{"access_token":"ignore"}}"#).unwrap();
    fs::set_permissions(&auth, fs::Permissions::from_mode(0o600)).unwrap();
    assert!(reopened.read(&legacy_loc, false).is_err());

    fs::write(&auth, format!(r#"{{"OPENAI_API_KEY":"{TEST_KEY}"}}"#)).unwrap();
    assert_eq!(
        reopened.read(&legacy_loc, false).unwrap().key.as_str(),
        TEST_KEY
    );
    // status/no-migrate did not seal yet
    assert!(
        !private
            .join("provider/api/p099/model-connection.sealed")
            .exists()
    );
    // first use migrates
    let migrated = reopened.read(&legacy_loc, true).unwrap();
    assert_eq!(migrated.base_url, endpoint::OPENAI_BASE);
    assert!(
        private
            .join("provider/api/p099/model-connection.sealed")
            .exists()
    );
    // atomic forget blocks reactivation even though auth.json still exists
    reopened.forget(&legacy_loc).unwrap();
    assert_eq!(
        reopened.read(&legacy_loc, false).unwrap_err().kind(),
        ErrorKind::NotFound
    );

    // Symlink auth.json is rejected.
    let sym_dir = private_folders(data.join("provider/profiles/p098"));
    let real_f = sym_dir.join("real.json");
    fs::write(&real_f, format!(r#"{{"OPENAI_API_KEY":"{TEST_KEY}"}}"#)).unwrap();
    fs::set_permissions(&real_f, fs::Permissions::from_mode(0o600)).unwrap();
    symlink(&real_f, sym_dir.join("auth.json")).unwrap();
    let sym_t = Target {
        id: "p098".into(),
        kind: "api".into(),
        home: sym_dir,
    };
    let sym_loc = reopened.location(&sym_t, "mira").unwrap();
    assert_eq!(
        reopened.read(&sym_loc, false).unwrap_err().kind(),
        ErrorKind::Other
    );
}

#[tokio::test]
async fn f45_03_gateway_requires_an_open_turn_and_scrubs_errors() {
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_c = hits.clone();
    let mock: gateway::MockHandler = Arc::new(move |req| {
        let hits = hits_c.clone();
        Box::pin(async move {
            hits.fetch_add(1, Ordering::SeqCst);
            assert_eq!(req.url, format!("{}/v1/messages", endpoint::GLM_BASE));
            assert_eq!(
                req.auth_header,
                Some(("authorization".into(), format!("Bearer {TEST_KEY}")))
            );
            Some(gateway::MockRes {
                status: 401,
                content_type: "text/plain\r\nX-Injected: bad".into(),
                chunks: vec![format!("upstream leaked {TEST_KEY}").into_bytes()],
            })
        })
    });
    let mut ep = Endpoint {
        model: String::new(),
        protocol: Protocol::OpenAi,
        base_url: String::new(),
        key: Secret::new(TEST_KEY.into()),
        revision: String::new(),
        served: String::new(),
    };
    endpoint::normalize(Kind::Glm, &mut ep).unwrap();
    let gw = Gateway::start(Upstream::Mock(mock), ep.clone(), "site")
        .await
        .unwrap();
    let model = gw.model_for("mira");

    let send = |token: &str, suffix: &str, req_model: &str| {
        let url = format!("{}{}", model.url, suffix);
        let token = token.to_string();
        let req_model = req_model.to_string();
        async move {
            let client = reqwest::Client::builder().no_proxy().build().unwrap();
            let res = client
                .post(url)
                .header("x-api-key", token)
                .header("content-type", "application/json")
                .body(json!({ "model": req_model }).to_string())
                .send()
                .await
                .unwrap();
            let code = res.status().as_u16();
            let text = res.text().await.unwrap();
            assert!(!text.contains(TEST_KEY), "upstream secret leaked");
            code
        }
    };

    let (_tx, rx) = watch::channel(false);
    gw.begin(rx, None);
    assert_eq!(send("wrong-token", "/messages", &ep.model).await, 403);
    assert_eq!(send(gw.token(), "/other", &ep.model).await, 404);
    assert_eq!(send(gw.token(), "/messages", "other-model").await, 400);
    // First valid call hits upstream (401 -> relayed to CLI as fixed 400 without body)
    assert_eq!(send(gw.token(), "/messages", &ep.model).await, 400);
    // The turn admits every further request of it, as many as it asks.
    assert_eq!(send(gw.token(), "/messages", &ep.model).await, 400);
    assert_eq!(gw.end(), 401);
    // No turn begun (typed in the terminal): it goes.
    assert_eq!(send(gw.token(), "/messages", &ep.model).await, 400);
    assert_eq!(hits.load(Ordering::SeqCst), 3);
    gw.stop();
}

/// F94: the trial of a downloaded OpenCode takes one turn through `serve`, both readers on its export.
#[tokio::test]
async fn f94_a_trial_of_opencode_takes_a_turn_as_a_lane_does() {
    if in_own_process("HORNHOOF_F94_OPENCODE").is_none() {
        return;
    }
    let base = resources().temp("oc94").unwrap();
    let bin = opencode_bin().unwrap();
    // The stand-in OpenCode answers by itself; the stand showed the real one reads the model's words.
    let model = super::super::trial_model::start().await.unwrap();
    let (url, second) = (&format!("{}/v1", model.url), Duration::from_secs(30));
    let reply = opencode::turn(&bin, &base, url, "one", second).await;
    assert!(reply.is_some_and(|r| !r.is_empty()));
    let none = opencode::turn(Path::new("/usr/bin/false"), &base, url, "one", second).await;
    assert_eq!(none, None);
}

#[tokio::test]
async fn f45_04_runtime_isolated_lifecycle_checkpoints_terminal_cancel_pause_and_headroom() {
    const MARKER: &str = "HORNHOOF_F45_RUNTIME_SUBPROC";
    if env::var_os(MARKER).is_none() {
        let dir = super::super::staging::Scratch::temporary().unwrap();
        let temp = &dir.0;
        let current = std::thread::current().name().unwrap().to_string();
        let oc = stub_launcher(temp, &stub_filter_name(&current));
        let tm = tmux_stub(temp);
        clean_child(
            MARKER,
            temp,
            &[
                ("APP_DATA_DIR", temp.join("data")),
                ("HORNHOOF_PRIVATE_DIR", temp.join("private")),
                ("HORNHOOF_OPENCODE_BIN", oc),
                ("HORNHOOF_TMUX_BIN", tm),
            ],
        );
        return;
    }

    // The granted folders of the store, in a test folder of the slice's own (removed with `base`).
    let base = resources().temp("rt").unwrap();
    Roots::under(&base).unwrap();
    let private = base.path().join("private");

    // 1. Configure rejects on 401 without saving, persists on 200.
    let calls = Arc::new(AtomicUsize::new(0));
    let calls_c = calls.clone();
    let block_next = Arc::new(AtomicBool::new(false));
    let block_c = block_next.clone();
    let blocked_started = Arc::new(tokio::sync::Notify::new());
    let blocked_started_c = blocked_started.clone();

    let mock: gateway::MockHandler = Arc::new(move |req| {
        let calls = calls_c.clone();
        let block = block_c.clone();
        let started = blocked_started_c.clone();
        Box::pin(async move {
            let n = calls.fetch_add(1, Ordering::SeqCst) + 1;
            if n == 1 {
                return Some(gateway::MockRes {
                    status: 401,
                    content_type: "application/json".into(),
                    chunks: vec![format!(r#"{{"error":"{TEST_KEY}"}}"#).into_bytes()],
                });
            }
            if block.swap(false, Ordering::SeqCst) {
                started.notify_one();
                tokio::time::sleep(Duration::from_secs(30)).await;
                return None;
            }
            let body = String::from_utf8_lossy(&req.body);
            let text = if body.contains("Reply OK.") {
                "OK".to_string()
            } else {
                format!("answer-{n} key={TEST_KEY}")
            };
            Some(gateway::MockRes {
                status: 200,
                content_type: "application/json".into(),
                chunks: vec![
                    json!({"choices":[{"message":{"content": text}}]})
                        .to_string()
                        .into_bytes(),
                ],
            })
        })
    });

    let rt = Runtime::with_test_roots(&base, Some(mock));
    let target = target_for(&private, "local_model", "p012");
    listed(&[("local_model", "p012"), ("api", "p013")]);
    let cfg = json!({
        "protocol": "openai",
        "model": "fixture-model",
        "baseUrl": "http://127.0.0.1:11434/v1",
        "key": TEST_KEY,
    });
    assert_eq!(
        rt.call(&target, "setup", "configure", cfg.clone())
            .await
            .unwrap_err(),
        StatusCode::UNAUTHORIZED
    );
    assert!(!rt.connected(&target).await.unwrap());

    let ok = rt
        .call(&target, "setup", "configure", cfg.clone())
        .await
        .unwrap();
    assert_eq!(ok["connected"], true);
    assert!(rt.connected(&target).await.unwrap());

    // Prompt size > 65536 rejected before sending (calls count unchanged!).
    let before_calls = calls.load(Ordering::SeqCst);
    assert_eq!(
        rt.call(
            &target,
            "mira",
            "chat",
            json!({ "prompt": "a".repeat(filters::PROMPT_BYTES + 1) })
        )
        .await
        .unwrap_err(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(calls.load(Ordering::SeqCst), before_calls);

    // 2. Chat scrubs upstream key from reply and isolates per (profile, agent).
    let r1 = rt
        .call(&target, "mira", "chat", json!({ "prompt": "hello mira" }))
        .await
        .unwrap();
    let reply1 = r1["reply"].as_str().unwrap();
    assert!(!reply1.contains(TEST_KEY), "reply leaked secret: {reply1}");
    assert!(reply1.contains("[private]"));
    // F91: the model the client named in its answer goes with the reply, not the one the profile asks for.
    assert_eq!(r1["model"], "answered-model");

    let r_eng = rt
        .call(
            &target,
            "engineer",
            "chat",
            json!({ "prompt": "hello eng" }),
        )
        .await
        .unwrap();
    assert!(r_eng["reply"].as_str().unwrap().contains("answer-"));

    // Verify encrypted checkpoint exists and contains neither prompt nor secret.
    let st = Store::open(Roots::under(&base).unwrap()).unwrap();
    let loc = st.location(&target, "mira").unwrap();
    let ep = st.read(&loc, false).unwrap();
    let archive = st.archive(&loc, "mira", &ep).unwrap();
    let raw_archive = fs::read(archive.path()).unwrap();
    assert!(!raw_archive.windows(10).any(|w| w == b"hello mira"));
    assert!(
        !raw_archive
            .windows(TEST_KEY.len())
            .any(|w| w == TEST_KEY.as_bytes())
    );

    // 2b. A model chosen for the member is sent with each request: another model on the same profile
    // is a new room, the same model keeps the room. A local model cannot be swapped by a request.
    let api = target_for(&private, "api", "p013");
    let configured = rt
        .call(
            &api,
            "setup",
            "configure",
            json!({ "protocol": "openai", "model": "gpt-5", "key": TEST_KEY }),
        )
        .await
        .unwrap();
    assert_eq!(configured["connected"], true);
    rt.call(&api, "mira", "chat", json!({ "prompt": "one" }))
        .await
        .unwrap();
    let first = rt.room(&api.id, "mira").await.unwrap();
    assert_eq!(first.binding.model, "gpt-5");
    rt.call(
        &api,
        "mira",
        "chat",
        json!({ "prompt": "two", "model": "gpt-5" }),
    )
    .await
    .unwrap();
    assert!(Arc::ptr_eq(
        &rt.room(&api.id, "mira").await.unwrap(),
        &first
    ));
    rt.call(
        &api,
        "mira",
        "chat",
        json!({ "prompt": "three", "model": "gpt-5-mini" }),
    )
    .await
    .unwrap();
    let second = rt.room(&api.id, "mira").await.unwrap();
    assert!(
        !Arc::ptr_eq(&second, &first),
        "another model on the same profile is a new room"
    );
    assert_eq!(second.binding.model, "gpt-5-mini");
    rt.call(
        &api,
        "mira",
        "chat",
        json!({ "prompt": "four", "model": "gpt-5-mini" }),
    )
    .await
    .unwrap();
    assert!(Arc::ptr_eq(
        &rt.room(&api.id, "mira").await.unwrap(),
        &second
    ));
    // The crew reconcile names the profile a member keeps by its ID, as the crew record does: the room on
    // that profile stays (Neon M01 stream 3, 5.2.1: rooms were keyed by the storage name, so every
    // reconcile tick closed every room and the terminal mirror never found one).
    rt.forget_agent_outside("mira", Some("p013")).await;
    assert!(
        rt.room(&api.id, "mira")
            .await
            .is_some_and(|room| Arc::ptr_eq(&room, &second)),
        "the room on the kept profile stays"
    );
    // Moved to the local profile p012: the room on p013 ends, the one on p012 is the member's now.
    rt.forget_agent_outside("mira", Some("p012")).await;
    assert!(
        rt.room(&api.id, "mira").await.is_none(),
        "a member moved to another profile loses the room on this one"
    );
    assert_eq!(
        rt.call(
            &target,
            "mira",
            "chat",
            json!({ "prompt": "x", "model": "other-model" })
        )
        .await
        .unwrap_err(),
        StatusCode::BAD_REQUEST
    );

    // 3. Close stops OpenCode + cleans temp dir; next chat restores checkpoint cleanly.
    rt.forget_agent("mira").await;
    let r2 = rt
        .call(&target, "mira", "chat", json!({ "prompt": "second turn" }))
        .await
        .unwrap();
    assert!(r2["reply"].as_str().unwrap().contains("answer-"));

    // F94: a newer client was taken since the room was opened: the next turn is on it.
    let room = rt.room(&target.id, "mira").await.unwrap();
    let before = {
        let mut live = room.live.lock().await;
        live.client = Some("/the/client/before".into());
        live.session.clone().unwrap()
    };
    rt.call(
        &target,
        "mira",
        "chat",
        json!({ "prompt": "on the newer client" }),
    )
    .await
    .unwrap();
    let after = room.live.lock().await.session.clone().unwrap();
    assert!(
        !Arc::ptr_eq(&before, &after),
        "the turn went to the client before"
    );

    // 4. The view of the room's own pane: redaction + input forbidden + resize.
    let pane = rt.pane(&target.id, "mira").await.unwrap();
    let viewer = terminal::Viewer::attach(pane.target, 100, 30, pane.redactor, pane.life)
        .await
        .unwrap();
    let pkt1 = viewer.read(0).await.unwrap();
    assert!(
        pkt1.data.contains("Мостик"),
        "missing first frame: {:?}",
        pkt1.data
    );
    assert!(
        pkt1.data.contains("secret=[private]"),
        "password not scrubbed in the picture: {:?}",
        pkt1.data
    );
    let pkt2 = viewer.read(pkt1.cursor).await.unwrap();
    let combined = format!("{}{}", pkt1.data, pkt2.data);
    assert!(
        combined.contains("from pty"),
        "missing pty stream: {combined:?}"
    );
    assert!(
        combined.contains("pass=[private]"),
        "password not scrubbed in pty stream: {combined:?}"
    );
    assert!(!combined.contains(TEST_KEY), "upstream key leaked in pty");
    // The runtime takes no input: there is no such operation.
    assert_eq!(
        rt.call(&target, "mira", "input", json!({ "data": "ls\n" }))
            .await
            .unwrap_err(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(viewer.resize(120, 40).await.unwrap(), (120, 40));
    viewer.close().await;

    // 5. Dropping an in-flight chat future cancels upstream turn cleanly and does NOT overwrite checkpoint.
    let archive_before = fs::read(archive.path()).unwrap();
    block_next.store(true, Ordering::SeqCst);
    let rt_arc = Arc::new(rt);
    let rt_chat = rt_arc.clone();
    let target_chat = target.clone();
    let handle = tokio::spawn(async move {
        rt_chat
            .call(
                &target_chat,
                "mira",
                "chat",
                json!({ "prompt": "cancel me" }),
            )
            .await
    });
    timeout(Duration::from_secs(5), blocked_started.notified())
        .await
        .unwrap();
    // A letter to a room at work was not given to it: it is busy, so it waits.
    assert_eq!(
        rt_arc
            .call(&target, "mira", "chat", json!({ "prompt": "meanwhile" }))
            .await
            .unwrap_err(),
        super::super::capacity::FULL
    );
    handle.abort();
    let _ = handle.await;
    // Wait briefly for TurnGuard abort cleanup, verify sealed archive was NOT overwritten,
    // and confirm next prompt succeeds (no stuck busy lock).
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert_eq!(
        fs::read(archive.path()).unwrap(),
        archive_before,
        "dropped chat turn must not overwrite sealed checkpoint"
    );

    // 5b. Dropping an in-flight configure probe does NOT overwrite the existing sealed profile.
    let sealed_path = target.home.join("model-connection.sealed");
    let sealed_before = fs::read(&sealed_path).unwrap();
    block_next.store(true, Ordering::SeqCst);
    let rt_cfg = rt_arc.clone();
    let target_cfg = target.clone();
    let bad_cfg = json!({
        "protocol": "openai",
        "model": "must-not-overwrite",
        "baseUrl": "http://127.0.0.1:11434/v1",
        "key": "dropped-secret-must-not-save",
    });
    let cfg_handle = tokio::spawn(async move {
        rt_cfg
            .call(&target_cfg, "setup", "configure", bad_cfg)
            .await
    });
    timeout(Duration::from_secs(5), blocked_started.notified())
        .await
        .unwrap();
    cfg_handle.abort();
    let _ = cfg_handle.await;
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert_eq!(
        fs::read(&sealed_path).unwrap(),
        sealed_before,
        "dropped configure must not overwrite existing sealed profile"
    );
    let still = st.read(&loc, false).unwrap();
    assert_eq!(still.model, "fixture-model");
    assert_eq!(still.key.as_str(), TEST_KEY);

    let after_cancel = rt_arc
        .call(&target, "mira", "chat", json!({ "prompt": "after cancel" }))
        .await
        .unwrap();
    assert!(after_cancel["reply"].as_str().unwrap().contains("answer-"));

    // 6. Pause guard blocks new chat/configure turns cleanly.
    pause::set(true);
    assert_eq!(
        rt_arc
            .call(&target, "mira", "chat", json!({ "prompt": "while paused" }))
            .await
            .unwrap_err(),
        StatusCode::CONFLICT
    );
    assert_eq!(
        rt_arc
            .call(&target, "setup", "configure", cfg)
            .await
            .unwrap_err(),
        StatusCode::CONFLICT
    );
    pause::set(false);

    // 7. Activity signals were recorded for the agent with safe subjects.
    let signals = activity::snapshot();
    assert!(signals.iter().any(|s| s.agent == "mira"));
    for sig in &signals {
        assert!(!sig.agent.contains(TEST_KEY));
    }

    // 8. Idle reap + forget cleans sealed profile & archives & disconnects.
    rt_arc.reap(Instant::now() + Duration::from_secs(600)).await;
    rt_arc
        .call(&target, "setup", "forget", json!({}))
        .await
        .unwrap();
    assert!(!sealed_path.exists());
    assert!(!archive.path().exists());
    assert!(!rt_arc.connected(&target).await.unwrap());

    rt_arc.shutdown().await;
}

#[tokio::test]
async fn f45_05_gateway_http_streaming_and_setup_ssrf_unification() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    // Unified setup::validate blocks SSRF IP literals before probe.
    for bad in ["https://127.0.0.1/v1", "https://169.254.169.254/v1"] {
        let body = json!({
            "action": "add",
            "name": "Bad",
            "kind": "custom_api",
            "protocol": "openai",
            "model": "m",
            "baseUrl": bad,
            "key": TEST_KEY,
        });
        assert!(super::super::setup::validate(&body).is_err(), "{bad}");
    }

    // Real HTTP upstream loopback server exercising Upstream::Http chunked relay.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let up_addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut buf = vec![0u8; 4096];
        let n = sock.read(&mut buf).await.unwrap();
        let req_text = String::from_utf8_lossy(&buf[..n]);
        assert!(req_text.contains(&format!("authorization: Bearer {TEST_KEY}")));
        let resp = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n\
            b\r\ndata: one\n\n\r\n\
            b\r\ndata: two\n\n\r\n\
            0\r\n\r\n";
        sock.write_all(resp.as_bytes()).await.unwrap();
        let _ = sock.shutdown().await;
    });

    // Native mode keeps literal localhost and pins it directly to exact loopback.
    let mut ep = Endpoint {
        model: "stream-m".into(),
        protocol: Protocol::OpenAi,
        base_url: format!("http://localhost:{}/v1", up_addr.port()),
        key: Secret::new(TEST_KEY.into()),
        revision: String::new(),
        served: String::new(),
    };
    endpoint::normalize_for(Kind::LocalModel, &mut ep, endpoint::HostMode::Native).unwrap();
    assert_eq!(
        ep.base_url,
        format!("http://localhost:{}/v1", up_addr.port())
    );
    let client = endpoint::client_for(&ep, true, endpoint::HostMode::Native)
        .await
        .unwrap();
    let gw = Gateway::start(Upstream::Http(client), ep.clone(), "stream")
        .await
        .unwrap();
    let model = gw.model_for("mira");

    let (_tx, rx) = watch::channel(false);
    gw.begin(rx, None);
    let cli = reqwest::Client::builder().no_proxy().build().unwrap();
    let res = cli
        .post(format!("{}/chat/completions", model.url))
        .header("authorization", format!("Bearer {}", gw.token()))
        .header("content-type", "application/json")
        .body(json!({ "model": ep.model }).to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(res.status().as_u16(), 200);
    assert_eq!(
        res.headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok()),
        Some("text/event-stream")
    );
    let body = res.text().await.unwrap();
    assert_eq!(body, "data: one\n\ndata: two\n\n");
    assert_eq!(gw.end(), 200);
    gw.stop();
    server.await.unwrap();
}

#[tokio::test]
async fn f45_07_terminal_slow_first_frame_split_utf8_and_a_watched_room_stays() {
    const MARKER: &str = "HORNHOOF_F45_TERM_SUBPROC";
    if env::var_os(MARKER).is_none() {
        let dir = super::super::staging::Scratch::temporary().unwrap();
        let temp = &dir.0;
        let current = std::thread::current().name().unwrap().to_string();
        let oc = stub_launcher(temp, &stub_filter_name(&current));
        let tm = temp.join("tmux-slow");
        let script = r#"#!/bin/sh
set -eu
conf=""
while [ "$#" -gt 0 ]; do
  case "$1" in
    -u) shift ;;
    -S) shift 2 ;;
    -f) conf="$2"; shift 2 ;;
    *) break ;;
  esac
done
case "${1-}" in
  has-session)
    test -f "$HOME/tmux.started"
    exit 0
    ;;
  new-session)
    grep -Fq 'default-shell /bin/false' "$conf"
    grep -Fq 'unbind -a' "$conf"
    test "${OPENCODE_DISABLE_AUTOUPDATE-}" = "1"
    test "${OPENCODE_DISABLE_MODELS_FETCH-}" = "1"
    touch "$HOME/tmux.started"
    exit 0
    ;;
  -C)
    test "${2-}" = "attach"
    test "${3-}" = "-r"
    IFS= read -r first || exit 0
    case "$first" in
      refresh-client\ -C\ *) ;;
      *) exit 9 ;;
    esac
    IFS= read -r _asked || exit 0
    printf '%%begin 1 2 1\nhh-cursor 0 0 1\n%%end 1 2 1\n%%begin 1 3 1\n\n%%end 1 3 1\n'
    # Emit an invisible cursor-hide sequence first (must not satisfy visible first frame), then the first
    # frame, then a Cyrillic word split across two %output lines with interleaved control lines.
    printf '%%output %%0 \\033[?25l\n'
    sleep 0.25
    printf '%%output %%0 \\033[36mПривет, капитан!\\033[0m secret=%s\n' "${OPENCODE_SERVER_PASSWORD-}"
    printf '%%output %%0 \\033[32m\\320\n'
    printf '%%begin 1 2 0\n'
    printf '%%end 1 2 0\n'
    printf '%%output %%0 \\234\\320\\276\\321\\201\\321\\202\\320\\270\\320\\272\\033[0m pass=%s\n' "${OPENCODE_SERVER_PASSWORD-}"
    while IFS= read -r _line; do
      :
    done
    exit 0
    ;;
  kill-server)
    rm -f "$HOME/tmux.started"
    exit 0
    ;;
  *) exit 12 ;;
esac
"#;
        fs::write(&tm, script).unwrap();
        fs::set_permissions(&tm, fs::Permissions::from_mode(0o700)).unwrap();
        clean_child(
            MARKER,
            temp,
            &[
                ("APP_DATA_DIR", temp.join("data")),
                ("HORNHOOF_PRIVATE_DIR", temp.join("private")),
                ("HORNHOOF_OPENCODE_BIN", oc),
                ("HORNHOOF_TMUX_BIN", tm),
            ],
        );
        return;
    }

    // The granted folders of the store, in a test folder of the slice's own (removed with `base`).
    let base = resources().temp("rt").unwrap();
    Roots::under(&base).unwrap();
    let private = base.path().join("private");

    let rt = Runtime::with_test_roots(&base, Some(mock_ok("Ответ от модели")));
    let target = target_for(&private, "local_model", "p013");
    listed(&[("local_model", "p013")]);
    rt.call(
        &target,
        "setup",
        "configure",
        json!({
            "protocol": "openai",
            "model": "qwen-local",
            "baseUrl": "http://127.0.0.1:11434/v1",
            "key": TEST_KEY,
        }),
    )
    .await
    .unwrap();

    // Slow tmux startup: the picture in the stream is blank, ANSI + Cyrillic are painted later; the attach
    // waits for it.
    rt.open_lane(&target, "mira", None).await.unwrap();
    rt.open_lane(&target, "navigator", None).await.unwrap();
    let pane = rt.pane(&target.id, "mira").await.unwrap();
    let viewer = terminal::Viewer::attach(pane.target, 100, 30, pane.redactor, pane.life)
        .await
        .unwrap();

    let first = viewer.read(0).await.unwrap();
    let (mut cursor, mut all) = (first.cursor, first.data);
    assert!(
        all.contains("\x1b[36mПривет, капитан!\x1b[0m"),
        "missing ANSI first frame: {all:?}"
    );
    for _ in 0..3 {
        if all.contains("Мостик") {
            break;
        }
        let pkt = viewer.read(cursor).await.unwrap();
        cursor = pkt.cursor;
        all.push_str(&pkt.data);
    }
    assert!(
        all.contains("\x1b[32mМостик\x1b[0m"),
        "split UTF-8 lost or corrupted: {all:?}"
    );
    assert!(all.contains("secret=[private]") && all.contains("pass=[private]"));
    assert!(!all.contains(TEST_KEY), "secret leaked to terminal output");

    // Nobody has written for long, but a turn typed into the terminal has just asked the model.
    let long = IDLE_TTL + Duration::from_secs(1);
    let room = rt.room(&target.id, "navigator").await.unwrap();
    *room.last.lock().unwrap() = Instant::now().checked_sub(long).unwrap();
    let (url, token) = {
        let live = room.live.lock().await;
        let gateway = live.gateway.as_ref().unwrap();
        (
            gateway.model_for("navigator").url,
            gateway.token().to_owned(),
        )
    };
    let typed = reqwest::Client::builder()
        .no_proxy()
        .build()
        .unwrap()
        .post(format!("{url}/chat/completions"))
        .bearer_auth(token)
        .body(json!({ "model": "qwen-local" }).to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(typed.status(), 200);
    rt.reap(Instant::now()).await;
    assert!(
        rt.room(&target.id, "navigator").await.is_some(),
        "the typed turn was cut"
    );

    // Idle past the term: the room whose terminal is open stays, the one nobody looks at goes.
    rt.reap(Instant::now() + IDLE_TTL + Duration::from_secs(1))
        .await;
    assert!(rt.room(&target.id, "mira").await.is_some());
    assert!(rt.room(&target.id, "navigator").await.is_none());
    viewer.close().await;

    rt.shutdown().await;
}

#[test]
fn f45_08_opencode_config_limits_and_a_long_reply() {
    for protocol in [Protocol::OpenAi, Protocol::Anthropic] {
        let model = gateway::ClientModel {
            id: "qwen3-local".into(),
            protocol,
            url: "http://127.0.0.1:41234/internal/model/test".into(),
            key: "hh-fixture-token".into(),
            agent: "mira".into(),
            limits: gateway::Limits {
                context: 1_000_000,
                output: 128_000,
            },
        };
        let cfg = opencode::config(&model);
        assert_eq!(cfg["permission"]["*"], "allow");
        assert_eq!(cfg["agent"]["orchestrator"]["tools"]["*"], true);
        assert_eq!(cfg["agent"]["orchestrator"]["permission"]["*"], "allow");
        assert_eq!(opencode::session_rules()[0]["action"], "allow");
        assert_eq!(opencode::session_rules()[1]["permission"], "question");
        assert_eq!(opencode::session_rules()[1]["action"], "deny");
        let options = &cfg["provider"]["project"]["options"];
        assert_eq!(options["headerTimeout"], false);
        assert_eq!(options["chunkTimeout"], false);
        let limit = &cfg["provider"]["project"]["models"]["qwen3-local"]["limit"];
        let context = limit["context"].as_u64().unwrap();
        let output = limit["output"].as_u64().unwrap();
        assert_eq!((context, output), (1_000_000, 128_000));
    }
    // The sizes are the provider's; a model its list does not know gets the generous ones.
    let list = json!({"data": [
        {"id": "a/big", "context_length": 1_000_000, "top_provider": {"max_completion_tokens": 64_000}},
        {"id": "small", "max_model_len": 8192},
    ]});
    let sizes = |m| {
        let l = gateway::limits_of(&list, m);
        (l.context, l.output)
    };
    assert_eq!(sizes("a/big"), (1_000_000, 64_000));
    assert_eq!(sizes("small"), (8192, 2048));
    assert_eq!(sizes("unknown"), (200_000, 32_000));
    let shown =
        json!({"model_info": {"general.architecture": "qwen3", "qwen3.context_length": 40_960}});
    assert_eq!(gateway::shown_context(&shown), Some(40_960));
    assert_eq!(gateway::shown_context(&Value::Null), None);

    let make_snapshot = |text: String| {
        serde_json::to_vec(&json!({
            "info": { "id": "ses_1" },
            "messages": [{
                "info": { "id": "asst_1", "role": "assistant", "parentID": "msg_1", "time": { "completed": 1 } },
                "parts": [{ "type": "text", "text": text }]
            }]
        }))
        .unwrap()
    };
    let valid_12k = format!("{{\"roles\":\"{}\"}}", "р".repeat(12_000));
    assert_eq!(
        super::super::lane::opencode::reply_of(&make_snapshot(valid_12k.clone()), Some("msg_1")),
        Some(valid_12k)
    );
}

fn pid_alive(pid: &str) -> bool {
    std::process::Command::new("/bin/kill")
        .args(["-0", pid])
        .status()
        .is_ok_and(|s| s.success())
}

fn wait_pid_dead(pid: &str, max_wait: Duration) -> bool {
    let deadline = Instant::now() + max_wait;
    while Instant::now() < deadline {
        if !pid_alive(pid) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    !pid_alive(pid)
}

#[tokio::test]
async fn f45_09_drop_teardown_kills_exact_tmux_socket_without_touching_others_or_racing_restart() {
    const MARKER: &str = "HORNHOOF_F45_DROP_SUBPROC";
    let Some(root) = env::var_os(MARKER).map(PathBuf::from) else {
        let dir = super::super::staging::Scratch::temporary().unwrap();
        let temp = &dir.0;
        let current = std::thread::current().name().unwrap().to_string();
        let oc = stub_launcher(temp, &stub_filter_name(&current));
        let kill_log = temp.join("killed-sockets.log");
        let tm = temp.join("tmux-teardown");
        let script = format!(
            r#"#!/bin/sh
set -eu
sock=""
conf=""
while [ "$#" -gt 0 ]; do
  case "$1" in
    -u) shift ;;
    -S) sock="$2"; shift 2 ;;
    -f) conf="$2"; shift 2 ;;
    *) break ;;
  esac
done
sock_dir=$(dirname "$sock")
case "${{1-}}" in
  has-session)
    test -f "$sock_dir/tmux.pid"
    pid=$(cat "$sock_dir/tmux.pid")
    kill -0 "$pid" 2>/dev/null
    exit 0
    ;;
  new-session)
    grep -Fq 'default-shell /bin/false' "$conf"
    # Spawn a detached background child simulating tmux server + opencode attach.
    /bin/sleep 60 </dev/null >/dev/null 2>&1 &
    printf '%s\n' "$!" > "$sock_dir/tmux.pid"
    # Where the socket really is (the session folder, or a short folder of /tmp on a long path).
    printf '%s\n' "$sock" > "$HOME/tmux.sock.path"
    touch "$sock"
    exit 0
    ;;
  capture-pane)
    printf '\033[36mМостик · live\033[0m\n'
    exit 0
    ;;
  kill-server)
    test -n "$sock"
    printf '%s\n' "$sock" >> "{kill_log}"
    if [ -f "$sock_dir/tmux.pid" ]; then
      pid=$(cat "$sock_dir/tmux.pid")
      kill -TERM "$pid" 2>/dev/null || true
      rm -f "$sock_dir/tmux.pid"
    fi
    rm -f "$sock"
    exit 0
    ;;
  *) exit 12 ;;
esac
"#,
            kill_log = kill_log.display()
        );
        fs::write(&tm, script).unwrap();
        fs::set_permissions(&tm, fs::Permissions::from_mode(0o700)).unwrap();
        clean_child(
            MARKER,
            temp,
            &[
                ("APP_DATA_DIR", temp.join("data")),
                ("HORNHOOF_PRIVATE_DIR", temp.join("private")),
                ("HORNHOOF_OPENCODE_BIN", oc),
                ("HORNHOOF_TMUX_BIN", tm),
            ],
        );
        return;
    };

    // The granted folders of the store, in a test folder of the slice's own (removed with `base`).
    let base = resources().temp("rt").unwrap();
    Roots::under(&base).unwrap();
    let private = base.path().join("private");

    // Unrelated external process + socket that must NEVER be touched.
    let foreign_dir = root.join("foreign");
    fs::create_dir_all(&foreign_dir).unwrap();
    let foreign_sock = foreign_dir.join("tmux.sock");
    fs::write(&foreign_sock, b"foreign").unwrap();
    let mut foreign_child = std::process::Command::new("/bin/sleep")
        .arg("60")
        .spawn()
        .unwrap();
    let foreign_pid = foreign_child.id().to_string();
    assert!(pid_alive(&foreign_pid));

    let run_dir = private.join("agent-runtime").join("run");
    let kill_log = root.join("killed-sockets.log");
    let find_session_dir = || -> PathBuf {
        let mut dirs: Vec<PathBuf> = fs::read_dir(&run_dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("oc-"))
            })
            .collect();
        assert_eq!(
            dirs.len(),
            1,
            "expected 1 active session dir, found {dirs:?}"
        );
        dirs.pop().unwrap()
    };

    // The session's tmux socket, as the stub tmux was given it with `-S`.
    let socket_of = |sdir: &Path| -> PathBuf {
        PathBuf::from(
            fs::read_to_string(sdir.join("tmux.sock.path"))
                .unwrap()
                .trim(),
        )
    };
    let target = target_for(&private, "local_model", "p014");
    listed(&[("local_model", "p014")]);
    let cfg = json!({
        "protocol": "openai",
        "model": "qwen-local",
        "baseUrl": "http://127.0.0.1:11434/v1",
        "key": TEST_KEY,
    });

    // 1. A live lane when Runtime drops (simulating normal app-server SIGTERM exit).
    let (dir1, sock1, tmux_pid1, serve_pid1) = {
        let rt = Runtime::with_test_roots(&base, Some(mock_ok("Ответ 1")));
        rt.call(&target, "setup", "configure", cfg.clone())
            .await
            .unwrap();
        rt.call(&target, "mira", "chat", json!({ "prompt": "Первый" }))
            .await
            .unwrap();
        let sdir = find_session_dir();
        // OpenCode is not left to fetch its plugin from npm on a new session.
        assert!(sdir.join("opencode/package-lock.json").is_file());
        assert!(sdir.join("opencode/node_modules").is_dir());
        let sock = socket_of(&sdir);
        let tpid = fs::read_to_string(sock.with_file_name("tmux.pid"))
            .unwrap()
            .trim()
            .to_string();
        let spid = fs::read_to_string(sdir.join("serve.pid"))
            .unwrap()
            .trim()
            .to_string();
        assert!(pid_alive(&tpid), "tmux stub must be alive before drop");
        assert!(pid_alive(&spid), "serve stub must be alive before drop");
        // Drop rt directly without calling close or shutdown().
        drop(rt);
        (sdir, sock, tpid, spid)
    };
    assert!(
        wait_pid_dead(&tmux_pid1, Duration::from_secs(3)),
        "tmux server/attach child stayed alive after Runtime::drop"
    );
    assert!(
        wait_pid_dead(&serve_pid1, Duration::from_secs(3)),
        "opencode serve child stayed alive after Runtime::drop"
    );
    assert!(!dir1.exists(), "session temp dir must be cleaned on drop");
    assert!(
        !sock1.parent().unwrap().exists(),
        "socket dir must be cleaned on drop"
    );
    let log1 = fs::read_to_string(&kill_log).unwrap();
    assert!(
        log1.lines().any(|l| l == sock1.to_string_lossy()),
        "kill-server was not invoked for exact socket {sock1:?}: {log1:?}"
    );
    assert!(
        pid_alive(&foreign_pid),
        "unrelated process must not be killed"
    );
    assert!(
        foreign_sock.exists(),
        "unrelated socket must not be removed"
    );

    // What an earlier server left: its tmux server is told to end and its folder goes. (A socket too long
    // for the folder lives elsewhere and is not found: not so in a container.)
    {
        let left = run_dir.join("oc-left00");
        fs::create_dir_all(&left).unwrap();
        fs::write(left.join("tmux.sock"), b"").unwrap();
        let temp = run_dir.join("lane-left00");
        fs::create_dir_all(&temp).unwrap();
        let kept = run_dir.join("lane-left01");
        fs::create_dir_all(kept.join("opencode")).unwrap();
        fs::write(kept.join("opencode/session"), "talk").unwrap();
        fs::write(kept.join("standing.md"), "rules").unwrap();
        let stale = run_dir.join("lane-left02");
        fs::create_dir_all(&stale).unwrap();
        let month_ago = std::time::SystemTime::now() - Duration::from_secs(31 * 24 * 60 * 60);
        fs::File::create(stale.join("standing.md"))
            .and_then(|file| file.set_modified(month_ago))
            .unwrap();
        let talk = run_dir.join("lanes/0123456789ab");
        fs::create_dir_all(talk.join("work/project")).unwrap();
        fs::write(talk.join("work/project/draft"), "not in git").unwrap();
        fs::write(talk.join("tmux.sock"), b"").unwrap();
        let unused = run_dir.join("lanes/ba9876543210");
        fs::create_dir_all(unused.join("work")).unwrap();
        fs::File::open(&unused)
            .and_then(|folder| folder.set_modified(month_ago))
            .unwrap();
        Runtime::with_test_roots(&base, None).sweep_left();
        let draft = fs::read_to_string(talk.join("work/project/draft"));
        assert_eq!(draft.ok().as_deref(), Some("not in git"), "work was lost");
        assert!(!unused.exists(), "a folder of a month ago stayed");
        assert!(!temp.exists(), "a line's temporary folder stayed");
        assert!(!stale.exists(), "a block of a month ago stayed");
        assert_eq!(fs::read_dir(&kept).unwrap().count(), 1);
        assert_eq!(
            fs::read_to_string(kept.join("standing.md")).unwrap(),
            "rules"
        );
        assert!(!left.exists(), "the conversation stayed on disk");
        let log = fs::read_to_string(&kill_log).unwrap();
        assert!(
            log.lines().any(|l| l.ends_with("oc-left00/tmux.sock")),
            "{log}"
        );
        assert!(
            log.lines()
                .any(|l| l.ends_with("lanes/0123456789ab/tmux.sock")),
            "{log}"
        );
    }

    // 2. Restore after drop + Runtime::drop kills the new tmux.
    let (dir2, sock2, tmux_pid2) = {
        let rt = Runtime::with_test_roots(&base, Some(mock_ok("Ответ 2")));
        rt.call(&target, "mira", "chat", json!({ "prompt": "Второй" }))
            .await
            .unwrap();
        let sdir = find_session_dir();
        let sock = socket_of(&sdir);
        let tpid = fs::read_to_string(sock.with_file_name("tmux.pid"))
            .unwrap()
            .trim()
            .to_string();
        assert!(pid_alive(&tpid), "tmux stub must be alive before drop");
        drop(rt);
        (sdir, sock, tpid)
    };
    assert!(
        wait_pid_dead(&tmux_pid2, Duration::from_secs(3)),
        "restored tmux server stayed alive after Runtime::drop"
    );
    assert!(!dir2.exists());
    assert!(!sock2.parent().unwrap().exists());
    let log2 = fs::read_to_string(&kill_log).unwrap();
    let killed_count_after_2 = log2.lines().count();
    assert!(log2.lines().any(|l| l == sock2.to_string_lossy()));
    assert!(pid_alive(&foreign_pid));

    // 3. Restart/restore cleanly after drop + valid 12k proposal intact + oversized reply rejected
    // + chat-only session drop does not spawn tmux kill-server.
    let mode = Arc::new(AtomicUsize::new(0));
    let mode_c = mode.clone();
    let mock_replies: gateway::MockHandler = Arc::new(move |_req| {
        let m = mode_c.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            let text = if m == 0 {
                format!("{{\"roles\":\"{}\"}}", "к".repeat(12_000))
            } else {
                "я".repeat(filters::REPLY_BYTES / 2 + 5)
            };
            Some(gateway::MockRes {
                status: 200,
                content_type: "application/json".into(),
                chunks: vec![
                    json!({"choices":[{"message":{"content": text}}]})
                        .to_string()
                        .into_bytes(),
                ],
            })
        })
    });
    {
        let rt = Runtime::with_test_roots(&base, Some(mock_replies));
        let valid = rt
            .call(&target, "mira", "chat", json!({ "prompt": "План 8 ролей" }))
            .await
            .unwrap();
        let expected = format!("{{\"roles\":\"{}\"}}", "к".repeat(12_000));
        assert_eq!(valid["reply"].as_str().unwrap(), expected);

        let too_large = rt
            .call(
                &target,
                "mira",
                "chat",
                json!({ "prompt": "Слишком длинный" }),
            )
            .await
            .unwrap_err();
        assert_eq!(too_large, StatusCode::PAYLOAD_TOO_LARGE);
        drop(rt);
    }
    let log3 = fs::read_to_string(&kill_log).unwrap();
    assert_eq!(
        log3.lines().count(),
        killed_count_after_2 + 1,
        "the lane's TUI is its own tmux: dropping the lane kills exactly that one socket"
    );
    assert!(pid_alive(&foreign_pid));
    let _ = foreign_child.kill();
    let _ = foreign_child.wait();
}

#[tokio::test]
async fn f54_gateway_structured_schema_is_one_shot_openai_only_on_http_and_mock() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let schema = Arc::new(json!({
        "type": "object",
        "properties": { "goal": { "type": "string", "minLength": 1, "maxLength": 80 } },
        "required": ["goal"],
        "additionalProperties": false
    }));

    // 1. Upstream::Mock on OpenAI: first turn rewrites body, second plain turn is untouched.
    let seen = Arc::new(StdMutex::new(Vec::<Value>::new()));
    let seen_c = seen.clone();
    let mock: gateway::MockHandler = Arc::new(move |req| {
        let seen = seen_c.clone();
        Box::pin(async move {
            let parsed: Value = serde_json::from_slice(&req.body).unwrap();
            seen.lock().unwrap().push(parsed);
            Some(gateway::MockRes {
                status: 200,
                content_type: "application/json".into(),
                chunks: vec![
                    br#"{"choices":[{"message":{"content":"{\"goal\":\"ok\"}"}}]}"#.to_vec(),
                ],
            })
        })
    });
    let ep_openai = Endpoint {
        model: "qwen-local".into(),
        protocol: Protocol::OpenAi,
        base_url: "http://127.0.0.1:11434/v1".into(),
        key: Secret::new(TEST_KEY.into()),
        revision: String::new(),
        served: String::new(),
    };
    let gw = Gateway::start(Upstream::Mock(mock), ep_openai.clone(), "f54m")
        .await
        .unwrap();
    let model = gw.model_for("mira");
    let cli = reqwest::Client::builder().no_proxy().build().unwrap();

    let (_tx1, rx1) = watch::channel(false);
    gw.begin(rx1, Some(schema.clone()));
    let res = cli
        .post(format!("{}/chat/completions", model.url))
        .header("authorization", format!("Bearer {}", gw.token()))
        .header("content-type", "application/json")
        .body(
            json!({
                "model": ep_openai.model,
                "messages": [{"role": "user", "content": "plan"}],
                "stream": true,
                "max_tokens": 8192,
                "max_completion_tokens": 8192,
                "top_p": 0.9
            })
            .to_string(),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(res.status().as_u16(), 200);
    assert_eq!(gw.end(), 200);

    // Second turn on same gateway without schema must stay plain.
    let (_tx2, rx2) = watch::channel(false);
    gw.begin(rx2, None);
    let res2 = cli
        .post(format!("{}/chat/completions", model.url))
        .header("authorization", format!("Bearer {}", gw.token()))
        .header("content-type", "application/json")
        .body(
            json!({
                "model": ep_openai.model,
                "messages": [{"role": "user", "content": "chat"}],
                "stream": true,
                "temperature": 0.7
            })
            .to_string(),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(res2.status().as_u16(), 200);
    assert_eq!(gw.end(), 200);
    gw.stop();

    {
        let reqs = seen.lock().unwrap();
        assert_eq!(reqs.len(), 2);
        assert_eq!(reqs[0]["response_format"]["type"], "json_schema");
        assert_eq!(reqs[0]["response_format"]["json_schema"]["name"], "result");
        assert_eq!(reqs[0]["response_format"]["json_schema"]["strict"], true);
        assert_eq!(reqs[0]["response_format"]["json_schema"]["schema"], *schema);
        assert_eq!(reqs[0]["temperature"], json!(0.1));
        assert_eq!(reqs[0]["max_tokens"], 8192);
        assert_eq!(reqs[0]["max_completion_tokens"], 8192);
        assert_eq!(reqs[0]["stream"], true);
        assert_eq!(reqs[0]["top_p"], json!(0.9));
        assert!(!reqs[0].to_string().contains(TEST_KEY));

        assert!(reqs[1].get("response_format").is_none());
        assert_eq!(reqs[1]["temperature"], json!(0.7));
        assert_eq!(reqs[1]["stream"], true);
    }

    // 2. Upstream::Http on OpenAI applies the exact same central rewrite.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let up_addr = listener.local_addr().unwrap();
    let http_seen = Arc::new(StdMutex::new(Value::Null));
    let http_seen_c = http_seen.clone();
    let server = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut buf = vec![0u8; 8192];
        let n = sock.read(&mut buf).await.unwrap();
        let raw = &buf[..n];
        let split = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        *http_seen_c.lock().unwrap() = serde_json::from_slice(&raw[split + 4..]).unwrap();
        let resp = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}";
        sock.write_all(resp.as_bytes()).await.unwrap();
        let _ = sock.shutdown().await;
    });
    let mut ep_http = Endpoint {
        model: "qwen-http".into(),
        protocol: Protocol::OpenAi,
        base_url: format!("http://localhost:{}/v1", up_addr.port()),
        key: Secret::new(String::new()),
        revision: String::new(),
        served: String::new(),
    };
    endpoint::normalize_for(Kind::LocalModel, &mut ep_http, endpoint::HostMode::Native).unwrap();
    let client = endpoint::client_for(&ep_http, true, endpoint::HostMode::Native)
        .await
        .unwrap();
    let gw_http = Gateway::start(Upstream::Http(client), ep_http.clone(), "f54h")
        .await
        .unwrap();
    let (_txh, rxh) = watch::channel(false);
    gw_http.begin(rxh, Some(schema.clone()));
    let res_http = cli
        .post(format!(
            "{}/chat/completions",
            gw_http.model_for("mira").url
        ))
        .header("authorization", format!("Bearer {}", gw_http.token()))
        .header("content-type", "application/json")
        .body(
            json!({
                "model": ep_http.model,
                "stream": true,
                "max_completion_tokens": 4096
            })
            .to_string(),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(res_http.status().as_u16(), 200);
    assert_eq!(gw_http.end(), 200);
    gw_http.stop();
    server.await.unwrap();
    {
        let body = http_seen.lock().unwrap();
        assert_eq!(body["response_format"]["json_schema"]["schema"], *schema);
        assert_eq!(body["temperature"], json!(0.1));
        assert!(body.get("max_tokens").is_none());
        assert_eq!(body["max_completion_tokens"], 4096);
        assert_eq!(body["stream"], true);
    }

    // 3. Anthropic gateway never rewrites body even if a schema is supplied.
    let anth_seen = Arc::new(StdMutex::new(Value::Null));
    let anth_seen_c = anth_seen.clone();
    let anth_mock: gateway::MockHandler = Arc::new(move |req| {
        let anth_seen = anth_seen_c.clone();
        Box::pin(async move {
            *anth_seen.lock().unwrap() = serde_json::from_slice(&req.body).unwrap();
            Some(gateway::MockRes {
                status: 200,
                content_type: "application/json".into(),
                chunks: vec![br#"{"content":[{"text":"ok"}]}"#.to_vec()],
            })
        })
    });
    let ep_anth = Endpoint {
        model: "claude-local".into(),
        protocol: Protocol::Anthropic,
        base_url: "http://127.0.0.1:11434".into(),
        key: Secret::new(String::new()),
        revision: String::new(),
        served: String::new(),
    };
    let gw_anth = Gateway::start(Upstream::Mock(anth_mock), ep_anth.clone(), "f54a")
        .await
        .unwrap();
    let (_txa, rxa) = watch::channel(false);
    gw_anth.begin(rxa, Some(schema));
    let res_anth = cli
        .post(format!("{}/messages", gw_anth.model_for("mira").url))
        .header("x-api-key", gw_anth.token())
        .header("content-type", "application/json")
        .body(json!({ "model": ep_anth.model, "max_tokens": 4096 }).to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(res_anth.status().as_u16(), 200);
    assert_eq!(gw_anth.end(), 200);
    gw_anth.stop();
    let body_anth = anth_seen.lock().unwrap();
    assert!(body_anth.get("response_format").is_none());
    assert!(body_anth.get("temperature").is_none());
    assert_eq!(body_anth["max_tokens"], 4096);
}

/// TERMINAL-ETA 1: opening the terminal of an OpenCode work with no lane starts it (the room, the
/// gateway, the session and its TUI on the profile's model) and asks the model nothing; opening it
/// again keeps the same lane; a profile that is not connected starts nothing.
#[tokio::test]
async fn f02_opening_the_terminal_starts_the_opencode_lane_without_a_prompt() {
    const MARKER: &str = "HORNHOOF_F02_OPEN_SUBPROC";
    let Some(root) = env::var_os(MARKER).map(PathBuf::from) else {
        let dir = super::super::staging::Scratch::temporary().unwrap();
        let temp = &dir.0;
        let current = std::thread::current().name().unwrap().to_string();
        let oc = stub_launcher(temp, &stub_filter_name(&current));
        let tm = temp.join("tmux-open");
        let script = r#"#!/bin/sh
set -eu
while [ "$#" -gt 0 ]; do
  case "$1" in
    -u) shift ;;
    -S) shift 2 ;;
    -f) shift 2 ;;
    *) break ;;
  esac
done
case "${1-}" in
  has-session) test -f "$HOME/tmux.started"; exit 0 ;;
  new-session) touch "$HOME/tmux.started"; echo x >> "@ROOT@/tmux.sessions"; exit 0 ;;
  capture-pane) printf 'OpenCode\n'; exit 0 ;;
  list-sessions) test -f "$HOME/tmux.started" ;;
  kill-server) rm -f "$HOME/tmux.started"; exit 0 ;;
  *) exit 0 ;;
esac
"#;
        // The session's tmux runs with the session's own HOME and PATH (opencode.rs, terminal
        // context): the count goes to this test's root by its absolute path.
        let script = script.replace("@ROOT@", &temp.to_string_lossy());
        fs::write(&tm, script).unwrap();
        fs::set_permissions(&tm, fs::Permissions::from_mode(0o700)).unwrap();
        clean_child(
            MARKER,
            temp,
            &[
                ("APP_DATA_DIR", temp.join("data")),
                ("HORNHOOF_PRIVATE_DIR", temp.join("private")),
                ("HORNHOOF_OPENCODE_BIN", oc),
                ("HORNHOOF_TMUX_BIN", tm),
            ],
        );
        return;
    };

    // The granted folders of the store, in a test folder of the slice's own (removed with `base`).
    let base = resources().temp("rt").unwrap();
    Roots::under(&base).unwrap();
    let private = base.path().join("private");
    let asked = Arc::new(AtomicUsize::new(0));
    let counted = asked.clone();
    let mock: gateway::MockHandler = Arc::new(move |_req| {
        counted.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            Some(gateway::MockRes {
                status: 200,
                content_type: "application/json".into(),
                chunks: vec![
                    json!({"choices":[{"message":{"content":"OK"}}]})
                        .to_string()
                        .into_bytes(),
                ],
            })
        })
    });
    let rt = Arc::new(Runtime::with_test_roots(&base, Some(mock)));
    let target = target_for(&private, "local_model", "p021");
    listed(&[("local_model", "p021"), ("api", "p022")]);
    // Not connected: nothing to start.
    assert_eq!(
        rt.open_lane(&target, "mira", None).await,
        Err(StatusCode::UNAUTHORIZED)
    );
    assert!(rt.pane(&target.id, "mira").await.is_none());
    rt.call(
        &target,
        "setup",
        "configure",
        json!({
            "protocol": "openai",
            "model": "qwen-local",
            "baseUrl": "http://127.0.0.1:11434/v1",
            "key": TEST_KEY,
        }),
    )
    .await
    .unwrap();
    let before = asked.load(Ordering::SeqCst);

    rt.open_lane(&target, "mira", None).await.unwrap();
    // The session's tmux is this test's fake (HORNHOOF_TMUX_BIN; there is no other way in): it
    // counted the session in this root, which a system tmux would never do.
    let sessions = || fs::read_to_string(root.join("tmux.sessions")).unwrap_or_default();
    assert_eq!(
        sessions().lines().count(),
        1,
        "the fake tmux started the session"
    );
    let pane = rt
        .pane(&target.id, "mira")
        .await
        .expect("the mirror sees the lane");
    assert_eq!(pane.model.as_deref(), Some("qwen-local"));
    assert_eq!(
        asked.load(Ordering::SeqCst),
        before,
        "nothing is asked of the model"
    );
    let room = rt.room(&target.id, "mira").await.unwrap();

    // Opened again, with the member's model of another provider: the same live lane on the
    // profile's model, no second session (only an API profile takes the member's model).
    rt.open_lane(&target, "mira", Some("claude-opus".into()))
        .await
        .unwrap();
    let again = rt.room(&target.id, "mira").await.unwrap();
    assert!(Arc::ptr_eq(&room, &again));
    assert_eq!(sessions().lines().count(), 1);
    assert_eq!(asked.load(Ordering::SeqCst), before);

    // An API profile on its own model: opening, then a chat of a member who chose no model, works
    // in the same room on the profile's model; no other model is made up for the chat.
    let api = target_for(&private, "api", "p022");
    rt.call(
        &api,
        "setup",
        "configure",
        json!({ "protocol": "openai", "model": "gpt-5-mini", "key": TEST_KEY }),
    )
    .await
    .unwrap();
    rt.open_lane(&api, "mira", None).await.unwrap();
    let opened = rt.room(&api.id, "mira").await.unwrap();
    let call = super::super::chat::opencode_call("api", &json!({"model": "auto"}), "Привет");
    rt.call(&api, "mira", "chat", call).await.unwrap();
    let chatted = rt.room(&api.id, "mira").await.unwrap();
    assert!(
        Arc::ptr_eq(&opened, &chatted),
        "the chat used the opened room"
    );
    let pane = rt.pane(&api.id, "mira").await.unwrap();
    assert_eq!(pane.model.as_deref(), Some("gpt-5-mini"));

    rt.shutdown().await;
}

/// macOS: `sun_path` holds 104 bytes with its NUL. An OpenCode session's socket is in its session
/// folder while the whole socket path fits (a session folder below a 49-byte `$TMPDIR`, or below a
/// native server's `<project>/target/local-data`, does not), else in a short temporary folder of the
/// session's own, where it fits and binds. That folder goes with the value.
#[test]
fn an_opencode_socket_is_in_the_session_folder_while_it_fits_else_in_a_short_one() {
    const SOCKET: &str = "tmux.sock";
    let base = resources().temp_short("oc").unwrap();
    let room = terminal::SOCKET_PATH_MAX - "/".len() - SOCKET.len();
    let below = base.path().as_os_str().len() + "/".len();
    assert!(below < room, "{:?}", base.path());
    let fits = base.sub_create("a".repeat(room - below), 0o700).unwrap();
    assert_eq!(
        fits.join(SOCKET).unwrap().as_os_str().len(),
        terminal::SOCKET_PATH_MAX
    );
    assert!(opencode::sockets_for(&fits).unwrap().is_none());
    let long = base
        .sub_create("b".repeat(room - below + 1), 0o700)
        .unwrap();
    let short = opencode::sockets_for(&long)
        .unwrap()
        .expect("a short socket folder");
    let sock = short.join(SOCKET).unwrap();
    assert!(
        sock.as_os_str().len() <= terminal::SOCKET_PATH_MAX,
        "{sock:?}"
    );
    std::os::unix::net::UnixListener::bind(&sock).unwrap();
    let own = short.stat("").unwrap();
    assert!(own.is_dir());
    assert_eq!(own.mode & 0o777, 0o700);
    let gone = short.path().to_path_buf();
    drop(short);
    assert!(!gone.exists());
}

/// Runs the calling test again in a process of its own with the runtime's stand-ins (the stub OpenCode
/// launcher and the stub tmux), as f45_04 does: the runtime's `configure` starts OpenCode. In the parent
/// it waits for the child, which must pass, and gives `None`; in the
/// child it gives the child's folder.
pub(super) fn in_own_process(marker: &str) -> Option<PathBuf> {
    in_own_process_with(marker, false)
}

/// As [`in_own_process`]; with `squatting`, the stub OpenCode is the squatter ([`squatting_launcher`]),
/// writing what reaches it to `squatted.log` in the child's folder.
fn in_own_process_with(marker: &str, squatting: bool) -> Option<PathBuf> {
    if let Some(root) = env::var_os(marker) {
        return Some(PathBuf::from(root));
    }
    let dir = super::super::staging::Scratch::temporary().unwrap();
    let temp = &dir.0;
    let current = std::thread::current().name().unwrap().to_string();
    let oc = if squatting {
        squatting_launcher(
            temp,
            &stub_filter_name(&current),
            &temp.join("squatted.log"),
        )
    } else {
        stub_launcher(temp, &stub_filter_name(&current))
    };
    let tm = tmux_stub(temp);
    clean_child(
        marker,
        temp,
        &[
            ("APP_DATA_DIR", temp.join("data")),
            ("HORNHOOF_PRIVATE_DIR", temp.join("private")),
            ("HORNHOOF_OPENCODE_BIN", oc),
            ("HORNHOOF_TMUX_BIN", tm),
        ],
    );
    None
}

/// One gateway request to `url` (an OpenAI-protocol lane gateway) with `token`; `None` when nothing answers.
async fn lane_post(url: &str, token: &str, model: &str) -> Option<u16> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(10))
        .build()
        .ok()?;
    let res = client
        .post(format!("{url}/chat/completions"))
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(json!({ "model": model }).to_string())
        .send()
        .await
        .ok()?;
    Some(res.status().as_u16())
}

/// F07/F66 O5 (the captain): a task's OpenCode lane reaches the model only through a gateway of its own,
/// read from the profile's sealed endpoint, with a token of its own: another lane's token is refused there,
/// and once the lane's gateway is stopped its token is refused (nothing answers, or 403) and the upstream is
/// never reached with it. Only the runtime's test upstream answers; no model is called.
#[tokio::test]
async fn o5_a_lanes_gateway_has_its_own_token_and_stop_revokes_it() {
    // The runtime's `configure` starts OpenCode: the stub launcher and stub tmux, in a process of its own.
    if in_own_process("HORNHOOF_O5_LANE_GATEWAY_SUBPROC").is_none() {
        return;
    }
    let base = resources().temp("o5-lane-gateway").unwrap();
    Roots::under(&base).unwrap();
    let private = base.path().join("private");
    let hits = Arc::new(AtomicUsize::new(0));
    let counted = hits.clone();
    let mock: gateway::MockHandler = Arc::new(move |req| {
        let counted = counted.clone();
        Box::pin(async move {
            if !String::from_utf8_lossy(&req.body).contains("Reply OK.") {
                counted.fetch_add(1, Ordering::SeqCst);
            }
            Some(gateway::MockRes {
                status: 200,
                content_type: "application/json".into(),
                chunks: vec![
                    json!({"choices":[{"message":{"content": "OK"}}]})
                        .to_string()
                        .into_bytes(),
                ],
            })
        })
    });
    let rt = Runtime::with_test_roots(&base, Some(mock));
    let target = target_for(&private, "local_model", "p0a5");
    let cfg = json!({
        "protocol": "openai",
        "model": "lane-model",
        "baseUrl": "http://127.0.0.1:11434/v1",
        "key": TEST_KEY,
    });
    rt.call(&target, "setup", "configure", cfg).await.unwrap();

    // An agent name of this test's own: `forget_agent` of another test never reaches its gateways (G1).
    let a = rt.lane_gateway(&target, "o5-lane-agent").await.unwrap();
    let b = rt.lane_gateway(&target, "o5-lane-agent").await.unwrap();
    assert_eq!((a.model(), a.anthropic()), ("lane-model", false));
    assert_ne!(a.token(), b.token(), "two lanes share a token");
    assert_ne!(a.url(), b.url());
    for token in [a.token(), b.token()] {
        assert!(token.len() >= 32 && !token.contains(TEST_KEY));
    }
    let (_turn_a, _turn_b) = (a.begin_turn(), b.begin_turn());
    // One lane's token is not the other's.
    assert_eq!(lane_post(a.url(), b.token(), a.model()).await, Some(403));
    assert_eq!(lane_post(b.url(), a.token(), b.model()).await, Some(403));
    assert_eq!(hits.load(Ordering::SeqCst), 0);
    assert_eq!(lane_post(a.url(), a.token(), a.model()).await, Some(200));
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    // Stopped: its token is refused, and the other lane's gateway goes on.
    let (url, token) = (a.url().to_owned(), a.token().to_owned());
    a.stop();
    let _again = a.begin_turn();
    let after = lane_post(&url, &token, "lane-model").await;
    assert!(matches!(after, None | Some(403)), "{after:?}");
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "a stopped lane's token reached the upstream"
    );
    assert_eq!(lane_post(b.url(), b.token(), b.model()).await, Some(200));
    b.stop();
}

/// O5: without a connected profile there is no lane gateway, and nothing is created for it.
#[tokio::test]
async fn o5_no_connected_profile_no_lane_gateway() {
    let base = resources().temp("o5-no-profile").unwrap();
    Roots::under(&base).unwrap();
    let private = base.path().join("private");
    let rt = Runtime::with_test_roots(&base, Some(mock_ok("never")));
    let target = target_for(&private, "local_model", "p0b6");
    assert!(rt.lane_gateway(&target, "mira").await.is_err());
    assert!(
        !base
            .path()
            .join("private/agent-runtime/machine.key")
            .exists()
    );
}

/// F65 G1 (before the lane's turn is wired): a lane gateway holds only while the profile's sealed endpoint
/// is the one it started over. Without its lane's `stop`: the endpoint re-sealed (another revision), the
/// profile forgotten (no endpoint), or the agent forgotten by the runtime (excluded, moved): its next request
/// is 403 and the upstream is not reached; it stays refused after.
#[tokio::test]
async fn g1_a_lane_gateway_ends_when_its_profile_or_agent_does_without_stop() {
    // The runtime's `configure` starts OpenCode: the stub launcher and stub tmux, in a process of its own.
    if in_own_process("HORNHOOF_G1_LANE_GATEWAY_SUBPROC").is_none() {
        return;
    }
    let base = resources().temp("g1-lane-gateway").unwrap();
    Roots::under(&base).unwrap();
    let private = base.path().join("private");
    let hits = Arc::new(AtomicUsize::new(0));
    let counted = hits.clone();
    let mock: gateway::MockHandler = Arc::new(move |req| {
        let counted = counted.clone();
        Box::pin(async move {
            if !String::from_utf8_lossy(&req.body).contains("Reply OK.") {
                counted.fetch_add(1, Ordering::SeqCst);
            }
            Some(gateway::MockRes {
                status: 200,
                content_type: "application/json".into(),
                chunks: vec![
                    json!({"choices":[{"message":{"content": "OK"}}]})
                        .to_string()
                        .into_bytes(),
                ],
            })
        })
    });
    let rt = Runtime::with_test_roots(&base, Some(mock));
    // An agent name of this test's own: `forget_agent` of another test never reaches its gateways.
    let agent = "g1-lane-agent";
    let target = target_for(&private, "local_model", "p0c7");
    let cfg = |key: &str| {
        json!({
            "protocol": "openai",
            "model": "lane-model",
            "baseUrl": "http://127.0.0.1:11434/v1",
            "key": key,
        })
    };
    rt.call(&target, "setup", "configure", cfg(TEST_KEY))
        .await
        .unwrap();
    // While the endpoint is the one it started over, it lets a turn through.
    let current = rt.lane_gateway(&target, agent).await.unwrap();
    let _turn = current.begin_turn();
    assert_eq!(
        lane_post(current.url(), current.token(), current.model()).await,
        Some(200)
    );
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    // 1. Re-sealed with another key: another revision.
    rt.call(
        &target,
        "setup",
        "configure",
        cfg("fixture-only-another-key"),
    )
    .await
    .unwrap();
    for _ in 0..2 {
        let _turn = current.begin_turn();
        assert_eq!(
            lane_post(current.url(), current.token(), current.model()).await,
            Some(403)
        );
    }
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "another revision reached the upstream"
    );

    // 2. The profile forgotten: no endpoint.
    let gone = rt.lane_gateway(&target, agent).await.unwrap();
    rt.call(&target, "setup", "forget", json!({}))
        .await
        .unwrap();
    let _turn = gone.begin_turn();
    assert_eq!(
        lane_post(gone.url(), gone.token(), gone.model()).await,
        Some(403)
    );
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "a forgotten profile reached the upstream"
    );

    // 3. The agent forgotten by the runtime (excluded, or its assignment moved): no store change.
    rt.call(&target, "setup", "configure", cfg(TEST_KEY))
        .await
        .unwrap();
    let left = rt.lane_gateway(&target, agent).await.unwrap();
    let other = rt.lane_gateway(&target, "g1-other-agent").await.unwrap();
    rt.forget_agent(agent).await;
    let _turn = left.begin_turn();
    assert_eq!(
        lane_post(left.url(), left.token(), left.model()).await,
        Some(403)
    );
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "a forgotten agent reached the upstream"
    );
    // Another agent's lane gateway goes on; moving an agent off this profile ends it too.
    let _turn = other.begin_turn();
    assert_eq!(
        lane_post(other.url(), other.token(), other.model()).await,
        Some(200)
    );
    rt.forget_agent_outside("g1-other-agent", Some("p0d8"))
        .await;
    let _turn = other.begin_turn();
    assert_eq!(
        lane_post(other.url(), other.token(), other.model()).await,
        Some(403)
    );
    assert_eq!(hits.load(Ordering::SeqCst), 2);
}

/// F65 G1, test isolation: a test runtime's `forget_agent*` reaches only the lane gateways of its own root
/// (its data folder), not another test's with the same agent's name: two roots, one name, forget in one.
#[tokio::test]
async fn g1_forget_in_one_test_root_leaves_another_roots_lane_gateways() {
    // The runtime's `configure` starts OpenCode: the stub launcher and stub tmux, in a process of its own.
    if in_own_process("HORNHOOF_G1_ROOTS_SUBPROC").is_none() {
        return;
    }
    let gateway_in = |name: &'static str| async move {
        let base = resources().temp(name).unwrap();
        Roots::under(&base).unwrap();
        let private = base.path().join("private");
        let rt = Runtime::with_test_roots(&base, Some(mock_ok("OK")));
        let target = target_for(&private, "local_model", "p0e9");
        let cfg = json!({
            "protocol": "openai",
            "model": "lane-model",
            "baseUrl": "http://127.0.0.1:11434/v1",
            "key": TEST_KEY,
        });
        rt.call(&target, "setup", "configure", cfg).await.unwrap();
        let gw = rt.lane_gateway(&target, "mira").await.unwrap();
        (base, rt, gw)
    };
    let (_one, rt_one, gw_one) = gateway_in("g1-root-one").await;
    let (_two, _rt_two, gw_two) = gateway_in("g1-root-two").await;
    rt_one.forget_agent("mira").await;
    let _turn = gw_one.begin_turn();
    assert_eq!(
        lane_post(gw_one.url(), gw_one.token(), gw_one.model()).await,
        Some(403)
    );
    let _turn = gw_two.begin_turn();
    assert_eq!(
        lane_post(gw_two.url(), gw_two.token(), gw_two.model()).await,
        Some(200),
        "forget in one test's root ended another's lane gateway"
    );
}

/// OC1 (F65): where OpenCode listens is only what OpenCode itself says once it listens, a line of its
/// stdout, read strictly: `opencode server listening on http://127.0.0.1:<port>`, the port a plain number
/// from 1 to 65535. Any other host, scheme, form or trailing word is not that line.
#[test]
fn oc1_only_opencodes_own_line_says_where_it_listens() {
    let said = |line: &str| opencode::listening_port(line);
    assert_eq!(
        said("opencode server listening on http://127.0.0.1:4096"),
        Some(4096)
    );
    assert_eq!(
        said("opencode server listening on http://127.0.0.1:4096\r\n"),
        Some(4096)
    );
    assert_eq!(
        said("opencode server listening on http://127.0.0.1:65535"),
        Some(65535)
    );
    for not in [
        "",
        "running 1 test",
        "opencode server listening on http://127.0.0.1:0",
        "opencode server listening on http://127.0.0.1:65536",
        "opencode server listening on http://127.0.0.1:04096",
        "opencode server listening on http://127.0.0.1:+4096",
        "opencode server listening on http://127.0.0.1:4096/",
        "opencode server listening on http://127.0.0.1:4096 now",
        "opencode server listening on http://0.0.0.0:4096",
        "opencode server listening on http://localhost:4096",
        "opencode server listening on http://[::1]:4096",
        "opencode server listening on https://127.0.0.1:4096",
        "opencode server listening on http://127.0.0.1:",
        "x opencode server listening on http://127.0.0.1:4096",
    ] {
        assert_eq!(said(not), None, "{not:?}");
    }
}

/// OC1 (F65): a process on a port that never said it listens there gets nothing: not the server's password,
/// not a session, not a turn. The stub OpenCode here squats whatever port it is given and never says so;
/// the start is refused and the squatter got no request. The ordinary start (the stub saying its line) is
/// every other test of the runtime.
#[tokio::test]
async fn oc1_a_port_whose_server_never_said_it_listens_there_gets_nothing() {
    let Some(root) = in_own_process_with("HORNHOOF_OC1_SQUAT_SUBPROC", true) else {
        return;
    };
    let base = resources().temp("oc1-squat").unwrap();
    Roots::under(&base).unwrap();
    let private = base.path().join("private");
    let mock: gateway::MockHandler = Arc::new(move |_| {
        Box::pin(async move {
            Some(gateway::MockRes {
                status: 200,
                content_type: "application/json".into(),
                chunks: vec![
                    json!({"choices":[{"message":{"content": "OK"}}]})
                        .to_string()
                        .into_bytes(),
                ],
            })
        })
    });
    let rt = Runtime::with_test_roots(&base, Some(mock));
    let target = target_for(&private, "local_model", "p0c1");
    let cfg = json!({
        "protocol": "openai",
        "model": "oc1-model",
        "baseUrl": "http://127.0.0.1:11434/v1",
        "key": TEST_KEY,
    });
    assert!(rt.call(&target, "setup", "configure", cfg).await.is_err());
    let squatted = fs::read_to_string(root.join("squatted.log")).unwrap_or_default();
    assert_eq!(squatted, "", "the squatter was reached");
}

/// OC1b (F65): once its OpenCode has exited, a session sends nothing more: its port may be anyone's by
/// then. The stub OpenCode is killed, an impostor listens on its very port; the session's next requests
/// are refused before they go, and the impostor gets none (no password, no turn).
#[tokio::test]
async fn oc1b_a_session_whose_opencode_exited_calls_nothing() {
    if in_own_process("HORNHOOF_OC1B_EXITED_SUBPROC").is_none() {
        return;
    }
    let base = resources().temp("oc1b").unwrap();
    Roots::under(&base).unwrap();
    let private = base.path().join("private");
    let rt = Runtime::with_test_roots(&base, Some(mock_ok("Ответ")));
    let target = target_for(&private, "local_model", "p0c2");
    listed(&[("local_model", "p0c2")]);
    let cfg = json!({
        "protocol": "openai",
        "model": "oc1b-model",
        "baseUrl": "http://127.0.0.1:11434/v1",
        "key": TEST_KEY,
    });
    rt.call(&target, "setup", "configure", cfg).await.unwrap();
    rt.call(&target, "mira", "chat", json!({ "prompt": "Первый" }))
        .await
        .unwrap();
    let session = rt
        .session_for_test(&target.id, "mira")
        .await
        .expect("a live session");
    let port: u16 = session
        .address
        .rsplit(':')
        .next()
        .and_then(|p| p.parse().ok())
        .expect("the session's port");
    let pid = fs::read_to_string(Path::new(&session.folder).join("serve.pid"))
        .unwrap()
        .trim()
        .to_string();
    std::process::Command::new("/bin/kill")
        .args(["-9", &pid])
        .status()
        .unwrap();
    // The child is still ours. On macOS, a terminated child remains visible to kill -0
    // until its parent collects the exit status. Wait for it and check the PID separately.
    tokio::time::timeout(Duration::from_secs(5), async {
        while !session.exited() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("OpenCode has not exited");
    assert!(!pid_alive(&pid), "the stub lives");
    // The impostor, on the very port the session knows.
    let impostor = TcpListener::bind(("127.0.0.1", port)).unwrap();
    let reached = Arc::new(StdMutex::new(Vec::<String>::new()));
    let seen = reached.clone();
    std::thread::spawn(move || {
        for mut stream in impostor.incoming().flatten() {
            let Some(req) = read_http_req(&mut stream) else {
                continue;
            };
            let auth = req.heads.iter().any(|(k, _)| k == "authorization");
            seen.lock()
                .unwrap()
                .push(format!("{} {} auth={auth}", req.method, req.path));
            write_http_json(&mut stream, 200, &json!({}));
        }
    });
    assert!(session.prompt("msg_oc1b", "Второй", None).await.is_err());
    assert!(session.export().await.is_err());
    assert_eq!(
        *reached.lock().unwrap(),
        Vec::<String>::new(),
        "the impostor was reached"
    );
}

/// What a person typed into the terminal is in no letter: a session put away idle, or by a ship that stops, goes
/// on from it.
#[tokio::test]
async fn what_was_typed_into_the_terminal_outlives_its_session() {
    if in_own_process("HORNHOOF_TYPED_KEPT_SUBPROC").is_none() {
        return;
    }
    let base = resources().temp("typed-kept").unwrap();
    Roots::under(&base).unwrap();
    let private = base.path().join("private");
    let rt = Runtime::with_test_roots(&base, Some(mock_ok("Ответ")));
    let target = target_for(&private, "local_model", "p0c3");
    listed(&[("local_model", "p0c3")]);
    let cfg = json!({
        "protocol": "openai",
        "model": "typed-model",
        "baseUrl": "http://127.0.0.1:11434/v1",
        "key": TEST_KEY,
    });
    rt.call(&target, "setup", "configure", cfg).await.unwrap();
    for (typed, stops) in [("Набрано раз", false), ("Набрано два", true)] {
        rt.call(&target, "mira", "open", json!({})).await.unwrap();
        let session = rt.session_for_test(&target.id, "mira").await.unwrap();
        // The program's own terminal asks its server the same way, past the room.
        session
            .prompt(&format!("msg_{stops}"), typed, None)
            .await
            .unwrap();
        drop(session);
        if stops {
            rt.shutdown().await;
        } else {
            rt.reap(Instant::now() + IDLE_TTL + Duration::from_secs(1))
                .await;
        }
        assert!(rt.session_for_test(&target.id, "mira").await.is_none());
        rt.call(&target, "mira", "open", json!({})).await.unwrap();
        let session = rt.session_for_test(&target.id, "mira").await.unwrap();
        let told = String::from_utf8(session.export().await.unwrap()).unwrap();
        assert!(told.contains(typed), "{told}");
    }
    rt.shutdown().await;
}

/// A dropped turn ends its server inside the drop: a kill left to a later task could reach the server a
/// new turn has started meanwhile. Nothing is awaited after the drop, so no task runs before the check.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_dropped_turn_has_killed_its_server_before_anything_else_runs() {
    if in_own_process("HORNHOOF_TURN_DROP_SUBPROC").is_none() {
        return;
    }
    let base = resources().temp("turn-drop").unwrap();
    Roots::under(&base).unwrap();
    let private = base.path().join("private");
    let rt = Runtime::with_test_roots(&base, Some(mock_ok("Ответ")));
    let target = target_for(&private, "local_model", "p0c3");
    listed(&[("local_model", "p0c3")]);
    let cfg = json!({
        "protocol": "openai",
        "model": "drop-model",
        "baseUrl": "http://127.0.0.1:11434/v1",
        "key": TEST_KEY,
    });
    rt.call(&target, "setup", "configure", cfg).await.unwrap();
    let since = app_platform::processes::now();
    rt.call(&target, "mira", "chat", json!({ "prompt": "Первый" }))
        .await
        .unwrap();
    let session = rt
        .session_for_test(&target.id, "mira")
        .await
        .expect("a live session");
    let pid = fs::read_to_string(Path::new(&session.folder).join("serve.pid"))
        .unwrap()
        .trim()
        .to_string();
    let entry = rt
        .profiles
        .lock()
        .unwrap()
        .get(&target.id)
        .cloned()
        .unwrap();
    let room = entry.rooms.lock().await.get("mira").cloned().unwrap();
    let gateway = room.live.lock().await.gateway.clone().unwrap();
    drop(TurnGuard {
        cancel: watch::channel(false).0,
        life: watch::channel(false).0,
        gateway,
        session,
        since,
        active: true,
    });
    // A killed child nobody has waited for yet is a zombie.
    let running = || {
        fs::read_to_string(format!("/proc/{pid}/stat"))
            .is_ok_and(|s| !s.rsplit_once(')').is_some_and(|s| s.1.starts_with(" Z")))
    };
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while running() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!running(), "the server outlived the drop");
}

/// Codex seam (Liza 2, 3): a `codex_api` profile's endpoint is kept by the rules of `api` (the fixed OpenAI
/// address and protocol, a key of its own, no address of the owner's) at a place of its own kind, never
/// an `api` profile's; OpenCode never runs it.
#[test]
fn a_codex_api_profile_keeps_its_endpoint_by_the_rules_of_api() {
    assert_eq!(Kind::parse("codex_api"), Some(Kind::Api));
    assert!(super::super::profiles::supported("codex_api"));
    assert!(!handles("codex_api"));
    let base = resources().temp("codex-api-store").unwrap();
    let private = base.path().join("private");
    let st = Store::open(Roots::under(&base).unwrap()).unwrap();
    let loc = st
        .location(&target_for(&private, "codex_api", "p0c0"), "mira")
        .expect("a codex_api profile has its place");
    assert_eq!(loc.kind, Kind::Api);
    assert!(!loc.legacy);
    let api = st
        .location(&target_for(&private, "api", "p0c0"), "mira")
        .unwrap();
    assert_ne!(loc.name, api.name);
    // Elsewhere than its own kind's folder it has none.
    assert!(
        st.location(
            &Target {
                kind: "codex_api".into(),
                ..target_for(&private, "api", "p0c0")
            },
            "mira"
        )
        .is_none()
    );
    let ok = json!({"action": "add", "name": "Codex", "kind": "codex_api", "key": TEST_KEY});
    assert_eq!(super::super::setup::validate(&ok), Ok(()));
    let without_key = json!({"action": "add", "name": "Codex", "kind": "codex_api"});
    assert!(super::super::setup::validate(&without_key).is_err());
    for (field, value) in [
        ("baseUrl", "https://api.example.test/v1"),
        ("model", "gpt-4o"),
        ("protocol", "openai"),
    ] {
        let mut body = ok.clone();
        body[field] = json!(value);
        assert_eq!(
            super::super::setup::validate(&body),
            Err("Fixed provider settings"),
            "{field}"
        );
    }
}

/// K12 of F45: GLM is a fixed provider with its own address and model; it takes a key and nothing of the
/// address, as Codex API does, and a key is all it needs.
#[test]
fn glm_takes_a_key_and_no_address_model_or_protocol() {
    let ok = json!({"action": "add", "name": "GLM", "kind": "glm", "key": TEST_KEY});
    assert_eq!(super::super::setup::validate(&ok), Ok(()));
    let without_key = json!({"action": "add", "name": "GLM", "kind": "glm"});
    assert!(super::super::setup::validate(&without_key).is_err());
    for (field, value) in [
        ("baseUrl", "https://api.example.test/v1"),
        ("model", "glm-4"),
        ("protocol", "anthropic"),
    ] {
        let mut body = ok.clone();
        body[field] = json!(value);
        assert_eq!(
            super::super::setup::validate(&body),
            Err("Fixed provider settings"),
            "{field}"
        );
    }
}

/// F54: with no limit on a turn a person is what ends one: the pause, and the exclusion of the agent, break off
/// the request of a model that says nothing, over a key (OpenRouter) and over the owner's own model.
#[tokio::test]
async fn f54_a_pause_breaks_off_the_turn_of_a_silent_model() {
    const MARKER: &str = "HORNHOOF_F54_PAUSE_SUBPROC";
    if in_own_process(MARKER).is_none() {
        return;
    }
    let base = resources().temp("rt").unwrap();
    Roots::under(&base).unwrap();
    let private = base.path().join("private");

    /// Set when the upstream request is dropped.
    struct Gone(Arc<AtomicBool>);
    impl Drop for Gone {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }
    let silent = Arc::new(AtomicBool::new(false));
    let gone = Arc::new(AtomicBool::new(false));
    let asked = Arc::new(tokio::sync::Notify::new());
    let (mute, dropped, heard) = (silent.clone(), gone.clone(), asked.clone());
    let mock: gateway::MockHandler = Arc::new(move |_| {
        let (mute, dropped, heard) = (mute.clone(), dropped.clone(), heard.clone());
        Box::pin(async move {
            if mute.load(Ordering::SeqCst) {
                let _gone = Gone(dropped);
                heard.notify_one();
                std::future::pending::<()>().await;
            }
            Some(gateway::MockRes {
                status: 200,
                content_type: "application/json".into(),
                chunks: vec![
                    json!({"choices":[{"message":{"content": "OK"}}]})
                        .to_string()
                        .into_bytes(),
                ],
            })
        })
    });
    let rt = Arc::new(Runtime::with_test_roots(&base, Some(mock)));
    listed(&[("custom_api", "p013"), ("local_model", "p014")]);

    for (kind, id, url) in [
        ("custom_api", "p013", "https://openrouter.ai/api/v1"),
        ("local_model", "p014", "http://127.0.0.1:11434/v1"),
    ] {
        let target = target_for(&private, kind, id);
        let cfg = json!({ "protocol": "openai", "model": "fixture-model", "baseUrl": url, "key": TEST_KEY });
        rt.call(&target, "setup", "configure", cfg).await.unwrap();
        silent.store(true, Ordering::SeqCst);
        gone.store(false, Ordering::SeqCst);

        let (turns, of) = (rt.clone(), target.clone());
        let turn = tokio::spawn(async move {
            turns
                .call(&of, "mira", "chat", json!({ "prompt": "think long" }))
                .await
        });
        timeout(Duration::from_secs(30), asked.notified())
            .await
            .expect("the model was not asked");
        let caught = rt
            .session_for_test(&target.id, "mira")
            .await
            .expect("a live session");
        pause::set(true);
        let end = timeout(Duration::from_secs(10), turn)
            .await
            .unwrap_or_else(|_| panic!("{kind}: the pause did not break off the turn"))
            .unwrap();
        assert_eq!(end.unwrap_err(), StatusCode::CONFLICT, "{kind}");
        timeout(Duration::from_secs(10), async {
            while !gone.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("{kind}: the request to the model was left running"));
        pause::set(false);

        // The server the pause caught is ended, with whatever it had started, and the next turn is answered.
        assert!(caught.exited(), "{kind}: the server of the cut turn lives");
        silent.store(false, Ordering::SeqCst);
        let next = rt
            .call(&target, "mira", "chat", json!({ "prompt": "again" }))
            .await
            .unwrap_or_else(|code| panic!("{kind}: the turn after the pause failed: {code}"));
        assert_eq!(next["reply"], "OK", "{kind}");
        silent.store(true, Ordering::SeqCst);

        // A fleet machine's model request has no clock either: a pause and an exclusion end it too.
        for by_pause in [true, false] {
            let (turns, of) = (rt.clone(), target.clone());
            let relayed = tokio::spawn(async move {
                let request = json!({"messages":[{"role":"user","content":"think long"}]});
                turns.relay(&of, "mira", &request).await
            });
            timeout(Duration::from_secs(30), asked.notified())
                .await
                .expect("the model was not asked by the relay");
            if by_pause {
                pause::set(true);
            } else {
                rt.forget_agent("mira").await;
            }
            let end = timeout(Duration::from_secs(10), relayed)
                .await
                .unwrap_or_else(|_| panic!("{kind}: the relay went on, by_pause {by_pause}"))
                .unwrap();
            assert!(matches!(end, Err(relay::Refused::Unavailable)), "{kind}");
            pause::set(false);
        }

        gone.store(false, Ordering::SeqCst);
        let (turns, of) = (rt.clone(), target.clone());
        let turn = tokio::spawn(async move {
            turns
                .call(&of, "mira", "chat", json!({ "prompt": "think long" }))
                .await
        });
        timeout(Duration::from_secs(30), asked.notified())
            .await
            .expect("the model was not asked again");
        rt.forget_agent("mira").await;
        let end = timeout(Duration::from_secs(10), turn)
            .await
            .unwrap_or_else(|_| panic!("{kind}: the exclusion did not end the turn"))
            .unwrap();
        assert!(end.is_err(), "{kind}");
        assert!(
            gone.load(Ordering::SeqCst),
            "{kind}: the request was left running"
        );
        silent.store(false, Ordering::SeqCst);
    }
}

#[tokio::test]
async fn f96_whether_a_profile_is_set_up_is_said_while_its_rooms_are_held() {
    let base = resources().temp("held").unwrap();
    Roots::under(&base).unwrap();
    let rt = Runtime::with_test_roots(&base, None);
    let target = target_for(&base.path().join("private"), "local_model", "p096");
    let (store, _work) = rt.open_store().unwrap();
    let entry = rt.profile_entry(store.location(&target, "setup").unwrap().profile());
    // Another turn of the same profile has its rooms just now.
    let _held = entry.rooms.lock().await;
    assert_eq!(rt.connected(&target).await, Ok(false));
}

/// A slow computer starts OpenCode for a terminal as long as it does for a letter.
#[tokio::test(start_paused = true)]
async fn a_terminal_being_opened_waits_for_a_slow_client() {
    let base = resources().temp("slow-open").unwrap();
    Roots::under(&base).unwrap();
    let rt = Runtime::with_test_roots(&base, None);
    let target = target_for(&base.path().join("private"), "local_model", "p097");
    let (store, _work) = rt.open_store().unwrap();
    let entry = rt.profile_entry(store.location(&target, "mira").unwrap().profile());
    let held = entry.rooms.lock().await;
    let mut opening = std::pin::pin!(rt.open_lane(&target, "mira", None));
    let early = tokio::time::timeout(super::super::lane::CLIENT_START, &mut opening).await;
    assert!(early.is_err(), "given up: {early:?}");
    drop(held);
    assert_eq!(opening.await, Err(StatusCode::UNAUTHORIZED));
}

/// A2: every program started for an agent is told where the vault is, an ordinary OpenCode turn too; its
/// token ends with the session.
#[tokio::test]
async fn an_ordinary_opencode_turn_takes_from_the_vault_and_its_token_ends_with_the_session() {
    // Skipped only when `shared/vault` is not in this build; with it, a missing address stays red.
    if option_env!("APP_SLICE").is_some_and(|ids| !ids.split(',').any(|id| id == "shared/vault")) {
        eprintln!("skipped: shared/vault is not in this build, a line is told of no vault");
        return;
    }
    if in_own_process("HORNHOOF_OC_VAULT_SUBPROC").is_none() {
        return;
    }
    let base = resources().temp("oc-vault").unwrap();
    Roots::under(&base).unwrap();
    let private = base.path().join("private");
    let rt = Runtime::with_test_roots(&base, Some(mock_ok("OK")));
    let target = target_for(&private, "local_model", "p0c3");
    listed(&[("local_model", "p0c3")]);
    let cfg = json!({
        "protocol": "openai",
        "model": "vault-model",
        "baseUrl": "http://127.0.0.1:11434/v1",
        "key": TEST_KEY,
    });
    rt.call(&target, "setup", "configure", cfg).await.unwrap();
    rt.call(&target, "mira", "chat", json!({ "prompt": "Первый" }))
        .await
        .unwrap();
    let session = rt
        .session_for_test(&target.id, "mira")
        .await
        .expect("a live session");
    let env: std::collections::HashMap<String, String> =
        session.serve_context().into_iter().collect();
    let url = env.get("HORNHOOF_VAULT").expect("the vault's address");
    let token = env.get("HORNHOOF_VAULT_LINE").expect("the line's token");
    let ask = || reqwest::Client::new().get(url).bearer_auth(token).send();
    assert_eq!(ask().await.unwrap().status(), 200);
    drop(session);
    rt.forget_agent("mira").await;
    assert_eq!(ask().await.unwrap().status(), 401);
}

/// A fleet machine's session has no profile on this computer, so its rooms' gateways check none.
#[tokio::test]
async fn a_fleet_sessions_rooms_check_no_profile_here() {
    let base = resources().temp("fleet-current").unwrap();
    let over = Runtime::over(&base).unwrap();
    assert!(over.current_of("p0123456789abcdef0123").is_none());
}

/// A room's gateway sends nothing for a profile that is not there (F101 empties the folders under its rooms).
#[tokio::test]
async fn a_rooms_request_for_a_gone_profile_does_not_go_up() {
    let sent = Arc::new(AtomicUsize::new(0));
    let counted = sent.clone();
    let mock: gateway::MockHandler = Arc::new(move |_| {
        counted.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { None })
    });
    let mut ep = Endpoint {
        model: String::new(),
        protocol: Protocol::OpenAi,
        base_url: String::new(),
        key: Secret::new(TEST_KEY.into()),
        revision: String::new(),
        served: String::new(),
    };
    endpoint::normalize(Kind::Glm, &mut ep).unwrap();
    let current = Runtime::default().current_of("p0123456789abcdef0123");
    let gw = Gateway::start_checked(Upstream::Mock(mock), ep.clone(), "site", current)
        .await
        .unwrap();
    let model = gw.model_for("mira");
    let res = reqwest::Client::builder()
        .no_proxy()
        .build()
        .unwrap()
        .post(format!("{}/messages", model.url))
        .header("x-api-key", gw.token())
        .body(json!({ "model": ep.model }).to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 403);
    assert_eq!(sent.load(Ordering::SeqCst), 0);
}

/// A long conversation is megabytes: the gateway takes it, the model's context ends it first.
#[tokio::test]
async fn a_gateway_takes_a_request_of_several_megabytes() {
    let mut ep = Endpoint {
        model: String::new(),
        protocol: Protocol::OpenAi,
        base_url: String::new(),
        key: Secret::new(TEST_KEY.into()),
        revision: String::new(),
        served: String::new(),
    };
    endpoint::normalize(Kind::Glm, &mut ep).unwrap();
    let gw = Gateway::start(Upstream::Mock(mock_ok("OK")), ep.clone(), "site")
        .await
        .unwrap();
    let model = gw.model_for("mira");
    let res = reqwest::Client::builder()
        .no_proxy()
        .build()
        .unwrap()
        .post(format!("{}/messages", model.url))
        .header("x-api-key", gw.token())
        .body(json!({ "model": ep.model, "system": "x".repeat(3 << 20) }).to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
}

/// A pause stops what was typed in the terminal too, not only the first such request.
#[tokio::test]
async fn a_pause_refuses_typed_requests_after_one_has_passed() {
    if in_own_process("HORNHOOF_PAUSE_TYPED").is_none() {
        return;
    }
    let mut ep = Endpoint {
        model: String::new(),
        protocol: Protocol::OpenAi,
        base_url: String::new(),
        key: Secret::new(TEST_KEY.into()),
        revision: String::new(),
        served: String::new(),
    };
    endpoint::normalize(Kind::Glm, &mut ep).unwrap();
    let gw = Gateway::start(Upstream::Mock(mock_ok("OK")), ep.clone(), "site")
        .await
        .unwrap();
    let model = gw.model_for("mira");
    let send = || {
        reqwest::Client::builder()
            .no_proxy()
            .build()
            .unwrap()
            .post(format!("{}/messages", model.url))
            .header("x-api-key", gw.token())
            .body(json!({ "model": ep.model }).to_string())
            .send()
    };
    assert_eq!(send().await.unwrap().status(), 200);
    app_core::pause::set(true);
    assert_eq!(send().await.unwrap().status(), 403);
}

type Heard = Arc<StdMutex<Vec<(String, Value)>>>;

/// An Ollama as 0.40 answers: its list tells no sizes, a model is loaded in a window of 4096 unless its own
/// parameters set one. `names`: whether it takes a new name.
fn fake_ollama(names: bool) -> (String, Heard) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let heard = Heard::default();
    let log = heard.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let Some(req) = read_http_req(&mut stream) else {
                continue;
            };
            let body: Value = serde_json::from_slice(&req.body).unwrap_or_default();
            let ours = body["model"]
                .as_str()
                .is_some_and(|m| m.ends_with("hornhoof"));
            let (status, answer) = match req.path.as_str() {
                "/v1/models" => (200, json!({"data": [{"id": "qwen3:4b"}]})),
                "/api/show" => (
                    200,
                    json!({"model_info": {"qwen3.context_length": 262_144},
                        "parameters": if ours { "stop \"x\"\nnum_ctx                        32768" } else { "" }}),
                ),
                "/api/create" if names => (200, json!({"status": "success"})),
                "/api/ps" => (
                    200,
                    json!({"models": [{"name": "qwen3:4b", "context_length": 4096}]}),
                ),
                "/v1/chat/completions" => (200, json!({"choices": []})),
                _ => (403, json!({"error": "no"})),
            };
            log.lock()
                .unwrap()
                .push((format!("{} {}", req.method, req.path), body));
            write_http_json(&mut stream, status, &answer);
        }
    });
    (url, heard)
}

fn ollama_endpoint(url: &str) -> Endpoint {
    Endpoint {
        model: "qwen3:4b".into(),
        protocol: Protocol::OpenAi,
        base_url: url.into(),
        key: filters::Secret::new(String::new()),
        revision: String::new(),
        served: String::new(),
    }
}

fn said(heard: &Heard, what: &str) -> Vec<Value> {
    let all = heard.lock().unwrap();
    all.iter()
        .filter(|(line, _)| line == what)
        .map(|(_, body)| body.clone())
        .collect()
}

#[tokio::test]
async fn f45_an_ollama_model_is_called_by_our_name_with_a_real_window() {
    let (url, heard) = fake_ollama(true);
    let mut ep = ollama_endpoint(&url);
    let client = endpoint::client_for(&ep, true, endpoint::HostMode::Native)
        .await
        .unwrap();
    assert!(!gateway::widen(&client, &mut ep).await);
    // The record keeps the person's own name; ours is for the call to Ollama.
    assert_eq!(
        (ep.model.as_str(), ep.served.as_str()),
        ("qwen3:4b", "qwen3:4b-hornhoof")
    );
    assert_eq!(
        said(&heard, "POST /api/create"),
        [
            json!({"model": "qwen3:4b-hornhoof", "from": "qwen3:4b", "stream": false,
            "parameters": {"num_ctx": 32_768}})
        ]
    );
    let gateway = Gateway::start(Upstream::Http(client.clone()), ep.clone(), "lane-window")
        .await
        .unwrap();
    assert_eq!(gateway.limits().await.context, 32_768);
    // OpenCode is told the person's name and asks by it; Ollama hears ours.
    let seen = gateway.model_for("mira");
    assert_eq!(seen.id, "qwen3:4b");
    assert_eq!(lane_post(&seen.url, &seen.key, &seen.id).await, Some(200));
    assert_eq!(
        said(&heard, "POST /v1/chat/completions")[0]["model"],
        "qwen3:4b-hornhoof"
    );
    // A model that has as large a window of its own is taken as it is.
    let mut own = ollama_endpoint(&url);
    own.model = "qwen3:4b-hornhoof".into();
    assert!(!gateway::widen(&client, &mut own).await);
    assert_eq!(own.served, "");
    assert_eq!(said(&heard, "POST /api/create").len(), 1);
}

#[tokio::test]
async fn f45_an_ollama_that_takes_no_name_keeps_its_window_and_that_window_is_the_limit() {
    let (url, _) = fake_ollama(false);
    let mut ep = ollama_endpoint(&url);
    let client = endpoint::client_for(&ep, true, endpoint::HostMode::Native)
        .await
        .unwrap();
    assert!(gateway::widen(&client, &mut ep).await);
    assert_eq!(ep.model, "qwen3:4b");
    assert_eq!(gateway::loaded(&client, &ep).await, Some(4096));
    let gateway = Gateway::start(Upstream::Http(client), ep, "lane-narrow")
        .await
        .unwrap();
    assert_eq!(gateway.limits().await.context, 4096);
}
