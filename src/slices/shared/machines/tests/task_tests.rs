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

// F101: what a disconnected computer hands back goes into the branch of its task by the agent the ship gave the task to.
#[tokio::test]
async fn a_task_turn_on_the_computers_own_subscription_is_remembered_over_a_restart() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let w = work(lane_of(Ok(Some(lane())))).await;
    let crew = app_platform::documents::CrewSnapshot {
        members: vec![
            json!({"id":"a1","name":"Mira","role":"Scout","kind":"agent",
            "subscriptionId":"sub","machineId":w.id}),
        ],
        subscriptions: vec![
            json!({"id":"sub","profileId":"prof-1","machineId":w.id,"enabled":true}),
        ],
        locale: None,
    };
    let crew = CrewSource(Arc::new(move || Some(crew.clone())));
    w.server.set_crew(crew.clone());
    w.server.set_tasks(received::Tasks {
        ready: |_, _| Ok(()),
        ..Default::default()
    });
    let turn = proxy(
        w.server.clone(),
        w.id.clone(),
        "chat".into(),
        Some(chat_for_task("t-1", Some("work"))),
        Some(crew),
        FleetCall::default(),
    );
    let (told, ()) = tokio::join!(turn, answers(&w, ok_reply("done")));
    assert_eq!(told.unwrap().0, StatusCode::OK);
    let started_again = w._roots.0.source();
    let left = started_again
        .update(|book| {
            book.fleet.revoke(&w.id)?;
            book.fleet.left(&w.id, "t-1")
        })
        .unwrap();
    assert_eq!(left.agent, "a1");
}
