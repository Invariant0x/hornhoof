//! The strict reading of an agent's reply, the checks that follow, and the way the operations are offered: what is not
//! exactly one request does nothing, an identity that is not the turn's is refused, and nothing here has an HTTP route.
//! Every id, name and serial is made up.
use super::agent::{self, Book, Who};
use super::phones_agent::*;
use super::phones_found::*;
use super::phones_rig::*;
use super::tests::request;
use super::work::Machine;
use super::*;
use app_platform::operations::OperationError;
use serde_json::Value;
use tower::ServiceExt;

#[tokio::test]
async fn only_a_strict_request_is_one_and_all_else_is_plain_text_that_does_nothing() {
    let p = way();
    let (id, who) = (p.l.phone.clone(), p.turn("a1", 1));
    let tap = |args: Value| envelope(&id, "tap", args);
    let good = tap(json!({"x": 10, "y": 20}));
    // Valid, and with every field right, but more than 4 KiB once trimmed: white space inside the object.
    let long = good.replacen(":{", &format!(":{}{{", " ".repeat(4100)), 1);
    let not_requests = [
        "tap 10 10".to_owned(),
        "I will tap the screen now".to_owned(),
        format!("Sure.\n{good}"),
        format!("{good}\nDone."),
        format!("{good}{good}"),
        format!("```json\n{good}\n```"),
        good.replace("}}", "},\"agent\":\"a2\"}"),
        json!({"phone": {"id": id, "do": "tap", "args": {"x": 1, "y": 2}, "turn": "t"}})
            .to_string(),
        json!({"phone": {"id": id, "do": "tap", "args": {"x": 1, "y": 2, "z": 3}}}).to_string(),
        json!({"phone": {"id": id, "do": "tap", "args": {"x": -1, "y": 2}}}).to_string(),
        json!({"phone": {"id": id, "do": "tap", "args": {"x": 1.5, "y": 2}}}).to_string(),
        json!({"phone": {"id": id, "do": "tap", "args": {"x": "1", "y": 2}}}).to_string(),
        json!({"phone": {"id": id, "do": "tap"}}).to_string(),
        json!({"phone": {"id": id, "args": {}}}).to_string(),
        json!({"phone": {"do": "tap", "args": {"x": 1, "y": 2}}}).to_string(),
        envelope(&id, "key", json!({"key": "enter"})),
        envelope(&id, "text", json!({"text": "привет"})),
        envelope(&id, "text", json!({"text": ""})),
        envelope(&id, "text", json!({"text": "one\ntwo"})),
        envelope(&id, "text", json!({"text": "a".repeat(513)})),
        envelope(&id, "take", json!({})),
        envelope(&id, "release", json!({})),
        envelope(&id, "capture", json!({"x": 1})),
        json!({"phone": {"do": "list", "id": id}}).to_string(),
        json!({"phone": {"do": "list", "args": {}}}).to_string(),
        envelope(&id, "app", json!({"package": "com.example.app", "x": 1})),
        envelope(&id, "url", json!({"url": "https://example.test", "x": 1})),
        envelope(&id, "reboot", json!({})),
        long,
        String::new(),
        "{}".to_owned(),
        "[]".to_owned(),
    ];
    for reply in &not_requests {
        assert_eq!(p.ask(&who, reply).await, None, "{reply}");
    }
    assert_eq!(
        (p.inputs(), p.l.held(), p.l.rig.stand.reached()),
        (0, false, 0)
    );
    assert_eq!(
        p.book.last_result("a1", "task-1"),
        None,
        "plain text is not a request"
    );
    // The same turn token still has its one request: nothing above used it.
    let padded = format!("\n  {good}\n ");
    assert!(
        done(&p.ask(&who, &padded).await),
        "white space around the object is fine"
    );
}

#[tokio::test]
async fn the_identity_is_the_turns_and_a_turn_of_another_task_or_one_that_is_over_is_refused() {
    let p = way();
    let mut who = p.turn("a1", 1);
    who.task = "task-2".into();
    assert_eq!(code(&p.tap(&who).await), Some("turn_task_mismatch"));
    let who = p.turn("a1", 2);
    p.over(&who);
    assert_eq!(code(&p.tap(&who).await), Some("turn_not_running"));
    // A task of another person's assistant stays private even to an agent of the crew.
    p.l.rig.facts.task("task-p", &["someone-else"]);
    p.l.rig.facts.run("a2", "turn-a2-9", Some("task-p"));
    let private = Who {
        agent: "a2".into(),
        task: "task-p".into(),
        token: "turn-a2-9".into(),
    };
    assert_eq!(code(&p.tap(&private).await), Some("phone_not_allowed"));
    assert_eq!(
        (p.inputs(), p.l.held(), p.l.rig.stand.reached()),
        (0, false, 0)
    );
}

#[tokio::test]
async fn a_phone_that_is_not_the_projects_or_not_there_is_refused_the_same_way() {
    let p = way();
    let other = p.l.rig.queue("another-project");
    let alien = other
        .registry
        .register(
            &principal("captain", true),
            found_first("USBPHONE01"),
            "Alien",
        )
        .unwrap()
        .id;
    // A turn has one request, and it is spent before the phone is looked at: every case is a turn of its own.
    for (n, id) in (1..).zip([alien.as_str(), "no-such-phone", ""]) {
        let who = p.turn("a1", n);
        let outcome = p
            .ask(&who, &envelope(id, "tap", json!({"x": 1, "y": 2})))
            .await;
        assert_eq!(code(&outcome), Some("phone_not_allowed"), "{id:?}");
    }
    assert_eq!(
        (p.inputs(), p.l.held(), p.l.rig.stand.reached()),
        (0, false, 0)
    );
}

#[tokio::test]
async fn an_agent_the_crew_does_not_allow_here_is_refused_and_nothing_reaches_a_phone() {
    let mut p = way();
    let who = p.turn("a1", 1);
    p.crew = None;
    assert_eq!(code(&p.tap(&who).await), Some("no_crew"));
    p.crew = Some(crew_with(&[
        ("a1", "agent", ""),
        ("human-1", "human", ""),
        ("far", "agent", MACHINE_B),
    ]));
    for (agent, expected) in [
        ("nobody", "unbound"),
        ("human-1", "no_agent"),
        ("far", "foreign"),
    ] {
        let who = p.turn(agent, 1);
        assert_eq!(code(&p.tap(&who).await), Some(expected), "{agent}");
    }
    assert_eq!(
        (p.inputs(), p.l.held(), p.l.rig.stand.reached()),
        (0, false, 0)
    );
}

#[tokio::test]
async fn a_phone_of_a_machine_that_is_away_or_revoked_is_refused_through_the_queue_with_no_adb() {
    let p = way();
    let far =
        p.l.queue
            .registry
            .register(
                &principal("captain", true),
                found_second("m2", "192.0.2.7:5555"),
                "Far phone",
            )
            .unwrap()
            .id;
    for (n, machine) in [(1, Machine::Offline), (2, Machine::Revoked)] {
        p.l.rig.facts.machine("m2", machine);
        let who = p.turn("a1", n);
        let outcome = p
            .ask(&who, &envelope(&far, "tap", json!({"x": 1, "y": 2})))
            .await;
        assert_eq!(code(&outcome), Some("unavailable"), "{machine:?}");
    }
    assert_eq!(
        (p.inputs(), p.l.held(), p.l.rig.stand.reached()),
        (0, false, 0)
    );
}

#[tokio::test]
async fn one_request_for_a_turn_token_and_the_used_ones_are_kept_in_bounds() {
    let p = way();
    let who = p.turn("a1", 1);
    assert!(done(&p.tap(&who).await));
    assert_eq!(code(&p.tap(&who).await), Some("turn_request_used"));
    assert_eq!(p.inputs(), 1, "the second request sent nothing");
    let small = Book::limited(3);
    for n in 1..=5 {
        let who = p.turn("a2", n);
        let asked = agent::request(&p.bridge, &small, p.crew.as_ref(), &who, "plain").await;
        assert_eq!(asked, None);
        let request = envelope(&p.l.phone, "key", json!({"key": "home"}));
        agent::request(&p.bridge, &small, p.crew.as_ref(), &who, &request).await;
        p.over(&who);
    }
    assert_eq!(small.used_len(), 3, "only the last three tokens are kept");
}

/// The status of a call and nothing of its body: a route that is not there answers with none.
async fn status_of(bridge: &Bridge, method: Method, path: &str, body: Value) -> u16 {
    let app = routes(bridge.clone()).layer(Extension(captain()));
    let response = app.oneshot(request(method, path, body)).await.unwrap();
    response.status().as_u16()
}

#[tokio::test]
async fn the_requests_of_agents_have_no_http_route() {
    let p = way();
    let id = p.l.phone.clone();
    let body = json!({"phone": {"id": id, "do": "tap", "args": {"x": 1, "y": 2}}});
    for route in [
        "/agent".to_owned(),
        "/phones/agent".to_owned(),
        "/phones/request".to_owned(),
        "/phones/reported/agent".to_owned(),
        format!("/phones/{id}/tap"),
        format!("/phones/{id}/take"),
        format!("/phones/{id}/act"),
        format!("/phones/{id}/request"),
    ] {
        for method in [Method::GET, Method::POST, Method::PUT] {
            let status = status_of(&p.bridge, method.clone(), &route, body.clone()).await;
            assert!(matches!(status, 404 | 405), "{method} {route}: {status}");
        }
    }
    assert_eq!((p.inputs(), p.l.held()), (0, false));
}

#[tokio::test]
async fn the_operations_read_the_crew_from_the_store_they_are_given_and_take_no_other_field() {
    let p = way();
    let store = p.l.rig.store();
    let input = |reply: &str| json!({"agent": "a1", "task": "task-1", "turnToken": "turn-a1-1", "reply": reply});
    p.turn("a1", 1);
    // Plain text is not a request: nothing is used.
    let plain = agent::operate(
        &p.bridge,
        &p.book,
        &store,
        "agent_turn_request",
        input("hello"),
    )
    .await;
    assert_eq!(plain, Ok(json!({"phone": null})));
    // A request with no crew document in the store is refused for that.
    let reply = envelope(&p.l.phone, "tap", json!({"x": 1, "y": 2}));
    let asked = agent::operate(
        &p.bridge,
        &p.book,
        &store,
        "agent_turn_request",
        input(&reply),
    )
    .await;
    let outcome = asked.unwrap();
    assert_eq!(outcome["phone"]["status"]["refused"]["code"], "no_crew");
    assert_eq!(outcome["phone"]["do"], "tap");
    assert_eq!(p.inputs(), 0);
    let last = json!({"agent": "a1", "task": "task-1"});
    let read = agent::operate(&p.bridge, &p.book, &store, "last_result", last.clone()).await;
    assert_eq!(read.unwrap()["phone"], outcome["phone"]);
    // Any other key is refused, and so is an operation that is not there.
    let mut more = input("hello");
    more["extra"] = json!(1);
    let refused = agent::operate(&p.bridge, &p.book, &store, "agent_turn_request", more).await;
    assert!(matches!(refused, Err(OperationError::Invalid(_))));
    let mut more = last;
    more["turnToken"] = json!("x");
    let refused = agent::operate(&p.bridge, &p.book, &store, "last_result", more).await;
    assert!(matches!(refused, Err(OperationError::Invalid(_))));
    let none = agent::operate(&p.bridge, &p.book, &store, "capture", json!({})).await;
    assert_eq!(none, Err(OperationError::UnknownOperation));
}

#[test]
fn the_contract_offers_its_operations_to_providers_and_what_machines_ask_of_the_phones_to_machines()
{
    let text = include_str!("../contract/operations.json");
    let operations: serde_json::Map<String, Value> = serde_json::from_str(text).unwrap();
    let mut names: Vec<_> = operations.keys().map(String::as_str).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "agent_turn_request",
            "finish_order",
            "fleet_state",
            "last_result",
            "local_phones",
            "phone_act",
            "project_key",
            "take_frame",
            "take_order",
            "turn_closed",
            "turn_opened"
        ]
    );
    for (name, rule) in &operations {
        let of_machines = [
            "finish_order",
            "fleet_state",
            "local_phones",
            "phone_act",
            "project_key",
            "take_order",
        ];
        let caller = if of_machines.contains(&name.as_str()) {
            "shared/machines"
        } else {
            "shared/providers"
        };
        assert_eq!(rule["callers"], json!([caller]), "{name}");
    }
    // Only the service account of providers tells of turns: an agent cannot open one for itself.
    for name in ["turn_closed", "turn_opened"] {
        let actors = json!({"shared/providers": "providers"});
        assert_eq!(operations[name]["serviceActors"], actors, "{name}");
    }
    // Only the service account of the machines gives the key, tells the state and carries the orders.
    let actors = json!({"shared/machines": "machines"});
    for name in ["project_key", "fleet_state", "take_order", "finish_order"] {
        assert_eq!(operations[name]["serviceActors"], actors, "{name}");
    }
}
