// ---- F69 step 4C.2: a machine asks the model through the server's gateway, with the token of its call; the profile is the server's ----

type Asked = Arc<Mutex<Vec<(String, Value)>>>;
/// A gateway that says what the work slice would answer, and keeps what it was asked (and for whom).
fn relay_saying(
    answer: std::result::Result<Value, fleet::NoRuntime>,
) -> (fleet::ModelRelay, Asked) {
    let asked = Asked::default();
    let kept = asked.clone();
    let relay = fleet::ModelRelay(Arc::new(move |who, input| {
        kept.lock().unwrap().push((who.id.clone(), input));
        answer.clone()
    }));
    (relay, asked)
}
fn model_ok() -> Value {
    json!({"status": 200, "contentType": "application/json", "body": "{\"choices\":[{\"text\":\"hi\"}]}"})
}
async fn model(
    work: &Work,
    from: &Shared,
    order: &Value,
    token: &str,
    request: Value,
) -> (u16, Value) {
    let command = model_part_to(
        order["session"].as_str().unwrap(),
        token,
        &nonce().unwrap(),
        0,
        request.to_string().as_bytes(),
        true,
    );
    ask(&work.server, from, command).await
}
/// Runs `during` on the machine side of a call that is open, then lets the call end with an ordinary reply; what `during` gave comes back.
async fn while_open<T, F, Fut>(work: &Work, during: F) -> T
where
    F: FnOnce(Value) -> Fut,
    Fut: std::future::Future<Output = T>,
{
    let machine_side = async {
        let order = next_order(&work.server, &work.machine).await;
        let got = during(order.clone()).await;
        reply_to(
            &work.server,
            &work.machine,
            order["order"].as_str().unwrap(),
            "ok",
            ok_reply("done"),
        )
        .await;
        got
    };
    let (_, got) = tokio::join!(chat(work), machine_side);
    got
}

#[tokio::test]
async fn the_model_is_asked_for_the_agent_of_the_call_on_the_profile_of_the_servers_crew_and_the_answer_goes_whole_to_the_machine()
 {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    let w = &work;
    let (relay, asked) = relay_saying(Ok(model_ok()));
    work.server.set_relay(relay);
    // The request may say anything, a profile of its own included: it is the machine's, passed as it is, and decides nothing.
    let request = json!({"messages": [{"role": "user", "content": "Hi"}], "profile": "prof-evil", "agent": "someone-else"});
    let (status, told) = while_open(&work, |order| {
        let token = order["token"].as_str().unwrap().to_owned();
        let request = request.clone();
        async move { model(w, &w.machine, &order, &token, request).await }
    })
    .await;
    assert_eq!(status, 200, "{told}");
    assert_eq!(told, told_whole(&model_ok()));
    let seen = asked.lock().unwrap().clone();
    assert_eq!(seen.len(), 1);
    // For the owner of the machine; the input is exactly the agent and the request, as the contract of `relay_model` has it: the profile is the work slice's
    // own reckoning of the agent.
    assert_eq!(seen[0].0, "alice");
    assert_eq!(seen[0].1, json!({"agent": "a1", "request": request}));
}

#[tokio::test]
async fn what_the_gateway_answers_is_the_answer_whatever_its_status_and_what_is_not_an_answer_or_too_large_is_502()
 {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    let w = &work;
    let table: Vec<(Value, u16, Option<&str>)> = vec![
        (
            json!({"status": 400, "contentType": "application/json", "body": "{\"error\":\"refused by the point\"}"}),
            200,
            None,
        ),
        (
            json!({"status": 200, "contentType": "text/event-stream", "body": "data: x\n\n"}),
            200,
            None,
        ),
        (
            json!({"status": "200", "contentType": "application/json", "body": {}}),
            502,
            Some("bad-reply"),
        ),
        (json!({"status": 200, "body": {}}), 502, Some("bad-reply")),
        (
            json!({"contentType": "application/json", "body": {}}),
            502,
            Some("bad-reply"),
        ),
        (json!("text"), 502, Some("bad-reply")),
        (Value::Null, 502, Some("bad-reply")),
        // The body is text, as the contract says; one past `MODEL_MOST` is too large for a machine.
        (
            json!({"status": 200, "contentType": "application/json", "body": {}}),
            502,
            Some("bad-reply"),
        ),
        (
            json!({"status": 200, "contentType": "application/json", "body": "x".repeat(fleet::MODEL_MOST + 1)}),
            413,
            Some("too-large"),
        ),
    ];
    for (given, expected, word) in table {
        let (relay, _) = relay_saying(Ok(given.clone()));
        work.server.set_relay(relay);
        let (status, told) = while_open(&work, |order| {
            let token = order["token"].as_str().unwrap().to_owned();
            async move { model(w, &w.machine, &order, &token, json!({})).await }
        })
        .await;
        assert_eq!(status, expected, "{told}");
        match word {
            Some(word) => assert_eq!(told, json!({"error": word})),
            None => assert_eq!(told, told_whole(&given)),
        }
    }
}

#[tokio::test]
async fn a_gateway_that_is_not_connected_is_503_runtime_not_ready_after_the_token_was_checked() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    let w = &work;
    // A gateway that is not connected is put here: the whole build has `relay_model` of `shared/providers`, which answers for itself.
    let (relay, _) = relay_saying(Err(fleet::NoRuntime));
    work.server.set_relay(relay);
    let (status, told) = while_open(&work, |order| {
        let token = order["token"].as_str().unwrap().to_owned();
        async move { model(w, &w.machine, &order, &token, json!({})).await }
    })
    .await;
    assert_eq!(
        (status, told["error"].as_str()),
        (503, Some("runtime-not-ready")),
        "{told}"
    );
    // A wrong token is refused first, as for any other.
    let (status, told) = while_open(&work, |order| async move {
        model(w, &w.machine, &order, "wrong", json!({})).await
    })
    .await;
    assert_eq!(
        (status, told["error"].as_str()),
        (403, Some("denied")),
        "{told}"
    );
    // And the refused token changed nothing: the right one is told the same again.
    let (status, told) = while_open(&work, |order| {
        let token = order["token"].as_str().unwrap().to_owned();
        async move { model(w, &w.machine, &order, &token, json!({})).await }
    })
    .await;
    assert_eq!(
        (status, told["error"].as_str()),
        (503, Some("runtime-not-ready")),
        "{told}"
    );
}

#[tokio::test]
async fn the_model_is_refused_without_asking_the_gateway_for_anything_but_the_open_call_of_this_machine_with_its_token()
 {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    let w = &work;
    let (relay, asked) = relay_saying(Ok(model_ok()));
    work.server.set_relay(relay);
    let (refused, order) = while_open(&work, |order| {
        let token = order["token"].as_str().unwrap().to_owned();
        async move {
            let mut refused = Vec::new();
            // A wrong token, none, the token of a session that is not this one, a session that was never made.
            refused.push(model(w, &w.machine, &order, "wrong", json!({})).await.0);
            refused.push(model(w, &w.machine, &order, "", json!({})).await.0);
            refused.push(
                model(
                    w,
                    &w.machine,
                    &order,
                    order["session"].as_str().unwrap(),
                    json!({}),
                )
                .await
                .0,
            );
            let nobody = json!({"session": "no-such-session"});
            refused.push(model(w, &w.machine, &nobody, &token, json!({})).await.0);
            // Another machine of the fleet with this very session and token.
            refused.push(model(w, &w.other, &order, &token, json!({})).await.0);
            (refused, order)
        }
    })
    .await;
    assert_eq!(refused, [403, 403, 403, 403, 403]);
    // The call is over: its token does not work any more.
    let token = order["token"].as_str().unwrap().to_owned();
    assert_eq!(model(w, &w.machine, &order, &token, json!({})).await.0, 403);
    assert!(
        asked.lock().unwrap().is_empty(),
        "the gateway was not asked"
    );
}

#[tokio::test]
async fn an_agent_the_crew_has_moved_off_the_machine_has_no_model_through_its_call() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    let w = &work;
    let (relay, asked) = relay_saying(Ok(model_ok()));
    work.server.set_relay(relay);
    // The reply of the machine is refused once the agent is not its own, so the call ends by its time.
    work.server
        .set_call_wait(std::time::Duration::from_millis(300));
    let (status, _) = while_open(&work, |order| {
        let token = order["token"].as_str().unwrap().to_owned();
        async move {
            // The crew now says the agent is on the other machine.
            let other = w.other.identity.id.clone();
            w.server
                .set_crew(crew_source(&[("a1", Some(other.as_str()))]));
            model(w, &w.machine, &order, &token, json!({})).await
        }
    })
    .await;
    assert_eq!(status, 403);
    assert!(asked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn the_box_of_a_machine_asks_the_model_for_its_agent_the_same_way() {
    let work = work(lane_of(Ok(Some(lane())))).await;
    let (relay, asked) = relay_saying(Ok(model_ok()));
    work.server.set_relay(relay);
    let crew = crew_source(&[("a1", Some(work.id.as_str()))]);
    start_a_box(&work.server, &crew, "b1", "a1", "tok-1");
    let ask_for =
        |box_id: &str, token: &str| model_part_to(box_id, token, "a-1", 0, br#"{"q":1}"#, true);
    let (status, told) = ask(&work.server, &work.machine, ask_for("b1", "tok-1")).await;
    assert_eq!((status, told), (200, told_whole(&model_ok())));
    assert_eq!(
        asked.lock().unwrap()[0].1,
        json!({"agent": "a1", "request": {"q": 1}})
    );
    for command in [ask_for("b1", "tok-2"), ask_for("never", "tok-1")] {
        assert_eq!(ask(&work.server, &work.machine, command).await.0, 403);
    }
    assert_eq!(
        ask(&work.server, &work.other, ask_for("b1", "tok-1"))
            .await
            .0,
        403
    );
    assert_eq!(asked.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn what_relay_model_refuses_is_told_to_the_machine_by_its_status_and_word() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    let w = &work;
    // `{refused: {code}}`, the other form of the contract of `relay_model`; a code it does not name is no answer.
    for (code, status, word) in [
        ("sign-in-profile", 409, "sign-in-profile"),
        ("invalid", 400, "invalid"),
        ("too-large", 413, "too-large"),
        ("unavailable", 503, "unavailable"),
        ("something-else", 502, "bad-reply"),
    ] {
        let (relay, _) = relay_saying(Ok(json!({"refused": {"code": code}})));
        work.server.set_relay(relay);
        let (got, told) = while_open(&work, |order| {
            let token = order["token"].as_str().unwrap().to_owned();
            async move { model(w, &w.machine, &order, &token, json!({})).await }
        })
        .await;
        assert_eq!((got, told), (status, json!({"error": word})), "{code}");
    }
}

/// A gateway that takes longer than one request is held: the machine is told to ask again, and gets the one answer.
#[tokio::test]
async fn a_model_that_thinks_past_one_request_is_asked_once_and_its_answer_is_taken_later() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    let w = &work;
    let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = asked.clone();
    w.server.set_relay(fleet::ModelRelay(Arc::new(move |_, _| {
        counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        std::thread::sleep(std::time::Duration::from_millis(500));
        Ok(model_ok())
    })));
    w.server
        .set_model_hold(std::time::Duration::from_millis(50));
    let (status, told) = while_open(w, |order| {
        let token = order["token"].as_str().unwrap().to_owned();
        async move {
            let part = model_part_to(
                order["session"].as_str().unwrap(),
                &token,
                "ask-1",
                0,
                b"{}",
                true,
            );
            let (status, mut told) = ask(&w.server, &w.machine, part).await;
            assert_eq!((status, &told), (200, &json!({"pending": true})));
            while told["pending"] == true {
                let again = Command::Answer {
                    r#box: order["session"].as_str().unwrap().into(),
                    token: token.clone(),
                    ask: "ask-1".into(),
                    offset: 0,
                };
                told = ask(&w.server, &w.machine, again).await.1;
            }
            (status, told)
        }
    })
    .await;
    assert_eq!((status, told), (200, told_whole(&model_ok())));
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 1);
}

// ---- F64: the ship's vault, for an agent the crew binds to the machine ----

fn wanted(agent: &str) -> Command {
    Command::Vault {
        agent: agent.into(),
        name: Some("GitHub".into()),
        reason: Some("push".into()),
        notes: None,
        phone: None,
        file: None,
        computer: None,
    }
}

#[tokio::test]
async fn the_channel_of_full_access_is_carried_for_the_machine_that_signed_it() {
    let work = work(lane_of(Ok(Some(lane())))).await;
    let asked: Arc<Mutex<Vec<Value>>> = Arc::default();
    let kept = asked.clone();
    work.server.set_carry(Arc::new(move |input| {
        kept.lock().unwrap().push(input);
        Some(json!({"boot": "s", "got": 1, "lines": []}))
    }));
    let channel = json!({"boot": "c", "got": 0, "lines": [], "machine": "someone-else"});
    let (status, told) = ask(&work.server, &work.machine, Command::Access { channel }).await;
    assert_eq!((status, told["got"].as_u64()), (200, Some(1)), "{told}");
    {
        let asked = asked.lock().unwrap();
        assert_eq!(asked[0]["machine"], work.machine.identity.id);
        assert_eq!(asked[0]["boot"], "c");
    }
    // A poll says `access` only while the ship has something for that computer.
    work.server.set_poll_hold(std::time::Duration::ZERO);
    let poll = || Command::Poll {
        phones: None,
        holds: None,
    };
    let told = ask(&work.server, &work.machine, poll()).await.1;
    assert!(told.get("access").is_none(), "{told}");
    work.server
        .set_carry(Arc::new(|_| Some(json!({"lines": [], "busy": true}))));
    let told = ask(&work.server, &work.machine, poll()).await.1;
    assert_eq!(told["access"], true, "{told}");
}

#[tokio::test]
async fn the_ships_vault_answers_a_machine_for_an_agent_the_crew_binds_to_it_with_or_without_a_turn()
 {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    let w = &work;
    let asked: Arc<Mutex<Vec<Value>>> = Arc::default();
    let kept = asked.clone();
    work.server
        .set_vault(fleet::ShipVault(Arc::new(move |input| {
            kept.lock().unwrap().push(input);
            json!({"status": 200, "body": {"secret": "made-up"}})
        })));
    // Typed by hand in the agent's terminal: no order of the ship, and no task.
    assert_eq!(ask(&w.server, &w.machine, wanted("a1")).await.0, 200);
    let (told, another_agent, another_machine) = while_open(&work, |_| async move {
        (
            ask(&w.server, &w.machine, wanted("a1")).await,
            ask(&w.server, &w.machine, wanted("a2")).await.0,
            ask(&w.server, &w.other, wanted("a1")).await.0,
        )
    })
    .await;
    assert_eq!(told.0, 200, "{}", told.1);
    assert_eq!(told.1["body"]["secret"], "made-up");
    assert_eq!((another_agent, another_machine), (403, 403));
    asked.lock().unwrap().truncate(1);
    assert_eq!(
        *asked.lock().unwrap(),
        vec![json!({"agent": "a1", "task": null, "name": "GitHub", "reason": "push"})]
    );

    // A turn on the machine's own profile is an order too, and ends with its reply.
    // That computer runs it under its own name for the server's agent (`fleet_provider`), and asks under that name.
    // F99: the notes go the same way, one field more.
    while_open(&work, |_| async move {
        let notes = Command::Vault {
            agent: "a1".into(),
            name: None,
            reason: None,
            notes: Some(json!("mine")),
            phone: None,
            file: None,
            computer: None,
        };
        ask(&w.server, &w.machine, notes).await
    })
    .await;
    assert_eq!(asked.lock().unwrap().pop().unwrap()["notes"], "mine");
    // The line of a subscription of that computer goes by the computer's name for the agent; the log is told the server's.
    let there = |agent: &str| {
        delegation::local_id(&w.server.identity.id, delegation::FLEET, "prof-1", agent)
    };
    asked.lock().unwrap().clear();
    assert_eq!(
        ask(&w.server, &w.machine, wanted(&there("a1"))).await.0,
        200
    );
    assert_eq!(
        ask(&w.server, &w.machine, wanted(&there("a2"))).await.0,
        403
    );
    assert_eq!(ask(&w.server, &w.other, wanted(&there("a1"))).await.0, 403);
    assert_eq!(asked.lock().unwrap()[0]["agent"], "a1");
}
