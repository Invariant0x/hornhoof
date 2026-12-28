// ---- F69 step 4C.3a: a turn on a task goes to a computer that has its own subscription, and a task has one live turn at a time ----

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

/// A turn on a task of `a1`, whose subscription is the computer's own.
async fn turn_on(work: &Work, task: &str) -> (StatusCode, Value) {
    let crew = app_platform::documents::CrewSnapshot {
        members: vec![
            json!({"id":"a1","name":"Mira","role":"Scout","kind":"agent",
            "subscriptionId":"sub","machineId":work.id}),
        ],
        subscriptions: vec![
            json!({"id":"sub","profileId":"prof-1","machineId":work.id,"enabled":true}),
        ],
        locale: None,
    };
    work.server.set_tasks(received::Tasks {
        ready: |_, _| Ok(()),
        ..Default::default()
    });
    let told = proxy(
        work.server.clone(),
        work.id.clone(),
        "chat".into(),
        Some(chat_for_task(task, Some("work"))),
        Some(CrewSource(Arc::new(move || Some(crew.clone())))),
        FleetCall::default(),
    )
    .await;
    told.map_or_else(
        |refused| (refused.0, json!({"error": refused.1})),
        |(status, Json(told))| (status, told),
    )
}

#[tokio::test]
async fn a_turn_on_a_task_on_the_ships_subscription_is_refused_before_a_lane_is_asked() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Err(fleet::NoLane::Limit))).await;
    let (status, told) = chat_with(&work, chat_for_task("t-1", None)).await;
    assert_eq!(
        (status, told["error"].as_str()),
        (StatusCode::SERVICE_UNAVAILABLE, Some("workspace-not-ready")),
        "{told}"
    );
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
async fn a_task_has_one_live_turn_at_a_time_and_another_task_or_none_is_not_in_its_way() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    let first = turn_on(&work, "t-1");
    let machine_side = async {
        let order = next_order(&work.server, &work.machine).await;
        // The same task again, while the first call lives: 409, and nothing of it is queued.
        let (status, told) = turn_on(&work, "t-1").await;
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
        let other = turn_on(&work, "t-2");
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
    let ((status, _), ()) = tokio::join!(turn_on(&work, "t-1"), again);
    assert_eq!(status, StatusCode::OK);
    // And a call that was cut off frees it too.
    work.server
        .set_call_wait(std::time::Duration::from_millis(300));
    let (cut, _) = tokio::join!(turn_on(&work, "t-9"), async {});
    assert_eq!(cut.0, StatusCode::GATEWAY_TIMEOUT);
    let free = async { next_order(&work.server, &work.machine).await };
    let (second, _) = tokio::join!(turn_on(&work, "t-9"), free);
    assert_eq!(
        second.0,
        StatusCode::GATEWAY_TIMEOUT,
        "it was a call, not a refusal"
    );
    assert_eq!(held(&work.server), (0, 0, 0));
}

// F101: what a disconnected computer hands back goes into the branch of its task by the agent the ship gave the task to.
#[tokio::test]
async fn a_task_turn_on_the_computers_own_subscription_is_remembered_over_a_restart() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let w = work(lane_of(Ok(Some(lane())))).await;
    let ((status, _), ()) = tokio::join!(turn_on(&w, "t-1"), answers(&w, ok_reply("done")));
    assert_eq!(status, StatusCode::OK);
    let started_again = w._roots.0.source();
    let left = started_again
        .update(|book| {
            book.fleet.revoke(&w.id)?;
            book.fleet.left(&w.id, "t-1")
        })
        .unwrap();
    assert_eq!(left.agent, "a1");
}
