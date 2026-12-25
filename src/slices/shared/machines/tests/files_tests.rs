// ---- F69: a letter with files for an agent on a machine of the fleet: the work slice writes how they are taken ----

/// The answer of `fleet_lane` for a letter with files: the letter to send in its place.
fn with_files(message: &str) -> Value {
    json!({"lane": {"kind": "api", "protocol": "openai", "model": "m-1"}, "message": message})
}
/// A work slice that answers this, whatever it is asked, read as the answer of `fleet_lane` is.
fn lane_answering(answer: Value) -> fleet::LaneOf {
    fleet::LaneOf(Arc::new(move |_, _, _, _| lane_of_answer(&answer)))
}

#[tokio::test]
async fn a_letter_with_files_goes_to_the_machine_in_the_place_of_the_persons() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let w = work(lane_answering(with_files("the letter with the file"))).await;
    let mut letter = chat_body();
    letter["displayMessage"] = json!("shown");
    letter["history"] = json!([{"role": "assistant", "text": "old"}]);
    let ((status, _), order) = tokio::join!(chat_with(&w, letter.clone()), async {
        let order = next_order(&w.server, &w.machine).await;
        let id = order["order"].as_str().unwrap();
        let (status, told) = reply_to(&w.server, &w.machine, id, "ok", ok_reply("done")).await;
        assert_eq!(status, 200, "{told}");
        order
    });
    assert_eq!(status, StatusCode::OK);
    letter["message"] = json!("the letter with the file");
    assert_eq!(order["request"], letter);
}

#[test]
fn a_letter_in_an_answer_is_text_and_a_kept_reply_comes_with_none() {
    let mut odd = vec![json!({"reply": "r", "message": "text"})];
    for message in [json!(""), json!(7), Value::Null] {
        let mut answer = with_files("");
        answer["message"] = message;
        odd.push(answer);
    }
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
        let w = work(lane_answering(with_files(&message))).await;
        let (status, told) = chat_with(&w, chat_body()).await;
        assert_eq!(
            (status.as_u16(), told["error"].as_str()),
            (503, Some("runtime-not-ready")),
            "{told}"
        );
        assert_eq!(held(&w.server), (0, 0, 0));
    }
    // A letter in the place of one that was not there: the route takes no call without a letter, so it is made as the proxy makes it.
    let lanes = lane_answering(with_files("text"));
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

// ---- Files and the repeat of a numbered letter together ----

#[tokio::test]
async fn a_numbered_letter_that_cannot_be_sent_after_its_lane_is_told_without_a_reply() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let slice = Slice::default();
    let w = work(lane_answering(with_files("bell \u{7}"))).await;
    w.server
        .set_done(slice.done(&w.server, Ok(json!({"kept": true}))));
    w.server
        .set_call_wait(std::time::Duration::from_millis(500));
    let (status, told) = chat_with(&w, numbered("l-1")).await;
    assert_eq!(
        (status.as_u16(), told),
        (503, json!({"error": "runtime-not-ready"}))
    );
    assert_eq!(slice.inputs(), [no_reply("a1", "l-1")]);
    assert_eq!((held(&w.server), numbers_held(&w.server)), ((0, 0, 0), 0));
}
