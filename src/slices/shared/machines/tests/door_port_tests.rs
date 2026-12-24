// ---- The door is a port of the platform that the host gives this slice; a machine whose line has a print speaks to the door by it alone ----

use app_platform::ports::door::{
    Ask, Config as DoorConfig, DoorPort, Handler as DoorHandler, Later, MAX_ANSWER, MAX_BODY,
    OpenDoor, Refusal, Unsent,
};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

const DOOR_BIND: &str = "192.168.1.10";
const DOOR_ORIGIN: &str = "https://192.168.1.10:47100";
fn print_of_door() -> String {
    "ab".repeat(32)
}

/// One request a machine handed to the port: where to, the print it pins, its term in seconds and the command in it.
#[derive(Clone, Debug)]
struct Handed {
    origin: String,
    print: String,
    within: u64,
    op: String,
}
type HandedLog = Arc<Mutex<Vec<Handed>>>;
type DoorSaid = std::result::Result<(StatusCode, axum::body::Bytes), Unsent>;
/// What the port does with the body of a request.
type Answering = Arc<dyn Fn(axum::body::Bytes) -> Later<'static, DoorSaid> + Send + Sync>;

/// The port as a test has it: it opens no connection. The limits of the port are kept, so that what would not pass does not pass here.
struct FakeDoorPort {
    handed: HandedLog,
    answer: Answering,
}
impl DoorPort for FakeDoorPort {
    fn start(
        &self,
        _: DoorConfig,
        _: DoorHandler,
    ) -> Later<'_, std::result::Result<Box<dyn OpenDoor>, Refusal>> {
        Box::pin(async { Err(Refusal::Invalid("this port starts no door")) })
    }
    fn fingerprint(&self, _: &[u8]) -> std::result::Result<String, Refusal> {
        Ok(print_of_door())
    }
    fn send(&self, ask: Ask) -> Later<'_, DoorSaid> {
        if ask.body.len() > MAX_BODY {
            return Box::pin(async { Err(Unsent::Invalid("body")) });
        }
        let op = serde_json::from_slice::<Envelope>(&ask.body)
            .ok()
            .and_then(|wire| wire.verify::<Value>(REQUEST, None).ok())
            .and_then(|(_, packet)| packet["command"]["op"].as_str().map(str::to_owned))
            .unwrap_or_default();
        self.handed.lock().unwrap().push(Handed {
            origin: ask.origin,
            print: ask.print,
            within: ask.within.as_secs(),
            op,
        });
        let answered = (self.answer)(ask.body);
        Box::pin(async move {
            match answered.await {
                Ok((_, bytes)) if bytes.len() > MAX_ANSWER => Err(Unsent::TooLarge),
                other => other,
            }
        })
    }
}
fn port_that(handed: &HandedLog, answer: Answering) -> Option<Arc<dyn DoorPort>> {
    Some(Arc::new(FakeDoorPort {
        handed: handed.clone(),
        answer,
    }))
}
/// Every request gets the same nothing.
fn never_sent(why: Unsent) -> Answering {
    Arc::new(move |_| Box::pin(async move { Err(why) }))
}
/// Every request gets this status and body.
fn door_says(status: u16, body: Value) -> Answering {
    Arc::new(move |_| {
        let said = (
            StatusCode::from_u16(status).unwrap(),
            axum::body::Bytes::from(body.to_string()),
        );
        Box::pin(async move { Ok(said) })
    })
}
/// The server's door takes the request, as its listener would hand it over; the packet is kept as the server read it.
fn into_the_door(server: &Shared, sent: &Kept) -> Answering {
    let (server, sent) = (server.clone(), sent.clone());
    Arc::new(move |body: axum::body::Bytes| {
        let (server, sent) = (server.clone(), sent.clone());
        Box::pin(async move {
            let wire: Envelope = serde_json::from_slice(&body).unwrap();
            let (_, packet) = wire.verify::<Value>(REQUEST, None).unwrap();
            sent.lock().unwrap().push(packet);
            Ok(server.door_handle(body).await)
        })
    })
}
/// The transport of the published address, counted: it reaches nothing.
fn counted_https(count: &Arc<AtomicUsize>) -> transport::Transport {
    let count = count.clone();
    Arc::new(move |_, _, _| {
        count.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Err(Error::UNREACHABLE) })
    })
}
/// The book of the server says its door is on at a private address. Nothing listens there: the port of the machine is the test's.
fn door_chosen(server: &Shared) {
    server
        .update(|book| {
            book.fleet.door = door::Choice {
                enabled: true,
                bind: DOOR_BIND.into(),
                cidr: "192.168.1.0/24".into(),
                port: 47100,
            };
            Ok(())
        })
        .unwrap();
}
fn door_code(server: &Shared) -> String {
    server
        .update(|book| Ok(book.fleet.issue_code("alice", DOOR_ORIGIN)?.code))
        .unwrap()
}
fn door_line(server: &Shared, origin: &str, code: &str) -> String {
    format!(
        "{origin} {} {code} {} 50 25",
        server.identity.id,
        print_of_door()
    )
}
/// The host's source of this line; `used` is set when the slice says it is used up.
fn line_once(line: String, used: &Arc<AtomicBool>) -> client::JoinSource {
    let used = used.clone();
    client::JoinSource {
        used: Arc::new(move || used.store(true, Ordering::SeqCst)),
        ..source_of(Some(line), &reads())
    }
}
/// A computer that has not joined, with this transport of the published address.
fn lone_computer(root: &Fixture, https: transport::Transport) -> Shared {
    let machine = Directory::open(&root.own(), https).unwrap();
    machine.set_neighbour(Arc::new(|_, _| None));
    machine
}

/// The fleet of `afleet`, joined by a line with a print: the machine reaches the server through the port and by nothing else.
struct DoorFleet {
    af: Afleet,
    https: Arc<AtomicUsize>,
    handed: HandedLog,
}
async fn door_afleet(port: Option<Port>) -> DoorFleet {
    let (server_root, server) = fleet_server();
    door_chosen(&server);
    let (root, sent) = (Fixture::new(), Kept::default());
    let (https, handed) = (Arc::new(AtomicUsize::new(0)), HandedLog::default());
    let machine = lone_computer(&root, counted_https(&https));
    machine.set_door_port(port_that(&handed, into_the_door(&server, &sent)));
    let line = door_line(&server, DOOR_ORIGIN, &door_code(&server));
    let begun = client::begin(&machine, &source_of(Some(line), &reads())).await;
    assert_eq!(begun, client::Begun::Joined, "{:?}", machine.door_journal());
    if let Some(port) = port {
        machine.set_port(port);
    }
    let id = machine.identity.id.clone();
    let crew = crew_source(&[("a1", Some(id.as_str()))]);
    server.set_crew(crew.clone());
    server.set_call_wait(std::time::Duration::from_secs(5));
    let app = routes(Some(server.clone()))
        .layer(Extension(providers().0))
        .layer(Extension(Publication::new(443, Some(ORIGIN.into()))))
        .layer(Extension(crew))
        .layer(Extension(lane_of(Ok(Some(lane())))));
    DoorFleet {
        af: Afleet {
            server,
            app,
            machine,
            sent,
            id,
            _roots: (server_root, root),
        },
        https,
        handed,
    }
}
/// The term of a command, as `exchange` gives it.
fn term_of(op: &str) -> u64 {
    match op {
        "poll" => directory::POLL_HOLD.as_secs() + 10,
        "model" | "answer" | "vault" | "fetch" | "package" => app_core::deadlines::PEER_SECS,
        _ => 8,
    }
}
/// Every command of `ops` went to the port, each to the door with its print and its term, and nothing went to the published address.
fn all_by_the_door(fleet: &DoorFleet, ops: &[&str]) {
    let handed = fleet.handed.lock().unwrap().clone();
    for op in ops {
        assert!(
            handed.iter().any(|one| one.op == *op),
            "no {op}: {handed:?}"
        );
    }
    for one in &handed {
        assert_eq!(
            (one.origin.as_str(), one.print.as_str(), one.within),
            (DOOR_ORIGIN, print_of_door().as_str(), term_of(&one.op)),
            "{}",
            one.op
        );
    }
    assert_eq!(fleet.https.load(Ordering::SeqCst), 0);
}

/// A runtime on the machine that asks the model through its relay once and says it is done, however long the model's answer is.
fn asking_line() -> Port {
    Port::unchecked(Router::new().fallback(|request: Request| async move {
        let data = to_bytes(request.into_body(), 1 << 20).await.unwrap();
        let input: Value = serde_json::from_slice(&data).unwrap();
        let question = json!({"messages": [{"role": "user", "content": "Hi"}]});
        let token = input["runtime"]["token"].as_str().unwrap();
        let (code, _) = ask_relay(
            &input["runtime"],
            Some(token),
            None,
            question.to_string().into_bytes(),
        )
        .await
        .unwrap();
        Json(json!({"reply": if code == 200 { "done" } else { "no model" }}))
    }))
}

#[tokio::test]
async fn a_machine_joined_with_a_print_sends_every_command_of_a_task_to_the_door_and_none_over_https()
 {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let fleet = door_afleet(Some(asking_line())).await;
    let af = &fleet.af;
    let (source, _) = source_giving(Ok(bundle_of(600_000)));
    af.server.set_bundles(source);
    let (keeper, _) = good_keeper();
    af.server.set_keeper(Arc::new(keeper));
    let log = Arc::new(Mutex::new(Vec::new()));
    let (workspace, _) = workspace_giving(true, Ok(()), Ok(made(&bundle_of(300_000), HEAD)), &log);
    af.machine.set_workspace(Arc::new(workspace));
    // A model's answer of more than one part, so that the rest of it is asked for too.
    let long = json!({"t": "a".repeat(600_000)}).to_string();
    let (relay, _) = relay_saying(Ok(
        json!({"status": 200, "contentType": "application/json", "body": long}),
    ));
    af.server.set_relay(relay);
    let _rounds = up(af).await;
    let (status, told) = chat_through(af, chat_for_task("t-1", None)).await;
    assert_eq!((status, told), (StatusCode::OK, json!({"reply": "done"})));
    all_by_the_door(
        &fleet,
        &[
            "join", "hello", "poll", "fetch", "model", "answer", "package", "reply",
        ],
    );
}

#[tokio::test]
async fn the_picture_of_a_capture_goes_up_through_the_door_too() {
    let fleet = door_afleet(None).await;
    let af = &fleet.af;
    let bytes = picture(200_000);
    capturing(af, Some(bytes.clone()));
    let _rounds = ready(af).await;
    let told = order_for(af, '1', json!({"capture": {}}), 10_000).await;
    assert_eq!(
        told,
        json!({"status": "done", "frame": {"mime": "image/png", "base64": b64(&bytes)}})
    );
    all_by_the_door(&fleet, &["join", "hello", "poll", "frame", "reply"]);
}

#[tokio::test]
async fn a_machine_whose_line_has_no_print_goes_by_https_and_never_to_the_port() {
    let af = afleet(None).await;
    let handed = HandedLog::default();
    af.machine
        .set_door_port(port_that(&handed, never_sent(Unsent::Unreachable)));
    assert_eq!(af.machine.client_round().await.unwrap(), 0);
    assert!(handed.lock().unwrap().is_empty());
}
