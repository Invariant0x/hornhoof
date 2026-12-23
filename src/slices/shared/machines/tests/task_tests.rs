// ---- F69 step 4C.3a: a call for an agent on a machine of the fleet may carry a task, and a task has one live call at a time ----

fn chat_for_task(task: &str, turn: Option<&str>) -> Value {
    let mut body = chat_body();
    body["taskId"] = json!(task);
    if let Some(turn) = turn {
        body["taskTurn"] = json!(turn);
    }
    body
}
async fn chat_with(work: &Work, body: Value) -> (StatusCode, Value) {
    send(
        &work.app,
        access(true, false),
        &format!("/{}/providers/chat", work.id),
        Some(body),
    )
    .await
}

#[tokio::test]
async fn a_chat_with_a_task_for_an_agent_on_a_machine_of_the_fleet_is_a_call_that_names_the_task() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    // The work turn is the default with a task: a machine of the fleet fetches the task's copy.
    for (task, turn) in [("t-1", None), ("t-2", Some("work"))] {
        let body = chat_for_task(task, turn);
        let machine_side = async {
            let order = next_order(&work.server, &work.machine).await;
            reply_to(
                &work.server,
                &work.machine,
                order["order"].as_str().unwrap(),
                "ok",
                ok_reply("done"),
            )
            .await;
            order
        };
        let ((status, told), order) = tokio::join!(chat_with(&work, body.clone()), machine_side);
        assert_eq!(status, StatusCode::OK, "{task}: {told}");
        assert_eq!(order["task"], task);
        // The request is the body as it came, the task in it too: the machine's line decides nothing by it.
        assert_eq!(order["request"], body);
    }
    // A task that is not a name of a task is refused as it is everywhere.
    for task in [json!(""), json!(7), json!("x".repeat(101))] {
        let mut body = chat_body();
        body["taskId"] = task;
        let (status, _) = chat_with(&work, body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    assert_eq!(held(&work.server), (0, 0, 0));
}

#[tokio::test]
async fn a_task_has_one_live_call_at_a_time_and_another_task_or_none_is_not_in_its_way() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    let first = chat_with(&work, chat_for_task("t-1", None));
    let machine_side = async {
        let order = next_order(&work.server, &work.machine).await;
        // The same task again, while the first call lives: 409, and nothing of it is queued.
        let (status, told) = chat_with(&work, chat_for_task("t-1", Some("work"))).await;
        assert_eq!(
            (status, told["error"].as_str()),
            (StatusCode::CONFLICT, Some("task-busy")),
            "{told}"
        );
        assert_eq!(held(&work.server).0, 0, "nothing was queued for it");
        assert_eq!(
            held(&work.server).2,
            1,
            "the first call is the one that lives"
        );
        // Another task, and a call without one, are not in its way: they are calls of their own (the same agent's, nothing here limits that).
        let other = chat_with(&work, chat_for_task("t-2", None));
        let none = chat_with(&work, chat_body());
        let answers = async {
            for order in orders_of(&work.server, &work.machine, 2).await {
                reply_to(
                    &work.server,
                    &work.machine,
                    order["order"].as_str().unwrap(),
                    "ok",
                    ok_reply("other"),
                )
                .await;
            }
        };
        let ((other, none), ()) = tokio::join!(async { tokio::join!(other, none) }, answers);
        assert_eq!((other.0, none.0), (StatusCode::OK, StatusCode::OK));
        reply_to(
            &work.server,
            &work.machine,
            order["order"].as_str().unwrap(),
            "ok",
            ok_reply("first"),
        )
        .await;
    };
    let ((status, _), ()) = tokio::join!(first, machine_side);
    assert_eq!(status, StatusCode::OK);
    // The call is over: the task is free again.
    let again = async {
        let order = next_order(&work.server, &work.machine).await;
        reply_to(
            &work.server,
            &work.machine,
            order["order"].as_str().unwrap(),
            "ok",
            ok_reply("again"),
        )
        .await;
    };
    let ((status, _), ()) = tokio::join!(chat_with(&work, chat_for_task("t-1", None)), again);
    assert_eq!(status, StatusCode::OK);
    // And a call that was cut off frees it too.
    work.server
        .set_call_wait(std::time::Duration::from_millis(300));
    let (cut, _) = tokio::join!(chat_with(&work, chat_for_task("t-9", None)), async {});
    assert_eq!(cut.0, StatusCode::GATEWAY_TIMEOUT);
    let free = async { next_order(&work.server, &work.machine).await };
    let (second, _) = tokio::join!(chat_with(&work, chat_for_task("t-9", None)), free);
    assert_eq!(
        second.0,
        StatusCode::GATEWAY_TIMEOUT,
        "it was a call, not a refusal"
    );
    assert_eq!(held(&work.server), (0, 0, 0));
}

#[tokio::test]
async fn a_review_turn_is_not_run_on_a_machine_of_the_fleet_and_takes_no_turn_of_the_profile() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = asked.clone();
    let lanes = fleet::LaneOf(Arc::new(move |_, _, _, _| {
        counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(Some(lane().into()))
    }));
    let work = work(lanes).await;
    assert_eq!(
        chat_with(&work, chat_for_task("t-1", Some("review"))).await,
        (
            StatusCode::CONFLICT,
            json!({"error": "review-not-on-machine", "code": "review_refused", "reason": "not_on_machine"})
        )
    );
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 0);
    // No order, no slot, no token; and no session.
    assert_eq!((held(&work.server), tags(&work.server)), ((0, 0, 0), 0));
}
