// ---- F69 step 4C: the work of an agent on a machine of the fleet is a call order, and the reply of the machine is the answer ----

/// A server, two computers enrolled by alice, an agent `a1` the crew binds to the first, and an app with the lane the work slice would tell.
struct Work {
    server: Shared,
    app: Router,
    machine: Shared,
    other: Shared,
    id: String,
    _roots: (Fixture, Fixture, Fixture),
}
fn lane() -> fleet::Lane {
    fleet::Lane {
        kind: "api".into(),
        protocol: "openai".into(),
        model: Some("m-1".into()),
    }
}
fn in_lane(lane: fleet::Lane) -> fleet::Told {
    fleet::Told::Lane(fleet::Laned { lane, letter: None })
}
fn lane_of(answer: std::result::Result<Option<fleet::Lane>, fleet::NoLane>) -> fleet::LaneOf {
    fleet::LaneOf(Arc::new(move |_, _, _, _| {
        answer.clone().map(|found| found.map(in_lane))
    }))
}
async fn work(lanes: fleet::LaneOf) -> Work {
    let (server_root, server) = fleet_server();
    let enrolling = fleet_app(&server, crew_source(&[]));
    let (first_root, machine, _) = enrolled(&server, &enrolling, "alice").await;
    let (second_root, other, _) = enrolled(&server, &enrolling, "alice").await;
    let id = machine.identity.id.clone();
    let crew = crew_source(&[("a1", Some(id.as_str()))]);
    server.set_crew(crew.clone());
    server.set_call_wait(std::time::Duration::from_secs(5));
    let app = routes(Some(server.clone()))
        .layer(Extension(providers().0))
        .layer(Extension(Publication::new(443, Some(ORIGIN.into()))))
        .layer(Extension(crew))
        .layer(Extension(lanes));
    Work {
        server,
        app,
        machine,
        other,
        id,
        _roots: (server_root, first_root, second_root),
    }
}
fn chat_body() -> Value {
    json!({"expectedProfile":"prof-1","agentId":"a1","message":"Hi"})
}
async fn chat(work: &Work) -> (StatusCode, Value) {
    send(
        &work.app,
        access(true, false),
        &format!("/{}/providers/chat", work.id),
        Some(chat_body()),
    )
    .await
}
/// What the server holds for the machines: orders waiting, orders given, calls waited on.
fn held(server: &Shared) -> (usize, usize, usize) {
    server
        .read(|book| {
            (
                book.fleet.queue.values().map(Vec::len).sum::<usize>(),
                book.fleet.given.len(),
                book.fleet.calls.len(),
            )
        })
        .unwrap()
}
/// The machine polls until an order comes (the server holds nothing back in these tests).
async fn next_order(server: &Shared, machine: &Shared) -> Value {
    for _ in 0..200 {
        let (status, told) = ask(server, machine, poll(None)).await;
        assert_eq!(status, 200, "{told}");
        let orders = told["orders"].as_array().unwrap();
        if let Some(order) = orders.first() {
            assert_eq!(
                orders.len(),
                1,
                "the other orders would be lost here: {told}"
            );
            // Who signs on that computer comes with the turns.
            assert!(told["author"]["email"].is_string(), "{told}");
            return order.clone();
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("no order came");
}
/// The machine polls until `count` orders have come, however many one poll brings.
async fn orders_of(server: &Shared, machine: &Shared, count: usize) -> Vec<Value> {
    let mut taken = Vec::new();
    for _ in 0..200 {
        let (status, told) = ask(server, machine, poll(None)).await;
        assert_eq!(status, 200, "{told}");
        taken.extend(told["orders"].as_array().unwrap().iter().cloned());
        if taken.len() >= count {
            assert_eq!(taken.len(), count, "{taken:?}");
            return taken;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("{count} orders did not come: {taken:?}");
}
async fn reply_to(
    server: &Shared,
    machine: &Shared,
    order: &str,
    status: &str,
    data: Value,
) -> (u16, Value) {
    ask(
        server,
        machine,
        Command::Reply {
            order: order.into(),
            status: status.into(),
            data,
        },
    )
    .await
}
fn ok_reply(text: &str) -> Value {
    json!({"status": 200, "body": {"reply": text}})
}

#[tokio::test]
async fn an_agent_whose_profile_cannot_work_on_a_machine_is_409_and_one_whose_runtime_is_not_there_is_503_and_nothing_is_queued()
 {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    for (answer, status, error) in [
        (Ok(None), 409, "sign-in-profile"),
        (Err(fleet::NoLane::Runtime), 503, "runtime-not-ready"),
        (Err(fleet::NoLane::Limit), 429, "limit"),
    ] {
        let work = work(lane_of(answer)).await;
        let (got, told) = chat(&work).await;
        assert_eq!(
            (got.as_u16(), told["error"].as_str()),
            (status, Some(error)),
            "{told}"
        );
        assert_eq!(held(&work.server), (0, 0, 0));
    }
}

#[tokio::test]
async fn a_letter_the_work_slice_cannot_run_on_a_machine_is_409_in_its_words_and_nothing_is_queued()
{
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let text = "a letter with a file does not go to another computer";
    let work = work(lane_of(Err(fleet::NoLane::Attachments(text.into())))).await;
    assert_eq!(
        chat(&work).await,
        (
            StatusCode::CONFLICT,
            json!({"error": text, "reason": "attachments_unsupported"})
        )
    );
    assert_eq!((held(&work.server), tags(&work.server)), ((0, 0, 0), 0));
}

#[tokio::test]
async fn a_chat_for_an_agent_on_an_online_machine_is_a_call_order_for_that_machine_and_its_reply_is_the_answer()
 {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    let machine_side = async {
        let order = next_order(&work.server, &work.machine).await;
        let session = order["session"].as_str().unwrap().to_owned();
        // Read while the call lives: its end forgets the tag.
        let tag = work
            .server
            .read(|book| book.fleet.tokens.get(&session).cloned())
            .unwrap();
        let (status, told) = reply_to(
            &work.server,
            &work.machine,
            order["order"].as_str().unwrap(),
            "ok",
            ok_reply("from the machine"),
        )
        .await;
        assert_eq!(status, 200, "{told}");
        (order, tag)
    };
    let ((status, told), (order, tag)) = tokio::join!(chat(&work), machine_side);
    assert_eq!(status, StatusCode::OK, "{told}");
    assert_eq!(told, json!({"reply": "from the machine"}));
    // The order: exactly these fields; the lane the work slice told; the body of the chat as it came; a session and its token, different.
    let mut keys: Vec<&str> = order
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            "agent",
            "lane",
            "machineId",
            "op",
            "order",
            "request",
            "session",
            "token"
        ]
    );
    assert_eq!(order["op"], "call");
    assert_eq!(order["agent"], "a1");
    assert_eq!(order["machineId"], work.id.as_str());
    assert_eq!(
        order["lane"],
        json!({"kind": "api", "protocol": "openai", "model": "m-1"})
    );
    assert_eq!(order["request"], chat_body());
    let (session, token) = (
        order["session"].as_str().unwrap(),
        order["token"].as_str().unwrap(),
    );
    assert!(!session.is_empty() && !token.is_empty() && session != token);
    // The book kept a tag of the token while the call lived, never the token; and nothing is left behind.
    assert_ne!(tag.expect("a tag for the session"), token.as_bytes());
    assert_eq!(
        work.server
            .read(|book| book.fleet.tokens.get(session).cloned())
            .unwrap(),
        None
    );
    assert_eq!(held(&work.server), (0, 0, 0));
}

#[tokio::test]
async fn a_reply_that_says_the_call_failed_is_the_answer_with_its_own_status() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    let machine_side = async {
        let order = next_order(&work.server, &work.machine).await;
        let failed = json!({"status": 503, "body": {"error": "runtime-not-ready"}});
        reply_to(
            &work.server,
            &work.machine,
            order["order"].as_str().unwrap(),
            "refused",
            failed,
        )
        .await
    };
    let ((status, told), (replied, _)) = tokio::join!(chat(&work), machine_side);
    assert_eq!(replied, 200);
    assert_eq!(
        (status, told),
        (
            StatusCode::SERVICE_UNAVAILABLE,
            json!({"error": "runtime-not-ready"})
        )
    );
    assert_eq!(held(&work.server), (0, 0, 0));
}

#[tokio::test]
async fn a_reply_to_a_call_is_taken_only_from_the_machine_it_was_given_to_and_once() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    let machine_side = async {
        let order = next_order(&work.server, &work.machine).await;
        let id = order["order"].as_str().unwrap().to_owned();
        // Another machine of the fleet, an order that was never given, a status that is not a word: refused, and the call still waits.
        let other = reply_to(&work.server, &work.other, &id, "ok", ok_reply("not yours"))
            .await
            .0;
        let unknown = reply_to(
            &work.server,
            &work.machine,
            "no-such-order",
            "ok",
            ok_reply("x"),
        )
        .await
        .0;
        let not_a_word = reply_to(
            &work.server,
            &work.machine,
            &id,
            "NOT A WORD",
            ok_reply("x"),
        )
        .await
        .0;
        assert_eq!((other, unknown, not_a_word), (403, 403, 400));
        assert_eq!(held(&work.server).2, 1, "the call still waits");
        let taken = reply_to(&work.server, &work.machine, &id, "ok", ok_reply("mine"))
            .await
            .0;
        // Once: the order is not given any more.
        let twice = reply_to(&work.server, &work.machine, &id, "ok", ok_reply("again"))
            .await
            .0;
        (taken, twice)
    };
    let ((status, told), (taken, twice)) = tokio::join!(chat(&work), machine_side);
    assert_eq!((taken, twice), (200, 403));
    assert_eq!((status, told), (StatusCode::OK, json!({"reply": "mine"})));
}

/// F98: the turn was paid for where it began; moving the agent meanwhile does not lose its answer.
#[tokio::test]
async fn the_answer_of_a_turn_is_taken_when_its_agent_was_moved_to_another_computer_meanwhile() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    let moved = crew_source(&[("a1", Some(work.other.identity.id.as_str()))]);
    for app in [work.app.clone(), own_profile_app(&work)] {
        let path = format!("/{}/providers/chat", work.id);
        let asked = send(&app, access(true, false), &path, Some(chat_body()));
        let machine_side = async {
            let order = next_order(&work.server, &work.machine).await;
            let id = order["order"].as_str().unwrap().to_owned();
            work.server.set_crew(moved.clone());
            reply_to(&work.server, &work.machine, &id, "ok", ok_reply("done")).await
        };
        let ((status, told), (taken, _)) = tokio::join!(asked, machine_side);
        assert_eq!((taken, status), (200, StatusCode::OK), "{told}");
        assert_eq!(told["reply"], "done");
    }
}

#[tokio::test]
async fn a_call_nobody_answers_is_504_and_leaves_nothing_behind_not_even_the_order_the_machine_took()
 {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    work.server
        .set_call_wait(std::time::Duration::from_millis(300));
    // Nobody polls: the order waits in the queue, and goes with the call.
    let (status, told) = chat(&work).await;
    assert_eq!(
        (status, told["error"].as_str()),
        (StatusCode::GATEWAY_TIMEOUT, Some("timeout")),
        "{told}"
    );
    assert_eq!(held(&work.server), (0, 0, 0));
    // The machine took the order and never answered: it goes too, and a late reply is not taken.
    let taken = async { next_order(&work.server, &work.machine).await };
    let ((status, _), order) = tokio::join!(chat(&work), taken);
    assert_eq!(status, StatusCode::GATEWAY_TIMEOUT);
    assert_eq!(held(&work.server), (0, 0, 0));
    let late = reply_to(
        &work.server,
        &work.machine,
        order["order"].as_str().unwrap(),
        "ok",
        ok_reply("late"),
    )
    .await;
    assert_eq!(late.0, 403);
}

#[tokio::test]
async fn a_machine_that_is_ended_while_the_call_waits_ends_the_call_with_revoked() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    let ending = async {
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        work.server
            .update(|book| book.fleet.revoke(&work.id))
            .unwrap();
    };
    let ((status, told), ()) = tokio::join!(chat(&work), ending);
    assert_eq!(
        (status, told["error"].as_str()),
        (StatusCode::FORBIDDEN, Some("revoked")),
        "{told}"
    );
    assert_eq!(held(&work.server), (0, 0, 0));
}

// F69: the machine's subscription lost its sign-in. A 401 of this server would read as the person being signed out of
// the ship, so it goes as a failed turn whose reason is the sign-in, which the chat has words of its own for.
#[tokio::test]
async fn a_machine_that_needs_a_sign_in_is_told_as_that_and_not_as_a_bad_reply() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    let machine_side = async {
        let order = next_order(&work.server, &work.machine).await;
        let data = json!({"status": 401, "body": {"error": "Требуется вход", "note": "said by the machine"}});
        let order = order["order"].as_str().unwrap();
        reply_to(&work.server, &work.machine, order, "ok", data)
            .await
            .0
    };
    let ((status, told), replied) = tokio::join!(chat(&work), machine_side);
    assert_eq!(replied, 200);
    assert_eq!(
        (status, told),
        (
            StatusCode::BAD_GATEWAY,
            json!({"error": "Sign-in required", "reason": "sign_in"})
        )
    );
}

#[tokio::test]
async fn the_status_a_machine_gives_a_call_is_passed_only_when_it_is_an_answer_and_never_as_a_sign_in_or_a_redirect_of_this_server()
 {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    let table: Vec<(Value, u16)> = vec![
        // Passed: 200 and the errors of an answer.
        (json!(200), 200),
        (json!(400), 400),
        (json!(404), 404),
        (json!(429), 429),
        (json!(500), 500),
        (json!(503), 503),
        (json!(599), 599),
        // Not passed: informational, success that is not 200, redirections, the sign-in of a server and of a proxy, out of range, not a number.
        (json!(100), 502),
        (json!(101), 502),
        (json!(201), 502),
        (json!(204), 502),
        (json!(206), 502),
        (json!(301), 502),
        (json!(302), 502),
        (json!(307), 502),
        (json!(399), 502),
        (json!(407), 502),
        (json!(600), 502),
        (json!(0), 502),
        (json!(99999), 502),
        (json!(-1), 502),
        (json!(200.5), 502),
        (json!("200"), 502),
        (Value::Null, 502),
    ];
    for (given, expected) in table {
        let body = json!({"reply": "x", "note": "said by the machine"});
        let machine_side = async {
            let order = next_order(&work.server, &work.machine).await;
            let data = json!({"status": given, "body": body});
            reply_to(
                &work.server,
                &work.machine,
                order["order"].as_str().unwrap(),
                "ok",
                data,
            )
            .await
            .0
        };
        let ((status, told), replied) = tokio::join!(chat(&work), machine_side);
        assert_eq!(replied, 200, "{given}");
        assert_eq!(status.as_u16(), expected, "{given}: {told}");
        if expected == 502 {
            // The body of the machine is not passed: only the word of this server.
            assert_eq!(told, json!({"error": "bad-reply"}), "{given}");
        } else {
            assert_eq!(told, body, "{given}");
        }
        assert_eq!(held(&work.server), (0, 0, 0), "{given}");
    }
}

#[tokio::test]
async fn a_reply_over_the_limit_fails_the_call_at_once_and_the_machine_is_refused() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    // Under the limit (`MAX_BYTES` of data) it is taken.
    let machine_side = async {
        let order = next_order(&work.server, &work.machine).await;
        let data = json!({"status": 200, "body": {"reply": "x".repeat(fleet::MAX_BYTES - 1_000)}});
        reply_to(
            &work.server,
            &work.machine,
            order["order"].as_str().unwrap(),
            "ok",
            data,
        )
        .await
        .0
    };
    let ((status, _), replied) = tokio::join!(chat(&work), machine_side);
    assert_eq!((status, replied), (StatusCode::OK, 200));
    // Over it: the caller is told at once (not after the wait of the call, 5 s here), and the machine is told it is too large.
    let machine_side = async {
        let order = next_order(&work.server, &work.machine).await;
        let data = json!({"status": 200, "body": {"reply": "x".repeat(fleet::MAX_BYTES)}});
        reply_to(
            &work.server,
            &work.machine,
            order["order"].as_str().unwrap(),
            "ok",
            data,
        )
        .await
        .0
    };
    let ((status, told), replied) =
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            tokio::join!(chat(&work), machine_side)
        })
        .await
        .expect("the caller is told at once");
    assert_eq!(
        (status.as_u16(), told["error"].as_str()),
        (502, Some("reply-too-large")),
        "{told}"
    );
    assert_eq!(replied, 413);
    assert_eq!(held(&work.server), (0, 0, 0));
}

#[tokio::test]
async fn a_reply_over_the_limit_from_a_machine_that_was_not_given_the_call_changes_nothing_for_the_call()
 {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    let machine_side = async {
        let order = next_order(&work.server, &work.machine).await;
        let id = order["order"].as_str().unwrap().to_owned();
        let big = json!({"status": 200, "body": {"reply": "x".repeat(fleet::MAX_BYTES)}});
        // Another machine of the fleet, and an order nobody was given: 403 as for any reply, and the call goes on waiting.
        let other = reply_to(&work.server, &work.other, &id, "ok", big.clone())
            .await
            .0;
        let unknown = reply_to(&work.server, &work.machine, "no-such-order", "ok", big)
            .await
            .0;
        assert_eq!((other, unknown), (403, 403));
        assert_eq!(held(&work.server).2, 1, "the call still waits");
        reply_to(
            &work.server,
            &work.machine,
            &id,
            "ok",
            ok_reply("the machine's own"),
        )
        .await
        .0
    };
    let ((status, told), replied) = tokio::join!(chat(&work), machine_side);
    assert_eq!(replied, 200);
    assert_eq!(
        (status, told),
        (StatusCode::OK, json!({"reply": "the machine's own"}))
    );
    assert_eq!(held(&work.server), (0, 0, 0));
}

/// What the book holds of calls and of the tags of their tokens (every tag is the session of a call).
fn tags(server: &Shared) -> usize {
    server.read(|book| book.fleet.tokens.len()).unwrap()
}

#[tokio::test]
async fn a_caller_that_gives_up_leaves_nothing_of_the_call_not_its_slot_nor_its_order_nor_the_tag_of_its_token()
 {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    let short = std::time::Duration::from_millis(300);
    // Dropped while the order still waits in the queue (the axum future is dropped when the caller goes away).
    let cut = tokio::time::timeout(short, chat(&work)).await;
    assert!(cut.is_err(), "the caller was cut off");
    assert_eq!((held(&work.server), tags(&work.server)), ((0, 0, 0), 0));
    // Dropped after the machine took the order: the session of that order is dead for the model and for the package.
    let taken = async { next_order(&work.server, &work.machine).await };
    let (cut, order) = tokio::join!(tokio::time::timeout(short, chat(&work)), taken);
    assert!(cut.is_err(), "the caller was cut off");
    assert_eq!((held(&work.server), tags(&work.server)), ((0, 0, 0), 0));
    let session = order["session"].as_str().unwrap();
    assert!(
        work.server
            .read(|book| !book.fleet.tokens.contains_key(session))
            .unwrap()
    );
    // And a late reply of the machine is refused, as for a call that timed out.
    let late = reply_to(
        &work.server,
        &work.machine,
        order["order"].as_str().unwrap(),
        "ok",
        ok_reply("late"),
    )
    .await;
    assert_eq!(late.0, 403);
    // The task of the caller is aborted, too (not only a timeout around it): the same.
    let app = work.app.clone();
    let path = format!("/{}/providers/chat", work.id);
    let task =
        tokio::spawn(
            async move { send(&app, access(true, false), &path, Some(chat_body())).await },
        );
    next_order(&work.server, &work.machine).await;
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    assert_eq!((held(&work.server), tags(&work.server)), ((0, 0, 0), 0));
}

#[test]
fn the_lane_is_read_in_the_form_fleet_lane_answers_and_in_no_other() {
    // The forms of the contract of `fleet_lane` (shared/providers): the kind and the protocol are taken as they are told.
    for kind in ["api", "glm", "custom_api", "local_model"] {
        for protocol in ["openai", "anthropic"] {
            let told = json!({"lane": {"kind": kind, "protocol": protocol, "model": "m-1"}});
            assert_eq!(
                lane_of_answer(&told),
                Ok(Some(in_lane(fleet::Lane {
                    kind: kind.into(),
                    protocol: protocol.into(),
                    model: Some("m-1".into()),
                }))),
                "{told}"
            );
        }
    }
    assert_eq!(lane_of_answer(&json!({"lane": null})), Ok(None));
    assert_eq!(
        lane_of_answer(&json!({"refused": {"code": "limit"}})),
        Err(fleet::NoLane::Limit)
    );
    // A letter the machine cannot run: the work slice's words are its `error`, and without them it is no answer.
    let told = json!({"refused": {"code": "attachments_unsupported", "error": "no files there"}});
    assert_eq!(
        lane_of_answer(&told),
        Err(fleet::NoLane::Attachments("no files there".into()))
    );
    for odd in [
        json!(null),
        json!({}),
        json!({"refused": {"code": "attachments_unsupported"}}),
        json!({"refused": {"code": "attachments_unsupported", "message": "no files"}}),
        json!({"refused": {"code": "attachments_unsupported", "error": ""}}),
        json!({"kind": "api", "protocol": "openai", "model": "m-1"}),
        json!({"refused": {"code": "other"}}),
        json!({"lane": "api"}),
        json!({"lane": {"kind": "api", "model": "m-1"}}),
        json!({"lane": {"protocol": "openai", "model": "m-1"}}),
        json!({"lane": {"kind": "", "protocol": "openai", "model": "m-1"}}),
        json!({"lane": {"kind": "api", "protocol": "openai", "model": 7}}),
    ] {
        assert_eq!(lane_of_answer(&odd), Err(fleet::NoLane::Runtime), "{odd}");
    }
}

/// A turn has no term. It ends by the reply, by a pause, or by the machine no longer naming the order it was given.
#[tokio::test]
async fn a_turn_has_no_term_and_ends_when_the_machine_no_longer_holds_it_or_on_a_pause() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    let w = &work;
    w.server
        .set_call_wait(std::time::Duration::from_millis(100));
    w.server.set_turn_wait(std::time::Duration::ZERO);
    let holding = |orders: &[(&str, &str)]| Command::Poll {
        phones: None,
        holds: Some(
            orders
                .iter()
                .map(|(order, agent)| protocol::Held {
                    order: (*order).into(),
                    agent: (*agent).into(),
                })
                .collect(),
        ),
    };
    let machine_side = async {
        let order = next_order(&w.server, &w.machine).await;
        let id = order["order"].as_str().unwrap();
        // Named, or nothing said of the turns (a machine not updated yet): the call goes on.
        for command in [holding(&[(id, "a1")]), poll(None)] {
            let (_, told) = ask(&w.server, &w.machine, command).await;
            assert_eq!(told, json!({"orders": []}));
        }
        // The machine has the order: the start's term is past and nothing ends the turn.
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert_eq!(held(&w.server), (0, 1, 1));
        ask(&w.server, &w.machine, holding(&[])).await;
    };
    let ((status, told), ()) = tokio::join!(chat(w), machine_side);
    assert_eq!(
        (status, told["code"].as_str()),
        (StatusCode::CONFLICT, Some("outcome_unknown")),
        "{told}"
    );
    assert_eq!(held(&w.server), (0, 0, 0));

    // What the machine names is what it still runs, a turn this server does not know included (it was started again).
    let id = w.id.clone();
    for (orders, a1) in [(&[("old", "a1")][..], true), (&[][..], false)] {
        ask(&w.server, &w.machine, holding(orders)).await;
        assert_eq!(w.server.holds_turn(&id, "a1").unwrap(), Some(a1));
    }
    // An order the server does not know (it was started again) is not stopped for that; an agent out of the crew is.
    let (_, told) = ask(&w.server, &w.machine, holding(&[("old", "a1")])).await;
    assert_eq!(told, json!({"orders": []}));
    let (_, told) = ask(
        &w.server,
        &w.machine,
        holding(&[("old", "a1"), ("gone", "nobody")]),
    )
    .await;
    assert_eq!(told["stop"], json!(["gone"]));

    // A held poll is woken by a pause, which stops what the machine holds and ends the call.
    w.server.set_poll_hold(std::time::Duration::from_secs(30));
    let machine_side = async {
        let order = next_order(&w.server, &w.machine).await;
        let id = order["order"].as_str().unwrap().to_owned();
        let asked = ask(&w.server, &w.machine, holding(&[(&id, "a1")]));
        let pausing = async {
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            app_core::pause::set(true);
        };
        let began = std::time::Instant::now();
        let ((_, told), ()) = tokio::join!(asked, pausing);
        assert_eq!(told["stop"], json!([id]));
        assert!(began.elapsed() < std::time::Duration::from_secs(10));
    };
    let ((status, told), ()) = tokio::join!(chat(w), machine_side);
    app_core::pause::set(false);
    assert_eq!(
        (status, told["error"].as_str()),
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Some(app_core::pause::REFUSED_CODE)
        ),
        "{told}"
    );
    assert_eq!(held(&w.server), (0, 0, 0));
}

/// F54: an order no machine has taken is a start still, and a start has a term.
#[tokio::test]
async fn a_turn_no_machine_has_taken_ends_as_offline_after_the_calls_term() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    work.server
        .set_call_wait(std::time::Duration::from_millis(300));
    work.server.set_turn_wait(std::time::Duration::ZERO);
    let (status, told) = tokio::time::timeout(std::time::Duration::from_secs(5), chat(&work))
        .await
        .expect("the turn waits for a machine for ever");
    assert_eq!(
        (status, told["error"].as_str()),
        (StatusCode::SERVICE_UNAVAILABLE, Some("machine-offline")),
        "{told}"
    );
    assert_eq!(held(&work.server), (0, 0, 0));
}

#[tokio::test]
async fn a_turn_on_a_machines_own_subscription_is_held_at_its_threshold_by_what_the_machine_tells()
{
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let w = work(lane_of(Ok(Some(lane())))).await;
    // The work slice's rule is its own: here the first window's percent is the figure.
    let judge = caps::Judge(Arc::new(|_, figures, _| {
        Some(
            json!({"percent": figures["windows"][0]["percent"], "figures": true,
            "error": "held", "code": "subscription_cap"}),
        )
    }));
    let crew = |cap: Option<u64>| {
        let mut subscription = json!({"id":"sub","profileId":"main","provider":"Codex",
            "ownerId":"alice","machineId":w.id,"enabled":true});
        if let Some(cap) = cap {
            subscription["cap"] = json!(cap);
        }
        let snapshot = app_platform::documents::CrewSnapshot {
            members: vec![
                json!({"id":"a1","name":"Mira","role":"Scout","kind":"agent",
                "subscriptionId":"sub","machineId":w.id}),
            ],
            subscriptions: vec![subscription],
            locale: None,
        };
        CrewSource(Arc::new(move || Some(snapshot.clone())))
    };
    let chat = |cap| {
        // The machine's reply is taken only for the crew the server holds.
        w.server.set_crew(crew(cap));
        let body = json!({"expectedProfile":"main","agentId":"a1","message":"hello"});
        let call = FleetCall {
            lane: Some(lane_of(Ok(Some(lane())))),
            files: None,
            user: access(true, false).user,
            judge: Some(judge.clone()),
            officer: None,
        };
        let (server, id) = (w.server.clone(), w.id.clone());
        proxy(server, id, "chat".into(), Some(body), Some(crew(cap)), call)
    };
    let rates = || json!({"status": 200, "body": {"windows": [{"percent": 20}]}});

    // The machine tells 20 percent: a cap of 4 holds the turn, and no order of it goes.
    let (held, ()) = tokio::join!(chat(Some(4)), answers(&w, rates()));
    let (status, told) = held.unwrap();
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(told.0, json!({"error": "held", "code": "subscription_cap"}));
    // A cap of 70 lets it through, and with none the machine is not asked at all.
    let (went, ()) = tokio::join!(chat(Some(70)), async {
        answers(&w, rates()).await;
        answers(&w, ok_reply("done")).await;
    });
    assert_eq!(went.unwrap().0, StatusCode::OK);
    let (went, ()) = tokio::join!(chat(None), answers(&w, ok_reply("done")));
    assert_eq!(went.unwrap().0, StatusCode::OK);

    let asked = json!({"machine": w.id, "subscriptions": [
        {"profileId": "main", "provider": "Codex"}, {"profileId": "p02", "provider": "Codex"}]});
    let who = access(true, false).user.unwrap();
    let refused = json!({"status": 403, "body": {"error": "denied"}});
    let (answer, ()) = tokio::join!(caps::usage(&w.server, &asked, (&judge, &who)), async {
        answers(&w, rates()).await;
        answers(&w, refused).await;
    });
    let main = json!({"confirmed": true, "figures": true, "percent": 20});
    // A profile the machine does not answer for is left out: unknown.
    assert_eq!(answer.unwrap(), json!({"usage": {"main": main}}));
}

/// F45: a machine of an earlier version knows no sign-in of the server's and refuses it as any unknown order.
#[tokio::test]
async fn a_machine_of_an_earlier_version_is_told_as_needing_the_update() {
    let w = work(lane_of(Ok(Some(lane())))).await;
    let asked = |path: &str, body: Value| {
        let url = format!("/{}/providers/{path}", w.id);
        let app = w.app.clone();
        tokio::spawn(
            async move { send(&app, person_access("alice", false), &url, Some(body)).await },
        )
    };
    let attempt = json!({"expectedProfile":"prof-1","attempt":"a".repeat(32)});
    let call = asked("login", attempt);
    answers(&w, json!({"status":403,"body":{"error":"denied"}})).await;
    let (status, told) = call.await.unwrap();
    assert_eq!(
        (status, told["code"].as_str()),
        (StatusCode::CONFLICT, Some("machine-update")),
        "{told}"
    );
    assert_eq!(held(&w.server), (0, 0, 0));
}

// F96: a turn refused by a machine of an earlier version is a 409, which the queue of letters waits on.
#[tokio::test]
async fn a_turn_a_machine_of_an_earlier_version_refuses_needs_the_update() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let w = work(lane_of(Ok(Some(lane())))).await;
    let turn = chat(&w);
    let told = answers(&w, json!({"status":400,"body":{"error":"bad-order"}}));
    let ((status, body), _) = tokio::join!(turn, told);
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::CONFLICT, Some("machine-update")),
        "{body}"
    );
}

// F96: a machine of this version refuses in earnest: the turn fails with its word and does not wait.
#[tokio::test]
async fn a_turn_a_machine_of_this_version_refuses_fails_with_its_word() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let w = work(lane_of(Ok(Some(lane())))).await;
    let mut says = hello();
    if let Command::Hello { version, .. } = &mut says {
        *version = Some(env!("CARGO_PKG_VERSION").into());
    }
    assert_eq!(ask(&w.server, &w.machine, says).await.0, 200);
    let turn = chat(&w);
    let told = answers(&w, json!({"status":403,"body":{"error":"denied"}}));
    let ((status, body), _) = tokio::join!(turn, told);
    assert_eq!(
        (status, body["error"].as_str()),
        (StatusCode::FORBIDDEN, Some("denied")),
        "{body}"
    );
}

#[tokio::test]
async fn a_turn_of_the_first_officer_reaches_the_computer_at_its_level() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let w = work(lane_of(Ok(Some(lane())))).await;
    let call = FleetCall {
        lane: Some(lane_of(Ok(Some(lane())))),
        files: None,
        user: access(true, false).user,
        judge: None,
        officer: Some("a1".into()),
    };
    let body = json!({"expectedProfile":"main","agentId":"a1","message":"hello"});
    let crew = crew_source(&[("a1", Some(w.id.as_str()))]);
    let (server, id) = (w.server.clone(), w.id.clone());
    let sent = proxy(server, id, "chat".into(), Some(body), Some(crew), call);
    let (answer, level) = tokio::join!(sent, async {
        let order = next_order(&w.server, &w.machine).await;
        let id = order["order"].as_str().unwrap().to_owned();
        reply_to(&w.server, &w.machine, &id, "ok", ok_reply("done")).await;
        order["request"]["effort"].clone()
    });
    assert_eq!(answer.unwrap().0, StatusCode::OK);
    assert_eq!(level, "xhigh");
}

/// The crew's letter goes in the crew's line, also to a computer that has not said its version yet: after a
/// broken connection it does not for a round, and the letter would be typed into the person's line.
#[tokio::test]
async fn the_crews_line_is_named_to_a_computer_that_has_not_said_its_version() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let w = work(lane_of(Ok(Some(lane())))).await;
    let call = FleetCall {
        lane: Some(lane_of(Ok(Some(lane())))),
        files: None,
        user: access(true, false).user,
        judge: None,
        officer: None,
    };
    let body = json!({"expectedProfile":"main","agentId":"a1","message":"hello","line":"crew"});
    let crew = crew_source(&[("a1", Some(w.id.as_str()))]);
    let (server, id) = (w.server.clone(), w.id.clone());
    let sent = proxy(server, id, "chat".into(), Some(body), Some(crew), call);
    let (answer, line) = tokio::join!(sent, async {
        let order = next_order(&w.server, &w.machine).await;
        let id = order["order"].as_str().unwrap().to_owned();
        reply_to(&w.server, &w.machine, &id, "ok", ok_reply("done")).await;
        order["request"]["line"].clone()
    });
    assert_eq!(answer.unwrap().0, StatusCode::OK);
    assert_eq!(line, "crew");
}

/// F98: a computer that has just gone still counts as online; it is asked for an answer before anything is taken.
#[tokio::test]
async fn a_move_to_a_computer_that_does_not_answer_is_refused_as_offline_before_anything_is_taken()
{
    let w = work(lane_of(Ok(Some(lane())))).await;
    w.server
        .set_call_wait(std::time::Duration::from_millis(300));
    let wanted = json!({"from":w.other.identity.id,"to":w.id,"profileId":"p1"});
    let refused = sign_in::copy(
        axum::extract::State(Some(w.server.clone())),
        Extension(person_access("alice", false)),
        None,
        axum::Json(serde_json::from_value(wanted).unwrap()),
    )
    .await;
    assert_eq!(refused.err(), Some(Error::MACHINE_OFFLINE));
    assert_eq!(held(&w.server), (0, 0, 0));
}

/// F98: the order the ship makes for a sign-in is one the computer it is on takes.
#[tokio::test]
async fn a_sign_in_is_taken_from_the_computer_it_is_on() {
    let w = work(lane_of(Ok(Some(lane())))).await;
    let (port, calls) = providers();
    w.machine.set_port(port);
    let wanted = json!({"from":w.id,"to":w.other.identity.id,"profileId":"p1","agent":"a1"});
    let copied = sign_in::copy(
        axum::extract::State(Some(w.server.clone())),
        Extension(person_access("alice", false)),
        None,
        axum::Json(serde_json::from_value(wanted).unwrap()),
    );
    let ok = json!({"status": 200, "body": {}});
    let (copied, ()) = tokio::join!(copied, async {
        let asked = next_order(&w.server, &w.other).await;
        let id = asked["order"].as_str().unwrap();
        reply_to(&w.server, &w.other, id, "ok", ok.clone()).await;
        let take = next_order(&w.server, &w.machine).await;
        let ship = &w.server.identity.id;
        let body = take["body"].clone();
        let taken = w.machine.fleet_provider(ship, "profiles", body).await;
        let data = json!({"status": 200, "body": taken.unwrap()});
        let id = take["order"].as_str().unwrap();
        reply_to(&w.server, &w.machine, id, "ok", data).await;
        let put = next_order(&w.server, &w.other).await;
        let id = put["order"].as_str().unwrap();
        reply_to(&w.server, &w.other, id, "ok", ok).await;
    });
    assert_eq!(copied.unwrap().1.0, json!({"profileId": "p1"}));
    let taken = json!({"action":"take","id":"p1","agent":"a1"});
    assert_eq!(calls.lock().unwrap().bodies, [taken]);
}

/// F98: the copy a busy computer keeps is taken off by the ship later, and never once the crew works on it again.
#[tokio::test]
async fn a_copy_a_busy_computer_keeps_is_taken_off_later_by_the_ship() {
    let w = work(lane_of(Ok(Some(lane())))).await;
    w.server.set_crew(crew_source(&[]));
    let kept = || w.server.read(|book| book.leftovers.len()).unwrap();
    let release = || {
        let wanted = json!({"machine": w.id, "profileId": "prof-1"});
        sign_in::release(
            axum::extract::State(Some(w.server.clone())),
            Extension(access(true, false)),
            None,
            axum::Json(serde_json::from_value(wanted).unwrap()),
        )
    };
    let busy = json!({"status": 409, "body": {"code": "busy"}});
    let (answer, ()) = tokio::join!(release(), answers(&w, busy.clone()));
    assert_eq!(answer.unwrap().0, StatusCode::OK);
    assert_eq!(kept(), 1);
    let done = json!({"status": 200, "body": {}});
    // The subscription lives on the ship's own computer, so the copy is asked what it spent first.
    tokio::join!(sign_in::release_kept(&w.server), async {
        answers(&w, json!({"status": 200, "body": {"spent": {}}})).await;
        answers(&w, done).await;
    });
    assert_eq!(kept(), 0);
    let (answer, ()) = tokio::join!(release(), answers(&w, busy));
    assert_eq!(answer.unwrap().0, StatusCode::OK);
    // A subscription of the crew is there again: nothing is asked of the computer.
    let back = app_platform::documents::CrewSnapshot {
        members: Vec::new(),
        subscriptions: vec![json!({"id":"sub","profileId":"prof-1","machineId":w.id})],
        locale: None,
    };
    w.server
        .set_crew(CrewSource(Arc::new(move || Some(back.clone()))));
    sign_in::release_kept(&w.server).await;
    assert_eq!(kept(), 0);
    assert_eq!(held(&w.server), (0, 0, 0));
}

/// F97: before the left copy goes, what it spent is added where the subscription lives; a computer of an earlier
/// version gives none, and its copy goes all the same.
#[tokio::test]
async fn what_a_left_copy_spent_goes_along_before_it_is_taken_off() {
    let w = work(lane_of(Ok(Some(lane())))).await;
    let other = w.other.identity.id.clone();
    let crew = app_platform::documents::CrewSnapshot {
        members: Vec::new(),
        subscriptions: vec![json!({"id":"sub","profileId":"p1","machineId":other})],
        locale: None,
    };
    w.server
        .set_crew(CrewSource(Arc::new(move || Some(crew.clone()))));
    let left = (w.id.clone(), "p1".to_owned());
    let kept = || w.server.read(|book| book.leftovers.len()).unwrap();
    w.server
        .update(|book| {
            book.leftovers = vec![left.clone()];
            Ok(())
        })
        .unwrap();
    let answered = async |machine: &Shared, action: &str, status: u16, body: Value| {
        let order = next_order(&w.server, machine).await;
        let asked = format!("\"action\":\"{action}\"");
        assert!(order.to_string().contains(&asked), "{order}");
        let id = order["order"].as_str().unwrap();
        let data = json!({"status": status, "body": body});
        reply_to(&w.server, machine, id, "ok", data).await;
    };
    let spent = json!({"spent": {"a1": {"hours": {}, "old": {"input": 5}}}});
    // The new place does not take it: the copy and its sums stay.
    tokio::join!(sign_in::release_kept(&w.server), async {
        answered(&w.machine, "spent", 200, spent.clone()).await;
        answered(&w.other, "add-spent", 409, json!({})).await;
    });
    assert_eq!(kept(), 1);
    tokio::join!(sign_in::release_kept(&w.server), async {
        answered(&w.machine, "spent", 200, spent.clone()).await;
        answered(&w.other, "add-spent", 200, json!({})).await;
        answered(&w.machine, "drop", 200, json!({})).await;
    });
    assert_eq!(kept(), 0);
    w.server
        .update(|book| {
            book.leftovers = vec![left.clone()];
            Ok(())
        })
        .unwrap();
    tokio::join!(sign_in::release_kept(&w.server), async {
        answered(&w.machine, "spent", 400, json!({"error": "invalid"})).await;
        answered(&w.machine, "drop", 200, json!({})).await;
    });
    assert_eq!(kept(), 0);
    // A refusal of this version's own is no earlier version: the copy stays with its sums.
    let mut says = hello();
    if let Command::Hello { version, .. } = &mut says {
        *version = Some(env!("CARGO_PKG_VERSION").into());
    }
    assert_eq!(ask(&w.server, &w.machine, says).await.0, 200);
    w.server
        .update(|book| {
            book.leftovers = vec![left.clone()];
            Ok(())
        })
        .unwrap();
    tokio::join!(sign_in::release_kept(&w.server), async {
        answered(&w.machine, "spent", 400, json!({"error": "invalid"})).await;
    });
    assert_eq!(kept(), 1);
}

/// F98: the new computer disconnected before the old one gave its copy up: the sign-in still leaves the old one.
#[tokio::test]
async fn a_left_copy_is_taken_off_when_the_new_computer_was_disconnected() {
    let w = work(lane_of(Ok(Some(lane())))).await;
    let other = w.other.identity.id.clone();
    let crew = app_platform::documents::CrewSnapshot {
        members: Vec::new(),
        subscriptions: vec![json!({"id":"sub","profileId":"p1","machineId":other})],
        locale: None,
    };
    w.server
        .set_crew(CrewSource(Arc::new(move || Some(crew.clone()))));
    w.server
        .update(|book| {
            book.leftovers = vec![(w.id.clone(), "p1".to_owned())];
            book.fleet.revoke(&other)
        })
        .unwrap();
    tokio::join!(sign_in::release_kept(&w.server), async {
        let spent = json!({"spent": {"a1": {"hours": {}, "old": {"input": 5}}}});
        answers(&w, json!({"status": 200, "body": spent})).await;
        answers(&w, json!({"status": 200, "body": {}})).await;
    });
    assert_eq!(w.server.read(|book| book.leftovers.len()).unwrap(), 0);
}

/// The old computer itself was put out: its copy is not waited for any more.
#[tokio::test]
async fn a_left_copy_of_a_computer_put_out_is_forgotten() {
    let w = work(lane_of(Ok(Some(lane())))).await;
    let crew = app_platform::documents::CrewSnapshot {
        members: Vec::new(),
        subscriptions: Vec::new(),
        locale: None,
    };
    w.server
        .set_crew(CrewSource(Arc::new(move || Some(crew.clone()))));
    w.server
        .update(|book| {
            book.leftovers = vec![(w.id.clone(), "p1".to_owned())];
            book.fleet.revoke(&w.id)
        })
        .unwrap();
    sign_in::release_kept(&w.server).await;
    assert_eq!(w.server.read(|book| book.leftovers.len()).unwrap(), 0);
}

/// F97: a subscription's `main` goes under another name on the computer it was carried to: the sums go where the
/// screen said, and the note goes with the copy.
#[tokio::test]
async fn what_a_left_copy_spent_goes_where_the_screen_said() {
    let w = work(lane_of(Ok(Some(lane())))).await;
    let other = w.other.identity.id.clone();
    let crew = app_platform::documents::CrewSnapshot {
        members: Vec::new(),
        subscriptions: vec![json!({"id":"sub","profileId":"main","machineId":other})],
        locale: None,
    };
    w.server
        .set_crew(CrewSource(Arc::new(move || Some(crew.clone()))));
    let wanted = json!({"machine": w.id, "profileId": "pa0",
        "into": {"machine": other, "profileId": "main"}});
    let release = sign_in::release(
        axum::extract::State(Some(w.server.clone())),
        Extension(access(true, false)),
        None,
        axum::Json(serde_json::from_value(wanted).unwrap()),
    );
    let (answer, ()) = tokio::join!(release, async {
        let spent = json!({"spent": {"a1": {"hours": {}, "old": {"input": 5}}}});
        answers(&w, json!({"status": 200, "body": spent})).await;
        let order = next_order(&w.server, &w.other).await;
        let asked = order.to_string();
        assert!(asked.contains("\"action\":\"add-spent\""), "{asked}");
        assert!(asked.contains("\"id\":\"main\""), "{asked}");
        let id = order["order"].as_str().unwrap();
        let done = json!({"status": 200, "body": {}});
        reply_to(&w.server, &w.other, id, "ok", done.clone()).await;
        answers(&w, done).await;
    });
    assert_eq!(answer.unwrap().0, StatusCode::OK);
    let kept = w
        .server
        .read(|book| (book.leftovers.len(), book.heirs.len()));
    assert_eq!(kept.unwrap(), (0, 0));
}

/// F97: the subscription moved on while the first computer did not answer: its sums follow to the last place.
#[tokio::test]
async fn a_second_move_takes_along_where_an_earlier_copy_counts() {
    let w = work(lane_of(Ok(Some(lane())))).await;
    w.server
        .set_call_wait(std::time::Duration::from_millis(100));
    let other = w.other.identity.id.clone();
    let moves = [
        (w.id.as_str(), "pa0", other.as_str()),
        (other.as_str(), "main", "local"),
    ];
    for (machine, profile, to) in moves {
        let crew = app_platform::documents::CrewSnapshot {
            members: Vec::new(),
            subscriptions: vec![json!({"id":"sub","profileId":"main","machineId":to})],
            locale: None,
        };
        w.server
            .set_crew(CrewSource(Arc::new(move || Some(crew.clone()))));
        let wanted = json!({"machine": machine, "profileId": profile,
            "into": {"machine": to, "profileId": "main"}});
        let answer = sign_in::release(
            axum::extract::State(Some(w.server.clone())),
            Extension(access(true, false)),
            None,
            axum::Json(serde_json::from_value(wanted).unwrap()),
        )
        .await;
        assert_eq!(answer.unwrap().0, StatusCode::OK);
    }
    let first = format!("{}/pa0", w.id);
    let heir = w.server.read(|book| book.heirs.get(&first).cloned());
    assert_eq!(heir.unwrap(), Some(("local".into(), "main".into())));
}

/// F98: a sign-in put back while the sums of the left copy travel is not taken off by the round under way.
#[tokio::test]
async fn a_round_does_not_take_off_what_was_put_back_while_its_sums_travelled() {
    let w = work(lane_of(Ok(Some(lane())))).await;
    let other = w.other.identity.id.clone();
    let crew = app_platform::documents::CrewSnapshot {
        members: Vec::new(),
        subscriptions: vec![json!({"id":"sub","profileId":"p1","machineId":other})],
        locale: None,
    };
    w.server
        .set_crew(CrewSource(Arc::new(move || Some(crew.clone()))));
    w.server
        .update(|book| {
            book.leftovers = vec![(w.id.clone(), "p1".to_owned())];
            Ok(())
        })
        .unwrap();
    let computers = async {
        let spent = json!({"spent": {"a1": {"hours": {}, "old": {"input": 5}}}});
        answers(&w, json!({"status": 200, "body": spent})).await;
        let order = next_order(&w.server, &w.other).await;
        // As `copy` does before it puts a sign-in there.
        w.server
            .update(|book| {
                book.leftovers.clear();
                Ok(())
            })
            .unwrap();
        let id = order["order"].as_str().unwrap();
        let done = json!({"status": 200, "body": {}});
        reply_to(&w.server, &w.other, id, "ok", done).await;
    };
    let round = async { tokio::join!(sign_in::release_kept(&w.server), computers) };
    tokio::time::timeout(std::time::Duration::from_secs(3), round)
        .await
        .expect("nothing more is asked of the computer");
    assert_eq!(held(&w.server), (0, 0, 0));
}

/// A subscription is carried only between the computers of its own person: nothing is taken for another's.
#[tokio::test]
async fn a_sign_in_is_not_carried_to_another_persons_computer() {
    let w = work(lane_of(Ok(Some(lane())))).await;
    // The captain's sign-in on the ship, `alice`'s computer.
    let wanted = json!({"from":"local","to":w.id,"profileId":"p1"});
    let carried = sign_in::copy(
        axum::extract::State(Some(w.server.clone())),
        Extension(access(true, false)),
        None,
        axum::Json(serde_json::from_value(wanted).unwrap()),
    );
    // Refused before the computer is asked anything: nothing has to answer it.
    assert_eq!(carried.await.unwrap_err(), Error::DENIED);
    assert_eq!(held(&w.server), (0, 0, 0));
}

/// F98: a sign-in that could not be put leaves what was still to be taken off there, and where its sums go.
#[tokio::test]
async fn a_sign_in_that_was_not_put_keeps_the_copy_that_was_to_be_taken_off() {
    let w = work(lane_of(Ok(Some(lane())))).await;
    let other = w.other.identity.id.clone();
    let left = (other.clone(), "p1".to_owned());
    let heir = ("local".to_owned(), "main".to_owned());
    w.server
        .update(|book| {
            book.leftovers = vec![left.clone()];
            book.heirs.insert(format!("{other}/p1"), heir.clone());
            Ok(())
        })
        .unwrap();
    let wanted = json!({"from": w.id, "to": other, "profileId": "p1"});
    let carried = sign_in::copy(
        axum::extract::State(Some(w.server.clone())),
        Extension(person_access("alice", false)),
        None,
        axum::Json(serde_json::from_value(wanted).unwrap()),
    );
    let answer = async |machine: &Shared, reply: Value| {
        let order = next_order(&w.server, machine).await;
        let id = order["order"].as_str().unwrap();
        reply_to(&w.server, machine, id, "ok", reply).await;
    };
    let (told, ()) = tokio::join!(carried, async {
        answer(&w.other, json!({"status": 200, "body": {}})).await;
        answer(
            &w.machine,
            json!({"status": 200, "body": {"kind": "claude"}}),
        )
        .await;
        let refused = json!({"status": 409, "body": {"code": "key-refused"}});
        answer(&w.other, refused).await;
    });
    assert_eq!(told.unwrap().0, StatusCode::CONFLICT);
    let kept = w.server.read(|book| {
        let goes = book.heirs.get(&format!("{other}/p1")).cloned();
        (book.leftovers.clone(), goes)
    });
    assert_eq!(kept.unwrap(), (vec![left], Some(heir)));
}

/// F98: a sign-in put where a later pair of the same round points is not taken off.
#[tokio::test]
async fn a_round_does_not_take_off_what_was_put_back_while_it_waited() {
    let w = work(lane_of(Ok(Some(lane())))).await;
    w.server.set_crew(crew_source(&[]));
    let pair = |profile: &str| (w.id.clone(), profile.to_owned());
    w.server
        .update(|book| {
            book.leftovers = vec![pair("p1"), pair("p2")];
            Ok(())
        })
        .unwrap();
    let computer = async {
        let order = next_order(&w.server, &w.machine).await;
        // As `copy` does before it puts a sign-in there.
        w.server
            .update(|book| {
                book.leftovers.retain(|kept| *kept != pair("p2"));
                Ok(())
            })
            .unwrap();
        let id = order["order"].as_str().unwrap();
        let done = json!({"status": 200, "body": {}});
        reply_to(&w.server, &w.machine, id, "ok", done).await;
    };
    let round = async { tokio::join!(sign_in::release_kept(&w.server), computer) };
    tokio::time::timeout(std::time::Duration::from_secs(3), round)
        .await
        .expect("nothing is asked about the second pair");
    assert_eq!(w.server.read(|book| book.leftovers.len()).unwrap(), 0);
}

/// F46: the crew configures a hire on a subscription of another computer, whose models only that computer knows.
#[tokio::test]
async fn the_models_of_a_profile_of_another_computer_are_asked_of_it() {
    let w = work(lane_of(Ok(Some(lane())))).await;
    let asked = json!({"machine": w.id, "profileId": "prof-1"});
    let told =
        json!({"models": [{"id": "m-1", "name": "M", "efforts": ["high"], "default": true}]});
    let (answer, ()) = tokio::join!(
        caps::models(&w.server, &asked),
        answers(&w, json!({"status": 200, "body": told.clone()}))
    );
    assert_eq!(answer.unwrap(), told);
    let refused = json!({"status": 403, "body": {"error": "denied"}});
    let (answer, ()) = tokio::join!(caps::models(&w.server, &asked), answers(&w, refused));
    assert_eq!(answer.unwrap(), json!({"models": []}));
}

/// The ship may stop while a blocking thread waits for a computer that is off: the wait ends, nothing panics.
#[test]
fn a_wait_for_a_computer_ends_quietly_when_the_server_stops() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let (waiting, started) = std::sync::mpsc::channel();
    let (ended, outcome) = std::sync::mpsc::channel();
    runtime.spawn_blocking(move || {
        let wait = std::panic::catch_unwind(|| {
            waited::<()>(async move {
                let _ = waiting.send(());
                tokio::time::sleep(std::time::Duration::from_millis(300)).await;
                Ok(())
            })
        });
        let _ = ended.send(wait.map(|answer| answer.is_err()).map_err(|_| "panicked"));
    });
    started.recv().unwrap();
    runtime.shutdown_background();
    let outcome = outcome.recv_timeout(std::time::Duration::from_secs(10));
    assert_eq!(outcome, Ok(Ok(true)));
}

/// The captain types into an agent's terminal on a joined computer: the ship's pause and the project's
/// threshold go with the keys, since that computer knows neither.
#[tokio::test]
async fn keystrokes_for_a_joined_computer_go_with_the_ships_pause_and_threshold() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let w = work(lane_of(Ok(Some(lane())))).await;
    let judge = caps::Judge(Arc::new(|_, figures, _| {
        Some(
            json!({"percent": figures["windows"][0]["percent"], "figures": true,
            "error": "held", "code": "subscription_cap"}),
        )
    }));
    let snapshot = app_platform::documents::CrewSnapshot {
        members: vec![
            json!({"id":"a1","name":"Mira","role":"Scout","kind":"agent",
            "subscriptionId":"sub","machineId":w.id}),
        ],
        subscriptions: vec![json!({"id":"sub","profileId":"main","provider":"Codex",
            "ownerId":"alice","machineId":w.id,"enabled":true,"cap":4})],
        locale: None,
    };
    let crew = CrewSource(Arc::new(move || Some(snapshot.clone())));
    w.server.set_crew(crew.clone());
    let typed = |data: &str| {
        let body = json!({"action":"input","expectedProfile":"main","agentId":"a1",
            "connection":"c","seq":1,"data":data,"atThreshold":false});
        let call = FleetCall {
            lane: None,
            files: None,
            user: access(true, false).user,
            judge: Some(judge.clone()),
            officer: None,
        };
        let (server, id) = (w.server.clone(), w.id.clone());
        proxy(
            server,
            id,
            "session".into(),
            Some(body),
            Some(crew.clone()),
            call,
        )
    };
    let taken = || json!({"status": 200, "body": {"accepted": 1, "seq": 1}});
    let next = async || {
        let order = next_order(&w.server, &w.machine).await;
        let id = order["order"].as_str().unwrap().to_owned();
        let (status, told) = reply_to(&w.server, &w.machine, &id, "ok", taken()).await;
        assert_eq!(status, 200, "{told}");
        order
    };

    // A letter is typed without a question to anyone.
    let (sent, order) = tokio::join!(typed("a"), next());
    assert_eq!(sent.unwrap().0, StatusCode::OK);
    assert!(!order.to_string().contains("atThreshold"), "{order}");

    // Enter at the threshold: the machine's figures are asked, and the key goes marked.
    let (sent, order) = tokio::join!(typed("\r"), async {
        let rates = json!({"status": 200, "body": {"windows": [{"percent": 20}]}});
        let asked = next_order(&w.server, &w.machine).await;
        let id = asked["order"].as_str().unwrap().to_owned();
        reply_to(&w.server, &w.machine, &id, "ok", rates).await;
        next().await
    });
    assert_eq!(sent.unwrap().0, StatusCode::OK);
    assert!(
        order.to_string().contains("\"atThreshold\":true"),
        "{order}"
    );

    // A paused ship sends no key.
    app_core::pause::set(true);
    let refused = typed("a").await;
    app_core::pause::set(false);
    assert!(refused.is_err_and(|e| e.0 == StatusCode::LOCKED));
    assert_eq!(held(&w.server), (0, 0, 0));
}

const NOTE_LINE: &str =
    "[[hh-file:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa:12:text/markdown:crew-note.md]]";

/// The server's routes for a crew whose subscription for `a1` is the joined computer's own.
fn own_profile_app(work: &Work) -> Router {
    let mut snapshot = crew_source(&[("a1", Some(work.id.as_str()))])
        .read()
        .unwrap();
    snapshot.subscriptions[0]["machineId"] = json!(work.id);
    let crew = CrewSource(Arc::new(move || Some(snapshot.clone())));
    work.server.set_crew(crew.clone());
    routes(Some(work.server.clone()))
        .layer(Extension(providers().0))
        .layer(Extension(Publication::new(443, Some(ORIGIN.into()))))
        .layer(Extension(crew))
}

#[tokio::test]
async fn a_letter_for_the_computers_own_profile_does_not_name_files_the_computer_cannot_open() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(None))).await;
    let put = fleet::LetterFiles(Arc::new(|_, input| {
        assert_eq!(input["agent"], "a1");
        assert_eq!(input["message"], input["displayMessage"]);
        Ok(json!({"message": "Look\n\nthe file", "displayMessage": "Look"}))
    }));
    let app = own_profile_app(&work).layer(Extension(put));
    let letter = format!("Look\n\n{NOTE_LINE}");
    let body =
        json!({"expectedProfile":"prof-1","agentId":"a1","message":letter,"displayMessage":letter});
    let machine_side = async {
        let order = next_order(&work.server, &work.machine).await;
        let request = order["body"].clone();
        reply_to(
            &work.server,
            &work.machine,
            order["order"].as_str().unwrap(),
            "ok",
            ok_reply("done"),
        )
        .await;
        request
    };
    let path = format!("/{}/providers/chat", work.id);
    let asked = send(&app, access(true, false), &path, Some(body));
    let ((status, told), request) = tokio::join!(asked, machine_side);
    assert_eq!(status, 200, "{told}");
    assert_eq!(request["message"], "Look\n\nthe file");
    assert_eq!(request["displayMessage"], "Look");
    assert_eq!(request["expectedProfile"], "prof-1");

    // A file the agent may not have: the person is told, and nothing goes to the computer.
    let refused = fleet::LetterFiles(Arc::new(|_, _| Ok(json!({"refused": {"error": "no"}}))));
    let app = own_profile_app(&work).layer(Extension(refused));
    let (status, told) = send(
        &app,
        access(true, false),
        &path,
        Some(json!({"expectedProfile":"prof-1","agentId":"a1","message":letter})),
    )
    .await;
    assert_eq!(status, 409, "{told}");
    assert_eq!(
        told,
        json!({"error": "no", "reason": "attachments_unsupported"})
    );
    assert_eq!(held(&work.server), (0, 0, 0));
}

async fn carry(w: &Work, who: Access, from: &str, to: &str) -> Option<Error> {
    let wanted = json!({"from": from, "to": to, "profileId": "p1"});
    sign_in::copy(
        axum::extract::State(Some(w.server.clone())),
        Extension(who),
        None,
        axum::Json(serde_json::from_value(wanted).unwrap()),
    )
    .await
    .err()
}

/// A person's own computer is theirs to sign in on and to carry their sign-in between; another's is not, the
/// captain carries only their own, and everybody reads the figures.
#[tokio::test]
async fn a_person_signs_in_and_moves_on_their_own_computers_only() {
    let w = work(lane_of(Ok(Some(lane())))).await;
    w.server
        .set_call_wait(std::time::Duration::from_millis(300));
    let other = w.other.identity.id.clone();
    let alice = || person_access("alice", false);
    let bob = || person_access("bob", false);
    // Alice passes the check: only the silence of the computer stops the move.
    assert_eq!(
        carry(&w, alice(), &w.id, &other).await,
        Some(Error::MACHINE_OFFLINE)
    );
    assert_eq!(
        carry(&w, alice(), &w.id, "local").await,
        Some(Error::DENIED)
    );
    assert_eq!(carry(&w, bob(), &w.id, &other).await, Some(Error::DENIED));
    assert_eq!(
        carry(&w, access(true, false), &w.id, &other).await,
        Some(Error::DENIED)
    );
    let path = |of: &str| format!("/{}/providers/{of}", w.id);
    let login = Some(json!({"provider": "claude"}));
    let asked = |who: Access, of: &str, body: Option<Value>| {
        let (app, path) = (w.app.clone(), path(of));
        async move { send(&app, who, &path, body).await.0 }
    };
    assert_ne!(
        asked(alice(), "login", login.clone()).await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        asked(bob(), "login", login.clone()).await,
        StatusCode::FORBIDDEN
    );
    // The captain runs any computer and reads it, but puts no sign-in or key on another person's.
    let captain = || access(true, false);
    let add = Some(json!({"action":"add","name":"N","kind":"api","key":"k"}));
    assert_ne!(
        asked(alice(), "profiles", add.clone()).await,
        StatusCode::FORBIDDEN
    );
    for (of, body) in [("profiles", add), ("login", login)] {
        assert_eq!(asked(captain(), of, body).await, StatusCode::FORBIDDEN);
    }
    assert_ne!(
        asked(captain(), "profiles", None).await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(asked(bob(), "profiles", None).await, StatusCode::FORBIDDEN);
    assert_ne!(asked(bob(), "rates", None).await, StatusCode::FORBIDDEN);
    assert_eq!(
        asked(alice(), "chat", Some(chat_body())).await,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn an_opened_terminal_declares_its_agent_on_the_computer_and_puts_it_there() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let w = work(lane_of(Ok(Some(lane())))).await;
    let crew = app_platform::documents::CrewSnapshot {
        members: vec![json!({"id":"a1","kind":"agent","subscriptionId":"sub"})],
        subscriptions: vec![
            json!({"id":"sub","profileId":"prof-1","machineId":w.id,"enabled":true}),
        ],
        locale: None,
    };
    let computer = async {
        let order = next_order(&w.server, &w.machine).await;
        let sent = &order["body"]["declare"];
        assert_eq!(sent["agent"], "a1", "{order}");
        assert_eq!(sent["profile"], "prof-1", "{order}");
        assert!(sent["turn"].is_null(), "no turn is opened: {order}");
        let id = order["order"].as_str().unwrap().to_owned();
        let said = json!({"status": 200, "body": {"declared": {"name": "A"}}});
        reply_to(&w.server, &w.machine, &id, "ok", said).await;
        let order = next_order(&w.server, &w.machine).await;
        let put = json!({"method":"PUT","path":"agents/a1","body":{"name":"A"}});
        assert_eq!(order["body"]["request"], put, "{order}");
        let id = order["order"].as_str().unwrap().to_owned();
        reply_to(
            &w.server,
            &w.machine,
            &id,
            "ok",
            json!({"status": 200, "body": {"status": 200}}),
        )
        .await;
    };
    tokio::join!(declare_at_open(&w.server, &w.id, "a1", &crew), computer);
    assert!(w.server.turns.lock().unwrap().is_empty());
}
