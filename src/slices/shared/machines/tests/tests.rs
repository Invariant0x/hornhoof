use super::*;
// The slice root's modules the included test files use (one step up from the logic root, which is as far as a path may go).
use super::super::{Kind, facts, operations};
use super::directory::online;
use app_core::access::Principal;
use app_platform::ports::Port;
use axum::{
    body::{Body, to_bytes},
    extract::Request,
    http::Method,
};
use protocol::{Packet, REQUEST, nonce, now};
use std::{
    collections::BTreeSet,
    fs,
    os::unix::fs::PermissionsExt,
    sync::{Arc, Mutex},
};
use tower::ServiceExt;

const ORIGIN: &str = "https://studio.example";
/// Waits for what must come, but not for ever: a test that hangs holds the whole run.
async fn soon<T>(what: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(std::time::Duration::from_secs(10), what)
        .await
        .expect("it did not come in 10 s")
}
/// A private folder of its own, removed with the fixture; the slice's folder in it is `machines/`.
struct Fixture(super::super::TempDir);
impl Fixture {
    fn new() -> Self {
        // A poll that brings orders asks the repository who signs.
        super::super::ensure_catalog();
        Self(super::super::resources().temp("machine-fixture").unwrap())
    }
    /// What the grant `identity` is in production: `<private>/machines`.
    fn own(&self) -> super::super::Dir {
        self.0.sub_create("machines", 0o700).unwrap()
    }
    fn source(&self) -> Shared {
        let dir = Directory::open(
            &self.own(),
            Arc::new(|_, _, _| Box::pin(async { panic!("unexpected network call") })),
        )
        .unwrap();
        // Everybody is of the project unless a test says who is not.
        dir.set_members(|_| true);
        dir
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
    /// The bodies of the chats and sessions as the providers received them.
    bodies: Vec<Value>,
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
            let payload = to_bytes(data, app_platform::BODY_BYTES).await.unwrap();
            let input: Value = serde_json::from_slice(&payload).unwrap_or(Value::Null);
            let mut current = state.lock().unwrap();
            let alias=input["agentId"].as_str().unwrap_or_default().to_owned();
            let endpoint = app_core::FeatureId::parse("shared/providers").unwrap().endpoint();
            let path = parts.uri.path().strip_prefix(&endpoint).unwrap().strip_prefix('/').unwrap();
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
                            "sign-out" => {}
                            "delete" => {
                                let id = input["id"].as_str().unwrap().to_owned();
                                profiles.retain(|p| p["id"] != id.as_str());
                                current.removed.insert(id);
                                active = current.selected.clone();
                            }
                            _ => panic!("forbidden profile mutation"),
                        }
                    }
                    json!({"active":active,"profiles":profiles})
                }
                "chat" => {
                    current.chat += 1;
                    current.bodies.push(input.clone());
                    let visible=input.get("displayMessage").unwrap_or(&input["message"]);
                    current.messages.insert(alias,json!([{"role":"user","text":visible,"at":123,"internal":"never-export"}]));
                    json!({"reply":"test reply","extra":"never-export"})
                }
                "session" if input["action"]=="facts" => {
                    current.bodies.push(input.clone());
                    json!({"model":"Gemini Neon","effort":"high","modelSource":"cli-cached","effortSource":"cli-cached",
                        "via":"status-line","confirmedAt":5,"secret":"never-export"})
                }
                "session"=>{
                    current.sessions+=1;
                    current.bodies.push(input.clone());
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
                    json!({"spent":true,"windows":[{"minutes":300,"percent":20,"reset":1000,"extra":"never-export"}],"groups":[{"name":"Pro","windows":[{"minutes":60,"percent":5,"reset":9,"extra":"never-export"}],"extra":"never-export"},{"windows":[]}]})
                }
                "tokens" => {
                    assert_eq!(input["expectedProfile"], "main");
                    assert_eq!(input["since"], 1000);
                    json!({"available":true,"today":{"input":1,"output":2,"cacheRead":3,"cacheWrite":null,"extra":"never-export"},"extra":"never-export"})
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
    let raw = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&raw).unwrap_or(Value::Null))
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

// ---- F69: the pairs that stay (regression), whatever comes next ----

#[test]
fn the_local_name_of_a_session_follows_the_pair_the_profile_and_the_agent() {
    let name = delegation::local_id("from", "grant-1", "main", "mira");
    assert_eq!(
        name,
        delegation::local_id("from", "grant-1", "main", "mira")
    );
    for other in [
        ("other", "grant-1", "main", "mira"),
        ("from", "grant-2", "main", "mira"),
        ("from", "grant-1", "p02", "mira"),
        ("from", "grant-1", "main", "another"),
    ] {
        assert_ne!(
            name,
            delegation::local_id(other.0, other.1, other.2, other.3),
            "{other:?}"
        );
    }
    assert!(name.starts_with("peer_"));
    for part in ["mira", "grant", "from"] {
        assert!(!name.contains(part), "{name} spells {part}");
    }
}

// ---- F69 step 2(a): the routes of the fleet, for any signed-in person ----

/// A crew with these agents, each on the machine it names or on this installation; the source the routes read it from.
fn crew_source(agents: &[(&str, Option<&str>)]) -> CrewSource {
    super::super::ensure_catalog();
    let members = agents
        .iter()
        .map(|(id, machine)| {
            let mut member =
                json!({"id":id,"name":"Mira","role":"Scout","kind":"agent","subscriptionId":"sub"});
            if let Some(machine) = machine {
                member["machineId"] = json!(machine);
            }
            member
        })
        .chain([json!({"id":"captain","name":"Captain","role":"Owner","kind":"human"})])
        .collect();
    let snapshot = app_platform::documents::CrewSnapshot {
        members,
        subscriptions: vec![
            json!({"id":"sub","profileId":"prof-1","provider":"Codex","ownerId":"owner-1","enabled":true}),
        ],
        locale: None,
    };
    CrewSource(Arc::new(move || Some(snapshot.clone())))
}

/// A signed-in person, with the owner flag as given.
fn person_access(id: &str, owner: bool) -> Access {
    Access {
        external: false,
        user: Some(Principal {
            id: id.into(),
            name: id.into(),
            email: String::new(),
            owner,
        }),
        begin: Arc::new(|_| None),
        end: Arc::new(String::new),
    }
}
/// A signed-in person who came by the published address: the way in, not a role.
fn external_access(id: &str, owner: bool) -> Access {
    Access {
        external: true,
        ..person_access(id, owner)
    }
}
fn signed_out() -> Access {
    Access {
        external: false,
        user: None,
        begin: Arc::new(|_| None),
        end: Arc::new(String::new),
    }
}
/// A call with the given Host headers (none, one, several); `delegated` is an agent acting for the person.
async fn call_hosts(
    app: &Router,
    access: Access,
    delegated: bool,
    hosts: &[&str],
    method: &str,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut request = Request::builder().method(method).uri(path);
    for host in hosts {
        request = request.header(header::HOST, *host);
    }
    if body.is_some() {
        request = request.header(header::CONTENT_TYPE, "application/json");
    }
    let request = request
        .body(match body {
            Some(value) => Body::from(value.to_string()),
            None => Body::empty(),
        })
        .unwrap();
    let mut app = app.clone().layer(Extension(access));
    if delegated {
        app = app.layer(Extension(app_core::access::Delegated));
    }
    let response = app.oneshot(request).await.unwrap();
    let status = response.status();
    let raw = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&raw).unwrap_or(Value::Null))
}
async fn call(
    app: &Router,
    access: Access,
    delegated: bool,
    method: &str,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    call_hosts(
        app,
        access,
        delegated,
        &["127.0.0.1:3000"],
        method,
        path,
        body,
    )
    .await
}
fn fleet_app(source: &Shared, crew: CrewSource) -> Router {
    let (port, _) = providers();
    routes(Some(source.clone()))
        .layer(Extension(port))
        .layer(Extension(Publication::new(443, Some(ORIGIN.into()))))
        .layer(Extension(crew))
}
fn fleet_machine(id: char, owner: &str) -> fleet::FleetMachine {
    fleet::FleetMachine {
        hardware: None,
        id: id.to_string().repeat(64),
        owner_id: owner.into(),
        name: format!("{owner}-{id}"),
        cores: 8,
        memory_mb: 16_384,
        cpu_percent: 50,
        ram_percent: 25,
        revoked: false,
        phones: None,
        seen: now(),
        version: None,
    }
}
/// The fleet: alice has machines a and b, bob has c.
fn stocked(source: &Shared) -> [String; 3] {
    source
        .update(|book| {
            for (id, owner) in [('a', "alice"), ('b', "alice"), ('c', "bob")] {
                let machine = fleet_machine(id, owner);
                book.fleet.machines.insert(machine.id.clone(), machine);
            }
            Ok(())
        })
        .unwrap();
    ["a", "b", "c"].map(|c| c.repeat(64))
}
fn keys_of(value: &Value, found: &mut BTreeSet<String>) {
    match value {
        Value::Object(map) => {
            for (key, inner) in map {
                found.insert(key.clone());
                keys_of(inner, found);
            }
        }
        Value::Array(list) => list.iter().for_each(|inner| keys_of(inner, found)),
        _ => {}
    }
}
fn kept_fleet(source: &Shared) -> String {
    source
        .read(|book| serde_json::to_string(&book.fleet).unwrap())
        .unwrap()
}

#[tokio::test]
async fn a_member_gets_a_code_for_their_own_computer_with_the_address_it_is_for_and_only_they_know_it_exists()
 {
    let root = Fixture::new();
    let source = root.source();
    let app = fleet_app(&source, crew_source(&[]));
    let (alice, bob, captain) = (
        || person_access("alice", false),
        || person_access("bob", false),
        || person_access("captain", true),
    );
    let before = now();
    let (status, issued) = call(&app, alice(), false, "POST", "/fleet/code", Some(json!({}))).await;
    let after = now();
    assert_eq!(status, StatusCode::OK, "{issued}");
    let code = issued["code"].as_str().expect("the code, once").to_owned();
    assert!(!code.is_empty());
    // Even from the local dashboard the command must work on another computer.
    assert_eq!(issued["origin"], ORIGIN);
    let end = issued["expiresAt"].as_u64().unwrap();
    assert!((before + 86_400..=after + 86_400).contains(&end));
    assert_eq!(
        issued
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect::<BTreeSet<_>>(),
        BTreeSet::from(["code", "origin", "expiresAt", "server"].map(str::to_owned))
    );
    assert_eq!(issued["server"], source.identity.id.as_str());
    // Afterwards only the end is told, and only to the person; the book holds the digest and the address.
    let (_, own) = call(&app, alice(), false, "GET", "/fleet/code", None).await;
    assert_eq!(own, json!({"expiresAt": end}));
    for other in [bob(), captain()] {
        let (status, seen) = call(&app, other, false, "GET", "/fleet/code", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(seen, json!({"expiresAt": null}));
    }
    let kept = kept_fleet(&source);
    assert!(!kept.contains(&code));
    assert!(kept.contains(ORIGIN));
    // Nobody issues one under another name or for another address: any field of the body is refused and alice's code stays.
    for body in [
        json!({"person":"alice"}),
        json!({"owner":"alice"}),
        json!({"ownerId":"alice"}),
        json!({"origin":"https://evil.example"}),
    ] {
        let (status, _) = call(&app, bob(), false, "POST", "/fleet/code", Some(body)).await;
        assert!(status.is_client_error(), "{status}");
    }
    let (_, still) = call(&app, alice(), false, "GET", "/fleet/code", None).await;
    assert_eq!(still, json!({"expiresAt": end}));
    let (_, nothing) = call(&app, bob(), false, "GET", "/fleet/code", None).await;
    assert_eq!(nothing, json!({"expiresAt": null}));
    // Bob's own does not touch alice's.
    let (status, theirs) = call(&app, bob(), false, "POST", "/fleet/code", Some(json!({}))).await;
    assert_eq!(status, StatusCode::OK);
    assert_ne!(theirs["code"], issued["code"]);
    let (_, still) = call(&app, alice(), false, "GET", "/fleet/code", None).await;
    assert_eq!(still, json!({"expiresAt": end}));
}

#[tokio::test]
async fn the_address_of_a_code_is_the_host_of_the_request_when_it_is_this_computer_or_a_private_network_and_nothing_else()
 {
    let root = Fixture::new();
    let source = root.source();
    let app = routes(Some(source.clone())).layer(Extension(Publication::new(443, None)));
    let accepted = [
        ("192.168.1.10", "http://192.168.1.10"),
        ("192.168.1.10:8080", "http://192.168.1.10:8080"),
        ("10.1.2.3", "http://10.1.2.3"),
        ("172.16.5.5:3000", "http://172.16.5.5:3000"),
        ("172.31.255.255", "http://172.31.255.255"),
        ("127.0.0.1:3000", "http://127.0.0.1:3000"),
        ("127.8.8.8", "http://127.8.8.8"),
        ("localhost:3000", "http://localhost:3000"),
        ("LOCALHOST", "http://localhost"),
        ("[::1]:3000", "http://[::1]:3000"),
        ("[fd12:3456:789a::1]", "http://[fd12:3456:789a::1]"),
        ("[fc00::7]:80", "http://[fc00::7]:80"),
    ];
    for (host, origin) in accepted {
        let (status, issued) = call_hosts(
            &app,
            person_access("alice", false),
            false,
            &[host],
            "POST",
            "/fleet/code",
            Some(json!({})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{host}: {issued}");
        assert_eq!(issued["origin"], origin, "{host}");
    }
    let refused: [&[&str]; 25] = [
        &["8.8.8.8"],
        &["172.32.0.1"],
        &["172.15.255.255"],
        &["192.169.0.1"],
        &["192.167.1.1"],
        &["11.0.0.1"],
        &["169.254.1.1"],
        &["studio.example"],
        &["evil.example:80"],
        &["192.168.1.10.evil.example"],
        &["[2001:db8::1]"],
        &["[fe80::1]"],
        &["[fe00::1]"],
        &["192.168.1.10:99999"],
        &["192.168.1.10:0"],
        &["192.168.1.10:"],
        &["192.168.1.10 "],
        &["192.168.1.10/x"],
        &["user@192.168.1.10"],
        &["192.168.1.256"],
        &[""],
        &[],
        &["192.168.1.10", "192.168.1.10"],
        &["192.168.1.10", "8.8.8.8"],
        &["::1"],
    ];
    for hosts in refused {
        let (status, _) = call_hosts(
            &app,
            person_access("bob", false),
            false,
            hosts,
            "POST",
            "/fleet/code",
            Some(json!({})),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{hosts:?}");
    }
    // A refusal issued nothing.
    let (_, nothing) = call(
        &app,
        person_access("bob", false),
        false,
        "GET",
        "/fleet/code",
        None,
    )
    .await;
    assert_eq!(nothing, json!({"expiresAt": null}));
}

#[test]
fn on_the_published_address_the_code_is_for_the_published_one_and_a_private_host_is_not_taken_for_it()
 {
    let published = Publication::new(443, Some(ORIGIN.into()));
    let unpublished = Publication::new(443, None);
    let host = |value: &'static str| {
        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, value.parse().unwrap());
        headers
    };
    // External: the address the project is published at, whatever the Host says; none published, none.
    assert_eq!(
        fleet_api::origin_of(true, &published, &host("8.8.8.8")),
        Ok(ORIGIN.to_owned())
    );
    assert_eq!(
        fleet_api::origin_of(true, &published, &HeaderMap::new()),
        Ok(ORIGIN.to_owned())
    );
    assert!(fleet_api::origin_of(true, &unpublished, &host("192.168.1.10")).is_err());
    // Local dashboard, no dedicated LAN listener. A published HTTPS address reaches this computer.
    assert_eq!(
        fleet_api::origin_of(false, &published, &host("192.168.1.10")),
        Ok(ORIGIN.to_owned())
    );
    assert!(fleet_api::origin_of(false, &published, &host("studio.example")).is_err());
}

#[tokio::test]
async fn the_fleet_is_for_a_signed_in_person_acting_for_themselves_and_for_nobody_else() {
    let root = Fixture::new();
    let source = root.source();
    let [machine, ..] = stocked(&source);
    let app = fleet_app(&source, crew_source(&[]));
    let routes = [
        ("GET", "/", None),
        ("GET", "/fleet/code", None),
        ("POST", "/fleet/code", Some(json!({}))),
        ("POST", "/fleet/revoke", Some(json!({"machine":machine}))),
    ];
    let before = kept_fleet(&source);
    for (method, path, body) in routes {
        let own = |owner| person_access("alice", owner);
        let refused = [
            (
                "an agent acting for a person",
                own(false),
                true,
                StatusCode::FORBIDDEN,
            ),
            (
                "an agent acting for the owner",
                own(true),
                true,
                StatusCode::FORBIDDEN,
            ),
            (
                "nobody signed in",
                signed_out(),
                false,
                StatusCode::UNAUTHORIZED,
            ),
            (
                "an agent acting for a person who came by the published address",
                external_access("alice", false),
                true,
                StatusCode::FORBIDDEN,
            ),
            (
                "an agent acting for the owner who came by the published address",
                external_access("alice", true),
                true,
                StatusCode::FORBIDDEN,
            ),
            (
                "nobody signed in, by the published address",
                Access {
                    external: true,
                    ..signed_out()
                },
                false,
                StatusCode::UNAUTHORIZED,
            ),
        ];
        for (who, access, delegated, expected) in refused {
            let (status, _) = call(&app, access, delegated, method, path, body.clone()).await;
            assert_eq!(status, expected, "{method} {path} for {who}");
        }
    }
    assert_eq!(
        before,
        kept_fleet(&source),
        "a refused call changed nothing"
    );
}

#[tokio::test]
async fn there_is_no_route_that_puts_an_agent_on_a_machine_the_crew_is_the_only_source() {
    let root = Fixture::new();
    let source = root.source();
    let [machine, ..] = stocked(&source);
    let app = fleet_app(&source, crew_source(&[]));
    let before = kept_fleet(&source);
    for who in [
        person_access("alice", false),
        person_access("captain", true),
    ] {
        for (path, body) in [
            ("/fleet/assign", json!({"agent":"a1","machine":machine})),
            ("/fleet/unassign", json!({"agent":"a1"})),
        ] {
            let (status, _) = call(&app, who.clone(), false, "POST", path, Some(body)).await;
            assert!(
                status == StatusCode::NOT_FOUND || status == StatusCode::METHOD_NOT_ALLOWED,
                "{path}: {status}"
            );
        }
    }
    assert_eq!(before, kept_fleet(&source));
    assert!(!before.contains("assignments"));
}

#[tokio::test]
async fn the_fleet_reports_capacity_and_use_relative_to_the_project_share() {
    let root = Fixture::new();
    let source = root.source();
    let [a, b, c] = stocked(&source);
    // Every machine of the fixture gives 4 cores and 4096 MB. A box on a (1.5; 1000.5), on b two boxes over what it gives, none on c.
    // d and e give nothing: nothing booked on d, a box on e.
    let (d, e) = ("d".repeat(64), "e".repeat(64));
    source
        .update(|book| {
            for id in ['d', 'e'] {
                let mut machine = fleet_machine(id, "bob");
                machine.cores = 0;
                machine.memory_mb = 0;
                book.fleet.machines.insert(machine.id.clone(), machine);
            }
            for (box_id, machine, cores, memory_mb) in [
                ("box-a", &a, 1.5, 1000.5),
                ("box-b1", &b, 3.0, 3000.0),
                ("box-b2", &b, 2.0, 2000.0),
                ("box-e", &e, 0.5, 1.0),
            ] {
                book.fleet.boxes.insert(
                    box_id.into(),
                    fleet::Booking {
                        machine: machine.clone(),
                        agent: box_id.into(),
                        need: fleet::Need { cores, memory_mb },
                    },
                );
            }
            Ok(())
        })
        .unwrap();
    let app = fleet_app(&source, crew_source(&[]));
    for viewer in [person_access("bob", false), person_access("captain", true)] {
        let (status, listing) = call(&app, viewer, false, "GET", "/", None).await;
        assert_eq!(status, StatusCode::OK, "{listing}");
        let machines = listing["machines"].as_array().unwrap();
        let used = |id: &str| {
            let machine = machines.iter().find(|m| m["id"] == id).unwrap();
            let keys: BTreeSet<_> = machine["used"]
                .as_object()
                .unwrap()
                .keys()
                .cloned()
                .collect();
            assert_eq!(
                keys,
                BTreeSet::from(["cpuPercent".to_string(), "ramPercent".to_string()])
            );
            (
                machine["used"]["cpuPercent"].as_u64().unwrap(),
                machine["used"]["ramPercent"].as_u64().unwrap(),
            )
        };
        // 1.5 of 4 is 37.5 (37), 1000.5 of 4096 is 24.4 (24); over what it gives is 100; nothing booked is 0.
        assert_eq!(used(&a), (37, 24));
        assert_eq!(used(&b), (100, 100));
        assert_eq!(used(&c), (0, 0));
        // A machine that gives nothing: 0 with nothing booked, 100 with a box.
        assert_eq!(used(&d), (0, 0));
        assert_eq!(used(&e), (100, 100));
    }
}

#[tokio::test]
async fn the_list_of_the_fleet_shows_every_member_the_machines_with_their_agents_from_the_crew_and_none_of_their_system_data()
 {
    let root = Fixture::new();
    let source = root.source();
    let [a, b, c] = stocked(&source);
    source
        .update(|book| {
            book.fleet.machines.get_mut(&b).unwrap().revoked = true;
            book.fleet.machines.get_mut(&c).unwrap().seen = 0;
            Ok(())
        })
        .unwrap();
    let issued = source
        .update(|book| Ok(book.fleet.issue_code("alice", ORIGIN)?.code))
        .unwrap();
    // Two agents on a, one on the revoked b, one of an earlier pair, one on this installation; a person among the members.
    let pair = "9".repeat(64);
    let app = fleet_app(
        &source,
        crew_source(&[
            ("a1", Some(a.as_str())),
            ("a2", Some(a.as_str())),
            ("b1", Some(b.as_str())),
            ("on-pair", Some(pair.as_str())),
            ("here", None),
        ]),
    );
    for viewer in [
        person_access("bob", false),
        person_access("alice", false),
        person_access("captain", true),
    ] {
        let (status, listing) = call(&app, viewer, false, "GET", "/", None).await;
        assert_eq!(status, StatusCode::OK, "{listing}");
        let machines = listing["machines"].as_array().expect("machines");
        assert_eq!(machines.len(), 3);
        let by_id = |id: &str| machines.iter().find(|m| m["id"] == id).expect(id);
        assert_eq!(by_id(&a)["ownerId"], "alice");
        assert_eq!(by_id(&a)["name"], "alice-a");
        assert_eq!(
            (
                by_id(&a)["cpuPercent"].as_u64(),
                by_id(&a)["ramPercent"].as_u64()
            ),
            (Some(50), Some(25))
        );
        assert_eq!(by_id(&a)["online"], true);
        assert_eq!(by_id(&a)["revoked"], false);
        assert_eq!(by_id(&a)["agents"], json!(["a1", "a2"]));
        // A revoked machine keeps the agents the crew names for it: they wait there.
        assert_eq!(by_id(&a)["resources"]["dockerCpus"], 8);
        assert_eq!(by_id(&a)["resources"]["dockerMemory"], 16_u64 << 30);
        assert_eq!(by_id(&b)["revoked"], true);
        assert_eq!(by_id(&b)["agents"], json!(["b1"]));
        assert_eq!(by_id(&c)["online"], false);
        assert_eq!(by_id(&c)["agents"], json!([]));
        for machine in machines {
            let keys: BTreeSet<_> = machine.as_object().unwrap().keys().cloned().collect();
            let expected = [
                "id",
                "name",
                "ownerId",
                "cpuPercent",
                "ramPercent",
                "online",
                "revoked",
                "agents",
                "used",
                "resources",
            ];
            assert_eq!(
                keys,
                expected
                    .iter()
                    .map(|k| k.to_string())
                    .collect::<BTreeSet<String>>(),
                "{machine}"
            );
        }
        // Nothing of the system, of a code or of an address, anywhere in the answer.
        let mut found = BTreeSet::new();
        keys_of(&listing, &mut found);
        for key in [
            "digest", "code", "cores", "memoryMb", "memory", "origin", "seen", "expires", "grant",
        ] {
            assert!(!found.contains(key), "{key} in {listing}");
        }
        assert!(!listing.to_string().contains(&issued));
        assert!(!listing.to_string().contains("on-pair"));
    }
    // The viewer is told who they are, so that the screen offers what the rules allow.
    let (_, listing) = call(&app, person_access("bob", false), false, "GET", "/", None).await;
    assert_eq!(listing["you"], json!({"id":"bob","owner":false}));
    // Without a crew to read, the machines are still listed, with no agents.
    let bare =
        routes(Some(source.clone())).layer(Extension(Publication::new(443, Some(ORIGIN.into()))));
    let (status, listing) = call(&bare, person_access("bob", false), false, "GET", "/", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        listing["machines"]
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m["agents"] == json!([]))
    );
}

#[tokio::test]
async fn revoking_follows_the_rules_of_the_fleet_over_http_and_the_agents_stay_where_the_crew_put_them()
 {
    let root = Fixture::new();
    let source = root.source();
    let [a, b, c] = stocked(&source);
    let app = fleet_app(&source, crew_source(&[("a1", Some(a.as_str()))]));
    let (alice, bob, captain) = (
        || person_access("alice", false),
        || person_access("bob", false),
        || person_access("captain", true),
    );
    let revoke = |machine: &str| json!({"machine": machine});
    // Bad input: a machine that is not in the fleet, an id that is not an id, a field that is not known.
    for body in [
        revoke(&"f".repeat(64)),
        revoke("not-an-id"),
        json!({"machine":a,"by":"bob"}),
        json!({}),
    ] {
        let (status, _) = call(&app, alice(), false, "POST", "/fleet/revoke", Some(body)).await;
        assert!(status.is_client_error(), "{status}");
    }
    let revoked_of =
        |source: &Shared, id: &str| source.read(|book| book.fleet.machines[id].revoked).unwrap();
    assert!(!revoked_of(&source, &a));
    // Bob can disconnect Alice’s machine. The assignment stays on it.
    assert_eq!(
        call(
            &app,
            bob(),
            false,
            "POST",
            "/fleet/revoke",
            Some(revoke(&a))
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    let (_, listing) = call(&app, bob(), false, "GET", "/", None).await;
    let listed = listing["machines"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == a.as_str())
        .unwrap()
        .clone();
    assert_eq!(listed["revoked"], true);
    assert_eq!(listed["agents"], json!(["a1"]));
    // The owner of the project revokes a machine of anyone; the others stay.
    assert_eq!(
        call(
            &app,
            captain(),
            false,
            "POST",
            "/fleet/revoke",
            Some(revoke(&c))
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    drop(app);
    let reopened = root.source();
    assert_eq!(
        (
            revoked_of(&reopened, &a),
            revoked_of(&reopened, &c),
            revoked_of(&reopened, &b)
        ),
        (true, true, false)
    );
}

/// F69 step 4: a call for an agent that the crew binds to a machine of the fleet. Nothing is sent to a machine yet: the answer says why not.
#[tokio::test]
async fn a_chat_for_an_agent_on_a_machine_of_the_fleet_is_refused_by_what_the_machine_is_now_and_nothing_is_sent()
 {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let root = Fixture::new();
    let source = root.source();
    let [online, revoked, offline] = stocked(&source);
    source
        .update(|book| {
            book.fleet.machines.get_mut(&revoked).unwrap().revoked = true;
            book.fleet.machines.get_mut(&offline).unwrap().seen = 0;
            Ok(())
        })
        .unwrap();
    let crew = crew_source(&[
        ("on-online", Some(online.as_str())),
        ("on-revoked", Some(revoked.as_str())),
        ("on-offline", Some(offline.as_str())),
        ("here", None),
    ]);
    let (port, calls) = providers();
    let app = routes(Some(source.clone()))
        .layer(Extension(port))
        .layer(Extension(crew));
    let chat = |agent: &str| json!({"expectedProfile":"prof-1","agentId":agent,"message":"Hi"});
    let ask = |machine: &str, agent: &str| {
        let (app, path, body) = (
            app.clone(),
            format!("/{machine}/providers/chat"),
            chat(agent),
        );
        async move { send(&app, access(true, false), &path, Some(body)).await }
    };
    // Its machine is revoked: 403 revoked. Offline: 503 machine-offline. Online: this app has no way to ask what the agent runs on, so
    // nothing is sent to the machine: 503 runtime-not-ready (what the order of a call needs is in call_tests.rs).
    for (machine, agent, status, error) in [
        (&revoked, "on-revoked", StatusCode::FORBIDDEN, "revoked"),
        (
            &offline,
            "on-offline",
            StatusCode::SERVICE_UNAVAILABLE,
            "machine-offline",
        ),
        (
            &online,
            "on-online",
            StatusCode::SERVICE_UNAVAILABLE,
            "runtime-not-ready",
        ),
    ] {
        let (got, told) = ask(machine, agent).await;
        assert_eq!(
            (got, told["error"].as_str()),
            (status, Some(error)),
            "{agent}: {told}"
        );
    }
    // Offline is told with a `code` too (providers reads it); the other refusals keep their body of one word.
    let (_, told) = ask(&offline, "on-offline").await;
    assert_eq!(
        told,
        json!({"error": "machine-offline", "code": "machine-offline"})
    );
    let (_, told) = ask(&revoked, "on-revoked").await;
    assert_eq!(told, json!({"error": "revoked"}));
    // An agent that is not on this machine (another machine, this installation, a person, nobody): 403, whatever the machine is now.
    for machine in [&online, &revoked, &offline] {
        for agent in ["on-online", "here", "captain", "nobody"] {
            if machine == &online && agent == "on-online" {
                continue;
            }
            let (got, told) = ask(machine, agent).await;
            assert_eq!(got, StatusCode::FORBIDDEN, "{agent} on {machine}: {told}");
            assert_eq!(told["error"], "denied", "{agent} on {machine}: {told}");
        }
    }
    // A crew that cannot be read, or none: refused too. And a machine that is not in the fleet.
    let unreadable = routes(Some(source.clone())).layer(Extension(CrewSource(Arc::new(|| None))));
    let (got, _) = send(
        &unreadable,
        access(true, false),
        &format!("/{online}/providers/chat"),
        Some(chat("on-online")),
    )
    .await;
    assert_eq!(got, StatusCode::FORBIDDEN);
    let (got, _) = ask(&"9".repeat(64), "on-online").await;
    assert_eq!(got, StatusCode::FORBIDDEN);
    assert_eq!(calls.lock().unwrap().chat, 0, "no provider was called");
    // Only the owner of this installation asks at all.
    let (got, _) = send(
        &app,
        access(false, false),
        &format!("/{online}/providers/chat"),
        Some(chat("on-online")),
    )
    .await;
    assert_eq!(got, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn a_person_who_came_by_the_published_address_has_the_fleet_for_the_published_address_and_no_role_more()
 {
    let root = Fixture::new();
    let source = root.source();
    let [a, b, _] = stocked(&source);
    let app = fleet_app(&source, crew_source(&[("a1", Some(a.as_str()))]));
    // The list, and a code whose address is the published one, whatever Host the request carries.
    let (status, listing) = call_hosts(
        &app,
        external_access("bob", false),
        false,
        &["studio.example"],
        "GET",
        "/",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{listing}");
    assert_eq!(listing["machines"].as_array().unwrap().len(), 3);
    let (status, issued) = call_hosts(
        &app,
        external_access("bob", false),
        false,
        &["studio.example"],
        "POST",
        "/fleet/code",
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{issued}");
    assert_eq!(issued["origin"], ORIGIN);
    let kept = source
        .read(|book| book.fleet.codes["bob"].origin.clone())
        .unwrap();
    assert_eq!(kept, ORIGIN);
    // With no address published there is none to issue for.
    let unpublished = routes(Some(source.clone()))
        .layer(Extension(Publication::new(443, None)))
        .layer(Extension(crew_source(&[])));
    let (status, _) = call(
        &unpublished,
        external_access("bob", false),
        false,
        "POST",
        "/fleet/code",
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    // An agent acting for the person, and nobody signed in, stay refused on this way in too.
    let (status, _) = call(&app, external_access("bob", false), true, "GET", "/", None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let signed_out_external = Access {
        external: true,
        ..signed_out()
    };
    let (status, _) = call(&app, signed_out_external, false, "GET", "/", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // Team members have the same rights through the published address.
    let revoke = |machine: &str| Some(json!({"machine": machine}));
    let (status, _) = call(
        &app,
        external_access("bob", false),
        false,
        "POST",
        "/fleet/revoke",
        revoke(&a),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(
        &app,
        external_access("alice", false),
        false,
        "POST",
        "/fleet/revoke",
        revoke(&a),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(
        &app,
        external_access("captain", true),
        false,
        "POST",
        "/fleet/revoke",
        revoke(&b),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

// ---- F69 step b: the door of the fleet (a computer of the fleet to the server, through `receive` and through the router) ----

/// A computer of its own: its key, and the digest of that key is its machine id.
fn computer() -> (Fixture, Shared) {
    let root = Fixture::new();
    let dir = root.source();
    (root, dir)
}
/// The server of the fleet; a poll with nothing for it is not held (the tests of the hold set it).
fn fleet_server() -> (Fixture, Shared) {
    let (root, server) = computer();
    server.set_poll_hold(std::time::Duration::ZERO);
    // phones is not there unless a test listens in its place.
    server.set_neighbour(Arc::new(|_, _| None));
    (root, server)
}
fn fleet_packet(
    machine: &Shared,
    server: &Shared,
    nonce: String,
    issued: u64,
    command: Command,
) -> Envelope {
    let packet = Packet {
        to: server.identity.id.clone(),
        origin: ORIGIN.into(),
        grant: String::new(),
        nonce,
        issued,
        command,
    };
    machine.identity.sign(REQUEST, &packet).unwrap()
}
fn fleet_wire(machine: &Shared, server: &Shared, command: Command) -> Envelope {
    fleet_packet(machine, server, nonce().unwrap(), now(), command)
}
/// The answer of the server to a signed packet: the status and the data of the receipt, which must be for that machine and that packet;
/// a packet that is not taken at all is told as its error.
async fn answer(server: &Shared, machine: &Shared, wire: Envelope) -> (u16, Value) {
    // The packet is read loosely: some of the tests send one with fields that are not allowed on purpose, and it is the server that refuses it.
    let (_, packet) = wire.verify::<Value>(REQUEST, None).unwrap();
    let sent = packet["nonce"].as_str().unwrap().to_owned();
    match server.receive(ORIGIN, wire).await {
        Ok(reply) => {
            let (from, receipt) = reply
                .verify::<Receipt>(REPLY, Some(&server.identity.id))
                .unwrap();
            assert_eq!(from, server.identity.id);
            assert_eq!(receipt.to, machine.identity.id);
            assert_eq!(receipt.nonce, sent);
            (receipt.status, receipt.data)
        }
        Err(error) => (error.0.as_u16(), error.message()),
    }
}
async fn ask(server: &Shared, machine: &Shared, command: Command) -> (u16, Value) {
    answer(server, machine, fleet_wire(machine, server, command)).await
}
fn gives(cpu: u8, ram: u8) -> protocol::Share {
    protocol::Share {
        cpu_percent: cpu,
        ram_percent: ram,
    }
}
fn host_of_computer() -> protocol::Host {
    protocol::Host {
        cpus: 8,
        mem_bytes: 16 << 30,
    }
}
fn join_as(code: &str, share: protocol::Share) -> Command {
    Command::Join {
        code: code.into(),
        name: "Studio".into(),
        share,
        host: host_of_computer(),
    }
}
fn hello() -> Command {
    Command::Hello {
        hardware: None,
        share: gives(50, 50),
        host: host_of_computer(),
        version: None,
    }
}
fn poll(phones: Option<Vec<protocol::PhoneReport>>) -> Command {
    Command::Poll {
        phones,
        holds: None,
    }
}
fn print_of(c: char) -> String {
    c.to_string().repeat(64)
}
fn reported(c: char, model: &str) -> protocol::PhoneReport {
    protocol::PhoneReport {
        hardware_key: print_of(c),
        model: model.into(),
        transport: protocol::Transport::Usb,
        status: "device".into(),
        serial_mark: None,
    }
}
/// A code of the person for their computer, got the way a person gets it: from the route, on the published address.
async fn code_of(app: &Router, person: &str) -> String {
    let (status, issued) = call_hosts(
        app,
        external_access(person, false),
        false,
        &["studio.example"],
        "POST",
        "/fleet/code",
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{issued}");
    issued["code"].as_str().unwrap().to_owned()
}
/// A computer that joined with a code of the person; its roots stay while it is held.
async fn enrolled(server: &Shared, app: &Router, person: &str) -> (Fixture, Shared, Value) {
    let (root, machine) = computer();
    let code = code_of(app, person).await;
    let (status, told) = ask(server, &machine, join_as(&code, gives(50, 50))).await;
    assert_eq!(status, 200, "{told}");
    (root, machine, told)
}
fn start_a_box(server: &Shared, crew: &CrewSource, box_id: &str, agent: &str, token: &str) {
    let snapshot = crew.read().unwrap();
    server
        .update(|book| {
            let placed = book.fleet.start_box(
                &snapshot,
                box_id,
                &fleet::Agent {
                    id: agent.into(),
                    profile_id: "prof-1".into(),
                },
                fleet::Need {
                    cores: 1.0,
                    memory_mb: 512.0,
                },
                fleet::StartSpec {
                    generation: 1,
                    image: "sha256:abc".into(),
                    bundle: "bundle-1".into(),
                    gateway_token: token.into(),
                },
            );
            assert!(matches!(placed, fleet::Placement::Run { .. }), "{placed:?}");
            Ok(())
        })
        .unwrap();
}
fn kinds_of(value: &Value) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    keys_of(value, &mut found);
    found
}
/// Nothing of a phone's system and nothing that leads to it: no serial, address, port, fingerprint, key of the project.
fn nothing_of_phones(value: &Value, prints: &[String]) {
    let found = kinds_of(value);
    for key in [
        "hardwareKey",
        "hardware_key",
        "serial",
        "ip",
        "host",
        "port",
        "address",
        "endpoint",
        "projectKey",
        "project_key",
    ] {
        assert!(!found.contains(key), "{key} in {value}");
    }
    let text = value.to_string();
    for print in prints {
        assert!(!text.contains(print), "a fingerprint in {value}");
    }
}
fn has_long_hex(text: &str) -> bool {
    text.split(|c: char| !c.is_ascii_hexdigit())
        .any(|run| run.len() >= 64)
}

#[tokio::test]
async fn a_computer_joins_with_its_own_key_and_is_told_who_owns_it_and_the_key_of_the_project_once()
{
    let (_root, server) = fleet_server();
    let app = fleet_app(&server, crew_source(&[]));
    let (_a, first, told) = enrolled(&server, &app, "alice").await;
    assert_eq!(
        kinds_of(&told),
        BTreeSet::from([
            "machineId".to_owned(),
            "owner".to_owned(),
            "projectKey".to_owned()
        ])
    );
    assert_eq!(told["machineId"], first.identity.id.as_str());
    assert_eq!(told["owner"], "alice");
    let key = told["projectKey"].as_str().unwrap().to_owned();
    assert!(key.len() >= 32);
    let (cpu, ram, owner) = server
        .read(|book| {
            let machine = &book.fleet.machines[&first.identity.id];
            (
                machine.cpu_percent,
                machine.ram_percent,
                machine.owner_id.clone(),
            )
        })
        .unwrap();
    assert_eq!((cpu, ram, owner.as_str()), (50, 50, "alice"));
    assert_eq!(server.read(|b| b.fleet.project_key.clone()).unwrap(), key);
    // The next computer, of another person, is told the same key; nobody gets another.
    let (_b, second, again) = enrolled(&server, &app, "bob").await;
    assert_eq!(again["projectKey"], key.as_str());
    assert_eq!(again["owner"], "bob");
    // The key is in the answer to a join and in no other: not in what a machine is told after it, not in what a person reads.
    let mut others = vec![
        ask(&server, &first, hello()).await.1,
        ask(&server, &first, poll(None)).await.1,
        ask(&server, &second, poll(Some(vec![reported('1', "Pixel")])))
            .await
            .1,
    ];
    for person in ["alice", "bob", "captain"] {
        let (status, listed) = call(
            &app,
            person_access(person, person == "captain"),
            false,
            "GET",
            "/",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        others.push(listed);
    }
    for value in &others {
        assert!(!value.to_string().contains(&key), "{value}");
        nothing_of_phones(value, &[print_of('1')]);
    }
    // The packet that joined is not taken again: the code is spent.
    let (_c, third) = computer();
    let code = code_of(&app, "alice").await;
    let wire = fleet_wire(&third, &server, join_as(&code, gives(50, 50)));
    assert_eq!(answer(&server, &third, wire.clone()).await.0, 200);
    assert_eq!(answer(&server, &third, wire).await.0, 403);
}

#[tokio::test]
async fn a_join_is_refused_for_a_foreign_an_expired_or_a_used_code_and_for_an_address_it_was_not_issued_for()
 {
    let (_root, server) = fleet_server();
    let app = fleet_app(&server, crew_source(&[]));
    let (_c, machine) = computer();
    let machines = || server.read(|b| b.fleet.machines.len()).unwrap();
    // A code nobody issued, and one that is not even a code.
    for code in [nonce().unwrap(), "x".repeat(43)] {
        let (status, told) = ask(&server, &machine, join_as(&code, gives(50, 50))).await;
        assert_eq!(status, 403, "{told}");
        assert!(!told.to_string().contains("projectKey"));
    }
    // A code issued for another address than the one this server is published at.
    let elsewhere = server
        .update(|book| {
            book.fleet
                .issue_code("zed", "https://other.example")
                .map(|i| i.code)
        })
        .unwrap();
    assert_eq!(
        ask(&server, &machine, join_as(&elsewhere, gives(50, 50)))
            .await
            .0,
        403
    );
    // Ended: refused, and nothing is made of it.
    let old = code_of(&app, "alice").await;
    server
        .update(|book| {
            book.fleet.codes.get_mut("alice").unwrap().expires = now();
            Ok(())
        })
        .unwrap();
    assert_eq!(
        ask(&server, &machine, join_as(&old, gives(50, 50))).await.0,
        403
    );
    assert_eq!(machines(), 0);
    assert!(
        server.read(|b| b.fleet.project_key.is_empty()).unwrap(),
        "no key is made for a join that is refused"
    );
    // Used: once, then for nobody.
    let code = code_of(&app, "alice").await;
    assert_eq!(
        ask(&server, &machine, join_as(&code, gives(50, 50)))
            .await
            .0,
        200
    );
    let (_d, other) = computer();
    assert_eq!(
        ask(&server, &other, join_as(&code, gives(50, 50))).await.0,
        403
    );
    assert_eq!(machines(), 1);
}

#[tokio::test]
async fn the_same_computer_again_is_a_conflict_and_a_bad_share_is_a_bad_request_and_neither_burns_the_code()
 {
    let (_root, server) = fleet_server();
    let app = fleet_app(&server, crew_source(&[]));
    let (_c, machine) = computer();
    let code = code_of(&app, "alice").await;
    let pending = || async {
        call(
            &app,
            person_access("alice", false),
            false,
            "GET",
            "/fleet/code",
            None,
        )
        .await
        .1["expiresAt"]
            .is_u64()
    };
    // A share out of range, a host that is nothing, a name that is not one: refused, and the code is still there for a good join.
    let bad = [
        join_as(&code, gives(9, 50)),
        join_as(&code, gives(50, 101)),
        join_as(&code, gives(0, 0)),
        Command::Join {
            code: code.clone(),
            name: String::new(),
            share: gives(50, 50),
            host: host_of_computer(),
        },
        Command::Join {
            code: code.clone(),
            name: "Studio".into(),
            share: gives(50, 50),
            host: protocol::Host {
                cpus: 0,
                mem_bytes: 1 << 30,
            },
        },
    ];
    for command in bad {
        let (status, told) = ask(&server, &machine, command).await;
        assert_eq!(status, 400, "{told}");
        assert!(pending().await, "the code is not burned by a bad request");
    }
    assert!(server.read(|b| b.fleet.machines.is_empty()).unwrap());
    assert_eq!(
        ask(&server, &machine, join_as(&code, gives(10, 100)))
            .await
            .0,
        200
    );
    assert!(!pending().await, "a good join uses it");
    // The same computer with a new code: a conflict, the code is not burned, and another computer can use it.
    let again = code_of(&app, "alice").await;
    let (status, told) = ask(&server, &machine, join_as(&again, gives(50, 50))).await;
    assert_eq!(status, 409, "{told}");
    assert!(pending().await);
    let (_d, other) = computer();
    assert_eq!(
        ask(&server, &other, join_as(&again, gives(50, 50))).await.0,
        200
    );
    assert_eq!(server.read(|b| b.fleet.machines.len()).unwrap(), 2);
}

#[tokio::test]
async fn a_packet_of_the_fleet_that_is_old_or_used_again_or_for_another_server_is_refused() {
    let (_root, server) = fleet_server();
    let app = fleet_app(&server, crew_source(&[]));
    let (_c, machine, _) = enrolled(&server, &app, "alice").await;
    for command in [hello as fn() -> Command, || poll(None)] {
        let wire = fleet_wire(&machine, &server, command());
        assert_eq!(answer(&server, &machine, wire.clone()).await.0, 200);
        assert_eq!(answer(&server, &machine, wire).await.0, 403, "used again");
    }
    // Issued a long time ago, or in the future.
    for issued in [now() - 3600, now() + 3600] {
        let wire = fleet_packet(&machine, &server, nonce().unwrap(), issued, hello());
        assert_eq!(answer(&server, &machine, wire).await.0, 403, "{issued}");
    }
    // For another server, and a nonce that is not one.
    let (_d, elsewhere) = computer();
    let wire = fleet_wire(&machine, &elsewhere, hello());
    assert_eq!(answer(&server, &machine, wire).await.0, 403);
    let wire = fleet_packet(&machine, &server, "short".into(), now(), hello());
    assert_eq!(answer(&server, &machine, wire).await.0, 403);
}

#[tokio::test]
async fn hello_and_poll_are_for_a_machine_of_the_fleet_with_a_live_record_and_nobody_else_not_even_a_stranger()
 {
    let (_root, server) = fleet_server();
    let app = fleet_app(&server, crew_source(&[]));
    // A key that never joined.
    let (_s, stranger) = computer();
    for command in [hello(), poll(None), Command::Leave] {
        let (status, told) = ask(&server, &stranger, command).await;
        assert_eq!(status, 403, "{told}");
        assert!(!told.to_string().contains("orders"));
    }
    assert!(server.read(|b| b.fleet.machines.is_empty()).unwrap());
    // A machine: hello says it is there, with what it gives now, and an answer says nothing else.
    let (_a, machine, _) = enrolled(&server, &app, "alice").await;
    let id = machine.identity.id.clone();
    server
        .update(|book| {
            book.fleet.machines.get_mut(&id).unwrap().seen = 0;
            Ok(())
        })
        .unwrap();
    let (status, told) = ask(&server, &machine, hello()).await;
    assert_eq!(
        (status, told),
        (
            200,
            json!({"online": true, "version": env!("CARGO_PKG_VERSION")})
        )
    );
    assert!(server.read(|b| online_seen(b, &id)).unwrap());
    server
        .update(|book| {
            book.fleet.machines.get_mut(&id).unwrap().seen = 0;
            Ok(())
        })
        .unwrap();
    assert_eq!(
        ask(&server, &machine, poll(None)).await,
        (200, json!({"orders": []}))
    );
    assert!(server.read(|b| online_seen(b, &id)).unwrap());
}
fn online_seen(book: &directory::Book, id: &str) -> bool {
    online(book.fleet.machines[id].seen)
}

#[tokio::test]
async fn a_revoked_machine_is_told_revoked_and_nothing_else_and_is_seen_no_more() {
    let (_root, server) = fleet_server();
    let app = fleet_app(&server, crew_source(&[]));
    let (_a, machine, _) = enrolled(&server, &app, "alice").await;
    let (_b, other, _) = enrolled(&server, &app, "bob").await;
    let id = machine.identity.id.clone();
    let phones = vec![reported('1', "Pixel")];
    assert_eq!(
        ask(&server, &machine, poll(Some(phones.clone()))).await.0,
        200
    );
    // A different member disconnects the machine and it cannot check in again.
    let (status, _) = call(
        &app,
        person_access("bob", false),
        false,
        "POST",
        "/fleet/revoke",
        Some(json!({"machine": id})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    server
        .update(|book| {
            book.fleet.machines.get_mut(&id).unwrap().seen = 0;
            Ok(())
        })
        .unwrap();
    for command in [hello(), poll(Some(phones)), poll(None)] {
        let (status, told) = ask(&server, &machine, command).await;
        assert_eq!(
            (status, &told),
            (403, &json!({"error": "revoked"})),
            "no orders, no list"
        );
    }
    assert_eq!(
        server.read(|b| b.fleet.machines[&id].seen).unwrap(),
        0,
        "a revoked machine is not seen again"
    );
    // The others are not touched.
    assert_eq!(ask(&server, &other, poll(None)).await.0, 200);
}

#[tokio::test]
async fn a_machine_that_leaves_is_revoked_from_its_own_side_and_the_fleet_shows_it() {
    let (_root, server) = fleet_server();
    let app = fleet_app(&server, crew_source(&[]));
    let (_a, machine, _) = enrolled(&server, &app, "alice").await;
    let (_b, other, _) = enrolled(&server, &app, "alice").await;
    assert_eq!(
        ask(&server, &machine, Command::Leave).await,
        (200, json!({"ok": true}))
    );
    assert_eq!(
        ask(&server, &machine, poll(None)).await,
        (403, json!({"error": "revoked"}))
    );
    assert_eq!(ask(&server, &machine, Command::Leave).await.0, 403);
    let (_, listed) = call(&app, person_access("alice", false), false, "GET", "/", None).await;
    let revoked = |id: &str| {
        listed["machines"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["id"] == id)
            .unwrap()["revoked"]
            .clone()
    };
    assert_eq!(revoked(&machine.identity.id), true);
    assert_eq!(revoked(&other.identity.id), false);
    assert_eq!(ask(&server, &other, poll(None)).await.0, 200);
}

#[tokio::test]
async fn a_poll_gives_the_orders_of_a_box_only_to_the_machine_the_crew_names_for_its_agent_and_once()
 {
    let (_root, server) = fleet_server();
    let app = fleet_app(&server, crew_source(&[]));
    let (_a, first, _) = enrolled(&server, &app, "alice").await;
    let (_b, second, _) = enrolled(&server, &app, "alice").await;
    let (one, two) = (first.identity.id.clone(), second.identity.id.clone());
    let crew = crew_source(&[("a1", Some(one.as_str())), ("a2", Some(two.as_str()))]);
    server.set_crew(crew.clone());
    start_a_box(&server, &crew, "b1", "a1", "tok-1");
    // The other machine polls and finds nothing; the machine of the agent finds the start, once.
    assert_eq!(
        ask(&server, &second, poll(None)).await,
        (200, json!({"orders": []}))
    );
    let (status, told) = ask(&server, &first, poll(None)).await;
    assert_eq!(status, 200, "{told}");
    let orders = told["orders"].as_array().unwrap();
    assert_eq!(orders.len(), 1, "{told}");
    let start = &orders[0];
    assert_eq!(start["op"], "box.start");
    assert_eq!(
        (
            start["machineId"].as_str(),
            start["box"].as_str(),
            start["agent"].as_str(),
            start["gatewayToken"].as_str()
        ),
        (Some(one.as_str()), Some("b1"), Some("a1"), Some("tok-1"))
    );
    assert!(start["order"].as_str().is_some_and(|id| !id.is_empty()));
    assert!(start["cpus"].as_f64().unwrap() > 0.0 && start["memoryBytes"].as_u64().unwrap() > 0);
    nothing_of_phones(&told, &[]);
    assert_eq!(
        ask(&server, &first, poll(None)).await.1,
        json!({"orders": []})
    );
    // A stop and a status ask go the same way: to the machine of the box and to nobody else.
    let (stop, status_order) = server
        .update(|book| {
            let snapshot = crew.read().unwrap();
            Ok((
                book.fleet.stop_box(&snapshot, "b1", "done")?,
                book.fleet.status_box(&snapshot, "b1")?,
            ))
        })
        .unwrap();
    assert_eq!(
        ask(&server, &second, poll(None)).await.1,
        json!({"orders": []})
    );
    let told = ask(&server, &first, poll(None)).await.1;
    let ids: Vec<_> = told["orders"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| (o["op"].as_str().unwrap(), o["order"].as_str().unwrap()))
        .collect();
    assert_eq!(
        ids,
        [
            ("box.stop", stop.as_str()),
            ("box.status", status_order.as_str())
        ]
    );
    assert_eq!(told["orders"][0]["reason"], "done");
    // The crew puts the agent on the other machine: no order for the box of the first goes to either (the box stays where it was booked).
    start_a_box(&server, &crew, "b2", "a2", "tok-2");
    let moved = crew_source(&[("a1", Some(two.as_str())), ("a2", Some(two.as_str()))]);
    server.set_crew(moved.clone());
    let refused = server.update(|book| book.fleet.stop_box(&moved.read().unwrap(), "b1", "done"));
    assert_eq!(refused.err().map(|e| e.0.as_u16()), Some(403));
    assert_eq!(
        ask(&server, &first, poll(None)).await.1,
        json!({"orders": []})
    );
    let told = ask(&server, &second, poll(None)).await.1;
    assert_eq!(
        told["orders"].as_array().unwrap().len(),
        1,
        "only the box of its own agent: {told}"
    );
    assert_eq!(told["orders"][0]["box"], "b2");
}

#[tokio::test]
async fn a_poll_with_nothing_for_it_is_held_and_let_go_at_once_when_an_order_comes() {
    let (_root, server) = fleet_server();
    let app = fleet_app(&server, crew_source(&[]));
    let (_a, machine, _) = enrolled(&server, &app, "alice").await;
    let id = machine.identity.id.clone();
    let crew = crew_source(&[("a1", Some(id.as_str()))]);
    server.set_crew(crew.clone());
    server.set_poll_hold(std::time::Duration::from_millis(400));
    let began = std::time::Instant::now();
    assert_eq!(
        ask(&server, &machine, poll(None)).await,
        (200, json!({"orders": []}))
    );
    let held = began.elapsed();
    assert!(
        held >= std::time::Duration::from_millis(350),
        "held for {held:?}"
    );
    assert!(
        held < std::time::Duration::from_secs(3),
        "held for {held:?}"
    );
    // With a long hold, an order that comes in the meantime is given as it comes, not at the end of the hold.
    server.set_poll_hold(std::time::Duration::from_secs(10));
    let later = server.clone();
    let adder = tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        start_a_box(&later, &crew, "b1", "a1", "tok-1");
    });
    let began = std::time::Instant::now();
    let (status, told) = ask(&server, &machine, poll(None)).await;
    adder.await.unwrap();
    assert_eq!(status, 200, "{told}");
    assert_eq!(told["orders"].as_array().unwrap().len(), 1, "{told}");
    assert!(
        began.elapsed() < std::time::Duration::from_secs(5),
        "{:?}",
        began.elapsed()
    );
}

#[tokio::test]
async fn a_list_of_phones_that_is_too_long_or_has_a_serial_or_an_address_in_it_is_refused_and_changes_nothing()
 {
    let (_root, server) = fleet_server();
    let app = fleet_app(&server, crew_source(&[]));
    let (_a, machine, _) = enrolled(&server, &app, "alice").await;
    let kept = || kept_fleet(&server);
    assert_eq!(
        ask(&server, &machine, poll(Some(vec![reported('1', "Pixel")])))
            .await
            .0,
        200
    );
    // A list that is well formed is taken and nothing of it is kept: the book is what it was, and holds no fingerprint.
    let before = kept();
    assert!(!before.contains(&print_of('1')));
    let many: Vec<_> = (0..33)
        .map(|n| protocol::PhoneReport {
            hardware_key: format!("{n:064x}"),
            model: format!("P{n}"),
            transport: protocol::Transport::Wifi,
            status: "device".into(),
            serial_mark: None,
        })
        .collect();
    assert_eq!(ask(&server, &machine, poll(Some(many))).await.0, 400);
    let not_a_print = protocol::PhoneReport {
        hardware_key: "R58M1234567".into(),
        ..reported('1', "Pixel")
    };
    assert_eq!(
        ask(&server, &machine, poll(Some(vec![not_a_print])))
            .await
            .0,
        400
    );
    assert_eq!(kept(), before, "a refusal changes nothing in the book");
    // Fields that are not in the message are not taken: a serial, an address, a port, however they are named.
    let server_id = server.identity.id.clone();
    for extra in [
        json!({"serial": "R58M1234567"}),
        json!({"ip": "192.168.1.20"}),
        json!({"endpoint": "192.168.1.20:5555"}),
        json!({"port": 5555}),
        json!({"host": "pixel.local"}),
    ] {
        let mut entry = json!({"hardwareKey": print_of('3'), "model": "Pixel", "transport": "usb", "status": "device"});
        entry
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let packet = json!({
            "to": server_id, "origin": ORIGIN, "grant": "", "nonce": nonce().unwrap(), "issued": now(),
            "command": {"op": "poll", "phones": [entry]}
        });
        let wire = machine.identity.sign(REQUEST, &packet).unwrap();
        let (status, told) = answer(&server, &machine, wire).await;
        assert_eq!(status, 400, "{extra}: {told}");
    }
    assert_eq!(kept(), before, "a refusal changes nothing in the book");
    // An older machine that does not tell its phones at all is still taken.
    assert_eq!(ask(&server, &machine, poll(None)).await.0, 200);
}

#[tokio::test]
async fn the_fingerprint_of_a_phone_has_no_route_for_a_member_to_ask_and_the_list_of_phones_is_not_here()
 {
    let (_root, server) = fleet_server();
    let app = fleet_app(&server, crew_source(&[]));
    let (_a, machine, _) = enrolled(&server, &app, "alice").await;
    ask(&server, &machine, poll(Some(vec![reported('1', "Pixel")]))).await;
    let paths = [
        "/hardware-key",
        "/hardwareKey",
        "/hardware_key",
        "/fleet/hardware-key",
        "/fleet/hardwareKey",
        "/fleet/hardware_key",
        "/fleet/phone/hardware-key",
        "/fleet/phones",
        "/phones",
    ];
    let ask_for = json!({"manufacturer": "Samsung", "serial": "R58M1234567"});
    for path in paths {
        for (method, body) in [("GET", None), ("POST", Some(ask_for.clone()))] {
            for person in [
                person_access("alice", false),
                external_access("alice", false),
                person_access("captain", true),
            ] {
                let (status, told) = call(&app, person, false, method, path, body.clone()).await;
                assert!(
                    status == StatusCode::NOT_FOUND || status == StatusCode::METHOD_NOT_ALLOWED,
                    "{method} {path}: {status}"
                );
                assert!(!has_long_hex(&told.to_string()), "{method} {path}: {told}");
            }
        }
    }
}

/// Two machines of alice; the agent a1 is on the first and has a box b1 there; the second has the agent a2.
struct Boxed {
    _roots: [Fixture; 3],
    server: Shared,
    first: Shared,
    second: Shared,
    crew: CrewSource,
    /// The order that started b1 and the one that stops it, both given to the first.
    start: String,
    stop: String,
}
async fn boxed() -> Boxed {
    let (root, server) = fleet_server();
    let app = fleet_app(&server, crew_source(&[]));
    let (a, first, _) = enrolled(&server, &app, "alice").await;
    let (b, second, _) = enrolled(&server, &app, "alice").await;
    let (one, two) = (first.identity.id.clone(), second.identity.id.clone());
    let crew = crew_source(&[("a1", Some(one.as_str())), ("a2", Some(two.as_str()))]);
    server.set_crew(crew.clone());
    start_a_box(&server, &crew, "b1", "a1", "tok-1");
    let orders = ask(&server, &first, poll(None)).await.1;
    let start = orders["orders"][0]["order"].as_str().unwrap().to_owned();
    let stop = server
        .update(|book| book.fleet.stop_box(&crew.read().unwrap(), "b1", "done"))
        .unwrap();
    ask(&server, &first, poll(None)).await;
    Boxed {
        _roots: [root, a, b],
        server,
        first,
        second,
        crew,
        start,
        stop,
    }
}

fn still_given(b: &Boxed, order: &str) -> bool {
    b.server
        .read(|book| book.fleet.given.contains_key(order))
        .unwrap()
}
fn still_booked(b: &Boxed) -> bool {
    b.server
        .read(|book| book.fleet.boxes.contains_key("b1"))
        .unwrap()
}
/// The ways a machine can ask for a box that is not its own: the crew gives the agent to the other machine, takes it from the crew,
/// or makes it a person; nothing of the three is known to the machine that holds the box.
fn crews_without_the_binding(b: &Boxed) -> Vec<(&'static str, CrewSource)> {
    let two = b.second.identity.id.clone();
    vec![
        (
            "moved to the other machine",
            crew_source(&[("a1", Some(two.as_str())), ("a2", Some(two.as_str()))]),
        ),
        (
            "no longer in the crew",
            crew_source(&[("a2", Some(two.as_str()))]),
        ),
        (
            "on this installation",
            crew_source(&[("a1", None), ("a2", Some(two.as_str()))]),
        ),
        ("a person now", {
            let mut snapshot = crew_source(&[("a2", Some(two.as_str()))]).read().unwrap();
            snapshot
                .members
                .push(json!({"id":"a1","name":"Mira","role":"Owner","kind":"human"}));
            CrewSource(Arc::new(move || Some(snapshot.clone())))
        }),
    ]
}

#[tokio::test]
async fn an_output_is_refused_for_a_box_that_is_not_this_machines_before_it_is_told_that_output_is_not_connected()
 {
    let b = boxed().await;
    let say = |text: &str| Command::Output {
        r#box: "b1".into(),
        data: text.into(),
    };
    // Another machine; a box nobody booked; the agent no longer bound to this machine, whatever the crew says now.
    assert_eq!(
        ask(&b.server, &b.second, say("x")).await,
        (403, json!({"error": "denied"}))
    );
    let ghost = Command::Output {
        r#box: "ghost".into(),
        data: "x".into(),
    };
    assert_eq!(ask(&b.server, &b.first, ghost).await.0, 403);
    for (why, crew) in crews_without_the_binding(&b) {
        b.server.set_crew(crew);
        assert_eq!(ask(&b.server, &b.first, say("x")).await.0, 403, "{why}");
    }
    // No crew to read at all: the same, it is not a reason to let anything through.
    b.server.set_crew(CrewSource(Arc::new(|| None)));
    assert_eq!(ask(&b.server, &b.first, say("x")).await.0, 403);
    assert!(still_booked(&b));
    // Its own box, bound: the rule is passed, and there is nothing yet that reads what a box prints, so it is said and nothing is kept.
    b.server.set_crew(b.crew.clone());
    assert_eq!(
        ask(&b.server, &b.first, say("hello")).await,
        (503, json!({"error": "output-not-connected"}))
    );
    // At most `MAX_BYTES` at a time, and only after the box is known to be its own.
    let big = "x".repeat(fleet::MAX_BYTES + 1);
    let at = |text: &str| Command::Output {
        r#box: "b1".into(),
        data: text.into(),
    };
    assert_eq!(ask(&b.server, &b.first, at(&big)).await.0, 400);
    assert_eq!(
        ask(&b.server, &b.second, at(&big)).await.0,
        403,
        "not its box: refused before the size is looked at"
    );
    assert_eq!(
        ask(&b.server, &b.first, at(&"x".repeat(fleet::MAX_BYTES)))
            .await
            .0,
        503
    );
}

#[tokio::test]
async fn a_model_call_is_let_through_the_rule_of_the_box_first_and_then_told_that_the_gateway_is_not_connected()
 {
    let b = boxed().await;
    // A gateway that is not connected is put here: the whole build has `relay_model` of `shared/providers`, which answers for itself.
    let (relay, _) = relay_saying(Err(fleet::NoRuntime));
    b.server.set_relay(relay);
    let call_for = |box_id: &str, token: &str| Command::Model {
        r#box: box_id.into(),
        token: token.into(),
        ask: "a".into(),
        offset: 0,
        data: "e30=".into(),
        done: true,
    };
    // Not this machine's box, with the right token: the rule of the box comes before the gateway, so it is a refusal and not «not connected».
    assert_eq!(
        ask(&b.server, &b.second, call_for("b1", "tok-1")).await,
        (403, json!({"error": "denied"}))
    );
    assert_eq!(
        ask(&b.server, &b.first, call_for("ghost", "tok-1")).await.0,
        403
    );
    for (why, crew) in crews_without_the_binding(&b) {
        b.server.set_crew(crew);
        assert_eq!(
            ask(&b.server, &b.first, call_for("b1", "tok-1")).await.0,
            403,
            "{why}"
        );
    }
    b.server.set_crew(CrewSource(Arc::new(|| None)));
    assert_eq!(
        ask(&b.server, &b.first, call_for("b1", "tok-1")).await.0,
        403
    );
    b.server.set_crew(b.crew.clone());
    // Its own box, bound, but not the token of that box (or none): the same refusal.
    for token in ["tok-2", "", "tok-1 "] {
        assert_eq!(
            ask(&b.server, &b.first, call_for("b1", token)).await.0,
            403,
            "{token:?}"
        );
    }
    // Everything agrees: the model is asked for, and there is no gateway to answer: said so, as for a call of an agent (`runtime-not-ready`;
    // it was `gateway-not-connected` before 4C.2).
    let (status, told) = ask(&b.server, &b.first, call_for("b1", "tok-1")).await;
    assert_eq!((status, told), (503, json!({"error": "runtime-not-ready"})));
    // The token goes with the box: after its stop is answered nothing is let to the gateway, not even this answer.
    assert_eq!(
        ask(
            &b.server,
            &b.first,
            Command::Reply {
                order: b.stop.clone(),
                status: "ok".into(),
                data: json!({})
            }
        )
        .await
        .0,
        200
    );
    assert_eq!(
        ask(&b.server, &b.first, call_for("b1", "tok-1")).await.0,
        403
    );
}

#[tokio::test]
async fn a_reply_is_taken_only_from_the_machine_that_was_given_the_order_for_an_agent_still_bound_to_it()
 {
    let b = boxed().await;
    let reply = |order: &str| Command::Reply {
        order: order.into(),
        status: "ok".into(),
        data: json!({}),
    };
    // Another machine answering the order of the first; an order nobody gave.
    assert_eq!(
        ask(&b.server, &b.second, reply(&b.stop)).await,
        (403, json!({"error": "denied"}))
    );
    assert_eq!(ask(&b.server, &b.first, reply("never-given")).await.0, 403);
    assert_eq!(ask(&b.server, &b.second, reply(&b.start)).await.0, 403);
    for (why, crew) in crews_without_the_binding(&b) {
        b.server.set_crew(crew);
        assert_eq!(
            ask(&b.server, &b.first, reply(&b.stop)).await.0,
            403,
            "{why}"
        );
    }
    b.server.set_crew(CrewSource(Arc::new(|| None)));
    assert_eq!(ask(&b.server, &b.first, reply(&b.stop)).await.0, 403);
    // Nothing was done: the box is booked, the orders wait for their answers.
    assert!(still_booked(&b));
    assert!(still_given(&b, &b.stop) && still_given(&b, &b.start));
    // Its own: taken; a start leaves the box booked, a stop gives its room back; an order is answered once.
    b.server.set_crew(b.crew.clone());
    assert_eq!(
        ask(&b.server, &b.first, reply(&b.start)).await,
        (200, json!({"ok": true}))
    );
    assert!(still_booked(&b) && !still_given(&b, &b.start));
    assert_eq!(ask(&b.server, &b.first, reply(&b.stop)).await.0, 200);
    assert!(!still_booked(&b) && !still_given(&b, &b.stop));
    assert_eq!(ask(&b.server, &b.first, reply(&b.stop)).await.0, 403);
}

fn owner_app(source: &Shared, port: &Port, publication: &Publication) -> Router {
    routes(Some(source.clone()))
        .layer(Extension(port.clone()))
        .layer(Extension(publication.clone()))
}

#[tokio::test]
async fn the_door_of_the_internet_takes_a_join_and_the_polls_after_it_only_with_the_headers_of_a_machine()
 {
    let (_root, server) = fleet_server();
    let app = fleet_app(&server, crew_source(&[]));
    let (_c, machine) = computer();
    let code = code_of(&app, "alice").await;
    let (port, _) = providers();
    let door = owner_app(&server, &port, &Publication::new(443, Some(ORIGIN.into())));
    let send = |wire: Envelope,
                external: bool,
                host: &str,
                marker: &str,
                extra: Option<axum::http::HeaderName>| {
        let mut req = Request::post("/inbound")
            .header(header::HOST, host)
            .header(header::CONTENT_TYPE, "application/json")
            .header("x-hornhoof", marker);
        if let Some(key) = extra {
            req = req.header(key, "unexpected");
        }
        let door = door.clone().layer(Extension(access(false, external)));
        let req = req
            .body(Body::from(serde_json::to_vec(&wire).unwrap()))
            .unwrap();
        async move {
            let response = door.oneshot(req).await.unwrap();
            let status = response.status();
            (
                status,
                to_bytes(response.into_body(), 64 * 1024).await.unwrap(),
            )
        }
    };
    let join = || fleet_wire(&machine, &server, join_as(&code, gives(50, 50)));
    let host = "studio.example";
    // A join that does not come by the published address, or without the marker, or with a cookie or an origin, is refused and spends nothing.
    assert_eq!(send(join(), false, host, "machine/1", None).await.0, 403);
    assert_eq!(
        send(join(), true, "other.example", "machine/1", None)
            .await
            .0,
        403
    );
    assert_eq!(send(join(), true, host, "bridge", None).await.0, 403);
    assert_eq!(
        send(join(), true, host, "machine/1", Some(header::COOKIE))
            .await
            .0,
        403
    );
    assert_eq!(
        send(join(), true, host, "machine/1", Some(header::ORIGIN))
            .await
            .0,
        403
    );
    assert!(server.read(|b| b.fleet.machines.is_empty()).unwrap());
    let (status, body) = send(join(), true, host, "machine/1", None).await;
    assert_eq!(status, 200);
    let reply: Envelope = serde_json::from_slice(&body).unwrap();
    let (from, receipt) = reply
        .verify::<Receipt>(REPLY, Some(&server.identity.id))
        .unwrap();
    assert_eq!(
        (from, receipt.status, receipt.to),
        (server.identity.id.clone(), 200, machine.identity.id.clone())
    );
    assert_eq!(receipt.data["machineId"], machine.identity.id.as_str());
    // Then the same door takes its polls, and no other door does.
    let poll_wire = || fleet_wire(&machine, &server, poll(None));
    assert_eq!(
        send(poll_wire(), false, host, "machine/1", None).await.0,
        403
    );
    let (status, body) = send(poll_wire(), true, host, "machine/1", None).await;
    assert_eq!(status, 200);
    let reply: Envelope = serde_json::from_slice(&body).unwrap();
    let (_, receipt) = reply
        .verify::<Receipt>(REPLY, Some(&server.identity.id))
        .unwrap();
    assert_eq!((receipt.status, receipt.data), (200, json!({"orders": []})));
}

#[tokio::test]
async fn the_fields_that_are_not_on_the_wire_yet_are_refused_with_a_bad_request() {
    // Decision on the wire of step b: a field comes with the step that reads it. Until then a message that carries it is not taken.
    let (_root, server) = fleet_server();
    let app = fleet_app(&server, crew_source(&[]));
    let (_a, machine, _) = enrolled(&server, &app, "alice").await;
    let code = code_of(&app, "alice").await;
    let load =
        json!({"cpus": 8, "load1": 0.5, "memFree": 1, "memTotal": 2, "boxes": 0, "disk": null});
    let share = json!({"cpuPercent": 50, "ramPercent": 50});
    let host = json!({"cpus": 8, "memBytes": 17179869184u64});
    let caps = json!({"boxes": true, "phones": true, "phoneList": true});
    let phone = |transport: &str, status: &str| json!({"hardwareKey": print_of('1'), "model": "Pixel", "transport": transport, "status": status});
    let cases = [
        (
            "join with a build",
            json!({"op": "join", "code": code, "name": "Studio", "share": share, "host": host, "build": "1"}),
        ),
        (
            "hello with a build",
            json!({"op": "hello", "build": "1", "share": share, "host": host}),
        ),
        (
            "hello with caps",
            json!({"op": "hello", "share": share, "host": host, "caps": caps}),
        ),
        ("poll with a load", json!({"op": "poll", "load": load})),
        (
            "poll with a phone on a transport that is not usb or wifi",
            json!({"op": "poll", "phones": [phone("bluetooth", "device")]}),
        ),
        (
            "poll with a phone whose status is not of the set",
            json!({"op": "poll", "phones": [phone("usb", "weird")]}),
        ),
        (
            "poll with a status that is not adb's («ready»)",
            json!({"op": "poll", "phones": [phone("usb", "ready")]}),
        ),
        (
            "poll with the status the server alone says",
            json!({"op": "poll", "phones": [phone("wifi", "conflict")]}),
        ),
        (
            "model with a request",
            json!({"op": "model", "box": "b1", "token": "t", "ask": "a", "request": {}}),
        ),
    ];
    for (what, command) in cases {
        let packet = json!({
            "to": server.identity.id, "origin": ORIGIN, "grant": "", "nonce": nonce().unwrap(), "issued": now(),
            "command": command
        });
        let wire = machine.identity.sign(REQUEST, &packet).unwrap();
        let (status, told) = answer(&server, &machine, wire).await;
        assert_eq!(status, 400, "{what}: {told}");
    }
    // Nothing was done by any of them: the code is still there to use.
    assert!(
        server
            .read(|b| b.fleet.codes.contains_key("alice"))
            .unwrap()
    );
}

// The door of the machines: its tests are in door_tests.rs, in this module (an inline module has no directory for #[path]).
include!("door_tests.rs");

// What other slices may ask of the fleet (`contract/operations.json`): its tests are in lookup_tests.rs, in this module.
include!("lookup_tests.rs");
include!("client_tests.rs");
include!("call_tests.rs");
include!("owner_tests.rs");
include!("model_tests.rs");
include!("task_tests.rs");
include!("fetch_tests.rs");
include!("package_tests.rs");
include!("machine_tests.rs");
include!("workspace_tests.rs");
include!("phones_tests.rs");
include!("acts_tests.rs");
include!("frames_tests.rs");
include!("sizes_tests.rs");
include!("neighbour_tests.rs");
include!("orders_tests.rs");
include!("queue_tests.rs");
include!("letters_tests.rs");
include!("files_tests.rs");
include!("published_door_tests.rs");
include!("door_port_tests.rs");
include!("door_join_tests.rs");
include!("door_waits_tests.rs");

// ---- F69: opening the terminal of an agent on a machine of the fleet starts its line there ----

/// A request of one of the actions on a lane's terminal or history.
fn session_body(action: &str, agent: &str) -> Value {
    let mut body = json!({"action":action,"expectedProfile":"main","agentId":agent});
    let extra = match action {
        "attach" => json!({"cols":80,"rows":24}),
        "read" => json!({"connectionId":"view1","cursor":1}),
        "history" => json!({}),
        other => unreachable!("{other}"),
    };
    body.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    body
}

#[test]
fn an_attach_may_ask_the_other_computer_to_start_the_line() {
    let with = |action: &str, start: Value| {
        let mut body = session_body(action, "mine");
        body["start"] = start;
        delegation::validate("session", &body)
    };
    assert_eq!(with("attach", json!(true)), Ok(()));
    assert!(with("attach", json!(false)).is_err());
    assert!(with("read", json!(true)).is_err());
}

#[tokio::test]
async fn the_card_reads_what_an_agent_on_a_machine_of_the_fleet_runs_with() {
    let root = Fixture::new();
    let source = root.source();
    let (port, calls) = providers();
    source.set_port(port);
    let body = json!({"action":"facts","expectedProfile":"main","agentId":"mine"});
    let told = source
        .fleet_provider("server", "session", body.clone())
        .await
        .unwrap();
    assert_eq!(
        told,
        json!({"model":"Gemini Neon","effort":"high","modelSource":"cli-cached","effortSource":"cli-cached",
            "via":"status-line","confirmedAt":5})
    );
    assert_eq!(
        calls.lock().unwrap().bodies[0]["agentId"],
        delegation::local_id("server", delegation::FLEET, "main", "mine")
    );
    // A paired machine is still refused, and so is a field the action does not have.
    assert!(delegation::validate("session", &body).is_err());
    let mut more = body;
    more["cols"] = json!(80);
    assert!(delegation::validate_for("session", &more, true).is_err());
}

#[tokio::test]
async fn opening_there_names_the_assigned_model_and_a_computer_without_start_is_asked_without_it() {
    let mut crew = crew_source(&[]).read().unwrap();
    crew.members = vec![json!({"id":"mine","model":"opus","effort":"auto"})];
    let asked = Arc::new(Mutex::new(Vec::new()));
    // A computer not updated yet: the whole call is refused for the field it does not know.
    let old = |body: Value| {
        asked.lock().unwrap().push(body.clone());
        let status = match body.get("start") {
            Some(_) => StatusCode::FORBIDDEN,
            None => StatusCode::OK,
        };
        async move { Ok((status, Json(json!({"state":"no-lane"})))) }
    };
    let body = json!({"action":"attach","start":true,"agentId":"mine"});
    let (status, _) = ask_to_open(&crew, "mine", false, body, old).await.unwrap();
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        *asked.lock().unwrap(),
        [
            json!({"action":"attach","start":true,"agentId":"mine","model":"opus"}),
            json!({"action":"attach","agentId":"mine"}),
        ]
    );
}

#[tokio::test]
async fn the_first_officers_terminal_opens_there_at_its_level_unless_a_person_chose_one() {
    for (chosen, sent) in [("auto", "xhigh"), ("high", "high")] {
        let mut crew = crew_source(&[]).read().unwrap();
        crew.members = vec![json!({"id":"mine","effort":chosen})];
        let asked = Arc::new(Mutex::new(Value::Null));
        let computer = |body: Value| {
            *asked.lock().unwrap() = body;
            async move { Ok((StatusCode::OK, Json(json!({})))) }
        };
        let body = json!({"action":"attach","start":true,"agentId":"mine"});
        let (status, _) = ask_to_open(&crew, "mine", true, body, computer)
            .await
            .unwrap();
        assert_eq!(status, StatusCode::OK);
        assert_eq!(asked.lock().unwrap()["effort"], sent);
    }
}

/// A ship where no crew is saved yet has an empty one, so a joined computer's reply is taken; a crew that cannot be
/// read still lets nothing through.
#[test]
fn a_ship_without_a_crew_has_an_empty_one() {
    let dir = std::env::temp_dir().join(format!("machines-no-crew-{}", nonce().unwrap()));
    let store = app_platform::storage::Store::new(dir.clone(), 1024 * 1024);
    let read = || store.scoped(|| CrewSource::platform().read());
    let crew = read().expect("no crew yet is an empty crew");
    assert!(crew.members.is_empty() && crew.subscriptions.is_empty());
    fs::create_dir_all(dir.join("state")).unwrap();
    fs::write(dir.join("state/project.json"), "{").unwrap();
    assert!(read().is_none(), "a crew that cannot be read is not empty");
    fs::remove_dir_all(dir).unwrap();
}

/// F69: a turn that waits for the owner on a joined computer (no sign-in, terms, trust, an unknown screen)
/// reaches the ship as that, not as «the agent is busy».
#[tokio::test]
async fn what_a_computer_waits_for_from_the_owner_keeps_its_name() {
    for kind in ["login", "terms", "trust", "other"] {
        let providers = Router::new().fallback(move || async move {
            let body = json!({"error": "owner_action_required", "kind": kind});
            (StatusCode::CONFLICT, Json(body)).into_response()
        });
        let told = policy::invoke(&Port::unchecked(providers), "chat", Some(json!({})))
            .await
            .unwrap_err();
        assert_eq!(
            told.message(),
            json!({"error": "owner_action_required", "kind": kind})
        );
    }
}

/// F94: a download that failed on a joined computer reaches the ship's screen as that, not as «the provider is gone».
#[tokio::test]
async fn a_failed_download_of_the_provider_program_keeps_its_name() {
    let providers = Router::new().fallback(|| async {
        (
            StatusCode::BAD_GATEWAY,
            Json(json!({"error":"words","code":"client_update_integrity"})),
        )
            .into_response()
    });
    let told = policy::invoke(&Port::unchecked(providers), "login", Some(json!({})))
        .await
        .unwrap_err();
    assert_eq!(
        told.message(),
        json!({"error":"client_update_download","code":"client_update_download"})
    );
}
