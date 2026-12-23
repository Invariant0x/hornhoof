//! F45 end to end: a turn at the project's threshold is refused before it is charged, on a real profile of
//! the fixture (the model is the test's), in a chat and for a fleet machine alike.
use super::*;

fn crew_of(id: &str, cap: u64) -> Value {
    json!({
        "members": [{"id": "mira", "kind": "agent", "subscriptionId": "s1"}],
        "subscriptions": [
            {"id": "s1", "provider": "OpenAI", "machineId": "local", "profileId": id, "enabled": true, "cap": cap}
        ]
    })
}

#[tokio::test]
async fn a_turn_at_the_threshold_is_refused_and_not_charged() {
    let Some(root) = own_process("HORNHOOF_THRESHOLD_TURN") else {
        return;
    };
    let crew = Arc::new(std::sync::Mutex::new(Value::Null));
    let crew_now = crew.clone();
    let app: Shared = Arc::new(Bridge {
        crew: mirror::Crew(Arc::new(move || Some(crew_now.lock().unwrap().clone()))),
        ..Bridge::with_runtime(runtime::Runtime::with_test_mock(Arc::new(|_| {
            Box::pin(async {
                Some(runtime::gateway::MockRes {
                    status: 200,
                    content_type: "application/json".into(),
                    chunks: vec![
                        json!({"choices":[{"message":{"content": "OK"}}]})
                            .to_string()
                            .into_bytes(),
                    ],
                })
            })
        })))
    });
    let id = add(
        &app,
        json!({"action":"add","kind":"api","key":"test","name":"Fixture"}),
    )
    .await;
    let reset = threshold::now() + 3600;
    let figures =
        json!({"available": true, "windows": [{"minutes": 300, "percent": 60.0, "reset": reset}]});
    app.limits.read(&id, || async { figures }).await;
    let charged = charged_to(&app, &id).await;

    *crew.lock().unwrap() = crew_of(&id, 60);
    let request = json!({"expectedProfile": id, "agentId": "mira", "message": "Question"});
    let res = chat_reply(State(app.clone()), Body::from(request.to_string())).await;
    assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
    let bytes = to_bytes(res.into_body(), MAX_BODY).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body["error"], threshold::REACHED);
    assert_eq!(body["code"], "subscription_cap");
    assert_eq!(charged_to(&app, &id).await, charged);

    // Above the figures the same letter runs and is charged.
    *crew.lock().unwrap() = crew_of(&id, 61);
    assert_eq!(ask(&app, &id, "mira").await, "OK");
    assert_ne!(charged_to(&app, &id).await, charged);

    // A fleet machine's line: the server's one cache holds the figures it is judged by.
    let shared =
        json!({"available": true, "windows": [{"minutes": 300, "percent": 60.0, "reset": reset}]});
    limits_cache::shared().read(&id, || async { shared }).await;
    let counted = charged_to(&app, &id).await;
    assert_eq!(
        fleet::lane(&crew_of(&id, 60), "mira", None, None, &app.runtime),
        json!({ "refused": { "code": "limit" } })
    );
    assert_eq!(charged_to(&app, &id).await, counted);
    assert!(fleet::lane(&crew_of(&id, 61), "mira", None, None, &app.runtime)["lane"].is_object());
    fs::write(root.join("passed"), []).unwrap();
}
