// ---- F69 door side, step 1: `app-server machines door|join` ----

const CODE_43: &str = "AbCdEfGhIjKlMnOpQrStUvWxYz0123456789-_AbCde";

/// Runs the command over the directory: the exit code, what it wrote to stdout, what it wrote to stderr.
fn machines(dir: &Shared, sub: &str, rest: &[&str], stdin: &str) -> (i32, String, String) {
    let rest: Vec<String> = rest.iter().map(|arg| (*arg).to_owned()).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = owner_cli::run_on(dir, sub, &rest, &mut stdin.as_bytes(), &mut out, &mut err);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}
fn join_json(server: &str) -> String {
    json!({"origin": "https://studio.example", "server": server, "code": CODE_43, "fingerprint": print_of('c')}).to_string()
}
fn joined_file(root: &Fixture) -> Option<String> {
    fs::read_to_string(root.own().path().join(owner_cli::JOIN_FILE)).ok()
}

#[test]
fn the_declared_command_is_machines_with_door_and_join() {
    assert_eq!(owner_cli::COMMAND.name, "machines");
    assert_eq!(
        owner_cli::COMMAND.subcommands,
        ["door", "gone", "join", "joined"]
    );
    assert_eq!(
        facts::FACTS.owner_command.map(|command| command.name),
        Some("machines")
    );
}

#[tokio::test]
async fn door_tells_the_host_the_address_and_port_the_owner_chose_and_nothing_else() {
    let root = Fixture::new();
    let dir = root.source();
    // Off: none.
    assert_eq!(
        machines(&dir, "door", &[], ""),
        (0, "{\"door\":null}\n".into(), String::new())
    );
    // Chosen but not on: none, too.
    dir.update(|book| {
        book.fleet.door = door::Choice {
            enabled: false,
            bind: "192.168.1.5".into(),
            cidr: "192.168.1.0/24".into(),
            port: 48080,
        };
        Ok(())
    })
    .unwrap();
    assert_eq!(machines(&dir, "door", &[], "").1, "{\"door\":null}\n");
    // On: the address of the host and the port, no network, no key.
    dir.update(|book| {
        book.fleet.door.enabled = true;
        Ok(())
    })
    .unwrap();
    let (code, out, err) = machines(&dir, "door", &[], "");
    assert_eq!((code, err.as_str()), (0, ""));
    assert_eq!(
        out,
        "{\"door\":{\"addr\":\"192.168.1.5\",\"port\":48080}}\n"
    );
    assert!(!out.contains("192.168.1.0/24"));
    // An argument that is not none is a usage error: nothing is said.
    let (code, out, _) = machines(&dir, "door", &["now"], "");
    assert_eq!((code, out.as_str()), (64, ""));
}

#[tokio::test]
async fn join_keeps_a_line_that_is_one_in_a_file_only_its_owner_reads_and_says_nothing_of_the_code()
{
    let root = Fixture::new();
    let dir = root.source();
    let server = print_of('a');
    let (code, out, err) = machines(&dir, "join", &[], &join_json(&server));
    assert_eq!(code, 0, "{err}");
    assert!(
        !out.contains(CODE_43) && !err.contains(CODE_43),
        "{out} {err}"
    );
    let file = root.own().path().join(owner_cli::JOIN_FILE);
    assert_eq!(
        fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let kept: Value = serde_json::from_str(&joined_file(&root).unwrap()).unwrap();
    assert_eq!(
        kept,
        json!({"origin": "https://studio.example", "server": server, "code": CODE_43, "fingerprint": print_of('c')})
    );
    // Without a print it is as good; asked again, the file is the newer line.
    let bare = json!({"origin": "http://192.168.1.2:48080", "server": server, "code": CODE_43})
        .to_string();
    assert_eq!(machines(&dir, "join", &[], &bare).0, 0);
    let kept: Value = serde_json::from_str(&joined_file(&root).unwrap()).unwrap();
    assert_eq!(kept["origin"], "http://192.168.1.2:48080");
    assert_eq!(kept.get("fingerprint"), None);
    assert!(!journal_has(&dir, CODE_43));
}

#[tokio::test]
async fn join_refuses_what_is_not_a_join_line_and_writes_nothing_and_says_why_without_the_code() {
    let root = Fixture::new();
    let dir = root.source();
    let server = print_of('a');
    let good: Value = serde_json::from_str(&join_json(&server)).unwrap();
    let with = |key: &str, value: Value| {
        let mut changed = good.clone();
        changed[key] = value;
        changed.to_string()
    };
    let without = |key: &str| {
        let mut changed = good.clone();
        changed.as_object_mut().unwrap().remove(key);
        changed.to_string()
    };
    let mut extra = good.clone();
    extra["share"] = json!(50);
    let wrong: Vec<String> = vec![
        String::new(),
        "not json".into(),
        "[]".into(),
        "null".into(),
        extra.to_string(),
        without("origin"),
        without("server"),
        without("code"),
        with("origin", json!("ftp://studio.example")),
        with("origin", json!("https://studio example")),
        with("origin", json!(format!("https://{}", "a".repeat(300)))),
        with("origin", json!(7)),
        with("server", json!("ABC")),
        with("server", json!(print_of('A'))),
        with("code", json!("short")),
        with("code", json!(format!("{}!", &CODE_43[..42]))),
        with("code", json!(format!("{CODE_43}x"))),
        with("fingerprint", json!("zz")),
        with("fingerprint", json!(7)),
        "x".repeat(10_000),
    ];
    for input in wrong {
        let (code, out, err) = machines(&dir, "join", &[], &input);
        assert_eq!((code, out.as_str()), (65, ""), "{input}");
        assert!(!err.contains(CODE_43), "{input}: {err}");
        assert!(
            err.lines().next().is_some_and(|line| !line.is_empty()),
            "{input}"
        );
        assert_eq!(joined_file(&root), None, "{input}");
    }
    // An argument is a usage error, whatever the input is.
    assert_eq!(machines(&dir, "join", &["x"], &join_json(&server)).0, 64);
    assert_eq!(joined_file(&root), None);
}

#[tokio::test]
async fn join_in_the_fleet_this_installation_is_in_is_done_and_in_another_is_refused_and_nothing_is_written()
 {
    let root = Fixture::new();
    let dir = root.source();
    // This installation is a computer of the fleet of the server `a…`.
    dir.update(|book| {
        book.client = Some(client::Client {
            origin: "https://studio.example".into(),
            server: print_of('a'),
            fingerprint: None,
            machine_id: print_of('b'),
            name: "Studio".into(),
            share: gives(50, 50),
            lent: String::new(),
            host: host_of_computer(),
        });
        Ok(())
    })
    .unwrap();
    let (code, out, err) = machines(&dir, "join", &[], &join_json(&print_of('d')));
    assert_eq!((code, out.as_str()), (65, ""));
    assert!(!err.contains(CODE_43) && !err.is_empty());
    assert_eq!(joined_file(&root), None);
    // Its own fleet: done, and the line waits for what the ship says of this computer.
    let (code, out, err) = machines(&dir, "join", &[], &join_json(&print_of('a')));
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("already"));
    assert!(joined_file(&root).is_some());
}

#[tokio::test]
async fn join_that_cannot_write_its_file_is_73_and_does_not_say_the_code() {
    let root = Fixture::new();
    let dir = root.source();
    // A folder stands where the file goes: nothing can be put there, whoever runs the test.
    fs::create_dir(root.own().path().join(owner_cli::JOIN_FILE)).unwrap();
    let (code, out, err) = machines(&dir, "join", &[], &join_json(&print_of('a')));
    assert_eq!((code, out.as_str()), (73, ""));
    assert!(!err.contains(CODE_43) && !err.is_empty());
}
