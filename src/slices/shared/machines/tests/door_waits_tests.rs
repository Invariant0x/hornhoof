// ---- The server's side of the port: without it no door, and on a new installation the door waits to be published ----

#[tokio::test]
async fn without_the_port_the_door_cannot_be_turned_on_and_nothing_changes() {
    let root = Fixture::new();
    let source = root.source();
    source.set_door_port(None);
    let app = fleet_app(&source, crew_source(&[]));
    let before = kept_fleet(&source);
    let (status, told) = chosen(&app, on_loopback()).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{told}");
    assert_eq!(told, json!({"error": "door-not-connected"}));
    assert_eq!(kept_fleet(&source), before);
    assert!(!door_key_of(&root).exists());
    let (status, told) = call(&app, the_owner(), false, "GET", "/fleet/door", None).await;
    assert_eq!((status, told), (StatusCode::OK, json!({"enabled": false})));
    turned_off(&app).await;
    // The book of an installation that had the port says on: that is not told as off, and it can still be turned off.
    door_chosen(&source);
    let (status, told) = call(&app, the_owner(), false, "GET", "/fleet/door", None).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{told}");
    assert_eq!(told, json!({"error": "door-not-connected"}));
    turned_off(&app).await;
}

#[tokio::test]
async fn a_port_below_1024_is_refused_and_the_door_and_the_book_are_as_they_were() {
    let root = Fixture::new();
    let source = root.source();
    let app = fleet_app(&source, crew_source(&[]));
    let port = port_of(&turned_on(&app).await);
    let before = kept_fleet(&source);
    for low in [1, 80, 1023] {
        let mut body = on_loopback();
        body["port"] = json!(low);
        let (status, told) =
            call(&app, the_owner(), false, "POST", "/fleet/door", Some(body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{low}: {told}");
        assert_eq!(kept_fleet(&source), before, "{low}");
        assert!(source.door_listening());
    }
    assert!(
        tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .is_ok()
    );
    turned_off(&app).await;
}

/// A new installation: the launcher says what the computer has and publishes no door yet.
fn not_published_yet(dir: &Shared) {
    dir.set_host_env(Arc::new(|name| {
        (name == client::ENV_CPUS).then(|| "8".to_owned())
    }));
}
fn on_the_lan(port: Option<u16>) -> Value {
    let mut body = json!({"enabled": true, "bind": DOOR_BIND, "cidr": "192.168.1.0/24"});
    if let Some(port) = port {
        body["port"] = json!(port);
    }
    body
}
async fn chosen(app: &Router, body: Value) -> (StatusCode, Value) {
    call(app, the_owner(), false, "POST", "/fleet/door", Some(body)).await
}

#[tokio::test]
async fn on_a_new_installation_the_choice_is_kept_and_the_door_waits_for_the_next_opening() {
    let root = Fixture::new();
    let source = root.source();
    not_published_yet(&source);
    let app = fleet_app(&source, crew_source(&[]));
    let (status, told) = chosen(&app, on_the_lan(Some(0))).await;
    assert_eq!(status, StatusCode::OK, "{told}");
    assert_eq!(told["listening"], false);
    assert_eq!(told["port"], 47100);
    assert_eq!(told["origin"], DOOR_ORIGIN);
    assert!(told["fingerprint"].as_str().is_some_and(|p| p.len() == 64));
    let (status, state) = call(&app, the_owner(), false, "GET", "/fleet/door", None).await;
    assert_eq!((status, &state), (StatusCode::OK, &told));
    // The port sent; then the one the book has; 0 is a port that was not sent.
    for (sent, kept) in [(Some(50000), 50000), (None, 50000), (Some(0), 50000)] {
        let (status, told) = chosen(&app, on_the_lan(sent)).await;
        assert_eq!(status, StatusCode::OK, "{sent:?}: {told}");
        assert_eq!(
            (&told["port"], &told["listening"]),
            (&json!(kept), &json!(false))
        );
        assert_eq!(source.read(|book| book.fleet.door.port).unwrap(), kept);
    }
}

#[tokio::test]
async fn an_address_of_this_computer_alone_cannot_wait_to_be_published() {
    let root = Fixture::new();
    let source = root.source();
    not_published_yet(&source);
    let app = fleet_app(&source, crew_source(&[]));
    let before = kept_fleet(&source);
    for (bind, cidr) in [
        ("127.0.0.1", "127.0.0.0/8"),
        ("127.3.2.1", "127.0.0.0/8"),
        ("::1", "::1/128"),
        // The same address as a dual-stack socket writes it: the network lets it in, and it is still this computer alone.
        ("::ffff:127.0.0.1", "127.0.0.0/8"),
    ] {
        let (status, told) =
            chosen(&app, json!({"enabled": true, "bind": bind, "cidr": cidr})).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bind}: {told}");
        assert_eq!(kept_fleet(&source), before, "{bind}");
    }
    assert!(!door_key_of(&root).exists());
}

#[tokio::test]
async fn a_port_below_1024_is_not_kept_to_be_published_either() {
    let root = Fixture::new();
    let source = root.source();
    not_published_yet(&source);
    let app = fleet_app(&source, crew_source(&[]));
    let before = kept_fleet(&source);
    for low in [1, 80, 1023] {
        let (status, told) = chosen(&app, on_the_lan(Some(low))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{low}: {told}");
        assert_eq!(kept_fleet(&source), before, "{low}");
    }
    assert!(!door_key_of(&root).exists());
}

#[tokio::test]
async fn a_door_that_waits_is_still_chosen_after_a_start_that_publishes_nothing() {
    let root = Fixture::new();
    let first = root.source();
    not_published_yet(&first);
    let app = fleet_app(&first, crew_source(&[]));
    let (status, told) = chosen(&app, on_the_lan(None)).await;
    assert_eq!(status, StatusCode::OK, "{told}");
    let again = root.source();
    not_published_yet(&again);
    door::resume(&again);
    soon(async {
        while !again
            .door_journal()
            .iter()
            .any(|line| line.contains("waits"))
        {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await;
    let kept = again.read(|book| book.fleet.door.clone()).unwrap();
    assert_eq!((kept.enabled, kept.port), (true, 47100));
    assert!(!again.door_listening());
}

#[tokio::test]
async fn while_the_door_waits_no_new_command_is_given_on_this_computer_and_the_old_code_stays() {
    let root = Fixture::new();
    let source = root.source();
    not_published_yet(&source);
    let app = fleet_app(&source, crew_source(&[]));
    let earlier = code_from_the_page(&app, "alice", "127.0.0.1:3000").await;
    let (status, told) = chosen(&app, on_the_lan(None)).await;
    assert_eq!(status, StatusCode::OK, "{told}");
    let before = kept_fleet(&source);
    let (status, told) = call(
        &app,
        person_access("alice", false),
        false,
        "POST",
        "/fleet/code",
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{told}");
    assert_eq!(told, json!({"error": "door-waits"}));
    assert_eq!(kept_fleet(&source), before);
    let (status, pending) = call(
        &app,
        person_access("alice", false),
        false,
        "GET",
        "/fleet/code",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{pending}");
    assert_eq!(pending["expiresAt"], earlier["expiresAt"]);
    // Whoever came by the published address is given that address, as before.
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
    assert_eq!(issued["origin"], ORIGIN);
    assert!(issued.get("fingerprint").is_none());
}
