// ---- F69 step 2a: what a machine sends up fits the door, the model's request and answer go in parts, the packets of a machine are counted in memory ----

/// The answer of the gateway as the server tells it to the machine when it fits one piece.
fn told_whole(answer: &Value) -> Value {
    let body = answer["body"].as_str().unwrap();
    json!({"status": answer["status"], "contentType": answer["contentType"], "size": body.len(), "offset": 0,
           "data": STANDARD.encode(body), "done": true})
}
fn model_part_to(
    session: &str,
    token: &str,
    ask: &str,
    offset: usize,
    bytes: &[u8],
    done: bool,
) -> Command {
    Command::Model {
        r#box: session.into(),
        token: token.into(),
        ask: ask.into(),
        offset: offset as u64,
        data: STANDARD.encode(bytes),
        done,
    }
}
fn answer_part_to(session: &str, token: &str, ask: &str, offset: usize) -> Command {
    Command::Answer {
        r#box: session.into(),
        token: token.into(),
        ask: ask.into(),
        offset: offset as u64,
    }
}
fn session_of(order: &Value) -> String {
    order["session"].as_str().unwrap().to_owned()
}
/// A call of the agent `a1` that its machine has taken: the id of the order, the session and its token.
async fn opened(work: &Work) -> (String, String, String) {
    queued(work, 1).unwrap();
    let order = next_order(&work.server, &work.machine).await;
    let token = order["token"].as_str().unwrap().to_owned();
    (
        order["order"].as_str().unwrap().to_owned(),
        session_of(&order),
        token,
    )
}
/// What the server holds of model requests and answers.
fn model_held(server: &Shared) -> (usize, usize) {
    server
        .read(|book| (book.fleet.asks.len(), book.fleet.answers.len()))
        .unwrap()
}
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
/// The most the door of the platform and `/inbound` take.
const DOOR_BODY: usize = app_platform::ports::door::MAX_BODY;

#[tokio::test]
async fn the_largest_piece_of_each_kind_a_machine_sends_up_passes_inbound_and_one_past_the_door_does_not()
 {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    let w = &work;
    let (keeper, _) = good_keeper();
    work.server.set_keeper(Arc::new(keeper));
    let (relay, _) = relay_saying(Ok(model_ok()));
    work.server.set_relay(relay);
    // A debug build makes the packet past the door for seconds, and the call must still be open after it.
    work.server
        .set_call_wait(std::time::Duration::from_secs(120));
    while_task_open(&work, |order| {
        let (session, token) = (session_of(&order), token_of(&order));
        async move {
            let chunk = |len: usize| Command::Package {
                session: session.clone(),
                token: token.clone(),
                offset: 0,
                data: STANDARD.encode(vec![7u8; len]),
                done: None,
            };
            let (wire, told, size) = posted(&w.server, &w.machine, chunk(DOOR_BODY)).await;
            assert_eq!((wire, told), (StatusCode::PAYLOAD_TOO_LARGE, 0), "{size}");
            let (wire, told, size) = posted(&w.server, &w.machine, chunk(protocol::UP_CHUNK)).await;
            assert_eq!((wire, told), (StatusCode::OK, 200), "{size}");
            assert!(size <= DOOR_BODY, "{size}");
            let part = model_part_to(
                &session,
                &token,
                "a-1",
                0,
                &vec![b' '; protocol::UP_CHUNK],
                false,
            );
            let (wire, told, size) = posted(&w.server, &w.machine, part).await;
            assert_eq!((wire, told), (StatusCode::OK, 200), "{size}");
            assert!(size <= DOOR_BODY, "{size}");
        }
    })
    .await;
    let p = phoned().await;
    let id = capture_taken(&p, 10_000).await;
    let chunk = frame_to(&id, 0, &picture(protocol::UP_CHUNK));
    let (wire, told, size) = posted(&p.server, &p.machine, chunk).await;
    assert_eq!((wire, told), (StatusCode::OK, 200), "{size}");
    assert!(size <= DOOR_BODY, "{size}");
    let done = reply_with(&id, "done", named(protocol::UP_CHUNK));
    assert_eq!(ask(&p.server, &p.machine, done).await.0, 200);
    assert_eq!(end_of(&p.heard, &id).await["status"], "done");
}

#[tokio::test]
async fn a_model_request_comes_up_in_parts_and_the_gateway_is_asked_once_with_the_whole_of_it() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    let w = &work;
    let (relay, asked) = relay_saying(Ok(model_ok()));
    work.server.set_relay(relay);
    let request = json!({"messages": [{"role": "user", "content": "x".repeat(300_000)}]});
    let told = while_open(&work, |order| {
        let (session, token) = (session_of(&order), token_of(&order));
        let bytes = request.to_string().into_bytes();
        async move {
            let parts: Vec<&[u8]> = bytes.chunks(protocol::UP_CHUNK).collect();
            assert!(parts.len() > 3);
            // Another request of the same session comes in between: each is its own.
            let other = model_part_to(&session, &token, "a-2", 0, b"{\"q\":", false);
            assert_eq!(
                ask(&w.server, &w.machine, other).await,
                (200, json!({"ok": true}))
            );
            let mut last = (0, Value::Null);
            for (n, part) in parts.iter().enumerate() {
                let done = n + 1 == parts.len();
                let offset = n * protocol::UP_CHUNK;
                let command = model_part_to(&session, &token, "a-1", offset, part, done);
                last = ask(&w.server, &w.machine, command).await;
                assert_eq!(last.0, 200, "{n}: {}", last.1);
            }
            last.1
        }
    })
    .await;
    assert_eq!(told, told_whole(&model_ok()));
    assert_eq!(
        asked.lock().unwrap().clone(),
        [(
            "alice".to_owned(),
            json!({"agent": "a1", "request": request})
        )]
    );
    // The call is over: nothing of any request is left, the one that was never finished among them.
    assert_eq!(model_held(&work.server), (0, 0));
}

#[tokio::test]
async fn a_part_that_is_not_the_next_too_big_or_past_the_most_is_refused_and_the_gateway_is_not_asked()
 {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    let w = &work;
    let (relay, asked) = relay_saying(Ok(model_ok()));
    work.server.set_relay(relay);
    while_open(&work, |order| {
        let (session, token) = (session_of(&order), token_of(&order));
        async move {
            let send = |ask_id: &str, offset: usize, bytes: &[u8], done: bool| {
                model_part_to(&session, &token, ask_id, offset, bytes, done)
            };
            let wrong = model_part_to(&session, "wrong", "a-1", 0, b"{}", true);
            assert_eq!(ask(&w.server, &w.machine, wrong).await.0, 403);
            for (command, status) in [
                (
                    send("a-1", 0, &vec![b' '; protocol::UP_CHUNK + 1], false),
                    400,
                ),
                (send("a-1", 0, b"", false), 400),
                (send("", 0, b"{}", true), 400),
                (send(&"a".repeat(101), 0, b"{}", true), 400),
                (send("a-1", 5, b"abc", false), 409),
                (send("a-1", 0, b"{", true), 400),
            ] {
                let (got, told) = ask(&w.server, &w.machine, command).await;
                assert_eq!(got, status, "{told}");
            }
            assert_eq!(model_held(&w.server), (0, 0));
            // A part taken once is not taken again.
            assert_eq!(
                ask(&w.server, &w.machine, send("a-2", 0, b"abc", false))
                    .await
                    .0,
                200
            );
            assert_eq!(
                ask(&w.server, &w.machine, send("a-2", 0, b"abc", false))
                    .await
                    .0,
                409
            );
            // A request past `MODEL_MOST` is too large, and what was held of it goes.
            w.server.forget(|book| {
                book.fleet.asks.insert(
                    (session.clone(), "big".into()),
                    vec![b' '; fleet::MODEL_MOST].into(),
                );
            });
            let past = send("big", fleet::MODEL_MOST, b" ", false);
            assert_eq!(
                ask(&w.server, &w.machine, past).await,
                (413, json!({"error": "too-large"}))
            );
            assert_eq!(model_held(&w.server), (1, 0));
        }
    })
    .await;
    assert!(asked.lock().unwrap().is_empty());
}

#[test]
fn the_requests_and_answers_being_held_take_at_most_sixteen_of_the_largest_together() {
    let (_root, server) = fleet_server();
    server.forget(|book| {
        for n in 0..8 {
            let key = (format!("s{n}"), "a".to_owned());
            book.fleet
                .asks
                .insert(key.clone(), vec![0; fleet::MODEL_MOST].into());
            book.fleet
                .answers
                .insert(key, vec![0; fleet::MODEL_MOST].into());
        }
        // One byte more of any request is refused, and nothing is dropped.
        assert_eq!(
            book.fleet.model_part("s99", "a", 0, b"x", false),
            Err(Error::LIMIT)
        );
        assert_eq!((book.fleet.asks.len(), book.fleet.answers.len()), (8, 8));
        book.fleet.answers.clear();
        assert_eq!(book.fleet.model_part("s99", "a", 0, b"x", false), Ok(None));
    });
}

#[tokio::test]
async fn an_answer_of_the_model_bigger_than_one_piece_is_held_and_taken_by_offset_and_the_model_is_asked_once()
 {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    let w = &work;
    // Quotes and new lines: what JSON would make twice as long goes as base64.
    let body = "data: \"q\"\n\n".repeat(100_000);
    let answer = json!({"status": 200, "contentType": "text/event-stream", "body": body});
    let (relay, asked) = relay_saying(Ok(answer));
    work.server.set_relay(relay);
    while_open(&work, |order| {
        let (session, token) = (session_of(&order), token_of(&order));
        let body = body.clone();
        async move {
            let (status, first) = ask(
                &w.server,
                &w.machine,
                model_part_to(&session, &token, "a-1", 0, b"{}", true),
            )
            .await;
            assert_eq!(status, 200, "{first}");
            assert_eq!(
                (first["status"].as_u64(), first["contentType"].as_str()),
                (Some(200), Some("text/event-stream"))
            );
            assert_eq!(first["size"].as_u64(), Some(body.len() as u64));
            assert_eq!(first["done"], false);
            let mut down = STANDARD.decode(first["data"].as_str().unwrap()).unwrap();
            let wrong = answer_part_to(&session, "wrong", "a-1", down.len());
            assert_eq!(ask(&w.server, &w.machine, wrong).await.0, 403);
            let mut pieces = 0;
            loop {
                pieces += 1;
                assert!(pieces < 100, "the answer does not end");
                let offset = down.len();
                let next = answer_part_to(&session, &token, "a-1", offset);
                let (status, told) = ask(&w.server, &w.machine, next).await;
                assert_eq!(status, 200, "{told}");
                assert_eq!(told["offset"].as_u64(), Some(offset as u64));
                let text = told["data"].as_str().unwrap();
                assert!(text.len() < 400 * 1024, "one answer fits the transport");
                down.extend(STANDARD.decode(text).unwrap());
                if told["done"] == true {
                    break;
                }
                // A piece asked again is the same piece.
                let again = answer_part_to(&session, &token, "a-1", offset);
                assert_eq!(ask(&w.server, &w.machine, again).await, (200, told));
            }
            assert_eq!(down, body.as_bytes());
            // Taken whole: gone.
            assert_eq!(model_held(&w.server), (0, 0));
            let after = answer_part_to(&session, &token, "a-1", 0);
            assert_eq!(ask(&w.server, &w.machine, after).await.0, 409);
        }
    })
    .await;
    assert_eq!(asked.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn what_is_held_of_the_model_goes_with_the_call_and_the_machine() {
    let work = work(lane_of(Ok(Some(lane())))).await;
    let (relay, _) = relay_saying(Ok(
        json!({"status": 200, "contentType": "text/plain", "body": "y".repeat(600_000)}),
    ));
    work.server.set_relay(relay);
    for by_leave in [false, true] {
        let (order, session, token) = opened(&work).await;
        let send =
            |ask_id: &str, done: bool| model_part_to(&session, &token, ask_id, 0, b"{}", done);
        assert_eq!(
            ask(&work.server, &work.machine, send("a-1", false)).await.0,
            200
        );
        assert_eq!(
            ask(&work.server, &work.machine, send("a-2", true)).await.0,
            200
        );
        assert_eq!(model_held(&work.server), (1, 1));
        work.server
            .update(|book| {
                if by_leave {
                    book.fleet.leave(&work.id)
                } else {
                    book.fleet.finish_call(&order);
                    Ok(())
                }
            })
            .unwrap();
        assert_eq!(model_held(&work.server), (0, 0), "{by_leave}");
    }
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
    // A command that changes nothing (no such call): it is admitted, then refused.
    let answer_of_none = Command::Answer {
        r#box: "none".into(),
        token: "x".into(),
        ask: "x".into(),
        offset: 0,
    };
    assert_eq!(ask(&server, &machine, answer_of_none).await.0, 403);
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

#[tokio::test]
async fn a_line_sends_a_big_request_and_takes_a_big_answer_and_a_full_window_is_waited_out() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let (started, release) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let wired = lane_runtime_line(Line::Waits {
        started: started.clone(),
        release: release.clone(),
    });
    let af = afleet(Some(wired.port.clone())).await;
    let body = "z\n".repeat(500_000);
    let (relay, asked) = relay_saying(Ok(
        json!({"status": 200, "contentType": "text/plain", "body": body}),
    ));
    af.server.set_relay(relay);
    af.server.set_call_wait(std::time::Duration::from_secs(60));
    let _rounds = up(&af).await;
    let call = chat_through(&af, chat_body());
    let line = async {
        soon(started.notified()).await;
        let runtime = wired.told.lock().unwrap()[0]["runtime"].clone();
        let token = runtime["token"].as_str().unwrap().to_owned();
        let request = json!({"messages": [{"role": "user", "content": "w".repeat(300_000)}]});
        // The window of the server is full for a second or two: the machine asks again with a new packet, and the line sees none of it.
        let id = af.id.clone();
        af.server.forget(|book| {
            let window = book.fleet.replay.entry(id).or_default();
            window.clear();
            for n in 0..8192 {
                window.insert(format!("n{n}"), now() + 1);
            }
        });
        let (code, text) = ask_relay(
            &runtime,
            Some(&token),
            None,
            request.to_string().into_bytes(),
        )
        .await
        .unwrap();
        assert_eq!(code, 200);
        assert!(text == body, "{} of {}", text.len(), body.len());
        assert_eq!(
            asked.lock().unwrap().clone().pop().unwrap().1["request"],
            request
        );
        assert_eq!(asked.lock().unwrap().len(), 1);
        assert!(sent_with(&af, "model").len() > 5, "{:?}", sent_ops(&af));
        assert_eq!(sent_with(&af, "answer").len(), 3);
        release.notify_one();
    };
    let ((status, told), ()) = tokio::join!(call, line);
    assert_eq!(status, StatusCode::OK, "{told}");
}

/// How many answers have room held for them: asked of the gateway and not yet back.
fn room_held(server: &Shared) -> usize {
    server.read(|book| book.fleet.pending.len()).unwrap()
}
/// A gateway that says it was asked and answers only when it is let go.
fn relay_held() -> (
    fleet::ModelRelay,
    Arc<Notify>,
    std::sync::mpsc::Sender<()>,
    Asked,
) {
    let asked = Asked::default();
    let kept = asked.clone();
    let started = Arc::new(Notify::new());
    let told = started.clone();
    let (release, waiting) = std::sync::mpsc::channel::<()>();
    let waiting = Mutex::new(waiting);
    let relay = fleet::ModelRelay(Arc::new(move |who, input| {
        kept.lock().unwrap().push((who.id.clone(), input));
        told.notify_one();
        waiting
            .lock()
            .unwrap()
            .recv_timeout(std::time::Duration::from_secs(10))
            .ok();
        Ok(model_ok())
    }));
    (relay, started, release, asked)
}

#[tokio::test]
async fn room_for_an_answer_is_taken_before_the_gateway_is_asked_and_the_last_part_refused_for_it_can_be_sent_again()
 {
    let work = work(lane_of(Ok(Some(lane())))).await;
    let (relay, asked) = relay_saying(Ok(model_ok()));
    work.server.set_relay(relay);
    let (_, session, token) = opened(&work).await;
    // 30 MiB and one byte are held: 2 MiB more for an answer do not fit 32 MiB.
    work.server.forget(|book| {
        for n in 0..15 {
            let key = (format!("s{n}"), "a".to_owned());
            book.fleet
                .answers
                .insert(key, vec![0; fleet::MODEL_MOST].into());
        }
        book.fleet
            .answers
            .insert(("s15".into(), "a".into()), vec![0].into());
    });
    let send = || model_part_to(&session, &token, "a-1", 0, b"{}", true);
    assert_eq!(
        ask(&work.server, &work.machine, send()).await,
        (429, json!({"error": "limit"}))
    );
    assert!(asked.lock().unwrap().is_empty());
    assert_eq!(model_held(&work.server), (0, 16));
    work.server.forget(|book| {
        book.fleet.answers.remove(&("s15".into(), "a".into()));
    });
    assert_eq!(
        ask(&work.server, &work.machine, send()).await,
        (200, told_whole(&model_ok()))
    );
    assert_eq!(asked.lock().unwrap().len(), 1);
    assert_eq!(room_held(&work.server), 0);
}

#[tokio::test]
async fn while_the_gateway_answers_the_same_request_is_409_and_the_room_goes_however_the_wait_ends()
{
    let work = work(lane_of(Ok(Some(lane())))).await;
    let (relay, started, release, asked) = relay_held();
    work.server.set_relay(relay);
    let (order, session, token) = opened(&work).await;
    let send = |ask_id: &str| model_part_to(&session, &token, ask_id, 0, b"{}", true);
    let first = ask(&work.server, &work.machine, send("a-1"));
    let second = async {
        soon(started.notified()).await;
        assert_eq!(room_held(&work.server), 1);
        let again = ask(&work.server, &work.machine, send("a-1")).await;
        release.send(()).unwrap();
        again
    };
    let (first, again) = tokio::join!(first, second);
    assert_eq!(again.0, 409, "{}", again.1);
    assert_eq!(first, (200, told_whole(&model_ok())));
    assert_eq!(asked.lock().unwrap().len(), 1);
    assert_eq!(room_held(&work.server), 0);
    // The wait is cut off.
    tokio::select! {
        _ = ask(&work.server, &work.machine, send("a-2")) => panic!("the gateway is held"),
        () = soon(started.notified()) => {}
    }
    assert_eq!(room_held(&work.server), 0);
    release.send(()).unwrap();
    // The call ends while the gateway answers: its room goes with it.
    let third = ask(&work.server, &work.machine, send("a-3"));
    let gone = async {
        soon(started.notified()).await;
        work.server
            .update(|book| {
                book.fleet.finish_call(&order);
                Ok(())
            })
            .unwrap();
        let held = room_held(&work.server);
        release.send(()).unwrap();
        held
    };
    let (_, held) = tokio::join!(third, gone);
    assert_eq!(held, 0);
}

#[tokio::test]
async fn a_request_of_exactly_the_most_from_the_line_passes_and_one_byte_more_is_413_with_no_part_sent()
 {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let (started, release) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let wired = lane_runtime_line(Line::Waits {
        started: started.clone(),
        release: release.clone(),
    });
    let af = afleet(Some(wired.port.clone())).await;
    let (relay, asked) = relay_saying(Ok(model_ok()));
    af.server.set_relay(relay);
    af.server.set_call_wait(std::time::Duration::from_secs(60));
    let _rounds = up(&af).await;
    let call = chat_through(&af, chat_body());
    let line = async {
        soon(started.notified()).await;
        let runtime = wired.told.lock().unwrap()[0]["runtime"].clone();
        let token = runtime["token"].as_str().unwrap().to_owned();
        // `{"a":""}` is 8 bytes.
        let exact = format!("{{\"a\":\"{}\"}}", "x".repeat(fleet::MODEL_MOST - 8));
        let (code, text) = ask_relay(&runtime, Some(&token), None, exact.clone().into_bytes())
            .await
            .unwrap();
        assert_eq!(code, 200, "{text}");
        assert_eq!(asked.lock().unwrap()[0].1["request"].to_string(), exact);
        assert_eq!(
            sent_with(&af, "model").len(),
            fleet::MODEL_MOST / protocol::UP_CHUNK
        );
        let too_long = format!("Content-Length: {}\r\n", fleet::MODEL_MOST + 1);
        assert_eq!(raw_to_relay(&runtime, &token, &too_long, &[]).await, 413);
        let mut chunked = format!("{:x}\r\n", fleet::MODEL_MOST + 1).into_bytes();
        chunked.extend(vec![b' '; fleet::MODEL_MOST + 1]);
        chunked.extend(b"\r\n0\r\n\r\n");
        let head = "Transfer-Encoding: chunked\r\n";
        assert_eq!(raw_to_relay(&runtime, &token, head, &chunked).await, 413);
        assert_eq!(
            sent_with(&af, "model").len(),
            fleet::MODEL_MOST / protocol::UP_CHUNK
        );
        release.notify_one();
    };
    let ((status, told), ()) = tokio::join!(call, line);
    assert_eq!(status, StatusCode::OK, "{told}");
}

// ---- F69 step 2b: the line is told the server's own refusal; a call that cannot be queued does not take a turn ----

#[tokio::test]
async fn the_servers_refusal_of_a_request_of_the_model_is_told_to_the_line_by_its_status_and_word()
{
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let (started, release) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let wired = lane_runtime_line(Line::Waits {
        started: started.clone(),
        release: release.clone(),
    });
    let af = afleet(Some(wired.port.clone())).await;
    af.server.set_call_wait(std::time::Duration::from_secs(30));
    let _rounds = up(&af).await;
    let call = chat_through(&af, chat_body());
    let line = async {
        soon(started.notified()).await;
        let runtime = wired.told.lock().unwrap()[0]["runtime"].clone();
        let token = runtime["token"].as_str().unwrap().to_owned();
        for (code, status, word) in [
            ("sign-in-profile", 409, "sign-in-profile"),
            ("invalid", 400, "invalid"),
            ("too-large", 413, "too-large"),
            ("unavailable", 503, "unavailable"),
            ("something-else", 502, "bad-reply"),
        ] {
            let (relay, _) = relay_saying(Ok(json!({"refused": {"code": code}})));
            af.server.set_relay(relay);
            let (got, text) = ask_relay(&runtime, Some(&token), None, b"{}".to_vec())
                .await
                .unwrap();
            assert_eq!(
                (got, serde_json::from_str::<Value>(&text).unwrap()),
                (status, json!({"error": word})),
                "{code}"
            );
        }
        release.notify_one();
    };
    let ((status, told), ()) = tokio::join!(call, line);
    assert_eq!(status, StatusCode::OK, "{told}");
}

#[tokio::test]
async fn a_call_that_cannot_be_queued_is_refused_before_the_lane_is_asked_for() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    for (task, waiting, status, word) in
        [(None, 64, 429, "limit"), (Some("t-1"), 1, 409, "task-busy")]
    {
        let counted = asked.clone();
        let lanes = fleet::LaneOf(Arc::new(move |_, _, _, _| {
            counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(Some(in_lane(lane())))
        }));
        let work = work(lanes).await;
        let snapshot = crew_source(&[("a1", Some(work.id.as_str()))])
            .read()
            .unwrap();
        work.server
            .update(|book| {
                for _ in 0..waiting {
                    let task = task.map(str::to_owned);
                    book.fleet
                        .queue_call(&snapshot, &work.id, "a1", task, lane(), json!({}))?;
                }
                Ok(())
            })
            .unwrap();
        let body = match task {
            Some(task) => chat_for_task(task, None),
            None => chat_body(),
        };
        let (got, told) = chat_with(&work, body).await;
        assert_eq!(
            (got.as_u16(), told["error"].as_str()),
            (status, Some(word)),
            "{told}"
        );
        assert_eq!(held(&work.server), (waiting, 0, waiting));
    }
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 0);
}

#[tokio::test]
async fn the_lane_is_asked_for_with_the_text_of_the_letter_and_nothing_else_of_it() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let told: Arc<Mutex<Vec<Option<String>>>> = Arc::default();
    let seen = told.clone();
    let lanes = fleet::LaneOf(Arc::new(move |_, _, message, _| {
        seen.lock().unwrap().push(message.map(str::to_owned));
        Err(fleet::NoLane::Runtime)
    }));
    let work = work(lanes.clone()).await;
    let mut letter = chat_body();
    letter["message"] = json!("the letter");
    letter["displayMessage"] = json!("shown");
    letter["history"] = json!([{"role": "assistant", "text": "old"}]);
    chat_with(&work, letter).await;
    // The route takes no call without a letter: these are made as the proxy makes them.
    for body in [
        json!({"agentId": "a1"}),
        json!({"agentId": "a1", "message": 7}),
        json!({"agentId": "a1", "message": null}),
    ] {
        let through = FleetThrough {
            id: &work.id,
            live: app_platform::work::Liveness::Online,
            path: "chat",
            agent: Some("a1"),
            body: Some(body),
            crew: Some(crew_source(&[("a1", Some(work.id.as_str()))])),
            call: FleetCall {
                lane: Some(lanes.clone()),
                files: None,
                user: access(true, false).user,
                judge: None,
                officer: None,
            },
        };
        assert_eq!(
            through_the_fleet(&work.server, through).await.err(),
            Some(Error::RUNTIME_NOT_READY)
        );
    }
    assert_eq!(
        *told.lock().unwrap(),
        [Some("the letter".to_owned()), None, None, None]
    );
}

#[test]
fn the_input_of_fleet_lane_has_the_letter_only_when_there_is_one() {
    assert_eq!(
        lane_input("a1", Some("hi"), None),
        json!({"agent": "a1", "message": "hi"})
    );
    // Not `null`: the work slice takes that as a wrong input.
    assert_eq!(lane_input("a1", None, None), json!({"agent": "a1"}));
}

#[tokio::test]
async fn a_call_without_a_body_is_400_and_takes_no_turn() {
    let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = asked.clone();
    let lanes = fleet::LaneOf(Arc::new(move |_, _, _, _| {
        counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(Some(in_lane(lane())))
    }));
    let work = work(lanes.clone()).await;
    // The route of a POST always has a body: the call is made as the proxy makes it.
    let through = FleetThrough {
        id: &work.id,
        live: app_platform::work::Liveness::Online,
        path: "chat",
        agent: Some("a1"),
        body: None,
        crew: Some(crew_source(&[("a1", Some(work.id.as_str()))])),
        call: FleetCall {
            lane: Some(lanes),
            files: None,
            user: access(true, false).user,
            judge: None,
            officer: None,
        },
    };
    assert_eq!(
        through_the_fleet(&work.server, through).await.err(),
        Some(Error::INVALID)
    );
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 0);
}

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
