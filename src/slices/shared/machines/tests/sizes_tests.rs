// ---- F69 step 2a: what a machine sends up fits the door, the model's request and answer go in parts, the packets of a machine are counted in memory ----

/// A command of a machine as its transport posts it: signed, to `/inbound` of the slice's own router with its limit of a body. The status of the answer
/// on the wire, the status in the receipt (0 when none came) and the size of the body posted.
async fn posted(server: &Shared, machine: &Shared, command: Command) -> (StatusCode, u16, usize) {
    let (port, _) = providers();
    let app = routes(Some(server.clone()))
        .layer(Extension(port))
        .layer(Extension(Publication::new(443, Some(ORIGIN.into()))))
        .layer(Extension(access(false, true)));
    let body = serde_json::to_vec(&fleet_wire(machine, server, command)).unwrap();
    let size = body.len();
    let request = Request::post("/inbound")
        .header(header::HOST, "studio.example")
        .header(header::CONTENT_TYPE, "application/json")
        .header("x-hornhoof", "machine/1")
        .body(Body::from(body))
        .unwrap();
    let response = app.oneshot(request).await.unwrap();
    let status = response.status();
    let raw = to_bytes(response.into_body(), 512 * 1024).await.unwrap();
    let receipt = serde_json::from_slice::<Envelope>(&raw)
        .ok()
        .and_then(|reply| {
            reply
                .verify::<Receipt>(REPLY, Some(&server.identity.id))
                .ok()
        })
        .map_or(0, |(_, receipt)| receipt.status);
    (status, receipt, size)
}
#[tokio::test]
async fn a_packet_is_admitted_once_without_writing_the_book_and_8192_of_a_machine_fill_the_window()
{
    let (root, server) = fleet_server();
    let app = fleet_app(&server, crew_source(&[]));
    let (_a, machine, _) = enrolled(&server, &app, "alice").await;
    let id = machine.identity.id.clone();
    let written = || root.own().stat("links.json").unwrap().modified;
    let before = written();
    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    // A command that changes nothing (no such agent): it is admitted, then refused.
    let of_nobody = Command::Vault {
        agent: "none".into(),
        name: None,
        reason: None,
        tool: None,
    };
    assert_eq!(ask(&server, &machine, of_nobody).await.0, 403);
    assert_eq!(server.read(|book| book.fleet.replay[&id].len()).unwrap(), 1);
    assert_eq!(written(), before, "admitting a packet writes nothing");
    // The same packet again is refused, the protection stands in memory.
    let wire = fleet_wire(&machine, &server, poll(None));
    assert_eq!(answer(&server, &machine, wire.clone()).await.0, 200);
    assert_eq!(answer(&server, &machine, wire).await.0, 403);
    let fill = |count: usize| {
        server.forget(|book| {
            let window = book.fleet.replay.entry(id.clone()).or_default();
            window.clear();
            for n in 0..count {
                window.insert(format!("n{n}"), now() + 90);
            }
        });
    };
    fill(8191);
    assert_eq!(ask(&server, &machine, poll(None)).await.0, 200);
    assert_eq!(
        ask(&server, &machine, poll(None)).await,
        (429, json!({"error": "limit"}))
    );
}

#[tokio::test]
async fn a_hello_and_a_poll_that_change_nothing_kept_do_not_wait_for_the_disk() {
    let (root, server) = fleet_server();
    let app = fleet_app(&server, crew_source(&[]));
    let (_a, machine, _) = enrolled(&server, &app, "alice").await;
    let written = || root.own().stat("links.json").unwrap().modified;
    assert_eq!(ask(&server, &machine, hello()).await.0, 200);
    let before = written();
    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    assert_eq!(ask(&server, &machine, hello()).await.0, 200);
    assert_eq!(ask(&server, &machine, poll(None)).await.0, 200);
    assert_eq!(written(), before);
}

// ---- F69 step 2b: the line is told the server's own refusal; a call that cannot be queued does not take a turn ----

#[tokio::test]
async fn a_command_of_a_call_that_no_longer_lives_is_told_the_full_window_at_once_and_not_sent_again()
 {
    let af = afleet(None).await;
    let id = af.id.clone();
    af.server.forget(|book| {
        let window = book.fleet.replay.entry(id).or_default();
        for n in 0..8192 {
            window.insert(format!("n{n}"), now() + 600);
        }
    });
    let before = af.sent.lock().unwrap().len();
    let server = af.server.identity.id.clone();
    let receipt = af
        .machine
        .exchange_waiting(&server, &client::spoken_by(ORIGIN), || false, || poll(None))
        .await
        .unwrap();
    assert_eq!(
        (receipt.status, receipt.data),
        (429, json!({"error": "limit"}))
    );
    assert_eq!(af.sent.lock().unwrap().len(), before + 1);
}

/// A tool of the ship asked from a joined computer has no term; a secret asked by the same road keeps the term of
/// the links.
#[tokio::test]
async fn a_tool_of_the_ship_is_waited_for_by_no_clock() {
    let root = Fixture::new();
    let told = Arc::new(Mutex::new(Vec::new()));
    let seen = told.clone();
    let machine = Directory::open(
        &root.own(),
        Arc::new(move |_, _, seconds| {
            seen.lock().unwrap().push(seconds);
            Box::pin(async { Err(Error::UNREACHABLE) })
        }),
    )
    .unwrap();
    let remote = directory::Remote {
        origin: ORIGIN.into(),
        print: None,
    };
    for tool in [Some(json!({"name": "run_on_computer"})), None] {
        let command = Command::Vault {
            agent: "a1".into(),
            name: None,
            reason: None,
            tool,
        };
        assert!(machine.exchange("ship", &remote, command).await.is_err());
    }
    assert_eq!(
        *told.lock().unwrap(),
        [u64::MAX, app_core::deadlines::PEER_SECS]
    );
}
