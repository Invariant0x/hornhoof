// ---- F69: a poll gives only the orders its signed answer can carry to the machine (`transport::LIMIT`) ----

/// The orders of one poll of the machine; its signed answer is within what the transport takes.
async fn answered_within_limit(server: &Shared, machine: &Shared) -> Vec<Value> {
    let wire = fleet_wire(machine, server, poll(None));
    let reply = server.receive(ORIGIN, wire).await.unwrap();
    let size = serde_json::to_vec(&reply).unwrap().len();
    assert!(
        size <= transport::LIMIT,
        "an answer of {size} bytes is more than the transport takes"
    );
    let (_, receipt) = reply
        .verify::<Receipt>(REPLY, Some(&server.identity.id))
        .unwrap();
    assert_eq!(receipt.status, 200);
    receipt.data["orders"].as_array().unwrap().clone()
}
fn ids_of(orders: &[Value]) -> Vec<String> {
    orders
        .iter()
        .map(|order| order["order"].as_str().unwrap().to_owned())
        .collect()
}
/// A call of the agent `a1` with a letter of this many bytes, queued for the machine as the proxy queues it.
fn queued(work: &Work, letter: usize) -> Result<String> {
    let crew = work.server.crew().unwrap().read().unwrap();
    let request = json!({"message": "x".repeat(letter)});
    work.server.update(|book| {
        book.fleet
            .queue_call(&crew, &work.id, "a1", None, lane(), request)
    })
}

#[tokio::test]
async fn large_orders_come_over_several_polls_in_order_and_each_once() {
    let w = work(lane_of(Ok(Some(lane())))).await;
    let sent: Vec<String> = (0..6)
        .map(|_| queued(&w, protocol::orders_room() * 2 / 5).unwrap())
        .collect();
    // One whose call is over before it goes is not given at all.
    w.server.forget(|book| book.fleet.finish_call(&sent[3]));
    // A poll with something left for it is not held.
    w.server.set_poll_hold(std::time::Duration::from_secs(30));
    let mut came = Vec::new();
    for expected in [2, 2, 1] {
        let orders = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            answered_within_limit(&w.server, &w.machine),
        )
        .await
        .expect("what waits is given at once");
        assert_eq!(orders.len(), expected);
        came.extend(ids_of(&orders));
    }
    let kept = [0, 1, 2, 4, 5].map(|n: usize| sent[n].clone());
    assert_eq!(came, kept);
    assert_eq!(held(&w.server), (0, 5, 5));
}

#[tokio::test]
async fn small_orders_still_come_in_one_answer() {
    let w = work(lane_of(Ok(Some(lane())))).await;
    let sent: Vec<String> = (0..5).map(|_| queued(&w, 100).unwrap()).collect();
    let came = answered_within_limit(&w.server, &w.machine).await;
    assert_eq!(ids_of(&came), sent);
}

#[tokio::test]
async fn an_order_that_cannot_go_even_alone_is_not_queued_and_holds_nobody_up() {
    let w = work(lane_of(Ok(Some(lane())))).await;
    assert_eq!(
        queued(&w, protocol::orders_room()).err(),
        Some(Error::TOO_LARGE)
    );
    assert_eq!(held(&w.server), (0, 0, 0));
    let tokens = w.server.read(|book| book.fleet.tokens.len()).unwrap();
    assert_eq!(tokens, 0);
    let next = queued(&w, 100).unwrap();
    let came = answered_within_limit(&w.server, &w.machine).await;
    assert_eq!(ids_of(&came), [next]);
}

#[tokio::test]
async fn a_phone_order_takes_its_place_and_the_queue_gets_back_what_it_leaves_no_room_for() {
    let w = work(lane_of(Ok(Some(lane())))).await;
    // An id this long only makes the order large: each of the two fits an answer alone, not both.
    phones_with(
        &w.server,
        vec![tap(&"p".repeat(protocol::orders_room() * 3 / 4), 5_000)],
        &yes(),
    );
    let call = queued(&w, protocol::orders_room() * 2 / 5).unwrap();
    let first = answered_within_limit(&w.server, &w.machine).await;
    assert_eq!(first.len(), 1);
    assert_eq!(first[0]["op"], "phone");
    assert_eq!(held(&w.server), (1, 1, 1));
    let second = answered_within_limit(&w.server, &w.machine).await;
    assert_eq!(ids_of(&second), [call]);
}

#[tokio::test]
async fn a_phone_order_that_no_answer_could_carry_is_refused_to_phones() {
    let ((_server_root, server), (_root, machine)) = a_machine().await;
    let id = "p".repeat(protocol::orders_room());
    let (heard, _) = phones_with(&server, vec![tap(&id, 5_000)], &yes());
    assert!(answered_within_limit(&server, &machine).await.is_empty());
    assert_eq!(
        heard_soon(&heard, "finish_order", 1).await,
        [refused_as(&id, "invalid")]
    );
}
