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
    let Some(root) = own_process("HORNHOOF_FLEET_RELAY") else {
        return;
    };
    let seen: Seen = Arc::default();
    let noted = seen.clone();
    let app: Shared = Arc::new(Bridge::with_runtime(runtime::Runtime::with_test_mock(
        Arc::new(move |req| {
            let noted = noted.clone();
            Box::pin(async move {
                let body: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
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
        async move { fleet::relay(&crew, &agent, &request, &[], &app.runtime).await }
    };
    let request = json!({
        "model": "an-other-model",
        "messages": [{"role": "user", "content": "hello from the fleet"}],
    });

    // The sealed point: the request goes to the path of its protocol, with the sealed model and the point's key.
    let answer = relay("mira", request.clone()).await;
    assert_eq!(answer["status"], 200, "{answer}");
    assert_eq!(answer["contentType"], "application/json", "{answer}");
    // The turn's own charge covered this request.
    assert_eq!(charged_to(&app, &sealed).await, 1);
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
    // Every further request of the turn is counted as it comes.
    assert_eq!(relay("mira", request.clone()).await["status"], 200);
    assert_eq!(charged_to(&app, &sealed).await, 2);
    // At the captain's limit nothing is sent.
    let limit = json!({"action": "limit", "id": sealed, "limit": 2});
    decoded(
        profiles_change(
            State(app.clone()),
            None,
            None,
            Body::from(limit.to_string()),
        )
        .await,
    )
    .await;
    assert_eq!(
        relay("mira", request.clone()).await,
        json!({ "refused": { "code": "limit" } })
    );
    assert_eq!(seen.lock().unwrap().len(), 2, "sent past the limit");
    fs::write(root.join("passed"), []).unwrap();
}

/// The files of a fleet letter are told of by what became of the requests that carried them: `received` for a 2xx,
/// `not_delivered` for a refusal, never back from `received`; a request without the line that closes a file says
/// nothing of it; `received: true` once every file of the call is received.
#[tokio::test]
async fn a_relayed_request_says_what_became_of_the_files_it_carried() {
    let Some(root) = own_process("HORNHOOF_FLEET_MARKS") else {
        return;
    };
    use attachments::tests::{EMPTY, NOTES, TABLE, TOLD, UNRECORDED};
    attachments::tests::stand_in_with(attachments::tests::fleet_media);
    let app: Shared = Arc::new(Bridge::with_runtime(runtime::Runtime::with_test_mock(
        Arc::new(|req| {
            Box::pin(async move {
                let fails = String::from_utf8_lossy(&req.body).contains("fail-this");
                Some(runtime::gateway::MockRes {
                    status: if fails { 500 } else { 200 },
                    content_type: "application/json".into(),
                    chunks: vec![
                        json!({"choices":[{"message":{"content": "OK"}}]})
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
    let crew = json!({
        "members": [{"id": "mira", "kind": "agent", "subscriptionId": "s1"}],
        "subscriptions": [
            {"id": "s1", "provider": "OpenAI", "machineId": "cd".repeat(32), "profileId": sealed, "enabled": true},
        ]
    });
    let request = |word: &str, ids: &[&str]| {
        let ends: Vec<String> = ids
            .iter()
            .map(|id| format!("----- end of file {id} -----"))
            .collect();
        json!({"messages": [{"role": "user", "content": format!("{word}\n{}", ends.join("\n"))}]})
    };
    let relay = |request: Value, files: &[&str]| {
        let (crew, app) = (crew.clone(), app.clone());
        let files: Vec<String> = files.iter().map(|id| (*id).to_owned()).collect();
        async move { fleet::relay(&crew, "mira", &request, &files, &app.runtime).await }
    };
    let told = || -> Vec<(String, String)> {
        std::mem::take(&mut *TOLD.lock().unwrap())
            .into_iter()
            .map(|t| {
                assert_eq!(
                    (&t["who"], &t["thread"], &t["cli"]),
                    (
                        &json!("crew:mira"),
                        &json!("direct:mira"),
                        &json!("opencode")
                    )
                );
                let text = |key: &str| t[key].as_str().unwrap().to_owned();
                (text("id"), text("outcome"))
            })
            .collect()
    };
    let of = |id: &str, outcome: &str| (id.to_owned(), outcome.to_owned());

    // A side request (a title) carries no file: nothing is said of it, whatever it came to.
    for word in ["a title", "fail-this"] {
        let answer = relay(request(word, &[]), &[NOTES]).await;
        assert!(
            answer["status"].is_u64() && answer.get("received").is_none(),
            "{answer}"
        );
        assert!(told().is_empty());
    }
    // Refused, then answered: received; a later refusal does not take it back.
    let answer = relay(request("fail-this", &[NOTES]), &[NOTES]).await;
    assert!(answer.get("received").is_none(), "{answer}");
    assert_eq!(told(), [of(NOTES, "not_delivered")]);
    let answer = relay(request("hello", &[NOTES]), &[NOTES]).await;
    assert_eq!(
        (&answer["status"], &answer["received"]),
        (&json!(200), &json!(true)),
        "{answer}"
    );
    assert_eq!(told(), [of(NOTES, "received")]);
    relay(request("fail-this", &[NOTES]), &[NOTES]).await;
    assert!(told().is_empty());

    // Every file of the call, or no `received`.
    let answer = relay(request("hello", &[TABLE]), &[TABLE, EMPTY]).await;
    assert!(answer.get("received").is_none(), "{answer}");
    assert_eq!(told(), [of(TABLE, "received")]);
    let answer = relay(request("hello", &[TABLE, EMPTY]), &[TABLE, EMPTY]).await;
    assert_eq!(answer["received"], true, "{answer}");
    assert_eq!(told(), [of(EMPTY, "received")]);

    // Not kept by message-media: not said to be received.
    let answer = relay(request("hello", &[UNRECORDED]), &[UNRECORDED]).await;
    assert!(answer.get("received").is_none(), "{answer}");
    told();

    // A request that is not sent at all was not delivered either.
    let id = "cccccccccccccccccccccccccccccccc";
    let mut twice = request("hello", &[id]);
    twice["model"] = json!("a");
    twice["Model"] = json!("b");
    assert_eq!(
        relay(twice, &[id]).await,
        json!({ "refused": { "code": "invalid" } })
    );
    assert_eq!(told(), [of(id, "not_delivered")]);
    fs::write(root.join("passed"), []).unwrap();
}

#[test]
fn relay_model_takes_up_to_four_file_ids() {
    let handle = super::super::super::operations::handle;
    let machines = app_core::access::Principal {
        id: "machines".into(),
        name: String::new(),
        email: String::new(),
        owner: false,
    };
    let id = "0123456789abcdef0123456789abcdef";
    for bad in [
        Value::Null,
        json!(id),
        json!([]),
        json!([id, id, id, id, id]),
        json!([7]),
        json!([&id[1..]]),
        json!([id.to_uppercase()]),
    ] {
        assert!(
            matches!(
                handle(
                    &machines,
                    "relay_model",
                    json!({"agent": "mira", "request": {}, "files": bad})
                ),
                Err(app_platform::operations::OperationError::Invalid("files"))
            ),
            "{bad}"
        );
    }
}
