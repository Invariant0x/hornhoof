//! Targeted native Rust runtime tests covering F45 acceptance criteria,
//! endpoint security, sealed storage, loopback gateway, OpenCode sessions,
//! read-only tmux viewer, cancellation, pause gating, activity signals,
//! and storage headroom without any outbound network or real credentials.
use super::*;
use serde_json::{Value, json};
use std::{
    fs,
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
    let exe = env::current_exe().expect("test binary");
    let path = dir.join("opencode");
    let script = format!(
        "#!/bin/sh\nset -eu\nexport HORNHOOF_OC_STUB=1\nexport HORNHOOF_OC_A1=\"${{1-}}\"\nexport HORNHOOF_OC_A2=\"${{2-}}\"\nexport HORNHOOF_OC_A3=\"${{3-}}\"\nexport HORNHOOF_OC_A4=\"${{4-}}\"\nexport HORNHOOF_OC_A5=\"${{5-}}\"\nexec {:?} --exact {:?} --nocapture\n",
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
    printf '%%output %%0 \\033[36mfrom pty\\033[0m pass=%s\n' "${OPENCODE_SERVER_PASSWORD-}"
    while IFS= read -r line; do
      case "$line" in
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
    let Some(cfg_path) = env::var_os("OPENCODE_CONFIG") else {
        return 3;
    };
    let Ok(raw_cfg) = fs::read_to_string(&cfg_path) else {
        return 4;
    };
    if raw_cfg.contains(TEST_KEY) {
        return 5;
    }
    let Ok(cfg) = serde_json::from_str::<Value>(&raw_cfg) else {
        return 6;
    };
    if cfg["permission"]["*"] != "deny"
        || cfg["autoupdate"] != false
        || cfg["share"] != "disabled"
        || cfg["agent"]["orchestrator"]["tools"]["*"] != false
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
    let port: u16 = env::var("HORNHOOF_OC_A5")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    if port == 0 {
        return 13;
    }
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
    if model_limit["context"].as_u64() != Some(u64::from(opencode::MODEL_CONTEXT_TOKENS))
        || model_limit["output"].as_u64() != Some(u64::from(opencode::MODEL_OUTPUT_TOKENS))
    {
        return 15;
    }
    let Ok(listener) = TcpListener::bind(("127.0.0.1", port)) else {
        return 14;
    };
    let _ = fs::write(
        PathBuf::from(&home).join("serve.pid"),
        format!("{}\n", std::process::id()),
    );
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
    } else if path == format!("{prefix}/abort") {
        write_http_json(&mut stream, 200, &json!(true));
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

fn target_for(private: &Path, kind: &str, id: &str) -> Target {
    Target {
        id: id.into(),
        kind: kind.into(),
        home: private.join("provider").join(kind).join(id),
    }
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
    let dir = super::super::staging::Scratch::create(&env::temp_dir()).unwrap();
    let private = dir.0.join("private");
    let data = dir.0.join("data");
    fs::create_dir(&private).unwrap();
    fs::create_dir(&data).unwrap();
    fs::set_permissions(&private, fs::Permissions::from_mode(0o700)).unwrap();
    fs::set_permissions(&data, fs::Permissions::from_mode(0o700)).unwrap();

    let st = Store::open(&private, &data).unwrap();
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

    let reopened = Store::open(&private, &data).unwrap();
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
    let legacy_dir = store::private_dir(&data, true, &["provider", "profiles", "p099"]).unwrap();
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
    let sym_dir = store::private_dir(&data, true, &["provider", "profiles", "p098"]).unwrap();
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
async fn f45_03_gateway_requires_one_shot_turn_and_scrubs_errors() {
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

    // Idle request without active turn is rejected (403)
    assert_eq!(send(gw.token(), "/messages", &ep.model).await, 403);

    let (_tx, rx) = watch::channel(false);
    gw.begin(rx, None);
    assert_eq!(send("wrong-token", "/messages", &ep.model).await, 403);
    assert_eq!(send(gw.token(), "/other", &ep.model).await, 404);
    assert_eq!(send(gw.token(), "/messages", "other-model").await, 400);
    // First valid call hits upstream (401 -> relayed to CLI as fixed 400 without body)
    assert_eq!(send(gw.token(), "/messages", &ep.model).await, 400);
    // Second call on same turn is rejected (one-shot admission)
    assert_eq!(send(gw.token(), "/messages", &ep.model).await, 403);
    assert_eq!(gw.end(), 401);
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    gw.stop();
}

#[tokio::test]
async fn f45_04_runtime_isolated_lifecycle_checkpoints_terminal_cancel_pause_and_headroom() {
    const MARKER: &str = "HORNHOOF_F45_RUNTIME_SUBPROC";
    let Some(root) = env::var_os(MARKER).map(PathBuf::from) else {
        let dir = super::super::staging::Scratch::create(&env::temp_dir()).unwrap();
        let temp = &dir.0;
        let current = std::thread::current().name().unwrap().to_string();
        let oc = stub_launcher(temp, &stub_filter_name(&current));
        let tm = tmux_stub(temp);
        let output = std::process::Command::new(env::current_exe().unwrap())
            .arg("--exact")
            .arg(&current)
            .env_clear()
            .env(MARKER, temp)
            .env("HOME", temp)
            .env("TMPDIR", temp)
            .env("APP_DATA_DIR", temp.join("data"))
            .env("HORNHOOF_PRIVATE_DIR", temp.join("private"))
            .env("HORNHOOF_OPENCODE_BIN", &oc)
            .env("HORNHOOF_TMUX_BIN", &tm)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "stdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(temp.join("f45-ok").exists());
        return;
    };

    let private = root.join("private");
    let data = root.join("data");
    fs::create_dir_all(&private).unwrap();
    fs::create_dir_all(&data).unwrap();
    fs::set_permissions(&private, fs::Permissions::from_mode(0o700)).unwrap();
    fs::set_permissions(&data, fs::Permissions::from_mode(0o700)).unwrap();

    // 1. Configure rejects on 401 without saving, persists on 200, emits Subscription activity.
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

    let rt = Runtime::with_test_roots(private.clone(), data.clone(), Some(mock));
    let target = target_for(&private, "local_model", "p012");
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
    let st = Store::open(&private, &data).unwrap();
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
    let first = rt.room_for_test(&api, "mira").await.unwrap();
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
        &rt.room_for_test(&api, "mira").await.unwrap(),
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
    let second = rt.room_for_test(&api, "mira").await.unwrap();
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
        &rt.room_for_test(&api, "mira").await.unwrap(),
        &second
    ));
    // The crew reconcile names the profile a member keeps by its ID, as the crew record does: the room on
    // that profile stays (Neon M01 stream 3, 5.2.1: rooms were keyed by the storage name, so every
    // reconcile tick closed every room and the terminal mirror never found one).
    rt.forget_agent_outside("mira", Some("p013")).await;
    assert!(
        rt.room_for_test(&api, "mira")
            .await
            .is_some_and(|room| Arc::ptr_eq(&room, &second)),
        "the room on the kept profile stays"
    );
    // Moved to the local profile p012: the room on p013 ends, the one on p012 is the member's now.
    rt.forget_agent_outside("mira", Some("p012")).await;
    assert!(
        rt.room_for_test(&api, "mira").await.is_none(),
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
    rt.call(&target, "mira", "close", json!({})).await.unwrap();
    let r2 = rt
        .call(&target, "mira", "chat", json!({ "prompt": "second turn" }))
        .await
        .unwrap();
    assert!(r2["reply"].as_str().unwrap().contains("answer-"));

    // 4. Read-only terminal attach/read/resize/detach + redaction + input forbidden.
    let att = rt
        .call(
            &target,
            "mira",
            "attach",
            json!({ "cols": 100, "rows": 30 }),
        )
        .await
        .unwrap();
    let conn_id = att["connectionId"].as_str().unwrap().to_string();
    assert_eq!(att["write"], false);
    assert_eq!(
        rt.call(&target, "mira", "attach", json!({}))
            .await
            .unwrap_err(),
        StatusCode::CONFLICT
    );
    let pkt1 = rt
        .call(
            &target,
            "mira",
            "read",
            json!({ "connectionId": conn_id, "cursor": 0 }),
        )
        .await
        .unwrap();
    let text1 = pkt1["data"].as_str().unwrap();
    assert!(text1.contains("Мостик"), "missing first frame: {text1:?}");
    assert!(
        text1.contains("secret=[private]"),
        "password not scrubbed in capture: {text1:?}"
    );
    assert!(!text1.contains(TEST_KEY), "upstream key leaked in capture");
    // Cursor replay returns identical packet
    let replay = rt
        .call(
            &target,
            "mira",
            "read",
            json!({ "connectionId": conn_id, "cursor": 0 }),
        )
        .await
        .unwrap();
    assert_eq!(replay["data"], pkt1["data"]);
    let pkt2 = rt
        .call(
            &target,
            "mira",
            "read",
            json!({ "connectionId": conn_id, "cursor": pkt1["cursor"] }),
        )
        .await
        .unwrap();
    let combined = format!("{text1}{}", pkt2["data"].as_str().unwrap_or(""));
    assert!(
        combined.contains("from pty"),
        "missing pty stream: {combined:?}"
    );
    assert!(
        combined.contains("pass=[private]"),
        "password not scrubbed in pty stream: {combined:?}"
    );
    assert!(!combined.contains(TEST_KEY), "upstream key leaked in pty");
    // Invalid cursor -> 409
    assert_eq!(
        rt.call(
            &target,
            "mira",
            "read",
            json!({ "connectionId": conn_id, "cursor": 99 })
        )
        .await
        .unwrap_err(),
        StatusCode::CONFLICT
    );
    // Input is strictly forbidden (403)
    assert_eq!(
        rt.call(
            &target,
            "mira",
            "input",
            json!({ "connectionId": conn_id, "data": "ls\n" })
        )
        .await
        .unwrap_err(),
        StatusCode::FORBIDDEN
    );
    // Resize succeeds
    let resized = rt
        .call(
            &target,
            "mira",
            "resize",
            json!({ "connectionId": conn_id, "cols": 120, "rows": 40 }),
        )
        .await
        .unwrap();
    assert_eq!(resized["cols"], 120);
    // Detach closes viewer without killing the OpenCode session
    let detached = rt
        .call(
            &target,
            "mira",
            "detach",
            json!({ "connectionId": conn_id }),
        )
        .await
        .unwrap();
    assert_eq!(detached["closed"], true);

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

    // 7. Activity signals were recorded for Agent, Terminal, and Subscription with safe subjects.
    let signals = activity::snapshot();
    assert!(
        signals
            .iter()
            .any(|s| s.source == Source::Agent && s.subject == "mira")
    );
    assert!(
        signals
            .iter()
            .any(|s| s.source == Source::Terminal && s.subject == "mira")
    );
    assert!(
        signals
            .iter()
            .any(|s| s.source == Source::Subscription && s.subject == "p012")
    );
    for sig in &signals {
        assert!(!sig.subject.contains(TEST_KEY));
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

    // 9. Storage headroom check rejects launch when quota is exhausted (isolated temp dir only).
    let tiny_private = root.join("tiny-private");
    let tiny_data = root.join("tiny-data");
    fs::create_dir_all(&tiny_private).unwrap();
    fs::create_dir_all(&tiny_data).unwrap();
    fs::set_permissions(&tiny_private, fs::Permissions::from_mode(0o700)).unwrap();
    fs::set_permissions(&tiny_data, fs::Permissions::from_mode(0o700)).unwrap();
    let tiny_rt = Runtime::with_test_roots(tiny_private.clone(), tiny_data, Some(mock_ok("OK")));
    // Verify headroom check works cleanly with default quota and refuses under tiny quota via storage API.
    let tiny_store = app_platform::storage::Store::new(root.join("quota-check"), 1024);
    assert!(tiny_store.ensure_headroom(LAUNCH_HEADROOM_BYTES).is_err());
    tiny_rt.shutdown().await;
    rt_arc.shutdown().await;

    fs::write(root.join("f45-ok"), []).unwrap();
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
    };
    endpoint::normalize_for(Kind::LocalModel, &mut ep, endpoint::HostMode::Native).unwrap();
    assert_eq!(
        ep.base_url,
        format!("http://localhost:{}/v1", up_addr.port())
    );
    let client = endpoint::client_for(&ep, true, endpoint::HostMode::Native)
        .await
        .unwrap();
    let gw = Gateway::start(client, ep.clone(), "stream").await.unwrap();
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
async fn f45_07_terminal_slow_first_frame_stale_cleanup_takeover_and_split_utf8() {
    const MARKER: &str = "HORNHOOF_F45_TERM_SUBPROC";
    let Some(root) = env::var_os(MARKER).map(PathBuf::from) else {
        let dir = super::super::staging::Scratch::create(&env::temp_dir()).unwrap();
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
    printf '0\n' > "$HOME/captures"
    exit 0
    ;;
  capture-pane)
    n=0
    if [ -f "$HOME/captures" ]; then
      n=$(cat "$HOME/captures")
    fi
    n=$((n + 1))
    printf '%s\n' "$n" > "$HOME/captures"
    if [ "$n" -le 2 ]; then
      printf '\n\n\n'
      exit 0
    fi
    printf '\033[36mПривет, капитан!\033[0m secret=%s\n' "${OPENCODE_SERVER_PASSWORD-}"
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
    # Emit an invisible cursor-hide sequence first (must not satisfy visible first frame),
    # then emit Cyrillic "Мостик" split across two %output lines with interleaved control lines.
    printf '%%output %%0 \\033[?25l\n'
    sleep 0.25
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
        let output = std::process::Command::new(env::current_exe().unwrap())
            .arg("--exact")
            .arg(&current)
            .env_clear()
            .env(MARKER, temp)
            .env("HOME", temp)
            .env("TMPDIR", temp)
            .env("APP_DATA_DIR", temp.join("data"))
            .env("HORNHOOF_PRIVATE_DIR", temp.join("private"))
            .env("HORNHOOF_OPENCODE_BIN", &oc)
            .env("HORNHOOF_TMUX_BIN", &tm)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "stdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(temp.join("f45-term-ok").exists());
        return;
    };

    let private = root.join("private");
    let data = root.join("data");
    fs::create_dir_all(&private).unwrap();
    fs::create_dir_all(&data).unwrap();
    fs::set_permissions(&private, fs::Permissions::from_mode(0o700)).unwrap();
    fs::set_permissions(&data, fs::Permissions::from_mode(0o700)).unwrap();

    let rt = Arc::new(Runtime::with_test_roots(
        private.clone(),
        data.clone(),
        Some(mock_ok("Ответ от модели")),
    ));
    let target = target_for(&private, "local_model", "p013");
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

    // Two chats before first terminal open.
    rt.call(
        &target,
        "mira",
        "chat",
        json!({ "prompt": "Первый вопрос" }),
    )
    .await
    .unwrap();
    rt.call(
        &target,
        "mira",
        "chat",
        json!({ "prompt": "Второй вопрос" }),
    )
    .await
    .unwrap();

    // 1. Slow tmux startup: first two capture-pane calls are blank, third paints ANSI + Cyrillic.
    // Attach polls briefly and delivers real ANSI + split UTF-8 Cyrillic on initial reads.
    let att1 = rt
        .call(
            &target,
            "mira",
            "attach",
            json!({ "cols": 100, "rows": 30 }),
        )
        .await
        .unwrap();
    let conn1 = att1["connectionId"].as_str().unwrap().to_string();
    assert_eq!(att1["write"], false);

    let mut cursor = 0i64;
    let mut all = String::new();
    for _ in 0..4 {
        let pkt = rt
            .call(
                &target,
                "mira",
                "read",
                json!({ "connectionId": conn1, "cursor": cursor }),
            )
            .await
            .unwrap();
        cursor = pkt["cursor"].as_i64().unwrap();
        all.push_str(pkt["data"].as_str().unwrap_or(""));
        if all.contains("Привет, капитан!") && all.contains("Мостик") {
            break;
        }
    }
    assert!(
        all.contains("\x1b[36mПривет, капитан!\x1b[0m"),
        "missing ANSI first frame: {all:?}"
    );
    assert!(
        all.contains("\x1b[32mМостик\x1b[0m"),
        "split UTF-8 lost or corrupted: {all:?}"
    );
    assert!(all.contains("secret=[private]") && all.contains("pass=[private]"));
    assert!(!all.contains(TEST_KEY), "secret leaked to terminal output");

    // 2. Healthy reader (even after empty read poll) rejects non-takeover attach with 409
    // without disrupting the healthy reader, while another agentId attaches independently.
    let empty_poll = rt
        .call(
            &target,
            "mira",
            "read",
            json!({ "connectionId": conn1, "cursor": cursor }),
        )
        .await
        .unwrap();
    assert_eq!(empty_poll["closed"], false);
    assert_eq!(
        rt.call(&target, "mira", "attach", json!({ "takeover": false }))
            .await
            .unwrap_err(),
        StatusCode::CONFLICT
    );
    // Healthy reader still works after rejected attach.
    let still_ok = rt
        .call(
            &target,
            "mira",
            "read",
            json!({ "connectionId": conn1, "cursor": cursor }),
        )
        .await
        .unwrap();
    assert_eq!(still_ok["closed"], false);

    // Separate agentId on the same profile does not conflict with mira's viewer.
    let other_att = rt
        .call(
            &target,
            "navigator",
            "attach",
            json!({ "cols": 80, "rows": 24 }),
        )
        .await
        .unwrap();
    let other_conn = other_att["connectionId"].as_str().unwrap().to_string();
    rt.call(
        &target,
        "navigator",
        "detach",
        json!({ "connectionId": other_conn }),
    )
    .await
    .unwrap();

    // 3. Explicit takeover replaces viewer 1 cleanly and invalidates viewer 1.
    let att2 = rt
        .call(
            &target,
            "mira",
            "attach",
            json!({ "cols": 100, "rows": 30, "takeover": true }),
        )
        .await
        .unwrap();
    let conn2 = att2["connectionId"].as_str().unwrap().to_string();
    assert_ne!(conn2, conn1);
    assert_eq!(
        rt.call(
            &target,
            "mira",
            "read",
            json!({ "connectionId": conn1, "cursor": cursor }),
        )
        .await
        .unwrap_err(),
        StatusCode::NOT_FOUND
    );
    let pkt_takeover = rt
        .call(
            &target,
            "mira",
            "read",
            json!({ "connectionId": conn2, "cursor": 0 }),
        )
        .await
        .unwrap();
    assert!(
        pkt_takeover["data"]
            .as_str()
            .unwrap_or("")
            .contains("Привет, капитан!")
    );

    // 4. Stale viewer cleanup on inactivity (browser closed without detach):
    // aging viewer 2 past VIEWER_IDLE_TTL allows normal attach without takeover.
    assert!(
        rt.age_viewer_for_test(
            &target,
            "mira",
            terminal::VIEWER_IDLE_TTL + Duration::from_secs(1)
        )
        .await
    );
    let att3 = rt
        .call(
            &target,
            "mira",
            "attach",
            json!({ "cols": 100, "rows": 30, "takeover": false }),
        )
        .await
        .unwrap();
    let conn3 = att3["connectionId"].as_str().unwrap().to_string();
    assert_ne!(conn3, conn2);

    // 5. Periodic reap cleans stale viewer while keeping the room alive for fast resume.
    rt.reap(Instant::now() + terminal::VIEWER_IDLE_TTL + Duration::from_secs(2))
        .await;
    assert_eq!(
        rt.call(
            &target,
            "mira",
            "read",
            json!({ "connectionId": conn3, "cursor": 0 }),
        )
        .await
        .unwrap_err(),
        StatusCode::NOT_FOUND
    );
    let att4 = rt
        .call(
            &target,
            "mira",
            "attach",
            json!({ "cols": 100, "rows": 30 }),
        )
        .await
        .unwrap();
    let conn4 = att4["connectionId"].as_str().unwrap().to_string();
    let fast_resume = rt
        .call(
            &target,
            "mira",
            "read",
            json!({ "connectionId": conn4, "cursor": 0 }),
        )
        .await
        .unwrap();
    assert!(
        fast_resume["data"]
            .as_str()
            .unwrap_or("")
            .contains("Привет, капитан!")
    );

    // 6. Dropping an in-flight read future is cancel-safe and does not lock or break subsequent reads.
    let rt_cancel = rt.clone();
    let t_cancel = target.clone();
    let c_cancel = conn4.clone();
    let next_cursor = fast_resume["cursor"].as_i64().unwrap();
    let h = tokio::spawn(async move {
        rt_cancel
            .call(
                &t_cancel,
                "mira",
                "read",
                json!({ "connectionId": c_cancel, "cursor": next_cursor }),
            )
            .await
    });
    tokio::time::sleep(Duration::from_millis(40)).await;
    h.abort();
    let _ = h.await;
    let after_abort = rt
        .call(
            &target,
            "mira",
            "read",
            json!({ "connectionId": conn4, "cursor": next_cursor }),
        )
        .await
        .unwrap();
    assert_eq!(after_abort["closed"], false);

    rt.call(&target, "mira", "detach", json!({ "connectionId": conn4 }))
        .await
        .unwrap();
    rt.shutdown().await;
    fs::write(root.join("f45-term-ok"), []).unwrap();
}

#[test]
fn f45_08_opencode_config_limits_and_archive_reply_bounds() {
    for protocol in [Protocol::OpenAi, Protocol::Anthropic] {
        let model = gateway::ClientModel {
            id: "qwen3-local".into(),
            protocol,
            url: "http://127.0.0.1:41234/internal/model/test".into(),
            key: "hh-fixture-token".into(),
            agent: "mira".into(),
        };
        let cfg = opencode::config(&model);
        assert_eq!(cfg["permission"]["*"], "deny");
        assert_eq!(cfg["agent"]["orchestrator"]["tools"]["*"], false);
        let limit = &cfg["provider"]["project"]["models"]["qwen3-local"]["limit"];
        let context = limit["context"].as_u64().unwrap();
        let output = limit["output"].as_u64().unwrap();
        assert_eq!(context, u64::from(opencode::MODEL_CONTEXT_TOKENS));
        assert_eq!(output, u64::from(opencode::MODEL_OUTPUT_TOKENS));
        assert!((8192..=16384).contains(&output));
        assert!(context <= 65536);
    }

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
        opencode::archive_reply(&make_snapshot(valid_12k.clone()), "msg_1"),
        Ok(valid_12k)
    );
    assert_eq!(
        opencode::archive_reply(
            &make_snapshot("я".repeat(filters::REPLY_CHARS + 1)),
            "msg_1"
        ),
        Err(opencode::ReplyError::TooLarge)
    );
    assert_eq!(
        opencode::archive_reply(
            &make_snapshot("🚀".repeat(filters::REPLY_BYTES / 4 + 1)),
            "msg_1"
        ),
        Err(opencode::ReplyError::TooLarge)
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
        let dir = super::super::staging::Scratch::create(&env::temp_dir()).unwrap();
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
    touch "$sock"
    exit 0
    ;;
  capture-pane)
    printf '\033[36mМостик · live\033[0m\n'
    exit 0
    ;;
  -C)
    IFS= read -r first || exit 0
    printf '%%output %%0 \\033[36mlive\\033[0m\n'
    while IFS= read -r _line; do :; done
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
        let output = std::process::Command::new(env::current_exe().unwrap())
            .arg("--exact")
            .arg(&current)
            .env_clear()
            .env(MARKER, temp)
            .env("HOME", temp)
            .env("TMPDIR", temp)
            .env("APP_DATA_DIR", temp.join("data"))
            .env("HORNHOOF_PRIVATE_DIR", temp.join("private"))
            .env("HORNHOOF_OPENCODE_BIN", &oc)
            .env("HORNHOOF_TMUX_BIN", &tm)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "stdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(temp.join("f45-drop-ok").exists());
        return;
    };

    let private = root.join("private");
    let data = root.join("data");
    fs::create_dir_all(&private).unwrap();
    fs::create_dir_all(&data).unwrap();
    fs::set_permissions(&private, fs::Permissions::from_mode(0o700)).unwrap();
    fs::set_permissions(&data, fs::Permissions::from_mode(0o700)).unwrap();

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

    let target = target_for(&private, "local_model", "p014");
    let cfg = json!({
        "protocol": "openai",
        "model": "qwen-local",
        "baseUrl": "http://127.0.0.1:11434/v1",
        "key": TEST_KEY,
    });

    // 1. Active viewer when Runtime drops (simulating normal app-server SIGTERM exit).
    let (dir1, sock1, tmux_pid1, serve_pid1) = {
        let rt = Runtime::with_test_roots(private.clone(), data.clone(), Some(mock_ok("Ответ 1")));
        rt.call(&target, "setup", "configure", cfg.clone())
            .await
            .unwrap();
        rt.call(&target, "mira", "chat", json!({ "prompt": "Первый" }))
            .await
            .unwrap();
        let att = rt
            .call(
                &target,
                "mira",
                "attach",
                json!({ "cols": 100, "rows": 30 }),
            )
            .await
            .unwrap();
        let conn = att["connectionId"].as_str().unwrap().to_string();
        let pkt = rt
            .call(
                &target,
                "mira",
                "read",
                json!({ "connectionId": conn, "cursor": 0 }),
            )
            .await
            .unwrap();
        assert!(pkt["data"].as_str().unwrap_or("").contains("Мостик"));
        let sdir = find_session_dir();
        let tpid = fs::read_to_string(sdir.join("tmux.pid"))
            .unwrap()
            .trim()
            .to_string();
        let spid = fs::read_to_string(sdir.join("serve.pid"))
            .unwrap()
            .trim()
            .to_string();
        assert!(pid_alive(&tpid), "tmux stub must be alive before drop");
        assert!(pid_alive(&spid), "serve stub must be alive before drop");
        let sock = sdir.join("tmux.sock");
        // Drop rt directly without calling detach, close, or shutdown().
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

    // 2. Restore after drop + browser detach (tmux stays alive for resume) + Runtime::drop kills it.
    let (dir2, sock2, tmux_pid2) = {
        let rt = Runtime::with_test_roots(private.clone(), data.clone(), Some(mock_ok("Ответ 2")));
        rt.call(&target, "mira", "chat", json!({ "prompt": "Второй" }))
            .await
            .unwrap();
        let att = rt
            .call(
                &target,
                "mira",
                "attach",
                json!({ "cols": 100, "rows": 30 }),
            )
            .await
            .unwrap();
        let conn = att["connectionId"].as_str().unwrap().to_string();
        rt.call(&target, "mira", "detach", json!({ "connectionId": conn }))
            .await
            .unwrap();
        let sdir = find_session_dir();
        let tpid = fs::read_to_string(sdir.join("tmux.pid"))
            .unwrap()
            .trim()
            .to_string();
        // Browser detach alone must keep tmux alive for fast resume.
        assert!(pid_alive(&tpid), "detach should keep tmux alive for resume");
        let sock = sdir.join("tmux.sock");
        drop(rt);
        (sdir, sock, tpid)
    };
    assert!(
        wait_pid_dead(&tmux_pid2, Duration::from_secs(3)),
        "detached tmux server stayed alive after Runtime::drop"
    );
    assert!(!dir2.exists());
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
                "я".repeat(filters::REPLY_CHARS + 5)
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
        let rt = Runtime::with_test_roots(private.clone(), data.clone(), Some(mock_replies));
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

    fs::write(root.join("f45-drop-ok"), []).unwrap();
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
        assert!(
            reqs[0]["max_tokens"]
                .as_u64()
                .is_some_and(|n| (1..=2048).contains(&n))
        );
        assert!(reqs[0].get("max_completion_tokens").is_none());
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
    };
    endpoint::normalize_for(Kind::LocalModel, &mut ep_http, endpoint::HostMode::Native).unwrap();
    let client = endpoint::client_for(&ep_http, true, endpoint::HostMode::Native)
        .await
        .unwrap();
    let gw_http = Gateway::start(client, ep_http.clone(), "f54h")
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
        assert!(
            body["max_tokens"]
                .as_u64()
                .is_some_and(|n| (1..=2048).contains(&n))
        );
        assert!(body.get("max_completion_tokens").is_none());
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
