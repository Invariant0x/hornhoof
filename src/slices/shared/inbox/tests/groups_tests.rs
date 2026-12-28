//! F08 groups: who may read and write a department's history, one letter per agent, the answer back in the
//! history, idempotent repeats, the pause, the Telegram path and the cursor.
use super::super::super::TempDir;
use super::super::{InboxState, router_with_state};
use super::{Department, Sources, roster_from};
use app_core::access::{Access, Principal};
use app_platform::{operations::OperationError, storage::Store};
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode, header},
};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use tower::ServiceExt;

pub(super) fn who(id: &str, owner: bool) -> Access {
    Access {
        user: Some(Principal {
            id: id.into(),
            name: id.to_uppercase(),
            email: String::new(),
            owner,
        }),
        external: false,
        begin: Arc::new(|_| None),
        end: Arc::new(String::new),
    }
}

fn ops() -> Department {
    Department {
        id: "dept-1".into(),
        name: "Ops".into(),
        lead_id: Some("mira".into()),
        agent_ids: vec!["zed".into(), "ghost".into()],
        person_ids: vec!["anna".into(), "boris".into()],
    }
}

fn research() -> Department {
    Department {
        id: "dept-2".into(),
        name: "Research".into(),
        lead_id: None,
        agent_ids: vec!["zed".into()],
        person_ids: vec!["vera".into()],
    }
}

fn crew() -> Value {
    json!({
        "members": [
            { "id": "mira", "kind": "agent", "name": "Mira", "subscriptionId": "sub-1" },
            { "id": "zed", "kind": "agent", "name": "Zed", "subscriptionId": "sub-1" },
            { "id": "anna", "kind": "human", "name": "Anna" }
        ],
        "subscriptions": [{ "id": "sub-1", "profileId": "prof-1" }]
    })
}

fn binding() -> Value {
    json!({ "subscriptionId": "sub-1", "profileId": "prof-1" })
}

/// A computer the agent still names beside a subscription of this installation is not where it works.
#[test]
fn a_group_letter_is_bound_to_the_computer_the_rule_names() {
    let crew = json!({
        "members": [{ "id": "mira", "subscriptionId": "sub-1", "machineId": "a".repeat(64) }],
        "subscriptions": [{ "id": "sub-1", "profileId": "prof-1", "machineId": "local" }]
    });
    let machine = super::binding_of(&crew, "mira").machine_id;
    assert_eq!(machine.as_deref(), Some("local"));
}

pub(super) struct Harness {
    _dir: TempDir,
    app: Router,
    state: InboxState,
    paused: Arc<AtomicU64>,
}

impl Harness {
    pub(super) fn new(tag: &str) -> Self {
        Self::custom(tag, |state| state)
    }

    /// A harness whose state the test tunes first (a stand-in for message-media, an excluded agent).
    pub(super) fn custom(tag: &str, tune: impl FnOnce(InboxState) -> InboxState) -> Self {
        super::super::super::ensure_catalog();
        // The platform's temporary folder of the slice: unique, closed, removed with everything when dropped.
        let dir = super::super::super::granted()
            .temp(&format!("groups-{tag}"))
            .unwrap();
        let paused = Arc::new(AtomicU64::new(0));
        let epoch = paused.clone();
        let state = tune(
            InboxState::with_pause(
                Store::new(dir.path().to_path_buf(), 64 * 1024 * 1024),
                Arc::new(|| 1_000_000),
                Arc::new(move || epoch.load(Ordering::SeqCst)),
            )
            .with_groups(Sources::fixed(vec![ops(), research()], crew())),
        );
        Self {
            _dir: dir,
            app: router_with_state(state.clone()),
            state,
            paused,
        }
    }

    pub(super) async fn call(
        &self,
        method: Method,
        uri: &str,
        access: Access,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut builder = Request::builder().method(method).uri(uri);
        let body = match body {
            Some(v) => {
                builder = builder.header(header::CONTENT_TYPE, "application/json");
                Body::from(v.to_string())
            }
            None => Body::empty(),
        };
        let mut req = builder.body(body).unwrap();
        req.extensions_mut().insert(access);
        let res = self.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    pub(super) async fn say(&self, person: &str, text: &str, client: &str) -> (StatusCode, Value) {
        self.call(
            Method::POST,
            "/groups/dept-1/messages",
            who(person, false),
            Some(json!({ "text": text, "clientId": client })),
        )
        .await
    }

    /// The letters of one agent's mailbox in the scope of the group, by request id.
    pub(super) async fn letters(&self, agent: &str) -> Vec<String> {
        let doc = self.state.load_doc(agent).await.unwrap();
        doc.meta
            .values()
            .filter(|m| m.scope == "group:dept-1")
            .map(|m| m.request_id.clone())
            .collect()
    }

    /// The letters of a scope in an agent's mailbox, waited for: a private letter is written apart.
    pub(super) async fn mail(&self, agent: &str, scope: &str, at_least: usize) -> usize {
        let mut found = 0;
        for _ in 0..500 {
            let doc = self.state.load_doc(agent).await.unwrap();
            found = doc.meta.values().filter(|m| m.scope == scope).count();
            if found >= at_least {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        found
    }

    pub(super) async fn answer(&self, agent: &str, text: &str) {
        let owner = || who("captain", true);
        let (status, claimed) = self
            .call(
                Method::POST,
                &format!("/{agent}/claim"),
                owner(),
                Some(json!({ "binding": binding() })),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{claimed}");
        let claim = claimed["batch"]["claimId"]
            .as_str()
            .expect("a batch to claim")
            .to_owned();
        let (status, done) = self
            .call(
                Method::POST,
                &format!("/{agent}/complete"),
                owner(),
                Some(json!({ "claimId": claim, "responseText": text, "binding": binding() })),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{done}");
    }

    pub(super) async fn history(&self, person: &str) -> Value {
        let (status, page) = self
            .call(
                Method::GET,
                "/groups/dept-1/messages",
                who(person, false),
                None,
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{page}");
        page
    }
}

#[tokio::test]
async fn a_person_sees_only_their_departments_and_the_owner_sees_all() {
    let h = Harness::new("list");
    let (status, list) = h
        .call(Method::GET, "/groups", who("anna", false), None)
        .await;
    assert_eq!(status, StatusCode::OK);
    // The lead comes first; an id the crew does not know as an agent is left out.
    assert_eq!(
        list,
        json!({ "groups": [
            { "id": "crew", "name": "Crew lounge", "members": ["mira", "zed"] },
            { "id": "dept-1", "name": "Ops", "members": ["mira", "zed"] }
        ] })
    );
    let (_, all) = h
        .call(Method::GET, "/groups", who("captain", true), None)
        .await;
    assert_eq!(all["groups"].as_array().unwrap().len(), 3);
    // The rest of the mailbox stays the owner's: a member's page holds their own letters alone.
    let (status, page) = h
        .call(Method::GET, "/mira/page", who("anna", false), None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page["letters"], json!([]), "{page}");
    let (status, _) = h
        .call(Method::GET, "/mira/page", who("captain", true), None)
        .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn somebody_outside_the_department_reads_and_writes_nothing() {
    let h = Harness::new("outsider");
    let (status, body) = h
        .call(
            Method::GET,
            "/groups/dept-1/messages",
            who("vera", false),
            None,
        )
        .await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("not_member"))
    );
    let (status, body) = h.say("vera", "hello", "c-1").await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("not_member"))
    );
    assert!(h.letters("mira").await.is_empty() && h.letters("zed").await.is_empty());
    let (status, _) = h
        .call(
            Method::GET,
            "/groups/dept-9/messages",
            who("anna", false),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // A signed-in participant sees the same groups through the external address.
    let mut external = who("anna", false);
    external.external = true;
    let (status, list) = h.call(Method::GET, "/groups", external, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list["groups"][0]["id"], "crew");
    assert_eq!(list["groups"][1]["id"], "dept-1");
}

#[tokio::test]
async fn one_letter_per_agent_and_the_answer_comes_back_into_the_history() {
    let h = Harness::new("fanout");
    let (status, sent) = h.say("anna", "Status of the build?", "c-1").await;
    assert_eq!(status, StatusCode::ACCEPTED, "{sent}");
    assert_eq!(sent["pending"], json!(["mira", "zed"]));
    assert_eq!(sent["message"]["who"], "me");
    assert_eq!(h.letters("mira").await.len(), 1);
    assert_eq!(h.letters("zed").await.len(), 1);

    h.answer("mira", "Green since noon.").await;
    let page = h.history("boris").await;
    let lines = page["messages"].as_array().unwrap();
    assert_eq!(lines.len(), 2, "{page}");
    // For another member the person's line names its author; the agent's answer points at it.
    assert_eq!(lines[0]["who"], "person");
    assert_eq!(lines[0]["name"], "ANNA");
    assert_eq!(lines[1]["who"], "agent");
    assert_eq!(lines[1]["agentId"], "mira");
    assert_eq!(lines[1]["body"], "Green since noon.");
    assert_eq!(lines[1]["replyTo"], lines[0]["id"]);
    assert_eq!(
        page["waiting"],
        json!([{ "agentId": "zed", "replyTo": lines[0]["id"] }])
    );
    // The answer of an agent is not sent on: Zed got no letter from it.
    assert_eq!(h.letters("zed").await.len(), 1);
    // And a group letter is no part of the owner's direct talk with the agent.
    let (_, mailbox) = h
        .call(Method::GET, "/mira/page", who("captain", true), None)
        .await;
    assert!(
        mailbox["conversation"].as_array().is_none_or(Vec::is_empty),
        "{mailbox}"
    );
    // F08: a letter that waits shows nobody writing; a taken one does, until it is answered.
    assert_eq!(page["writing"], json!([]));
    h.call(
        Method::POST,
        "/zed/claim",
        who("captain", true),
        Some(json!({ "binding": binding() })),
    )
    .await;
    assert_eq!(h.history("boris").await["writing"], json!(["zed"]));
}

#[tokio::test]
async fn a_repeat_of_the_same_client_id_sends_nothing_again() {
    let h = Harness::new("repeat");
    let (first, a) = h.say("anna", "Once", "c-1").await;
    let (again, b) = h.say("anna", "Once", "c-1").await;
    assert_eq!((first, again), (StatusCode::ACCEPTED, StatusCode::OK));
    assert_eq!(a, b);
    assert_eq!(h.letters("mira").await.len(), 1);
    assert_eq!(
        h.history("anna").await["messages"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let (status, body) = h.say("anna", "Something else", "c-1").await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::CONFLICT, Some("client_id_reused"))
    );
}

#[tokio::test]
async fn on_pause_nothing_is_written_or_sent() {
    let h = Harness::new("pause");
    h.paused.store(1, Ordering::SeqCst);
    let (status, body) = h.say("anna", "Anyone?", "c-1").await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::LOCKED, Some("paused"))
    );
    h.paused.store(2, Ordering::SeqCst);
    assert!(h.letters("mira").await.is_empty());
    assert!(
        h.history("anna").await["messages"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn a_messenger_has_the_rights_of_the_linked_person_and_reads_by_cursor() {
    let h = Harness::new("telegram");
    // The owner sees a department he is no member of on the ship, so also through Telegram.
    let (status, body) = h
        .call(
            Method::POST,
            "/groups/dept-1/feed",
            who("captain", true),
            Some(json!({ "via": "telegram" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // Somebody outside it sees nothing there through a service either.
    let (status, body) = h
        .call(
            Method::POST,
            "/groups/dept-1/feed",
            who("vera", false),
            Some(json!({ "via": "slack" })),
        )
        .await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("not_member"))
    );
    // The common room is for every named person, through a service too.
    for person in ["vera", "boris"] {
        let (status, body) = h
            .call(
                Method::POST,
                "/groups/crew/feed",
                who(person, false),
                Some(json!({ "via": "slack" })),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }

    let (status, _) = h
        .call(
            Method::POST,
            "/groups/dept-1/messages",
            who("boris", false),
            Some(json!({ "text": "From the phone", "clientId": "tg-1", "via": "telegram" })),
        )
        .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let feed = |after: Option<&str>| {
        let mut body = json!({ "via": "telegram" });
        if let Some(after) = after {
            body["after"] = json!(after);
        }
        h.call(
            Method::POST,
            "/groups/dept-1/feed",
            who("boris", false),
            Some(body),
        )
    };
    let (_, first) = feed(None).await;
    let lines = first["messages"].as_array().unwrap();
    // Telegram gets every person with a name, never "me", and the line says where it came from.
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["who"], "person");
    assert_eq!(lines[0]["via"], "telegram");
    let cursor = first["cursor"].as_str().unwrap().to_owned();
    let (_, none) = feed(Some(&cursor)).await;
    assert_eq!(none["messages"], json!([]));
    assert_eq!(none["cursor"], json!(cursor));

    h.answer("mira", "Seen.").await;
    let (_, next) = feed(Some(&cursor)).await;
    assert_eq!(next["messages"].as_array().unwrap().len(), 1);
    assert_eq!(next["messages"][0]["agentId"], "mira");
    let (status, gone) = feed(Some("g-9999999999")).await;
    assert_eq!(
        (status, gone["code"].as_str()),
        (StatusCode::GONE, Some("cursor_gone"))
    );
}

#[tokio::test]
async fn a_line_of_an_outside_service_says_where_it_came_from() {
    let h = Harness::new("external-via");
    let post =
        |person: &'static str, owner: bool, client: &'static str, via: Option<&'static str>| {
            let mut body = json!({ "text": "hi", "clientId": client });
            if let Some(via) = via {
                body["via"] = json!(via);
            }
            h.call(
                Method::POST,
                "/groups/dept-1/messages",
                who(person, owner),
                Some(body),
            )
        };
    // A person of the department writes from Slack; the line says where it came from, in one spelling.
    let (status, body) = post("boris", false, "sl-4", Some("Slack")).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    assert_eq!(body["message"]["via"], "slack");
    // A source that is not a known service is still refused as before.
    let (status, body) = post("boris", false, "x-1", Some("email")).await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("invalid"))
    );
}

#[test]
fn the_group_ports_require_a_known_service_or_crew_source() {
    // The platform checks `allow` before the handler runs: what it refuses never reaches the roster check.
    let ports: Vec<_> = super::super::super::facts::FACTS
        .ports
        .iter()
        .filter(|p| matches!(p.sub, app_platform::facts::PortSub::Token { tail, .. } if tail == "/messages" || tail == "/feed"))
        .collect();
    assert_eq!(ports.len(), 2);
    for port in ports {
        let allow = port.allow.expect("a group port says who may call it");
        for via in ["telegram", "slack", "Slack", " TELEGRAM ", "crew"] {
            assert!(allow(&json!({ "via": via })), "{via:?}");
        }
        for body in [
            json!({}),
            json!({ "via": "email" }),
            json!({ "via": null }),
            json!({ "via": 1 }),
        ] {
            assert!(!allow(&body), "{body}");
        }
    }
}

#[test]
fn the_roster_is_what_the_departments_answer_and_nothing_else() {
    use app_platform::operations::OperationError;
    let answer = json!([{ "id": "d-1", "name": "Отдел", "leadId": "a-1", "agentIds": ["a-1", "a-2"], "personIds": ["p-1"] }]);
    let departments = roster_from(Ok(answer)).expect("a roster");
    assert_eq!(departments.len(), 1);
    assert_eq!(departments[0].lead_id.as_deref(), Some("a-1"));
    assert_eq!(departments[0].agent_ids, ["a-1", "a-2"]);
    assert_eq!(departments[0].person_ids, ["p-1"]);
    // An installation without departments has no department groups; any other failure or shape shows nothing and says so.
    assert_eq!(
        roster_from(Err(OperationError::UnknownOwner)),
        Ok(Vec::new())
    );
    assert_eq!(
        roster_from(Err(OperationError::Forbidden)),
        Err(StatusCode::SERVICE_UNAVAILABLE)
    );
    assert_eq!(
        roster_from(Ok(json!({ "departments": [] }))),
        Err(StatusCode::SERVICE_UNAVAILABLE)
    );
}

fn as_agent(id: &str) -> Access {
    Access {
        user: Some(app_platform::documents::crew_principal(id, id)),
        ..who(id, false)
    }
}

#[tokio::test]
async fn the_lounge_follows_the_active_crew_and_a_post_starts_no_turns() {
    let left = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let gone = left.clone();
    let h = Harness::custom("crew", |s| {
        s.with_groups(Sources::fixed(Vec::new(), crew()))
            .with_excluded(Arc::new(move |id| {
                id == "mira" && gone.load(Ordering::SeqCst)
            }))
    });
    let path = "/groups/crew/messages";
    let post = json!({"text":"Done at abc123","via":"crew","clientId":"done-1"});
    let (status, line) = h
        .call(Method::POST, path, as_agent("mira"), Some(post.clone()))
        .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{line}");
    assert_eq!(line["message"]["agentId"], "mira");
    assert_eq!(line["pending"], json!([]));
    let (status, repeat) = h
        .call(Method::POST, path, as_agent("mira"), Some(post.clone()))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(line, repeat);
    for id in ["mira", "zed"] {
        assert!(h.state.load_doc(id).await.unwrap().meta.is_empty());
    }
    let (_, feed) = h
        .call(
            Method::POST,
            "/groups/crew/feed",
            as_agent("zed"),
            Some(json!({"via":"crew"})),
        )
        .await;
    let (_, page) = h.call(Method::GET, path, who("guest", false), None).await;
    assert_eq!(feed["messages"], page["messages"]);
    assert_eq!(feed["messages"][0]["body"], "Done at abc123");
    // The client cannot choose another author. A note of a person with no name is for every agent.
    let fake = json!({"text":"Not my line", "clientId":"p1", "agentId":"mira"});
    let (status, own) = h
        .call(Method::POST, path, who("captain", true), Some(fake))
        .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(own["message"]["who"], "me");
    assert_eq!(own["pending"], json!(["mira", "zed"]));
    left.store(true, Ordering::SeqCst);
    let (_, list) = h
        .call(Method::GET, "/groups", who("anna", false), None)
        .await;
    assert_eq!(
        list["groups"],
        json!([{"id":"crew","name":"Crew lounge","members":["zed"]}])
    );
    assert_eq!(
        h.call(Method::POST, path, as_agent("mira"), Some(post))
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        h.call(Method::GET, path, as_agent("anna"), None).await.0,
        StatusCode::FORBIDDEN
    );
    let other = Harness::new("other-crew");
    assert_eq!(
        other.call(Method::GET, path, as_agent("zed"), None).await.1["messages"],
        json!([])
    );
}

#[tokio::test]
async fn a_selection_and_department_make_one_independent_conversation() {
    let h = Harness::new("created");
    let create = json!({"name":"Flight", "members":["zed"], "departmentIds":["dept-1"]});
    let (status, room) = h
        .call(Method::POST, "/groups", who("anna", false), Some(create))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{room}");
    assert_eq!(room["members"], json!(["mira", "zed"]));
    let id = room["id"].as_str().unwrap();
    assert!(id.starts_with("room-"));
    let path = format!("/groups/{id}/messages");
    let line = json!({"text":"Result", "clientId":"from-agent", "via":"crew"});
    assert_eq!(
        h.call(Method::POST, &path, as_agent("zed"), Some(line))
            .await
            .1["pending"],
        json!([])
    );
    assert_eq!(
        h.call(Method::GET, &path, who("boris", false), None)
            .await
            .1["messages"][0]["body"],
        "Result"
    );
    assert_eq!(
        h.call(Method::GET, &path, who("vera", false), None).await.0,
        StatusCode::FORBIDDEN
    );
    let (_, list) = h
        .call(Method::GET, "/groups", who("anna", false), None)
        .await;
    assert_eq!(list["groups"][1], room);
    let (_, posted) = h
        .call(
            Method::POST,
            &path,
            who("anna", false),
            Some(json!({"text":"Discuss","clientId":"from-person"})),
        )
        .await;
    assert_eq!(posted["pending"], json!(["mira", "zed"]));
}

#[tokio::test]
async fn a_direct_turn_can_share_one_separate_public_result_without_another_model_call() {
    let h = Harness::new("share-turn");
    let owner = || who("captain", true);
    let post = |agent: &str| json!({"id":format!("turn-{agent}"),"text":"Private question","binding":binding()});
    let claim = || json!({"binding":binding()});
    h.call(Method::POST, "/mira/send", owner(), Some(post("mira")))
        .await;
    let (_, first) = h
        .call(Method::POST, "/mira/claim", owner(), Some(claim()))
        .await;
    let turn = &first["batch"];
    assert!(
        turn["crewContext"]
            .as_str()
            .unwrap()
            .contains("commands.md")
    );
    assert_eq!(turn["letters"][0]["text"], "Private question");

    let answer = json!({"action":"crew","reply":"Only for captain","text":"Build ready · abc123"});
    let done =
        json!({"claimId":turn["claimId"],"binding":binding(),"responseText":answer.to_string()});
    let (status, result) = h
        .call(Method::POST, "/mira/complete", owner(), Some(done.clone()))
        .await;
    assert_eq!(status, StatusCode::OK, "{result}");
    assert_eq!(result["responseText"], "Only for captain");
    let _ = h
        .call(Method::POST, "/mira/complete", owner(), Some(done))
        .await;

    let mut page = Value::Null;
    for _ in 0..500 {
        page = h
            .call(Method::GET, "/groups/crew/messages", owner(), None)
            .await
            .1;
        if page["messages"].as_array().is_some_and(|m| !m.is_empty()) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert_eq!(page["messages"].as_array().unwrap().len(), 1);
    assert_eq!(page["messages"][0]["agentId"], "mira");
    assert_eq!(page["messages"][0]["body"], "Build ready · abc123");
    assert!(!page.to_string().contains("Private question"));
    assert!(!page.to_string().contains("Only for captain"));
    assert!(h.state.load_doc("zed").await.unwrap().meta.is_empty());

    h.call(Method::POST, "/zed/send", owner(), Some(post("zed")))
        .await;
    let (_, second) = h
        .call(Method::POST, "/zed/claim", owner(), Some(claim()))
        .await;
    let hint = second["batch"]["crewContext"].as_str().unwrap();
    assert!(hint.contains("Build ready · abc123"));
    assert!(!hint.contains("Only for captain"));
}

#[tokio::test]
async fn a_crew_answer_without_one_of_its_fields_is_used_as_it_is_and_not_asked_again() {
    let h = Harness::new("crew-fields");
    let owner = || who("captain", true);
    let act = |field: &str, said: &str| json!({"action":"crew", field: said}).to_string();
    let cases = [
        (act("text", "Only the line"), "Only the line"),
        (format!("Words.\n{}", act("text", "A line")), "Words."),
        (
            format!("Words.\n{}", act("reply", "A reply")),
            "Words.\n\nA reply",
        ),
        (act("reply", "Only a reply"), "Only a reply"),
        ("A stray \u{1b}sign".to_owned(), "A stray sign"),
    ];
    for (at, (answer, kept)) in cases.iter().enumerate() {
        let post = json!({"id":format!("t{at}"),"text":"Question","binding":binding()});
        h.call(Method::POST, "/mira/send", owner(), Some(post))
            .await;
        let claim = json!({"binding":binding()});
        let (_, turn) = h
            .call(Method::POST, "/mira/claim", owner(), Some(claim))
            .await;
        let done =
            json!({"claimId":turn["batch"]["claimId"],"binding":binding(),"responseText":answer});
        let (status, result) = h
            .call(Method::POST, "/mira/complete", owner(), Some(done))
            .await;
        assert_eq!(status, StatusCode::OK, "{answer}: {result}");
        let said = result["responseText"].as_str().unwrap();
        assert!(said.starts_with(kept), "{answer}: {said}");
    }
}

#[tokio::test]
async fn every_block_an_answer_ends_with_is_carried_out_and_none_is_shown() {
    let h = Harness::new("two-blocks");
    let owner = || who("captain", true);
    let post = json!({"id":"t","text":"Question","binding":binding()});
    h.call(Method::POST, "/mira/send", owner(), Some(post))
        .await;
    let claim = json!({"binding":binding()});
    let (_, turn) = h
        .call(Method::POST, "/mira/claim", owner(), Some(claim))
        .await;
    let ask = json!({"action":"direct","to":"zed","text":"Ready?"});
    let note = json!({"action":"crew","text":"A note"});
    let answer = format!("Words.\n\n```json\n{ask}\n```\n```json\n{note}\n```");
    let done =
        json!({"claimId":turn["batch"]["claimId"],"binding":binding(),"responseText":answer});
    let (status, result) = h
        .call(Method::POST, "/mira/complete", owner(), Some(done))
        .await;
    assert_eq!(status, StatusCode::OK, "{result}");
    assert_eq!(result["responseText"], "Words.\n\n@zed: Ready?");
    let (mut lounge, mut asked) = (Value::Null, false);
    for _ in 0..500 {
        lounge = h
            .call(Method::GET, "/groups/crew/messages", owner(), None)
            .await
            .1;
        asked = !h.state.load_doc("zed").await.unwrap().meta.is_empty();
        if asked && lounge.to_string().contains("A note") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert!(asked && lounge.to_string().contains("A note"), "{lounge}");
}

#[tokio::test]
async fn lounge_members_can_address_one_agent_and_see_only_the_public_answer() {
    let h = Harness::new("crew-mention");
    let path = "/groups/crew/messages";
    let mut member = who("anna", false);
    member.external = true;
    let question = json!({"text":"Как дела, @MIRA?","clientId":"ask-mira"});
    let (status, sent) = h.call(Method::POST, path, member, Some(question)).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{sent}");
    assert_eq!(sent["pending"], json!(["mira"]));
    assert!(h.state.load_doc("zed").await.unwrap().meta.is_empty());
    let result = json!({"action":"crew","reply":"private answer","text":"Public result"});
    h.answer("mira", &result.to_string()).await;
    let (_, group) = h.call(Method::GET, path, who("boris", false), None).await;
    assert_eq!(group["messages"][0]["personId"], "anna");
    assert_eq!(group["messages"][1]["body"], "Public result");
    assert_eq!(group["messages"][1]["replyTo"], sent["message"]["id"]);
    assert!(!group.to_string().contains("private answer"));
}

#[test]
fn lounge_mentions_are_unambiguous_and_a_plain_message_is_for_every_agent() {
    let mut people = crew();
    let ids = vec!["mira".to_owned(), "zed".to_owned()];
    let select = |message: &str, members: &[String], team: &Value| {
        super::roster::addressed(message, members, team)
    };
    assert_eq!(select("Что нового?", &ids[..1], &people), ["mira"]);
    assert_eq!(select("всем привет", &ids, &people), ["mira", "zed"]);
    assert!(select("@unknown привет", &ids[..1], &people).is_empty());
    assert!(select("user@zed.com @mirage", &ids, &people).is_empty());
    people["members"][0]["name"] = json!("Лара Ли");
    assert_eq!(select("@лара ли, привет! @mira", &ids, &people), ["mira"]);
    people["members"][1]["name"] = json!("Лара Ли");
    assert!(select("@Лара Ли", &ids, &people).is_empty());
    assert_eq!(select("@все, сбор", &ids, &people), ids);
    let agents = super::roster::named("@все, сбор", &ids, &people, false);
    assert_eq!(
        agents,
        Some(Vec::new()),
        "an answer to a colleague calls nobody by «@все»"
    );
}

#[tokio::test]
async fn an_answer_to_a_colleague_wakes_only_the_asker_even_with_everyone_named() {
    let h = Harness::custom("colleague-all", |state| {
        let mut people = crew();
        let eva = json!({ "id": "eva", "kind": "agent", "name": "Eva", "subscriptionId": "sub-1" });
        people["members"].as_array_mut().unwrap().push(eva);
        let mut dept = ops();
        dept.agent_ids.push("eva".into());
        state.with_groups(Sources::fixed(vec![dept], people))
    });
    h.say("anna", "@Mira проверь маршрут", "c-1").await;
    h.answer("mira", "@Zed, посчитай топливо").await;
    h.history("anna").await;
    h.answer("zed", "@все, топлива хватит").await;
    h.history("anna").await;
    assert_eq!(h.letters("mira").await.len(), 2);
    assert!(h.letters("eva").await.is_empty());
}

#[tokio::test]
async fn an_agent_asks_a_colleague_by_name_and_the_answer_comes_back_only_to_the_asker() {
    let h = Harness::new("colleague");
    h.say("anna", "@Mira проверь маршрут", "c-1").await;
    assert!(h.letters("zed").await.is_empty());
    // An answer may name more files than a person's letter takes.
    let file = format!("\n[[hh-file:{}:5:image/png:a.png]]", "0".repeat(32));
    let ask = format!("@Zed, посчитай топливо{}", file.repeat(5));
    h.answer("mira", &ask).await;
    h.history("anna").await;
    assert_eq!(h.letters("zed").await.len(), 1);
    assert_eq!(
        h.letters("mira").await.len(),
        1,
        "the asker is not woken by their own line"
    );
    h.answer("zed", "Топлива хватит. @Mira").await;
    h.history("anna").await;
    h.history("anna").await;
    assert_eq!(
        h.letters("mira").await.len(),
        2,
        "the answer goes back once"
    );
    assert_eq!(h.letters("zed").await.len(), 1, "and wakes nobody else");
    h.answer("mira", "Спасибо").await;
    let page = h.history("anna").await;
    assert_eq!(
        page["waiting"],
        json!([]),
        "a line without a name wakes nobody: {page}"
    );
    assert_eq!(page["messages"].as_array().unwrap().len(), 4, "{page}");
}

#[tokio::test]
async fn a_chain_between_agents_goes_on_past_five_steps() {
    let h = Harness::custom("chain", |s| {
        let mut three = crew();
        let kai = json!({ "id": "kai", "kind": "agent", "name": "Kai", "subscriptionId": "sub-1" });
        three["members"].as_array_mut().unwrap().push(kai);
        let mut dept = ops();
        dept.agent_ids.push("kai".into());
        s.with_groups(Sources::fixed(vec![dept], three))
    });
    h.say("anna", "@Mira начни", "c-1").await;
    for colleague in ["zed", "kai"] {
        h.answer("mira", &format!("@{colleague} посчитай")).await;
        h.history("anna").await;
        h.answer(colleague, "Готово").await;
        h.history("anna").await;
    }
    h.answer("mira", "@Zed и ещё").await;
    h.history("anna").await;
    assert_eq!(h.letters("zed").await.len(), 2);
    assert_eq!(h.letters("kai").await.len(), 1);
}

#[tokio::test]
async fn ten_agents_called_together_take_eleven_turns_and_stop() {
    let ids: Vec<String> = (0..10).map(|n| format!("a{n}")).collect();
    let h = Harness::custom("ten", |s| {
        let members: Vec<Value> = ids
            .iter()
            .map(|id| json!({ "id": id, "kind": "agent", "name": id, "subscriptionId": "sub-1" }))
            .collect();
        let team = json!({ "members": members, "subscriptions": crew()["subscriptions"] });
        let mut dept = ops();
        dept.lead_id = None;
        dept.agent_ids = ids.clone();
        s.with_groups(Sources::fixed(vec![dept], team))
    });
    h.say("anna", "@a0 начни", "c-1").await;
    h.answer("a0", "@все, сбор").await;
    h.history("anna").await;
    for id in &ids[1..] {
        h.answer(id, "принято").await;
        h.history("anna").await;
    }
    h.answer("a0", "Всем спасибо").await;
    let page = h.history("anna").await;
    assert_eq!(page["waiting"], json!([]), "{page}");
    // The person's line and eleven turns: the call, nine answers and the asker's word on them.
    assert_eq!(page["messages"].as_array().unwrap().len(), 12, "{page}");
    for id in &ids[1..] {
        assert_eq!(h.letters(id).await.len(), 1, "{id}");
    }
}

#[tokio::test]
async fn two_agents_talk_privately_and_the_answer_goes_back_without_thanks() {
    let h = Harness::new("private-talk");
    let owner = || who("captain", true);
    let send = json!({"id":"t-1","text":"Спроси Zed о топливе","binding":binding()});
    h.call(Method::POST, "/mira/send", owner(), Some(send))
        .await;
    let ask = r#"{"action":"direct","to":"Zed","text":"Сколько топлива?"}"#;
    h.answer("mira", ask).await;
    assert_eq!(h.mail("zed", "direct:mira", 1).await, 1);
    h.answer("zed", "Хватит").await;
    assert_eq!(h.mail("mira", "direct:zed", 1).await, 1);
    let body = Some(json!({ "binding": binding() }));
    let (_, claimed) = h.call(Method::POST, "/mira/claim", owner(), body).await;
    let told = claimed["batch"]["crewContext"].as_str().unwrap();
    assert!(told.contains("commands.md"), "{told}");
    let claim = claimed["batch"]["claimId"].clone();
    let long = format!("Топлива хватит.{}", "а".repeat(20_000));
    let done = json!({"claimId":claim,"binding":binding(),"responseText":long});
    h.call(Method::POST, "/mira/complete", owner(), Some(done))
        .await;
    for _ in 0..200 {
        tokio::task::yield_now().await;
    }
    assert_eq!(h.mail("zed", "direct:mira", 1).await, 1);
    let (_, page) = h
        .call(Method::GET, "/groups/crew/messages", owner(), None)
        .await;
    assert_eq!(page["messages"], json!([]), "their talk stays theirs");
    // Who asked reads the conclusion where they asked.
    let (_, page) = h.call(Method::GET, "/mira/page", owner(), None).await;
    let talk = &page["conversation"];
    assert_eq!(talk.as_array().unwrap().len(), 3, "{page}");
    assert_eq!(talk[2]["role"], "assistant");
    let said = talk[2]["text"].as_str().unwrap();
    assert!(said.starts_with("Топлива хватит."), "a message of its own");
    assert_eq!(said.chars().count(), long.chars().count(), "whole");

    let ask = json!({"id":"t-2","text":"Спроси кока","binding":binding()});
    h.call(Method::POST, "/mira/send", owner(), Some(ask)).await;
    h.answer(
        "mira",
        r#"{"action":"direct","to":"Cook","text":"Есть суп?"}"#,
    )
    .await;
    assert_eq!(
        h.mail("mira", "direct:mira", 1).await,
        1,
        "told it did not leave"
    );
}

/// The words that come back from a colleague are no copy of a started plan: a newer plan stays on the card.
#[tokio::test]
async fn a_word_back_from_a_colleague_leaves_a_newer_plan_open() {
    let h = Harness::custom("plan-said", |mut s| {
        // What was said later is later: the order of the plans goes by the clock.
        let clock = AtomicU64::new(1_000_000);
        s.clock = Arc::new(move || clock.fetch_add(1, Ordering::SeqCst));
        s.hiring = Arc::new(|input| {
            let text = input["text"].as_str().unwrap_or_default();
            match input["do"].as_str() {
                Some("said") if text.starts_with('A') => json!({ "text": text, "plan": "{}" }),
                Some("said") if text == "B" => json!({ "text": "B", "plan": "[]" }),
                Some("said") if text == "GO" => json!({ "text": "Go", "go": true }),
                _ => json!({}),
            }
        });
        s.with_groups(Sources::fixed(vec![ops()], crew()))
    });
    let owner = || who("captain", true);
    let mut ask = "A\n".to_owned();
    ask += r#"{"action":"direct","to":"Zed","text":"Fuel?"}"#;
    for (id, answer) in [("t-1", ask.as_str()), ("t-2", "GO"), ("t-3", "B")] {
        let send = json!({ "id": id, "text": "Word", "binding": binding() });
        h.call(Method::POST, "/mira/send", owner(), Some(send))
            .await;
        h.answer("mira", answer).await;
    }
    assert_eq!(h.mail("zed", "direct:mira", 1).await, 1);
    h.answer("zed", "Enough").await;
    assert_eq!(h.mail("mira", "direct:zed", 1).await, 1);
    h.answer("mira", "Zed says enough").await;
    let (_, body) = h.call(Method::GET, "/summary", owner(), None).await;
    assert_eq!(body["plan"]["block"], "[]", "{body}");
}

#[tokio::test]
async fn an_agent_writes_to_several_and_the_one_asked_asks_further() {
    let h = Harness::custom("further", |s| {
        let mut three = crew();
        let kai = json!({ "id": "kai", "kind": "agent", "name": "Kai", "subscriptionId": "sub-1" });
        three["members"].as_array_mut().unwrap().push(kai);
        let mut dept = ops();
        dept.agent_ids.push("kai".into());
        s.with_groups(Sources::fixed(vec![dept], three))
    });
    let send = json!({"id":"t-1","text":"Узнай у всех","binding":binding()});
    h.call(Method::POST, "/mira/send", who("captain", true), Some(send))
        .await;
    h.answer(
        "mira",
        r#"{"action":"direct","to":["Zed","Kai"],"text":"Как дела?"}"#,
    )
    .await;
    assert_eq!(h.mail("zed", "direct:mira", 1).await, 1);
    assert_eq!(h.mail("kai", "direct:mira", 1).await, 1);
    h.answer(
        "zed",
        r#"{"action":"direct","to":"Kai","text":"Где журнал?"}"#,
    )
    .await;
    assert_eq!(h.mail("kai", "direct:zed", 1).await, 1);
    assert_eq!(
        h.mail("mira", "direct:zed", 1).await,
        1,
        "who asked is told"
    );
}

#[tokio::test]
async fn an_agent_writes_to_a_person_with_direct_and_it_lies_in_their_chat() {
    let h = Harness::custom("to-person", |mut s| {
        let seats = app_platform::documents::CrewSnapshot {
            members: crew()["members"].as_array().unwrap().clone(),
            subscriptions: crew()["subscriptions"].as_array().unwrap().clone(),
            locale: None,
        };
        s.seats = std::sync::Arc::new(move || Some(seats.clone()));
        s.with_groups(Sources::fixed(vec![ops()], crew()))
    });
    let send = json!({"id":"t-1","text":"Ask Anna","binding":binding()});
    h.call(Method::POST, "/mira/send", who("captain", true), Some(send))
        .await;
    h.answer(
        "mira",
        r#"{"action":"direct","to":"Anna","text":"Sign the paper"}"#,
    )
    .await;
    assert_eq!(h.mail("mira", "direct:anna", 1).await, 1);
}

#[tokio::test]
async fn several_names_in_one_string_are_several_letters_with_the_file() {
    let h = Harness::custom("by-commas", |s| {
        let mut three = crew();
        let kai = json!({ "id": "kai", "kind": "agent", "name": "Kai", "subscriptionId": "sub-1" });
        three["members"].as_array_mut().unwrap().push(kai);
        let mut dept = ops();
        dept.agent_ids.push("kai".into());
        s.with_groups(Sources::fixed(vec![dept], three))
            .with_media(|_, _, _| {
                let id = "0123456789abcdef0123456789abcdef";
                Ok(json!({ "id": id, "size": 5, "type": "image/png", "name": "a.png" }))
            })
    });
    let send = json!({"id":"t-1","text":"Узнай у всех","binding":binding()});
    h.call(Method::POST, "/mira/send", who("captain", true), Some(send))
        .await;
    h.answer(
        "mira",
        r#"{"action":"direct","to":"Zed, Kai","text":"Как дела?","files":["a.png"]}"#,
    )
    .await;
    for agent in ["zed", "kai"] {
        assert_eq!(h.mail(agent, "direct:mira", 1).await, 1, "{agent}");
        let body = Some(json!({ "binding": binding() }));
        let path = format!("/{agent}/claim");
        let (_, claimed) = h
            .call(Method::POST, &path, who("captain", true), body)
            .await;
        assert!(claimed.to_string().contains("[[hh-file:"), "{claimed}");
    }
}

/// An agent that works before it writes to a colleague says a few words and ends with the command: the command is
/// carried out, and the captain reads the words and what the command says, never its JSON.
#[tokio::test]
async fn an_action_after_words_is_carried_out() {
    let h = Harness::custom("after-words", |s| {
        s.with_groups(Sources::fixed(vec![ops()], crew()))
            .with_media(|_, _, _| {
                let id = "0123456789abcdef0123456789abcdef";
                Ok(json!({ "id": id, "size": 5, "type": "image/png", "name": "a.png" }))
            })
    });
    let acts = [
        (
            json!({"action":"direct","to":"Zed","text":"Take it","files":["a.png"]}),
            "@Zed: Take it",
        ),
        (json!({"action":"captain","text":"Come"}), "Come"),
        (
            json!({"action":"crew","reply":"Ready","text":"News"}),
            "Ready",
        ),
        (
            json!({"action":"crew_vote","target":"zed","round":0,"decision":"keep","text":"Keep"}),
            "Keep",
        ),
    ];
    for (n, (act, said)) in acts.into_iter().enumerate() {
        let send = json!({"id":format!("t-{n}"),"text":"Go","binding":binding()});
        h.call(Method::POST, "/mira/send", who("captain", true), Some(send))
            .await;
        h.answer("mira", &format!("Checked.\n\nDone.\n\n{act}"))
            .await;
        let (_, page) = h
            .call(Method::GET, "/mira/page", who("captain", true), None)
            .await;
        let talk = page["conversation"].as_array().unwrap();
        let read = format!("Checked.\n\nDone.\n\n{said}");
        assert!(talk.iter().any(|line| line["text"] == read), "{page}");
        let json = talk
            .iter()
            .any(|line| line["text"].as_str().is_some_and(|t| t.contains('{')));
        assert!(!json, "{page}");
    }
    assert_eq!(h.mail("zed", "direct:mira", 1).await, 1);
    let body = Some(json!({ "binding": binding() }));
    let (_, claimed) = h
        .call(Method::POST, "/zed/claim", who("captain", true), body)
        .await;
    let claimed = claimed.to_string();
    assert!(
        claimed.contains("[[hh-file:") && !claimed.contains("Checked."),
        "{claimed}"
    );
}

#[tokio::test]
async fn a_letter_too_long_to_go_says_to_send_a_file() {
    let h = Harness::custom("long-letter", |s| {
        s.with_groups(Sources::fixed(vec![ops()], crew()))
    });
    let send = json!({"id":"t-1","text":"Отправь отчёт","binding":binding()});
    h.call(Method::POST, "/mira/send", who("captain", true), Some(send))
        .await;
    let long =
        json!({"action":"direct","to":"Zed","text":format!("{}КОНЕЦ", "x".repeat(17 * 1024))});
    h.answer("mira", &long.to_string()).await;
    assert_eq!(h.mail("zed", "direct:mira", 1).await, 1);
    let (_, page) = h
        .call(Method::GET, "/mira/page", who("captain", true), None)
        .await;
    let talk = page["conversation"].to_string();
    assert!(
        talk.contains("КОНЕЦ"),
        "the sender's line keeps the whole: {page}"
    );
}

#[tokio::test]
async fn a_long_note_reaches_the_lounge_whole() {
    let h = Harness::custom("long-note", |s| {
        s.with_groups(Sources::fixed(vec![ops()], crew()))
    });
    let send = json!({"id":"t-1","text":"Поделись","binding":binding()});
    h.call(Method::POST, "/mira/send", who("captain", true), Some(send))
        .await;
    let note = format!("{}КОНЕЦ", "x".repeat(17 * 1024));
    let long = json!({"action":"crew","reply":"Готово","text":note});
    h.answer("mira", &long.to_string()).await;
    let mut page = Value::Null;
    for _ in 0..500 {
        let path = "/groups/crew/messages";
        page = h
            .call(Method::GET, path, who("captain", true), None)
            .await
            .1;
        if page["messages"].to_string().contains("КОНЕЦ") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert!(page["messages"].to_string().contains("КОНЕЦ"), "{page}");
}

/// F93: a turn on a task may ask a colleague; the task's letter stays unanswered until the work that
/// follows their answer is done, and that work's answer is its own.
#[tokio::test]
async fn a_task_turn_asks_a_colleague_and_finishes_with_the_answer() {
    let h = Harness::custom("task-asks", |mut s| {
        let team = crew();
        let seats = app_platform::documents::CrewSnapshot {
            members: team["members"].as_array().unwrap().clone(),
            subscriptions: team["subscriptions"].as_array().unwrap().clone(),
            locale: None,
        };
        s.seats = std::sync::Arc::new(move || Some(seats.clone()));
        s
    });
    let port = |op: &str, input: Value| {
        let me = app_platform::documents::crew_principal("task-turns", "Task turns");
        super::super::port::on_own_thread(&h.state, &me, op, &input).unwrap()
    };
    let asked = || json!({"agent": "mira", "requestIds": ["wk-1"]});
    let task = json!({"id": "t-1", "turn": "work"});
    port(
        "send",
        json!({"agent": "mira", "id": "wk-1", "text": "Count the fuel", "task": task}),
    );
    h.answer(
        "mira",
        r#"{"action":"direct","to":"Zed","text":"Where is the log?"}"#,
    )
    .await;
    assert_eq!(h.mail("zed", "direct:mira", 1).await, 1);
    assert_eq!(
        port("answer", asked()),
        json!({"answers": [{"state": "waiting"}]})
    );
    h.answer("zed", "In the hold").await;
    assert_eq!(h.mail("mira", "direct:zed", 1).await, 1);
    let owner = who("captain", true);
    let body = Some(json!({ "binding": binding() }));
    let (_, claimed) = h
        .call(Method::POST, "/mira/claim", owner.clone(), body)
        .await;
    let letter = claimed["batch"]["letters"][0]["text"].as_str().unwrap();
    assert!(
        letter.contains("Count the fuel") && letter.contains("Zed: In the hold"),
        "{letter}"
    );
    let doc = h.state.load_doc("mira").await.unwrap();
    let id = claimed["batch"]["letters"][0]["id"].as_str().unwrap();
    let box_of = doc.load_mailbox().unwrap().chronological_letters();
    let task = box_of.into_iter().find(|l| l.id == id).unwrap().task;
    assert_eq!(task.unwrap()["id"], "t-1", "the turn is still the task's");
    let claim = claimed["batch"]["claimId"].clone();
    let done = json!({"claimId": claim, "binding": binding(), "responseText": "40 tons"});
    h.call(Method::POST, "/mira/complete", owner, Some(done))
        .await;
    assert_eq!(
        port("answer", asked()),
        json!({"answers": [{"state": "completed", "text": "40 tons"}]})
    );
}

/// An answer with nothing said wakes nobody who holds nothing for it.
#[tokio::test]
async fn a_silent_answer_to_a_colleague_sends_nothing_back() {
    let h = Harness::new("colleague-silent");
    h.say("anna", "@Mira проверь маршрут", "c-1").await;
    h.answer(
        "mira",
        r#"{"action":"direct","to":"Zed","text":"Посчитай топливо"}"#,
    )
    .await;
    h.mail("zed", "direct:mira", 1).await;
    h.answer("zed", r#"{"action":"silent"}"#).await;
    h.history("anna").await;
    assert_eq!(h.letters("mira").await.len(), 1, "only the person's line");
}

/// Only silence is kept back: what a colleague did by a block alone still comes to who asked.
#[tokio::test]
async fn an_answer_of_a_block_alone_reaches_the_asker() {
    let h = Harness::new("colleague-block");
    h.say("anna", "@Mira проверь маршрут", "c-1").await;
    h.answer(
        "mira",
        r#"{"action":"direct","to":"Zed","text":"Добавь задачу"}"#,
    )
    .await;
    h.mail("zed", "direct:mira", 1).await;
    h.answer("zed", r#"{"action":"tasks","add":[{"title":"Fuel"}]}"#)
        .await;
    assert_eq!(h.mail("mira", "direct:zed", 1).await, 1);
}

/// A task that waits for the colleague's answer hears that none came.
#[tokio::test]
async fn a_silent_answer_reaches_the_task_that_waits_for_it() {
    let h = Harness::custom("task-silent", |mut s| {
        let team = crew();
        let seats = app_platform::documents::CrewSnapshot {
            members: team["members"].as_array().unwrap().clone(),
            subscriptions: team["subscriptions"].as_array().unwrap().clone(),
            locale: None,
        };
        s.seats = std::sync::Arc::new(move || Some(seats.clone()));
        s
    });
    let me = app_platform::documents::crew_principal("task-turns", "Task turns");
    let letter = json!({"agent": "mira", "id": "wk-1", "text": "Count the fuel", "task": {"id": "t-1", "turn": "work"}});
    super::super::port::on_own_thread(&h.state, &me, "send", &letter).unwrap();
    h.answer(
        "mira",
        r#"{"action":"direct","to":"Zed","text":"Where is the log?"}"#,
    )
    .await;
    h.mail("zed", "direct:mira", 1).await;
    h.answer("zed", r#"{"action":"silent"}"#).await;
    assert_eq!(h.mail("mira", "direct:zed", 1).await, 1);
    let body = Some(json!({ "binding": binding() }));
    let (_, claimed) = h
        .call(Method::POST, "/mira/claim", who("captain", true), body)
        .await;
    let claimed = claimed.to_string();
    assert!(claimed.contains("No answer came."), "{claimed}");
}

/// F93: two tasks that ask one colleague are two questions with two answers, and a question that is
/// taken off comes back to who asked: no task is left waiting.
#[tokio::test]
async fn questions_of_two_tasks_go_apart_and_a_dropped_one_is_told() {
    let h = Harness::custom("two-asks", |mut s| {
        let team = crew();
        let seats = app_platform::documents::CrewSnapshot {
            members: team["members"].as_array().unwrap().clone(),
            subscriptions: team["subscriptions"].as_array().unwrap().clone(),
            locale: None,
        };
        s.seats = std::sync::Arc::new(move || Some(seats.clone()));
        s
    });
    let port = |who: &str, op: &str, input: Value| {
        let me = app_platform::documents::crew_principal(who, who);
        super::super::port::on_own_thread(&h.state, &me, op, &input).unwrap()
    };
    let ask = r#"{"action":"direct","to":"Zed","text":"Where is the log?"}"#;
    for (id, task) in [("wk-1", "t-1"), ("wk-2", "t-2")] {
        let task = json!({"id": task, "turn": "work"});
        let letter = json!({"agent": "mira", "id": id, "text": id, "task": task});
        port("task-turns", "send", letter);
        h.answer("mira", ask).await;
    }
    assert_eq!(h.mail("zed", "direct:mira", 2).await, 2);
    let owner = who("captain", true);
    let body = Some(json!({ "binding": binding() }));
    let (_, claimed) = h.call(Method::POST, "/zed/claim", owner, body).await;
    let letters = claimed["batch"]["letters"].as_array().unwrap();
    assert_eq!(letters.len(), 1, "{claimed}");
    let other = {
        let doc = h.state.load_doc("zed").await.unwrap();
        let taken = letters[0]["id"].as_str().unwrap();
        let waiting = doc.meta.keys().find(|id| *id != taken).unwrap();
        waiting.clone()
    };
    port("operations", "drop", json!({"agent": "zed", "id": other}));
    assert_eq!(h.mail("mira", "direct:mira", 1).await, 1);
}

#[tokio::test]
async fn a_letter_that_did_not_leave_comes_back_without_a_cause() {
    let h = Harness::new("undelivered");
    let owner = || who("captain", true);
    let send = json!({ "id": "c-1", "text": "Ask", "binding": binding() });
    h.call(Method::POST, "/mira/send", owner(), Some(send))
        .await;
    h.answer(
        "mira",
        r#"{"action":"direct","to":"Nobody","text":"Fuel?"}"#,
    )
    .await;
    assert_eq!(h.mail("mira", "direct:mira", 1).await, 1);
    let body = Some(json!({ "binding": binding() }));
    let (_, claimed) = h.call(Method::POST, "/mira/claim", owner(), body).await;
    let back = claimed["batch"]["letters"][0]["text"].as_str().unwrap();
    assert!(back.ends_with("not delivered."), "{claimed}");
}

#[tokio::test]
async fn a_published_line_with_a_name_is_a_letter_and_the_group_tells_how_to_ask() {
    let h = Harness::new("publish-ask");
    let path = "/groups/dept-1/messages";
    let line = json!({"text":"@Zed посмотри отчёт","clientId":"pub-1","via":"crew"});
    let (status, sent) = h
        .call(Method::POST, path, as_agent("mira"), Some(line))
        .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{sent}");
    assert_eq!(sent["pending"], json!(["zed"]));
    // Reading the group sends what still has to leave.
    h.history("anna").await;
    let owner = who("captain", true);
    let body = Some(json!({ "binding": binding() }));
    let (_, claimed) = h.call(Method::POST, "/zed/claim", owner, body).await;
    assert_eq!(
        claimed["batch"]["letters"][0]["sender"]["id"], "mira",
        "{claimed}"
    );
    let told = claimed["batch"]["crewContext"].as_str().unwrap();
    assert!(told.contains("Colleagues in this chat: Mira."), "{told}");
}

#[tokio::test]
async fn an_order_an_agent_answers_a_department_with_is_not_shown_to_the_group() {
    let h = Harness::new("dept-order");
    let (status, sent) = h.say("anna", "Hire a cook", "c-1").await;
    assert_eq!(status, StatusCode::ACCEPTED, "{sent}");
    h.answer(
        "mira",
        r#"{"action":"hire","role":"Cook","subscriptionId":"sub-1"}"#,
    )
    .await;
    let page = h.history("boris").await;
    assert_eq!(page["messages"].as_array().unwrap().len(), 1, "{page}");
}

#[tokio::test]
async fn a_turn_of_the_first_officer_is_one_persons_word_and_its_answer_names_the_member() {
    let h = Harness::custom("asker", |mut state| {
        state.hiring = Arc::new(|input| match input["do"].as_str() {
            Some("asker") => json!({ "note": format!("word of {}", input["asker"]) }),
            _ => json!({}),
        });
        state
    });
    h.say("anna", "Hire a tester.", "c-1").await;
    h.say("boris", "Hire a writer.", "c-2").await;
    for member in ["anna", "boris"] {
        let (status, claimed) = h
            .call(
                Method::POST,
                "/mira/claim",
                who("captain", true),
                Some(json!({ "binding": binding() })),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{claimed}");
        let batch = &claimed["batch"];
        assert_eq!(batch["letters"].as_array().unwrap().len(), 1, "{batch}");
        let note = format!("word of \"{member}\"");
        assert!(
            batch["crewContext"].as_str().unwrap().contains(&note),
            "{batch}"
        );
        let done =
            json!({ "claimId": batch["claimId"], "responseText": "Ok.", "binding": binding() });
        let (status, done) = h
            .call(
                Method::POST,
                "/mira/complete",
                who("captain", true),
                Some(done),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{done}");
    }
    let owed = h.state.answers_owed("mira").await;
    let askers: Vec<&str> = owed.iter().filter_map(|o| o["asker"].as_str()).collect();
    assert_eq!(askers, ["anna", "boris"]);
}

static HEARING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

async fn claim_of_mira(h: &Harness) -> Value {
    let body = json!({ "binding": binding() });
    h.call(
        Method::POST,
        "/mira/claim",
        who("captain", true),
        Some(body),
    )
    .await
    .1
}

/// message-media with one recording in its queue: the file `aaa…`.
fn hearing_one(_: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    if op == "attach" {
        let files: Vec<Value> = input["files"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|f| json!({ "id": f["id"], "size": 3, "type": "audio/ogg", "name": "v.ogg" }))
            .collect();
        return Ok(json!({ "outcome": "attached", "files": files, "taken": [] }));
    }
    let named = |ids: &Vec<Value>| ids.iter().any(|id| *id == "a".repeat(32));
    let asked = input["ids"].as_array().is_none_or(named);
    Ok(json!({ "hearing": asked && HEARING.load(Ordering::SeqCst) }))
}

#[tokio::test]
async fn a_letter_with_a_voice_message_waits_until_it_was_heard() {
    let h = Harness::custom("voice", |mut state| {
        state.media = hearing_one;
        state
    });
    // Direct letters of two conversations of mira.
    let send = |id: &str, scope: &str, text: String| {
        let body = json!({ "id": id, "scope": scope, "text": text, "binding": binding() });
        h.call(Method::POST, "/mira/send", who("captain", true), Some(body))
    };
    let voice = |id: &str| format!("[[hh-file:{}:3:audio/ogg:v.ogg]]", id.repeat(32));
    send("c-1", "direct:anna", voice("a")).await;
    send("c-2", "direct:anna", "and then this".to_owned()).await;
    send("c-3", "direct:boris", voice("b")).await;
    // Nothing of boris is being recognized: his letter waits for nobody else's.
    let other = claim_of_mira(&h).await;
    let letters = other["batch"]["letters"].as_array().map(Vec::len);
    assert_eq!(letters, Some(1), "{other}");
    assert_eq!(other["batch"]["requestId"], "c-3", "{other}");
    let done = json!({
        "claimId": other["batch"]["claimId"], "responseText": "Ok.", "binding": binding()
    });
    let (status, done) = h
        .call(
            Method::POST,
            "/mira/complete",
            who("captain", true),
            Some(done),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{done}");
    let held = claim_of_mira(&h).await;
    assert_eq!(held["batch"], Value::Null, "{held}");
    HEARING.store(false, Ordering::SeqCst);
    let given = claim_of_mira(&h).await;
    let letters = given["batch"]["letters"].as_array().map(Vec::len);
    assert_eq!(letters, Some(2), "{given}");
}

async fn unread(h: &Harness, person: &str) -> Value {
    // The history is read first: that settles what the agents have answered.
    let history = "/groups/dept-1/messages";
    h.call(Method::GET, history, who("anna", false), None).await;
    let (status, out) = h
        .call(Method::GET, "/summary", who(person, false), None)
        .await;
    assert_eq!(status, StatusCode::OK, "{out}");
    out["unreadBy"]["group:dept-1"].clone()
}

async fn read_through(h: &Harness, person: &str, through: &str) -> (StatusCode, Value) {
    let body = json!({ "conversation": "group:dept-1", "through": through });
    h.call(
        Method::POST,
        "/read-through",
        who(person, false),
        Some(body),
    )
    .await
}

#[tokio::test]
async fn a_group_counts_what_others_said_and_each_person_reads_for_themselves() {
    let h = Harness::new("unread");
    h.say("anna", "Hello @Mira", "c-1").await;
    h.answer("mira", "Aye").await;
    // Anna's own line is not news to her.
    assert_eq!(unread(&h, "anna").await, json!(1));
    assert_eq!(unread(&h, "boris").await, json!(2));
    // Vera is not in this group.
    assert_eq!(unread(&h, "vera").await, Value::Null);
    let (status, _) = read_through(&h, "vera", "g-0000000002").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, out) = read_through(&h, "boris", "g-0000000002").await;
    assert_eq!((status, &out["unread"]), (StatusCode::OK, &json!(0)));
    assert_eq!(unread(&h, "boris").await, Value::Null);
    assert_eq!(unread(&h, "anna").await, json!(1));
    // Never backwards.
    read_through(&h, "boris", "g-0000000001").await;
    assert_eq!(unread(&h, "boris").await, Value::Null);
    let (status, out) = read_through(&h, "boris", "g-0000000099").await;
    assert_eq!(
        (status, &out["code"]),
        (StatusCode::BAD_REQUEST, &json!("bad_through"))
    );
}

#[tokio::test]
async fn an_excluded_agents_lines_are_not_counted() {
    let gone = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = gone.clone();
    let h = Harness::custom("unread-excluded", |state| {
        state.with_excluded(Arc::new(move |id| {
            id == "mira" && flag.load(Ordering::SeqCst)
        }))
    });
    h.say("anna", "Hello @Mira", "c-1").await;
    h.answer("mira", "Aye").await;
    assert_eq!(unread(&h, "boris").await, json!(2));
    gone.store(true, Ordering::SeqCst);
    assert_eq!(unread(&h, "boris").await, json!(1));
}

#[tokio::test]
async fn what_was_said_before_groups_were_counted_is_read() {
    let h = Harness::new("unread-old");
    let since = json!({ "sinceMs": 2_000_000 });
    h.state
        .store
        .write_json("inbox/read-epoch-groups.json", &since)
        .unwrap();
    h.say("anna", "Hello @Mira", "c-1").await;
    h.answer("mira", "Aye").await;
    assert_eq!(unread(&h, "boris").await, Value::Null);
}

#[tokio::test]
async fn an_agent_that_stays_silent_adds_no_line_and_is_told_it_may() {
    let h = Harness::new("crew-silent");
    let path = "/groups/crew/messages";
    let question = json!({"text":"@MIRA hi","clientId":"hi-mira"});
    let (status, sent) = h
        .call(Method::POST, path, who("anna", false), Some(question))
        .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{sent}");
    h.answer("mira", r#"{"action":"silent"}"#).await;
    let (_, group) = h.call(Method::GET, path, who("anna", false), None).await;
    assert_eq!(group["messages"].as_array().unwrap().len(), 1, "{group}");
    assert_eq!(group["waiting"], json!([]));
}

/// A vote the crew did not take leaves no word for the lounge: no line, and nothing unread.
#[tokio::test]
async fn an_answer_with_no_word_for_the_group_adds_no_line() {
    let h = Harness::new("wordless");
    let path = "/groups/crew/messages";
    let question = json!({"text":"@MIRA your vote?","clientId":"vote-mira"});
    let (status, sent) = h
        .call(Method::POST, path, who("anna", false), Some(question))
        .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{sent}");
    h.answer(
        "mira",
        r#"{"action":"crew_vote","target":"eng","round":0,"decision":"exclude","text":"Idle"}"#,
    )
    .await;
    let (_, group) = h.call(Method::GET, path, who("anna", false), None).await;
    assert_eq!(group["messages"].as_array().unwrap().len(), 1, "{group}");
    assert_eq!(group["waiting"], json!([]));
    let (_, out) = h
        .call(Method::GET, "/summary", who("anna", false), None)
        .await;
    assert_eq!(out["unreadBy"]["group:crew"], Value::Null, "{out}");
}

/// The answer of the server was lost and the crew changed before the repeat: still one line, one letter.
#[tokio::test]
async fn a_repeat_after_the_crew_changed_is_the_same_message() {
    let of = |agents: &[&str]| {
        let mut dept = ops();
        dept.agent_ids = agents.iter().map(|id| (*id).to_owned()).collect();
        Sources::fixed(vec![dept], crew())
    };
    let mut h = Harness::custom("repeat-crew", |s| s.with_groups(of(&["zed"])));
    let (first, a) = h.say("anna", "Ready?", "c-1").await;
    h.app = router_with_state(h.state.clone().with_groups(of(&[])));
    let (again, b) = h.say("anna", "Ready?", "c-1").await;
    assert_eq!(
        (first, again),
        (StatusCode::ACCEPTED, StatusCode::OK),
        "{b}"
    );
    assert_eq!(a["message"]["id"], b["message"]["id"]);
    assert_eq!(h.letters("mira").await.len(), 1);
}

/// What a person asked in a group is answered there, once, with its files: the words to the captain of that turn
/// are not said again in the lounge, and those of a later talk with a colleague follow the person to the group.
#[tokio::test]
async fn words_to_the_captain_go_where_the_person_asked() {
    let h = Harness::custom("asked-there", |s| {
        s.with_groups(Sources::fixed(vec![ops()], crew()))
            .with_media(|_, _, _| {
                let id = "0123456789abcdef0123456789abcdef";
                Ok(json!({ "id": id, "size": 5, "type": "image/png", "name": "a.png" }))
            })
    });
    h.say("anna", "@Mira three headings, please", "c-1").await;
    h.mail("mira", "group:dept-1", 1).await;
    h.answer("mira", r#"{"action":"captain","text":"Which page?"}"#)
        .await;
    h.say("anna", "@Mira the first page", "c-2").await;
    h.mail("mira", "group:dept-1", 2).await;
    h.answer(
        "mira",
        r#"{"action":"direct","to":"Zed","text":"Check it"}"#,
    )
    .await;
    h.mail("zed", "direct:mira", 1).await;
    h.answer("zed", "Fine").await;
    h.mail("mira", "direct:zed", 1).await;
    h.answer(
        "mira",
        r#"{"action":"captain","text":"Here it is","files":["a.png"]}"#,
    )
    .await;
    let mut group = String::new();
    for _ in 0..500 {
        group = h.history("anna").await["messages"].to_string();
        if group.contains("Here it is") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert!(group.contains("Here it is\\n[[hh-file:"), "{group}");
    assert_eq!(group.matches("Which page?").count(), 1, "{group}");
    let path = "/groups/crew/messages";
    let (_, lounge) = h.call(Method::GET, path, who("captain", true), None).await;
    let lounge = lounge["messages"].to_string();
    assert!(
        !lounge.contains("Which page?") && !lounge.contains("Here it is"),
        "{lounge}"
    );
}

/// A file sent to the captain without a word goes under its name: nobody loses it.
#[tokio::test]
async fn a_file_to_the_captain_goes_without_words_too() {
    let h = Harness::custom("file-alone", |s| {
        s.with_groups(Sources::fixed(vec![ops()], crew()))
            .with_media(|_, _, _| {
                let id = "0123456789abcdef0123456789abcdef";
                Ok(json!({ "id": id, "size": 5, "type": "image/png", "name": "a.png" }))
            })
    });
    h.say("anna", "@Mira the picture, please", "c-1").await;
    h.mail("mira", "group:dept-1", 1).await;
    h.answer("mira", r#"{"action":"captain","files":["a.png"]}"#)
        .await;
    let mut group = String::new();
    for _ in 0..500 {
        group = h.history("anna").await["messages"].to_string();
        if group.contains("hh-file") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert!(group.contains("a.png\\n[[hh-file:"), "{group}");
}

/// A private question is answered in private with its files, whatever is written in a group meanwhile.
#[tokio::test]
async fn a_private_answer_stays_private_and_keeps_its_files() {
    let h = Harness::custom("private-answer", |s| {
        s.with_groups(Sources::fixed(vec![ops()], crew()))
            .with_media(|_, _, _| {
                let id = "0123456789abcdef0123456789abcdef";
                Ok(json!({ "id": id, "size": 5, "type": "image/png", "name": "a.png" }))
            })
    });
    let send = json!({"id":"t-1","text":"Ask Zed, tell me only","binding":binding()});
    h.call(Method::POST, "/mira/send", who("captain", true), Some(send))
        .await;
    h.answer(
        "mira",
        r#"{"action":"captain","text":"Here","files":["a.png"]}"#,
    )
    .await;
    let send = json!({"id":"t-2","text":"And ask him","binding":binding()});
    h.call(Method::POST, "/mira/send", who("captain", true), Some(send))
        .await;
    h.answer(
        "mira",
        r#"{"action":"direct","to":"Zed","text":"How much?"}"#,
    )
    .await;
    h.mail("zed", "direct:mira", 1).await;
    h.say("anna", "@Mira hello all", "c-1").await;
    h.mail("mira", "group:dept-1", 1).await;
    h.answer("mira", "Hello").await;
    h.answer("zed", "Ten").await;
    h.mail("mira", "direct:zed", 1).await;
    h.answer("mira", r#"{"action":"captain","text":"It is ten"}"#)
        .await;
    let (_, page) = h
        .call(Method::GET, "/mira/page", who("captain", true), None)
        .await;
    let talk = page["conversation"].to_string();
    assert!(talk.contains("Here\\n[[hh-file:"), "{talk}");
    assert!(talk.contains("It is ten"), "{talk}");
    let group = h.history("anna").await["messages"].to_string();
    assert!(!group.contains("It is ten"), "{group}");
}

/// The report of a task answers no group, however long ago somebody wrote in one.
#[tokio::test]
async fn a_task_report_does_not_go_into_an_old_group() {
    let h = Harness::custom("task-report", |mut s| {
        let team = crew();
        let seats = app_platform::documents::CrewSnapshot {
            members: team["members"].as_array().unwrap().clone(),
            subscriptions: team["subscriptions"].as_array().unwrap().clone(),
            locale: None,
        };
        s.seats = std::sync::Arc::new(move || Some(seats.clone()));
        s.with_groups(Sources::fixed(vec![ops()], team))
    });
    h.say("anna", "@Mira hello", "c-1").await;
    h.mail("mira", "group:dept-1", 1).await;
    h.answer("mira", "Hello").await;
    let task = json!({ "id": "t-1", "turn": "work" });
    let letter = json!({ "agent": "mira", "id": "w-1", "text": "Do it", "task": task });
    let tasks = app_platform::documents::crew_principal("task-turns", "Tasks");
    super::super::port::run(&h.state, &tasks, "send", &letter)
        .await
        .unwrap();
    h.answer("mira", r#"{"action":"captain","text":"The report"}"#)
        .await;
    let group = h.history("anna").await["messages"].to_string();
    assert!(!group.contains("The report"), "{group}");
}

/// A colleague who answers with a vote alone is heard: who asked gets the vote, not that nothing came.
#[tokio::test]
async fn a_vote_alone_is_what_the_colleague_answered() {
    let h = Harness::custom("answer-votes", |s| {
        s.with_groups(Sources::fixed(vec![ops()], crew()))
    });
    h.say("anna", "@Zed two sentences, please", "c-1").await;
    h.mail("zed", "group:dept-1", 1).await;
    h.answer("zed", r#"{"action":"direct","to":"Mira","text":"Vote"}"#)
        .await;
    h.mail("mira", "direct:zed", 1).await;
    let vote =
        r#"{"action":"crew_vote","target":"eng","round":0,"decision":"exclude","text":"Idle"}"#;
    h.answer("mira", vote).await;
    h.mail("zed", "direct:mira", 1).await;
    let body = Some(json!({ "binding": binding() }));
    let (_, claimed) = h
        .call(Method::POST, "/zed/claim", who("captain", true), body)
        .await;
    let claimed = claimed.to_string();
    assert!(claimed.contains("I voted exclude: Idle"), "{claimed}");
}

/// A colleague's word "send it" is answered with words to the person: they reach the group, and who asked hears
/// that they went, so they ask no second time.
#[tokio::test]
async fn words_to_the_captain_from_an_answer_to_a_colleague_reach_the_group() {
    let h = Harness::custom("answer-sends", |s| {
        s.with_groups(Sources::fixed(vec![ops()], crew()))
    });
    h.say("anna", "@Zed two sentences, please", "c-1").await;
    h.mail("zed", "group:dept-1", 1).await;
    h.answer("zed", r#"{"action":"direct","to":"Mira","text":"Send it"}"#)
        .await;
    h.mail("mira", "direct:zed", 1).await;
    let answer = "Number 42.\n{\"action\":\"captain\",\"text\":\"Two sentences\"}";
    h.answer("mira", answer).await;
    let mut group = String::new();
    for _ in 0..500 {
        group = h.history("anna").await["messages"].to_string();
        if group.contains("Two sentences") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert!(group.contains("Two sentences"), "{group}");
    h.mail("zed", "direct:mira", 1).await;
    let body = Some(json!({ "binding": binding() }));
    let (_, claimed) = h
        .call(Method::POST, "/zed/claim", who("captain", true), body)
        .await;
    let claimed = claimed.to_string();
    assert!(
        claimed.contains("Number 42.") && claimed.contains("I told the captain: Two sentences"),
        "{claimed}"
    );
}

/// A colleague outside the department, whom the captain never wrote to, answers a question that began there and
/// writes to the captain: the words and the file are unread in the captain's talk with them, not before the
/// department or the whole crew.
#[tokio::test]
async fn words_from_outside_the_department_stay_with_the_captain() {
    let h = Harness::custom("outsider", |s| {
        let mut three = crew();
        let kai = json!({ "id": "kai", "kind": "agent", "name": "Kai", "subscriptionId": "sub-1" });
        let members = three["members"].as_array_mut().unwrap();
        members.push(kai);
        members.push(json!({ "id": "captain", "kind": "human", "name": "Captain" }));
        let seats = app_platform::documents::CrewSnapshot {
            members: members.clone(),
            subscriptions: three["subscriptions"].as_array().unwrap().clone(),
            locale: None,
        };
        let mut s = s;
        s.seats = std::sync::Arc::new(move || Some(seats.clone()));
        s.with_groups(Sources::fixed(vec![ops()], three))
            .with_media(|_, _, _| {
                let id = "0123456789abcdef0123456789abcdef";
                Ok(json!({ "id": id, "size": 5, "type": "image/png", "name": "a.png" }))
            })
    });
    h.say("anna", "@Mira what is the price", "c-1").await;
    h.mail("mira", "group:dept-1", 1).await;
    h.answer("mira", r#"{"action":"direct","to":"Kai","text":"Price?"}"#)
        .await;
    h.mail("kai", "direct:mira", 1).await;
    h.answer(
        "kai",
        r#"{"action":"captain","text":"For you only","files":["a.png"]}"#,
    )
    .await;
    // The letter back to who asked leaves after anything said in a group.
    h.mail("mira", "direct:kai", 1).await;
    let (_, page) = h
        .call(Method::GET, "/kai/page", who("captain", true), None)
        .await;
    let talk = page["conversation"].to_string();
    assert!(talk.contains("For you only\\n[[hh-file:"), "{talk}");
    let (_, summary) = h
        .call(Method::GET, "/summary", who("captain", true), None)
        .await;
    assert_eq!(summary["unreadBy"]["kai"], json!(1), "{summary}");
    let group = h.history("anna").await["messages"].to_string();
    assert!(!group.contains("For you only"), "{group}");
    let path = "/groups/crew/messages";
    let (_, lounge) = h.call(Method::GET, path, who("captain", true), None).await;
    let lounge = lounge["messages"].to_string();
    assert!(!lounge.contains("For you only"), "{lounge}");
}

#[test]
fn where_a_department_works_is_for_its_head_or_the_first_officer_to_say() {
    let rows = [ops()];
    assert_eq!(
        super::headed(&rows, " ops ", "mira", false),
        Ok("dept-1".into())
    );
    assert_eq!(
        super::headed(&rows, "Ops", "lev", true),
        Ok("dept-1".into())
    );
    assert!(super::headed(&rows, "Ops", "zed", false).is_err());
    // As the departments compare their names.
    let yo = [Department {
        id: "d2".into(),
        name: "Учёт".into(),
        ..Department::default()
    }];
    assert_eq!(super::headed(&yo, "учет", "lev", true), Ok("d2".to_owned()));
    assert!(super::headed(&rows, "Design", "mira", true).is_err());
}

/// Mira is Anna's own agent; a file says into which talk it was passed.
fn of_a_member(tag: &str) -> Harness {
    Harness::custom(tag, |mut s| {
        let mut team = crew();
        let captain = json!({ "id": "captain", "kind": "human", "name": "Captain" });
        team["members"].as_array_mut().unwrap().push(captain);
        team["subscriptions"][0]["ownerId"] = json!("anna");
        let seats = app_platform::documents::CrewSnapshot {
            members: team["members"].as_array().unwrap().clone(),
            subscriptions: team["subscriptions"].as_array().unwrap().clone(),
            locale: None,
        };
        s.seats = Arc::new(move || Some(seats.clone()));
        s.with_groups(Sources::fixed(vec![ops()], team))
            .with_media(|_, _, input| {
                let id = "0123456789abcdef0123456789abcdef";
                Ok(json!({ "id": id, "size": 5, "type": "image/png", "name": input["thread"] }))
            })
    })
}

impl Harness {
    async fn write(&self, agent: &str, person: &str, id: &str) {
        let send = Some(json!({ "id": id, "text": "Go", "binding": binding() }));
        let path = format!("/{agent}/send");
        let owner = person == "captain";
        let (status, sent) = self
            .call(Method::POST, &path, who(person, owner), send)
            .await;
        assert_eq!(status, StatusCode::CREATED, "{sent}");
    }

    /// Everything said to one person in their own talk with the agent.
    async fn said_to(&self, agent: &str, person: &str) -> String {
        let doc = self.state.load_doc(agent).await.unwrap();
        let scope = format!("direct:{person}");
        let theirs = doc.meta.values().filter(|m| m.scope == scope);
        theirs.filter_map(|m| m.response_text.clone()).collect()
    }
}

/// A member's agent has words for the captain: they lie in the captain's talk, whoever wrote to it last.
#[tokio::test]
async fn words_to_the_captain_do_not_stop_at_a_member() {
    let h = of_a_member("members-agent");
    h.write("mira", "anna", "a-1").await;
    h.answer("mira", r#"{"action":"captain","text":"First"}"#)
        .await;
    h.mail("mira", "direct:captain", 1).await;
    assert!(h.said_to("mira", "captain").await.contains("First"));
    h.write("mira", "captain", "c-1").await;
    h.answer("mira", "Hello").await;
    h.write("mira", "anna", "a-2").await;
    let answer = "Good day\n{\"action\":\"captain\",\"text\":\"Her remarks\"}";
    h.answer("mira", answer).await;
    assert!(h.said_to("mira", "captain").await.contains("Her remarks"));
    let to_anna = h.said_to("mira", "anna").await;
    assert!(
        to_anna.contains("Good day") && !to_anna.contains("Her remarks"),
        "{to_anna}"
    );
    // Nor when the words to her stand in a block of their own.
    let direct = json!({ "action": "direct", "to": "anna", "text": "Your page is ready" });
    let crew = json!({ "action": "crew", "reply": "Your page is ready" });
    for (id, block) in [("a-3", direct), ("a-4", crew)] {
        h.write("mira", "anna", id).await;
        let answer = format!("{{\"action\":\"captain\",\"text\":\"Her pay\"}}\n{block}");
        h.answer("mira", &answer).await;
        assert!(h.said_to("mira", "captain").await.contains("Her pay"));
        let to_anna = h.said_to("mira", "anna").await;
        assert!(
            to_anna.contains("Your page is ready") && !to_anna.contains("Her pay"),
            "{to_anna}"
        );
    }
    let task = json!({ "id": "t-1", "turn": "work" });
    let letter = json!({ "agent": "mira", "id": "w-1", "text": "Do it", "task": task });
    let tasks = app_platform::documents::crew_principal("task-turns", "Tasks");
    super::super::port::run(&h.state, &tasks, "send", &letter)
        .await
        .unwrap();
    h.answer("mira", r#"{"action":"captain","text":"Second"}"#)
        .await;
    assert!(h.said_to("mira", "captain").await.contains("Second"));
    assert!(!h.said_to("mira", "anna").await.contains("Second"));
}

/// The officer's words on a letter of the board reach the captain, whatever signs are in them and whatever acts
/// stand beside them.
#[tokio::test]
async fn the_officers_words_to_the_board_reach_the_captain_beside_an_act_too() {
    let h = of_a_member("officer-words");
    h.write("mira", "captain", "c-1").await;
    h.answer("mira", "Hello").await;
    let act = r#"{"action":"direct","to":"Zed","text":"Hurry up"}"#;
    for (id, answer, words) in [
        (
            "b-1",
            "The hull {two decks} is ready".to_owned(),
            "two decks",
        ),
        (
            "b-2",
            format!("The paint is late.\n{act}"),
            "The paint is late.",
        ),
        (
            "b-3",
            format!("{act}\nThe crane is free."),
            "The crane is free.",
        ),
    ] {
        let letter = json!({ "agent": "mira", "id": id, "text": "Look at the board" });
        let tasks = app_platform::documents::crew_principal("task-turns", "Tasks");
        super::super::port::run(&h.state, &tasks, "send", &letter)
            .await
            .unwrap();
        h.answer("mira", &answer).await;
        let said = h.said_to("mira", "captain").await;
        assert_eq!(said.matches(words).count(), 1, "{said}");
        assert!(!said.contains("Hurry up"), "{said}");
    }
}

/// A person reads their talk with an agent: the file of a message lies there.
#[tokio::test]
async fn a_message_to_a_person_is_put_where_they_read_it() {
    let h = of_a_member("to-person");
    h.write("mira", "captain", "c-1").await;
    let to_anna = r#"{"action":"direct","to":"Anna","text":"Report","files":["a.png"]}"#;
    h.answer("mira", to_anna).await;
    h.mail("mira", "direct:anna", 1).await;
    let said = h.said_to("mira", "anna").await;
    assert!(
        said.contains("Report") && said.contains("direct:mira"),
        "{said}"
    );
}

/// A message to who asked is the answer itself, with its file: they read it once.
#[tokio::test]
async fn a_message_to_who_asked_is_not_said_twice() {
    let h = of_a_member("to-asker");
    for (person, name) in [("captain", "Captain"), ("anna", "Anna")] {
        h.write("mira", person, person).await;
        let page =
            json!({ "action": "direct", "to": name, "text": "The new page", "files": ["a.png"] });
        h.answer("mira", &format!("Ready.\n{page}")).await;
        let said = h.said_to("mira", person).await;
        assert!(said.starts_with("Ready.") && !said.contains('@'), "{said}");
        assert_eq!(said.matches("The new page").count(), 1, "{said}");
        assert_eq!(said.matches("[[hh-file:").count(), 1, "{said}");
    }
}

/// An update waits for what an answer sends, not only for the turn: a letter cut there is lost, a task is put twice.
#[tokio::test]
async fn the_server_does_not_leave_while_an_answer_is_sent_out() {
    let h = Harness::custom("settling", |s| {
        s.with_groups(Sources::fixed(vec![ops()], crew()))
            .with_media(|_, _, _| {
                let id = "0123456789abcdef0123456789abcdef";
                let name = format!("{} run", app_platform::activity::running());
                let file = json!({ "id": id, "size": 5, "type": "image/png", "name": name });
                let mut out = file.clone();
                // The lounge binds the file to its line.
                out["files"] = json!([file]);
                out["outcome"] = json!("attached");
                Ok(out)
            })
    });
    for (id, act) in [("t-1", "captain"), ("t-2", "crew")] {
        h.write("mira", "captain", id).await;
        let act = json!({ "action": act, "text": "Look", "reply": "Look", "files": ["a.png"] });
        h.answer("mira", &act.to_string()).await;
    }
    let mut lounge = String::new();
    for _ in 0..500 {
        let path = "/groups/crew/messages";
        let (_, page) = h.call(Method::GET, path, who("captain", true), None).await;
        lounge = page["messages"].to_string();
        if lounge.contains(" run") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    let mine = h.said_to("mira", "captain").await;
    for said in [mine, lounge] {
        assert!(said.contains(" run") && !said.contains(":0 run"), "{said}");
    }
}

/// One turn answered two messages of a group: one line, and its file is passed on once.
#[tokio::test]
async fn an_answer_with_a_file_to_two_messages_is_one_line_with_one_file() {
    static PASSED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let h = Harness::custom("file-batch", |s| {
        s.with_groups(Sources::fixed(vec![ops()], crew()))
            .with_media(|_, _, _| {
                let n = PASSED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Ok(json!({ "id": format!("{n:032x}"), "size": 5, "type": "image/png", "name": "a.png" }))
            })
    });
    for client in ["c-1", "c-2"] {
        let (status, sent) = h.say("anna", "Show it", client).await;
        assert_eq!(status, StatusCode::ACCEPTED, "{sent}");
    }
    let file = json!({ "id": "f".repeat(32), "size": 5, "type": "image/png", "name": "a.png" });
    let line = app_platform::ports::incoming::line(&file).unwrap();
    h.answer("mira", &format!("Here.\n{line}")).await;
    let page = h.history("boris").await;
    let lines = page["messages"].as_array().unwrap();
    let said: Vec<_> = lines.iter().filter(|l| l["who"] == "agent").collect();
    assert_eq!(said.len(), 1, "{page}");
    assert_eq!(said[0]["replyTo"], lines[1]["id"], "it answers the last");
    assert_eq!(PASSED.load(std::sync::atomic::Ordering::SeqCst), 1);
}
