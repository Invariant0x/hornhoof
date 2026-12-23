// ---- The door of the machines (logic/door.rs): the owner's choice, the key, the command to add a machine, and what the door does with
// an envelope. The listener itself is the platform's and has its own tests; here it is only seen to be turned on, off and told of. ----

fn the_owner() -> Access {
    person_access("captain", true)
}
fn on_loopback() -> Value {
    json!({"enabled": true, "bind": "127.0.0.1", "cidr": "127.0.0.0/8"})
}
fn door_key_of(root: &Fixture) -> std::path::PathBuf {
    root.0.path().join("machines/door.pk8")
}
fn port_of(told: &Value) -> u16 {
    told["port"].as_u64().expect("a port") as u16
}
fn hex_of(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
/// The key, and the seed in it, as hex and as base64: anything of the key that could be written out.
fn the_key_in_every_form(key: &[u8]) -> Vec<String> {
    use base64::{
        Engine,
        engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    };
    [key, &key[16..48]]
        .into_iter()
        .flat_map(|part| {
            [
                hex_of(part),
                STANDARD.encode(part),
                URL_SAFE_NO_PAD.encode(part),
            ]
        })
        .collect()
}
async fn turned_on(app: &Router) -> Value {
    let (status, told) = call(
        app,
        the_owner(),
        false,
        "POST",
        "/fleet/door",
        Some(on_loopback()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{told}");
    told
}
async fn turned_off(app: &Router) {
    let (status, told) = call(
        app,
        the_owner(),
        false,
        "POST",
        "/fleet/door",
        Some(json!({"enabled": false})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{told}");
    assert_eq!(told, json!({"enabled": false}));
}
/// True when nothing accepts a connection on the port, within a couple of seconds of it being closed.
async fn nothing_listens(port: u16) -> bool {
    for _ in 0..60 {
        if tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .is_err()
        {
            return true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    false
}
/// A code of a person for the computer they are on, as the page asks for it.
async fn code_from_the_page(app: &Router, person: &str, host: &str) -> Value {
    let (status, issued) = call_hosts(
        app,
        person_access(person, false),
        false,
        &[host],
        "POST",
        "/fleet/code",
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{issued}");
    issued
}

#[tokio::test]
async fn the_door_is_off_until_the_owner_turns_it_on_and_the_owner_is_told_so() {
    let root = Fixture::new();
    let source = root.source();
    let app = fleet_app(&source, crew_source(&[]));
    assert!(!source.read(|book| book.fleet.door.enabled).unwrap());
    let (status, told) = call(&app, the_owner(), false, "GET", "/fleet/door", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(told, json!({"enabled": false}));
    assert!(
        source.door_journal().is_empty(),
        "a door that was never on has said nothing"
    );
}

#[tokio::test]
async fn any_member_can_manage_the_door_but_delegated_and_anonymous_requests_cannot() {
    let root = Fixture::new();
    let source = root.source();
    let app = fleet_app(&source, crew_source(&[]));
    let before = kept_fleet(&source);
    let cases = || {
        vec![
            (
                "an agent acting for the owner",
                person_access("captain", true),
                true,
                StatusCode::FORBIDDEN,
            ),
            ("nobody", signed_out(), false, StatusCode::UNAUTHORIZED),
        ]
    };
    for (method, body) in [("GET", None), ("POST", Some(on_loopback()))] {
        for (who, access, delegated, expected) in cases() {
            let (status, told) =
                call(&app, access, delegated, method, "/fleet/door", body.clone()).await;
            assert_eq!(status, expected, "{who}: {method}: {told}");
        }
    }
    assert_eq!(kept_fleet(&source), before);
    assert!(!source.read(|book| book.fleet.door.enabled).unwrap());
    for who in [person_access("alice", false), external_access("bob", false)] {
        let (status, _) = call(
            &app,
            who,
            false,
            "POST",
            "/fleet/door",
            Some(json!({"enabled":false})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }
}

#[tokio::test]
async fn the_door_is_an_interface_of_this_computer_and_a_private_network_and_nothing_else_is_taken()
{
    let root = Fixture::new();
    let source = root.source();
    let app = fleet_app(&source, crew_source(&[]));
    let before = kept_fleet(&source);
    let with = |bind: &str, cidr: &str| json!({"enabled": true, "bind": bind, "cidr": cidr});
    let refused = [
        ("every interface", with("0.0.0.0", "10.0.0.0/8")),
        ("every interface, v6", with("::", "fd00::/8")),
        (
            "an address that is not this computer's",
            with("8.8.8.8", "10.0.0.0/8"),
        ),
        ("a name", with("localhost", "127.0.0.0/8")),
        (
            "an address with a port",
            with("127.0.0.1:80", "127.0.0.0/8"),
        ),
        ("nothing", with("", "127.0.0.0/8")),
        ("a public network", with("127.0.0.1", "8.8.8.0/24")),
        ("every address", with("127.0.0.1", "0.0.0.0/0")),
        (
            "a network that only begins in the private range",
            with("127.0.0.1", "10.0.0.0/7"),
        ),
        ("just above 172.16/12", with("127.0.0.1", "172.32.0.0/16")),
        ("not a network", with("127.0.0.1", "nonsense")),
        (
            "no interface",
            json!({"enabled": true, "cidr": "127.0.0.0/8"}),
        ),
        ("no network", json!({"enabled": true, "bind": "127.0.0.1"})),
    ];
    for (what, body) in refused {
        let (status, told) =
            call(&app, the_owner(), false, "POST", "/fleet/door", Some(body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{what}: {told}");
    }
    // Anything else in the body is refused too.
    for body in [
        json!({"enabled": true, "bind": "127.0.0.1", "cidr": "127.0.0.0/8", "key": "x"}),
        json!({"enabled": true, "bind": "127.0.0.1", "cidr": "127.0.0.0/8", "origin": "https://evil.example"}),
        json!({"enabled": "yes"}),
        json!({}),
    ] {
        let (status, _) = call(&app, the_owner(), false, "POST", "/fleet/door", Some(body)).await;
        assert!(status.is_client_error(), "{status}");
    }
    assert_eq!(kept_fleet(&source), before, "nothing was chosen");
    assert!(!door_key_of(&root).exists() || !source.read(|book| book.fleet.door.enabled).unwrap());
}

#[tokio::test]
async fn the_door_listens_when_turned_on_and_is_closed_when_turned_off_with_the_same_key_and_the_key_is_nowhere_but_in_its_file()
 {
    let root = Fixture::new();
    let source = root.source();
    let app = fleet_app(&source, crew_source(&[]));
    let told = turned_on(&app).await;
    let port = port_of(&told);
    assert_ne!(port, 0);
    assert_eq!(told["enabled"], true);
    assert_eq!(told["bind"], "127.0.0.1");
    assert_eq!(told["cidr"], "127.0.0.0/8");
    assert_eq!(told["origin"], format!("https://127.0.0.1:{port}"));
    // The key is its own file, owner-only, and the print told is the print of that key.
    let key = fs::read(door_key_of(&root)).unwrap();
    assert_eq!(
        fs::metadata(door_key_of(&root))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    let print = source.door_port().unwrap().fingerprint(&key).unwrap();
    assert_eq!(told["fingerprint"], print);
    assert!(
        tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .is_ok()
    );
    // The choice is in the book; the key is not, nor in any answer, nor in the file of the book.
    let chosen = source.read(|book| book.fleet.door.clone()).unwrap();
    assert_eq!(
        (
            chosen.enabled,
            chosen.bind.as_str(),
            chosen.cidr.as_str(),
            chosen.port
        ),
        (true, "127.0.0.1", "127.0.0.0/8", port)
    );
    let (_, listing) = call(
        &app,
        person_access("alice", false),
        false,
        "GET",
        "/",
        None,
    )
    .await;
    let (_, state) = call(&app, the_owner(), false, "GET", "/fleet/door", None).await;
    assert_eq!(state, told, "what is told is what is the case");
    let book_file =
        fs::read_to_string(root.0.path().join("machines/links.json")).unwrap_or_default();
    for form in the_key_in_every_form(&key) {
        for (where_, text) in [
            ("the book", kept_fleet(&source)),
            ("the book's file", book_file.clone()),
            ("the answer", told.to_string()),
            ("the listing", listing.to_string()),
            ("the state", state.to_string()),
        ] {
            assert!(!text.contains(&form), "the key is in {where_}");
        }
    }
    // Off: the port is closed and the book says so; the key stays as it was.
    turned_off(&app).await;
    assert!(nothing_listens(port).await);
    assert!(!source.read(|book| book.fleet.door.enabled).unwrap());
    let (_, state) = call(&app, the_owner(), false, "GET", "/fleet/door", None).await;
    assert_eq!(state, json!({"enabled": false}));
    assert_eq!(fs::read(door_key_of(&root)).unwrap(), key);
    // On again: the same print, so the machines that hold it need nothing.
    let again = turned_on(&app).await;
    assert_eq!(again["fingerprint"], told["fingerprint"]);
    assert_eq!(fs::read(door_key_of(&root)).unwrap(), key);
    turned_off(&app).await;
    assert!(nothing_listens(port_of(&again)).await);
}

#[tokio::test]
async fn a_key_file_that_others_can_read_is_not_used_and_the_door_stays_off() {
    let root = Fixture::new();
    let source = root.source();
    let app = fleet_app(&source, crew_source(&[]));
    let port = port_of(&turned_on(&app).await);
    turned_off(&app).await;
    assert!(nothing_listens(port).await);
    fs::set_permissions(door_key_of(&root), fs::Permissions::from_mode(0o644)).unwrap();
    let (status, told) = call(
        &app,
        the_owner(),
        false,
        "POST",
        "/fleet/door",
        Some(on_loopback()),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{told}");
    assert!(!source.read(|book| book.fleet.door.enabled).unwrap());
    assert!(nothing_listens(port).await);
}

#[tokio::test]
async fn the_command_to_add_a_machine_carries_the_door_and_its_print_when_it_is_on_and_no_lan_address_when_it_is_off()
 {
    let root = Fixture::new();
    let source = root.source();
    let app = fleet_app(&source, crew_source(&[]));
    // Without a dedicated listener the other machine uses the published HTTPS address.
    let off = code_from_the_page(&app, "alice", "127.0.0.1:3000").await;
    assert_eq!(off["origin"], ORIGIN);
    assert!(off.get("fingerprint").is_none());
    // On: the address is the door's, from the book, and whatever Host the request carries changes nothing.
    let door = turned_on(&app).await;
    let origin = door["origin"].as_str().unwrap().to_owned();
    for host in ["127.0.0.1:3000", "10.9.9.9:3000", "localhost"] {
        let issued = code_from_the_page(&app, "alice", host).await;
        assert_eq!(issued["origin"], origin.as_str(), "{host}");
        assert_eq!(issued["installer"], ORIGIN);
        assert_eq!(issued["fingerprint"], door["fingerprint"], "{host}");
        assert_eq!(
            issued
                .as_object()
                .unwrap()
                .keys()
                .cloned()
                .collect::<BTreeSet<_>>(),
            BTreeSet::from(
                [
                    "code",
                    "origin",
                    "expiresAt",
                    "fingerprint",
                    "installer",
                    "server"
                ]
                .map(str::to_owned)
            )
        );
        assert_eq!(issued["server"], source.identity.id.as_str());
    }
    assert!(kept_fleet(&source).contains(&origin));
    // The published way is the published address, as before, and no door in it.
    let (status, published) = call_hosts(
        &app,
        external_access("alice", false),
        false,
        &["studio.example"],
        "POST",
        "/fleet/code",
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(published["origin"], ORIGIN);
    assert!(published.get("fingerprint").is_none());
    // Off again: no address of the door, not in the answer and not in the next code.
    turned_off(&app).await;
    let after = code_from_the_page(&app, "alice", "127.0.0.1:3000").await;
    assert_eq!(after["origin"], ORIGIN);
    assert!(after.get("fingerprint").is_none());
    assert!(!after.to_string().contains(&origin));
}

/// A packet signed by the machine for the address given.
fn signed_for(machine: &Shared, server: &Shared, origin: &str, command: Command) -> Envelope {
    let packet = Packet {
        to: server.identity.id.clone(),
        origin: origin.into(),
        grant: String::new(),
        nonce: nonce().unwrap(),
        issued: now(),
        command,
    };
    machine.identity.sign(REQUEST, &packet).unwrap()
}
async fn at_the_door(server: &Shared, body: Vec<u8>) -> (StatusCode, axum::body::Bytes) {
    server.door_handle(axum::body::Bytes::from(body)).await
}
/// What the door says of an envelope: the HTTP status, and when it is a signed receipt (checked to be the server's, for that machine)
/// what the receipt says.
type Told = (u16, Option<(u16, Value)>);
async fn sent(server: &Shared, machine: &Shared, wire: &Envelope) -> Told {
    let (http, body) = at_the_door(server, serde_json::to_vec(wire).unwrap()).await;
    if http != StatusCode::OK {
        return (http.as_u16(), None);
    }
    let reply: Envelope = serde_json::from_slice(&body).expect("an envelope");
    let (from, receipt) = reply
        .verify::<Receipt>(REPLY, Some(&server.identity.id))
        .expect("signed by the server");
    assert_eq!(from, server.identity.id);
    assert_eq!(receipt.to, machine.identity.id);
    (200, Some((receipt.status, receipt.data)))
}
async fn through_the_door(
    server: &Shared,
    machine: &Shared,
    origin: &str,
    command: Command,
) -> Told {
    sent(
        server,
        machine,
        &signed_for(machine, server, origin, command),
    )
    .await
}
/// The door gave nothing: the HTTP status was 403, or the receipt says 403.
fn refused(told: &Told) -> bool {
    told.0 == 403 || told.1.as_ref().is_some_and(|(status, _)| *status == 403)
}
/// A computer that joined through the door with a code issued for it; the fixture of the computer is held by the caller.
async fn joined_at_the_door(
    server: &Shared,
    app: &Router,
    origin: &str,
    person: &str,
) -> (Fixture, Shared, Value, String) {
    let issued = code_from_the_page(app, person, "127.0.0.1:3000").await;
    let code = issued["code"].as_str().unwrap().to_owned();
    let (held, machine) = computer();
    let (http, told) =
        through_the_door(server, &machine, origin, join_as(&code, gives(50, 50))).await;
    assert_eq!(http, 200);
    let (status, joined) = told.expect("a receipt");
    assert_eq!(status, 200, "{joined}");
    (held, machine, joined, code)
}

#[tokio::test]
async fn a_machine_joins_and_works_through_the_door_with_the_commands_of_the_fleet_and_no_other() {
    let root = Fixture::new();
    let server = root.source();
    server.set_poll_hold(std::time::Duration::ZERO);
    let app = fleet_app(&server, crew_source(&[]));
    let origin = turned_on(&app).await["origin"].as_str().unwrap().to_owned();
    let (_held, machine, joined, code) = joined_at_the_door(&server, &app, &origin, "alice").await;
    assert_eq!(joined["machineId"], machine.identity.id);
    assert_eq!(joined["owner"], "alice");
    assert!(
        joined["projectKey"]
            .as_str()
            .is_some_and(|key| !key.is_empty())
    );
    for (what, command) in [("hello", hello()), ("poll", poll(None))] {
        let (http, told) = through_the_door(&server, &machine, &origin, command).await;
        assert_eq!(
            (http, told.map(|(status, _)| status)),
            (200, Some(200)),
            "{what}"
        );
    }
    // The code was for one computer, once.
    let (_other_held, other) = computer();
    let used = through_the_door(&server, &other, &origin, join_as(&code, gives(50, 50))).await;
    assert!(refused(&used), "{used:?}");
    // A code that was issued for the published address is not for the door, and a packet that names another address than the
    // door's is refused whoever signed it.
    let published = code_of(&app, "bob").await;
    let (_third_held, third) = computer();
    let elsewhere =
        through_the_door(&server, &third, &origin, join_as(&published, gives(50, 50))).await;
    assert!(refused(&elsewhere), "{elsewhere:?}");
    let named_else = through_the_door(&server, &machine, ORIGIN, hello()).await;
    assert!(refused(&named_else), "{named_else:?}");
    // Not an envelope, an envelope with more in it, or one whose signature is not for what it carries.
    for (what, body) in [
        ("empty", Vec::new()),
        ("not json", b"not json".to_vec()),
        ("binary", vec![0xff; 64]),
        (
            "a field more",
            br#"{"key":"a","data":"b","signature":"c","extra":1}"#.to_vec(),
        ),
    ] {
        assert_eq!(
            at_the_door(&server, body).await.0,
            StatusCode::BAD_REQUEST,
            "{what}"
        );
    }
    let wire = signed_for(&machine, &server, &origin, hello());
    let mut forged = wire.clone();
    forged.signature = wire.data.clone();
    assert_eq!(sent(&server, &machine, &forged).await, (403, None));
    // The same envelope twice is one request.
    assert_eq!(
        sent(&server, &machine, &wire)
            .await
            .1
            .map(|(status, _)| status),
        Some(200)
    );
    assert!(refused(&sent(&server, &machine, &wire).await));
}

#[tokio::test]
async fn a_machine_that_leaves_or_is_revoked_is_told_so_at_the_door_at_once() {
    let root = Fixture::new();
    let server = root.source();
    server.set_poll_hold(std::time::Duration::ZERO);
    let app = fleet_app(&server, crew_source(&[]));
    let origin = turned_on(&app).await["origin"].as_str().unwrap().to_owned();
    let revoked = json!({"error": "revoked"});
    // Leave.
    let (_held, leaver, _, _) = joined_at_the_door(&server, &app, &origin, "alice").await;
    let (http, told) = through_the_door(&server, &leaver, &origin, hello()).await;
    assert_eq!((http, told.map(|(status, _)| status)), (200, Some(200)));
    let (http, told) = through_the_door(&server, &leaver, &origin, Command::Leave).await;
    assert_eq!((http, told.map(|(status, _)| status)), (200, Some(200)));
    for command in [hello(), poll(None), Command::Leave] {
        let (http, told) = through_the_door(&server, &leaver, &origin, command).await;
        assert_eq!((http, told), (200, Some((403, revoked.clone()))));
    }
    // The person who owns a machine revokes it from the page; the next thing it asks is refused.
    let (_held, revoked_one, _, _) = joined_at_the_door(&server, &app, &origin, "bob").await;
    let (status, _) = call(
        &app,
        person_access("bob", false),
        false,
        "POST",
        "/fleet/revoke",
        Some(json!({"machine": revoked_one.identity.id})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    for command in [hello(), poll(None)] {
        let (http, told) = through_the_door(&server, &revoked_one, &origin, command).await;
        assert_eq!((http, told), (200, Some((403, revoked.clone()))));
    }
}

#[tokio::test]
async fn a_door_that_is_off_takes_nothing_even_from_a_machine_of_the_fleet() {
    let root = Fixture::new();
    let server = root.source();
    let app = fleet_app(&server, crew_source(&[]));
    let origin = turned_on(&app).await["origin"].as_str().unwrap().to_owned();
    let (_held, machine, _, _) = joined_at_the_door(&server, &app, &origin, "alice").await;
    turned_off(&app).await;
    for (what, address) in [
        ("the address of the door", origin.as_str()),
        ("the published one", ORIGIN),
    ] {
        let told = through_the_door(&server, &machine, address, hello()).await;
        assert_eq!(told, (403, None), "{what}");
    }
    let before = kept_fleet(&server);
    assert_eq!(
        through_the_door(&server, &machine, &origin, poll(None)).await,
        (403, None)
    );
    assert_eq!(kept_fleet(&server), before);
}

#[tokio::test]
async fn the_journal_of_the_door_has_the_machine_the_command_and_the_code_of_the_answer_and_no_secret()
 {
    let root = Fixture::new();
    let server = root.source();
    server.set_poll_hold(std::time::Duration::ZERO);
    let app = fleet_app(&server, crew_source(&[]));
    let origin = turned_on(&app).await["origin"].as_str().unwrap().to_owned();
    let (_held, machine, joined, code) = joined_at_the_door(&server, &app, &origin, "alice").await;
    let wire = signed_for(&machine, &server, &origin, hello());
    let signature = wire.signature.clone();
    assert_eq!(sent(&server, &machine, &wire).await.0, 200);
    through_the_door(&server, &machine, &origin, poll(None)).await;
    through_the_door(&server, &machine, &origin, Command::Leave).await;
    let lines = server.door_journal();
    let id = machine.identity.id.as_str();
    assert!(
        lines
            .iter()
            .any(|line| line.contains(id) && line.contains("join") && line.contains("200")),
        "{lines:?}"
    );
    for what in ["hello", "poll", "leave"] {
        assert!(
            lines
                .iter()
                .any(|line| line.contains(id) && line.contains(what)),
            "{what}: {lines:?}"
        );
    }
    let key = fs::read(door_key_of(&root)).unwrap();
    let mut secrets = the_key_in_every_form(&key);
    secrets.extend([
        code,
        joined["projectKey"].as_str().unwrap().to_owned(),
        signature,
        wire.data.clone(),
    ]);
    for line in &lines {
        assert!(line.len() <= 300, "{line}");
        for secret in &secrets {
            assert!(
                !line.contains(secret.as_str()),
                "a secret is in the journal: {line}"
            );
        }
    }
}

/// The door is refused whole: nothing is chosen, no key is made and nothing listens.
async fn refused_whole(bind: &str, cidr: &str) {
    let root = Fixture::new();
    let source = root.source();
    let app = fleet_app(&source, crew_source(&[]));
    let before = kept_fleet(&source);
    let (status, told) = call(
        &app,
        the_owner(),
        false,
        "POST",
        "/fleet/door",
        Some(json!({"enabled": true, "bind": bind, "cidr": cidr})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{bind} {cidr}: {told}");
    assert_eq!(kept_fleet(&source), before);
    assert!(
        !door_key_of(&root).exists(),
        "no key is made for a choice that is refused"
    );
}

#[tokio::test]
async fn a_public_interface_with_a_private_network_is_refused_and_nothing_is_made() {
    refused_whole("8.8.8.8", "10.0.0.0/8").await;
    refused_whole("203.0.113.7", "192.168.1.0/24").await;
}

#[tokio::test]
async fn an_interface_outside_the_network_that_is_let_in_is_refused_and_nothing_is_made() {
    refused_whole("10.0.0.5", "192.168.1.0/24").await;
    refused_whole("127.0.0.1", "10.0.0.0/8").await;
    refused_whole("fd00::5", "fc00:1::/32").await;
}

#[tokio::test]
async fn a_port_that_is_busy_is_told_as_409_and_is_never_swapped_for_another_and_the_book_keeps_its_port()
 {
    let root = Fixture::new();
    let source = root.source();
    let app = fleet_app(&source, crew_source(&[]));
    let first = turned_on(&app).await;
    let port = port_of(&first);
    let book_port = || source.read(|book| book.fleet.door.port).unwrap();
    assert_eq!(book_port(), port);
    // An explicit port that something else holds: 409, the door is off (the old listener is stopped, as the answer shows), and the
    // port in the book is the one it had.
    let taken = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let busy = taken.local_addr().unwrap().port();
    let mut body = on_loopback();
    body["port"] = json!(busy);
    let (status, told) = call(&app, the_owner(), false, "POST", "/fleet/door", Some(body)).await;
    assert_eq!(status, StatusCode::CONFLICT, "{told}");
    assert_eq!(told, json!({"error": "port-busy"}));
    assert!(source.read(|book| book.fleet.door.enabled).unwrap());
    assert_eq!(book_port(), port);
    assert!(nothing_listens(port).await, "the old listener is stopped");
    let (_, state) = call(&app, the_owner(), false, "GET", "/fleet/door", None).await;
    assert_eq!(
        (&state["enabled"], &state["listening"]),
        (&json!(true), &json!(false))
    );
    drop(taken);
    // The port the book has, taken while the door was off: 409 again, no other port, and the book keeps it.
    let holder = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
    let (status, told) = call(
        &app,
        the_owner(),
        false,
        "POST",
        "/fleet/door",
        Some(on_loopback()),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{told}");
    assert_eq!(told, json!({"error": "port-busy"}));
    assert!(source.read(|book| book.fleet.door.enabled).unwrap());
    assert_eq!(book_port(), port);
    // Free again: the same port, as the book had it.
    drop(holder);
    let again = turned_on(&app).await;
    assert_eq!(port_of(&again), port);
    turned_off(&app).await;
}

#[tokio::test]
async fn at_the_start_a_door_whose_port_is_taken_stays_chosen_and_opens_once_it_is_free() {
    let root = Fixture::new();
    let first = root.source();
    let app = fleet_app(&first, crew_source(&[]));
    let port = port_of(&turned_on(&app).await);
    // The server starts again while something holds the port (here the first, still listening): the book says on.
    let second = root.source();
    door::resume(&second);
    soon(async {
        while !second
            .door_journal()
            .iter()
            .any(|line| line.contains("could not be turned on again"))
        {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await;
    let kept = second.read(|book| book.fleet.door.clone()).unwrap();
    assert_eq!((kept.enabled, kept.port), (true, port));
    assert!(!second.door_listening());
    // The first lets go of the port without a word about the choice: the second takes it.
    first.door.lock().await.take().unwrap().stop().await;
    soon(async {
        while !second.door_listening() {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await;
}

#[tokio::test]
async fn a_change_of_port_that_failed_does_not_leave_the_door_closed() {
    let root = Fixture::new();
    let source = root.source();
    let app = fleet_app(&source, crew_source(&[]));
    door::resume(&source);
    let port = port_of(&turned_on(&app).await);
    let taken = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let mut body = on_loopback();
    body["port"] = json!(taken.local_addr().unwrap().port());
    let (status, told) = call(&app, the_owner(), false, "POST", "/fleet/door", Some(body)).await;
    assert_eq!(status, StatusCode::CONFLICT, "{told}");
    soon(async {
        while !source.door_listening() {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await;
    assert_eq!(source.read(|book| book.fleet.door.port).unwrap(), port);
    turned_off(&app).await;
}
