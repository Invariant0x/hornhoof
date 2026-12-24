// ---- F69 step 5A: machines tells phones the key and the state of every machine; phones calls nobody ----

type Heard = Arc<Mutex<Vec<(String, Value)>>>;
/// phones of the tests: what it was told, in order. It takes what it is told (answers `{}`) while `takes` is set, else refuses it.
fn phones_hear(dir: &Shared, takes: &Arc<std::sync::atomic::AtomicBool>) -> Heard {
    let heard = Heard::default();
    let (kept, takes) = (heard.clone(), takes.clone());
    dir.set_neighbour(Arc::new(move |operation, input| {
        kept.lock().unwrap().push((operation.to_owned(), input));
        Some(if takes.load(std::sync::atomic::Ordering::SeqCst) {
            json!({})
        } else {
            json!({"refused": {"code": "not_ready"}})
        })
    }));
    heard
}
fn heard_of(heard: &Heard, operation: &str) -> Vec<Value> {
    heard
        .lock()
        .unwrap()
        .iter()
        .filter(|(told, _)| told == operation)
        .map(|(_, input)| input.clone())
        .collect()
}
/// What is told on a thread of its own is waited for.
async fn heard_soon(heard: &Heard, operation: &str, count: usize) -> Vec<Value> {
    for _ in 0..200 {
        let told = heard_of(heard, operation);
        if told.len() >= count {
            return told;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!(
        "{operation} was not told {count} times: {:?}",
        heard_of(heard, operation)
    );
}
fn state_of_machine(state: &Value, id: &str) -> Value {
    state["machines"]
        .as_array()
        .unwrap()
        .iter()
        .find(|machine| machine["id"] == id)
        .cloned()
        .unwrap()
}
fn number_of(state: &Value) -> u64 {
    state["seq"].as_u64().unwrap()
}

#[tokio::test]
async fn phones_is_told_every_machine_whole_with_a_number_that_grows_and_again_when_one_reports_its_phones()
 {
    let (_root, server) = fleet_server();
    let app = fleet_app(&server, crew_source(&[]));
    let (_first, machine, _) = enrolled(&server, &app, "alice").await;
    let (_second, other, _) = enrolled(&server, &app, "bob").await;
    let takes = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let heard = phones_hear(&server, &takes);
    server.push_state().await;
    let first = heard_of(&heard, "fleet_state")[0].clone();
    assert_eq!(first["machines"].as_array().unwrap().len(), 2);
    let id = machine.identity.id.clone();
    assert_eq!(
        state_of_machine(&first, &id),
        json!({"id": id, "owner": "alice", "state": "online", "phones": null})
    );
    assert_eq!(state_of_machine(&first, &other.identity.id)["owner"], "bob");
    // A poll that reports phones is told of, not on the thread of the poll.
    let report = poll(Some(vec![local('1', "Pixel")]));
    assert_eq!(ask(&server, &machine, report).await.0, 200);
    let told = heard_soon(&heard, "fleet_state", 2).await;
    assert!(number_of(&told[1]) > number_of(&first), "{told:?}");
    assert_eq!(
        state_of_machine(&told[1], &id)["phones"],
        json!([{"hardwareKey": print_of('1'), "model": "Pixel", "transport": "usb", "status": "device"}])
    );
    // «No phones» is an empty list, not the null of a machine that has said nothing.
    assert_eq!(
        state_of_machine(&told[1], &other.identity.id)["phones"],
        Value::Null
    );
    assert_eq!(ask(&server, &other, poll(Some(vec![]))).await.0, 200);
    let told = heard_soon(&heard, "fleet_state", 3).await;
    assert_eq!(
        state_of_machine(&told[2], &other.identity.id)["phones"],
        json!([])
    );
}

#[tokio::test]
async fn a_revocation_and_a_leave_are_told_before_they_are_answered_and_stand_when_phones_does_not_take_them()
 {
    let (_root, server) = fleet_server();
    let app = fleet_app(&server, crew_source(&[]));
    let (_first, machine, _) = enrolled(&server, &app, "alice").await;
    let (_second, other, _) = enrolled(&server, &app, "alice").await;
    let takes = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let heard = phones_hear(&server, &takes);
    server.push_state().await;
    let before = number_of(&heard_of(&heard, "fleet_state")[0]);
    let (status, told) = call(
        &app,
        person_access("alice", false),
        false,
        "POST",
        "/fleet/revoke",
        Some(json!({"machine": machine.identity.id})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{told}");
    // Told when the person is answered, not later.
    let told = heard_of(&heard, "fleet_state").pop().unwrap();
    assert!(number_of(&told) > before);
    assert_eq!(
        state_of_machine(&told, &machine.identity.id)["state"],
        "revoked"
    );
    takes.store(false, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(ask(&server, &other, Command::Leave).await.0, 200);
    let told = heard_of(&heard, "fleet_state").pop().unwrap();
    assert_eq!(
        state_of_machine(&told, &other.identity.id)["state"],
        "revoked"
    );
    // phones did not take it: the machine is ended all the same.
    assert_eq!(
        server.fleet_liveness(&other.identity.id).unwrap(),
        Some(app_platform::work::Liveness::Revoked)
    );
}

#[tokio::test]
async fn the_key_of_the_project_is_made_at_the_start_and_told_until_phones_takes_it_and_not_again()
{
    let (_root, server) = fleet_server();
    let takes = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let heard = phones_hear(&server, &takes);
    // phones is not ready: the key and the state are told again at the next step.
    server.push().await;
    takes.store(true, std::sync::atomic::Ordering::SeqCst);
    server.push().await;
    server.push().await;
    let keys = heard_of(&heard, "project_key");
    assert_eq!(keys.len(), 2, "{keys:?}");
    let key = server.read(|book| book.fleet.project_key.clone()).unwrap();
    assert!(!key.is_empty());
    assert_eq!(keys[1], json!({"key": key}));
    assert_eq!(heard_of(&heard, "fleet_state").len(), 3);
}

#[tokio::test]
async fn a_computer_that_joins_tells_the_key_of_the_server_at_once_and_one_given_none_tells_null() {
    for given in [true, false] {
        let (_server_root, server) = fleet_server();
        let root = Fixture::new();
        let behind = server.clone();
        let machine = Directory::open(
            &root.own(),
            Arc::new(move |origin, wire, _| {
                let server = behind.clone();
                Box::pin(async move {
                    let reply = server.receive(&origin, wire).await.unwrap();
                    let (_, mut receipt) = reply
                        .verify::<Receipt>(REPLY, Some(&server.identity.id))
                        .unwrap();
                    if let Some(data) = receipt.data.as_object_mut()
                        && !given
                    {
                        data.remove("projectKey");
                    }
                    server.identity.sign(REPLY, &receipt)
                })
            }),
        )
        .unwrap();
        let takes = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let heard = phones_hear(&machine, &takes);
        // Before it joins it has a key of its own.
        machine.push().await;
        let line = line_for(&server, &code_for(&server, "alice"));
        client::begin(&machine, &source_of(Some(line), &reads())).await;
        let keys = heard_of(&heard, "project_key");
        assert_eq!(keys.len(), 2, "{given}: {keys:?}");
        let expected = if given {
            let key = server.read(|book| book.fleet.project_key.clone()).unwrap();
            json!({"key": key})
        } else {
            json!({"key": null})
        };
        assert_ne!(keys[0], keys[1]);
        assert_eq!(keys[1], expected, "{given}");
    }
}

#[test]
fn a_machine_in_the_picture_is_online_offline_or_revoked_by_the_reckoning_of_the_placement() {
    let _turn = turn();
    let root = Fixture::new();
    let source = root.source();
    let [a, b, c] = stocked(&source);
    source
        .update(|book| {
            book.fleet.machines.get_mut(&b).unwrap().seen = 0;
            book.fleet.revoke(
                &Principal {
                    id: "bob".into(),
                    name: "bob".into(),
                    email: String::new(),
                    owner: false,
                },
                &c,
            )
        })
        .unwrap();
    let picture = source.forget(|book| book.fleet.snapshot()).unwrap();
    assert_eq!(picture["machines"].as_array().unwrap().len(), 3);
    assert_eq!(state_of_machine(&picture, &a)["state"], "online");
    assert_eq!(state_of_machine(&picture, &b)["state"], "offline");
    assert_eq!(state_of_machine(&picture, &c)["state"], "revoked");
}

#[test]
fn calls_at_the_same_time_make_one_key_of_the_project_and_it_is_kept() {
    let _turn = turn();
    let root = Fixture::new();
    let source = root.source();
    let keys: Vec<Option<String>> = std::thread::scope(|scope| {
        (0..8)
            .map(|_| scope.spawn(|| source.phone_key().unwrap()))
            .collect::<Vec<_>>()
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect()
    });
    assert!(keys[0].is_some() && keys.windows(2).all(|pair| pair[0] == pair[1]));
    drop(source);
    assert_eq!(root.source().phone_key().unwrap(), keys[0]);
}
