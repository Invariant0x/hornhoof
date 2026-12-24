// ---- F69: a letter with a text file for an agent on a machine of the fleet: the work slice puts the file into the letter ----

fn file_id(c: char) -> String {
    c.to_string().repeat(32)
}
/// The lane part of an answer of `fleet_lane`.
fn told_lane() -> Value {
    json!({"kind": "api", "protocol": "openai", "model": "m-1"})
}
/// The answer of `fleet_lane` for a letter with files: the letter to send in its place and the ids of the files put into it.
fn with_files(message: &str, files: &[String]) -> Value {
    json!({"lane": told_lane(), "message": message, "files": files})
}
/// A work slice that answers this, whatever it is asked, read as the answer of `fleet_lane` is.
fn lane_answering(answer: Value) -> fleet::LaneOf {
    fleet::LaneOf(Arc::new(move |_, _, _, _| lane_of_answer(&answer)))
}
/// A gateway that gives these answers in turn, then is not there; what it was asked is kept.
fn relay_in_turn(
    answers: Vec<std::result::Result<Value, fleet::NoRuntime>>,
) -> (fleet::ModelRelay, Asked) {
    let asked = Asked::default();
    let (kept, left) = (asked.clone(), Mutex::new(answers.into_iter()));
    let relay = fleet::ModelRelay(Arc::new(move |who, input| {
        kept.lock().unwrap().push((who.id.clone(), input));
        left.lock().unwrap().next().unwrap_or(Err(fleet::NoRuntime))
    }));
    (relay, asked)
}
/// The answer of the gateway that says the files were received.
fn model_received() -> Value {
    let mut answer = model_ok();
    answer["received"] = json!(true);
    answer
}
/// The files each request of the gateway carried, none when it had no such field.
fn files_asked(asked: &Asked) -> Vec<Option<Value>> {
    asked
        .lock()
        .unwrap()
        .iter()
        .map(|(_, input)| input.get("files").cloned())
        .collect()
}
/// How many calls the server keeps files for.
fn files_kept(server: &Shared) -> usize {
    server.read(|book| book.fleet.call_files.len()).unwrap()
}
/// The machine answers its call, and the server takes it.
async fn end_call(work: &Work, order: &Value) {
    let id = order["order"].as_str().unwrap();
    let (status, told) = reply_to(&work.server, &work.machine, id, "ok", ok_reply("done")).await;
    assert_eq!(status, 200, "{told}");
}

#[tokio::test]
async fn a_letter_with_files_goes_to_the_machine_in_the_place_of_the_persons_and_the_ids_stay() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let answer = with_files("the letter with the file", &[file_id('a')]);
    let w = work(lane_answering(answer)).await;
    let mut letter = chat_body();
    letter["displayMessage"] = json!("shown");
    letter["history"] = json!([{"role": "assistant", "text": "old"}]);
    let ((status, _), order) = tokio::join!(chat_with(&w, letter.clone()), async {
        let order = next_order(&w.server, &w.machine).await;
        end_call(&w, &order).await;
        order
    });
    assert_eq!(status, StatusCode::OK);
    letter["message"] = json!("the letter with the file");
    assert_eq!(order["request"], letter);
    assert!(!order.to_string().contains(&file_id('a')), "{order}");
}

#[test]
fn an_answer_with_files_is_read_in_one_form_only() {
    let (lane, a) = (told_lane(), file_id('a'));
    let four = [file_id('a'), file_id('b'), file_id('c'), file_id('d')];
    assert!(lane_of_answer(&with_files("text", &four)).is_ok());
    let odd = [
        json!({"lane": lane, "message": "text"}),
        json!({"lane": lane, "files": [a]}),
        json!({"lane": lane, "message": "", "files": [a]}),
        json!({"lane": lane, "message": 7, "files": [a]}),
        json!({"lane": lane, "message": null, "files": [a]}),
        json!({"lane": lane, "message": "text", "files": []}),
        json!({"lane": lane, "message": "text", "files": [a, a, a, a, a]}),
        json!({"lane": lane, "message": "text", "files": a}),
        json!({"lane": lane, "message": "text", "files": null}),
        json!({"lane": lane, "message": "text", "files": [7]}),
        json!({"lane": lane, "message": "text", "files": ["a".repeat(31)]}),
        json!({"lane": lane, "message": "text", "files": ["a".repeat(33)]}),
        json!({"lane": lane, "message": "text", "files": ["A".repeat(32)]}),
        json!({"lane": lane, "message": "text", "files": ["g".repeat(32)]}),
    ];
    for answer in odd {
        let read = lane_of_answer(&answer).err();
        assert_eq!(read, Some(fleet::NoLane::Runtime), "{answer}");
    }
}

#[tokio::test]
async fn a_letter_the_machine_could_not_be_sent_is_runtime_not_ready_and_nothing_is_queued() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    for message in [
        "x".repeat(app_platform::TEXT_BYTES + 1),
        "bell \u{7}".to_owned(),
        "  ".to_owned(),
    ] {
        let w = work(lane_answering(with_files(&message, &[file_id('a')]))).await;
        let (status, told) = chat_with(&w, chat_body()).await;
        assert_eq!(
            (status.as_u16(), told["error"].as_str()),
            (503, Some("runtime-not-ready")),
            "{told}"
        );
        assert_eq!(held(&w.server), (0, 0, 0));
    }
    // A letter in the place of one that was not there: the route takes no call without a letter, so it is made as the proxy makes it.
    let lanes = lane_answering(with_files("text", &[file_id('a')]));
    let w = work(lanes.clone()).await;
    let through = FleetThrough {
        id: &w.id,
        live: app_platform::work::Liveness::Online,
        path: "chat",
        agent: Some("a1"),
        body: Some(json!({"agentId": "a1"})),
        crew: Some(crew_source(&[("a1", Some(w.id.as_str()))])),
        call: FleetCall {
            lane: Some(lanes),
            files: None,
            user: access(true, false).user,
            judge: None,
            officer: None,
        },
    };
    assert_eq!(
        through_the_fleet(&w.server, through).await.err(),
        Some(Error::RUNTIME_NOT_READY)
    );
    assert_eq!(held(&w.server), (0, 0, 0));
}

#[tokio::test]
async fn the_files_go_with_every_request_of_the_model_until_an_answer_says_received() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let files = [file_id('a'), file_id('b')];
    let w = &work(lane_answering(with_files("text", &files))).await;
    let mut not_yet = model_ok();
    not_yet["received"] = json!(false);
    // A refusal of the point, a refusal by a word, no gateway, a 200 without the word, one that says no; then the word, and one more.
    let (relay, asked) = relay_in_turn(vec![
        Ok(json!({"status": 500, "contentType": "application/json", "body": "{}"})),
        Ok(json!({"refused": {"code": "unavailable"}})),
        Err(fleet::NoRuntime),
        Ok(model_ok()),
        Ok(not_yet),
        Ok(model_received()),
        Ok(model_ok()),
    ]);
    w.server.set_relay(relay);
    let told = while_open(w, |order| async move {
        let token = order["token"].as_str().unwrap().to_owned();
        let mut told = Vec::new();
        for _ in 0..7 {
            told.push(model(w, &w.machine, &order, &token, json!({})).await);
        }
        told
    })
    .await;
    let carried = Some(json!(files));
    let mut expected = vec![carried; 6];
    expected.push(None);
    assert_eq!(files_asked(&asked), expected);
    assert_eq!(
        asked.lock().unwrap()[6].1,
        json!({"agent": "a1", "request": {}})
    );
    // The machine is told what it was told before: the word is not its business.
    assert_eq!(told[5], (200, told_whole(&model_ok())));
}

#[tokio::test]
async fn two_requests_at_once_both_carry_the_files() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let files = [file_id('a')];
    let w = &work(lane_answering(with_files("text", &files))).await;
    let asked = Asked::default();
    let (kept, there) = (asked.clone(), std::sync::atomic::AtomicUsize::new(0));
    // The gateway holds a request until the other one is there too, for 3 s at most: both are in flight at once.
    w.server
        .set_relay(fleet::ModelRelay(Arc::new(move |who, input| {
            kept.lock().unwrap().push((who.id.clone(), input));
            there.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let end = std::time::Instant::now() + std::time::Duration::from_secs(3);
            while there.load(std::sync::atomic::Ordering::SeqCst) < 2 {
                if std::time::Instant::now() >= end {
                    return Err(fleet::NoRuntime);
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            Ok(model_received())
        })));
    let (one, two) = while_open(w, |order| async move {
        let token = order["token"].as_str().unwrap().to_owned();
        let both = tokio::join!(
            model(w, &w.machine, &order, &token, json!({})),
            model(w, &w.machine, &order, &token, json!({}))
        );
        model(w, &w.machine, &order, &token, json!({})).await;
        both
    })
    .await;
    assert_eq!((one.0, two.0), (200, 200), "{one:?} {two:?}");
    let carried = Some(json!(files));
    assert_eq!(files_asked(&asked), [carried.clone(), carried, None]);
}

#[tokio::test]
async fn the_files_of_a_call_go_with_no_other_call_and_no_box() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let lanes = fleet::LaneOf(Arc::new(|_, _, message, _| {
        lane_of_answer(&if message == Some("with a file") {
            with_files("text", &[file_id('a')])
        } else {
            json!({"lane": told_lane()})
        })
    }));
    let w = &work(lanes).await;
    let (relay, asked) = relay_saying(Ok(model_ok()));
    w.server.set_relay(relay);
    let mut first = chat_body();
    first["message"] = json!("with a file");
    let ((status, _), ()) = tokio::join!(chat_with(w, first), async {
        let order = next_order(&w.server, &w.machine).await;
        let token = order["token"].as_str().unwrap().to_owned();
        model(w, &w.machine, &order, &token, json!({})).await;
        // Another call while this one is open, of the same agent and with no file.
        while_open(w, |other| async move {
            let token = other["token"].as_str().unwrap().to_owned();
            model(w, &w.machine, &other, &token, json!({})).await;
        })
        .await;
        let crew = crew_source(&[("a1", Some(w.id.as_str()))]);
        start_a_box(&w.server, &crew, "b1", "a1", "tok-1");
        let boxed = model_part_to("b1", "tok-1", "ask-1", 0, b"{}", true);
        assert_eq!(ask(&w.server, &w.machine, boxed).await.0, 200);
        end_call(w, &order).await;
    });
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        files_asked(&asked),
        [Some(json!([file_id('a')])), None, None]
    );
}

#[tokio::test]
async fn nothing_of_the_files_is_kept_when_the_call_is_over() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let w = &work(lane_answering(with_files("text", &[file_id('a')]))).await;
    // Answered.
    let open = while_open(w, |_| async move { files_kept(&w.server) }).await;
    assert_eq!((open, files_kept(&w.server)), (1, 0));
    // The machine ended while the call waits.
    let ((status, _), ()) = tokio::join!(chat(w), async {
        next_order(&w.server, &w.machine).await;
        assert_eq!(files_kept(&w.server), 1);
        assert_eq!(ask(&w.server, &w.machine, Command::Leave).await.0, 200);
    });
    assert_eq!((status, files_kept(&w.server)), (StatusCode::FORBIDDEN, 0));
    // Nobody answers in time.
    let w = &work(lane_answering(with_files("text", &[file_id('a')]))).await;
    w.server
        .set_call_wait(std::time::Duration::from_millis(300));
    let (status, _) = chat(w).await;
    assert_eq!(
        (status, files_kept(&w.server)),
        (StatusCode::GATEWAY_TIMEOUT, 0)
    );
    assert_eq!(held(&w.server), (0, 0, 0));
}

// ---- Files and the repeat of a numbered letter together ----

#[tokio::test]
async fn a_numbered_letter_that_cannot_be_sent_after_its_lane_is_told_unsent() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let slice = Slice::default();
    let w = work(lane_answering(with_files("bell \u{7}", &[file_id('a')]))).await;
    w.server
        .set_done(slice.done(&w.server, Ok(json!({"kept": true}))));
    w.server
        .set_call_wait(std::time::Duration::from_millis(500));
    let (status, told) = chat_with(&w, numbered("l-1")).await;
    assert_eq!(
        (status.as_u16(), told),
        (503, json!({"error": "runtime-not-ready"}))
    );
    assert_eq!(slice.inputs(), [unsent("a1", "l-1")]);
    assert_eq!(
        (
            held(&w.server),
            files_kept(&w.server),
            numbers_held(&w.server)
        ),
        ((0, 0, 0), 0, 0)
    );
}

#[tokio::test]
async fn nothing_of_the_files_is_kept_when_the_machine_had_the_order_and_time_ran_out() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let w = work(lane_answering(with_files("text", &[file_id('a')]))).await;
    w.server.set_call_wait(std::time::Duration::from_secs(1));
    let ((status, _), _) = tokio::join!(chat(&w), async {
        let order = next_order(&w.server, &w.machine).await;
        assert_eq!(files_kept(&w.server), 1);
        order
    });
    assert_eq!(status, StatusCode::GATEWAY_TIMEOUT);
    assert_eq!(files_kept(&w.server), 0);
}

#[test]
fn a_kept_reply_comes_with_no_letter_and_no_files() {
    let a = file_id('a');
    for answer in [
        json!({"reply": "r", "message": "text", "files": [a]}),
        json!({"reply": "r", "message": "text"}),
        json!({"reply": "r", "files": [a]}),
    ] {
        let read = lane_of_answer(&answer).err();
        assert_eq!(read, Some(fleet::NoLane::Runtime), "{answer}");
    }
}
