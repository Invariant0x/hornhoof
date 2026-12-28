//! F72: durable delivery, binding checks, cancellation and recovery.

use super::off_tab_worker::{
    self, DispatchRunner, OffTabRunner, batch_request_id, binding_from_agent, bindings_match,
};
use super::tests::{Harness, TempDir, binding_a, make_access, owner_access};
use super::*;
use app_core::access::Principal;
use app_platform::documents::CrewSnapshot;
use app_platform::ports::incoming::trailing;
use app_platform::work::{
    AgentBinding, ChatRole, ChatTurn, DeliveryError, Dispatch, Line, TaskReply,
};
use axum::http::Method;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use tokio::sync::Notify;

pub(super) struct TestFixture {
    pub(super) state: InboxState,
    harness: Harness,
    pause_epoch: Arc<AtomicU64>,
    excluded: Arc<Mutex<HashSet<String>>>,
}

impl TestFixture {
    pub(super) fn new(tag: &str) -> Self {
        let tmp = TempDir::new(tag);
        let now = Arc::new(AtomicU64::new(1_000_000));
        let pause_epoch = Arc::new(AtomicU64::new(0));
        let excluded: Arc<Mutex<HashSet<String>>> = Arc::default();
        let (clk, pep, exc) = (now.clone(), pause_epoch.clone(), excluded.clone());
        let state = InboxState::with_pause(
            Store::new(tmp.0.clone(), 64 * 1024 * 1024),
            Arc::new(move || clk.load(Ordering::SeqCst)),
            Arc::new(move || pep.load(Ordering::SeqCst)),
        )
        .with_excluded(Arc::new(move |id| exc.lock().unwrap().contains(id)));
        let app = router_with_state(state.clone());
        Self {
            state,
            harness: Harness { tmp, app, now },
            pause_epoch,
            excluded,
        }
    }
    /// Where the boxes are written.
    pub(super) fn boxes(&self) -> std::path::PathBuf {
        self.harness.tmp.0.join("inbox")
    }
    pub(super) fn advance(&self, ms: u64) {
        self.harness.now.fetch_add(ms, Ordering::SeqCst);
    }
    pub(super) fn exclude(&self, excluded: bool) {
        let mut all = self.excluded.lock().unwrap();
        all.clear();
        all.extend(excluded.then(|| "mira".to_owned()));
    }
    pub(super) fn set_pause(&self, epoch: u64) {
        self.pause_epoch.store(epoch, Ordering::SeqCst);
    }
    /// Only what is on disk survives.
    /// The routes read the state anew; the process is the same one.
    pub(super) fn restart_app(&mut self) {
        self.harness.app = router_with_state(self.state.clone());
    }
    pub(super) fn restart(&mut self) {
        self.state.locks = Arc::default();
        self.state.off_tab = Arc::default();
        self.state.started_ms = self.state.now();
        self.harness.app = router_with_state(self.state.clone());
    }
    /// The crew the server reads when a letter is written.
    pub(super) fn set_crew(&mut self, members: Vec<Value>, subscriptions: Vec<Value>) {
        let crew = CrewSnapshot {
            members,
            subscriptions,
            locale: None,
        };
        self.state.seats = Arc::new(move || Some(crew.clone()));
        self.harness.app = router_with_state(self.state.clone());
    }
    pub(super) async fn call(
        &self,
        m: Method,
        uri: &str,
        access: Option<Access>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        self.harness.call(m, uri, access, body).await
    }
    pub(super) async fn send_plain(
        &self,
        agent: &str,
        id: &str,
        text: &str,
        binding: Value,
    ) -> String {
        let b = json!({ "id": id, "text": text, "source": "captain", "scope": "direct:captain", "binding": binding });
        let (st, v) = self
            .call(
                Method::POST,
                &format!("/{agent}/send"),
                Some(owner_access()),
                Some(b),
            )
            .await;
        assert_eq!(st, StatusCode::CREATED, "{v}");
        v["letter"]["id"].as_str().unwrap().into()
    }
    pub(super) async fn letter(&self, agent: &str, id: &str) -> Value {
        self.call(
            Method::GET,
            &format!("/{agent}/letter/{id}"),
            Some(owner_access()),
            None,
        )
        .await
        .1
    }
    pub(super) async fn page(&self, agent: &str, qs: &str) -> Value {
        self.call(
            Method::GET,
            &format!("/{agent}/page{qs}"),
            Some(owner_access()),
            None,
        )
        .await
        .1
    }
    pub(super) async fn claim(
        &self,
        agent: &str,
        binding: Value,
        holder: &str,
    ) -> (StatusCode, Value) {
        let b = json!({ "binding": binding, "holder": holder });
        self.call(
            Method::POST,
            &format!("/{agent}/claim"),
            Some(owner_access()),
            Some(b),
        )
        .await
    }
}

pub(super) fn binding_b() -> Value {
    json!({ "subscriptionId": "sub-1", "profileId": "prof-2", "machineId": "local" })
}

fn parse_binding(v: &Value) -> Binding {
    serde_json::from_value(v.clone()).unwrap()
}

type ResFut = Pin<Box<dyn Future<Output = Result<String, DeliveryError>> + Send>>;
type RunFn = dyn Fn(String, String) -> ResFut + Send + Sync;

pub(super) struct MockRunner {
    bindings: Mutex<HashMap<String, Binding>>,
    calls: AtomicUsize,
    pub(super) contexts: Mutex<Vec<String>>,
    recorded: Mutex<Vec<(String, Vec<ChatTurn>, String)>>,
    handler: Arc<RunFn>,
}

impl MockRunner {
    pub(super) fn new(
        pairs: &[(&str, Value)],
        f: impl Fn(String, String) -> ResFut + Send + Sync + 'static,
    ) -> Arc<Self> {
        let map = pairs
            .iter()
            .map(|(k, v)| ((*k).into(), parse_binding(v)))
            .collect();
        Arc::new(Self {
            bindings: Mutex::new(map),
            calls: 0.into(),
            contexts: Mutex::default(),
            recorded: Mutex::default(),
            handler: Arc::new(f),
        })
    }
    fn set(&self, agent: &str, b: Value) {
        self.bindings
            .lock()
            .unwrap()
            .insert(agent.into(), parse_binding(&b));
    }
    pub(super) fn count(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
    pub(super) fn request(&self, call: usize) -> String {
        self.rec()[call].0.clone()
    }
    fn rec(&self) -> Vec<(String, Vec<ChatTurn>, String)> {
        self.recorded.lock().unwrap().clone()
    }
}

impl OffTabRunner for MockRunner {
    fn current_binding<'a>(
        &'a self,
        id: &'a str,
    ) -> Pin<Box<dyn Future<Output = Option<Binding>> + Send + 'a>> {
        let b = self.bindings.lock().unwrap().get(id).cloned();
        Box::pin(async move { b })
    }
    fn deliver<'a>(
        &'a self,
        id: &'a str,
        _: &'a Binding,
        t: &'a str,
        h: &'a [ChatTurn],
        r: &'a str,
        context: &'a str,
        line: Line<'a>,
    ) -> Pin<Box<dyn Future<Output = Result<TaskReply, DeliveryError>> + Send + 'a>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.contexts.lock().unwrap().push(context.into());
        self.recorded
            .lock()
            .unwrap()
            .push((r.into(), h.to_vec(), t.into()));
        let (id, t) = (id.to_owned(), t.to_owned());
        // A turn on a task hands in what names it.
        let hand_in = line.task().map(|task| json!({ "task": task }));
        Box::pin(async move {
            let text = (self.handler)(id, t).await?;
            Ok(TaskReply { text, hand_in })
        })
    }
}

fn as_user(id: &str, owner: bool, external: bool) -> Access {
    make_access(
        Some(Principal {
            id: id.into(),
            name: id.into(),
            email: "u@t".into(),
            owner,
        }),
        external,
    )
}

pub(super) fn silent_runner(binding: Value) -> Arc<dyn OffTabRunner> {
    MockRunner::new(&[("mira", binding)], |_, _| {
        Box::pin(async { panic!("no model is asked") })
    })
}

pub(super) fn answering_runner(binding: Value) -> Arc<dyn OffTabRunner> {
    MockRunner::new(&[("mira", binding)], |_, _| {
        Box::pin(async { Ok("Hello".to_owned()) })
    })
}

pub(super) fn refusing_runner(binding: Value, status: StatusCode) -> Arc<dyn OffTabRunner> {
    MockRunner::new(&[("mira", binding)], move |_, _| {
        Box::pin(async move { Err(DeliveryError::Status(status)) })
    })
}

pub(super) async fn run_tick(fx: &TestFixture, runner: Arc<dyn OffTabRunner>) {
    for h in off_tab_worker::tick_once(&fx.state, runner).await {
        h.await.unwrap();
    }
}

#[tokio::test]
async fn off_tab_delivers_real_request_id_and_public_history_once() {
    let fx = TestFixture::new("deliver");
    let l1 = fx.send_plain("mira", "r1", "First", binding_a()).await;
    let l2 = fx.send_plain("mira", "r2", "Second", binding_a()).await;
    let runner = MockRunner::new(&[("mira", binding_a())], |_, t| {
        Box::pin(async move { Ok(format!("ACK:{t}")) })
    });
    run_tick(&fx, runner.clone()).await;
    assert_eq!(runner.count(), 1);
    assert!(runner.rec()[0].0.starts_with("batch-") && runner.rec()[0].1.is_empty());
    fx.send_plain("mira", "r3", "Follow-up", binding_a()).await;
    run_tick(&fx, runner.clone()).await;
    let rec = runner.rec();
    assert_eq!(rec.len(), 2);
    assert_eq!(rec[1].0, "r3");
    let turns: Vec<_> = rec[1].1.iter().map(|t| (t.role, t.text.as_str())).collect();
    assert_eq!(
        turns,
        vec![
            (ChatRole::User, "First"),
            (ChatRole::User, "Second"),
            (ChatRole::Assistant, "ACK:Captain: First\n\nCaptain: Second")
        ]
    );
    assert_eq!(fx.letter("mira", &l1).await["agentReceipt"], true);
    assert_eq!(fx.letter("mira", &l2).await["agentReceipt"], true);
    let page = fx.page("mira", "").await;
    assert!(page.get("offTab").is_none());
    assert!(page.get("offTabRunning").is_none());
    assert!(
        off_tab_worker::tick_once(&fx.state, runner)
            .await
            .is_empty()
    );
}

/// F98: the turn is paid for, so its answer counts when the agent got another subscription meanwhile.
#[tokio::test]
async fn the_answer_of_a_turn_counts_when_the_agent_was_moved_meanwhile() {
    let fx = TestFixture::new("moved-meanwhile");
    let letter = fx.send_plain("mira", "r1", "First", binding_a()).await;
    let gate = Arc::new(tokio::sync::Notify::new());
    let opened = gate.clone();
    let runner = MockRunner::new(&[("mira", binding_a())], move |_, _| {
        let opened = opened.clone();
        Box::pin(async move {
            opened.notified().await;
            Ok("Done".to_owned())
        })
    });
    let turns = off_tab_worker::tick_once(&fx.state, runner.clone()).await;
    while runner.count() == 0 {
        tokio::task::yield_now().await;
    }
    runner.set("mira", binding_b());
    gate.notify_one();
    for turn in turns {
        turn.await.unwrap();
    }
    assert_eq!(
        fx.letter("mira", &letter).await["deliveryState"],
        "completed"
    );
}

#[tokio::test]
async fn off_tab_system_letter_gets_empty_history() {
    let fx = TestFixture::new("sys-hist");
    fx.send_plain("mira", "r1", "Hi", binding_a()).await;
    let runner = MockRunner::new(&[("mira", binding_a())], |_, t| {
        Box::pin(async move { Ok(format!("OK:{t}")) })
    });
    run_tick(&fx, runner.clone()).await;
    let sender = Party {
        kind: "system".into(),
        id: "handoff".into(),
        name: "H".into(),
        role: None,
        department: None,
    };
    let msg = Delivery {
        step: 0,
        origin: None,
        request: "sys-1".into(),
        text: "Handoff".into(),
        sender,
        source: "system".into(),
        scope: "system:handoff".into(),
        binding: parse_binding(&binding_a()),
        delivery_kind: DeliveryKind::Command,
        has_override: false,
        instruction: None,
        once: false,
        owners_word: false,
        task: None,
    };
    assert_eq!(
        super::deliver(&fx.state, "mira", msg).await.unwrap().0,
        StatusCode::CREATED
    );
    run_tick(&fx, runner.clone()).await;
    assert_eq!(runner.rec()[1].0, "sys-1");
    assert!(runner.rec()[1].1.is_empty());
}

#[test]
fn batch_request_id_is_deterministic_and_order_independent() {
    assert_eq!(batch_request_id(&["req-one"]), "req-one");
    let (ab, ba) = (batch_request_id(&["a", "b"]), batch_request_id(&["b", "a"]));
    assert!(ab == ba && ab.starts_with("batch-") && ab.len() == 70);
}

#[path = "off_tab_control_tests.rs"]
mod control;

#[tokio::test]
async fn lounge_and_direct_mail_use_the_same_worker_and_separate_contexts() {
    let mut fx = TestFixture::new("lounge-worker");
    fx.state = fx.state.with_groups(groups::Sources::fixed(
        vec![],
        json!({
            "members":[{"kind":"agent","id":"mira","name":"Лара","subscriptionId":"sub-1"}],
            "subscriptions":[{"id":"sub-1","profileId":"prof-1","machineId":"local","enabled":true}]
        }),
    ));
    fx.harness.app = router_with_state(fx.state.clone());
    let runner = MockRunner::new(&[("mira", binding_a())], |_, _| {
        Box::pin(async { Ok("Ready".to_owned()) })
    });
    let path = "/groups/crew/messages";
    let send = || {
        fx.call(
            Method::POST,
            path,
            Some(as_user("member", false, true)),
            Some(json!({"text":"Готово?","clientId":"q1"})),
        )
    };
    let (status, body) = send().await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    assert_eq!(body["pending"], json!(["mira"]));
    run_tick(&fx, runner.clone()).await;
    let (_, page) = fx.call(Method::GET, path, Some(owner_access()), None).await;
    assert_eq!(page["messages"][1]["body"], "Ready");
    assert_eq!(send().await.0, StatusCode::OK);
    fx.send_plain("mira", "private", "private message", binding_a())
        .await;
    run_tick(&fx, runner.clone()).await;
    assert_eq!(runner.count(), 2);
    assert!(runner.rec()[0].1.is_empty());
    assert_eq!(runner.rec()[0].2, "Готово?");
    let first = runner.contexts.lock().unwrap()[0].clone();
    assert!(first.contains("Public crew lounge"));
    assert_eq!(first.matches("Read when needed").count(), 1, "{first}");
    assert_eq!(runner.rec()[1].2, "private message");
    assert!(!runner.contexts.lock().unwrap()[1].contains("Public crew lounge."));
    assert!(
        off_tab_worker::tick_once(&fx.state, runner)
            .await
            .is_empty()
    );
}

#[tokio::test]
async fn durable_turns_survive_restart_with_private_instructions_and_no_browser_claim() {
    let mut fx = TestFixture::new("durable-turns");
    let mut letter_ids = Vec::new();
    for (kind, source, scope) in [
        ("plan", "plan", "plan:hire:nav"),
        ("dialogue", "captain", "direct:captain"),
        ("schedule", "schedule", "schedule:a"),
        ("action", "action", "action:b"),
    ] {
        let mut body = json!({
            "id":kind, "text":"Check", "source":source, "scope":scope, "binding":binding_a(),
            "deliveryKind":kind, "hasOverride":true,
            "instruction":{"kind":kind, "instructions":format!("private-{kind}")},
        });
        let (status, sent) = fx
            .call(
                Method::POST,
                "/mira/send",
                Some(owner_access()),
                Some(body.clone()),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED);
        assert!(!sent.to_string().contains("private-"));
        letter_ids.push(sent["letter"]["id"].as_str().unwrap().to_owned());
        body["instruction"]["instructions"] = json!("replacement");
        let (status, duplicate) = fx
            .call(Method::POST, "/mira/send", Some(owner_access()), Some(body))
            .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(duplicate["created"], false);
    }
    // Keep the disk, lose the RAM. No tab or switch is needed to rediscover pending mail.
    fx.state.off_tab = Arc::default();
    fx.harness.app = router_with_state(fx.state.clone());
    let runner = MockRunner::new(&[("mira", binding_a())], |_, _| {
        Box::pin(async { Ok("Ready".into()) })
    });
    for (i, kind) in ["plan", "dialogue", "schedule", "action"]
        .iter()
        .enumerate()
    {
        let (status, claim) = fx
            .call(
                Method::POST,
                "/mira/claim",
                Some(owner_access()),
                Some(json!({"binding":binding_a(),"preferServer":true})),
            )
            .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(claim["claimed"], false);
        assert!(!claim.to_string().contains("private-"));
        assert!(!fx.page("mira", "").await.to_string().contains("private-"));
        run_tick(&fx, runner.clone()).await;
        let calls = runner.rec();
        assert_eq!(calls.len(), i + 1);
        assert_eq!(calls[i].0, *kind);
        assert_eq!(calls[i].2, "Check");
        assert!(runner.contexts.lock().unwrap()[i].starts_with(&format!("private-{kind}")));
        let status = fx.letter("mira", &letter_ids[i]).await;
        assert_eq!(status["agentReceipt"], true);
        assert!(!status.to_string().contains("private-"));
    }
    assert!(
        !fx.state
            .read_doc("mira")
            .await
            .unwrap()
            .meta
            .values()
            .any(|m| m.instruction.is_some())
    );
    assert!(
        off_tab_worker::tick_once(&fx.state, runner)
            .await
            .is_empty()
    );
}

#[tokio::test]
async fn client_only_commands_are_not_claimed_or_run_as_plain_text() {
    let fx = TestFixture::new("client-turns");
    let body = json!({"id":"meeting","text":"Public label","deliveryKind":"command","hasOverride":true,
        "instruction":{"kind":"command","prompt":"private"},"binding":binding_a()});
    fx.call(Method::POST, "/mira/send", Some(owner_access()), Some(body))
        .await;
    let runner = MockRunner::new(&[("mira", binding_a())], |_, _| {
        Box::pin(async { Ok("wrong".into()) })
    });
    run_tick(&fx, runner.clone()).await;
    assert_eq!(runner.count(), 0);
    assert!(
        off_tab_worker::tick_once(&fx.state, runner)
            .await
            .is_empty()
    );
    let (status, claim) = fx
        .call(
            Method::POST,
            "/mira/claim",
            Some(owner_access()),
            Some(json!({"binding":binding_a(),"preferServer":true})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(claim["claimed"], true);
    assert_eq!(claim["batch"]["letters"][0]["attempts"], 1);
    assert!(!claim.to_string().contains("private"));
}

#[tokio::test]
async fn no_delivery_without_pending_mail_and_a_live_matching_profile() {
    let fx = TestFixture::new("idle");
    let runner = MockRunner::new(&[], |_, _| Box::pin(async { Ok("yes".into()) }));
    assert!(
        off_tab_worker::tick_once(&fx.state, runner.clone())
            .await
            .is_empty()
    );
    let id = fx.send_plain("mira", "idle-1", "Wait", binding_a()).await;
    run_tick(&fx, runner.clone()).await;
    runner.set("mira", json!({"subscriptionId":"sub-1"}));
    run_tick(&fx, runner.clone()).await;
    runner.set("mira", binding_a());
    fx.excluded.lock().unwrap().insert("mira".into());
    run_tick(&fx, runner.clone()).await;
    assert_eq!(runner.count(), 0);
    fx.excluded.lock().unwrap().clear();
    let current = fx.letter("mira", &id).await;
    assert_eq!(current["attempts"], 0);
    assert_eq!(current["deliveryState"], "pending");
    run_tick(&fx, runner.clone()).await;
    assert_eq!(runner.count(), 1);
    assert!(
        off_tab_worker::tick_once(&fx.state, runner)
            .await
            .is_empty()
    );
}

#[tokio::test]
async fn interrupted_or_echoed_turn_is_never_published_or_repeated() {
    // Giving a letter up reads the catalog.
    super::super::ensure_catalog();
    for cut in [true, false] {
        let fx = TestFixture::new("no-replay");
        let body = json!({"id":"hire","text":"Check","deliveryKind":"plan","hasOverride":true,
            "scope":"plan:hire:1","source":"plan",
            "instruction":{"kind":"plan","instructions":"private-rules"},"binding":binding_a()});
        fx.call(Method::POST, "/mira/send", Some(owner_access()), Some(body))
            .await;
        let runner = MockRunner::new(&[("mira", binding_a())], move |_, _| {
            Box::pin(async move {
                if cut {
                    Err(DeliveryError::Interrupted)
                } else {
                    Ok("copy private-rules".into())
                }
            })
        });
        run_tick(&fx, runner.clone()).await;
        // Nobody can tell what it did: it is not given again.
        run_tick(&fx, runner.clone()).await;
        assert_eq!(runner.count(), 1);
        let page = fx.page("mira", "").await;
        assert_eq!(page["letters"][0]["deliveryState"], "abandoned");
        assert_eq!(page["letters"][0]["agentReceipt"], false);
        assert!(!page.to_string().contains("private-rules"));
    }
}

#[tokio::test]
async fn a_lounge_message_with_no_name_is_answered_by_every_agent_with_no_page_open() {
    let mut fx = TestFixture::new("lounge-all");
    let crew = json!({
        "members": [
            { "id": "mira", "kind": "agent", "name": "Mira", "subscriptionId": "sub-1" },
            { "id": "zed", "kind": "agent", "name": "Zed", "subscriptionId": "sub-1" }
        ],
        "subscriptions": [{ "id": "sub-1", "profileId": "prof-1" }]
    });
    fx.state = fx
        .state
        .clone()
        .with_groups(super::groups::Sources::fixed(Vec::new(), crew));
    fx.harness.app = router_with_state(fx.state.clone());
    let path = "/groups/crew/messages";
    let post = json!({ "text": "всем привет", "clientId": "hello" });
    let (status, sent) = fx
        .call(Method::POST, path, Some(owner_access()), Some(post))
        .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{sent}");
    assert_eq!(sent["pending"], json!(["mira", "zed"]));

    let binding = json!({ "subscriptionId": "sub-1", "profileId": "prof-1" });
    let runner = MockRunner::new(&[("mira", binding.clone()), ("zed", binding)], |id, _| {
        Box::pin(async move {
            Ok(
                json!({ "action": "crew", "reply": "", "text": format!("Привет от {id}") })
                    .to_string(),
            )
        })
    });
    run_tick(&fx, runner.clone()).await;
    assert_eq!(runner.count(), 2);

    let (_, log) = fx.call(Method::GET, path, Some(owner_access()), None).await;
    let mut bodies: Vec<&str> = log["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|line| line["body"].as_str())
        .collect();
    bodies.sort_unstable();
    assert_eq!(
        bodies,
        ["Привет от mira", "Привет от zed", "всем привет"],
        "{log}"
    );
}

#[tokio::test]
async fn a_request_too_long_to_send_loses_no_turn() {
    let fx = TestFixture::new("too-long");
    let id = fx.send_plain("mira", "a", "One", binding_a()).await;
    let runner = MockRunner::new(&[("mira", binding_a())], |_, _| {
        Box::pin(async { Err(DeliveryError::Status(StatusCode::PAYLOAD_TOO_LARGE)) })
    });
    run_tick(&fx, runner.clone()).await;
    assert_eq!(fx.letter("mira", &id).await["deliveryState"], "pending");
    // A turn not begun is given again as it was, after the pause of a refusal, and providers is not asked.
    fx.advance(60_000);
    let (_, body) = fx.claim("mira", binding_a(), "tab").await;
    assert_eq!(body["batch"]["requestId"], "a", "{body}");
    assert_eq!(
        body["batch"]["crewContext"]
            .as_str()
            .unwrap_or_default()
            .find("twice"),
        None
    );
}

/// The platform counts the instructions of the agent together with the letters.
#[tokio::test]
async fn an_agent_with_a_long_prompt_gets_all_its_letters_in_order() {
    let fx = TestFixture::new("long-prompt");
    let letters: Vec<String> = (0..5).map(|n| format!("{n}{}", "x".repeat(2000))).collect();
    for (n, text) in letters.iter().enumerate() {
        fx.send_plain("mira", &format!("l{n}"), text, binding_a())
            .await;
    }
    let got: Arc<Mutex<String>> = Arc::default();
    let log = got.clone();
    let runner = MockRunner::new(&[("mira", binding_a())], move |_, text| {
        let log = log.clone();
        Box::pin(async move {
            if text.chars().count() + 12_000 > 16_000 {
                return Err(DeliveryError::Status(StatusCode::PAYLOAD_TOO_LARGE));
            }
            log.lock().unwrap().push_str(&text);
            Ok("Ok".to_owned())
        })
    });
    for _ in 0..5 {
        run_tick(&fx, runner.clone()).await;
        fx.advance(60_000);
    }
    let got = got.lock().unwrap().clone();
    let places: Vec<_> = letters.iter().map(|l| got.find(l.as_str())).collect();
    assert!(
        places.iter().all(Option::is_some) && places.is_sorted(),
        "{places:?}"
    );
}

/// Longer than the lease of a tab: the server's has no term.
#[tokio::test]
async fn a_long_turn_is_completed_once_and_nobody_gets_its_letter_again() {
    let fx = TestFixture::new("long-turn");
    let letter = fx.send_plain("mira", "a", "One", binding_a()).await;
    let gate = Arc::new(tokio::sync::Semaphore::new(0));
    let wait = gate.clone();
    let runner = MockRunner::new(&[("mira", binding_a())], move |_, _| {
        let wait = wait.clone();
        Box::pin(async move {
            let _permit = wait.acquire().await;
            Ok("Done".to_owned())
        })
    });
    let turn = off_tab_worker::tick_once(&fx.state, runner.clone()).await;
    while runner.count() == 0 {
        tokio::task::yield_now().await;
    }
    // An older version, after a return to it, reads an ordinary term.
    let file: Value = fx
        .state
        .store
        .read_json("inbox/mira.json")
        .unwrap()
        .unwrap();
    let term = file["lease"]["expiresAtMs"].as_u64().unwrap();
    assert!(
        term - file["lease"]["claimedAtMs"].as_u64().unwrap() <= 300_000,
        "{file}"
    );
    fx.advance(3_600_000);
    assert_eq!(
        fx.claim("mira", binding_a(), "tab").await.0,
        StatusCode::CONFLICT
    );
    run_tick(&fx, runner.clone()).await;
    gate.add_permits(1);
    for handle in turn {
        handle.await.unwrap();
    }
    let done = fx.letter("mira", &letter).await;
    assert_eq!(done["deliveryState"], "completed", "{done}");
    assert_eq!(done["responseText"], "Done");
    run_tick(&fx, runner.clone()).await;
    assert_eq!(runner.count(), 1);
}

#[tokio::test]
async fn after_a_restart_the_outcome_of_the_turn_is_asked_and_the_letter_is_not_sent_again() {
    let mut fx = TestFixture::new("long-turn-restart");
    let letter = fx.send_plain("mira", "a", "One", binding_a()).await;
    let runner = MockRunner::new(&[("mira", binding_a())], |_, _| {
        Box::pin(std::future::pending())
    });
    let turn = off_tab_worker::tick_once(&fx.state, runner.clone()).await;
    while runner.count() == 0 {
        tokio::task::yield_now().await;
    }
    for handle in turn {
        handle.abort();
        let _ = handle.await;
    }
    fx.advance(3_600_000);
    let asked = Arc::new(AtomicUsize::new(0));
    let said = asked.clone();
    fx.state.outcomes = Arc::new(move |_, _| {
        let first = said.fetch_add(1, Ordering::SeqCst) == 0;
        let outcome = if first { "running" } else { "answered" };
        Some(json!({ "outcome": outcome, "reply": "Done" }))
    });
    fx.restart();
    run_tick(&fx, runner.clone()).await;
    fx.advance(5_000);
    run_tick(&fx, runner.clone()).await;
    let done = fx.letter("mira", &letter).await;
    assert_eq!(done["deliveryState"], "completed", "{done}");
    assert_eq!(done["responseText"], "Done");
    assert_eq!(runner.count(), 1);
    assert_eq!(asked.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn a_settled_answer_is_told_once_with_the_agent_and_the_request_id() {
    let mut fx = TestFixture::new("after-answer");
    let told: Arc<Mutex<Vec<(String, String, String)>>> = Arc::default();
    let sink = told.clone();
    fx.state.hiring = Arc::new(move |input| {
        if input["do"] == "apply" {
            let text = |key: &str| input[key].as_str().unwrap_or_default().to_owned();
            sink.lock()
                .unwrap()
                .push((text("agent"), text("requestId"), text("text")));
        }
        json!({})
    });
    let answer = r#"{"action":"hire","role":"Tester"}"#;
    let runner = MockRunner::new(&[("mira", binding_a())], move |_, _| {
        Box::pin(async move { Ok(answer.to_owned()) })
    });
    fx.send_plain("mira", "r1", "Hire a tester", binding_a())
        .await;
    run_tick(&fx, runner.clone()).await;
    off_tab_worker::hire_round(fx.state.clone()).await;
    // A restart and a second pass find the letter answered: nothing is told again.
    fx.restart();
    run_tick(&fx, runner).await;
    off_tab_worker::hire_round(fx.state.clone()).await;
    assert_eq!(
        *told.lock().unwrap(),
        [("mira".to_owned(), "r1".to_owned(), answer.to_owned())]
    );
}

#[tokio::test]
async fn an_answer_that_changes_the_board_is_applied_before_the_change() {
    let mut fx = TestFixture::new("apply-before-board");
    let applied = Arc::new(AtomicUsize::new(0));
    let count = applied.clone();
    fx.state.hiring = Arc::new(move |input| match input["do"].as_str() {
        Some("said") => json!({ "text": "Done", "tasks": input["text"] }),
        Some("apply") => {
            count.fetch_add(1, Ordering::SeqCst);
            json!({})
        }
        _ => json!({}),
    });
    let runner = MockRunner::new(&[("mira", binding_a())], |_, _| {
        Box::pin(async { Ok(r#"{"action":"tasks","add":[]}"#.to_owned()) })
    });
    fx.send_plain("mira", "r1", "Plan it", binding_a()).await;
    run_tick(&fx, runner).await;
    // No round of hiring has run yet.
    assert_eq!(applied.load(Ordering::SeqCst), 1);
}

/// A yes to a plan is taken only from the answer to the owner's own word in a direct talk.
#[tokio::test]
async fn only_the_owners_own_direct_word_makes_an_answer_the_owners() {
    let mut fx = TestFixture::new("owners-word");
    let told: Arc<Mutex<Vec<bool>>> = Arc::default();
    let sink = told.clone();
    fx.state.hiring = Arc::new(move |input| {
        if input["do"] == "said" {
            sink.lock().unwrap().push(input["ownersWord"] == true);
        }
        json!({})
    });
    let runner = MockRunner::new(&[("mira", binding_a())], |_, _| {
        Box::pin(async { Ok("Done".to_owned()) })
    });
    let person = |id: &str| json!({ "kind": "person", "id": id, "name": id });
    let cases = [
        (
            "own",
            owner_access(),
            Value::Null,
            "captain",
            "direct:captain",
        ),
        (
            "telegram",
            owner_access(),
            person("captain"),
            "telegram",
            "direct:captain",
        ),
        (
            "colleague",
            owner_access(),
            json!({ "kind": "agent", "id": "kai", "name": "Kai" }),
            "colleague",
            "direct:captain",
        ),
        (
            "in-their-name",
            owner_access(),
            person("mate"),
            "direct",
            "direct:mate",
        ),
        (
            "meeting",
            owner_access(),
            Value::Null,
            "meeting",
            "meeting:1",
        ),
        ("task", owner_access(), Value::Null, "captain", "task:1"),
    ];
    for (id, access, sender, source, scope) in cases {
        let mut body = json!({ "id": id, "text": "Hire a tester", "source": source, "scope": scope, "binding": binding_a() });
        if !sender.is_null() {
            body["sender"] = sender;
        }
        let (status, answer) = fx
            .call(Method::POST, "/mira/send", Some(access), Some(body))
            .await;
        assert_eq!(status, StatusCode::CREATED, "{id}: {answer}");
        run_tick(&fx, runner.clone()).await;
        off_tab_worker::hire_round(fx.state.clone()).await;
    }
    // A project member has no way into the box: the address is the local owner's alone.
    let member = make_access(
        Some(Principal {
            id: "mate".into(),
            name: "Mate".into(),
            email: "mate@example.test".into(),
            owner: false,
        }),
        false,
    );
    let body = json!({ "id": "member", "text": "Hire a tester", "binding": binding_a() });
    let (status, _) = fx
        .call(Method::POST, "/mira/send", Some(member), Some(body))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    // Another slice's letter comes through the port, from a timer as its service account.
    fx.set_crew(
        vec![json!({ "id": "mira", "subscriptionId": "sub-1", "machineId": "local" })],
        vec![json!({ "id": "sub-1", "profileId": "prof-1" })],
    );
    port::run(
        &fx.state,
        &app_platform::documents::crew_principal("schedules", "schedules"),
        "send",
        &json!({ "agent": "mira", "id": "timer", "text": "Hire a tester" }),
    )
    .await
    .unwrap();
    run_tick(&fx, runner.clone()).await;
    off_tab_worker::hire_round(fx.state.clone()).await;
    // One answer per letter, in the order of the letters.
    let owners = [true, true, false, false, false, false, false];
    assert_eq!(*told.lock().unwrap(), owners);
}

/// The queue of hiring needs no tab and no answer: the round puts the officer a letter for each hire once,
/// each a conversation of its own, waits a while for one whose models are not told, does not hold the others
/// behind it, and does nothing while the work is paused.
#[tokio::test]
async fn the_round_puts_each_hiring_letter_once_and_one_that_cannot_holds_no_other() {
    let mut fx = TestFixture::new("hire-round");
    fx.set_crew(
        vec![json!({ "id": "mira", "subscriptionId": "sub-1", "machineId": "local" })],
        vec![json!({ "id": "sub-1", "profileId": "prof-1" })],
    );
    let told = Arc::new(AtomicBool::new(false));
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (air, sink) = (told.clone(), asked.clone());
    fx.state.hiring = Arc::new(move |input| match input["do"].as_str() {
        Some("due") => json!({ "ids": ["hire_air", "hire_here", "hire_next"] }),
        Some("letter") => {
            let id = input["id"].as_str().unwrap_or_default().to_owned();
            sink.lock().unwrap().push(id.clone());
            if id == "hire_air" && !air.load(Ordering::SeqCst) {
                json!({})
            } else {
                json!({ "id": id, "text": "Awaiting", "instructions": format!("Configure {id}.") })
            }
        }
        _ => json!({}),
    });
    let runner = MockRunner::new(&[("mira", binding_a())], |_, _| {
        Box::pin(async { Ok("{}".to_owned()) })
    });
    fx.set_pause(1);
    off_tab_worker::hire_round(fx.state.clone()).await;
    assert!(asked.lock().unwrap().is_empty(), "a pause asks nothing");
    fx.set_pause(2);
    off_tab_worker::hire_round(fx.state.clone()).await;
    off_tab_worker::hire_round(fx.state.clone()).await;
    let once = ["hire_air", "hire_here", "hire_next"];
    assert_eq!(*asked.lock().unwrap(), once, "a refusal waits");
    // Two letters wait at once, and each is answered by a turn of its own.
    for _ in 0..3 {
        run_tick(&fx, runner.clone()).await;
    }
    assert_eq!(runner.count(), 2);
    told.store(true, Ordering::SeqCst);
    fx.state.off_tab.forget_cooldown("hire_air");
    for _ in 0..3 {
        off_tab_worker::hire_round(fx.state.clone()).await;
        run_tick(&fx, runner.clone()).await;
    }
    assert_eq!(
        asked.lock().unwrap()[3..],
        ["hire_air"],
        "a letter in the box is not written again"
    );
    assert_eq!(runner.count(), 3);
}

/// Every answer of the officer that is kept is told to the crew, whichever way it came: handed in during a
/// pause, or found after a restart. Nothing is told while the work is paused.
#[tokio::test]
async fn an_answer_kept_across_a_pause_or_found_after_a_restart_is_told_to_hiring() {
    for (tag, found) in [("hire-parked", false), ("hire-found", true)] {
        let mut fx = TestFixture::new(tag);
        fx.set_crew(
            vec![json!({ "id": "mira", "subscriptionId": "sub-1", "machineId": "local" })],
            vec![json!({ "id": "sub-1", "profileId": "prof-1" })],
        );
        let heard = Arc::new(Mutex::new(Vec::new()));
        let sink = heard.clone();
        let hear: Arc<dyn Fn(&Value) -> Value + Send + Sync> = Arc::new(move |input| {
            if input["do"] == "apply" {
                let told = (input["requestId"].clone(), input["text"].clone());
                sink.lock().unwrap().push(told);
            }
            json!({})
        });
        let letter = fx.send_plain("mira", "ask-1", "Hire", binding_a()).await;
        let runner = MockRunner::new(&[("mira", binding_a())], |_, _| {
            Box::pin(std::future::pending())
        });
        fx.state.hiring = hear;
        if found {
            // The server stopped with the turn under way; providers knows how it ended.
            let turn = off_tab_worker::tick_once(&fx.state, runner.clone()).await;
            while runner.count() == 0 {
                tokio::task::yield_now().await;
            }
            for handle in turn {
                handle.abort();
                let _ = handle.await;
            }
            fx.advance(3_600_000);
            fx.state.outcomes =
                Arc::new(|_, _| Some(json!({ "outcome": "answered", "reply": "Hire them." })));
            fx.restart();
            run_tick(&fx, runner.clone()).await;
        } else {
            let (_, claimed) = fx.claim("mira", binding_a(), "tab").await;
            let claim = claimed["batch"]["claimId"].as_str().unwrap().to_owned();
            fx.set_pause(1);
            let _ = complete_inner(
                &fx.state,
                "mira",
                &claim,
                "Hire them.",
                serde_json::from_value(binding_a()).unwrap(),
            )
            .await;
            off_tab_worker::hire_round(fx.state.clone()).await;
            assert!(heard.lock().unwrap().is_empty(), "a pause tells nothing");
            fx.set_pause(2);
            let (status, v) = fx.claim("mira", binding_a(), "tab").await;
            assert_eq!(status, StatusCode::OK, "{v}");
        }
        assert_eq!(
            fx.letter("mira", &letter).await["deliveryState"],
            "completed"
        );
        off_tab_worker::hire_round(fx.state.clone()).await;
        off_tab_worker::hire_round(fx.state.clone()).await;
        assert_eq!(
            *heard.lock().unwrap(),
            [(json!("ask-1"), json!("Hire them."))],
            "{tag}"
        );
    }
}

/// A computer just switched off is waited for as long as a call to it lasts: the next round goes on with the
/// others and leaves the one that is under way alone.
#[tokio::test(flavor = "multi_thread")]
async fn a_slow_hire_holds_no_other() {
    let mut fx = TestFixture::new("hire-slow");
    fx.set_crew(
        vec![json!({ "id": "mira", "subscriptionId": "sub-1", "machineId": "local" })],
        vec![json!({ "id": "sub-1", "profileId": "prof-1" })],
    );
    let (release, held) = std::sync::mpsc::channel::<()>();
    let held = Mutex::new(held);
    let asked = Arc::new(Mutex::new(Vec::new()));
    let sink = asked.clone();
    fx.state.hiring = Arc::new(move |input| match input["do"].as_str() {
        Some("due") => json!({ "ids": ["hire_air", "hire_here"] }),
        Some("letter") => {
            let id = input["id"].as_str().unwrap_or_default().to_owned();
            sink.lock().unwrap().push(id.clone());
            if id == "hire_air" {
                let _ = held.lock().unwrap().recv();
                return json!({});
            }
            json!({ "id": id, "text": "Awaiting", "instructions": "Configure." })
        }
        _ => json!({}),
    });
    let first = tokio::spawn(off_tab_worker::hire_round(fx.state.clone()));
    while asked.lock().unwrap().is_empty() {
        tokio::task::yield_now().await;
    }
    off_tab_worker::hire_round(fx.state.clone()).await;
    assert_eq!(*asked.lock().unwrap(), ["hire_air", "hire_here"]);
    release.send(()).unwrap();
    first.await.unwrap();
}

/// Whatever a letter to the officer came by, the server tells them how to order a hire, keeps the crew's
/// words for the order instead of the raw JSON, and tells the crew the order itself.
#[tokio::test]
async fn any_letter_to_the_officer_carries_the_hiring_order_and_reads_as_words() {
    let mut fx = TestFixture::new("hire-anywhere");
    fx.set_crew(
        vec![json!({ "id": "mira", "subscriptionId": "sub-1", "machineId": "local" })],
        vec![json!({ "id": "sub-1", "profileId": "prof-1" })],
    );
    fx.state = fx.state.with_groups(groups::Sources::fixed(
        vec![],
        json!({ "members": [{ "kind": "agent", "id": "mira", "name": "Mira" }] }),
    ));
    let applied = Arc::new(Mutex::new(Vec::new()));
    let sink = applied.clone();
    fx.state.hiring = Arc::new(move |input| match input["do"].as_str() {
        Some("instruction") => json!({ "instructions": "HIRE-RULE" }),
        Some("said") => json!({ "text": "Waiting for the officer" }),
        Some("apply") => {
            sink.lock().unwrap().push(input["text"].clone());
            json!({})
        }
        _ => json!({}),
    });
    let order = r#"{"action":"hire","role":"Tester","subscriptionId":"sub-1"}"#;
    let runner = MockRunner::new(&[("mira", binding_a())], move |_, _| {
        Box::pin(async move { Ok(order.to_owned()) })
    });
    let body = json!({ "id": "tg-1", "text": "Hire a tester", "source": "telegram",
        "scope": "direct:captain", "binding": binding_a(),
        "sender": { "kind": "person", "id": "captain", "name": "Captain" } });
    let (status, sent) = fx
        .call(Method::POST, "/mira/send", Some(owner_access()), Some(body))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{sent}");
    let letter = sent["letter"]["id"].as_str().unwrap().to_owned();
    run_tick(&fx, runner.clone()).await;
    assert!(runner.contexts.lock().unwrap()[0].contains("HIRE-RULE"));
    assert_eq!(
        fx.letter("mira", &letter).await["responseText"],
        "Waiting for the officer"
    );
    off_tab_worker::hire_round(fx.state.clone()).await;
    assert_eq!(*applied.lock().unwrap(), [json!(order)]);

    let body = json!({ "id": "kai-1", "text": "Hire a tester", "source": "colleague",
        "binding": binding_a(), "sender": { "kind": "agent", "id": "kai", "name": "Kai" } });
    let (status, sent) = fx
        .call(Method::POST, "/mira/send", Some(owner_access()), Some(body))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{sent}");
    let letter = sent["letter"]["id"].as_str().unwrap().to_owned();
    run_tick(&fx, runner.clone()).await;
    assert!(runner.contexts.lock().unwrap()[1].contains("HIRE-RULE"));
    off_tab_worker::hire_round(fx.state.clone()).await;
    assert_eq!(*applied.lock().unwrap(), [json!(order), json!(order)]);
    // The officer's act is cut out of any answer in one place: a colleague reads words too.
    assert_eq!(
        fx.letter("mira", &letter).await["responseText"],
        "Waiting for the officer"
    );
}

/// The longest answer of a turn lies in the letter and on the page whole, and the next letter still goes.
#[tokio::test]
async fn the_longest_answer_goes_whole_from_the_turn_to_the_page() {
    let fx = TestFixture::new("longest-answer");
    let first = fx.send_plain("mira", "a", "One", binding_a()).await;
    // Quotes are twice as long as JSON.
    let runner = MockRunner::new(&[("mira", binding_a())], |_, _| {
        Box::pin(async { Ok("\"".repeat(app_platform::TEXT_BYTES)) })
    });
    run_tick(&fx, runner.clone()).await;
    let answer = "\"".repeat(app_platform::TEXT_BYTES);
    assert_eq!(
        fx.letter("mira", &first).await["responseText"],
        json!(answer)
    );
    let access = Some(super::tests::owner_access());
    let (_, page) = fx.call(Method::GET, "/mira/page", access, None).await;
    let page = page["conversation"].to_string();
    assert!(page.contains(&json!(answer).to_string()), "{}", page.len());
    fx.send_plain("mira", "b", "Two", binding_a()).await;
    run_tick(&fx, runner.clone()).await;
    let past: usize = runner.rec()[1]
        .1
        .iter()
        .map(|t| t.text.chars().count())
        .sum();
    assert!(past <= 32_000, "{past}");
}

/// A ship past its limit still talks: a letter is written and its turn begins.
#[tokio::test]
async fn an_ordinary_letter_starts_past_the_quota() {
    let mut fx = TestFixture::new("letter-over-quota");
    let full = Store::new(fx.harness.tmp.0.clone(), 1);
    fx.state.store = full.for_slice("shared/inbox").unwrap();
    fx.restart_app();
    let runner = MockRunner::new(&[("mira", binding_a())], |_, _| {
        Box::pin(async { Ok("Done".to_owned()) })
    });
    fx.send_plain("mira", "r1", "Word", binding_a()).await;
    run_tick(&fx, runner.clone()).await;
    assert_eq!(runner.count(), 1);
}

/// A yes to the shown plan starts it on the server: asked again after a failure and a restart with the same
/// words, and never again once it is done, since the plan is closed with it.
#[tokio::test]
async fn a_yes_to_the_shown_plan_is_started_until_it_is_done_and_only_once() {
    let mut fx = TestFixture::new("approve-plan");
    let started: Arc<Mutex<Vec<Value>>> = Arc::default();
    let sink = started.clone();
    fx.state.hiring = Arc::new(move |input| match input["do"].as_str() {
        Some("said") if input["text"] == "plan" => json!({ "text": "Plan", "plan": "{}" }),
        Some("said") if input["text"] == "better" => json!({ "text": "Plan", "plan": "[]" }),
        Some("said") => json!({ "text": "Go", "go": true }),
        Some("approve") => {
            let mut asked = sink.lock().unwrap();
            asked.push(input.clone());
            if asked.len() == 1 {
                Value::Null
            } else {
                json!({})
            }
        }
        _ => json!({}),
    });
    let turns = AtomicUsize::new(0);
    let runner = MockRunner::new(&[("mira", binding_a())], move |_, _| {
        let reply = match turns.fetch_add(1, Ordering::SeqCst) {
            0 => "plan",
            1 => "better",
            _ => "yes",
        };
        Box::pin(async move { Ok(reply.to_owned()) })
    });
    for id in ["r1", "r2"] {
        fx.send_plain("mira", id, "Word", binding_a()).await;
        run_tick(&fx, runner.clone()).await;
        fx.advance(1_000);
    }
    off_tab_worker::hire_round(fx.state.clone()).await;
    assert!(
        started.lock().unwrap().is_empty(),
        "talk without a yes starts nothing"
    );
    fx.send_plain("mira", "r3", "Word", binding_a()).await;
    run_tick(&fx, runner.clone()).await;
    off_tab_worker::hire_round(fx.state.clone()).await;
    fx.restart();
    off_tab_worker::hire_round(fx.state.clone()).await;
    off_tab_worker::hire_round(fx.state.clone()).await;
    fx.send_plain("mira", "r4", "Word", binding_a()).await;
    run_tick(&fx, runner.clone()).await;
    off_tab_worker::hire_round(fx.state.clone()).await;
    let asked = started.lock().unwrap();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert_eq!(asked[0], asked[1]);
    assert_eq!(
        asked[0]["plan"], "[]",
        "the last plan shown is the one started"
    );
}

/// The officer's word of a failed goal is written by the server with the answer, once, and the chat says
/// it is marked only when it is; else the officer hears why.
#[tokio::test]
async fn a_failed_goal_is_told_as_marked_only_when_it_is() {
    let refused = json!({ "outcome": "refused", "message": "no goal" });
    let board =
        json!({ "text": "", "failed": "Marked", "tasks": "{}", "done": "Done", "kept": "Kept" });
    let bare = json!({ "text": "", "failed": "Marked" });
    for (name, said, done, shown, why) in [
        ("marked", bare.clone(), json!({}), "Marked", &[][..]),
        (
            "refused",
            bare.clone(),
            refused.clone(),
            "No words.",
            &["no goal"],
        ),
        (
            "unheard",
            bare.clone(),
            Value::Null,
            "No words.",
            &["cannot be reached"],
        ),
        (
            "own-words",
            json!({ "text": "So be it", "failed": "Marked" }),
            refused.clone(),
            "So be it",
            &["no goal"],
        ),
        (
            "not-captain",
            json!({ "text": "" }),
            json!({}),
            "No words.",
            &[],
        ),
        ("with-board", board.clone(), json!({}), "Marked", &["board"]),
        (
            "both-refused",
            board,
            refused,
            "Kept",
            &["no goal", "board"],
        ),
    ] {
        let mut fx = TestFixture::new(&format!("goal-failed-{name}"));
        fx.set_crew(
            vec![json!({ "id": "mira", "subscriptionId": "sub-1", "machineId": "local" })],
            vec![json!({ "id": "sub-1", "profileId": "prof-1" })],
        );
        let written: Arc<AtomicUsize> = Arc::default();
        let sink = written.clone();
        let asked = said.clone();
        fx.state.hiring = Arc::new(move |input| match input["do"].as_str() {
            Some("said") if input["text"] == "over" => asked.clone(),
            Some("fail") => {
                sink.fetch_add(1, Ordering::SeqCst);
                done.clone()
            }
            _ => json!({}),
        });
        let turns = AtomicUsize::new(0);
        let runner = MockRunner::new(&[("mira", binding_a())], move |_, _| {
            let reply = ["over", "Noted"][turns.fetch_add(1, Ordering::SeqCst).min(1)];
            Box::pin(async move { Ok(reply.to_owned()) })
        });
        fx.send_plain("mira", "r1", "Word", binding_a()).await;
        run_tick(&fx, runner.clone()).await;
        let (_, answer) = fx
            .call(Method::GET, "/mira/letters/r1", Some(owner_access()), None)
            .await;
        assert_eq!(answer["responseText"], shown, "{name}");
        assert_eq!(
            written.load(Ordering::SeqCst),
            usize::from(said.get("failed").is_some()),
            "{name}"
        );
        // What the officer is told is written by a task of its own and goes as the turn's instructions.
        let mut heard = String::new();
        for _ in 0..if why.is_empty() { 20 } else { 200 } {
            run_tick(&fx, runner.clone()).await;
            let doc = fx.state.load_doc("mira").await.unwrap();
            let letters = doc.load_mailbox().unwrap().chronological_letters();
            // In the captain's talk it is in the instructions, of the board alone it is the letter.
            heard = letters[1..].iter().map(|l| l.text.clone()).collect();
            heard.push_str(&runner.contexts.lock().unwrap()[1..].join("\n"));
            if !heard.is_empty() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        assert_eq!(heard.is_empty(), why.is_empty(), "{name}: {heard}");
        for why in why {
            assert!(heard.contains(why), "{name}: {heard}");
        }
    }
}

/// A member's "done" to the first officer goes to the board like anybody's.
#[tokio::test]
async fn a_members_word_to_the_officer_reaches_the_board() {
    let mut fx = TestFixture::new("member-board");
    fx.set_crew(
        vec![json!({ "id": "mira", "subscriptionId": "sub-1", "machineId": "local" })],
        vec![json!({ "id": "sub-1", "profileId": "prof-1" })],
    );
    fx.state.hiring = Arc::new(|input| match input["do"].as_str() {
        Some("said") => json!({ "text": "Marked", "tasks": "{}" }),
        _ => json!({}),
    });
    let runner = MockRunner::new(&[("mira", binding_a())], |_, _| {
        Box::pin(async { Ok("Marked".to_owned()) })
    });
    let body = json!({ "id": "r1", "text": "Done", "scope": "direct:mate", "binding": binding_a(),
        "sender": { "kind": "person", "id": "mate", "name": "Mate" } });
    let (status, sent) = fx
        .call(Method::POST, "/mira/send", Some(owner_access()), Some(body))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{sent}");
    // A test has no board to reach: that it was tried is what the officer then hears.
    let mut heard = String::new();
    for _ in 0..200 {
        run_tick(&fx, runner.clone()).await;
        let doc = fx.state.load_doc("mira").await.unwrap();
        let letters = doc.load_mailbox().unwrap().chronological_letters();
        heard = letters.iter().map(|l| l.text.clone()).collect();
        if heard.contains("The board did not take") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert!(heard.contains("The board did not take"), "{heard}");
}

/// A dismissal that does not happen is said to the person beside whatever the agent wrote, and each one to
/// the agent.
#[tokio::test]
async fn a_dismissal_that_does_not_happen_says_so() {
    let mut fx = TestFixture::new("dismiss-word");
    fx.set_crew(
        vec![json!({ "id": "mira", "subscriptionId": "sub-1", "machineId": "local" })],
        vec![json!({ "id": "sub-1", "profileId": "prof-1" })],
    );
    let turns = AtomicUsize::new(0);
    let runner = MockRunner::new(&[("mira", binding_a())], move |_, _| {
        let first = "Done.\n{\"action\":\"dismiss\",\"member\":\"Mateo\"}\n{\"action\":\"dismiss\",\"member\":\"Noor\"}\n{\"action\":\"dismiss\",\"member\":}";
        let reply = [first, "Noted"][turns.fetch_add(1, Ordering::SeqCst).min(1)];
        Box::pin(async move { Ok(reply.to_owned()) })
    });
    fx.send_plain("mira", "r1", "Dismiss them", binding_a())
        .await;
    run_tick(&fx, runner.clone()).await;
    let (_, answer) = fx
        .call(Method::GET, "/mira/letters/r1", Some(owner_access()), None)
        .await;
    // A test has no crew to reach.
    assert_eq!(
        answer["responseText"],
        "Mateo: not removed from the crew.\n\nNoor: not removed from the crew.\n\nDone."
    );
    let mut heard = String::new();
    for _ in 0..200 {
        run_tick(&fx, runner.clone()).await;
        let doc = fx.state.load_doc("mira").await.unwrap();
        let letters = doc.load_mailbox().unwrap().chronological_letters();
        heard = letters[1..].iter().map(|l| l.text.clone()).collect();
        heard.push_str(&runner.contexts.lock().unwrap()[1..].join("\n"));
        if !heard.is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert!(
        heard.contains("dismissal of Mateo")
            && heard.contains("dismissal of Noor")
            && heard.contains("the block could not be read"),
        "{heard}"
    );
}

/// A letter of the machinery gets no line of empty words, but a plan shown in a moment of one's own is shown.
#[tokio::test]
async fn a_plan_alone_in_a_moment_of_ones_own_is_shown() {
    let mut fx = TestFixture::new("moment-plan");
    fx.set_crew(
        vec![json!({ "id": "mira", "subscriptionId": "sub-1", "machineId": "local" })],
        vec![json!({ "id": "sub-1", "profileId": "prof-1" })],
    );
    fx.state.hiring = Arc::new(|input| match input["do"].as_str() {
        Some("said") => json!({ "text": "", "plan": "[]" }),
        _ => json!({}),
    });
    let runner = MockRunner::new(&[("mira", binding_a())], |_, _| {
        Box::pin(async { Ok("{\"action\":\"plan\"}".to_owned()) })
    });
    port::send(&fx.state, "world", "mira", "m1", "A moment", None)
        .await
        .unwrap();
    run_tick(&fx, runner).await;
    let doc = fx.state.load_doc("mira").await.unwrap();
    let letters = doc.load_mailbox().unwrap().chronological_letters();
    let answer = &doc.meta[&letters[0].id].response_text;
    assert!(
        answer.as_deref().is_some_and(|a| !a.is_empty()),
        "{answer:?}"
    );
}

/// A start that cannot pass goes to the officer in the captain's talk, once however often it is tried.
#[tokio::test]
async fn a_start_that_cannot_pass_is_told_to_the_officer_once() {
    let mut fx = TestFixture::new("approve-stuck");
    fx.set_crew(
        vec![json!({ "id": "mira", "subscriptionId": "sub-1", "machineId": "local" })],
        vec![json!({ "id": "sub-1", "profileId": "prof-1" })],
    );
    fx.state.hiring = Arc::new(|input| match input["do"].as_str() {
        Some("said") if input["text"] == "plan" => json!({ "text": "Plan", "plan": "{}" }),
        Some("said") if input["text"] == "yes" => {
            json!({ "text": "Go", "go": true })
        }
        Some("approve") => json!({ "refused": "the crew is full" }),
        _ => json!({}),
    });
    let turns = AtomicUsize::new(0);
    let runner = MockRunner::new(&[("mira", binding_a())], move |_, _| {
        let reply = match turns.fetch_add(1, Ordering::SeqCst) {
            0 => "plan",
            1 => "yes",
            _ => "Connect one more",
        };
        Box::pin(async move { Ok(reply.to_owned()) })
    });
    for id in ["r1", "r2"] {
        fx.send_plain("mira", id, "Word", binding_a()).await;
        run_tick(&fx, runner.clone()).await;
        fx.advance(1_000);
    }
    for _ in 0..2 {
        off_tab_worker::hire_round(fx.state.clone()).await;
        run_tick(&fx, runner.clone()).await;
        fx.restart();
    }
    assert_eq!(runner.count(), 3);
}

/// A block that cannot be taken in a turn on a letter of the board is told to the officer as such a letter.
#[tokio::test]
async fn a_block_refused_outside_the_captains_talk_is_told_to_the_officer() {
    let mut fx = TestFixture::new("refused-on-board");
    fx.set_crew(
        vec![json!({ "id": "mira", "subscriptionId": "sub-1", "machineId": "local" })],
        vec![json!({ "id": "sub-1", "profileId": "prof-1" })],
    );
    fx.state.hiring = Arc::new(|input| match input["do"].as_str() {
        Some("said") => json!({ "text": "Done", "refused": "no such block", "partly": true }),
        _ => json!({}),
    });
    let runner = MockRunner::new(&[("mira", binding_a())], |_, _| {
        Box::pin(async move { Ok("answer".to_owned()) })
    });
    port::send(&fx.state, "task-turns", "mira", "b1", "Look", None)
        .await
        .unwrap();
    run_tick(&fx, runner).await;
    let mut told = Vec::new();
    for _ in 0..200 {
        let doc = fx.state.load_doc("mira").await.unwrap();
        told = doc.load_mailbox().unwrap().chronological_letters();
        if told.len() > 1 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert_eq!(told.len(), 2);
    assert_eq!(told[1].sender.id, "task-turns");
    assert!(told[1].text.contains("no such block"), "{}", told[1].text);
}

/// The word of a refused block is a hidden letter: the block sent again alone leaves no "No words." in the talk.
#[tokio::test]
async fn a_block_sent_again_alone_adds_no_line_to_the_captains_talk() {
    let mut fx = TestFixture::new("repaired-silently");
    fx.set_crew(
        vec![json!({ "id": "mira", "subscriptionId": "sub-1", "machineId": "local" })],
        vec![json!({ "id": "sub-1", "profileId": "prof-1" })],
    );
    fx.state.hiring = Arc::new(|input| match input["do"].as_str() {
        Some("said") if input["text"] == "A" => {
            json!({ "text": "Hiring", "refused": "no such block" })
        }
        Some("said") => json!({ "text": "" }),
        _ => json!({}),
    });
    let runner = MockRunner::new(&[("mira", binding_a())], |_, letter| {
        let reply = if letter.contains("say A") {
            "A"
        } else {
            "BLOCK"
        };
        Box::pin(async move { Ok(reply.to_owned()) })
    });
    fx.send_plain("mira", "r1", "say A", binding_a()).await;
    run_tick(&fx, runner.clone()).await;
    // The word is written apart, and a worker sees it a moment after the disk does.
    for _ in 0..200 {
        run_tick(&fx, runner.clone()).await;
        if runner.count() > 1 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert_eq!(runner.count(), 2);
    let (_, page) = fx
        .call(Method::GET, "/mira/page", Some(owner_access()), None)
        .await;
    // The repair was asked in the captain's own talk, and no line came of its answer.
    assert!(page.to_string().contains("refused-"), "{page}");
    assert!(!page.to_string().contains("No words."), "{page}");
}

/// A talk where "A" and "B" show a plan each and "GO" says yes; every start asked of the crew is kept.
fn planning(name: &'static str) -> (TestFixture, Arc<MockRunner>, Arc<Mutex<Vec<Value>>>) {
    let mut fx = TestFixture::new(name);
    // The officer's binding, without which no letter of the server's reaches them.
    fx.set_crew(
        vec![json!({ "id": "mira", "subscriptionId": "sub-1", "machineId": "local" })],
        vec![json!({ "id": "sub-1", "profileId": "prof-1" })],
    );
    let asked: Arc<Mutex<Vec<Value>>> = Arc::default();
    let sink = asked.clone();
    fx.state.hiring = Arc::new(move |input| match input["do"].as_str() {
        Some("said") if input["text"] == "A" => json!({ "text": "Plan", "plan": "{}" }),
        Some("said") if input["text"] == "B" => json!({ "text": "Plan", "plan": "[]" }),
        Some("said") if input["text"] == "GO" => {
            json!({ "text": "Go", "go": true })
        }
        Some("said") if input["text"] == "CHANGE" => {
            json!({ "text": "We start!", "go": true, "plan": "[2]" })
        }
        Some("approve") => {
            sink.lock().unwrap().push(input["plan"].clone());
            // The first plan cannot pass as things stand.
            if name == "approve-silent" {
                Value::Null
            } else if input["plan"] == "{}" && name == "approve-replaced" {
                json!({ "refused": "the crew is full" })
            } else {
                json!({})
            }
        }
        _ => json!({}),
    });
    let runner = MockRunner::new(&[("mira", binding_a())], |_, letter| {
        let reply = ["CHANGE", "GO", "B", "A"]
            .into_iter()
            .find(|word| letter.contains(&format!("say {word}")));
        Box::pin(async move { Ok(reply.unwrap_or("Noted").to_owned()) })
    });
    (fx, runner, asked)
}

async fn say(fx: &TestFixture, runner: &Arc<MockRunner>, id: &str, word: &str) {
    fx.send_plain("mira", id, &format!("say {word}"), binding_a())
        .await;
    // A letter of the server's may stand before this one: each has its own turn.
    for _ in 0..2 {
        run_tick(fx, runner.clone()).await;
    }
    off_tab_worker::hire_round(fx.state.clone()).await;
    fx.advance(1_000);
}

/// A messenger has no card: the plan comes under the officer's words in short.
#[tokio::test]
async fn a_messenger_gets_the_plan_under_the_words() {
    let (mut fx, runner, _) = planning("plan-in-messenger");
    fx.state.hiring = Arc::new(|input| {
        if input["do"] != "said" || input["text"] != "A" {
            return json!({});
        }
        let plan = json!({
            "title": "Page", "result": "A page with reviews",
            "branches": [{ "title": "Reviews", "reason": "Anna asks", "tasks": [
                { "title": "Collect", "detail": "Ask five people", "role": "editor", "criteria": "Five texts" },
                { "title": "Publish", "detail": "Put them up", "role": "developer" },
            ] }],
            "departments": [{ "name": "Words", "purpose": "Texts" }],
        });
        json!({ "text": "Here is the plan", "plan": plan.to_string() })
    });
    say(&fx, &runner, "r1", "A").await;
    let whole = "Here is the plan\n\nPage\nA page with reviews\n\n01 Reviews · tasks: 2\n\
        Roles: editor, developer\nTo start, answer yes.";
    for uri in ["/mira/letters/r1", "/mira/recent"] {
        let (_, mut answer) = fx.call(Method::GET, uri, Some(owner_access()), None).await;
        if uri.ends_with("recent") {
            answer = json!({ "responseText": answer[1]["text"] });
        }
        assert_eq!(answer["responseText"], whole, "{uri}");
    }
}

/// A second yes starts nothing.
#[tokio::test]
async fn a_second_yes_starts_nothing() {
    let (fx, runner, asked) = planning("approve-twice");
    say(&fx, &runner, "r1", "A").await;
    say(&fx, &runner, "r2", "GO").await;
    say(&fx, &runner, "r3", "GO").await;
    assert_eq!(asked.lock().unwrap().len(), 1);
}

/// The captain's yes with a wish: the officer's answer changes the plan and starts that one, once.
#[tokio::test]
async fn a_yes_beside_a_changed_plan_starts_the_changed_one() {
    let (fx, runner, asked) = planning("approve-changed");
    say(&fx, &runner, "r1", "A").await;
    say(&fx, &runner, "r2", "CHANGE").await;
    assert_eq!(*asked.lock().unwrap(), [json!("[2]")]);
    let access = Some(super::tests::owner_access());
    let (_, body) = fx.call(Method::GET, "/summary", access, None).await;
    assert!(body["plan"].is_null(), "{body}");
    say(&fx, &runner, "r3", "GO").await;
    assert_eq!(asked.lock().unwrap().len(), 1);
}

/// Told to go straight on, the officer shows the next plan and starts it in one answer; the same plan said twice
/// is started once.
#[tokio::test]
async fn a_yes_beside_a_new_plan_starts_it_at_once() {
    let (fx, runner, asked) = planning("approve-next");
    say(&fx, &runner, "r1", "A").await;
    say(&fx, &runner, "r2", "GO").await;
    for id in ["r3", "r4"] {
        say(&fx, &runner, id, "CHANGE").await;
        assert_eq!(*asked.lock().unwrap(), [json!("{}"), json!("[2]")]);
    }
    let access = Some(super::tests::owner_access());
    let (_, body) = fx.call(Method::GET, "/summary", access, None).await;
    assert!(body["plan"].is_null(), "{body}");
    // A messenger is not told to answer yes to what has started.
    let (_, answer) = fx
        .call(Method::GET, "/mira/letters/r3", Some(owner_access()), None)
        .await;
    let text = answer["responseText"].as_str().unwrap();
    assert!(!text.contains("answer yes"), "{text}");
}

/// A yes starts the last plan shown and not started.
#[tokio::test]
async fn a_yes_starts_the_last_plan_shown() {
    let (fx, runner, asked) = planning("approve-last");
    say(&fx, &runner, "r1", "A").await;
    say(&fx, &runner, "r2", "B").await;
    say(&fx, &runner, "r3", "GO").await;
    say(&fx, &runner, "r4", "GO").await;
    assert_eq!(*asked.lock().unwrap(), [json!("[]")]);
}

/// A newly approved plan takes the place of a stuck one, which is not tried again.
#[tokio::test]
async fn a_new_start_drops_the_stuck_one() {
    let (mut fx, runner, asked) = planning("approve-replaced");
    say(&fx, &runner, "r1", "A").await;
    say(&fx, &runner, "r2", "GO").await;
    say(&fx, &runner, "r3", "B").await;
    say(&fx, &runner, "r4", "GO").await;
    let tried = asked.lock().unwrap().len();
    fx.restart();
    off_tab_worker::hire_round(fx.state.clone()).await;
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), tried, "{asked:?}");
    assert_eq!(asked.last(), Some(&json!("[]")));
}

/// The yes and the closing of its plan are one write: nothing kept beside the box is needed for the plan to
/// stay closed, should the server stop right after the yes.
#[tokio::test]
async fn a_started_plan_is_closed_by_the_write_that_owes_the_start() {
    let (fx, runner, asked) = planning("approve-one-write");
    say(&fx, &runner, "r1", "A").await;
    say(&fx, &runner, "r2", "GO").await;
    let _ = std::fs::remove_dir_all(fx.harness.tmp.0.join("inbox/readers"));
    let access = Some(super::tests::owner_access());
    let (_, body) = fx.call(Method::GET, "/summary", access, None).await;
    assert!(body["plan"].is_null(), "{body}");
    say(&fx, &runner, "r3", "GO").await;
    assert_eq!(asked.lock().unwrap().len(), 1);
}

/// What an earlier version closed beside the box, in the person's readers file, stays closed.
#[tokio::test]
async fn a_plan_closed_in_the_readers_file_stays_closed() {
    let (fx, runner, asked) = planning("approve-closed-before");
    say(&fx, &runner, "r1", "A").await;
    let file: Value = fx
        .state
        .store
        .read_json("inbox/mira.json")
        .unwrap()
        .unwrap();
    let (id, meta) = file["meta"].as_object().unwrap().iter().next().unwrap();
    let person = meta["scope"].as_str().unwrap().strip_prefix("direct:");
    let name = base64::Engine::encode(
        &base64::engine::general_purpose::URL_SAFE_NO_PAD,
        person.unwrap(),
    );
    fx.state
        .store
        .write_json(
            &format!("inbox/readers/{name}.json"),
            &json!({ "closed": { "direct:mira": id } }),
        )
        .unwrap();
    let access = Some(super::tests::owner_access());
    let (_, body) = fx.call(Method::GET, "/summary", access, None).await;
    assert!(body["plan"].is_null(), "{body}");
    say(&fx, &runner, "r2", "GO").await;
    assert!(asked.lock().unwrap().is_empty());
}

/// Mira's yes to "A" cannot start as the crew is full; then Ada is the first officer and the crew has room.
async fn passed_on(name: &'static str) -> (TestFixture, Arc<MockRunner>, Arc<Mutex<Vec<Value>>>) {
    let (mut fx, _, asked) = planning(name);
    fx.set_crew(
        vec![
            json!({ "id": "mira", "subscriptionId": "sub-1", "machineId": "local" }),
            json!({ "id": "ada", "subscriptionId": "sub-1", "machineId": "local" }),
        ],
        vec![json!({ "id": "sub-1", "profileId": "prof-1" })],
    );
    let full = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let (hiring, room) = (fx.state.hiring.clone(), full.clone());
    fx.state.hiring = Arc::new(move |input| {
        let done = hiring(input);
        match input["do"] == "approve" && room.load(Ordering::SeqCst) {
            true => json!({ "refused": "the crew is full" }),
            false => done,
        }
    });
    let runner = MockRunner::new(
        &[("mira", binding_a()), ("ada", binding_a())],
        |_, letter| {
            let reply = ["GO", "B", "A"]
                .into_iter()
                .find(|word| letter.contains(&format!("say {word}")));
            Box::pin(async move { Ok(reply.unwrap_or("Noted").to_owned()) })
        },
    );
    say(&fx, &runner, "r1", "A").await;
    say(&fx, &runner, "r2", "GO").await;
    full.store(false, Ordering::SeqCst);
    fx.state.officer = Arc::new(|| Some("ada".to_owned()));
    // The server starts again: what is owed is found in the boxes.
    fx.restart();
    (fx, runner, asked)
}

/// What the captain approved is carried out whoever is the first officer by then, and once.
#[tokio::test]
async fn an_approved_start_passes_to_the_new_officer() {
    let (fx, _, asked) = passed_on("approve-passed-on").await;
    let before = asked.lock().unwrap().len();
    off_tab_worker::hire_round(fx.state.clone()).await;
    off_tab_worker::hire_round(fx.state.clone()).await;
    assert_eq!(asked.lock().unwrap().len(), before + 1);
    assert!(fx.state.answers_owed("mira").await.is_empty());
}

/// Why it still cannot start is told to the officer of now, not to the former one.
#[tokio::test]
async fn a_stuck_start_is_told_to_the_new_officer() {
    let (mut fx, runner, _) = passed_on("approve-stuck-passed-on").await;
    let hiring = fx.state.hiring.clone();
    fx.state.hiring = Arc::new(move |input| match input["do"] == "approve" {
        true => json!({ "refused": "no subscription" }),
        false => hiring(input),
    });
    off_tab_worker::hire_round(fx.state.clone()).await;
    run_tick(&fx, runner.clone()).await;
    let told = {
        let contexts = runner.contexts.lock().unwrap();
        let told = contexts.iter().filter(|c| c.contains("no subscription"));
        told.count()
    };
    assert_eq!(told, 1);
    let doc = fx.state.load_doc("ada").await.unwrap();
    let letters = doc.load_mailbox().unwrap().chronological_letters();
    assert_eq!(letters.len(), 1);
}

/// A plan approved with the new officer takes the place of the former one's stuck start.
#[tokio::test]
async fn a_new_officers_start_drops_the_former_ones() {
    let (fx, runner, asked) = passed_on("approve-passed-replaced").await;
    for (id, word) in [("r3", "B"), ("r4", "GO")] {
        fx.send_plain("ada", id, &format!("say {word}"), binding_a())
            .await;
        run_tick(&fx, runner.clone()).await;
        fx.advance(1_000);
    }
    let before = asked.lock().unwrap().len();
    off_tab_worker::hire_round(fx.state.clone()).await;
    off_tab_worker::hire_round(fx.state.clone()).await;
    assert_eq!(asked.lock().unwrap()[before..], [json!("[]")]);
    assert!(fx.state.answers_owed("mira").await.is_empty());
}

/// A plan kept by a version whose page started it itself (its letter has no time of receipt) is neither shown
/// again nor started by a yes.
#[tokio::test]
async fn a_plan_of_an_older_mailbox_is_not_offered_again() {
    let (fx, runner, asked) = planning("approve-old");
    say(&fx, &runner, "r1", "A").await;
    let access = Some(super::tests::owner_access());
    let (_, body) = fx.call(Method::GET, "/summary", access.clone(), None).await;
    assert_eq!(body["plan"]["block"], "{}", "{body}");
    let store = &fx.state.store;
    let mut file: Value = store.read_json("inbox/mira.json").unwrap().unwrap();
    for meta in file["meta"].as_object_mut().unwrap().values_mut() {
        meta.as_object_mut().unwrap().remove("receivedMs");
    }
    store.write_json("inbox/mira.json", &file).unwrap();
    let (_, body) = fx.call(Method::GET, "/summary", access, None).await;
    assert!(body["plan"].is_null(), "{body}");
    say(&fx, &runner, "r2", "GO").await;
    assert!(asked.lock().unwrap().is_empty());
}

/// A turn proven never given to a client is tried again five minutes later every time; one that may have been
/// sent is never sent again, whoever pays for it.
#[tokio::test]
async fn only_a_turn_proven_not_sent_is_sent_again() {
    for (tag, provider, outcome, turns) in [
        ("lost-unsent", "abacus", "not_sent", 6),
        ("lost-sent", "abacus", "unknown", 1),
    ] {
        let mut fx = TestFixture::new(tag);
        fx.set_crew(
            vec![json!({ "id": "mira", "subscriptionId": "sub-1", "machineId": "local" })],
            vec![json!({ "id": "sub-1", "profileId": "prof-1", "provider": provider })],
        );
        fx.state.outcomes = Arc::new(move |_, _| Some(json!({ "outcome": outcome })));
        let runner = MockRunner::new(&[("mira", binding_a())], |_, _| {
            Box::pin(async { Err(DeliveryError::Status(StatusCode::BAD_GATEWAY)) })
        });
        fx.send_plain("mira", "a", "One", binding_a()).await;
        for _ in 0..6 {
            // The turn, then the question how it ended.
            run_tick(&fx, runner.clone()).await;
            run_tick(&fx, runner.clone()).await;
            fx.advance(300_000);
        }
        // Sent: at 0, 5 and 15 minutes; the next after 35.
        assert_eq!(runner.count(), turns, "{outcome}");
        let access = Some(super::tests::owner_access());
        let (_, body) = fx.call(Method::GET, "/summary", access, None).await;
        if turns > 1 {
            assert_eq!(body["why"]["mira"], "no_answer", "{body}");
        }
    }
}

/// Tries that never reached a client count for nothing; the one that may have is the last.
#[tokio::test]
async fn after_turns_never_sent_an_unknown_one_is_the_last() {
    let mut fx = TestFixture::new("lost-unsent-then-sent");
    fx.set_crew(
        vec![json!({ "id": "mira", "subscriptionId": "sub-1", "machineId": "local" })],
        vec![json!({ "id": "sub-1", "profileId": "prof-1" })],
    );
    let asked = Arc::new(AtomicUsize::new(0));
    fx.state.outcomes = Arc::new(move |_, _| {
        let lost = if asked.fetch_add(1, Ordering::SeqCst) < 3 {
            "not_sent"
        } else {
            "unknown"
        };
        Some(json!({ "outcome": lost }))
    });
    let runner = MockRunner::new(&[("mira", binding_a())], |_, _| {
        Box::pin(async { Err(DeliveryError::Status(StatusCode::BAD_GATEWAY)) })
    });
    fx.send_plain("mira", "a", "One", binding_a()).await;
    for _ in 0..5 {
        run_tick(&fx, runner.clone()).await;
        run_tick(&fx, runner.clone()).await;
        fx.advance(300_000);
    }
    assert_eq!(runner.count(), 4);
}

/// A busy agent is told of only when the letter has waited: one taken at the next try says nothing.
#[tokio::test]
async fn a_busy_agent_is_told_of_after_a_quarter_of_a_minute() {
    let mut fx = TestFixture::new("busy-told");
    fx.set_crew(
        vec![json!({ "id": "mira", "subscriptionId": "sub-1", "machineId": "local" })],
        vec![json!({ "id": "sub-1", "profileId": "prof-1" })],
    );
    let runner = MockRunner::new(&[("mira", binding_a())], |_, _| {
        Box::pin(async { Err(DeliveryError::Busy) })
    });
    fx.send_plain("mira", "a", "One", binding_a()).await;
    for (wait, told) in [(0, Value::Null), (15_000, json!("busy"))] {
        fx.advance(wait);
        run_tick(&fx, runner.clone()).await;
        let access = Some(super::tests::owner_access());
        let (_, body) = fx.call(Method::GET, "/summary", access, None).await;
        assert_eq!(body["why"]["mira"], told, "{body}");
    }
}

/// A letter the line did not take goes again in seconds, once, and is not said to have been here before.
#[tokio::test]
async fn a_letter_a_busy_line_did_not_take_goes_again_as_a_new_one() {
    let mut fx = TestFixture::new("busy-again");
    fx.set_crew(
        vec![json!({ "id": "mira", "subscriptionId": "sub-1", "machineId": "local" })],
        vec![json!({ "id": "sub-1", "profileId": "prof-1" })],
    );
    let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let first = asked.clone();
    let runner = MockRunner::new(&[("mira", binding_a())], move |_, _| {
        let busy = first.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0;
        Box::pin(async move {
            if busy {
                Err(DeliveryError::Busy)
            } else {
                Ok("Done".to_owned())
            }
        })
    });
    fx.send_plain("mira", "a", "One", binding_a()).await;
    run_tick(&fx, runner.clone()).await;
    fx.advance(5_000);
    run_tick(&fx, runner.clone()).await;
    run_tick(&fx, runner.clone()).await;
    assert_eq!(runner.count(), 2);
    let contexts = runner.contexts.lock().unwrap();
    assert!(
        !contexts[1].contains("may have reached you"),
        "{}",
        contexts[1]
    );
}

/// A start that keeps failing with no reason is told to the officer once, after ten minutes.
#[tokio::test]
async fn a_start_failing_without_a_reason_is_told_after_ten_minutes() {
    let (mut fx, runner, _) = planning("approve-silent");
    say(&fx, &runner, "r1", "A").await;
    say(&fx, &runner, "r2", "GO").await;
    let told = |runner: &Arc<MockRunner>| {
        let contexts = runner.contexts.lock().unwrap();
        contexts
            .iter()
            .filter(|c| c.contains("without a reason"))
            .count()
    };
    run_tick(&fx, runner.clone()).await;
    off_tab_worker::hire_round(fx.state.clone()).await;
    let start = fx.state.answers_owed("mira").await[0]["requestId"]
        .as_str()
        .unwrap()
        .to_owned();
    let round = async |fx: &TestFixture| {
        fx.state.off_tab.forget_cooldown(&start);
        off_tab_worker::hire_round(fx.state.clone()).await;
        run_tick(fx, runner.clone()).await;
    };
    // Ten minutes that hold a pause or a restart are not ten minutes of failing.
    fx.advance(600_000);
    fx.set_pause(2);
    round(&fx).await;
    fx.advance(600_000);
    fx.restart();
    round(&fx).await;
    assert_eq!(told(&runner), 0);
    for _ in 0..2 {
        fx.advance(600_000);
        round(&fx).await;
    }
    assert_eq!(told(&runner), 1);
}

#[tokio::test]
async fn letters_written_while_the_computer_is_away_go_in_one_turn_when_it_is_back() {
    let fx = TestFixture::new("away");
    let back = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let online = back.clone();
    let runner = MockRunner::new(&[("mira", binding_a())], move |_, t| {
        let up = online.load(Ordering::SeqCst);
        Box::pin(async move {
            if up {
                Ok(format!("ACK:{t}"))
            } else {
                Err(DeliveryError::Away)
            }
        })
    });
    let first = fx.send_plain("mira", "r1", "First", binding_a()).await;
    run_tick(&fx, runner.clone()).await;
    let second = fx.send_plain("mira", "r2", "Second", binding_a()).await;
    // Asked a moment ago: the computer is left alone for now.
    run_tick(&fx, runner.clone()).await;
    assert_eq!(runner.count(), 1);
    back.store(true, Ordering::SeqCst);
    fx.state.off_tab.forget_cooldown("mira");
    run_tick(&fx, runner.clone()).await;
    run_tick(&fx, runner.clone()).await;
    assert_eq!(runner.count(), 2);
    assert!(runner.request(1).starts_with("batch-"));
    assert_eq!(fx.letter("mira", &first).await["agentReceipt"], true);
    assert_eq!(fx.letter("mira", &second).await["agentReceipt"], true);
}

/// message-media that takes every file.
fn taking(
    _: &Principal,
    op: &str,
    input: Value,
) -> Result<Value, app_platform::operations::OperationError> {
    if op != "attach" {
        return Ok(json!({ "hearing": false }));
    }
    let files: Vec<Value> = input["files"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|f| json!({ "id": f["id"], "size": 5, "type": "image/png", "name": "a.png" }))
        .collect();
    Ok(json!({ "outcome": "attached", "files": files, "taken": [] }))
}

/// The program is given the files a message ends with: those of each letter must stand there.
#[tokio::test]
async fn letters_given_together_bring_the_files_of_them_all() {
    let mut fx = TestFixture::new("batch-files");
    fx.state.media = taking;
    fx.restart_app();
    let line = |id: &str| format!("[[hh-file:{}:5:image/png:a.png]]", id.repeat(32));
    let three = [line("b"), line("c"), line("d")].join("\n");
    for (id, text) in [
        ("f1", format!("Look\n\n{}", line("a"))),
        ("f2", three.clone()),
        ("f3", "What is there?".to_owned()),
        ("f4", format!("And this\n\n{}", line("e"))),
    ] {
        fx.send_plain("mira", id, &text, binding_a()).await;
    }
    let runner = MockRunner::new(&[("mira", binding_a())], |_, _| {
        Box::pin(async { Ok("Ok".into()) })
    });
    run_tick(&fx, runner.clone()).await;
    run_tick(&fx, runner.clone()).await;
    let given: Vec<String> = runner.rec().into_iter().map(|(.., text)| text).collect();
    assert_eq!(given.len(), 2, "{given:?}");
    let (words, files) = trailing(&given[0]);
    assert!(words.contains("Look") && words.ends_with("What is there?"));
    assert!(!words.contains("hh-file"), "{words}");
    assert_eq!(files.join("\n"), format!("{}\n{three}", line("a")));
    // A program takes no more than four files at once: the fifth goes with the next turn.
    assert_eq!(given[1], format!("And this\n\n{}", line("e")));
}

/// A reminder asked from Telegram is set by the server with no page open, once for the letter, over a restart
/// too; a refused one is one line for the person and a letter for the agent.
#[tokio::test]
async fn a_timer_of_an_answer_is_set_once_by_the_server() {
    for (tag, refused, who) in [
        ("timer-set", false, "captain"),
        ("timer-refused", true, "captain"),
        ("timer-guest", false, "mate"),
    ] {
        let mut fx = TestFixture::new(tag);
        let crew = json!({ "locale": "en", "timeZone": "Europe/Lisbon",
            "members": [{ "id": "mira", "name": "Mira" }, { "id": "kai", "name": "Kai" }] });
        fx.state = fx
            .state
            .with_groups(groups::Sources::fixed(Vec::new(), crew));
        let asked: Arc<Mutex<Vec<Value>>> = Arc::default();
        let sink = asked.clone();
        fx.state.hiring = Arc::new(move |input| {
            if input["do"] != "schedule" {
                return json!({});
            }
            sink.lock().unwrap().push(input.clone());
            match refused {
                true => json!({ "refused": "no such member" }),
                false => json!({}),
            }
        });
        let answer =
            r#"{"action":"schedule","order":"Stretch","minutes":5,"once":true,"for":"@Kai"}"#;
        let runner = MockRunner::new(&[("mira", binding_a())], move |_, _| {
            Box::pin(async move { Ok(answer.to_owned()) })
        });
        let body = json!({ "id": "r1", "text": "Remind Kai in five minutes", "source": "telegram",
            "scope": format!("direct:{who}"), "binding": binding_a(),
            "sender": { "kind": "person", "id": who, "name": who } });
        let (status, sent) = fx
            .call(Method::POST, "/mira/send", Some(owner_access()), Some(body))
            .await;
        assert_eq!(status, StatusCode::CREATED, "{sent}");
        let id = sent["letter"]["id"].as_str().unwrap().to_owned();
        run_tick(&fx, runner.clone()).await;
        let said = fx.letter("mira", &id).await["responseText"].clone();
        fx.restart();
        run_tick(&fx, runner).await;
        let asked = asked.lock().unwrap().clone();
        assert_eq!(asked[0]["requestId"], "r1", "{tag}");
        assert_eq!(asked[0]["targetAgentId"], "kai");
        assert_eq!(asked[0]["minutes"], 5);
        assert_eq!(asked[0]["userInstruction"], "Remind Kai in five minutes");
        // An invited person's timer says whom to tell; the captain's is the order alone.
        let order = asked[0]["order"].as_str().unwrap();
        assert_eq!(order.contains(r#""to":"mate""#), who == "mate", "{order}");
        if refused {
            assert_eq!(said, "The reminder was not set.");
        } else {
            assert_eq!(said, "In 5 min: Stretch");
            assert_eq!(asked.len(), 1);
        }
    }
}
