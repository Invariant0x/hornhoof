//! F45 step 10 (K4, F69 §4): an agent the crew binds to another machine does not run here. The local turn asks
//! the platform's rule (`run_allowed`) before the profile is looked at, the lane started or a call charged; the
//! move to that machine is F69's. An agent the crew does not bind is refused too when a machine is named for it:
//! there is no machine to fall back to. With none named, an agent the crew does not know, or no agent, as before.
use super::*;
use std::sync::{
    Mutex as StdMutex,
    atomic::{AtomicUsize, Ordering::SeqCst},
};

#[tokio::test]
async fn an_agent_bound_to_another_machine_is_refused_here_and_costs_nothing() {
    let Some(root) = own_process("HORNHOOF_OTHER_MACHINE") else {
        return;
    };
    let model_calls = Arc::new(AtomicUsize::new(0));
    let counted = model_calls.clone();
    let crew = Arc::new(StdMutex::new(Value::Null));
    let crew_now = crew.clone();
    let app: Shared = Arc::new(Bridge {
        crew: mirror::Crew(Arc::new(move || Some(crew_now.lock().unwrap().clone()))),
        ..Bridge::with_runtime(runtime::Runtime::with_test_mock(Arc::new(move |req| {
            let counted = counted.clone();
            Box::pin(async move {
                if !String::from_utf8_lossy(&req.body).contains("Reply OK.") {
                    counted.fetch_add(1, SeqCst);
                }
                Some(runtime::gateway::MockRes {
                    status: 200,
                    content_type: "application/json".into(),
                    chunks: vec![
                        json!({"choices":[{"message":{"content": "OpenCode answered"}}]})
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
    let far = "ab".repeat(32);
    *crew.lock().unwrap() = json!({
        "members": [
            {"id": "far", "kind": "agent", "name": "Far", "role": "Developer", "subscriptionId": "s1"},
            {"id": "near", "kind": "agent", "name": "Near", "role": "Developer", "subscriptionId": "s2"},
            {"id": "blank", "kind": "agent", "name": "Blank", "role": "", "subscriptionId": "s1"},
        ],
        "subscriptions": [
            {"id": "s1", "provider": "OpenAI", "machineId": far, "profileId": id, "enabled": true},
            {"id": "s2", "provider": "OpenAI", "machineId": "local", "profileId": id, "enabled": true},
        ]
    });
    let say = |agent: Option<&str>| {
        let (app, id) = (app.clone(), id.clone());
        let mut req = json!({"expectedProfile": id, "message": "First question"});
        if let Some(agent) = agent {
            req["agentId"] = json!(agent);
        }
        async move {
            let res = chat_reply(State(app), Body::from(req.to_string())).await;
            let status = res.status();
            let bytes = to_bytes(res.into_body(), MAX_BODY).await.unwrap();
            (status, serde_json::from_slice::<Value>(&bytes).unwrap())
        }
    };

    // An agent bound to another machine: refused, visibly, with F07's reason; no model, no call charged.
    let (status, body) = say(Some("far")).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["reason"], "other_machine", "{body}");
    assert!(
        body["error"].as_str().is_some_and(|e| !e.is_empty()),
        "{body}"
    );
    assert_eq!(model_calls.load(SeqCst), 0, "the model was called");
    assert_eq!(charged_to(&app, &id).await, json!(0));

    // With no role the crew binds the agent to nothing, and the far machine is still the one named for it.
    let (status, body) = say(Some("blank")).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["reason"], "other_machine", "{body}");
    assert_eq!(model_calls.load(SeqCst), 0, "the model was called");
    assert_eq!(charged_to(&app, &id).await, json!(0));

    // An agent bound to this machine, one the crew does not know, and a turn with no agent: as before.
    for agent in [Some("near"), Some("stranger"), None] {
        let (status, body) = say(agent).await;
        assert_eq!(status, StatusCode::OK, "{agent:?} {body}");
        assert_eq!(body["reply"], "OpenCode answered", "{agent:?} {body}");
    }
    assert_eq!(model_calls.load(SeqCst), 3);
    fs::write(root.join("passed"), []).unwrap();
}

/// The agent `a` of `role` on the subscription `s`; a `machineId` is there when one is given.
fn crew_of_one(role: &str, own: Option<Value>, of_subscription: Option<Value>, on: bool) -> Value {
    let mut member =
        json!({"id": " a ", "kind": "agent", "name": "A", "role": role, "subscriptionId": "s "});
    let mut subscription =
        json!({"id": " s", "provider": "OpenAI", "profileId": "p", "enabled": on});
    if let Some(own) = own {
        member["machineId"] = own;
    }
    if let Some(of_subscription) = of_subscription {
        subscription["machineId"] = of_subscription;
    }
    json!({"members": [member], "subscriptions": [subscription]})
}

#[test]
fn a_named_machine_refuses_the_turn_even_of_an_agent_the_crew_does_not_bind() {
    let (far, other) = (json!("ab".repeat(32)), json!("cd".repeat(32)));
    let (here, none) = (json!("local"), Value::Null);
    for (what, role, own, of_subscription, on) in [
        ("no role", "", None, Some(far.clone()), true),
        (
            "no role, the agent's own",
            "",
            Some(far.clone()),
            Some(here.clone()),
            true,
        ),
        ("two machines", "Dev", Some(other), Some(far.clone()), true),
        (
            "a word for a machine",
            "Dev",
            None,
            Some(json!("deck")),
            true,
        ),
        ("a number for a machine", "Dev", Some(json!(7)), None, true),
        (
            "a subscription that is off",
            "Dev",
            None,
            Some(far.clone()),
            false,
        ),
    ] {
        let crew = crew_of_one(role, own, of_subscription, on);
        assert!(machine::bound_elsewhere(&crew, "a"), "{what}");
    }
    for (what, role, own, of_subscription, on) in [
        ("nothing", "", None, None, true),
        ("null", "", Some(none.clone()), Some(none), true),
        ("empty", "", Some(json!("")), Some(json!(" ")), true),
        (
            "local",
            "",
            Some(here.clone()),
            Some(json!(" local ")),
            true,
        ),
        (
            "local and bound",
            "Dev",
            Some(here.clone()),
            Some(here.clone()),
            true,
        ),
        ("local, off", "Dev", None, Some(here), false),
    ] {
        let crew = crew_of_one(role, own, of_subscription, on);
        assert!(!machine::bound_elsewhere(&crew, "a"), "{what}");
    }
    // An agent the crew does not have, whatever it names for others.
    let crew = crew_of_one("Dev", Some(far.clone()), Some(far), true);
    assert!(!machine::bound_elsewhere(&crew, "stranger"));
}
