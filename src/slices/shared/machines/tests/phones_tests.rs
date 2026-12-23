// ---- F69 step 4e-1: what a machine reported of its phones is in memory only ----

#[test]
fn the_report_of_a_machine_is_in_memory_only_and_an_old_book_that_has_one_opens_without_it() {
    let _turn = turn();
    let root = Fixture::new();
    let source = root.source();
    let [a, _, c] = stocked(&source);
    let report = vec![protocol::PhoneReport {
        hardware_key: "ab".repeat(32),
        model: "Pixel 8".into(),
        transport: protocol::Transport::Wifi,
        status: "device".into(),
    }];
    source
        .update(|book| book.fleet.poll(&a, Some(&report)))
        .unwrap();
    source
        .update(|book| book.fleet.poll(&c, Some(&[])))
        .unwrap();
    let b = "b".repeat(64);
    let of_three = |dir: &Shared| {
        dir.read(|book| {
            (
                book.fleet.phones_of(&a),
                book.fleet.phones_of(&b),
                book.fleet.phones_of(&c),
            )
        })
        .unwrap()
    };
    // Nothing reported and «no phones» are not the same.
    assert_eq!(
        of_three(&source),
        (Some(report.clone()), None, Some(vec![]))
    );
    let path = root.0.path().join("machines/links.json");
    let stored = fs::read_to_string(&path).unwrap();
    assert!(!stored.contains(&"ab".repeat(32)) && !stored.contains("\"phones\""));
    drop(source);
    // A book written while the report was kept in it: it opens, the report is not taken from it, and the next write leaves it out.
    let mut old: Value = serde_json::from_str(&stored).unwrap();
    old["fleet"]["machines"][&a]["phones"] = serde_json::to_value(&report).unwrap();
    fs::write(&path, old.to_string()).unwrap();
    let reopened = root.source();
    assert_eq!(of_three(&reopened), (None, None, None));
    reopened.update(|_| Ok(())).unwrap();
    assert!(
        !fs::read_to_string(&path)
            .unwrap()
            .contains(&"ab".repeat(32))
    );
}

// ---- F69 step 4e-1b: the key of the project, which phones are fingerprinted with (the fingerprint is made by phones) ----

const VECTOR_KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8";
fn vector_key() -> [u8; 32] {
    std::array::from_fn(|n| n as u8)
}

#[test]
fn the_key_of_the_project_is_32_raw_bytes_of_its_text_and_nothing_else_is_a_key() {
    assert_eq!(
        protocol::project_key_bytes(VECTOR_KEY).unwrap(),
        vector_key()
    );
    // What nonce() makes is one; a text of another length, or not base64, is a book that is not whole.
    let made = protocol::project_key_bytes(&nonce().unwrap()).unwrap();
    assert_eq!(made.len(), 32);
    for bad in [
        "",
        "AAEC",
        "!!!!",
        &format!("{VECTOR_KEY}AA"),
        &VECTOR_KEY[..42],
    ] {
        assert!(protocol::project_key_bytes(bad).is_err(), "{bad}");
    }
}

// ---- F69 step 4e-2: phones is told the fleet once for every poll that carried a report, after the book holds it, outside its lock ----

/// The pictures of the fleet phones was told; telling may be held until the test lets it go.
struct TellLog {
    calls: Arc<Mutex<Vec<Value>>>,
    gate: Arc<(Mutex<bool>, std::sync::Condvar)>,
}
fn told_phones(server: &Shared, held: bool, panics: bool) -> TellLog {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let gate = Arc::new((Mutex::new(!held), std::sync::Condvar::new()));
    let (noted, door) = (calls.clone(), gate.clone());
    server.set_neighbour(Arc::new(move |operation, input| {
        if operation == "fleet_state" {
            noted.lock().unwrap().push(input);
            let (open, wake) = &*door;
            let shut = open.lock().unwrap();
            let most = std::time::Duration::from_secs(10);
            drop(wake.wait_timeout_while(shut, most, |open| !*open).unwrap());
        }
        assert!(!panics, "phones is not there");
        Some(if operation == "take_order" {
            Value::Null
        } else {
            json!({})
        })
    }));
    TellLog { calls, gate }
}
async fn told_count(told: &TellLog, at_least: usize) -> usize {
    for _ in 0..100 {
        if told.calls.lock().unwrap().len() >= at_least {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    // Time for one that should not come.
    tokio::time::sleep(std::time::Duration::from_millis(60)).await;
    told.calls.lock().unwrap().len()
}

#[tokio::test]
async fn phones_is_told_of_each_accepted_poll_that_carried_a_report_and_of_no_other() {
    let (_root, server) = fleet_server();
    let app = fleet_app(&server, crew_source(&[]));
    let (_a, machine, _) = enrolled(&server, &app, "alice").await;
    let id = machine.identity.id.clone();
    let told = told_phones(&server, false, false);
    // Nothing of phones in the poll, or a report that is refused: not told.
    assert_eq!(ask(&server, &machine, poll(None)).await.0, 200);
    let mut bad = reported('1', "Pixel");
    bad.status = "ready".into();
    assert_eq!(ask(&server, &machine, poll(Some(vec![bad]))).await.0, 400);
    assert_eq!(told_count(&told, 1).await, 0);
    // A report is told, a report of none too (it says the phones are gone), each poll once, with what the book holds then.
    assert_eq!(
        ask(&server, &machine, poll(Some(vec![reported('1', "Pixel")])))
            .await
            .0,
        200
    );
    assert_eq!(told_count(&told, 1).await, 1);
    assert_eq!(ask(&server, &machine, poll(Some(vec![]))).await.0, 200);
    assert_eq!(told_count(&told, 2).await, 2);
    {
        let pictures = told.calls.lock().unwrap();
        let first = state_of_machine(&pictures[0], &id);
        assert_eq!(first["phones"][0]["hardwareKey"], print_of('1'));
        assert_eq!(state_of_machine(&pictures[1], &id)["phones"], json!([]));
    }
    // An ended machine's poll is refused and tells nothing.
    server.update(|book| book.fleet.leave(&id)).unwrap();
    assert_eq!(
        ask(&server, &machine, poll(Some(vec![reported('2', "Moto")])))
            .await
            .0,
        403
    );
    assert_eq!(told_count(&told, 3).await, 2);
}

#[tokio::test]
async fn a_poll_that_is_held_tells_phones_once_and_does_not_wait_for_it_nor_hold_the_book() {
    let (_root, server) = fleet_server();
    let app = fleet_app(&server, crew_source(&[]));
    let (_a, machine, _) = enrolled(&server, &app, "alice").await;
    // Held: nothing for the machine, so the poll waits and looks again.
    server.set_poll_hold(std::time::Duration::from_millis(300));
    let told = told_phones(&server, true, false);
    let answer = ask(&server, &machine, poll(Some(vec![reported('1', "Pixel")]))).await;
    // The answer came although phones has not answered (it is held), and it was told once, not once for each look of the held poll.
    assert_eq!(answer.0, 200);
    assert_eq!(told_count(&told, 1).await, 1);
    // The book is free while phones is being told: a write from another thread is done at once.
    let (done, wait) = std::sync::mpsc::channel();
    let writer = server.clone();
    std::thread::spawn(move || {
        let _ = done.send(writer.update(|_| Ok(())).is_ok());
    });
    assert_eq!(
        wait.recv_timeout(std::time::Duration::from_secs(2)),
        Ok(true)
    );
    let (open, wake) = &*told.gate;
    *open.lock().unwrap() = true;
    wake.notify_all();
    assert_eq!(told_count(&told, 1).await, 1);
}

#[tokio::test]
async fn a_phones_that_is_not_there_does_not_fail_the_poll() {
    let (_root, server) = fleet_server();
    let app = fleet_app(&server, crew_source(&[]));
    let (_a, machine, _) = enrolled(&server, &app, "alice").await;
    let told = told_phones(&server, false, true);
    for n in ['1', '2'] {
        assert_eq!(
            ask(&server, &machine, poll(Some(vec![reported(n, "Pixel")])))
                .await
                .0,
            200
        );
    }
    assert_eq!(told_count(&told, 2).await, 2);
}

// ---- F69 step 4e-3: an act on a phone of another machine, from the order phones gives to the end it is told ----

fn refused_with(code: &str) -> Value {
    json!({"status": {"refused": {"code": code}}})
}
/// A server with a machine of alice, online, and phones in the hands of the test.
struct Phoned {
    _roots: (Fixture, Fixture),
    server: Shared,
    machine: Shared,
    id: String,
    heard: Heard,
    offers: Offers,
}
fn phone_key() -> String {
    print_of('1')
}
async fn phoned() -> Phoned {
    let (server_root, server) = fleet_server();
    server.set_crew(crew_source(&[]));
    let app = fleet_app(&server, crew_source(&[]));
    let (machine_root, machine, _) = enrolled(&server, &app, "alice").await;
    let id = machine.identity.id.clone();
    let (heard, offers) = phones_with(&server, Vec::new(), &yes());
    Phoned {
        _roots: (server_root, machine_root),
        server,
        machine,
        id,
        heard,
        offers,
    }
}
/// An order phones gives on the next take; its id.
fn put(p: &Phoned, verb: &str, args: Value, limit: u64) -> String {
    let id = nonce().unwrap();
    p.offers.lock().unwrap().push(offer(&id, verb, args, limit));
    id
}
/// What phones was told of the order, without its id: the status, and the frame of a capture.
fn ends_of(heard: &Heard, order: &str) -> Vec<Value> {
    heard_of(heard, "finish_order")
        .into_iter()
        .filter(|end| end["order"] == order)
        .map(|mut end| {
            end.as_object_mut().unwrap().remove("order");
            end
        })
        .collect()
}
async fn end_of(heard: &Heard, order: &str) -> Value {
    // A minute: a loaded computer is slow with a large picture, and a test that passes does not wait longer for it.
    for _ in 0..6000 {
        if let Some(end) = ends_of(heard, order).pop() {
            return end;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("phones was told no end of {order}");
}
/// Sets the end of every order for a phone that is out. Nothing is given up here: the server does that by its own clock at its next step.
fn end_taken_at(server: &Shared, when: std::time::Instant) {
    server.forget(|book| book.fleet.taken.values_mut().for_each(|end| *end = when));
}
/// Puts off the end of the orders that are out, for a test that sends a large picture: on a loaded computer 8 MiB do not go up in the 10 s of
/// an order (15 s is the most a server takes).
fn no_hurry(server: &Shared) {
    end_taken_at(
        server,
        std::time::Instant::now() + std::time::Duration::from_secs(600),
    );
}
/// What the machine finds in its next poll.
async fn orders_taken(p: &Phoned) -> Vec<Value> {
    let (status, told) = ask(&p.server, &p.machine, poll(None)).await;
    assert_eq!(status, 200, "{told}");
    told["orders"].as_array().unwrap().clone()
}
fn nothing_left(server: &Shared) {
    let left = server
        .read(|book| {
            (
                book.fleet.taken.len(),
                book.fleet.queue.values().map(Vec::len).sum::<usize>(),
                book.fleet.given.len(),
                book.fleet.frames.len(),
                book.fleet.finished.len(),
            )
        })
        .unwrap();
    assert_eq!(left, (0, 0, 0, 0, 0));
}
fn reply_with(order: &str, status: &str, data: Value) -> Command {
    Command::Reply {
        order: order.into(),
        status: status.into(),
        data,
    }
}

#[tokio::test]
async fn every_verb_goes_to_the_machine_as_an_order_and_its_reply_is_told_to_phones() {
    let p = phoned().await;
    for (verb, args) in [
        ("tap", json!({"x": 10, "y": 10000})),
        ("swipe", json!({"x1": 0, "y1": 2, "x2": 3, "y2": 4})),
        ("key", json!({"key": "home"})),
        ("key", json!({"key": "back"})),
        ("text", json!({"text": "hello, world 1"})),
        ("app", json!({"package": "com.example.app_1"})),
        ("url", json!({"url": "https://example.com/a?b=1#c"})),
    ] {
        // (A capture is answered with a picture: tests/frames_tests.rs.)
        let id = put(&p, verb, args.clone(), 5000);
        assert_eq!(
            orders_taken(&p).await,
            [
                json!({"op": "phone", "order": id, "machineId": p.id, "hardwareKey": phone_key(),
                       "verb": verb, "args": args, "limitMs": 5000})
            ],
            "{verb}"
        );
        assert_eq!(
            ask(&p.server, &p.machine, reply_with(&id, "done", json!({})))
                .await
                .0,
            200
        );
        assert_eq!(
            end_of(&p.heard, &id).await,
            json!({"status": "done"}),
            "{verb}"
        );
        nothing_left(&p.server);
    }
}

#[tokio::test]
async fn what_the_machine_refuses_is_told_in_its_word_and_a_word_nobody_knows_may_have_been_done() {
    let p = phoned().await;
    for (told, said) in [
        ("not_connected", "not_connected"),
        ("invalid", "invalid"),
        ("not_supported", "not_supported"),
        ("timeout", "timeout"),
        ("timeout_delivered", "timeout_delivered"),
        ("Odd Word", "timeout_delivered"),
    ] {
        let id = put(&p, "capture", json!({}), 5000);
        assert_eq!(orders_taken(&p).await[0]["order"], id.as_str());
        let data = json!({"code": told});
        assert_eq!(
            ask(&p.server, &p.machine, reply_with(&id, "refused", data))
                .await
                .0,
            200
        );
        assert_eq!(end_of(&p.heard, &id).await, refused_with(said), "{told}");
        nothing_left(&p.server);
    }
}

#[test]
fn an_order_of_a_wrong_form_is_no_order() {
    let long = |n: usize, c: char| c.to_string().repeat(n);
    let bad_orders = vec![
        json!("tap"),
        json!([]),
        json!(null),
        json!({}),
        json!({"tap": {"x": 1, "y": 1}, "key": {"key": "home"}}),
        json!({"launch": {}}),
        json!({"tap": {"x": 10001, "y": 1}}),
        json!({"tap": {"x": -1, "y": 1}}),
        json!({"tap": {"x": 1.5, "y": 1}}),
        json!({"tap": {"x": "1", "y": 1}}),
        json!({"tap": {"x": 1}}),
        json!({"tap": {"x": 1, "y": 1, "z": 1}}),
        json!({"tap": null}),
        json!({"swipe": {"x1": 1, "y1": 1, "x2": 1}}),
        json!({"swipe": {"x1": 1, "y1": 1, "x2": 1, "y2": 10001}}),
        json!({"key": {"key": "menu"}}),
        json!({"key": {"key": "home", "more": 1}}),
        json!({"text": {"text": ""}}),
        json!({"text": {"text": "é"}}),
        json!({"text": {"text": "a\nb"}}),
        json!({"text": {"text": long(513, 'a')}}),
        json!({"app": {"package": "nodots"}}),
        json!({"app": {"package": "1a.b"}}),
        json!({"app": {"package": "a..b"}}),
        json!({"app": {"package": format!("a.{}", long(200, 'b'))}}),
        json!({"url": {"url": "ftp://example.com"}}),
        json!({"url": {"url": "https://a b"}}),
        json!({"url": {"url": "https://a\\b"}}),
        json!({"url": {"url": format!("https://a.example/{}", long(2048, 'x'))}}),
        json!({"capture": {"a": 1}}),
        json!({"capture": null}),
    ];
    for order in bad_orders {
        assert!(fleet::check_phone_order(&order).is_none(), "{order}");
    }
    // The longest that is right is one.
    let longest = json!({"text": {"text": long(512, 'a')}});
    assert!(fleet::check_phone_order(&longest).is_some());
}

#[tokio::test]
async fn what_phones_gives_of_a_wrong_form_is_told_invalid_and_the_machine_is_given_nothing() {
    let p = phoned().await;
    let right = |id: &str| offer(id, "capture", json!({}), 5000);
    let spoiled = [
        ("verb", json!(7)),
        ("verb", json!("launch")),
        ("args", json!({"a": 1})),
        ("args", json!(null)),
        ("limitMs", json!(0)),
        ("limitMs", json!(-5)),
        ("limitMs", json!(1.5)),
        ("limitMs", json!("5")),
        ("limitMs", json!(null)),
        ("limitMs", json!(15_001)),
        ("hardwareKey", json!("short")),
        ("hardwareKey", json!("A".repeat(64))),
        ("hardwareKey", json!(7)),
    ];
    for (n, (field, value)) in spoiled.into_iter().enumerate() {
        let id = format!("bad-{n}");
        let mut given = right(&id);
        given[field] = value;
        p.offers.lock().unwrap().push(given.clone());
        assert!(orders_taken(&p).await.is_empty(), "{given}");
        assert_eq!(
            end_of(&p.heard, &id).await,
            refused_with("invalid"),
            "{given}"
        );
    }
    // What names no order has no end to be told.
    let told = heard_of(&p.heard, "finish_order").len();
    for order in [json!(null), json!(7), json!("")] {
        let mut given = right("x");
        given["order"] = order;
        p.offers.lock().unwrap().push(given);
        assert!(orders_taken(&p).await.is_empty());
    }
    assert_eq!(heard_of(&p.heard, "finish_order").len(), told);
    nothing_left(&p.server);
}

#[tokio::test]
async fn the_limit_of_an_order_goes_to_the_machine_and_one_whose_time_is_out_is_let_go() {
    let p = phoned().await;
    // The longest there is.
    let id = put(&p, "tap", json!({"x": 1, "y": 1}), 15_000);
    assert_eq!(orders_taken(&p).await[0]["limitMs"], 15_000);
    assert_eq!(
        ask(&p.server, &p.machine, reply_with(&id, "done", json!({})))
            .await
            .0,
        200
    );
    assert_eq!(end_of(&p.heard, &id).await, json!({"status": "done"}));
    // Given, no answer in its time: it is let go. A reply after it is refused and changes nothing.
    let id = put(&p, "tap", json!({"x": 5, "y": 5}), 120);
    assert_eq!(orders_taken(&p).await[0]["order"], id.as_str());
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert_eq!(
        ask(&p.server, &p.machine, reply_with(&id, "done", json!({})))
            .await
            .0,
        403
    );
    p.server.push().await;
    nothing_left(&p.server);
    assert!(ends_of(&p.heard, &id).is_empty());
}

#[tokio::test]
async fn only_the_machine_that_was_given_the_order_answers_it_and_once() {
    let p = phoned().await;
    let app = fleet_app(&p.server, crew_source(&[]));
    let (_root, other, _) = enrolled(&p.server, &app, "bob").await;
    let id = put(&p, "tap", json!({"x": 1, "y": 1}), 5000);
    assert_eq!(orders_taken(&p).await[0]["order"], id.as_str());
    // Another machine of the fleet; an answer that is not done or refused; a refusal that has no word: nothing is taken, the order waits on.
    assert_eq!(
        ask(&p.server, &other, reply_with(&id, "done", json!({})))
            .await
            .0,
        403
    );
    for (status, data) in [
        ("ok", json!({})),
        ("refused", json!({})),
        ("refused", json!({"code": 7})),
        ("done", json!({"serial": "R58M1234567"})),
    ] {
        let said = ask(&p.server, &p.machine, reply_with(&id, status, data))
            .await
            .0;
        assert_eq!(said, 400, "{status}");
    }
    assert!(ends_of(&p.heard, &id).is_empty());
    assert_eq!(
        ask(&p.server, &p.machine, reply_with(&id, "done", json!({})))
            .await
            .0,
        200
    );
    assert_eq!(end_of(&p.heard, &id).await, json!({"status": "done"}));
    // Once.
    assert_eq!(
        ask(&p.server, &p.machine, reply_with(&id, "done", json!({})))
            .await
            .0,
        403
    );
    assert_eq!(ends_of(&p.heard, &id).len(), 1);
    nothing_left(&p.server);
}

#[tokio::test]
async fn a_machine_that_is_revoked_with_an_order_out_ends_it_as_maybe_done_and_takes_no_other() {
    let p = phoned().await;
    let app = fleet_app(&p.server, crew_source(&[]));
    let (_root, machine, _) = enrolled(&p.server, &app, "carol").await;
    let id = put(&p, "capture", json!({}), 10_000);
    let (status, told) = ask(&p.server, &machine, poll(None)).await;
    assert_eq!(status, 200, "{told}");
    assert_eq!(told["orders"][0]["order"], id.as_str());
    let (status, told) = call(
        &app,
        person_access("carol", false),
        false,
        "POST",
        "/fleet/revoke",
        Some(json!({"machine": machine.identity.id})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{told}");
    assert_eq!(
        end_of(&p.heard, &id).await,
        refused_with("timeout_delivered")
    );
    nothing_left(&p.server);
    // What phones has for it now is not asked for.
    let next = put(&p, "tap", json!({"x": 1, "y": 1}), 5000);
    assert_eq!(ask(&p.server, &machine, poll(None)).await.0, 403);
    assert_eq!(p.offers.lock().unwrap()[0]["order"], next.as_str());
}
