// ---- F69 step 4C: the work of an agent on a machine of the fleet is a call order, and the reply of the machine is the answer ----

/// A server, two computers enrolled by alice, an agent `a1` the crew binds to the first, and an app.
struct Work {
    server: Shared,
    app: Router,
    machine: Shared,
    other: Shared,
    id: String,
    _roots: (Fixture, Fixture, Fixture),
}
async fn work() -> Work {
    let (server_root, server) = fleet_server();
    let enrolling = fleet_app(&server, crew_source(&[]));
    let (first_root, machine, _) = enrolled(&server, &enrolling, "alice").await;
    let (second_root, other, _) = enrolled(&server, &enrolling, "alice").await;
    let id = machine.identity.id.clone();
    let crew = crew_source(&[("a1", Some(id.as_str()))]);
    server.set_crew(crew.clone());
    server.set_call_wait(std::time::Duration::from_secs(5));
    let app = routes(Some(server.clone()))
        .layer(Extension(Publication::new(443, Some(ORIGIN.into()))))
        .layer(Extension(crew));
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
        &format!("/{}/providers/cancel", work.id),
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
            assert_eq!(told.get("author"), signs_as().as_ref(), "{told}");
            return order.clone();
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("no order came");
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
async fn a_reply_that_says_the_call_failed_is_the_answer_with_its_own_status() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work().await;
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
    let work = work().await;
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
    let work = work().await;
    let moved = crew_source(&[("a1", Some(work.other.identity.id.as_str()))]);
    for app in [work.app.clone(), own_profile_app(&work)] {
        let path = format!("/{}/providers/cancel", work.id);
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
    let work = work().await;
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
    let work = work().await;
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
    let work = work().await;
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
    let work = work().await;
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
async fn a_reply_over_the_limit_from_a_machine_that_was_not_given_the_call_changes_nothing_for_the_call()
 {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work().await;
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
        assert_eq!((other, unknown), (413, 413));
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

/// F45: a machine of an earlier version knows no sign-in of the server's and refuses it as any unknown order; a kind
/// of subscription it does not know is `invalid` to it.
#[tokio::test]
async fn a_machine_of_an_earlier_version_is_told_as_needing_the_update() {
    let w = work().await;
    let asked = |path: &str, body: Value| {
        let url = format!("/{}/providers/{path}", w.id);
        let app = w.app.clone();
        tokio::spawn(
            async move { send(&app, person_access("alice", false), &url, Some(body)).await },
        )
    };
    let attempt = json!({"expectedProfile":"prof-1","attempt":"a".repeat(32)});
    let grok = json!({"action":"add","name":"Grok","kind":"grok"});
    for (path, body, status, error) in [
        ("login", attempt, 403, "denied"),
        ("profiles", grok, 400, "invalid"),
    ] {
        let call = asked(path, body);
        answers(&w, json!({"status":status,"body":{"error":error}})).await;
        let (status, told) = call.await.unwrap();
        assert_eq!(
            (status, told["code"].as_str()),
            (StatusCode::CONFLICT, Some("machine-update")),
            "{path}: {told}"
        );
    }
    assert_eq!(held(&w.server), (0, 0, 0));
}

// F96: a turn refused by a machine of an earlier version is a 409, which the queue of letters waits on.
#[tokio::test]
async fn a_turn_a_machine_of_an_earlier_version_refuses_needs_the_update() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let w = work().await;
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
    let w = work().await;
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
async fn the_models_of_a_profile_of_another_computer_are_asked_of_it() {
    let w = work().await;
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

/// The server's routes for a crew whose subscription for `a1` is the joined computer's own.
fn own_profile_app(work: &Work) -> Router {
    let mut snapshot = crew_source(&[("a1", Some(work.id.as_str()))])
        .read()
        .unwrap();
    snapshot.subscriptions[0]["machineId"] = json!(work.id);
    let crew = CrewSource(Arc::new(move || Some(snapshot.clone())));
    work.server.set_crew(crew.clone());
    routes(Some(work.server.clone()))
        .layer(Extension(Publication::new(443, Some(ORIGIN.into()))))
        .layer(Extension(crew))
}

/// A person's own computer is theirs to sign in on; another's is not, and everybody reads the figures.
#[tokio::test]
async fn a_person_signs_in_on_their_own_computers_only() {
    let w = work().await;
    w.server
        .set_call_wait(std::time::Duration::from_millis(300));
    let alice = || person_access("alice", false);
    let bob = || person_access("bob", false);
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
async fn a_computer_that_goes_silent_or_starts_again_ends_the_wait_for_what_it_took() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let silent: fn(&mut directory::Book, &str) =
        |book, id| book.fleet.machines.get_mut(id).unwrap().seen = 0;
    let again: fn(&mut directory::Book, &str) = |book, id| book.fleet.restarted(id);
    for lose in [silent, again] {
        let work = work().await;
        let asked = ask_node(&work.server, &work.id, "task", json!({"bring": {"task": "t"}}));
        let lost = async {
            next_order(&work.server, &work.machine).await;
            work.server.forget(|book| lose(book, &work.id));
        };
        let both = async { tokio::join!(asked, lost).0 };
        let told = tokio::time::timeout(std::time::Duration::from_secs(5), both)
            .await
            .expect("the wait ends");
        assert!(matches!(told, Err(Error::MACHINE_OFFLINE)));
        assert_eq!(held(&work.server), (0, 0, 0));
    }
}

/// On a clock that moves only when nothing else does, a wait woken by what it waits for takes no time; a wait that
/// looks every so often takes what is left to its next look.
#[tokio::test]
async fn a_call_and_its_reply_are_passed_on_the_moment_they_come() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work().await;
    work.server
        .set_poll_hold(std::time::Duration::from_secs(10));
    let machine_side = async {
        let (order, queued) = tokio::join!(next_order(&work.server, &work.machine), async {
            tokio::time::pause();
            tokio::time::Instant::now()
        });
        let waited = queued.elapsed();
        tokio::time::sleep(std::time::Duration::from_millis(1_013)).await;
        let id = order["order"].as_str().unwrap();
        let replied = tokio::time::Instant::now();
        reply_to(&work.server, &work.machine, id, "ok", ok_reply("done")).await;
        (waited, replied)
    };
    let call_side = async {
        tokio::time::sleep(std::time::Duration::from_millis(537)).await;
        chat(&work).await
    };
    let ((waited, replied), (status, told)) = tokio::join!(machine_side, call_side);
    assert_eq!(status, StatusCode::OK, "{told}");
    // The poll was held when the call was queued 537 ms later: not a look later.
    // A millisecond is the grain of the clock.
    assert!(
        waited <= std::time::Duration::from_millis(538),
        "{waited:?}"
    );
    assert!(
        replied.elapsed() <= std::time::Duration::from_millis(1),
        "{:?}",
        replied.elapsed()
    );
}
