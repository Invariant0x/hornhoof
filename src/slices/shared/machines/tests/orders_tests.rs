// ---- F69 step 5B: machines takes the orders for its phones from phones (`take_order`) and tells their end (`finish_order`) ----

type Offers = Arc<Mutex<Vec<Value>>>;
/// phones with orders to give: each `take_order` gives the next one, then none. What it is told of an order is taken while `takes` is set.
fn phones_with(
    dir: &Shared,
    orders: Vec<Value>,
    takes: &Arc<std::sync::atomic::AtomicBool>,
) -> (Heard, Offers) {
    let (heard, offers) = (Heard::default(), Arc::new(Mutex::new(orders)));
    let (kept, given, takes) = (heard.clone(), offers.clone(), takes.clone());
    dir.set_neighbour(Arc::new(move |operation, input| {
        kept.lock().unwrap().push((operation.to_owned(), input));
        if operation == "take_order" {
            let mut given = given.lock().unwrap();
            return Some(if given.is_empty() {
                Value::Null
            } else {
                given.remove(0)
            });
        }
        Some(if takes.load(std::sync::atomic::Ordering::SeqCst) {
            json!({})
        } else {
            json!({"refused": {"code": "not_ready"}})
        })
    }));
    (heard, offers)
}
fn yes() -> Arc<std::sync::atomic::AtomicBool> {
    Arc::new(std::sync::atomic::AtomicBool::new(true))
}
fn offer(order: &str, verb: &str, args: Value, limit_ms: u64) -> Value {
    json!({"order": order, "hardwareKey": print_of('1'), "verb": verb, "args": args, "limitMs": limit_ms})
}
fn tap(order: &str, limit_ms: u64) -> Value {
    offer(
        order,
        "shell",
        json!({"command": "input tap 1 2"}),
        limit_ms,
    )
}
fn refused_as(order: &str, code: &str) -> Value {
    json!({"order": order, "status": {"refused": {"code": code}}})
}
/// A machine of the fleet, enrolled on a server of its own.
async fn a_machine() -> ((Fixture, Shared), (Fixture, Shared)) {
    let (root, server) = fleet_server();
    server.set_crew(crew_source(&[]));
    let app = fleet_app(&server, crew_source(&[]));
    let (kept, machine, _) = enrolled(&server, &app, "alice").await;
    ((root, server), (kept, machine))
}
async fn polled(server: &Shared, machine: &Shared) -> Value {
    let (status, told) = ask(server, machine, poll(None)).await;
    assert_eq!(status, 200, "{told}");
    told["orders"].clone()
}

#[tokio::test]
async fn an_order_taken_from_phones_is_given_once_and_its_end_is_told_once() {
    let ((_server_root, server), (_root, machine)) = a_machine().await;
    let (heard, _) = phones_with(&server, vec![tap("p-1", 5_000), tap("p-2", 5_000)], &yes());
    let id = machine.identity.id.clone();
    assert_eq!(
        polled(&server, &machine).await,
        json!([{"op": "phone", "order": "p-1", "machineId": id, "hardwareKey": print_of('1'),
                "verb": "shell", "args": {"command": "input tap 1 2"}, "limitMs": 5_000}])
    );
    assert_eq!(heard_of(&heard, "take_order")[0], json!({"machine": id}));
    let done = reply_to(&server, &machine, "p-1", "done", json!({})).await;
    assert_eq!(done.0, 200, "{}", done.1);
    assert_eq!(
        heard_soon(&heard, "finish_order", 1).await,
        [json!({"order": "p-1", "status": "done"})]
    );
    // The order is over: a second answer is refused and tells nothing.
    assert_eq!(
        reply_to(&server, &machine, "p-1", "done", json!({}))
            .await
            .0,
        403
    );
    assert_eq!(polled(&server, &machine).await[0]["order"], "p-2");
    let refused = json!({"code": "not_connected"});
    assert_eq!(
        reply_to(&server, &machine, "p-2", "refused", refused)
            .await
            .0,
        200
    );
    assert_eq!(
        heard_soon(&heard, "finish_order", 2).await[1],
        refused_as("p-2", "not_connected")
    );
    assert_eq!(polled(&server, &machine).await, json!([]));
    assert_eq!(heard_of(&heard, "finish_order").len(), 2);
}

#[tokio::test]
async fn the_picture_of_a_capture_that_was_taken_comes_up_in_parts_and_is_told_whole() {
    let ((_server_root, server), (_root, machine)) = a_machine().await;
    let taken = offer("c-1", "capture", json!({}), 5_000);
    let (heard, _) = phones_with(&server, vec![taken], &yes());
    assert_eq!(polled(&server, &machine).await[0]["verb"], "capture");
    let bytes = picture(protocol::UP_CHUNK + 7);
    for (n, chunk) in bytes.chunks(protocol::UP_CHUNK).enumerate() {
        let part = frame_to("c-1", n * protocol::UP_CHUNK, chunk);
        // Through the route a machine posts to, with its limit of a body.
        let (status, receipt, _) = posted(&server, &machine, part).await;
        assert_eq!((status, receipt), (StatusCode::OK, 200), "part {n}");
    }
    let said = reply_to(&server, &machine, "c-1", "done", named(bytes.len())).await;
    assert_eq!(said.0, 200, "{}", said.1);
    assert_eq!(
        heard_soon(&heard, "finish_order", 1).await,
        [json!({"order": "c-1", "status": "done",
                "frame": {"mime": "image/png", "base64": b64(&bytes)}})]
    );
    assert_eq!(server.read(|book| book.fleet.frames.len()).unwrap(), 0);
}

#[tokio::test]
async fn an_order_that_is_not_whole_is_told_invalid_and_not_given() {
    let ((_server_root, server), (_root, machine)) = a_machine().await;
    let mut no_phone = tap("b-3", 5_000);
    no_phone["hardwareKey"] = json!("R58M1234567");
    let orders = vec![
        offer("b-1", "reboot", json!({}), 5_000),
        tap("b-2", 0),
        no_phone,
        tap("b-4", 15_001),
    ];
    let (heard, _) = phones_with(&server, orders, &yes());
    for n in 1..=4 {
        assert_eq!(polled(&server, &machine).await, json!([]), "b-{n}");
    }
    let mut told = heard_soon(&heard, "finish_order", 4).await;
    told.sort_by_key(|end| end["order"].as_str().unwrap().to_owned());
    assert_eq!(
        told,
        ["b-1", "b-2", "b-3", "b-4"].map(|order| refused_as(order, "invalid"))
    );
}

#[tokio::test]
async fn a_capture_that_finds_no_room_for_its_picture_is_told_timeout_and_not_given() {
    let ((_server_root, server), (_root, machine)) = a_machine().await;
    let orders = (1..=5)
        .map(|n| offer(&format!("c-{n}"), "capture", json!({}), 5_000))
        .collect();
    let (heard, _) = phones_with(&server, orders, &yes());
    for n in 1..=4 {
        let given = polled(&server, &machine).await;
        assert_eq!(given[0]["order"], format!("c-{n}"), "{given}");
    }
    assert_eq!(polled(&server, &machine).await, json!([]));
    assert_eq!(
        heard_soon(&heard, "finish_order", 1).await,
        [refused_as("c-5", "timeout")]
    );
}

#[tokio::test]
async fn an_order_whose_time_is_out_is_forgotten_and_a_late_part_or_answer_is_refused() {
    let ((_server_root, server), (_root, machine)) = a_machine().await;
    let taken = offer("c-1", "capture", json!({}), 50);
    let (heard, _) = phones_with(&server, vec![taken], &yes());
    assert_eq!(polled(&server, &machine).await[0]["order"], "c-1");
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    let part = frame_to("c-1", 0, &picture(7));
    assert_eq!(ask(&server, &machine, part).await.0, 403);
    assert_eq!(
        reply_to(&server, &machine, "c-1", "done", named(7)).await.0,
        403
    );
    server.push().await;
    let held = server
        .read(|book| {
            (
                book.fleet.given.len(),
                book.fleet.frames.len(),
                book.fleet.taken.len(),
            )
        })
        .unwrap();
    assert_eq!(held, (0, 0, 0));
    // phones counts the same limit itself: it is told nothing.
    assert!(heard_of(&heard, "finish_order").is_empty());
}

#[tokio::test]
async fn a_machine_revoked_with_an_order_out_has_it_told_as_maybe_done() {
    let ((_server_root, server), (_root, machine)) = a_machine().await;
    let (heard, _) = phones_with(&server, vec![tap("p-1", 5_000)], &yes());
    assert_eq!(polled(&server, &machine).await[0]["order"], "p-1");
    assert_eq!(ask(&server, &machine, Command::Leave).await.0, 200);
    assert_eq!(
        heard_soon(&heard, "finish_order", 1).await,
        [refused_as("p-1", "timeout_delivered")]
    );
    // An ended machine is not asked for anything.
    let asked = heard_of(&heard, "take_order").len();
    assert_eq!(ask(&server, &machine, poll(None)).await.0, 403);
    assert_eq!(heard_of(&heard, "take_order").len(), asked);
}

#[tokio::test]
async fn an_order_for_a_machine_that_was_ended_while_it_was_taken_is_not_given() {
    let ((_server_root, server), (_root, machine)) = a_machine().await;
    let id = machine.identity.id.clone();
    let heard = Heard::default();
    let (kept, weak) = (heard.clone(), Arc::downgrade(&server));
    // Ended between phones giving the order and the machine getting it (also: phones is not asked under the lock of the book).
    server.set_neighbour(Arc::new(move |operation, input| {
        kept.lock().unwrap().push((operation.to_owned(), input));
        if operation != "take_order" {
            return Some(json!({}));
        }
        let server = weak.upgrade().unwrap();
        server.update(|book| book.fleet.leave(&id)).unwrap();
        Some(tap("p-1", 5_000))
    }));
    assert_eq!(polled(&server, &machine).await, json!([]));
    assert_eq!(
        heard_soon(&heard, "finish_order", 1).await,
        [refused_as("p-1", "timeout_delivered")]
    );
}

#[tokio::test]
async fn an_end_that_phones_does_not_take_is_told_again_until_it_does_and_not_past_the_limit() {
    let ((_server_root, server), (_root, machine)) = a_machine().await;
    let takes = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let orders = vec![tap("p-1", 10_000), tap("p-2", 600)];
    let (heard, _) = phones_with(&server, orders, &takes);
    assert_eq!(polled(&server, &machine).await[0]["order"], "p-1");
    let done = reply_to(&server, &machine, "p-1", "done", json!({})).await;
    assert_eq!(done.0, 200, "{}", done.1);
    heard_soon(&heard, "finish_order", 2).await;
    takes.store(true, std::sync::atomic::Ordering::SeqCst);
    tokio::time::sleep(std::time::Duration::from_millis(900)).await;
    let told = heard_of(&heard, "finish_order").len();
    tokio::time::sleep(std::time::Duration::from_millis(600)).await;
    assert_eq!(
        heard_of(&heard, "finish_order").len(),
        told,
        "taken: no more"
    );
    // Not taken at all: told until the limit of the order is out, and then no more.
    takes.store(false, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(polled(&server, &machine).await[0]["order"], "p-2");
    let done = reply_to(&server, &machine, "p-2", "done", json!({})).await;
    assert_eq!(done.0, 200, "{}", done.1);
    tokio::time::sleep(std::time::Duration::from_millis(1_200)).await;
    let told = heard_of(&heard, "finish_order").len();
    tokio::time::sleep(std::time::Duration::from_millis(600)).await;
    assert_eq!(heard_of(&heard, "finish_order").len(), told);
}

#[tokio::test]
async fn a_held_poll_is_let_go_the_moment_an_order_is_put_up_for_a_phone() {
    let ((_server_root, server), (_root, machine)) = a_machine().await;
    server.set_poll_hold(std::time::Duration::from_secs(10));
    let (heard, offers) = phones_with(&server, Vec::new(), &yes());
    let later = async {
        heard_soon(&heard, "take_order", 1).await;
        tokio::time::pause();
        tokio::time::sleep(std::time::Duration::from_millis(1_037)).await;
        offers.lock().unwrap().push(tap("p-1", 5_000));
        // As phones does when it puts an order up.
        app_platform::bells::PHONE_ORDER.send_replace(());
        tokio::time::Instant::now()
    };
    let (orders, put) = tokio::join!(polled(&server, &machine), later);
    assert_eq!(orders[0]["order"], "p-1", "{orders}");
    assert_eq!(put.elapsed(), std::time::Duration::ZERO);
}

#[tokio::test]
async fn a_capture_goes_to_the_machine_and_back_through_its_rounds() {
    let af = afleet(None).await;
    let bytes = picture(3 * protocol::UP_CHUNK + 11);
    let made = bytes.clone();
    let asked = acting(&af, move |_, _| {
        Ok(acts::Done {
            output: None,
            frame: Some(made.clone()),
        })
    });
    let taken = offer("c-1", "capture", json!({}), 10_000);
    let (heard, _) = phones_with(&af.server, vec![taken], &yes());
    let _rounds = rounds(&af);
    let told = heard_soon(&heard, "finish_order", 1).await;
    assert_eq!(told[0]["status"], "done", "{}", told[0]["status"]);
    assert_eq!(told[0]["frame"]["base64"], b64(&bytes));
    assert_eq!(asked.lock().unwrap()[0].0, print_of('1'));
}
