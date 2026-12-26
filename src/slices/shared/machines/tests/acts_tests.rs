// ---- F69 step 4e-4a: the machine does an order for a phone through the acts of its own installation and answers it ----

fn phone_order_json(me: &str) -> Value {
    json!({"op": "phone", "order": "o1", "machineId": me, "hardwareKey": print_of('1'),
           "verb": "shell", "args": {"command": "input tap 1 2"}, "limitMs": 5000})
}
fn changed(mut order: Value, field: &str, to: Value) -> Value {
    order[field] = to;
    order
}

#[test]
fn an_order_for_a_phone_is_taken_only_whole_for_this_machine() {
    let me = "a".repeat(64);
    let act = acts::accepted(&phone_order_json(&me), &me).unwrap();
    assert_eq!(
        act,
        acts::Act {
            order: "o1".into(),
            hardware_key: print_of('1'),
            verb: "shell",
            args: json!({"command": "input tap 1 2"}),
            limit_ms: 5000
        }
    );
    // Every verb with its own arguments; the most and the least of the limit.
    for (verb, args) in [
        (
            "shell",
            json!({"command": "am start -d 'http://example.com'"}),
        ),
        ("capture", json!({})),
        ("pair", json!({"code": "123456", "service": "hornhoof-ab"})),
    ] {
        let order = changed(
            changed(phone_order_json(&me), "verb", json!(verb)),
            "args",
            args,
        );
        assert_eq!(
            acts::accepted(&order, &me).map(|act| act.verb),
            Some(verb),
            "{verb}"
        );
    }
    for limit in [1, 15_000] {
        let order = changed(phone_order_json(&me), "limitMs", json!(limit));
        assert_eq!(
            acts::accepted(&order, &me).map(|act| act.limit_ms),
            Some(limit)
        );
    }
    let base = phone_order_json(&me);
    let bad = [
        // Not this machine's, not a phone order, nothing to tell who.
        changed(base.clone(), "machineId", json!("b".repeat(64))),
        changed(base.clone(), "op", json!("call")),
        changed(base.clone(), "order", json!("")),
        changed(base.clone(), "order", json!("o".repeat(101))),
        changed(base.clone(), "order", json!(7)),
        // The phone, the verb, the arguments, the limit.
        changed(base.clone(), "hardwareKey", json!("short")),
        changed(base.clone(), "hardwareKey", json!("A".repeat(64))),
        changed(base.clone(), "verb", json!("reboot")),
        changed(base.clone(), "args", json!({"x": 1})),
        changed(base.clone(), "args", json!({"command": "ls", "z": 3})),
        changed(base.clone(), "args", json!([1, 2])),
        changed(base.clone(), "args", json!({"command": ""})),
        changed(base.clone(), "limitMs", json!(0)),
        changed(base.clone(), "limitMs", json!(15_001)),
        changed(base.clone(), "limitMs", json!("5000")),
        changed(base.clone(), "limitMs", json!(1.5)),
        changed(base.clone(), "limitMs", Value::Null),
    ];
    for order in bad {
        assert_eq!(acts::accepted(&order, &me), None, "{order}");
    }
}

/// What the acts of the machine were asked, in order, and what each answers; a closure decides.
type ActsAsked = Arc<Mutex<Vec<(String, String, Value, u64)>>>;
fn acting(
    af: &Afleet,
    how: impl Fn(&str, &str) -> std::result::Result<acts::Done, acts::ActError> + Send + Sync + 'static,
) -> ActsAsked {
    let asked: ActsAsked = Arc::default();
    let noted = asked.clone();
    af.machine.set_acts(Arc::new(move |key, verb, args, limit| {
        noted
            .lock()
            .unwrap()
            .push((key.to_owned(), verb.to_owned(), args.clone(), limit));
        how(key, args["command"].as_str().unwrap_or(verb))
    }));
    asked
}
/// The machine of the fleet has reported two phones; its rounds go on.
async fn ready(af: &Afleet) -> Rounds {
    let report = vec![reported('1', "Pixel"), reported('2', "Moto")];
    assert_eq!(
        ask(&af.server, &af.machine, poll(Some(report))).await.0,
        200
    );
    up(af).await
}
/// phones gives this order for the phone with this fingerprint at the next poll of the machine; what it is told at the end.
/// It takes the place of the server's neighbour: two calls at once would take each other's place.
async fn order_for(af: &Afleet, key: char, order: Value, limit: u64) -> Value {
    let (verb, args) = order.as_object().unwrap().iter().next().unwrap();
    let id = nonce().unwrap();
    let mut given = offer(&id, verb, args.clone(), limit);
    given["hardwareKey"] = json!(print_of(key));
    let (heard, _) = phones_with(&af.server, vec![given], &yes());
    end_of(&heard, &id).await
}

#[tokio::test]
async fn the_machine_does_the_act_through_its_acts_and_answers_done_or_the_word_it_was_refused_with()
 {
    let af = afleet(None).await;
    let asked = acting(&af, |_, word| match word {
        "away" => Err(acts::ActError::NotConnected),
        "bad" => Err(acts::ActError::Invalid),
        "unknown" => Err(acts::ActError::NotSupported),
        "falls" => panic!("the phone fell over"),
        "slow" => Err(acts::ActError::Timeout),
        "capture" => Err(acts::ActError::TimeoutDelivered),
        "say" => Ok(acts::Done {
            output: Some("hello".to_owned()),
            frame: None,
        }),
        _ => Ok(acts::Done::default()),
    });
    let _rounds = ready(&af).await;
    let tap = order_for(
        &af,
        '1',
        json!({"shell": {"command": "input tap 7 9"}}),
        5000,
    )
    .await;
    assert_eq!(tap, json!({"status": "done"}));
    let said = order_for(&af, '1', json!({"shell": {"command": "say"}}), 5000).await;
    assert_eq!(said, json!({"status": "done", "output": "hello"}));
    let shell = |word: &str| json!({"shell": {"command": word}});
    for (order, code) in [
        (shell("away"), "not_connected"),
        (shell("bad"), "invalid"),
        (shell("unknown"), "not_supported"),
        // An act that panics may have reached the phone.
        (shell("falls"), "timeout_delivered"),
        // Nothing went to the phone, or it may have been done: the phones slice says which.
        (shell("slow"), "timeout"),
        (json!({"capture": {}}), "timeout_delivered"),
    ] {
        let said = order_for(&af, '2', order.clone(), 5000).await;
        assert_eq!(
            said,
            json!({"status": {"refused": {"code": code}}}),
            "{order}"
        );
    }
    // The acts were asked the fingerprint, the verb, the arguments and the limit of the order, and nothing else.
    let asked = asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 8);
    assert_eq!(
        asked[0],
        (
            print_of('1'),
            "shell".to_owned(),
            json!({"command": "input tap 7 9"}),
            5000
        )
    );
    assert_eq!(asked[2].0, print_of('2'));
}

#[tokio::test]
async fn orders_for_two_phones_are_done_at_the_same_time_each_on_its_own() {
    let af = afleet(None).await;
    let started = std::sync::atomic::AtomicUsize::new(0);
    // Each act waits for the other, for 3 s at most: done one after the other, the first would be refused.
    let _asked = acting(&af, move |_, _| {
        started.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let end = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while started.load(std::sync::atomic::Ordering::SeqCst) < 2 {
            if std::time::Instant::now() >= end {
                return Err(acts::ActError::Timeout);
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        Ok(acts::Done::default())
    });
    let _rounds = ready(&af).await;
    let ids = [nonce().unwrap(), nonce().unwrap()];
    let given = ids
        .iter()
        .zip(['1', '2'])
        .map(|(id, key)| {
            let mut order = offer(id, "shell", json!({"command": "input tap 1 1"}), 5000);
            order["hardwareKey"] = json!(print_of(key));
            order
        })
        .collect();
    let (heard, _) = phones_with(&af.server, given, &yes());
    for id in &ids {
        assert_eq!(end_of(&heard, id).await, json!({"status": "done"}));
    }
}

#[tokio::test]
async fn an_act_that_is_not_over_in_its_limit_is_not_answered_and_the_machine_goes_on() {
    let af = afleet(None).await;
    let asked = acting(&af, |_, verb| {
        if verb == "capture" {
            std::thread::sleep(std::time::Duration::from_millis(700));
        }
        Ok(acts::Done::default())
    });
    let _rounds = ready(&af).await;
    // The server forgets the order at its limit and tells phones nothing: the outcome is for phones to say.
    let id = nonce().unwrap();
    let taken = offer(&id, "capture", json!({}), 150);
    let (heard, _) = phones_with(&af.server, vec![taken], &yes());
    for _ in 0..500 {
        if !asked.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(asked.lock().unwrap().len(), 1, "the act began");
    tokio::time::sleep(std::time::Duration::from_millis(900)).await;
    assert!(ends_of(&heard, &id).is_empty());
    // The machine said nothing of it (it was past its limit), and the next order is done as usual.
    assert!(
        sent_with(&af, "reply").is_empty(),
        "{:?}",
        sent_with(&af, "reply")
    );
    let next = order_for(
        &af,
        '1',
        json!({"shell": {"command": "input tap 1 1"}}),
        5000,
    )
    .await;
    assert_eq!(next, json!({"status": "done"}));
    assert_eq!(asked.lock().unwrap().len(), 2);
}

// ---- F69 step 4e-4b: a machine fingerprints its phones under the key of the project it joined, never under one of its own ----

#[tokio::test]
async fn a_machine_keeps_the_key_of_the_project_it_joined_and_tells_phones_the_same_one() {
    let af = afleet(None).await;
    let server_key = af
        .server
        .read(|book| book.fleet.project_key.clone())
        .unwrap();
    assert!(!server_key.is_empty(), "the server made it for the join");
    let machine_key = af
        .machine
        .read(|book| book.fleet.project_key.clone())
        .unwrap();
    assert_eq!(machine_key, server_key);
    // phones of the server and of the machine are told one key, so a phone has one fingerprint on both.
    assert_eq!(
        af.server.phone_key().unwrap(),
        af.machine.phone_key().unwrap()
    );
    // The key is not in the journal of the client, nor in what the client keeps of its joining.
    assert!(!journal_has(&af.machine, &server_key));
    let kept = af.machine.client().unwrap().unwrap();
    assert!(!format!("{kept:?}").contains(&server_key));
}

#[tokio::test]
async fn a_machine_of_a_fleet_that_has_no_key_of_the_project_makes_none_of_its_own() {
    let af = afleet(None).await;
    af.machine
        .update(|book| {
            book.fleet.project_key.clear();
            Ok(())
        })
        .unwrap();
    assert_eq!(af.machine.phone_key().unwrap(), None);
    assert!(
        af.machine
            .read(|book| book.fleet.project_key.is_empty())
            .unwrap()
    );
    // A computer that is not in a fleet makes its own, as the server does.
    let root = Fixture::new();
    let alone = root.source();
    assert!(alone.phone_key().unwrap().is_some());
    assert!(
        !alone
            .read(|book| book.fleet.project_key.is_empty())
            .unwrap()
    );
}

// ---- F69 step 4e-4b-2: a machine tells the server of its phones: only fingerprints, and only when they changed ----

/// A phone as the phones slice tells of it (`local_phones`): a fingerprint of the character, a name, usb, ready.
fn local(c: char, model: &str) -> protocol::PhoneReport {
    reported(c, model)
}
/// The phones of the computer, changed by the test as the cables are.
fn plugged(
    af: &Afleet,
    phones: Option<Vec<protocol::PhoneReport>>,
) -> Arc<Mutex<Option<Vec<protocol::PhoneReport>>>> {
    let now_plugged = Arc::new(Mutex::new(phones));
    let seen = now_plugged.clone();
    af.machine
        .set_locals(Arc::new(move || seen.lock().unwrap().clone()));
    now_plugged
}
/// What the polls of the machine said of phones, in order: null when nothing.
fn polled_phones(af: &Afleet) -> Vec<Value> {
    sent_with(af, "poll")
        .iter()
        .map(|poll| poll["phones"].clone())
        .collect()
}

#[tokio::test]
async fn a_machine_tells_the_phones_its_slice_names_without_doubles_or_what_the_server_would_refuse()
 {
    let af = afleet(None).await;
    let wifi = protocol::PhoneReport {
        transport: protocol::Transport::Wifi,
        status: "unauthorized".into(),
        ..local('b', "Galaxy")
    };
    let with = |change: &dyn Fn(&mut protocol::PhoneReport)| {
        let mut phone = local('9', "Odd");
        change(&mut phone);
        phone
    };
    let _plugged = plugged(
        &af,
        Some(vec![
            local('c', "Pixel 8"),
            local('c', "Pixel 8 again"),
            wifi.clone(),
            with(&|phone| phone.hardware_key = "ab".repeat(31)),
            with(&|phone| phone.hardware_key = "A".repeat(64)),
            with(&|phone| phone.hardware_key = String::new()),
            with(&|phone| phone.model = String::new()),
            with(&|phone| phone.model = "two\nlines".into()),
            with(&|phone| phone.model = "x".repeat(65)),
            with(&|phone| phone.status = "conflict".into()),
            with(&|phone| phone.status = "ready".into()),
        ]),
    );
    af.machine.client_round().await.unwrap();
    let told = polled_phones(&af);
    assert_eq!(told.len(), 1);
    // In the order of the fingerprints; the first of a double is the one told; what the server would refuse is not told at all.
    let wanted = [
        json!({"hardwareKey": print_of('b'), "model": "Galaxy", "transport": "wifi", "status": "unauthorized"}),
        json!({"hardwareKey": print_of('c'), "model": "Pixel 8", "transport": "usb", "status": "device"}),
    ];
    assert_eq!(told[0], json!(wanted));
    assert_eq!(
        af.server
            .read(|book| book.fleet.phones_of(&af.id))
            .unwrap()
            .map(|phones| phones.len()),
        Some(2)
    );
}

#[tokio::test]
async fn a_machine_says_its_phones_in_every_poll_and_an_empty_list_too() {
    let af = afleet(None).await;
    let plugged = plugged(&af, Some(vec![local('1', "Pixel")]));
    for _ in 0..3 {
        af.machine.client_round().await.unwrap();
    }
    let told = polled_phones(&af);
    assert_eq!(told.len(), 3);
    assert!(
        told.iter()
            .all(|phones| phones.as_array().map(Vec::len) == Some(1)),
        "{told:?}"
    );
    // A phone more. The same in another order: the same list. All unplugged: an empty list.
    *plugged.lock().unwrap() = Some(vec![local('1', "Pixel"), local('2', "Moto")]);
    af.machine.client_round().await.unwrap();
    *plugged.lock().unwrap() = Some(vec![local('2', "Moto"), local('1', "Pixel")]);
    af.machine.client_round().await.unwrap();
    *plugged.lock().unwrap() = Some(vec![]);
    af.machine.client_round().await.unwrap();
    let told = polled_phones(&af);
    assert_eq!(told[3].as_array().map(Vec::len), Some(2));
    assert_eq!(told[4], told[3]);
    assert_eq!(told[5], json!([]));
    assert_eq!(
        af.server.read(|book| book.fleet.phones_of(&af.id)).unwrap(),
        Some(vec![])
    );
    // A computer with nothing to ask (no phones slice, or one without the operation) says nothing, ever.
    let af = afleet(None).await;
    af.machine.set_locals(acts::no_locals());
    af.machine.client_round().await.unwrap();
    af.machine.client_round().await.unwrap();
    assert!(polled_phones(&af).iter().all(Value::is_null));
}

#[tokio::test]
async fn a_server_opened_again_has_no_phones_of_a_machine_until_its_next_poll_brings_them_all() {
    let (server_root, server) = fleet_server();
    let current = Arc::new(Mutex::new(Some(server)));
    let root = Fixture::new();
    let behind = current.clone();
    let machine = Directory::open(
        &root.own(),
        Arc::new(move |origin, wire, _| {
            let server = behind.lock().unwrap().clone().unwrap();
            Box::pin(async move { server.receive(&origin, wire).await })
        }),
    )
    .unwrap();
    machine.set_neighbour(Arc::new(|_, _| None));
    let serving = || current.lock().unwrap().clone().unwrap();
    let line = line_for(&serving(), &code_for(&serving(), "alice"));
    client::begin(&machine, &source_of(Some(line), &reads())).await;
    let id = machine.identity.id.clone();
    let phones = vec![local('1', "Pixel")];
    let plugged = phones.clone();
    machine.set_locals(Arc::new(move || Some(plugged.clone())));
    machine.client_round().await.unwrap();
    let of_the_machine = || serving().read(|book| book.fleet.phones_of(&id)).unwrap();
    assert_eq!(of_the_machine(), Some(phones.clone()));
    // Stopped, and started again over the same book: nothing of the phones is in it.
    drop(current.lock().unwrap().take());
    let again = server_root.source();
    again.set_poll_hold(std::time::Duration::ZERO);
    again.set_neighbour(Arc::new(|_, _| None));
    *current.lock().unwrap() = Some(again);
    assert_eq!(of_the_machine(), None);
    let state = serving().forget(|book| book.fleet.snapshot()).unwrap();
    assert_eq!(state_of_machine(&state, &id)["phones"], Value::Null);
    // The phones of the computer did not change: it says them all the same.
    machine.client_round().await.unwrap();
    assert_eq!(of_the_machine(), Some(phones));
}

#[tokio::test]
async fn a_machine_tells_no_more_phones_than_the_server_takes() {
    let af = afleet(None).await;
    let many = (0..40)
        .map(|n| protocol::PhoneReport {
            hardware_key: format!("{n:064x}"),
            ..local('0', "Pixel")
        })
        .collect();
    let _plugged = plugged(&af, Some(many));
    af.machine.client_round().await.unwrap();
    assert_eq!(polled_phones(&af)[0].as_array().map(Vec::len), Some(32));
    assert_eq!(
        af.server
            .read(|book| book.fleet.phones_of(&af.id))
            .unwrap()
            .map(|phones| phones.len()),
        Some(32)
    );
}

#[tokio::test]
async fn the_key_of_the_project_is_in_no_packet_of_the_machine_no_answer_of_the_fleet_no_journal_and_the_books_are_private()
 {
    use base64::{Engine, engine::general_purpose};
    let af = afleet(None).await;
    let key = af
        .server
        .read(|book| book.fleet.project_key.clone())
        .unwrap();
    let bytes = protocol::project_key_bytes(&key).unwrap();
    let hex = bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    // The key as text, as its bytes in hex (either case) and as base64 of the bytes in every form.
    let needles = [
        key.clone(),
        hex.clone(),
        hex.to_uppercase(),
        general_purpose::STANDARD.encode(bytes),
        general_purpose::STANDARD_NO_PAD.encode(bytes),
        general_purpose::URL_SAFE.encode(bytes),
    ];
    // A whole round with a phone, and an order for it answered: hello, poll with the report, the reply.
    let phone = print_of('7');
    let _plugged = plugged(
        &af,
        Some(vec![protocol::PhoneReport {
            hardware_key: phone.clone(),
            ..local('0', "Pixel")
        }]),
    );
    let _asked = acting(&af, |_, _| Ok(acts::Done::default()));
    af.machine.client_round().await.unwrap();
    let _rounds = rounds(&af);
    let said = order_for(
        &af,
        '7',
        json!({"shell": {"command": "input tap 1 1"}}),
        5000,
    )
    .await;
    assert_eq!(said, json!({"status": "done"}));
    let sent: Vec<String> = af
        .sent
        .lock()
        .unwrap()
        .iter()
        .map(Value::to_string)
        .collect();
    for command in ["hello", "poll", "reply"] {
        assert!(
            sent.iter()
                .any(|packet| packet.contains(&format!("\"op\":\"{command}\""))),
            "{command}"
        );
    }
    let listings = {
        let mut told = Vec::new();
        for viewer in [
            person_access("alice", false),
            person_access("captain", true),
        ] {
            let (status, listing) = call(&af.app, viewer, false, "GET", "/", None).await;
            assert_eq!(status, StatusCode::OK, "{listing}");
            told.push(listing.to_string());
        }
        told
    };
    let journals: Vec<String> = [&af.machine, &af.server]
        .iter()
        .flat_map(|dir| dir.door_journal())
        .collect();
    for needle in &needles {
        assert!(
            sent.iter().all(|packet| !packet.contains(needle.as_str())),
            "a packet has {needle}"
        );
        assert!(
            listings.iter().all(|told| !told.contains(needle.as_str())),
            "the fleet tells {needle}"
        );
        assert!(
            journals.iter().all(|line| !line.contains(needle.as_str())),
            "a journal has {needle}"
        );
    }
    // The books are files of the slice's own private folder, readable by their owner alone.
    for root in [&af._roots.0, &af._roots.1] {
        let stat = root.own().stat("links.json").unwrap();
        assert!(matches!(stat.kind, Kind::File));
        assert_eq!(stat.mode, 0o600, "{:o}", stat.mode);
    }
}

// ---- F69 step 4e-5b: a capture on the machine: the picture goes up in chunks before the answer ----

/// An act that gives this picture for a capture and nothing for any other verb.
fn capturing(af: &Afleet, picture: Option<Vec<u8>>) -> ActsAsked {
    let server = af.server.clone();
    acting(af, move |_, verb| {
        // The order is out and no chunk of it has gone: its end is put off before the picture goes up.
        no_hurry(&server);
        Ok(acts::Done {
            output: None,
            frame: if verb == "capture" {
                picture.clone()
            } else {
                None
            },
        })
    })
}
fn ops_after_first(af: &Afleet, op: &str) -> Vec<String> {
    let ops = sent_ops(af);
    let from = ops.iter().position(|seen| seen == op).unwrap_or(ops.len());
    ops[from..].to_vec()
}

#[tokio::test]
async fn a_capture_goes_up_in_chunks_in_order_and_the_reply_that_names_it_comes_last() {
    let af = afleet(None).await;
    let bytes = picture(700_000);
    let _asked = capturing(&af, Some(bytes.clone()));
    let _rounds = ready(&af).await;
    let told = order_for(&af, '1', json!({"capture": {}}), 10_000).await;
    assert_eq!(
        told,
        json!({"status": "done", "frame": {"mime": "image/png", "base64": b64(&bytes)}})
    );
    let frames = sent_with(&af, "frame");
    let offsets: Vec<u64> = frames
        .iter()
        .map(|frame| frame["offset"].as_u64().unwrap())
        .collect();
    assert_eq!(offsets, (0..11).map(|n| n * 65_536).collect::<Vec<u64>>());
    let sent_bytes: usize = frames
        .iter()
        .map(|frame| frame["data"].as_str().unwrap().len() / 4 * 3)
        .sum();
    assert!(
        (700_000..700_000 + 33).contains(&sent_bytes),
        "{sent_bytes}"
    );
    // The order is the same in every chunk, and the reply is the last thing said, naming the picture by its kind and its size.
    assert!(
        frames
            .iter()
            .all(|frame| frame["order"] == frames[0]["order"])
    );
    let ops = ops_after_first(&af, "frame");
    let replies = sent_with(&af, "reply");
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0]["order"], frames[0]["order"]);
    assert_eq!(replies[0]["data"], named(700_000));
    assert!(ops.iter().rposition(|op| op == "frame") < ops.iter().position(|op| op == "reply"));
}

#[tokio::test]
async fn a_capture_without_a_picture_or_with_one_past_8_mib_is_refused_invalid_and_no_chunk_goes() {
    let af = afleet(None).await;
    let _rounds = ready(&af).await;
    for picture in [None, Some(vec![]), Some(picture(8 * 1024 * 1024 + 1))] {
        let _asked = capturing(&af, picture.clone());
        let told = order_for(&af, '1', json!({"capture": {}}), 10_000).await;
        assert_eq!(
            told,
            refused_with("invalid"),
            "{:?}",
            picture.as_ref().map(Vec::len)
        );
    }
    assert!(sent_with(&af, "frame").is_empty());
    // Exactly 8 MiB goes.
    let _asked = capturing(&af, Some(picture(8 * 1024 * 1024)));
    let told = order_for(&af, '1', json!({"capture": {}}), 10_000).await;
    assert_eq!(told["frame"]["mime"], "image/png");
    assert_eq!(sent_with(&af, "frame").len(), 128);
    // A picture given for a verb that has none is not sent.
    let before = sent_with(&af, "frame").len();
    let _asked = acting(&af, |_, _| {
        Ok(acts::Done {
            output: None,
            frame: Some(vec![1, 2, 3]),
        })
    });
    assert_eq!(
        order_for(
            &af,
            '1',
            json!({"shell": {"command": "input tap 1 1"}}),
            5000
        )
        .await,
        json!({"status": "done"})
    );
    assert_eq!(sent_with(&af, "frame").len(), before);
}

#[tokio::test]
async fn a_capture_that_the_server_has_given_up_stops_at_the_first_chunk_and_says_nothing_more() {
    let af = afleet(None).await;
    let (hold, release) = std::sync::mpsc::channel::<()>();
    let release = Mutex::new(release);
    let _asked = acting(&af, move |_, verb| {
        if verb == "capture" {
            let _ = release
                .lock()
                .unwrap()
                .recv_timeout(std::time::Duration::from_secs(10));
        }
        Ok(acts::Done {
            output: None,
            frame: Some(picture(1_000_000)),
        })
    });
    let _rounds = ready(&af).await;
    let id = nonce().unwrap();
    let taken = offer(&id, "capture", json!({}), 10_000);
    let (heard, _) = phones_with(&af.server, vec![taken], &yes());
    // The machine has the order and its act works; then the order is over on the server (here: its time is taken to be out).
    soon(async {
        while !af
            .server
            .read(|book| book.fleet.given.contains_key(&id))
            .unwrap()
        {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    })
    .await;
    af.server.forget(|book| {
        let later = std::time::Instant::now() + std::time::Duration::from_secs(60);
        book.fleet.expire_taken(later);
    });
    // The act ends now: the first chunk is refused at the gate, and the machine neither goes on nor says anything of the order.
    hold.send(()).unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert_eq!(sent_with(&af, "frame").len(), 1);
    assert!(sent_with(&af, "reply").is_empty());
    assert!(heard_of(&heard, "finish_order").is_empty());
    nothing_left(&af.server);
}

#[test]
fn the_answer_of_the_phones_slice_is_read_in_the_form_of_phone_order_and_only_a_png_of_at_most_8_mib_is_a_picture()
 {
    let png = picture(1000);
    let done = |frame: Value| json!({"status": "done", "frame": frame});
    assert_eq!(
        acts::done_of(&json!({"status": "done"})),
        Ok(acts::Done::default())
    );
    assert_eq!(
        acts::done_of(&done(json!({"mime": "image/png", "base64": b64(&png)}))),
        Ok(acts::Done {
            frame: Some(png.clone()),
            output: None
        })
    );
    let most = picture(8 * 1024 * 1024);
    assert_eq!(
        acts::done_of(&done(json!({"mime": "image/png", "base64": b64(&most)})))
            .map(|done| done.frame.map(|f| f.len())),
        Ok(Some(8 * 1024 * 1024))
    );
    let invalid = Err(acts::ActError::Invalid);
    for frame in [
        json!({"mime": "image/jpeg", "base64": b64(&png)}),
        json!({"mime": "text/html", "base64": b64(&png)}),
        json!({"mime": "IMAGE/PNG", "base64": b64(&png)}),
        json!({"base64": b64(&png)}),
        json!({"mime": "image/png"}),
        json!({"mime": "image/png", "base64": "!!!"}),
        json!({"mime": "image/png", "base64": b64(&picture(8 * 1024 * 1024 + 1))}),
        json!({"mime": "image/png", "base64": 7}),
        json!("a picture"),
    ] {
        assert_eq!(acts::done_of(&done(frame.clone())), invalid, "{frame}");
    }
    for (code, error) in [
        ("not_connected", acts::ActError::NotConnected),
        ("invalid", acts::ActError::Invalid),
        ("not_supported", acts::ActError::NotSupported),
        ("timeout", acts::ActError::Timeout),
        ("timeout_delivered", acts::ActError::TimeoutDelivered),
        ("whatever", acts::ActError::TimeoutDelivered),
    ] {
        let said = json!({"status": {"refused": {"code": code}}});
        assert_eq!(acts::done_of(&said), Err(error), "{code}");
    }
    for odd in [
        json!({}),
        json!({"status": "ok"}),
        json!({"status": 7}),
        json!(null),
    ] {
        // The act was asked for: of an answer that cannot be read it is not known that nothing was done.
        assert_eq!(
            acts::done_of(&odd),
            Err(acts::ActError::TimeoutDelivered),
            "{odd}"
        );
    }
}

#[test]
fn the_answer_of_local_phones_is_a_list_of_phones_and_nothing_else_is_taken() {
    let key = print_of('d');
    let phone =
        json!({"hardwareKey": key, "model": "Pixel", "transport": "usb", "status": "device"});
    assert_eq!(acts::locals_of(&json!([])), Some(vec![]));
    assert_eq!(
        acts::locals_of(&json!([phone.clone()])),
        Some(vec![local('d', "Pixel")])
    );
    let wifi =
        json!({"hardwareKey": key, "model": "Pixel", "transport": "wifi", "status": "offline"});
    assert_eq!(
        acts::locals_of(&json!([wifi])).map(|phones| phones[0].transport),
        Some(protocol::Transport::Wifi)
    );
    // Not a list, or a phone of another form (a field short or more, a transport nobody knows, a number for a text): not an answer, so none.
    let mut more = phone.clone();
    more["serial"] = json!("R58M1234567");
    let mut odd = phone.clone();
    odd["transport"] = json!("bluetooth");
    let mut number = phone.clone();
    number["model"] = json!(7);
    let mut short = phone.clone();
    short.as_object_mut().unwrap().remove("status");
    for said in [
        json!({"phones": [phone.clone()]}),
        json!(null),
        json!("phones"),
        json!([more]),
        json!([odd]),
        json!([number]),
        json!([short]),
        json!([phone.clone(), 3]),
    ] {
        assert_eq!(acts::locals_of(&said), None, "{said}");
    }
}
