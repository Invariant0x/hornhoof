//! F69 P2: `relay_model` sends one model request of a fleet machine's line to the sealed point of the agent's
//! profile (the crew's, never the caller's) and answers it whole. A profile that signs in is refused and nothing is
//! sent; the model is the sealed one whatever the request says; the key is the point's and goes nowhere else.
use super::*;
use std::sync::Mutex as StdMutex;

const KEY: &str = "sk-fleet-relay-67890";

type Seen = Arc<StdMutex<Vec<(String, Option<(String, String)>, Value)>>>;

#[tokio::test]
async fn a_request_goes_to_the_sealed_point_with_its_model_and_a_profile_that_signs_in_sends_nothing()
 {
    if own_process("HORNHOOF_FLEET_RELAY").is_none() {
        return;
    }
    let seen: Seen = Arc::default();
    let noted = seen.clone();
    let app: Shared = Arc::new(Bridge::with_runtime(runtime::Runtime::with_test_mock(
        Arc::new(move |req| {
            let noted = noted.clone();
            Box::pin(async move {
                let body: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
                if body.to_string().contains("over the limit") {
                    return Some(runtime::gateway::MockRes {
                        status: 429,
                        content_type: "application/json".into(),
                        chunks: vec![format!("quota of {KEY}").into_bytes()],
                    });
                }
                // The profile's own check ("Reply OK.") is not a request of the fleet's.
                if !body.to_string().contains("Reply OK.") {
                    noted.lock().unwrap().push((req.url, req.auth_header, body));
                }
                Some(runtime::gateway::MockRes {
                    status: 200,
                    content_type: "application/json".into(),
                    chunks: vec![
                        json!({"choices":[{"message":{"content": "answered by the point"}}]})
                            .to_string()
                            .into_bytes(),
                    ],
                })
            })
        }),
    )));
    let sealed = add(
        &app,
        json!({"action":"add","kind":"api","key":KEY,"name":"Fixture"}),
    )
    .await;
    let far = "cd".repeat(32);
    let crew = json!({
        "members": [
            {"id": "mira", "kind": "agent", "subscriptionId": "s1"},
            {"id": "lev", "kind": "agent", "subscriptionId": "s2"},
            {"id": "gone", "kind": "agent", "subscriptionId": "s1", "excluded": "2026-01-01"},
        ],
        "subscriptions": [
            {"id": "s1", "provider": "OpenAI", "machineId": far, "profileId": sealed, "enabled": true},
            {"id": "s2", "provider": "OpenAI", "machineId": far, "profileId": "main", "enabled": true},
        ]
    });
    let model = fleet::lane(&crew, "mira", None, None, &app.runtime)["lane"]["model"]
        .as_str()
        .expect("the sealed model")
        .to_owned();
    let relay = |agent: &str, request: Value| {
        let (crew, app) = (crew.clone(), app.clone());
        let agent = agent.to_owned();
        async move { fleet::relay(&crew, &agent, &request, &app.runtime).await }
    };
    let request = json!({
        "model": "an-other-model",
        "messages": [{"role": "user", "content": "hello from the fleet"}],
    });

    // The sealed point: the request goes to the path of its protocol, with the sealed model and the point's key.
    let answer = relay("mira", request.clone()).await;
    assert_eq!(answer["status"], 200, "{answer}");
    assert_eq!(answer["contentType"], "application/json", "{answer}");
    assert!(
        answer["body"]
            .as_str()
            .is_some_and(|b| b.contains("answered by the point")),
        "{answer}"
    );
    {
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 1, "{seen:?}");
        let (url, auth, body) = &seen[0];
        assert!(url.ends_with("/chat/completions"), "{url}");
        assert_eq!(
            body["model"],
            json!(model),
            "the request's model went through: {body}"
        );
        assert_eq!(body["messages"][0]["content"], "hello from the fleet");
        assert_eq!(
            auth.as_ref().map(|(_, v)| v.as_str()),
            Some(format!("Bearer {KEY}").as_str())
        );
    }
    let text = answer.to_string();
    assert!(!text.contains(KEY) && !text.contains("Bearer"), "{text}");

    // The provider's refusal keeps its number, and none of its words.
    let over = json!({"messages": [{"role": "user", "content": "over the limit"}]});
    let answer = relay("mira", over).await;
    assert_eq!(answer["status"], 429, "{answer}");
    assert!(!answer.to_string().contains(KEY), "{answer}");

    // Not a line a fleet machine may have, or no line: refused, and nothing is sent.
    for agent in ["lev", "gone", "stranger"] {
        assert_eq!(
            relay(agent, request.clone()).await,
            json!({ "refused": { "code": "sign-in-profile" } }),
            "{agent}"
        );
    }
    // A second `model` under another spelling is no request.
    let twice = json!({"model": "a", "Model": "b", "messages": []});
    assert_eq!(
        relay("mira", twice).await,
        json!({ "refused": { "code": "invalid" } })
    );
    assert_eq!(seen.lock().unwrap().len(), 1, "something else was sent");
    // A deleted profile: nothing is sent.
    let delete = json!({"action": "delete", "id": sealed});
    decoded(profiles_change(State(app.clone()), None, Body::from(delete.to_string())).await).await;
    assert_eq!(
        relay("mira", request.clone()).await,
        json!({ "refused": { "code": "sign-in-profile" } })
    );
    assert_eq!(seen.lock().unwrap().len(), 1, "sent for a deleted profile");
}
