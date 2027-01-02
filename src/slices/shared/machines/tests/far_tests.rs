// ---- The agents of a joined computer, over the core ----

type CoreLog = std::sync::Mutex<Vec<(String, Value)>>;

/// The crew of a ship with one agent on the joined computer and one at home.
fn far_crew(machine: &str) -> app_platform::documents::CrewSnapshot {
    let agent = |id: &str, subscription: &str| {
        json!({"id": id, "name": "Mira", "role": "Pilot", "kind": "agent", "subscriptionId": subscription})
    };
    let subscription = |id: &str, machine: &str| {
        json!({"id": id, "profileId": "p", "provider": "Claude", "machineId": machine, "enabled": true})
    };
    app_platform::documents::CrewSnapshot {
        members: vec![agent("a1", "there"), agent("home", "here")],
        subscriptions: vec![subscription("there", machine), subscription("here", "local")],
        locale: None,
    }
}

/// The name the joined computer has for an agent of the ship.
fn lent_name(af: &Afleet, agent: &str) -> String {
    let client = af.machine.client().unwrap().unwrap();
    delegation::local_id(&client.lends_to(), agent)
}

async fn over(af: &Afleet, op: &str, body: Value) -> std::result::Result<Value, app_platform::aicore::Refused> {
    far::toward(Some(af.server.clone()), af.id.clone(), op, &body, false).await
}

/// The core of the computer: one agent of its own and, under `LENT`, the ship's.
static CORE: CoreLog = CoreLog::new(Vec::new());
static LENT: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
fn core_there(op: String, body: Value) -> app_platform::aicore::Said {
    CORE.lock().unwrap().push((op.clone(), body.clone()));
    Box::pin(async move {
        Ok(match op.as_str() {
            "agent.list" => json!({"agents": ["their-own", LENT.lock().unwrap().clone()]}),
            "workspace.write" => json!({"path": "imports/x", "echo": body["data_base64"]}),
            _ => json!({"agent_id": body["agent_id"], "state": "ready"}),
        })
    })
}

async fn a_computer(af: &Afleet) -> Rounds {
    af.machine.set_here(lent::Here {
        core: core_there,
        declare: |asked| Some(json!({"program": "claude", "heard": asked})),
    });
    let rounds = up(af).await;
    *LENT.lock().unwrap() = lent_name(af, "a1");
    rounds
}

/// One core and its names for the whole group: these tests take turns.
static ONE_CORE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[tokio::test]
async fn a_ship_sees_only_its_own_agents_at_the_core_here() {
    let _turn = ONE_CORE.lock().await;
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let af = afleet(None).await;
    let _rounds = a_computer(&af).await;
    CORE.lock().unwrap().clear();
    let said = over(&af, "terminal.inspect", json!({"agent_id": "a1"}))
        .await
        .unwrap();
    assert_eq!(said, json!({"agent_id": "a1", "state": "ready"}));
    let lent = lent_name(&af, "a1");
    assert!(lent.starts_with("peer_"));
    assert_eq!(CORE.lock().unwrap()[0].1["agent_id"], lent.as_str());
    // Whatever it names, the ship reaches a lent name only.
    over(&af, "terminal.inspect", json!({"agent_id": "their-own"}))
        .await
        .unwrap();
    assert_eq!(
        CORE.lock().unwrap()[1].1["agent_id"],
        lent_name(&af, "their-own").as_str()
    );
    let listed = far::follow_there(&af.server, &af.id, &far_crew(&af.id)).await;
    assert_eq!(listed, ["a1"]);
}

#[tokio::test]
async fn a_ship_asks_of_the_program_here_only_about_agents_turns_and_events() {
    let _turn = ONE_CORE.lock().await;
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let af = afleet(None).await;
    let _rounds = a_computer(&af).await;
    CORE.lock().unwrap().clear();
    for op in [
        "agent.ensure",
        "agent.delete",
        "core.pause",
        "profiles.add",
        "subscription.login",
        "channel.connect",
    ] {
        let refused = over(&af, op, json!({"agent_id": "a1"})).await.unwrap_err();
        assert_eq!(refused.code, "forbidden", "{op}");
    }
    let nobody = over(&af, "terminal.inspect", json!({})).await.unwrap_err();
    assert_eq!(nobody.code, "forbidden");
    assert!(CORE.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_file_longer_than_a_packet_goes_and_comes_in_pieces() {
    let _turn = ONE_CORE.lock().await;
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let af = afleet(None).await;
    let _rounds = a_computer(&af).await;
    // Longer than the reply to an order may be, with characters a cut must not split.
    let data = "x\"ю".repeat(2_000_000);
    let said = over(
        &af,
        "workspace.write",
        json!({"agent_id": "a1", "data_base64": data}),
    )
    .await
    .unwrap();
    assert_eq!(said["echo"].as_str(), Some(data.as_str()));
}

#[tokio::test]
async fn a_declaration_is_answered_by_the_terminals_of_the_agents_computer() {
    let _turn = ONE_CORE.lock().await;
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let af = afleet(None).await;
    let _rounds = a_computer(&af).await;
    let said = over(
        &af,
        "agent.declare",
        json!({"agent_id": "a1", "about": {"profile": "p"}}),
    )
    .await
    .unwrap();
    assert_eq!(said["program"], "claude");
    assert_eq!(said["heard"]["agent_id"], lent_name(&af, "a1").as_str());
    assert_eq!(said["heard"]["about"], json!({"profile": "p"}));
}

#[tokio::test]
async fn what_a_lent_agents_core_says_is_told_to_its_ship_and_nothing_of_the_computers_own() {
    let _turn = ONE_CORE.lock().await;
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let af = afleet(None).await;
    let _rounds = up(&af).await;
    let lent = lent_name(&af, "a1");
    af.machine
        .tell_news(vec![
            ("terminal.update".into(), json!({"agent_id": "their-own"})),
            (
                "terminal.update".into(),
                json!({"agent_id": lent, "seq": 1}),
            ),
            ("core.up".into(), Value::Null),
        ])
        .await;
    let told = sent_with(&af, "news");
    assert_eq!(
        told[0]["news"],
        json!([["terminal.update", {"agent_id": "a1", "seq": 1}], ["core.up", null]])
    );
    // The ship takes what is of an agent the crew puts on that computer, and no other event.
    let news: Vec<(String, Value)> = ["a1", "home", "nobody"]
        .map(|agent| ("delivery.written".to_owned(), json!({"agent_id": agent})))
        .into_iter()
        .chain([("channel.inbound".to_owned(), json!({"agent_id": "a1"}))])
        .collect();
    let taken = far::news_of(&af.id, &far_crew(&af.id), &news, |_| false);
    assert_eq!(taken, [&news[0]]);
    let news = [("agent.said".to_owned(), json!({"agent_id": "a1"}))];
    assert_eq!(far::news_of(&af.id, &far_crew(&af.id), &news, |_| false).len(), 1);
    // One moved away ends its turn there: that a letter was typed is taken, nothing else of it.
    let news: Vec<(String, Value)> = ["delivery.written", "terminal.update"]
        .map(|name| (name.to_owned(), json!({"agent_id": "home"})))
        .into();
    let taken = far::news_of(&af.id, &far_crew(&af.id), &news, |agent| agent == "home");
    assert_eq!(taken, [&news[0]]);
}

#[tokio::test]
async fn a_ships_pause_stops_no_agent_of_a_computer_with_a_captain() {
    let _turn = ONE_CORE.lock().await;
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let af = afleet(None).await;
    let _rounds = a_computer(&af).await;
    CORE.lock().unwrap().clear();
    // Its letters wait at the ship; the rest goes on.
    let letter = json!({"agent_id": "a1"});
    let server = Some(af.server.clone());
    let kept = far::toward(server, af.id.clone(), "delivery.submit", &letter, true).await;
    let kept = kept.unwrap_err();
    assert_eq!((kept.code.as_str(), kept.retryable), ("paused", true));
    assert!(CORE.lock().unwrap().is_empty());
    let server = Some(af.server.clone());
    let looked = far::toward(server, af.id.clone(), "terminal.inspect", &letter, true).await;
    assert!(looked.is_ok());
    // Only a computer without a captain takes the ship's stop for its own.
    assert_eq!(lent::to_pause(true, Some(true), false), None);
    assert_eq!(lent::to_pause(false, Some(true), false), Some(true));
    assert_eq!(lent::to_pause(false, Some(false), true), Some(false));
    assert_eq!(lent::to_pause(false, None, true), None);
}

static LEFT: CoreLog = CoreLog::new(Vec::new());
static HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
static GONE: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
fn core_left(op: String, body: Value) -> app_platform::aicore::Said {
    LEFT.lock().unwrap().push((op.clone(), body));
    let held = HELD.load(std::sync::atomic::Ordering::SeqCst);
    Box::pin(async move {
        match op.as_str() {
            "agent.list" => Ok(json!({"agents": ["their-own", GONE.lock().unwrap().clone()]})),
            "agent.delete" if held => Err(app_platform::aicore::Refused {
                code: "busy".into(),
                why: "a call is on".into(),
                retryable: true,
            }),
            _ => Ok(json!({"revision": 3})),
        }
    })
}

/// F101: the lent agents are removed at the core here before the computer has left.
#[tokio::test]
async fn a_computer_that_leaves_removes_the_lent_agents_first() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let af = afleet(None).await;
    let _ = up(&af).await;
    af.machine.set_here(lent::Here {
        core: core_left,
        ..Default::default()
    });
    af.machine.set_tasks(received::Tasks {
        captain: || true,
        held: || Ok(Vec::new()),
        ..Default::default()
    });
    let lent = lent_name(&af, "a1");
    *GONE.lock().unwrap() = lent.clone();
    let client = af.machine.client().unwrap().unwrap();
    let revoked = Receipt {
        to: String::new(),
        nonce: String::new(),
        status: 403,
        data: json!({"error": "revoked"}),
    };
    af.machine.ended_by_server(&client, &revoked).await;
    assert!(
        matches!(af.machine.client(), Ok(Some(_))),
        "it has not left while an agent is there"
    );
    HELD.store(false, std::sync::atomic::Ordering::SeqCst);
    LEFT.lock().unwrap().clear();
    af.machine.ended_by_server(&client, &revoked).await;
    assert!(matches!(af.machine.client(), Ok(None)));
    assert_eq!(
        *LEFT.lock().unwrap(),
        [
            ("agent.list".to_owned(), json!({})),
            ("terminal.stop".to_owned(), json!({"agent_id": lent})),
            ("agent.get".to_owned(), json!({"agent_id": lent})),
            (
                "agent.delete".to_owned(),
                json!({"agent_id": lent, "revision": 3})
            ),
        ]
    );
}

#[tokio::test]
async fn a_computer_that_is_away_is_told_as_away() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    // Joined and never heard since.
    let af = afleet(None).await;
    let away = over(&af, "terminal.inspect", json!({"agent_id": "a1"}))
        .await
        .unwrap_err();
    assert_eq!((away.code.as_str(), away.retryable), ("away", true));
}

#[tokio::test]
async fn a_joined_computer_asks_its_ship_only_about_the_agents_it_lent() {
    let af = afleet(None).await;
    let client = af.machine.client().unwrap().unwrap();
    let tool = |agent: &str| json!({"agent": agent, "tool": {"name": "say"}});
    let asked = lent::asked_of_ship(&client, tool(&lent_name(&af, "a1")));
    assert_eq!(asked, Some(tool("a1")));
    assert_eq!(lent::asked_of_ship(&client, tool("their-own")), None);
    // What names no agent is asked as it is.
    assert_eq!(lent::asked_of_ship(&client, Value::Null), Some(Value::Null));
    // Another joining lends other names: the core never gives a deleted one again.
    let again = client::Client {
        lent: "other".into(),
        ..client.clone()
    };
    assert_ne!(again.lends_to(), client.lends_to());
}
