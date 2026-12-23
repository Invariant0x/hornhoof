//! A turn that failed for the owner to act on says why: 502 with `reason` `limit` or `sign_in`, by the status the
//! model answered with. Any other failure is the 502 it was.
use super::*;

#[tokio::test]
async fn a_limit_and_a_refused_key_of_the_model_name_their_reason_in_the_502() {
    let Some(root) = own_process("HORNHOOF_FAILURE_REASON") else {
        return;
    };
    let mock: runtime::gateway::MockHandler = Arc::new(|req| {
        Box::pin(async move {
            let asked = String::from_utf8_lossy(&req.body).into_owned();
            let status = [
                ("SAY-429", 429),
                ("SAY-401", 401),
                ("SAY-403", 403),
                ("SAY-500", 500),
            ]
            .iter()
            .find(|(word, _)| asked.contains(word))
            .map_or(200, |(_, status)| *status);
            Some(runtime::gateway::MockRes {
                status,
                content_type: "application/json".into(),
                chunks: vec![
                    json!({"choices":[{"message":{"content": "OK"}}]})
                        .to_string()
                        .into_bytes(),
                ],
            })
        })
    });
    let app: Shared = Arc::new(Bridge::with_runtime(runtime::Runtime::with_test_mock(mock)));
    let id = add(
        &app,
        json!({"action":"add","kind":"api","key":"test","name":"Fixture"}),
    )
    .await;
    for (agent, word, reason) in [
        ("why-429", "SAY-429", Some("limit")),
        ("why-401", "SAY-401", Some("sign_in")),
        ("why-403", "SAY-403", Some("sign_in")),
        ("why-500", "SAY-500", None),
    ] {
        let request = json!({"expectedProfile": id, "agentId": agent, "message": word});
        let res = chat_reply(State(app.clone()), Body::from(request.to_string())).await;
        assert_eq!(res.status(), StatusCode::BAD_GATEWAY, "{word}");
        let bytes = to_bytes(res.into_body(), MAX_BODY).await.unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            body.get("reason").and_then(Value::as_str),
            reason,
            "{word}: {body}"
        );
        // The words are the line's own, without the reason's mark.
        assert_eq!(body["error"], "OpenCode unavailable", "{word}: {body}");
    }
    fs::write(root.join("passed"), []).unwrap();
}
