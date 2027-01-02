// ---- F69 step 4A: this installation joins a fleet by the line the host gives it, once, and keeps nothing secret ----

type Kept = Arc<Mutex<Vec<Value>>>;
/// A computer of its own whose transport is the server's `receive`; the packets it sent (as the server read them) are kept.
fn joining_computer(root: &Fixture, server: &Shared, sent: &Kept) -> Shared {
    let (server, sent) = (server.clone(), sent.clone());
    let machine = Directory::open(
        &root.own(),
        Arc::new(move |origin, wire, _| {
            let (server, sent) = (server.clone(), sent.clone());
            Box::pin(async move {
                let (_, packet) = wire.verify::<Value>(REQUEST, None).unwrap();
                sent.lock().unwrap().push(packet);
                server.receive(&origin, wire).await
            })
        }),
    )
    .unwrap();
    // phones is not there unless a test listens in its place.
    machine.set_neighbour(Arc::new(|_, _| None));
    machine
}
fn code_for(server: &Shared, person: &str) -> String {
    server
        .update(|book| Ok(book.fleet.issue_code(person, ORIGIN)?.code))
        .unwrap()
}
fn line_for(server: &Shared, code: &str) -> String {
    format!("{ORIGIN} {} {code} 50 25", server.identity.id)
}
/// The host's source: this line (or none) and this description; every read of the line is counted.
fn source_of(
    line: Option<String>,
    reads: &Arc<std::sync::atomic::AtomicUsize>,
) -> client::JoinSource {
    let reads = reads.clone();
    client::JoinSource {
        line: Arc::new(move || {
            reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            line.clone()
        }),
        machine: Arc::new(|| {
            Some(client::Described {
                name: "Desk".into(),
                host: host_of_computer(),
            })
        }),
        used: Arc::new(|| {}),
    }
}
fn reads() -> Arc<std::sync::atomic::AtomicUsize> {
    Arc::new(std::sync::atomic::AtomicUsize::new(0))
}
fn commands(sent: &Kept) -> Vec<String> {
    sent.lock()
        .unwrap()
        .iter()
        .map(|packet| packet["command"]["op"].as_str().unwrap().to_owned())
        .collect()
}
fn journal_has(dir: &Shared, secret: &str) -> bool {
    dir.door_journal().iter().any(|line| line.contains(secret))
}

#[tokio::test]
async fn the_answer_to_a_code_names_the_server_by_its_id() {
    let (_root, server) = fleet_server();
    let app = fleet_app(&server, crew_source(&[]));
    let (status, issued) = call_hosts(
        &app,
        external_access("alice", false),
        false,
        &["studio.example"],
        "POST",
        "/fleet/code",
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{issued}");
    assert_eq!(issued["server"], server.identity.id.as_str());
}

#[test]
fn a_join_line_is_read_by_the_grammar_of_the_command_and_by_nothing_else() {
    let server = "ab".repeat(32);
    let code = "A".repeat(20) + &"b".repeat(20) + "_-9";
    let print = "0123456789abcdef".repeat(4);
    let line = client::JoinLine::parse(&format!("{ORIGIN} {server} {code} 30 60")).unwrap();
    assert_eq!(
        (
            line.origin.as_str(),
            line.server.as_str(),
            line.code.as_str()
        ),
        (ORIGIN, server.as_str(), code.as_str())
    );
    assert_eq!(
        (line.fingerprint, line.cpu_percent, line.ram_percent),
        (None, 30, 60)
    );
    let door = "https://10.0.0.5:7443";
    let line = client::JoinLine::parse(&format!("{door} {server} {code} {print} 10 100")).unwrap();
    assert_eq!(line.origin, door);
    assert_eq!(line.fingerprint.as_deref(), Some(print.as_str()));
    assert_eq!((line.cpu_percent, line.ram_percent), (10, 100));
    let short = "A".repeat(42);
    let bad = [
        String::new(),
        format!("{ORIGIN} {server} {code} 30"),
        format!("{ORIGIN} {server} {code} 30 60 70 80"),
        format!("{ORIGIN} {} {code} 30 60", "ab".repeat(31)),
        format!("{ORIGIN} {} {code} 30 60", "AB".repeat(32)),
        format!("{ORIGIN} {} {code} 30 60", "zz".repeat(32)),
        format!("{ORIGIN} {server} {short} 30 60"),
        format!("{ORIGIN} {server} {}+ 30 60", "A".repeat(42)),
        format!("{ORIGIN} {server} {code} {} 30 60", "ab".repeat(31)),
        format!("{ORIGIN} {server} {code} 9 60"),
        format!("{ORIGIN} {server} {code} 30 101"),
        format!("{ORIGIN} {server} {code} 30.5 60"),
        format!("{ORIGIN} {server} {code} -30 60"),
        format!("ftp://studio.example {server} {code} 30 60"),
        format!("studio.example {server} {code} 30 60"),
        format!("{ORIGIN}  {server} {code} 30 60"),
        format!(" {ORIGIN} {server} {code} 30 60"),
        format!("{ORIGIN} {server} {code} 30 60\n"),
        format!("{ORIGIN}\t{server} {code} 30 60"),
    ];
    for text in bad {
        assert!(client::JoinLine::parse(&text).is_err(), "{text:?}");
    }
}

#[tokio::test]
async fn the_line_of_the_host_joins_the_fleet_and_what_is_kept_has_no_code() {
    let (_server_root, server) = fleet_server();
    let (root, sent) = (Fixture::new(), Kept::default());
    let machine = joining_computer(&root, &server, &sent);
    let code = code_for(&server, "alice");
    let counted = reads();
    let begun = client::begin(
        &machine,
        &source_of(Some(line_for(&server, &code)), &counted),
    )
    .await;
    assert_eq!(begun, client::Begun::Joined);
    let kept = machine.client().unwrap().expect("kept");
    assert_eq!(
        kept,
        client::Client {
            origin: ORIGIN.into(),
            server: server.identity.id.clone(),
            fingerprint: None,
            machine_id: machine.identity.id.clone(),
            name: "Desk".into(),
            share: gives(50, 25),
            lent: protocol::digest(code.as_bytes()),
            host: host_of_computer(),
        }
    );
    assert!(!format!("{kept:?}").contains(&code));
    assert!(!serde_json::to_string(&kept).unwrap().contains(&code));
    // The server has it as a machine of the person whose code it was, with what the host said of the computer.
    let known = server
        .read(|book| book.fleet.machines.get(&machine.identity.id).cloned())
        .unwrap()
        .expect("a machine of the fleet");
    assert_eq!(
        (known.owner_id.as_str(), known.name.as_str()),
        ("alice", "Desk")
    );
    assert_eq!((known.cpu_percent, known.ram_percent), (50, 25));
    // One packet, signed for the server's own id.
    assert_eq!(commands(&sent), ["join"]);
    assert_eq!(sent.lock().unwrap()[0]["to"], server.identity.id.as_str());
    assert!(!journal_has(&machine, &code));
}

#[tokio::test]
async fn after_a_restart_it_does_not_join_again_and_does_not_even_read_the_line() {
    let (_server_root, server) = fleet_server();
    let (root, sent) = (Fixture::new(), Kept::default());
    let code = code_for(&server, "alice");
    let first = joining_computer(&root, &server, &sent);
    let counted = reads();
    let line = line_for(&server, &code);
    assert_eq!(
        client::begin(&first, &source_of(Some(line.clone()), &counted)).await,
        client::Begun::Joined
    );
    let before = first.client().unwrap();
    drop(first);
    // The same folder, a new process: the kept client is there, and the same line is not used again.
    let again = joining_computer(&root, &server, &sent);
    assert_eq!(again.client().unwrap(), before);
    let counted = reads();
    assert_eq!(
        client::begin(&again, &source_of(Some(line), &counted)).await,
        client::Begun::Already
    );
    assert_eq!(counted.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert_eq!(commands(&sent), ["join"], "nothing more was sent");
}

#[tokio::test]
async fn a_broken_line_does_nothing_and_the_journal_says_why_without_the_code() {
    let (_server_root, server) = fleet_server();
    let (root, sent) = (Fixture::new(), Kept::default());
    let machine = joining_computer(&root, &server, &sent);
    let code = code_for(&server, "alice");
    let broken = format!("{ORIGIN} not-a-server-id {code} 50 25");
    let counted = reads();
    assert_eq!(
        client::begin(&machine, &source_of(Some(broken), &counted)).await,
        client::Begun::Refused
    );
    assert_eq!(machine.client().unwrap(), None);
    assert!(sent.lock().unwrap().is_empty(), "nothing was sent");
    let lines = machine.door_journal();
    assert!(
        lines.iter().any(|line| line.starts_with("client:")),
        "{lines:?}"
    );
    assert!(!journal_has(&machine, &code));
    // No line at all: nothing to do, nothing sent.
    assert_eq!(
        client::begin(&machine, &source_of(None, &counted)).await,
        client::Begun::NoLine
    );
    assert!(sent.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_join_the_server_refuses_leaves_no_client_and_no_code_in_the_journal_and_can_be_tried_again()
 {
    let (_server_root, server) = fleet_server();
    let (root, sent) = (Fixture::new(), Kept::default());
    let machine = joining_computer(&root, &server, &sent);
    let good = code_for(&server, "alice");
    // A code the server does not know; and a line that names another server (the packet is for an id that is not the server's).
    let wrong = "W".repeat(43);
    let other = format!("{ORIGIN} {} {good} 50 25", "cd".repeat(32));
    let counted = reads();
    for line in [line_for(&server, &wrong), other] {
        assert_eq!(
            client::begin(&machine, &source_of(Some(line.clone()), &counted)).await,
            client::Begun::Refused
        );
        assert_eq!(machine.client().unwrap(), None);
        for secret in [&wrong, &good] {
            assert!(!journal_has(&machine, secret), "the code is in the journal");
        }
        assert!(
            machine
                .door_journal()
                .iter()
                .any(|line| line.starts_with("client:"))
        );
    }
    assert!(
        server.read(|book| book.fleet.machines.is_empty()).unwrap(),
        "the server has no machine"
    );
    // The good line still works afterwards: a refused join is not remembered.
    assert_eq!(
        client::begin(
            &machine,
            &source_of(Some(line_for(&server, &good)), &counted)
        )
        .await,
        client::Begun::Joined
    );
}

#[tokio::test]
async fn a_round_says_hello_polls_and_lives_with_nothing_to_do_and_a_machine_that_has_not_joined_has_no_round()
 {
    let (_server_root, server) = fleet_server();
    let (root, sent) = (Fixture::new(), Kept::default());
    let machine = joining_computer(&root, &server, &sent);
    assert!(machine.client_round().await.is_err());
    assert!(sent.lock().unwrap().is_empty());
    let code = code_for(&server, "alice");
    let counted = reads();
    client::begin(
        &machine,
        &source_of(Some(line_for(&server, &code)), &counted),
    )
    .await;
    assert_eq!(machine.client_round().await.unwrap(), 0);
    assert_eq!(commands(&sent), ["join", "hello", "poll"]);
    // The server sees it online.
    let seen = server
        .read(|book| book.fleet.machines[&machine.identity.id].seen)
        .unwrap();
    assert!(online(seen));
    // Another round is the same: the loop lives.
    assert_eq!(machine.client_round().await.unwrap(), 0);
    assert_eq!(commands(&sent), ["join", "hello", "poll", "hello", "poll"]);
}

// F96: a ship put back to an earlier version refuses a hello that names a version.
#[tokio::test]
async fn a_machine_stops_naming_its_version_to_a_ship_that_refuses_it() {
    let (_server_root, server) = fleet_server();
    let (root, to) = (Fixture::new(), server.clone());
    let machine = Directory::open(
        &root.own(),
        Arc::new(move |origin, wire, _| {
            let server = to.clone();
            Box::pin(async move {
                let (_, packet) = wire.verify::<Value>(REQUEST, None).unwrap();
                if packet["command"]["version"].is_string() {
                    return Err(Error::UNREACHABLE);
                }
                server.receive(&origin, wire).await
            })
        }),
    )
    .unwrap();
    machine.set_neighbour(Arc::new(|_, _| None));
    let code = code_for(&server, "alice");
    let line = client::JoinLine::parse(&line_for(&server, &code)).unwrap();
    machine
        .join_fleet(&line, "Desk", host_of_computer())
        .await
        .unwrap();
    machine
        .ship_named
        .store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(machine.client_round().await.is_err());
    assert_eq!(machine.client_round().await, Ok(0));
}

// F96: a machine that leaves for a new version polls no more, so no turn is taken that the exit would cut.
#[tokio::test]
async fn a_machine_that_leaves_for_a_new_version_takes_no_order() {
    let (_server_root, server) = fleet_server();
    let (root, sent) = (Fixture::new(), Kept::default());
    let machine = joining_computer(&root, &server, &sent);
    let code = code_for(&server, "alice");
    let counted = reads();
    client::begin(
        &machine,
        &source_of(Some(line_for(&server, &code)), &counted),
    )
    .await;
    machine.set_leaves(|| Box::pin(async { true }));
    assert_eq!(machine.client_round().await.unwrap(), 0);
    assert_eq!(commands(&sent), ["join", "hello"]);
}

// F96: once leaving has begun, the client loop stops instead of spinning Hello rounds while the process drains.
#[tokio::test]
async fn keep_stops_once_a_joined_computer_starts_leaving() {
    let (_server_root, server) = fleet_server();
    let (root, sent) = (Fixture::new(), Kept::default());
    let machine = joining_computer(&root, &server, &sent);
    let code = code_for(&server, "alice");
    let counted = reads();
    client::begin(
        &machine,
        &source_of(Some(line_for(&server, &code)), &counted),
    )
    .await;
    machine.set_leaves(|| Box::pin(async { true }));
    let running = machine.clone();
    tokio::time::timeout(
        std::time::Duration::from_secs(2),
        client::keep(
            move || Some(running.clone()),
            client::JoinSource::none(),
            Port::new(Router::new()),
        ),
    )
    .await
    .expect("keep stops when leaving");
    assert_eq!(commands(&sent), ["join", "hello"]);
}

#[tokio::test]
async fn an_order_it_does_not_know_is_answered_with_a_reply_that_says_so_and_the_server_forgets_it()
{
    let (_server_root, server) = fleet_server();
    let (root, sent) = (Fixture::new(), Kept::default());
    let machine = joining_computer(&root, &server, &sent);
    let code = code_for(&server, "alice");
    let counted = reads();
    client::begin(
        &machine,
        &source_of(Some(line_for(&server, &code)), &counted),
    )
    .await;
    let id = machine.identity.id.clone();
    let order = |order: &str, machine_id: &str| fleet::WireOrder::Provider {
        order: order.into(),
        machine_id: machine_id.into(),
        path: "models".into(),
        body: json!({}),
    };
    // The poll brings an order the client cannot do: here one that names another machine, so the server does not
    // take the reply for its own.
    let foreign = order("o1", &"0".repeat(64));
    server.forget(|book| {
        book.fleet.queue.insert(id.clone(), vec![foreign]);
    });
    assert!(machine.client_round().await.is_err());
    let replies: Vec<Value> = sent
        .lock()
        .unwrap()
        .iter()
        .map(|packet| packet["command"].clone())
        .filter(|command| command["op"] == "reply")
        .collect();
    assert_eq!(replies.len(), 1, "{replies:?}");
    // The word of a status is lower case and underscore (the server's rule): the number is in the data.
    assert_eq!(replies[0]["status"], "unknown_order");
    assert_eq!(replies[0]["data"], json!({"code": 400}));
    assert!(
        replies[0]["order"]
            .as_str()
            .is_some_and(|order| !order.is_empty())
    );
    // The same reply to the machine's own order: the server forgets it.
    let own = order("o2", &id);
    let left = server.forget(|book| {
        book.fleet.given = [("o2".to_owned(), own)].into();
        book.fleet
            .reply(&id, "o2", "unknown_order", &replies[0]["data"])
            .unwrap();
        book.fleet.given.len()
    });
    assert_eq!(left, Some(0));
}

#[tokio::test]
async fn the_same_refusal_over_and_over_is_one_line_of_the_journal_and_a_different_line_is_written()
{
    let (_server_root, server) = fleet_server();
    let (root, sent) = (Fixture::new(), Kept::default());
    let machine = joining_computer(&root, &server, &sent);
    let counted = reads();
    let clients = |dir: &Shared| {
        dir.door_journal()
            .into_iter()
            .filter(|line| line.starts_with("client:"))
            .collect::<Vec<_>>()
    };
    // A broken line, tried again and again (the loop does it every 30 s): one line.
    let broken = format!("{ORIGIN} not-a-server-id {} 50 25", "A".repeat(43));
    for _ in 0..3 {
        assert_eq!(
            client::begin(&machine, &source_of(Some(broken.clone()), &counted)).await,
            client::Begun::Refused
        );
    }
    assert_eq!(clients(&machine).len(), 1, "{:?}", clients(&machine));
    // A refusal of the server, again and again: one more line, and not three.
    let wrong = line_for(&server, &"W".repeat(43));
    for _ in 0..3 {
        assert_eq!(
            client::begin(&machine, &source_of(Some(wrong.clone()), &counted)).await,
            client::Begun::Refused
        );
    }
    assert_eq!(clients(&machine).len(), 2, "{:?}", clients(&machine));
    // The join that goes through is a different line: written.
    let code = code_for(&server, "alice");
    assert_eq!(
        client::begin(
            &machine,
            &source_of(Some(line_for(&server, &code)), &counted)
        )
        .await,
        client::Begun::Joined
    );
    assert_eq!(clients(&machine).len(), 3, "{:?}", clients(&machine));
}

// ---- F69 door side, step 2: the line comes from the file the owner command kept, the computer from the environment of the host ----

/// What the launcher sets, as the slice's grant gives it.
fn env_of(pairs: &[(&str, &str)]) -> client::HostEnv {
    let pairs: Vec<(String, String)> = pairs
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect();
    Arc::new(move |name| {
        pairs
            .iter()
            .find(|(known, _)| known == name)
            .map(|(_, value)| value.clone())
    })
}
fn host_env() -> Vec<(&'static str, &'static str)> {
    vec![
        ("HORNHOOF_MACHINE_NAME", "Desk"),
        ("HORNHOOF_HOST_CPUS", "6"),
        ("HORNHOOF_HOST_MEMORY", "8589934592"),
        ("HORNHOOF_CPU_PERCENT", "40"),
        ("HORNHOOF_RAM_PERCENT", "30"),
    ]
}
/// The owner's command `join` keeps the line, the way the owner runs it.
fn kept_by_the_owner(machine: &Shared, server: &Shared, code: &str) {
    let input = json!({"origin": ORIGIN, "server": server.identity.id, "code": code}).to_string();
    assert_eq!(machines(machine, "join", &[], &input).0, 0);
}
fn the_file(root: &Fixture) -> bool {
    root.own().path().join(owner_cli::JOIN_FILE).exists()
}

#[tokio::test]
async fn the_file_of_the_owner_and_the_environment_of_the_host_make_the_join_and_the_file_goes_with_it()
 {
    let (_server_root, server) = fleet_server();
    let (root, sent) = (Fixture::new(), Kept::default());
    let machine = joining_computer(&root, &server, &sent);
    let code = code_for(&server, "alice");
    let source = client::JoinSource::host(root.own(), env_of(&host_env()));
    // Nothing is kept: nothing to do, and nothing is sent.
    assert_eq!(
        client::begin(&machine, &source).await,
        client::Begun::NoLine
    );
    assert!(commands(&sent).is_empty());
    kept_by_the_owner(&machine, &server, &code);
    assert!(the_file(&root));
    assert_eq!(
        client::begin(&machine, &source).await,
        client::Begun::Joined
    );
    // The server has it as the host described it, with the shares the launcher set.
    let known = server
        .read(|book| book.fleet.machines.get(&machine.identity.id).cloned())
        .unwrap()
        .expect("a machine of the fleet");
    assert_eq!(
        (
            known.owner_id.as_str(),
            known.name.as_str(),
            known.cores,
            known.memory_mb
        ),
        ("alice", "Desk", 6, 8192)
    );
    assert_eq!((known.cpu_percent, known.ram_percent), (40, 30));
    // The file is gone, and the code is nowhere: not in the book, the journal or what the client keeps.
    assert!(!the_file(&root));
    assert!(!journal_has(&machine, &code));
    assert!(
        !serde_json::to_string(&machine.client().unwrap())
            .unwrap()
            .contains(&code)
    );
    assert_eq!(commands(&sent), ["join"]);
}

#[tokio::test]
async fn a_line_the_server_refuses_or_that_is_not_a_line_is_used_up_too_and_one_it_could_not_reach_is_kept_for_the_next_try()
 {
    let (_server_root, server) = fleet_server();
    let (root, sent) = (Fixture::new(), Kept::default());
    let machine = joining_computer(&root, &server, &sent);
    let source = client::JoinSource::host(root.own(), env_of(&host_env()));
    // The server does not know this code: refused, the file goes.
    kept_by_the_owner(&machine, &server, &"Z".repeat(43));
    assert_eq!(
        client::begin(&machine, &source).await,
        client::Begun::Refused
    );
    assert!(!the_file(&root));
    assert_eq!(machine.client().unwrap(), None);
    // A file that is not the owner's JSON: refused, the file goes, and nothing is sent for it.
    let sent_before = commands(&sent).len();
    fs::write(root.own().path().join(owner_cli::JOIN_FILE), "{ not json").unwrap();
    assert_eq!(
        client::begin(&machine, &source).await,
        client::Begun::Refused
    );
    assert!(!the_file(&root));
    assert_eq!(commands(&sent).len(), sent_before);
    // A share the launcher set that is not a share: refused, the file goes.
    let code = code_for(&server, "alice");
    kept_by_the_owner(&machine, &server, &code);
    let mut env = host_env();
    env[3] = ("HORNHOOF_CPU_PERCENT", "5");
    let bad = client::JoinSource::host(root.own(), env_of(&env));
    assert_eq!(client::begin(&machine, &bad).await, client::Begun::Refused);
    assert!(!the_file(&root));
    assert!(!journal_has(&machine, &code));
    // The server cannot be reached: the line is kept for the next try.
    let lost_root = Fixture::new();
    let lost = Directory::open(
        &lost_root.own(),
        Arc::new(|_, _, _| Box::pin(async { Err(Error::UNREACHABLE) })),
    )
    .unwrap();
    let again = code_for(&server, "alice");
    kept_by_the_owner(&lost, &server, &again);
    let waiting = client::JoinSource::host(lost_root.own(), env_of(&host_env()));
    assert_eq!(client::begin(&lost, &waiting).await, client::Begun::Refused);
    assert!(
        the_file(&lost_root),
        "it did not reach the server: the line is kept"
    );
}

#[tokio::test]
async fn what_the_host_has_not_said_of_the_computer_waits_and_a_line_left_after_the_join_is_removed()
 {
    let (_server_root, server) = fleet_server();
    let (root, sent) = (Fixture::new(), Kept::default());
    let machine = joining_computer(&root, &server, &sent);
    let code = code_for(&server, "alice");
    kept_by_the_owner(&machine, &server, &code);
    // No name, or a number that is not one: the line is kept, nothing is sent, the journal says so (once, without the code).
    for missing in 0..3 {
        let mut env = host_env();
        env.remove(missing);
        let source = client::JoinSource::host(root.own(), env_of(&env));
        assert_eq!(
            client::begin(&machine, &source).await,
            client::Begun::NoLine,
            "{missing}"
        );
        assert!(the_file(&root));
    }
    let mut env = host_env();
    env[1] = ("HORNHOOF_HOST_CPUS", "0");
    let source = client::JoinSource::host(root.own(), env_of(&env));
    assert_eq!(
        client::begin(&machine, &source).await,
        client::Begun::NoLine
    );
    assert!(commands(&sent).is_empty());
    assert!(!journal_has(&machine, &code));
    assert!(journal_has(&machine, "did not say what this computer is"));
    // Joined some other way: the line that is left goes with the first round the ship takes.
    let counted = reads();
    assert_eq!(
        client::begin(
            &machine,
            &source_of(Some(line_for(&server, &code)), &counted)
        )
        .await,
        client::Begun::Joined
    );
    kept_by_the_owner(&machine, &server, &code);
    assert!(the_file(&root));
    let source = client::JoinSource::host(root.own(), env_of(&host_env()));
    assert_eq!(
        client::begin(&machine, &source).await,
        client::Begun::Already
    );
    machine.client_round().await.unwrap();
    assert!(!the_file(&root));
}

/// A computer removed on the ship while it was off is given a new line before it has heard of that: the line is not lost, also when the
/// work of a copy cannot be sent. Until it has joined again nobody may clear away an installation that still holds work.
#[tokio::test]
async fn a_line_given_before_the_computer_knows_it_is_out_connects_it_again() {
    let (_server_root, server) = fleet_server();
    let (root, sent) = (Fixture::new(), Kept::default());
    let machine = joining_computer(&root, &server, &sent);
    let source = client::JoinSource::host(root.own(), env_of(&host_env()));
    kept_by_the_owner(&machine, &server, &code_for(&server, "alice"));
    assert_eq!(
        client::begin(&machine, &source).await,
        client::Begun::Joined
    );
    let id = machine.identity.id.clone();
    for held in [
        (|| Ok(Vec::new())) as fn() -> std::result::Result<Vec<String>, ()>,
        || Ok(vec!["t-1".into()]),
    ] {
        machine.set_tasks(received::Tasks {
            captain: || false,
            held,
            leave: |_| false,
            drop: |_| panic!("the copy holds unsent work"),
            clear: |_| true,
            ..Default::default()
        });
        server.update(|book| book.fleet.revoke(&id)).unwrap();
        kept_by_the_owner(&machine, &server, &code_for(&server, "alice"));
        assert_eq!(
            client::begin(&machine, &source).await,
            client::Begun::Already
        );
        assert!(machine.client_round().await.is_err());
        assert_eq!(
            machine.read(|book| book.left).unwrap(),
            held().unwrap().is_empty()
        );
        assert_eq!(
            client::begin(&machine, &source).await,
            client::Begun::Joined
        );
        machine.client_round().await.unwrap();
    }
}

/// The files under `folder` that hold `text`.
fn files_with(folder: &std::path::Path, text: &str) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(files_with(&path, text));
        } else if fs::read(&path).is_ok_and(|bytes| String::from_utf8_lossy(&bytes).contains(text))
        {
            found.push(path);
        }
    }
    found
}

#[tokio::test]
async fn a_joined_machine_serves_its_server_the_subscriptions_window_and_keeps_its_own_sessions() {
    let _guard = app_platform::work::pause_test_guard().await;
    let (_server_root, server) = fleet_server();
    let (host_port, host_calls) = providers();
    let (node_port, _) = providers();
    let root = Fixture::new();
    let machine = joining_computer(&root, &server, &Kept::default());
    machine.set_port(node_port);
    let code = code_for(&server, "captain");
    let source = source_of(Some(line_for(&server, &code)), &reads());
    assert_eq!(
        client::begin(&machine, &source).await,
        client::Begun::Joined
    );
    let id = &machine.identity.id;
    let mut crew = crew_source(&[("a1", Some(id))]).read().unwrap();
    crew.subscriptions[0]["machineId"] = json!(id);
    crew.subscriptions[0]["profileId"] = json!("main");
    let source = CrewSource(Arc::new(move || Some(crew.clone())));
    server.set_crew(source.clone());
    let app = routes(Some(server.clone()))
        .layer(Extension(host_port))
        .layer(Extension(source))
        .layer(Extension(access(true, false)));

    // Run an actual signed Hello/Poll round only if the proxy enqueued an order.
    let request = |path: &str, profile: &str, body: Option<Value>| {
        let url = format!("/{id}/providers/{path}");
        let request = match body {
            Some(value) => Request::post(url)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(value.to_string())),
            None => Request::get(url)
                .header("x-hornhoof-profile", profile)
                .body(Body::empty()),
        }
        .unwrap();
        let response = app.clone().oneshot(request);
        let (server, machine) = (server.clone(), machine.clone());
        soon(async move {
            tokio::pin!(response);
            let result = tokio::select! {
                result = &mut response => result,
                () = async {
                    while held(&server).0 == 0 {tokio::task::yield_now().await;}
                    assert_eq!(machine.client_round().await.unwrap(), 1);
                } => response.await,
            }
            .unwrap();
            let status = result.status().as_u16();
            let bytes = to_bytes(result.into_body(), 131072).await.unwrap();
            let value: Value = serde_json::from_slice(&bytes).unwrap();
            assert!(!value.to_string().contains("never-export"));
            assert_eq!(held(&server), (0, 0, 0));
            (status, value)
        })
    };
    let (status, list) = request("profiles", "main", None).await;
    assert_eq!((status, &list["allowNew"]), (200, &json!(true)));
    let ids = |list: &Value| {
        let rows = list["profiles"].as_array().unwrap();
        rows.iter()
            .map(|p| p["id"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    // Every profile of that container is the server's to see.
    assert_eq!(ids(&list), ["main", "p02"]);
    // The window of this computer, run over there: add, sign in, give the code, release.
    let add = json!({"action":"add","name":"Tablet","kind":"api","key":"sk-SECRET-KEY-4410"});
    let (status, list) = request("profiles", "", Some(add)).await;
    assert_eq!((status, list["active"].as_str()), (200, Some("p03")));
    let attempt = json!({"expectedProfile":"p03","attempt":"a".repeat(32)});
    for path in ["login", "login/check"] {
        let (status, page) = request(path, "", Some(attempt.clone())).await;
        assert_eq!((status, page["code"].as_str()), (200, Some("EXAMPLE")));
    }
    let mut code = attempt.clone();
    code["code"] = json!("ONE-TIME-SECRET-7731");
    let (status, told) = request("login/code", "", Some(code)).await;
    assert_eq!((status, told), (200, json!({"status":"submitted"})));
    // Neither side keeps what was typed: not the server's book, not the machine's own folder.
    for folder in [_server_root.own(), root.own()] {
        for typed in ["sk-SECRET-KEY-4410", "ONE-TIME-SECRET-7731"] {
            assert_eq!(
                files_with(folder.path(), typed),
                Vec::<std::path::PathBuf>::new()
            );
        }
    }
    let (status, told) = request("cancel", "", Some(attempt)).await;
    assert_eq!((status, told), (200, json!({"status":"offline"})));
    // A former sign-in is signed out over there, and its profile stays.
    let former = json!({"action":"sign-out","id":"p03"});
    let (status, list) = request("profiles", "", Some(former)).await;
    assert_eq!((status, ids(&list).len()), (200, 3));
    let delete = json!({"action":"delete","id":"p03"});
    let (status, list) = request("profiles", "", Some(delete)).await;
    assert_eq!(
        (status, ids(&list)),
        (200, vec!["main".into(), "p02".into()])
    );
    // Another computer's selection is its owner's: the server does not carry the word over.
    let select = json!({"action":"select","id":"p02"});
    let (status, told) = request("profiles", "", Some(select)).await;
    assert_eq!((status, told["error"].as_str()), (403, Some("denied")));
    // What this version refuses is not told as an earlier version of the machine.
    let extra = json!({"action":"delete","id":"p02","all":true});
    let (status, told) = request("profiles", "", Some(extra)).await;
    assert_eq!((status, told["error"].as_str()), (400, Some("invalid")));
    assert_eq!(
        request("rates", "main", None).await.1["windows"][0]["percent"],
        20
    );
    assert_eq!(request("rates", "main", None).await.1["spent"], true);
    assert_eq!(
        request("models", "main", None).await.1["models"][0]["id"],
        "m1"
    );
    assert_eq!(host_calls.lock().unwrap().rates, 0);
}

/// A reply goes in one packet: a line of 64 KiB a second has the time for one of almost 4 MiB, and one that was lost is sent again
/// until the server has answered. A small one is waited for no longer than any command.
#[tokio::test(start_paused = true)]
async fn a_big_reply_passes_a_slow_line_and_a_lost_one_is_sent_again() {
    let (_root, server) = fleet_server();
    let root = Fixture::new();
    let terms = Arc::new(Mutex::new(Vec::new()));
    let (to, seen) = (server.clone(), terms.clone());
    let machine = lone_computer(
        &root,
        Arc::new(move |origin, wire, within| {
            let (server, seen) = (to.clone(), seen.clone());
            Box::pin(async move {
                let (_, packet) = wire.verify::<Value>(REQUEST, None).unwrap();
                if packet["command"]["op"] == "reply" {
                    let lost = {
                        let mut seen = seen.lock().unwrap();
                        seen.push(within);
                        seen.len() == 1
                    };
                    if lost || within < wire.data.len() as u64 / (64 * 1024) {
                        return Err(Error::UNREACHABLE);
                    }
                }
                server.receive(&origin, wire).await
            })
        }),
    );
    let line = line_for(&server, &code_for(&server, "alice"));
    let joined = machine
        .join_fleet(
            &client::JoinLine::parse(&line).unwrap(),
            "Desk",
            host_of_computer(),
        )
        .await
        .unwrap();
    // The server does not know this order: once it has said so there is nothing to send again.
    let big = json!({"status": 200, "body": {"reply": "a".repeat(4_000_000)}});
    let sent = soon(machine.deliver(&joined, "o-1", "ok", big)).await;
    assert_eq!(sent, Err(Error::DENIED));
    assert_eq!(terms.lock().unwrap().len(), 2);
    let sent = machine.deliver(&joined, "o-2", "ok", json!({})).await;
    assert_eq!(sent, Err(Error::DENIED));
    assert_eq!(terms.lock().unwrap()[2..], [8]);
}

/// The answer of an act on a phone is sent again like any reply: what was done is not told as lost over a line
/// that broke for a moment.
#[tokio::test(start_paused = true)]
async fn the_answer_of_a_phone_act_that_was_lost_is_sent_again() {
    let (_root, server) = fleet_server();
    let root = Fixture::new();
    let replies = Arc::new(Mutex::new(0));
    let (to, seen) = (server.clone(), replies.clone());
    let machine = lone_computer(
        &root,
        Arc::new(move |origin, wire, _| {
            let (server, seen) = (to.clone(), seen.clone());
            Box::pin(async move {
                let (_, packet) = wire.verify::<Value>(REQUEST, None).unwrap();
                if packet["command"]["op"] == "reply" {
                    let mut seen = seen.lock().unwrap();
                    *seen += 1;
                    if *seen == 1 {
                        return Err(Error::UNREACHABLE);
                    }
                }
                server.receive(&origin, wire).await
            })
        }),
    );
    let line = line_for(&server, &code_for(&server, "alice"));
    let joined = machine
        .join_fleet(
            &client::JoinLine::parse(&line).unwrap(),
            "Desk",
            host_of_computer(),
        )
        .await
        .unwrap();
    machine.set_acts(Arc::new(|_, _, _, _| Ok(acts::Done::default())));
    let act = acts::Act {
        order: "o-1".into(),
        hardware_key: "1".repeat(64),
        verb: "shell",
        args: json!({"command": "id"}),
        limit_ms: 5000,
    };
    let _ = soon(machine.run_act(&joined, act)).await;
    assert_eq!(*replies.lock().unwrap(), 2);
}

/// F96: a computer removed in the interface and given a new line is connected as new.
#[tokio::test]
async fn a_removed_computer_given_a_new_line_is_connected_again() {
    let (_root, server) = fleet_server();
    let own = Fixture::new();
    let computer = joining_computer(&own, &server, &Kept::default());
    let join = |code: String| {
        let (computer, line) = (computer.clone(), line_for(&server, &code));
        async move { client::begin(&computer, &source_of(Some(line), &reads())).await }
    };
    let first = join(code_for(&server, "alice")).await;
    assert_eq!(first, client::Begun::Joined);
    let id = computer.client().unwrap().unwrap().machine_id;
    server.update(|book| book.fleet.revoke(&id)).unwrap();
    assert!(computer.client_round().await.is_err());
    assert!(computer.client().unwrap().is_none(), "it knows it is out");
    assert_eq!(
        join(code_for(&server, "alice")).await,
        client::Begun::Joined
    );
    computer.client_round().await.unwrap();
    assert!(
        !server
            .read(|book| book.fleet.machines[&id].revoked)
            .unwrap()
    );
}

/// The answer to a join was lost: the server has the computer, the computer does not know. A new line connects it once the
/// server no longer sees it, and one of another person never takes it over.
#[tokio::test]
async fn a_computer_whose_join_was_not_answered_is_connected_by_a_new_line() {
    let (_root, server) = fleet_server();
    let own = Fixture::new();
    let computer = joining_computer(&own, &server, &Kept::default());
    let id = computer.identity.id.clone();
    let old = code_for(&server, "alice");
    let (status, _) = ask(&server, &computer, join_as(&old, gives(50, 50))).await;
    assert_eq!(status, 200);
    assert!(computer.client().unwrap().is_none());
    let join = |person: &str| {
        let line = line_for(&server, &code_for(&server, person));
        let computer = computer.clone();
        async move { client::begin(&computer, &source_of(Some(line), &reads())).await }
    };
    assert_eq!(join("alice").await, client::Begun::Refused, "it is there");
    let gone = |book: &mut directory::Book| {
        book.fleet.machines.get_mut(&id).unwrap().seen = 1;
        Ok(())
    };
    server.update(gone).unwrap();
    assert_eq!(join("bob").await, client::Begun::Refused, "not theirs");
    assert_eq!(join("alice").await, client::Begun::Joined);
    computer.client_round().await.unwrap();
}

/// F101: a command taken before the person was removed from the project connects nothing.
#[tokio::test]
async fn the_code_of_a_person_who_left_the_project_connects_no_computer() {
    let (_root, server) = fleet_server();
    let (_own, computer) = computer();
    let code = code_for(&server, "alice");
    server.set_members(|person| person != "alice");
    let (status, _) = ask(&server, &computer, join_as(&code, gives(50, 50))).await;
    assert_eq!(status, 403);
    assert!(server.read(|book| book.fleet.machines.is_empty()).unwrap());
}

/// The launcher makes the container anew with other shares: the server is told those, not the ones of the join.
#[tokio::test]
async fn a_round_tells_the_shares_the_host_gives_now() {
    let (_root, server) = fleet_server();
    let own = Fixture::new();
    let computer = joining_computer(&own, &server, &Kept::default());
    let line = line_for(&server, &code_for(&server, "alice"));
    client::begin(&computer, &source_of(Some(line), &reads())).await;
    computer.set_host_env(env_of(&host_env()));
    computer.client_round().await.unwrap();
    let id = &computer.identity.id;
    let told = |book: &directory::Book| {
        let m = &book.fleet.machines[id];
        (m.cpu_percent, m.ram_percent, m.cores, m.memory_mb)
    };
    assert_eq!(server.read(told).unwrap(), (40, 30, 6, 8192));
}

#[tokio::test]
async fn the_command_waits_for_the_first_try_and_leaves_with_its_reason() {
    let (_server_root, server) = fleet_server();
    let (root, sent) = (Fixture::new(), Kept::default());
    let machine = joining_computer(&root, &server, &sent);
    let source = client::JoinSource::host(root.own(), env_of(&host_env()));
    let waited = |machine: &Shared| {
        let mut err = Vec::new();
        let code = owner_cli::outcome(machine, std::time::Duration::ZERO, &mut err);
        (code, String::from_utf8(err).unwrap())
    };

    // A code the server does not know.
    let unknown = "A".repeat(43);
    kept_by_the_owner(&machine, &server, &unknown);
    assert_eq!(
        client::begin(&machine, &source).await,
        client::Begun::Refused
    );
    let (code, err) = waited(&machine);
    assert_eq!(code, 65);
    assert!(err.contains("the server did not take the join"), "{err}");
    assert!(!err.contains(&unknown), "{err}");

    // A new line forgets the old reason, and is done once the installation has joined.
    let good = code_for(&server, "alice");
    kept_by_the_owner(&machine, &server, &good);
    assert_eq!(
        client::begin(&machine, &source).await,
        client::Begun::Joined
    );
    // What an earlier try was told does not count against a computer that has joined.
    root.own()
        .write(owner_cli::JOIN_WHY, b"an old reason", 0o600)
        .unwrap();
    assert_eq!(waited(&machine), (0, String::new()));
}

#[tokio::test]
async fn the_refusal_of_a_line_that_was_replaced_while_it_was_tried_is_not_told_and_does_not_use_up_the_new_one()
 {
    let (_server_root, server) = fleet_server();
    let (root, sent) = (Fixture::new(), Kept::default());
    let machine = joining_computer(&root, &server, &sent);
    let old = line_for(&server, &"W".repeat(43));
    let new = line_for(&server, &code_for(&server, "alice"));
    // The first read gives the old line; by the next one the person has given a new one.
    let (counted, forgotten) = (reads(), reads());
    let (read, used) = (counted.clone(), forgotten.clone());
    let mut source = source_of(None, &counted);
    source.line = Arc::new(move || {
        let first = read.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0;
        Some(if first { old.clone() } else { new.clone() })
    });
    source.used = Arc::new(move || {
        used.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    });
    assert_eq!(
        client::begin(&machine, &source).await,
        client::Begun::NoLine
    );
    assert_eq!(forgotten.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert!(root.own().read(owner_cli::JOIN_WHY).is_err());
    assert_eq!(
        client::begin(&machine, &source).await,
        client::Begun::Joined
    );
}

/// A letter an agent writes while the ship is away goes when the ship is back, once; one that was lost on the way,
/// so that the ship may have taken it, is not sent again.
#[tokio::test(start_paused = true)]
async fn a_tool_of_the_ship_waits_for_a_ship_that_is_away() {
    let (_root, server) = fleet_server();
    let root = Fixture::new();
    let fails = Arc::new(Mutex::new(Vec::new()));
    let (to, next) = (server.clone(), fails.clone());
    let machine = lone_computer(
        &root,
        Arc::new(move |origin, wire, _| {
            let (server, fail) = (to.clone(), next.lock().unwrap().pop());
            Box::pin(async move {
                match fail {
                    Some(fail) => Err(fail),
                    None => server.receive(&origin, wire).await,
                }
            })
        }),
    );
    let line = line_for(&server, &code_for(&server, "alice"));
    let joined = machine
        .join_fleet(
            &client::JoinLine::parse(&line).unwrap(),
            "Desk",
            host_of_computer(),
        )
        .await
        .unwrap();
    server.set_crew(crew_source(&[("a1", Some(machine.identity.id.as_str()))]));
    let written = Arc::new(Mutex::new(0));
    let count = written.clone();
    server.set_vault(fleet::ShipVault(Arc::new(move |_| {
        *count.lock().unwrap() += 1;
        json!({"status": 200, "body": {"done": "Sent."}})
    })));
    let letter = || json!({"agent": "a1", "tool": {"name": "mail.write", "arguments": {}}});
    *fails.lock().unwrap() = vec![Error::AWAY; 3];
    // The ship that comes back has not heard a round of this computer yet.
    let id = machine.identity.id.clone();
    server.forget(|book| book.fleet.machines.get_mut(&id).unwrap().seen = 0);
    let told = machine.ship_vault(Some(joined.clone()), letter()).await;
    assert_eq!(told, (200, json!({"done": "Sent."})));
    assert_eq!(*written.lock().unwrap(), 1);
    *fails.lock().unwrap() = vec![Error::UNREACHABLE];
    let told = machine.ship_vault(Some(joined), letter()).await;
    assert_eq!(told.0, 503);
    assert_eq!(*written.lock().unwrap(), 1);
}

/// What was surely not carried can be sent again: nobody listens, or the relay says that no ship is at the address.
/// After any other failure the ship may have taken the packet.
#[tokio::test]
async fn a_packet_that_found_no_ship_is_told_from_one_that_failed() {
    let root = Fixture::new();
    let machine = lone_computer(&root, transport::https());
    let packet = || machine.identity.sign(REQUEST, &json!({})).unwrap();
    let said = Arc::new(Mutex::new(axum::http::StatusCode::NOT_FOUND));
    let saying = said.clone();
    let relay = Router::new().fallback(move || {
        let status = *saying.lock().unwrap();
        async move { status }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = reqwest::Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
    let serving = tokio::spawn(async move { axum::serve(listener, relay).await });
    let agent = reqwest::Client::builder().no_proxy().build().unwrap();
    let sent = async || {
        transport::carry(&agent, url.clone(), &packet(), 5)
            .await
            .err()
    };
    assert_eq!(sent().await, Some(Error::AWAY));
    *said.lock().unwrap() = axum::http::StatusCode::BAD_GATEWAY;
    assert_eq!(sent().await, Some(Error::UNREACHABLE));
    serving.abort();
    let _ = serving.await;
    let agent = reqwest::Client::builder().no_proxy().build().unwrap();
    let gone = transport::carry(&agent, url.clone(), &packet(), 5).await;
    assert_eq!(gone.err(), Some(Error::AWAY));
}
