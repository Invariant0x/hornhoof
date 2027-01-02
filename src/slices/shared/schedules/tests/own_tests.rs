// The timers an agent set by the core's `intent.set`: read from its core when the page looks.

const T0: i64 = 1_700_000_000_000;

fn wake(id: &str, due_at: Option<i64>) -> Value {
    let mut item = json!({ "intent_id": id, "status": "scheduled", "text": "Look at the build", "due_at": due_at });
    if due_at.is_some() {
        item["schedule"] = json!({ "kind": "daily", "local_time": "06:00", "timezone": "UTC" });
    }
    json!({ "items": [item] })
}

async fn seen(h: &Harness, uri: &str) -> Value {
    let (status, _, snapshot) = send(h.router(), "GET", uri, owner(), None).await;
    assert_eq!(status, StatusCode::OK);
    snapshot
}

#[tokio::test]
async fn one_answer_carries_the_own_timers_of_every_agent_and_keeps_none() {
    let team = vec![
        worker("dev-1", "developer", "bind-1"),
        worker("ops-1", "operator", "bind-2"),
    ];
    let h = Harness::new("own-all", T0, team);
    h.dispatch.answers("dev-1", Ok(wake("a1", Some(900))));
    h.dispatch.answers("ops-1", Ok(wake("a2", None)));
    let snapshot = seen(&h, "/").await;
    assert_eq!(
        snapshot["own"],
        json!([
            { "agentId": "dev-1", "id": "a1", "text": "Look at the build", "dueAt": 900,
              "schedule": { "kind": "daily", "local_time": "06:00", "timezone": "UTC" } },
            { "agentId": "ops-1", "id": "a2", "text": "Look at the build" },
        ])
    );
    assert_eq!(snapshot["unread"], json!([]));
    assert!(
        h.stored().plans.is_empty(),
        "nothing of it is kept by the ship"
    );
    let one = seen(&h, "/?memberId=ops-1").await;
    assert_eq!(
        one["own"],
        json!([]),
        "one member's repeated read asks no core"
    );
}

#[tokio::test]
async fn an_agent_whose_core_does_not_answer_is_named_and_one_the_core_does_not_know_has_none() {
    let team = vec![
        worker("dev-1", "developer", "bind-1"),
        worker("far-1", "operator", "bind-2"),
        worker("new-1", "operator", "bind-3"),
        worker("mute-1", "operator", "bind-4"),
    ];
    let h = Harness::new("own-away", T0, team);
    h.dispatch.answers("dev-1", Ok(wake("a1", Some(900))));
    h.dispatch.answers("far-1", Err("away"));
    h.dispatch.answers("new-1", Err("not_found"));
    h.dispatch.answers("mute-1", Err("silent"));
    let snapshot = seen(&h, "/").await;
    assert_eq!(snapshot["unread"], json!(["far-1", "mute-1"]));
    assert_eq!(snapshot["own"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn the_captain_drops_an_own_timer_at_the_agents_core_and_nobody_else_does() {
    let h = Harness::new("own-drop", T0, dev());
    let (status, ..) = send(h.router(), "DELETE", "/own/dev-1/a1", None, None).await;
    assert_ne!(status, StatusCode::NO_CONTENT);
    assert!(h.dispatch.asked().is_empty());
    h.dispatch.answers(
        "dev-1",
        Ok(json!({ "status": "cancelled", "intent_id": "a1" })),
    );
    let (status, ..) = send(h.router(), "DELETE", "/own/dev-1/a1", owner(), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let body = json!({ "agent_id": "dev-1", "call_id": "page-a1", "intent_id": "a1" });
    assert_eq!(h.dispatch.asked(), [("intent.cancel", body)]);
    h.dispatch.answers("dev-1", Err("away"));
    let (status, ..) = send(h.router(), "DELETE", "/own/dev-1/a1", owner(), None).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
}
