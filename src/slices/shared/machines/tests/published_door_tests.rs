// ---- F69 door side, step 3: the door the launcher publishes is listened on at the container's own address ----

fn door_env(addr: &str, port: &str, filter: Option<&str>) -> client::HostEnv {
    let mut pairs = vec![
        ("HORNHOOF_DOOR_ADDR", addr.to_owned()),
        ("HORNHOOF_DOOR_PORT", port.to_owned()),
    ];
    if let Some(filter) = filter {
        pairs.push(("HORNHOOF_DOOR_FILTER", filter.to_owned()));
    }
    Arc::new(move |name| {
        pairs
            .iter()
            .find(|(known, _)| *known == name)
            .map(|(_, value)| value.clone())
    })
}
fn free_port() -> u16 {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}
fn on_at(bind: &str, port: Option<u16>) -> Value {
    let mut body = json!({"enabled": true, "bind": bind, "cidr": "127.0.0.0/8"});
    if let Some(port) = port {
        body["port"] = json!(port);
    }
    body
}
async fn chose(app: &Router, body: Value) -> (StatusCode, Value) {
    call(app, the_owner(), false, "POST", "/fleet/door", Some(body)).await
}

#[test]
fn what_the_host_publishes_is_read_exactly_and_a_host_that_is_wrong_is_not_one_that_publishes_nothing()
 {
    let none: client::HostEnv = Arc::new(|_| None);
    assert_eq!(door::Published::from_env(&none), Ok(None));
    let read = |addr: &str, port: &str, filter: Option<&str>| {
        door::Published::from_env(&door_env(addr, port, filter))
    };
    let at = |addr: &str, port, filter| {
        Ok(Some(door::Published {
            addr: addr.parse().unwrap(),
            port,
            filter,
        }))
    };
    assert_eq!(
        read("192.168.1.5", "48080", None),
        at("192.168.1.5", 48080, false)
    );
    assert_eq!(
        read("192.168.1.5", "48080", Some("1")),
        at("192.168.1.5", 48080, true)
    );
    assert_eq!(
        read("fd00::5", "1024", Some("0")),
        at("fd00::5", 1024, false)
    );
    assert_eq!(
        read("127.0.0.1", "65535", Some("1")),
        at("127.0.0.1", 65535, true)
    );
    for (addr, port, filter) in [
        ("0.0.0.0", "48080", None),
        ("::", "48080", None),
        ("nonsense", "48080", None),
        ("192.168.1.5:80", "48080", None),
        ("", "48080", None),
        // The launcher publishes a port from 1024 to 65535: 0 would be a door on a port nobody published, a door that does not work.
        ("192.168.1.5", "0", None),
        ("127.0.0.1", "0", Some("1")),
        ("192.168.1.5", "80", None),
        ("192.168.1.5", "1023", None),
        ("192.168.1.5", "70000", None),
        ("192.168.1.5", "-1", None),
        ("192.168.1.5", "80x", None),
        ("192.168.1.5", "", None),
        ("192.168.1.5", "48080", Some("yes")),
        ("192.168.1.5", "48080", Some("2")),
        ("192.168.1.5", "48080", Some("")),
    ] {
        assert!(
            read(addr, port, filter).is_err(),
            "{addr} {port} {filter:?}"
        );
    }
    // One of the two alone is wrong too.
    let only_addr: client::HostEnv =
        Arc::new(|name| (name == "HORNHOOF_DOOR_ADDR").then(|| "192.168.1.5".to_owned()));
    let only_port: client::HostEnv =
        Arc::new(|name| (name == "HORNHOOF_DOOR_PORT").then(|| "48080".to_owned()));
    assert!(door::Published::from_env(&only_addr).is_err());
    assert!(door::Published::from_env(&only_port).is_err());
    // A filter without a door is nothing.
    let only_filter: client::HostEnv =
        Arc::new(|name| (name == "HORNHOOF_DOOR_FILTER").then(|| "1".to_owned()));
    assert_eq!(door::Published::from_env(&only_filter), Ok(None));
}

#[test]
fn the_container_finds_its_own_address_without_sending_anything_and_the_network_let_in_is_judged_only_when_the_host_says_so()
 {
    assert_eq!(
        door::container_address("127.0.0.1".parse().unwrap()).unwrap(),
        "127.0.0.1".parse::<std::net::IpAddr>().unwrap()
    );
    let chosen = app_platform::ports::door::Net::parse("192.168.1.0/24").unwrap();
    let own: std::net::IpAddr = "172.17.0.2".parse().unwrap();
    let ip = |text: &str| text.parse::<std::net::IpAddr>().unwrap();
    // Judged: the owner's network, and a peer outside it is not let in.
    let judged = door::allowed_for(true, chosen, own);
    assert_eq!(judged, chosen);
    assert!(judged.contains(ip("192.168.1.9")) && !judged.contains(ip("172.17.0.1")));
    // Not judged (the peer's address is the gateway's): the half of the address space the container is in: the gateway of the bridge and
    // the one of a virtual machine are in it, and the container's own address is.
    let open = door::allowed_for(false, chosen, own);
    for peer in ["172.17.0.1", "192.168.65.1", "172.17.0.2", "203.0.113.9"] {
        assert!(open.contains(ip(peer)), "{peer}");
    }
    assert!(!open.contains(ip("10.0.0.1")), "the other half is not");
    let low = door::allowed_for(false, chosen, ip("10.0.0.7"));
    assert!(low.contains(ip("10.0.0.1")) && !low.contains(ip("172.17.0.1")));
    let v6 = door::allowed_for(false, chosen, ip("fd00::2"));
    assert!(v6.contains(ip("fd00::1")) && !v6.contains(ip("172.17.0.1")));
}

#[tokio::test]
async fn a_door_the_host_published_is_listened_on_at_the_published_port_and_closed_when_turned_off()
{
    let root = Fixture::new();
    let source = root.source();
    let port = free_port();
    source.set_host_env(door_env("127.0.0.1", &port.to_string(), Some("1")));
    let app = fleet_app(&source, crew_source(&[]));
    // The choice may leave the port out: the host's is the port.
    let (status, told) = chose(&app, on_at("127.0.0.1", None)).await;
    assert_eq!(status, StatusCode::OK, "{told}");
    assert_eq!(
        (told["listening"].as_bool(), port_of(&told)),
        (Some(true), port)
    );
    assert_eq!(told["origin"], format!("https://127.0.0.1:{port}"));
    assert!(
        tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .is_ok()
    );
    let (_, state) = call(&app, the_owner(), false, "GET", "/fleet/door", None).await;
    assert_eq!(state, told, "what is told is what is the case");
    turned_off(&app).await;
    assert!(nothing_listens(port).await);
}

#[tokio::test]
async fn a_choice_the_published_door_is_not_waits_for_the_next_opening_and_nothing_listens() {
    let root = Fixture::new();
    let source = root.source();
    let port = free_port();
    source.set_host_env(door_env("127.0.0.1", &port.to_string(), None));
    let app = fleet_app(&source, crew_source(&[]));
    // Another interface than the one published, and another port than the one published: chosen and kept in the book, not listened on.
    let other = free_port();
    for body in [on_at("127.0.0.2", None), on_at("127.0.0.1", Some(other))] {
        let (status, told) = chose(&app, body.clone()).await;
        assert_eq!(status, StatusCode::OK, "{told}");
        assert_eq!(told["listening"], false, "{told}");
        assert_eq!(told["enabled"], true);
        let chosen = source.read(|book| book.fleet.door.clone()).unwrap();
        assert_eq!(
            (chosen.enabled, chosen.bind.as_str()),
            (true, body["bind"].as_str().unwrap())
        );
        assert!(nothing_listens(port).await && nothing_listens(other).await);
        let (_, state) = call(&app, the_owner(), false, "GET", "/fleet/door", None).await;
        assert_eq!(state, told);
    }
    assert!(
        source
            .door_journal()
            .iter()
            .any(|line| line.contains("next opening"))
    );
    // The address of the host goes to the owner command as chosen.
    let (code, out, _) = machines(&source, "door", &[], "");
    assert_eq!(
        (code, out),
        (
            0,
            format!("{{\"door\":{{\"addr\":\"127.0.0.1\",\"port\":{other}}}}}\n")
        )
    );
}

#[tokio::test]
async fn a_host_that_publishes_wrongly_stops_the_choice_whole() {
    let root = Fixture::new();
    let source = root.source();
    let before = kept_fleet(&source);
    let only_addr: client::HostEnv =
        Arc::new(|name| (name == "HORNHOOF_DOOR_ADDR").then(|| "127.0.0.1".to_owned()));
    source.set_host_env(only_addr);
    let app = fleet_app(&source, crew_source(&[]));
    let (status, told) = chose(&app, on_at("127.0.0.1", None)).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{told}");
    assert_eq!(told, json!({"error": "host-door"}));
    assert_eq!(kept_fleet(&source), before, "nothing was chosen");
}

#[tokio::test]
async fn at_the_start_the_door_the_book_says_is_on_is_listened_on_where_the_host_published_it() {
    let root = Fixture::new();
    let first = root.source();
    let app = fleet_app(&first, crew_source(&[]));
    let port = free_port();
    // Chosen with nothing published: chosen, and as before, listened on at the interface chosen (the port the book then has).
    first.set_host_env(door_env("127.0.0.1", &port.to_string(), None));
    let told = turned_on(&app).await;
    assert_eq!(port_of(&told), port);
    turned_off(&app).await;
    drop(app);
    drop(first);
    // The server starts again: the book says on (set below), the host publishes the port: it listens, with nothing asked.
    let second = root.source();
    second
        .update(|book| {
            book.fleet.door = door::Choice {
                enabled: true,
                bind: "127.0.0.1".into(),
                cidr: "127.0.0.0/8".into(),
                port,
            };
            Ok(())
        })
        .unwrap();
    second.set_host_env(door_env("127.0.0.1", &port.to_string(), Some("1")));
    door::resume(&second);
    for _ in 0..100 {
        if tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .is_ok()
        {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(
        tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .is_ok()
    );
    // Its address is not in the network the owner let in: it is not listened on, and the journal says so.
    let third_root = Fixture::new();
    let third = third_root.source();
    third
        .update(|book| {
            book.fleet.door = door::Choice {
                enabled: true,
                bind: "10.9.9.9".into(),
                cidr: "127.0.0.0/8".into(),
                port: 0,
            };
            Ok(())
        })
        .unwrap();
    let other = free_port();
    third.set_host_env(door_env("10.9.9.9", &other.to_string(), Some("1")));
    door::resume(&third);
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(nothing_listens(other).await);
    assert!(
        third
            .door_journal()
            .iter()
            .any(|line| line.contains("not in the network"))
    );
}
