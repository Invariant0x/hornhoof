// ---- Joining by a line with a print: what is refused, what keeps the line, and the whole way through the real port ----

#[tokio::test]
async fn a_line_with_a_print_is_refused_when_there_is_no_port_and_nothing_goes_over_https() {
    let (_server_root, server) = fleet_server();
    let root = Fixture::new();
    let https = Arc::new(AtomicUsize::new(0));
    let machine = lone_computer(&root, counted_https(&https));
    machine.set_door_port(None);
    let line = door_line(&server, DOOR_ORIGIN, &door_code(&server));
    let begun = client::begin(&machine, &line_once(line, &Arc::default())).await;
    assert_eq!(begun, client::Begun::Refused);
    assert_eq!(https.load(Ordering::SeqCst), 0);
    assert!(machine.client().unwrap().is_none());
}

#[tokio::test]
async fn a_private_address_without_a_print_is_not_joined() {
    let (_server_root, server) = fleet_server();
    for origin in [
        "https://192.168.1.10:47100",
        "https://192.168.1.10",
        "https://10.0.0.5:47100",
        "https://127.0.0.1:47100",
    ] {
        let root = Fixture::new();
        // The transport of production: it refuses such an address before anything is sent.
        let machine = lone_computer(&root, transport::https());
        let handed = HandedLog::default();
        machine.set_door_port(port_that(&handed, never_sent(Unsent::Unreachable)));
        let code = door_code(&server);
        let line = format!("{origin} {} {code} 50 25", server.identity.id);
        let used = Arc::new(AtomicBool::new(false));
        let begun = client::begin(&machine, &line_once(line, &used)).await;
        assert_eq!(begun, client::Begun::Refused, "{origin}");
        assert!(used.load(Ordering::SeqCst), "{origin}");
        assert!(machine.client().unwrap().is_none());
        assert!(handed.lock().unwrap().is_empty(), "{origin}");
        assert!(!journal_has(&machine, &code));
    }
}

#[tokio::test]
async fn a_print_with_a_public_name_is_not_joined_and_nothing_goes_over_https() {
    let (_server_root, server) = fleet_server();
    let root = Fixture::new();
    let https = Arc::new(AtomicUsize::new(0));
    let machine = lone_computer(&root, counted_https(&https));
    let handed = HandedLog::default();
    // As the port says of a name: it takes an address only.
    machine.set_door_port(port_that(&handed, never_sent(Unsent::Invalid("origin"))));
    let line = door_line(&server, ORIGIN, &door_code(&server));
    let used = Arc::new(AtomicBool::new(false));
    let begun = client::begin(&machine, &line_once(line, &used)).await;
    assert_eq!(begun, client::Begun::Refused);
    assert_eq!(https.load(Ordering::SeqCst), 0);
    assert!(used.load(Ordering::SeqCst));
    assert!(machine.client().unwrap().is_none());
}

/// A join that the port or the door answers like this: the word of the refusal and whether the line is used up.
async fn join_answered(answer: Answering) -> (String, bool, Vec<String>) {
    let (_server_root, server) = fleet_server();
    let root = Fixture::new();
    let https = Arc::new(AtomicUsize::new(0));
    let machine = lone_computer(&root, counted_https(&https));
    let handed = HandedLog::default();
    machine.set_door_port(port_that(&handed, answer));
    let code = door_code(&server);
    let line = door_line(&server, DOOR_ORIGIN, &code);
    let parsed = client::JoinLine::parse(&line).unwrap();
    let refusal = machine
        .join_fleet(&parsed, "Desk", host_of_computer())
        .await
        .expect_err("not joined");
    let used = Arc::new(AtomicBool::new(false));
    let begun = client::begin(&machine, &line_once(line, &used)).await;
    assert_eq!(begun, client::Begun::Refused);
    assert_eq!(https.load(Ordering::SeqCst), 0);
    // One attempt each time: nothing is repeated.
    assert_eq!(handed.lock().unwrap().len(), 2);
    assert!(machine.client().unwrap().is_none());
    assert!(!journal_has(&machine, &code));
    assert!(!journal_has(&machine, &print_of_door()));
    (
        refusal.1.to_owned(),
        used.load(Ordering::SeqCst),
        machine.door_journal(),
    )
}

#[tokio::test]
async fn a_key_that_is_not_the_one_named_is_door_key_and_the_line_is_used_up() {
    let (word, used, journal) = join_answered(never_sent(Unsent::WrongKey)).await;
    assert_eq!((word.as_str(), used), ("door-key", true));
    assert!(
        journal
            .iter()
            .any(|line| line.contains("ключ входа не тот, возьмите новую команду")),
        "{journal:?}"
    );
}

#[tokio::test]
async fn what_the_port_will_not_send_uses_up_the_line_and_what_did_not_get_through_keeps_it() {
    let (word, used, _) = join_answered(never_sent(Unsent::Invalid("print"))).await;
    assert!(used, "{word}");
    for (why, expected) in [
        (Unsent::Unreachable, "unreachable"),
        (Unsent::Timeout, "timeout"),
        (Unsent::TooLarge, "unreachable"),
    ] {
        let (word, used, _) = join_answered(never_sent(why)).await;
        assert_eq!((word.as_str(), used), (expected, false), "{why:?}");
    }
}

#[tokio::test]
async fn a_status_of_the_door_that_is_not_200_is_read_as_the_other_transport_reads_it() {
    for (status, error, expected) in [
        (403, "revoked", "revoked"),
        (403, "denied", "unreachable"),
        (408, "timeout", "timeout"),
        (504, "timeout", "timeout"),
        (400, "invalid", "unreachable"),
        (500, "private-storage", "unreachable"),
    ] {
        let (word, _, _) = join_answered(door_says(status, json!({"error": error}))).await;
        assert_eq!(word, expected, "{status} {error}");
    }
}

#[tokio::test]
async fn a_joined_machine_that_finds_another_key_stays_joined_and_goes_on_when_the_key_is_back() {
    let fleet = door_afleet(None).await;
    let af = &fleet.af;
    af.machine
        .set_door_port(port_that(&fleet.handed, never_sent(Unsent::WrongKey)));
    let refusal = af.machine.client_round().await.expect_err("no round");
    assert_eq!(refusal.1, "door-key");
    assert!(af.machine.client().unwrap().is_some());
    af.machine.set_door_port(port_that(
        &fleet.handed,
        into_the_door(&af.server, &af.sent),
    ));
    assert_eq!(af.machine.client_round().await.unwrap(), 0);
    assert_eq!(fleet.https.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn through_the_real_port_a_machine_joins_the_open_door_by_its_print_and_not_by_another() {
    let (_server_root, server) = fleet_server();
    let app = fleet_app(&server, crew_source(&[]));
    let port = port_of(&turned_on(&app).await);
    // What the page gives the owner on this computer: the address of the door, the id of the server, the code, the print.
    let command = |issued: &Value, print: &str| {
        format!(
            "{} {} {} {print} 50 25",
            issued["origin"].as_str().unwrap(),
            issued["server"].as_str().unwrap(),
            issued["code"].as_str().unwrap()
        )
    };
    let issued = code_from_the_page(&app, "alice", "127.0.0.1:3000").await;
    assert_eq!(issued["origin"], format!("https://127.0.0.1:{port}"));
    let root = Fixture::new();
    let https = Arc::new(AtomicUsize::new(0));
    let machine = lone_computer(&root, counted_https(&https));
    let line = command(&issued, issued["fingerprint"].as_str().unwrap());
    let begun = soon(client::begin(&machine, &line_once(line, &Arc::default()))).await;
    assert_eq!(begun, client::Begun::Joined, "{:?}", machine.door_journal());
    // Another key than the one named: nothing is sent, the line is used up and nothing is tried again.
    let issued = code_from_the_page(&app, "bob", "127.0.0.1:3000").await;
    let other_root = Fixture::new();
    let other = lone_computer(&other_root, counted_https(&https));
    let used = Arc::new(AtomicBool::new(false));
    let line = command(&issued, &"cd".repeat(32));
    let parsed = client::JoinLine::parse(&line).unwrap();
    let refusal = soon(other.join_fleet(&parsed, "Desk", host_of_computer()))
        .await
        .expect_err("not joined");
    assert_eq!(refusal.1, "door-key");
    let begun = soon(client::begin(&other, &line_once(line, &used))).await;
    assert_eq!(begun, client::Begun::Refused);
    assert!(used.load(Ordering::SeqCst));
    assert!(other.client().unwrap().is_none());
    assert!(!journal_has(&server, &other.identity.id));
    assert_eq!(https.load(Ordering::SeqCst), 0);
    turned_off(&app).await;
}
