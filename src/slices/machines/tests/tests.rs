use super::*;
use app_core::access::Principal;
use app_platform::ports::Port;
use axum::{
    body::{Body, to_bytes},
    extract::Request,
    http::Method,
};
use protocol::{Packet, REQUEST, nonce, now};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    sync::{Arc, Mutex},
};
use tower::ServiceExt;

const ORIGIN: &str = "https://studio.example";
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!("machine-fixture-{}", nonce().unwrap())))
    }
    fn source(&self) -> Shared {
        Directory::open(
            &self.0,
            Arc::new(|_, _, _| Box::pin(async { panic!("unexpected network call") })),
        )
        .unwrap()
    }
    fn controller(&self, source: &Shared, port: &Port) -> Shared {
        let source = source.clone();
        let port = port.clone();
        Directory::open(
            &self.0,
            Arc::new(move |origin, wire, _| {
                let source = source.clone();
                let port = port.clone();
                Box::pin(async move { source.receive(&port, &origin, ORIGIN, wire).await })
            }),
        )
        .unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
#[derive(Default)]
struct Calls {
    selected: String,
    added: Vec<Value>,
    removed: BTreeSet<String>,
    next_id: usize,
    selects: usize,
    messages: std::collections::BTreeMap<String, Value>,
    sessions: usize,
    chat: usize,
    rates: usize,
    canceled: bool,
}
fn providers() -> (Port, Arc<Mutex<Calls>>) {
    let state = Arc::new(Mutex::new(Calls {
        selected: "p02".into(),
        next_id: 3,
        ..Calls::default()
    }));
    let watch = state.clone();
    let provider = Router::new().fallback(move |request: Request| {
        let state = state.clone();
        async move {
            let (parts, data) = request.into_parts();
            assert!(parts.extensions.get::<app_core::access::Delegated>().is_some());
            let payload = to_bytes(data, 65536).await.unwrap();
            let input: Value = serde_json::from_slice(&payload).unwrap_or(Value::Null);
            let mut current = state.lock().unwrap();
            let alias=input["agentId"].as_str().unwrap_or_default().to_owned();
            let path = parts.uri.path().strip_prefix("/api/workspace/providers/").unwrap();
            let response = match path {
                "profiles" => {
                    let mut profiles = vec![
                        json!({"id":"main","name":"Primary","kind":"plan","extra":"never-export"}),
                        json!({"id":"p02","name":"private","kind":"claude"}),
                    ];
                    profiles.extend(current.added.iter().cloned());
                    profiles.retain(|p| {
                        p["id"]
                            .as_str()
                            .is_some_and(|id| !current.removed.contains(id))
                    });
                    let mut active = current.selected.clone();
                    if parts.method == Method::POST {
                        match input["action"].as_str().unwrap() {
                            "select" => {
                                current.selects += 1;
                                let id = input["id"].as_str().unwrap();
                                if !profiles.iter().any(|p| p["id"] == id) {
                                    return (
                                        StatusCode::NOT_FOUND,
                                        Json(json!({"error":"missing"})),
                                    )
                                        .into_response();
                                }
                                active = id.into();
                            }
                            "add" => {
                                let id = format!("p{:02x}", current.next_id);
                                current.next_id += 1;
                                let entry = json!({"id":id,"kind":input["kind"],"name":"New","key":"never-export"});
                                current.added.push(entry.clone());
                                profiles.push(entry);
                                active = id;
                            }
                            _ => panic!("forbidden profile mutation"),
                        }
                    }
                    json!({"active":active,"profiles":profiles})
                }
                "chat" => {
                    current.chat += 1;
                    let visible=input.get("displayMessage").unwrap_or(&input["message"]);
                    current.messages.insert(alias,json!([{"role":"user","text":visible,"at":123,"internal":"never-export"}]));
                    json!({"reply":"test reply","extra":"never-export"})
                }
                "session"=>{
                    current.sessions+=1;
                    let entries=current.messages.get(&alias).cloned().unwrap_or(json!([]));
                    let mut response=json!({"agentId":alias,"profileId":input["expectedProfile"],"kind":"plan",
                        "entries":entries,"busy":false,"write":true,"secret":"never-export"});
                    if input["action"]!="history"{
                        response["cursor"]=json!(1);
                        response["connectionId"]=json!("view1");
                        response["data"]=json!("output");
                    }
                    response
                }
                "rates" => {
                    // The port of the full application turns this field into a header (see `providers/logic/facts.rs`).
                    assert_eq!(input["expectedProfile"], "main");
                    current.rates += 1;
                    json!({"windows":[{"minutes":300,"percent":20,"reset":1000,"extra":"never-export"}],"groups":[{"name":"Pro","windows":[{"minutes":60,"percent":5,"reset":9,"extra":"never-export"}],"extra":"never-export"},{"windows":[]}]})
                }
                "models" => {
                    // The port of the full application turns this field into a header (see `providers/logic/facts.rs`).
                    assert_eq!(input["expectedProfile"], "main");
                    json!({"models":[{"id":"m1","name":"Model","efforts":["low","high"],"default":true,"secret":"never-export"},{"id":7}],"extra":"never-export"})
                }
                "login" | "login/check" => json!({
                    "status":"waiting","code":"EXAMPLE",
                    "url":"https://auth.openai.com/codex/device","extra":"never-export"
                }),
                "login/code" => json!({"status":"submitted"}),
                "cancel" => {
                    current.canceled = true;
                    json!({"status":"offline"})
                }
                _ => panic!("unexpected route"),
            };
            Json(response).into_response()
        }
    });
    (Port::unchecked(provider), watch)
}
fn share(source: &Directory, id: &str, allow_new: bool) -> String {
    source
        .issue(
            ORIGIN.into(),
            ORIGIN.into(),
            "Source".into(),
            BTreeSet::from([id.into()]),
            allow_new,
            false,
        )
        .unwrap()["link"]
        .as_str()
        .unwrap()
        .to_owned()
}
async fn rpc(dir: &Shared, id: &str, path: &str, body: Option<Value>) -> (u16, Value) {
    let res = dir
        .call(
            id,
            Command::Call {
                path: path.into(),
                body,
            },
        )
        .await
        .unwrap();
    (res.status, res.data)
}

#[tokio::test]
async fn one_use_proof_and_replay_protection_survive_restart() {
    let source_root = Fixture::new();
    let client_root = Fixture::new();
    let source = source_root.source();
    let (port, _) = providers();
    let client = client_root.controller(&source, &port);
    let link = share(&source, "main", false);
    assert!(
        client
            .pair(&link.replace("studio", "other"), "Control".into())
            .await
            .is_err()
    );
    let id = client.pair(&link, "Control".into()).await.unwrap();
    assert_eq!(id, source.identity.id);
    assert_eq!(id.len(), 64);
    let other = Fixture::new();
    assert!(
        other
            .controller(&source, &port)
            .pair(&link, "Second".into())
            .await
            .is_err()
    );
    let remote = client.remote(&id).unwrap();
    let signed = |stamp| {
        client
            .identity
            .sign(
                REQUEST,
                &Packet {
                    to: id.clone(),
                    origin: ORIGIN.into(),
                    grant: remote.grant.clone(),
                    nonce: nonce().unwrap(),
                    issued: stamp,
                    command: Command::Ping,
                },
            )
            .unwrap()
    };
    let wire = signed(now());
    let mut tampered = wire.clone();
    tampered.signature.push('a');
    assert!(
        source
            .receive(&port, ORIGIN, ORIGIN, tampered)
            .await
            .is_err()
    );
    assert!(
        source
            .receive(&port, ORIGIN, ORIGIN, signed(now() - 91))
            .await
            .is_err()
    );
    source
        .receive(&port, ORIGIN, ORIGIN, wire.clone())
        .await
        .unwrap();
    let restored = source_root.source();
    assert_eq!(restored.identity.id, id);
    assert!(restored.receive(&port, ORIGIN, ORIGIN, wire).await.is_err());
    let client2 = client_root.controller(&restored, &port);
    assert_eq!(client2.identity.id, client.identity.id);
    assert!(client2.call(&id, Command::Ping).await.is_ok());
    let secret = protocol::Invitation::parse(&link).unwrap().1.token;
    let stored = fs::read_to_string(source_root.0.join("machines/links.json")).unwrap();
    assert!(!stored.contains(&secret));
    assert_eq!(
        fs::metadata(source_root.0.join("machines/identity.pk8"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
}

#[tokio::test]
async fn three_installations_never_share_unauthorized_profiles_or_login_attempts() {
    let root = Fixture::new();
    let source = root.source();
    let (port, watch) = providers();
    let left_root = Fixture::new();
    let right_root = Fixture::new();
    let left = left_root.controller(&source, &port);
    let right = right_root.controller(&source, &port);
    let id = left
        .pair(&share(&source, "main", true), "First".into())
        .await
        .unwrap();
    right
        .pair(&share(&source, "main", false), "Second".into())
        .await
        .unwrap();
    let (_, list) = rpc(&left, &id, "profiles", None).await;
    assert_eq!(list["active"], "");
    assert_eq!(list["profiles"].as_array().unwrap().len(), 1);
    assert_eq!(list["allowNew"], true);
    assert_eq!(list["allowLocalModels"], false);
    assert!(!list.to_string().contains("private") && !list.to_string().contains("never-export"));
    let (_, restricted) = rpc(&right, &id, "profiles", None).await;
    assert_eq!(restricted["active"], "");
    assert_eq!(restricted["profiles"].as_array().unwrap().len(), 1);
    assert_eq!(restricted["allowNew"], false);
    assert_eq!(restricted["allowLocalModels"], false);
    assert!(
        !restricted.to_string().contains("private")
            && !restricted.to_string().contains("never-export")
    );
    for body in [
        json!({"action":"delete","id":"main"}),
        json!({"action":"select","id":"p02"}),
        json!({"action":"rename","id":"main"}),
        json!({"action":"select","id":"main","key":"fixture"}),
    ] {
        assert_eq!(rpc(&left, &id, "profiles", Some(body)).await.0, 403);
    }
    for path in ["rates", "chat", "login", "login/check", "cancel"] {
        assert_eq!(
            rpc(
                &left,
                &id,
                path,
                Some(json!({"expectedProfile":"p02","attempt":"1234567890abcdef"}))
            )
            .await
            .0,
            403
        );
    }
    assert_eq!(watch.lock().unwrap().chat, 0);
    assert_eq!(watch.lock().unwrap().rates, 0);
    let (_, rates) = rpc(&left, &id, "rates", Some(json!({"expectedProfile":"main"}))).await;
    assert_eq!(rates["windows"][0]["minutes"], 300);
    assert!(!rates.to_string().contains("never-export"));
    assert_eq!(
        rates["groups"],
        json!([{"name":"Pro","windows":[{"minutes":60,"percent":5,"reset":9}]}])
    );
    let (_, models) = rpc(
        &left,
        &id,
        "models",
        Some(json!({"expectedProfile":"main"})),
    )
    .await;
    assert_eq!(
        models,
        json!({"models":[{"id":"m1","name":"Model","efforts":["low","high"],"default":true}]})
    );
    assert_eq!(
        rpc(&left, &id, "models", Some(json!({"expectedProfile":"p02"})))
            .await
            .0,
        403
    );
    let select = json!({"action":"select","id":"main"});
    let (_, selected) = rpc(&left, &id, "profiles", Some(select.clone())).await;
    assert_eq!(selected["active"], "main");
    assert_eq!(selected["allowNew"], true);
    assert_eq!(selected["allowLocalModels"], false);
    let (_, restricted_select) = rpc(&right, &id, "profiles", Some(select)).await;
    assert_eq!(restricted_select["active"], "main");
    assert_eq!(restricted_select["allowNew"], false);
    assert_eq!(restricted_select["allowLocalModels"], false);
    let ticket = json!({"expectedProfile":"main","attempt":"0123456789abcdef"});
    let (_, page) = rpc(&left, &id, "login", Some(ticket.clone())).await;
    assert_eq!(page["code"], "EXAMPLE");
    assert!(page.get("extra").is_none());
    for path in ["login", "login/check", "login/code", "cancel"] {
        assert_eq!(rpc(&right, &id, path, Some(ticket.clone())).await.0, 403);
    }
    assert!(!watch.lock().unwrap().canceled);
    assert_eq!(rpc(&left, &id, "cancel", Some(ticket)).await.0, 200);
    assert!(watch.lock().unwrap().canceled);
    let add = json!({"action":"add","name":"New","kind":"claude"});
    assert_eq!(rpc(&right, &id, "profiles", Some(add.clone())).await.0, 403);
    let (_, added) = rpc(&left, &id, "profiles", Some(add)).await;
    assert_eq!(added["active"], "p03");
    assert_eq!(added["allowNew"], true);
    assert_eq!(added["allowLocalModels"], false);
    let task = json!({"message":"test","expectedProfile":"p03"});
    assert_eq!(rpc(&right, &id, "chat", Some(task.clone())).await.0, 403);
    assert_eq!(
        rpc(&left, &id, "chat", Some(task)).await.1,
        json!({"reply":"test reply"})
    );
    assert_eq!(watch.lock().unwrap().chat, 1);
    source
        .update(|book| {
            book.peers.remove(&left.identity.id);
            Ok(())
        })
        .unwrap();
    assert!(left.call(&id, Command::Ping).await.is_err());
    assert!(!online(left.remote(&id).unwrap().seen));
    assert!(right.call(&id, Command::Ping).await.is_ok());
    let stored = fs::read_to_string(root.0.join("machines/links.json")).unwrap();
    assert!(
        !stored.contains("EXAMPLE") && !stored.contains("attempt") && !stored.contains("message")
    );
}

fn access(owner: bool, external: bool) -> Access {
    Access {
        external,
        user: (!external).then(|| Principal {
            id: "captain".into(),
            name: "Test".into(),
            email: "".into(),
            owner,
        }),
        begin: Arc::new(|_| None),
        end: Arc::new(String::new),
    }
}
async fn send(
    router: &Router,
    access: Access,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let req = if let Some(payload) = body {
        Request::post(path)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(payload.to_string()))
    } else {
        Request::get(path).body(Body::empty())
    }
    .unwrap();
    let response = router
        .clone()
        .layer(Extension(access))
        .oneshot(req)
        .await
        .unwrap();
    let status = response.status();
    let raw = to_bytes(response.into_body(), 512 * 1024).await.unwrap();
    (status, serde_json::from_slice(&raw).unwrap_or(Value::Null))
}

#[tokio::test]
async fn only_local_owner_grants_or_revokes_and_canceled_links_cannot_pair() {
    let root = Fixture::new();
    let source = root.source();
    let (port, _) = providers();
    let app = routes(Some(source.clone()))
        .layer(Extension(port.clone()))
        .layer(Extension(Publication::new(443, Some(ORIGIN.into()))));
    let owner = || access(true, false);
    for visitor in [access(false, false), access(false, true)] {
        assert_eq!(send(&app, visitor, "/", None).await.0, 403);
    }
    let mut issue = json!({"name":"Studio","consent":false,"profiles":["main"],"allowNew":false});
    assert_eq!(
        send(&app, owner(), "/issue", Some(issue.clone())).await.0,
        403
    );
    issue["consent"] = json!(true);
    let grant = send(&app, owner(), "/issue", Some(issue)).await.1;
    assert!(grant["link"].is_string());
    let visible = send(&app, owner(), "/", None).await.1;
    assert!(visible.get("link").is_none());
    let local_catalog = policy::profiles(&policy::catalog(&port).await.unwrap(), None);
    assert!(local_catalog.get("allowNew").is_none());
    assert!(local_catalog.get("allowLocalModels").is_none());
    assert_eq!(send(&app, owner(), "/cancel", Some(json!({}))).await.0, 204);
    let client_root = Fixture::new();
    let client = client_root.controller(&source, &port);
    assert!(
        client
            .pair(grant["link"].as_str().unwrap(), "Desk".into())
            .await
            .is_err()
    );
    let id = client
        .pair(&share(&source, "main", false), "Desk".into())
        .await
        .unwrap();
    let grant = client.remote(&id).unwrap().grant;
    let peer = client.identity.id.clone();
    assert_eq!(
        send(
            &app,
            owner(),
            "/revoke",
            Some(json!({"side":"peer","id":peer}))
        )
        .await
        .0,
        204
    );
    assert!(source.approved(&peer, &grant).is_err());
    assert!(client.call(&id, Command::Ping).await.is_err());
    assert_eq!(
        send(&app, owner(), "/wrong/providers/profiles", None)
            .await
            .0,
        400
    );
}

#[tokio::test]
async fn inbound_has_a_dedicated_external_channel_and_exact_audience() {
    let root = Fixture::new();
    let client_root = Fixture::new();
    let source = root.source();
    let (port, _) = providers();
    let controller = client_root.controller(&source, &port);
    let (_, invite) = protocol::Invitation::parse(&share(&source, "main", false)).unwrap();
    let packet = Packet {
        to: source.identity.id.clone(),
        origin: ORIGIN.into(),
        grant: String::new(),
        nonce: nonce().unwrap(),
        issued: now(),
        command: Command::Pair {
            token: invite.token,
            name: "Desk".into(),
        },
    };
    let wire = controller.identity.sign(REQUEST, &packet).unwrap();
    assert!(
        source
            .receive(&port, ORIGIN, "old-lease", wire.clone())
            .await
            .is_err()
    );
    let app = routes(Some(source.clone()))
        .layer(Extension(port))
        .layer(Extension(Publication::new(443, Some(ORIGIN.into()))));
    let accepted = |external, host: &str, marker: &str, extra: Option<axum::http::HeaderName>| {
        let mut req = Request::post("/inbound")
            .header(header::HOST, host)
            .header(header::CONTENT_TYPE, "application/json")
            .header("x-hornhoof", marker);
        if let Some(key) = extra {
            req = req.header(key, "unexpected");
        }
        let app = app.clone().layer(Extension(access(false, external)));
        let req = req
            .body(Body::from(serde_json::to_vec(&wire).unwrap()))
            .unwrap();
        async move { app.oneshot(req).await.unwrap().status() }
    };
    let host = "studio.example";
    let marker = "machine/1";
    assert_eq!(accepted(false, host, marker, None).await, 403);
    assert_eq!(accepted(true, "other.example", marker, None).await, 403);
    assert_eq!(accepted(true, host, "bridge", None).await, 403);
    assert_eq!(
        accepted(true, host, marker, Some(header::COOKIE)).await,
        403
    );
    assert_eq!(
        accepted(true, host, marker, Some(header::ORIGIN)).await,
        403
    );
    assert_eq!(accepted(true, host, marker, None).await, 200);
    assert_eq!(accepted(true, host, marker, None).await, 403);
}

#[tokio::test]
async fn a_different_signer_or_an_old_signed_reply_cannot_complete_pairing() {
    let source_root = Fixture::new();
    let unrelated_root = Fixture::new();
    let source = source_root.source();
    let other = unrelated_root.source();
    let link = share(&source, "main", false);
    for signer in [other.clone(), source.clone()] {
        let root = Fixture::new();
        let stale = signer.identity.id == source.identity.id;
        let client = Directory::open(
            &root.0,
            Arc::new(move |_, wire, _| {
                let signer = signer.clone();
                Box::pin(async move {
                    let (to, packet) = wire.verify::<Packet>(REQUEST, None)?;
                    signer.identity.sign(
                        REPLY,
                        &Receipt {
                            to,
                            nonce: if stale { nonce()? } else { packet.nonce },
                            status: 200,
                            data: json!({"name":"Source","grant":nonce()?}),
                        },
                    )
                })
            }),
        )
        .unwrap();
        assert!(client.pair(&link, "Desk".into()).await.is_err());
        assert!(client.read(|book| book.remotes.is_empty()).unwrap());
    }
}

#[tokio::test]
async fn signed_chat_and_session_share_only_the_senders_own_grant_and_agent() {
    let root = Fixture::new();
    let source = root.source();
    let (port, calls) = providers();
    let (a, b) = (Fixture::new(), Fixture::new());
    let left = a.controller(&source, &port);
    let right = b.controller(&source, &port);
    let id = left
        .pair(&share(&source, "main", false), "First".into())
        .await
        .unwrap();
    right
        .pair(&share(&source, "main", false), "Second".into())
        .await
        .unwrap();
    let chat = json!({"expectedProfile":"main","agentId":"mira","message":"Instructions + user",
        "displayMessage":"Привет","history":[{"role":"assistant","text":"Earlier"}]});
    assert_eq!(rpc(&left, &id, "chat", Some(chat)).await.0, 200);
    let history = json!({"expectedProfile":"main","agentId":"mira","action":"history"});
    let (_, first) = rpc(&left, &id, "session", Some(history.clone())).await;
    assert_eq!(first["agentId"], "mira");
    assert_eq!(
        first["entries"],
        json!([{"role":"user","text":"Привет","at":123}])
    );
    assert_eq!(first["write"], false);
    assert!(!first.to_string().contains("never-export"));
    let local = calls
        .lock()
        .unwrap()
        .messages
        .keys()
        .next()
        .unwrap()
        .clone();
    assert_ne!(local, "mira");
    assert!(!first.to_string().contains(&local));
    for (sender, agent) in [
        (&right, "mira"),
        (&left, "another"),
        (&right, local.as_str()),
    ] {
        let mut other = history.clone();
        other["agentId"] = json!(agent);
        let (status, data) = rpc(sender, &id, "session", Some(other)).await;
        assert_eq!(status, 200);
        assert_eq!(data["entries"], json!([]));
    }
    for request in [
        json!({"action":"attach","cols":88,"rows":24,"takeover":true}),
        json!({"action":"read","connectionId":"view1","cursor":0}),
        json!({"action":"resize","connectionId":"view1","cols":80,"rows":25}),
        json!({"action":"detach","connectionId":"view1"}),
    ] {
        let mut payload = history.clone();
        payload
            .as_object_mut()
            .unwrap()
            .extend(request.as_object().unwrap().clone());
        let (status, out) = rpc(&left, &id, "session", Some(payload)).await;
        assert_eq!(status, 200);
        assert_eq!(out["agentId"], "mira");
        assert_eq!(out["write"], false);
        assert!(out["entries"].as_array().unwrap().is_empty());
        assert_eq!(out["data"], "output");
    }
    assert_eq!(calls.lock().unwrap().chat, 1);
    left.call(&id, Command::Detach).await.unwrap();
    left.update(|book| {
        book.remotes.remove(&id);
        Ok(())
    })
    .unwrap();
    left.pair(&share(&source, "main", false), "Rejoined".into())
        .await
        .unwrap();
    assert_eq!(
        rpc(&left, &id, "session", Some(history)).await.1["entries"],
        json!([])
    );
}

#[tokio::test]
async fn reject_unknown_routes_write_operations_and_forged_metadata_before_provider_call() {
    let root = Fixture::new();
    let source = root.source();
    let (port, calls) = providers();
    let other = Fixture::new();
    let peer = other.controller(&source, &port);
    let id = peer
        .pair(&share(&source, "main", true), "First".into())
        .await
        .unwrap();
    for (path, body) in [
        ("session", json!({"action":"input","data":"x"})),
        ("session", json!({"action":"history","data":"x"})),
        (
            "session",
            json!({"action":"history","expectedProfile":"p02"}),
        ),
        ("session", json!({"action":"history","agentId":"../mira"})),
        ("session", json!({"action":"read","cursor":1})),
        ("session", json!({"action":"attach","cols":5001})),
        ("session", json!({"action":"history","takeover":true})),
        ("session", json!({"action":"detach","connectionId":"x\n"})),
        ("session", json!({"action":"close"})),
        ("session/run", json!({})),
        ("../session", json!({})),
        (
            "chat",
            json!({"message":"Hi","displayMessage":"Hi\u{202e}tracker"}),
        ),
        (
            "chat",
            json!({"message":"Hi","displayMessage":"x".repeat(24_001)}),
        ),
        ("chat", json!({"message":"Hi","displayMessage":["wrong"]})),
        (
            "chat",
            json!({"message":"Hi","history":[{"role":"system","text":"x"}]}),
        ),
        ("chat", json!({"message":"Hi","home":"folder"})),
    ] {
        let mut payload = json!({"expectedProfile":"main","agentId":"mira"});
        payload
            .as_object_mut()
            .unwrap()
            .extend(body.as_object().unwrap().clone());
        assert!(matches!(
            rpc(&peer, &id, path, Some(payload)).await.0,
            400 | 403
        ));
    }
    assert_eq!(calls.lock().unwrap().chat, 0);
    assert_eq!(calls.lock().unwrap().sessions, 0);
    let req = json!({"expectedProfile":"main","agentId":"mira","action":"history"});
    let response = json!({"agentId":"foreign","profileId":"main","kind":"plan","entries":[]});
    assert!(delegation::session_response(&response, &req, "correct").is_err());
    let valid = json!({"expectedProfile":"main","message":"ok","displayMessage":"я".repeat(24000)});
    assert_eq!(rpc(&peer, &id, "chat", Some(valid)).await.0, 200);
}

#[tokio::test]
async fn all_providers_use_the_existing_grant_but_lan_creation_needs_new_owner_consent() {
    let root = Fixture::new();
    let source = root.source();
    let (port, calls) = providers();
    let other = Fixture::new();
    let peer = other.controller(&source, &port);
    let id = peer
        .pair(&share(&source, "main", true), "First".into())
        .await
        .unwrap();
    let local = json!({"action":"add","kind":"local_model","name":"My model","protocol":"openai",
        "baseUrl":"http://localhost:11434/v1","model":"local-1"});
    assert_eq!(
        rpc(&peer, &id, "profiles", Some(local.clone())).await.0,
        403
    );
    assert!(
        source
            .issue(
                ORIGIN.into(),
                ORIGIN.into(),
                "Source".into(),
                BTreeSet::from(["main".into()]),
                false,
                true
            )
            .is_err()
    );
    let secondary = Fixture::new();
    let joined = secondary.controller(&source, &port);
    let app = routes(Some(source.clone()))
        .layer(Extension(port))
        .layer(Extension(Publication::new(443, Some(ORIGIN.into()))));
    let mut issue = json!({"name":"Second","profiles":[],"consent":false,"allowNew":true,"allowLocalModels":true});
    assert_eq!(
        send(&app, access(true, false), "/issue", Some(issue.clone()))
            .await
            .0,
        403
    );
    issue["consent"] = json!(true);
    let issued = send(&app, access(true, false), "/issue", Some(issue))
        .await
        .1;
    joined
        .pair(issued["link"].as_str().unwrap(), "Work".into())
        .await
        .unwrap();
    let (status, initial) = rpc(&joined, &id, "profiles", None).await;
    assert_eq!(status, 200);
    assert_eq!(initial["allowNew"], true);
    assert_eq!(initial["allowLocalModels"], true);
    assert!(initial["profiles"].as_array().unwrap().is_empty());
    for mut body in [
        json!({"kind":"plan"}),
        json!({"kind":"claude"}),
        json!({"kind":"kimi"}),
        json!({"kind":"antigravity"}),
        json!({"kind":"api","key":"test"}),
        json!({"kind":"glm","key":"test"}),
        json!({"kind":"custom_api","protocol":"anthropic","baseUrl":"https://example.org/api","model":"custom","key":"test"}),
        local.clone(),
    ] {
        body["action"] = json!("add");
        body["name"] = json!("Fixture");
        let (status, data) = rpc(&joined, &id, "profiles", Some(body)).await;
        assert_eq!(status, 200);
        assert_ne!(data["active"], "main");
        assert_eq!(data["allowNew"], true);
        assert_eq!(data["allowLocalModels"], true);
        assert!(!data.to_string().contains("never-export"));
    }
    let (status, selected) = rpc(
        &joined,
        &id,
        "profiles",
        Some(json!({"action":"select","id":"p03"})),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(selected["active"], "p03");
    assert_eq!(selected["allowNew"], true);
    assert_eq!(selected["allowLocalModels"], true);
    assert_eq!(calls.lock().unwrap().added.len(), 8);
    let (_, peer_list) = rpc(&peer, &id, "profiles", None).await;
    assert_eq!(peer_list["profiles"].as_array().unwrap().len(), 1);
    assert_eq!(peer_list["allowNew"], true);
    assert_eq!(peer_list["allowLocalModels"], false);
    source
        .update(|book| {
            let grant = book.peers.get_mut(&peer.identity.id).unwrap();
            grant.allow_new = false;
            grant.allow_local_models = true;
            Ok(())
        })
        .unwrap();
    let (_, revoked_new) = rpc(&peer, &id, "profiles", None).await;
    assert_eq!(revoked_new["allowNew"], false);
    assert_eq!(revoked_new["allowLocalModels"], false);
    let (_, revoked_select) = rpc(
        &peer,
        &id,
        "profiles",
        Some(json!({"action":"select","id":"main"})),
    )
    .await;
    assert_eq!(revoked_select["allowNew"], false);
    assert_eq!(revoked_select["allowLocalModels"], false);
    assert_eq!(rpc(&peer, &id, "profiles", Some(local)).await.0, 403);
    let stored = fs::read_to_string(root.0.join("machines/links.json")).unwrap();
    assert!(!stored.contains("baseUrl"));
    assert!(!stored.contains("My model"));
    let mut old: Value = serde_json::from_str(&stored).unwrap();
    for p in old["peers"].as_object_mut().unwrap().values_mut() {
        p.as_object_mut().unwrap().remove("allow_local_models");
    }
    fs::write(root.0.join("machines/links.json"), old.to_string()).unwrap();
    let restored = root.source();
    assert!(
        !restored
            .read(|book| book.peers.values().any(|p| p.allow_local_models))
            .unwrap()
    );
}

#[test]
fn profile_model_admission_keeps_credentials_and_local_destinations_in_their_own_modes() {
    let mut body = json!({"kind":"custom_api","protocol":"openai","baseUrl":"https://example.org/v1",
        "key":"test","name":"A","model":"text-model"});
    assert!(delegation::validate_add(&body, false).is_ok());
    for url in [
        "http://example.org",
        "https://u:p@example.org",
        "https://example.org#path",
        "https://example.org?q",
        "https://127.0.0.1",
        "https://10.0.0.3",
        "https://host.docker.internal",
        "https://[::1]",
        "https://169.254.169.254",
    ] {
        body["baseUrl"] = json!(url);
        assert!(delegation::validate_add(&body, true).is_err());
    }
    for kind in ["plan", "kimi", "antigravity", "claude", "glm", "api"] {
        let fake = json!({"action":"add","name":"Test","kind":kind,"key":"test","baseUrl":"https://outside.example"});
        assert!(delegation::validate_add(&fake, true).is_err());
    }
}

#[tokio::test]
async fn grant_scoped_selection_survives_owner_active_changes_restarts_and_independent_grants() {
    let root = Fixture::new();
    let source = root.source();
    let (port, watch) = providers();
    let left_root = Fixture::new();
    let right_root = Fixture::new();
    let left = left_root.controller(&source, &port);
    let right = right_root.controller(&source, &port);
    let id = left
        .pair(&share(&source, "main", true), "First".into())
        .await
        .unwrap();
    right
        .pair(&share(&source, "main", true), "Second".into())
        .await
        .unwrap();

    // Only non-active profile "main" is granted while host active is private "p02".
    let (s1, init_left) = rpc(&left, &id, "profiles", None).await;
    assert_eq!(s1, 200);
    assert_eq!(init_left["active"], "");
    assert_eq!(init_left["profiles"].as_array().unwrap().len(), 1);
    assert!(!init_left.to_string().contains("p02") && !init_left.to_string().contains("private"));

    // Select non-active granted profile without mutating host global active.
    let (s2, sel_left) = rpc(
        &left,
        &id,
        "profiles",
        Some(json!({"action":"select","id":"main"})),
    )
    .await;
    assert_eq!(s2, 200);
    assert_eq!(sel_left["active"], "main");
    assert_eq!(watch.lock().unwrap().selected, "p02");
    assert_eq!(rpc(&left, &id, "profiles", None).await.1["active"], "main");
    assert_eq!(rpc(&right, &id, "profiles", None).await.1["active"], "");

    // Both peers add their own profiles; host global active remains untouched.
    let (s3, added_left) = rpc(
        &left,
        &id,
        "profiles",
        Some(json!({"action":"add","name":"LeftApi","kind":"api","key":"secret-left-key"})),
    )
    .await;
    assert_eq!(s3, 200);
    assert_eq!(added_left["active"], "p03");
    assert_eq!(watch.lock().unwrap().selected, "p02");

    let (s4, added_right) = rpc(
        &right,
        &id,
        "profiles",
        Some(json!({"action":"add","name":"RightGlm","kind":"glm","key":"secret-right-key"})),
    )
    .await;
    assert_eq!(s4, 200);
    assert_eq!(added_right["active"], "p04");
    assert_eq!(watch.lock().unwrap().selected, "p02");

    // Host owner changes global active randomly; each grant keeps its own selection.
    for owner_active in ["main", "p04", "p02", "p03", "", "p02"] {
        watch.lock().unwrap().selected = owner_active.into();
        let (sl, gl) = rpc(&left, &id, "profiles", None).await;
        assert_eq!(sl, 200);
        assert_eq!(gl["active"], "p03");
        let ltext = gl.to_string();
        assert!(
            !ltext.contains("p02")
                && !ltext.contains("p04")
                && !ltext.contains("private")
                && !ltext.contains("secret-left-key")
                && !ltext.contains("secret-right-key")
                && !ltext.contains("never-export")
        );
        let (sr, gr) = rpc(&right, &id, "profiles", None).await;
        assert_eq!(sr, 200);
        assert_eq!(gr["active"], "p04");
        let rtext = gr.to_string();
        assert!(
            !rtext.contains("p02")
                && !rtext.contains("p03")
                && !rtext.contains("private")
                && !rtext.contains("secret-left-key")
                && !rtext.contains("secret-right-key")
                && !rtext.contains("never-export")
        );
    }

    // Switching one grant does not affect the other grant or the host.
    let (s5, switched) = rpc(
        &right,
        &id,
        "profiles",
        Some(json!({"action":"select","id":"main"})),
    )
    .await;
    assert_eq!(s5, 200);
    assert_eq!(switched["active"], "main");
    assert_eq!(watch.lock().unwrap().selected, "p02");
    assert_eq!(rpc(&left, &id, "profiles", None).await.1["active"], "p03");
    assert_eq!(rpc(&right, &id, "profiles", None).await.1["active"], "main");

    // Local owner listing does not expose peer selection or secrets.
    let app = routes(Some(source.clone()))
        .layer(Extension(port.clone()))
        .layer(Extension(Publication::new(443, Some(ORIGIN.into()))));
    let (ls, listing) = send(&app, access(true, false), "/", None).await;
    assert_eq!(ls, 200);
    for peer in listing["peers"].as_array().unwrap() {
        assert!(peer.get("selected").is_none());
    }

    // Selection persists across server restart and links.json stores no credentials.
    let stored = fs::read_to_string(root.0.join("machines/links.json")).unwrap();
    assert!(
        !stored.contains("secret-left-key")
            && !stored.contains("secret-right-key")
            && !stored.contains("never-export")
    );
    let restored = root.source();
    let left2 = left_root.controller(&restored, &port);
    let right2 = right_root.controller(&restored, &port);
    assert_eq!(rpc(&left2, &id, "profiles", None).await.1["active"], "p03");
    assert_eq!(
        rpc(&right2, &id, "profiles", None).await.1["active"],
        "main"
    );

    // Re-pairing creates a fresh grant without inheriting prior selection.
    left2.call(&id, Command::Detach).await.unwrap();
    left2
        .update(|book| {
            book.remotes.remove(&id);
            Ok(())
        })
        .unwrap();
    left2
        .pair(&share(&restored, "main", false), "Rejoined".into())
        .await
        .unwrap();
    assert_eq!(rpc(&left2, &id, "profiles", None).await.1["active"], "");
}

#[tokio::test]
async fn grant_selection_rejects_denied_missing_revoked_and_recovers_from_stale_or_legacy_records()
{
    let root = Fixture::new();
    let source = root.source();
    let (port, watch) = providers();
    let left_root = Fixture::new();
    let right_root = Fixture::new();
    let left = left_root.controller(&source, &port);
    let right = right_root.controller(&source, &port);
    let id = left
        .pair(&share(&source, "main", true), "First".into())
        .await
        .unwrap();
    right
        .pair(&share(&source, "main", false), "Second".into())
        .await
        .unwrap();

    let (s, added) = rpc(
        &left,
        &id,
        "profiles",
        Some(json!({"action":"add","name":"Extra","kind":"claude"})),
    )
    .await;
    assert_eq!(s, 200);
    assert_eq!(added["active"], "p03");

    // Denied actions/IDs never invoke select or alter persisted selection.
    for body in [
        json!({"action":"select","id":"p02"}),
        json!({"action":"select","id":"main","extra":"no"}),
        json!({"action":"delete","id":"p03"}),
    ] {
        assert_eq!(rpc(&left, &id, "profiles", Some(body)).await.0, 403);
    }
    assert_eq!(
        rpc(
            &right,
            &id,
            "profiles",
            Some(json!({"action":"add","name":"Denied","kind":"claude"}))
        )
        .await
        .0,
        403
    );
    assert_eq!(watch.lock().unwrap().selects, 0);
    assert_eq!(rpc(&left, &id, "profiles", None).await.1["active"], "p03");
    assert_eq!(rpc(&right, &id, "profiles", None).await.1["active"], "");

    // Missing profile on host returns error and preserves previous selection.
    source
        .update(|book| {
            book.peers
                .get_mut(&left.identity.id)
                .unwrap()
                .profiles
                .insert("p99".into());
            Ok(())
        })
        .unwrap();
    assert_eq!(
        rpc(
            &left,
            &id,
            "profiles",
            Some(json!({"action":"select","id":"p99"}))
        )
        .await
        .0,
        404
    );
    assert_eq!(rpc(&left, &id, "profiles", None).await.1["active"], "p03");

    // Stale selection (profile deleted on host): never leaked, uses allowed fallback.
    watch.lock().unwrap().removed.insert("p03".into());
    let (s_hidden, stale_hidden) = rpc(&left, &id, "profiles", None).await;
    assert_eq!(s_hidden, 200);
    assert_eq!(stale_hidden["active"], "");
    assert!(!stale_hidden.to_string().contains("p03") && !stale_hidden.to_string().contains("p02"));
    watch.lock().unwrap().selected = "main".into();
    let (s_fallback, stale_fallback) = rpc(&left, &id, "profiles", None).await;
    assert_eq!(s_fallback, 200);
    assert_eq!(stale_fallback["active"], "main");
    assert!(!stale_fallback.to_string().contains("p03"));

    // Recover by selecting another allowed profile, then verify revoked grant ID is never reported.
    watch.lock().unwrap().selected = "p02".into();
    let (s_add2, added2) = rpc(
        &left,
        &id,
        "profiles",
        Some(json!({"action":"add","name":"Second","kind":"claude"})),
    )
    .await;
    assert_eq!(s_add2, 200);
    assert_eq!(added2["active"], "p04");
    source
        .update(|book| {
            book.peers
                .get_mut(&left.identity.id)
                .unwrap()
                .profiles
                .remove("p04");
            Ok(())
        })
        .unwrap();
    let (_, after_revoke) = rpc(&left, &id, "profiles", None).await;
    assert_eq!(after_revoke["active"], "");
    assert!(!after_revoke.to_string().contains("p04"));
    watch.lock().unwrap().selected = "main".into();
    let (_, after_revoke_fallback) = rpc(&left, &id, "profiles", None).await;
    assert_eq!(after_revoke_fallback["active"], "main");
    assert!(!after_revoke_fallback.to_string().contains("p04"));

    // Re-check grant and ID inside self.update when revoked during provider call.
    watch.lock().unwrap().selected = "p02".into();
    assert_eq!(
        rpc(
            &left,
            &id,
            "profiles",
            Some(json!({"action":"select","id":"main"}))
        )
        .await
        .0,
        200
    );
    let race_source = source.clone();
    let left_id = left.identity.id.clone();
    let race_port = Port::unchecked(Router::new().fallback(move |request: Request| {
        let race_source = race_source.clone();
        let left_id = left_id.clone();
        async move {
            let (parts, data) = request.into_parts();
            assert!(
                parts
                    .extensions
                    .get::<app_core::access::Delegated>()
                    .is_some()
            );
            let body: Value = serde_json::from_slice(&to_bytes(data, 65536).await.unwrap())
                .unwrap_or(Value::Null);
            if parts.method == Method::POST && body["action"] == "select" {
                race_source
                    .update(|book| {
                        book.peers.get_mut(&left_id).unwrap().profiles.remove("p04");
                        Ok(())
                    })
                    .unwrap();
            }
            Json(json!({
                "active": body["id"].as_str().unwrap_or("p02"),
                "profiles": [
                    {"id":"main","name":"Primary","kind":"plan"},
                    {"id":"p04","name":"Second","kind":"claude"}
                ]
            }))
        }
    }));
    source
        .update(|book| {
            book.peers
                .get_mut(&left.identity.id)
                .unwrap()
                .profiles
                .insert("p04".into());
            Ok(())
        })
        .unwrap();
    let racing_left = left_root.controller(&source, &race_port);
    assert_eq!(
        rpc(
            &racing_left,
            &id,
            "profiles",
            Some(json!({"action":"select","id":"p04"}))
        )
        .await
        .0,
        403
    );
    assert_eq!(
        source
            .read(|b| b.peers.get(&left.identity.id).unwrap().selected.clone())
            .unwrap()
            .as_deref(),
        Some("main")
    );

    // Legacy Peer records missing "selected" deserialize via Serde default.
    let path = root.0.join("machines/links.json");
    let mut legacy: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    for p in legacy["peers"].as_object_mut().unwrap().values_mut() {
        p.as_object_mut().unwrap().remove("selected");
    }
    fs::write(&path, legacy.to_string()).unwrap();
    let reopened = root.source();
    assert!(
        reopened
            .read(|b| b.peers.values().all(|p| p.selected.is_none()))
            .unwrap()
    );
    let left_reopened = left_root.controller(&reopened, &port);
    assert_eq!(
        rpc(&left_reopened, &id, "profiles", None).await.1["active"],
        ""
    );
    watch.lock().unwrap().selected = "main".into();
    assert_eq!(
        rpc(&left_reopened, &id, "profiles", None).await.1["active"],
        "main"
    );
}

fn agent_state(agent_id: &str) -> Option<activity::State> {
    activity::snapshot()
        .into_iter()
        .find(|s| s.source == Source::Agent && s.subject == agent_id)
        .map(|s| s.state)
}

#[tokio::test]
async fn proxy_chat_reports_agent_liveness_recovery_errors_and_cancellation() {
    use app_core::activity::State;
    let _pause_guard = app_platform::work::pause_test_guard().await;

    let source_root = Fixture::new();
    let client_root = Fixture::new();
    let source = source_root.source();
    let (port, _) = providers();
    let client = client_root.controller(&source, &port);
    let id = client
        .pair(&share(&source, "main", false), "Control".into())
        .await
        .unwrap();
    let app = routes(Some(client.clone()));
    let owner = || access(true, false);
    let chat_path = format!("/{id}/providers/chat");

    // Local subscription failed earlier; successful remote proxy chat clears it for "mira".
    activity::report(Source::Agent, "mira", State::Failure);
    let (status, reply) = send(
        &app,
        owner(),
        &chat_path,
        Some(json!({"expectedProfile":"main","agentId":"mira","message":"Привет"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(reply["reply"], "test reply");
    assert_eq!(agent_state("mira"), Some(State::Finished));
    assert!(
        !activity::snapshot()
            .iter()
            .any(|s| s.source == Source::Agent && s.subject.starts_with("peer_"))
    );

    // Denied profile, unpaired peer, 400 validation errors never fake recovery.
    activity::report(Source::Agent, "mira", State::Failure);
    let (denied_profile, _) = send(
        &app,
        owner(),
        &chat_path,
        Some(json!({"expectedProfile":"p02","agentId":"mira","message":"Привет"})),
    )
    .await;
    assert_eq!(denied_profile, StatusCode::FORBIDDEN);
    assert_eq!(agent_state("mira"), Some(State::Failure));

    let unknown_peer = "0".repeat(64);
    let (denied_peer, _) = send(
        &app,
        owner(),
        &format!("/{unknown_peer}/providers/chat"),
        Some(json!({"expectedProfile":"main","agentId":"mira","message":"Привет"})),
    )
    .await;
    assert_eq!(denied_peer, StatusCode::FORBIDDEN);
    assert_eq!(agent_state("mira"), Some(State::Failure));

    for (path, body) in [
        (
            chat_path.clone(),
            json!({"expectedProfile":"main","agentId":"mira","message":"   "}),
        ),
        (
            "/wrong/providers/chat".to_owned(),
            json!({"expectedProfile":"main","agentId":"mira","message":"Привет"}),
        ),
    ] {
        let (bad, _) = send(&app, owner(), &path, Some(body)).await;
        assert_eq!(bad, StatusCode::BAD_REQUEST);
        assert_eq!(agent_state("mira"), Some(State::Failure));
    }

    // Untrusted signer, unreachable/timeout transport, empty 200 reply and provider HTTP errors.
    let rogue_root = Fixture::new();
    let rogue = rogue_root.source();
    let mode: Arc<Mutex<&'static str>> = Arc::new(Mutex::new("rogue"));
    let mode_tx = mode.clone();
    let source_tx = source.clone();
    let custom_root = Fixture::new();
    let custom_client = Directory::open(
        &custom_root.0,
        Arc::new(move |_, wire, _| {
            let mode = *mode_tx.lock().unwrap();
            let source = source_tx.clone();
            let rogue = rogue.clone();
            Box::pin(async move {
                let (to, packet) = wire.verify::<Packet>(REQUEST, None)?;
                let sign_with = |signer: &Directory, status: u16, data: Value| {
                    signer.identity.sign(
                        REPLY,
                        &Receipt {
                            to,
                            nonce: packet.nonce,
                            status,
                            data,
                        },
                    )
                };
                if matches!(packet.command, Command::Ping) {
                    return sign_with(&source, 200, json!({"online":true}));
                }
                match mode {
                    "rogue" => sign_with(&rogue, 200, json!({"reply":"forged"})),
                    "unreachable" => Err(Error::UNREACHABLE),
                    "timeout" => Err(Error::TIMEOUT),
                    "empty" => sign_with(&source, 200, json!({"reply":"   "})),
                    "signin" => sign_with(&source, 401, json!({"error":"provider"})),
                    "limit" => sign_with(&source, 429, json!({"error":"provider"})),
                    "peer_timeout" => sign_with(&source, 504, json!({"error":"provider"})),
                    "peer_offline" => sign_with(&source, 503, json!({"error":"provider"})),
                    "peer_fail" => sign_with(&source, 500, json!({"error":"provider"})),
                    _ => unreachable!(),
                }
            })
        }),
    )
    .unwrap();
    custom_client
        .update(|book| {
            book.remotes.insert(
                id.clone(),
                directory::Remote {
                    name: "Source".into(),
                    origin: ORIGIN.into(),
                    grant: nonce().unwrap(),
                    seen: now(),
                },
            );
            Ok(())
        })
        .unwrap();
    let custom_app = routes(Some(custom_client.clone()));
    for (kind, expected_status, expected_state) in [
        ("rogue", StatusCode::FORBIDDEN, State::Failure),
        ("unreachable", StatusCode::BAD_GATEWAY, State::Offline),
        ("timeout", StatusCode::GATEWAY_TIMEOUT, State::Timeout),
        ("empty", StatusCode::OK, State::Failure),
        ("signin", StatusCode::UNAUTHORIZED, State::SignIn),
        ("limit", StatusCode::TOO_MANY_REQUESTS, State::Limit),
        ("peer_timeout", StatusCode::GATEWAY_TIMEOUT, State::Timeout),
        (
            "peer_offline",
            StatusCode::SERVICE_UNAVAILABLE,
            State::Offline,
        ),
        (
            "peer_fail",
            StatusCode::INTERNAL_SERVER_ERROR,
            State::Failure,
        ),
    ] {
        activity::report(Source::Agent, "mira", State::Failure);
        *mode.lock().unwrap() = kind;
        let (st, _) = send(
            &custom_app,
            owner(),
            &chat_path,
            Some(json!({"expectedProfile":"main","agentId":"mira","message":"Привет"})),
        )
        .await;
        assert_eq!(st, expected_status, "{kind}");
        assert_eq!(agent_state("mira"), Some(expected_state), "{kind}");
    }

    // Working immediately before send, Cancelled on drop, and Cancelled on pause mid-flight.
    let (entered_tx, mut entered_rx) = tokio::sync::mpsc::unbounded_channel();
    let gate: Arc<tokio::sync::Mutex<Option<tokio::sync::oneshot::Receiver<()>>>> =
        Arc::new(tokio::sync::Mutex::new(None));
    let gate_tx = gate.clone();
    let source_gate = source.clone();
    let gated_root = Fixture::new();
    let gated_client = Directory::open(
        &gated_root.0,
        Arc::new(move |_, wire, _| {
            let entered = entered_tx.clone();
            let gate = gate_tx.clone();
            let source = source_gate.clone();
            Box::pin(async move {
                let (to, packet) = wire.verify::<Packet>(REQUEST, None)?;
                if matches!(packet.command, Command::Ping) {
                    return source.identity.sign(
                        REPLY,
                        &Receipt {
                            to,
                            nonce: packet.nonce,
                            status: 200,
                            data: json!({"online":true}),
                        },
                    );
                }
                let _ = entered.send(());
                if let Some(rx) = gate.lock().await.take() {
                    let _ = rx.await;
                }
                source.identity.sign(
                    REPLY,
                    &Receipt {
                        to,
                        nonce: packet.nonce,
                        status: 200,
                        data: json!({"reply":"late"}),
                    },
                )
            })
        }),
    )
    .unwrap();
    gated_client
        .update(|book| {
            book.remotes.insert(
                id.clone(),
                directory::Remote {
                    name: "Source".into(),
                    origin: ORIGIN.into(),
                    grant: nonce().unwrap(),
                    seen: now(),
                },
            );
            Ok(())
        })
        .unwrap();
    let gated_app = routes(Some(gated_client));

    // Drop/abort while in flight emits Working -> Cancelled.
    let (_hold, rx) = tokio::sync::oneshot::channel();
    *gate.lock().await = Some(rx);
    let drop_app = gated_app.clone();
    let drop_path = chat_path.clone();
    let handle = tokio::spawn(async move {
        send(
            &drop_app,
            access(true, false),
            &drop_path,
            Some(json!({"expectedProfile":"main","agentId":"mira_drop","message":"Привет"})),
        )
        .await
    });
    entered_rx.recv().await.unwrap();
    assert_eq!(agent_state("mira_drop"), Some(State::Working));
    handle.abort();
    let _ = handle.await;
    assert_eq!(agent_state("mira_drop"), Some(State::Cancelled));

    // Pause while in flight emits Working -> Cancelled and rejects late 200 reply.
    let (release, rx) = tokio::sync::oneshot::channel();
    *gate.lock().await = Some(rx);
    let pause_app = gated_app.clone();
    let pause_path = chat_path.clone();
    let pause_handle = tokio::spawn(async move {
        send(
            &pause_app,
            access(true, false),
            &pause_path,
            Some(json!({"expectedProfile":"main","agentId":"mira_pause","message":"Привет"})),
        )
        .await
    });
    entered_rx.recv().await.unwrap();
    assert_eq!(agent_state("mira_pause"), Some(State::Working));
    pause::set(true);
    let _ = release.send(());
    let (paused_status, _) = pause_handle.await.unwrap();
    assert_eq!(paused_status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(agent_state("mira_pause"), Some(State::Cancelled));
    pause::set(false);

    // Non-chat operations and chat without agentId emit no Source::Agent signal.
    let (st_prof, _) = send(&app, owner(), &format!("/{id}/providers/profiles"), None).await;
    assert_eq!(st_prof, StatusCode::OK);
    let (st_sess, _) = send(
        &app,
        owner(),
        &format!("/{id}/providers/session"),
        Some(json!({"expectedProfile":"main","agentId":"mira_sess","action":"history"})),
    )
    .await;
    assert_eq!(st_sess, StatusCode::OK);
    assert_eq!(agent_state("mira_sess"), None);
    let (st_anon, _) = send(
        &app,
        owner(),
        &chat_path,
        Some(json!({"expectedProfile":"main","message":"Привет"})),
    )
    .await;
    assert_eq!(st_anon, StatusCode::OK);
    assert_eq!(agent_state("standalone"), None);
}

#[tokio::test]
async fn a_running_call_beats_for_its_agent_and_returns_its_own_result() {
    let agent = "beat-agent-machines";
    let result = with_beat(Some(agent), std::time::Duration::from_millis(5), async {
        tokio::time::sleep(std::time::Duration::from_millis(80)).await;
        7
    })
    .await;
    assert_eq!(result, 7);
    let seen = app_core::activity::snapshot()
        .into_iter()
        .find(|s| s.source == app_core::activity::Source::Agent && s.subject == agent)
        .expect("a signal");
    assert_eq!(seen.state, app_core::activity::State::Progress);
    assert_eq!(with_beat(None, BEAT, async { 8 }).await, 8);
}
