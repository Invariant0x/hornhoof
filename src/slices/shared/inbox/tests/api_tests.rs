//! Tests of `logic/api.rs`: moved out of its inline `mod tests` as is, no new logic.

use super::*;
use app_core::access::Principal;
use axum::{
    body::{Body, to_bytes},
    http::Method,
};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};
use tower::ServiceExt;

static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

pub(super) struct TempDir(pub(super) PathBuf);

impl TempDir {
    pub(super) fn new(tag: &str) -> Self {
        let n = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let p =
            std::env::temp_dir().join(format!("hornhoof-inbox-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(super) fn make_access(user: Option<Principal>, external: bool) -> Access {
    Access {
        user,
        external,
        begin: Arc::new(|_| None),
        end: Arc::new(String::new),
    }
}

pub(super) fn owner_access() -> Access {
    make_access(
        Some(Principal {
            id: "captain".into(),
            name: "Captain".into(),
            email: "captain@example.test".into(),
            owner: true,
        }),
        false,
    )
}

/// A state whose lost turns read as unknown: a unit test has no installed providers to ask.
pub(super) fn unasked(mut state: InboxState) -> InboxState {
    state.outcomes = Arc::new(|_, _| Some(json!({ "outcome": "unknown" })));
    state
}

pub(super) struct Harness {
    pub(super) tmp: TempDir,
    pub(super) app: Router,
    pub(super) now: Arc<AtomicU64>,
}

impl Harness {
    pub(super) fn new(tag: &str) -> Self {
        let tmp = TempDir::new(tag);
        let now = Arc::new(AtomicU64::new(1_000_000));
        let clock_ref = now.clone();
        let store = Store::new(tmp.0.clone(), 64 * 1024 * 1024);
        let state = InboxState::new(store, Arc::new(move || clock_ref.load(Ordering::SeqCst)));
        Self {
            tmp,
            app: router_with_state(unasked(state)),
            now,
        }
    }

    pub(super) async fn call(
        &self,
        method: Method,
        uri: &str,
        access: Option<Access>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut builder = Request::builder().method(method).uri(uri);
        let req_body = if let Some(v) = body {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(serde_json::to_vec(&v).unwrap())
        } else {
            Body::empty()
        };
        let mut req = builder.body(req_body).unwrap();
        if let Some(a) = access {
            req.extensions_mut().insert(a);
        }
        let res = self.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = to_bytes(res.into_body(), 2 * 1024 * 1024).await.unwrap();
        let val = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, val)
    }
}

pub(super) fn binding_a() -> Value {
    json!({ "subscriptionId": "sub-1", "profileId": "prof-1", "machineId": "local" })
}

fn harness_excluding(tag: &str, gone: Arc<std::sync::atomic::AtomicBool>) -> Harness {
    let tmp = TempDir::new(tag);
    let now = Arc::new(AtomicU64::new(1_000_000));
    let clock_ref = now.clone();
    let state = InboxState::new(
        Store::new(tmp.0.clone(), 64 * 1024 * 1024),
        Arc::new(move || clock_ref.load(Ordering::SeqCst)),
    )
    .with_excluded(Arc::new(move |id| {
        id == "zed" && gone.load(Ordering::SeqCst)
    }));
    Harness {
        tmp,
        app: router_with_state(state),
        now,
    }
}

#[tokio::test]
async fn an_answer_received_during_a_pause_is_kept_and_confirmed_after_resume_without_a_second_call()
 {
    let paused = Arc::new(AtomicU64::new(0));
    let tmp = TempDir::new("parked");
    let now = Arc::new(AtomicU64::new(1_000_000));
    let (clock_ref, epoch_ref) = (now.clone(), paused.clone());
    let state = InboxState::with_pause(
        Store::new(tmp.0.clone(), 64 * 1024 * 1024),
        Arc::new(move || clock_ref.load(Ordering::SeqCst)),
        Arc::new(move || epoch_ref.load(Ordering::SeqCst)),
    );
    let h = Harness {
        tmp,
        app: router_with_state(state),
        now: now.clone(),
    };
    let letter = |id: &str| json!({ "id": id, "text": id, "source": "captain", "scope": "direct:captain", "binding": binding_a() });
    let post = |uri: &'static str, body: Value| {
        h.call(Method::POST, uri, Some(owner_access()), Some(body))
    };
    assert_eq!(
        post("/mira/send", letter("p1")).await.0,
        StatusCode::CREATED
    );
    let (_, claimed) = post("/mira/claim", json!({ "binding": binding_a() })).await;
    let claim_id = claimed["batch"]["claimId"].as_str().unwrap().to_owned();
    let complete =
        json!({ "claimId": claim_id, "responseText": "paid answer", "binding": binding_a() });

    paused.store(1, Ordering::SeqCst); // pause starts while the model is working
    let (status, body) = post("/mira/complete", complete.clone()).await;
    assert_eq!(
        (status, body["code"].as_str(), body["parked"].as_bool()),
        (StatusCode::SERVICE_UNAVAILABLE, Some("paused"), Some(true)),
        "{body}"
    );
    let (_, page) = h
        .call(Method::GET, "/mira/page", Some(owner_access()), None)
        .await;
    assert_eq!(
        page["letters"][0]["agentReceipt"],
        json!(false),
        "not confirmed during the pause: {page}"
    );

    now.store(1_000_000 + 10 * 60 * 1000, Ordering::SeqCst); // far past any lease
    paused.store(2, Ordering::SeqCst); // resumed
    let (status, body) = post("/mira/complete", complete.clone()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["responseText"], "paid answer");
    let (_, page) = h
        .call(Method::GET, "/mira/page", Some(owner_access()), None)
        .await;
    assert_eq!(page["letters"][0]["agentReceipt"], json!(true));
    assert_eq!(page["status"], "open");
    // the repeat does nothing more and nothing new is claimable
    let (_, again) = post("/mira/claim", json!({ "binding": binding_a() })).await;
    assert_eq!(again["claimed"], json!(false));
}

#[tokio::test]
async fn waiting_letters_are_reported_as_queue_time_without_any_text() {
    use app_core::activity::{Source, State, snapshot};
    let h = Harness::new("queue-signal");
    let who = "queue-signal-bot";
    let state_of = |source: Source, who: &str| {
        snapshot()
            .into_iter()
            .find(|s| s.source == source && s.subject == who)
            .map(|s| s.state)
    };
    let body = |id: &str| json!({ "id": id, "text": id, "source": "captain", "scope": "direct:captain", "binding": binding_a() });
    let url = |action: &str| format!("/{who}/{action}");
    let owner = || Some(owner_access());
    h.call(Method::POST, &url("send"), owner(), Some(body("q1")))
        .await;
    assert_eq!(state_of(Source::Queue, who), Some(State::Waiting));
    // Leaving the queue (claimed) ends the wait.
    let (_, claimed) = h
        .call(
            Method::POST,
            &url("claim"),
            owner(),
            Some(json!({ "binding": binding_a() })),
        )
        .await;
    assert_eq!(claimed["claimed"], json!(true), "{claimed}");
    assert_eq!(state_of(Source::Queue, who), Some(State::Finished));
    // A second letter waits behind the first: queue time again.
    h.call(Method::POST, &url("send"), owner(), Some(body("q2")))
        .await;
    assert_eq!(state_of(Source::Queue, who), Some(State::Waiting));
    // The text of a letter is never part of a signal.
    assert!(snapshot().iter().all(|s| !s.subject.contains("q1")));
}

#[tokio::test]
async fn a_parked_answer_is_confirmed_by_the_next_claim_after_resume() {
    let paused = Arc::new(AtomicU64::new(0));
    let tmp = TempDir::new("parked-claim");
    let epoch_ref = paused.clone();
    let state = InboxState::with_pause(
        Store::new(tmp.0.clone(), 64 * 1024 * 1024),
        Arc::new(|| 1_000_000),
        Arc::new(move || epoch_ref.load(Ordering::SeqCst)),
    );
    let h = Harness {
        tmp,
        app: router_with_state(state),
        now: Arc::new(AtomicU64::new(1_000_000)),
    };
    let letter = |id: &str| json!({ "id": id, "text": id, "source": "captain", "scope": "direct:captain", "binding": binding_a() });
    let post = |uri: &'static str, body: Value| {
        h.call(Method::POST, uri, Some(owner_access()), Some(body))
    };
    post("/mira/send", letter("q1")).await;
    let (_, claimed) = post("/mira/claim", json!({ "binding": binding_a() })).await;
    let claim_id = claimed["batch"]["claimId"].as_str().unwrap().to_owned();
    paused.store(1, Ordering::SeqCst);
    // a changed profile keeps nothing
    let other = json!({ "subscriptionId": "sub-2", "profileId": "prof-2", "machineId": "local" });
    let (_, body) = post(
        "/mira/complete",
        json!({ "claimId": claim_id, "responseText": "x", "binding": other }),
    )
    .await;
    assert_eq!(body["parked"].as_bool(), Some(false), "{body}");
    let (_, body) = post(
        "/mira/complete",
        json!({ "claimId": claim_id, "responseText": "kept", "binding": binding_a() }),
    )
    .await;
    assert_eq!(body["parked"].as_bool(), Some(true));
    paused.store(2, Ordering::SeqCst);
    post("/mira/send", letter("q2")).await;
    let (_, next) = post("/mira/claim", json!({ "binding": binding_a() })).await;
    assert_eq!(next["claimed"], json!(true), "{next}");
    let (_, letter_q1) = h
        .call(Method::GET, "/mira/page", Some(owner_access()), None)
        .await;
    let first = letter_q1["letters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["requestId"] == "q1" || l["text"] == "q1")
        .unwrap()
        .clone();
    assert_eq!(first["agentReceipt"], json!(true), "{first}");
}

#[tokio::test]
async fn a_parked_answer_survives_a_restart_during_the_pause_and_is_confirmed_once_after_resume() {
    let dir = TempDir::new("parked-restart");
    let epoch = Arc::new(AtomicU64::new(0));
    let start = |epoch: Arc<AtomicU64>| {
        router_with_state(InboxState::with_pause(
            Store::new(dir.0.clone(), 64 * 1024 * 1024),
            Arc::new(|| 1_000_000),
            Arc::new(move || epoch.load(Ordering::SeqCst)),
        ))
    };
    let h = Harness {
        tmp: TempDir::new("parked-restart-unused"),
        app: start(epoch.clone()),
        now: Arc::new(AtomicU64::new(1_000_000)),
    };
    let post = |app: &Router, uri: &'static str, body: Value| {
        let h = Harness {
            tmp: TempDir::new("unused"),
            app: app.clone(),
            now: h.now.clone(),
        };
        async move {
            h.call(Method::POST, uri, Some(owner_access()), Some(body))
                .await
        }
    };
    let letter = json!({ "id": "q1", "text": "q1", "source": "captain", "scope": "direct:captain", "binding": binding_a() });
    post(&h.app, "/mira/send", letter).await;
    let (_, claimed) = post(&h.app, "/mira/claim", json!({ "binding": binding_a() })).await;
    let claim_id = claimed["batch"]["claimId"].as_str().unwrap().to_owned();
    epoch.store(1, Ordering::SeqCst); // paused
    let complete =
        json!({ "claimId": claim_id, "responseText": "kept answer", "binding": binding_a() });
    let (status, body) = post(&h.app, "/mira/complete", complete.clone()).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(body["parked"].as_bool(), Some(true));

    // The server restarts while still paused: a fresh state over the same data directory.
    let restarted = start(epoch.clone());
    let (status, body) = post(&restarted, "/mira/claim", json!({ "binding": binding_a() })).await;
    assert_eq!(
        status,
        StatusCode::SERVICE_UNAVAILABLE,
        "paused after the restart: {body}"
    );

    epoch.store(2, Ordering::SeqCst); // resumed
    let (_, claim) = post(&restarted, "/mira/claim", json!({ "binding": binding_a() })).await;
    assert_eq!(
        claim["claimed"],
        json!(false),
        "the parked answer is confirmed, nothing is re-asked: {claim}"
    );
    let probe = Harness {
        tmp: TempDir::new("unused-2"),
        app: restarted.clone(),
        now: h.now.clone(),
    };
    let (_, page) = probe
        .call(Method::GET, "/mira/page", Some(owner_access()), None)
        .await;
    let first = &page["letters"][0];
    assert_eq!(first["agentReceipt"], json!(true), "{first}");
    assert_eq!(first["responseText"], "kept answer", "{first}");
    assert_eq!(
        first["attempts"],
        json!(1),
        "one attempt, no second call: {first}"
    );
}

#[tokio::test]
async fn plan_schedule_action_instructions_are_stored_with_the_letter_and_survive_a_restart_a_command_does_not()
 {
    let tmp = TempDir::new("instruction");
    let make = |dir: &std::path::Path| {
        router_with_state(InboxState::new(
            Store::new(dir.to_path_buf(), 64 * 1024 * 1024),
            Arc::new(|| 1_000_000),
        ))
    };
    let h = Harness {
        tmp,
        app: make(&TempDir::new("instruction-unused").0),
        now: Arc::new(AtomicU64::new(1_000_000)),
    };
    let h = Harness {
        app: make(&h.tmp.0),
        ..h
    };
    let send = |id: &str, kind: &str, instruction: Value| {
        json!({ "id": id, "text": "same text", "source": "captain", "scope": format!("direct:{id}"),
            "deliveryKind": kind, "hasOverride": true, "instruction": instruction, "binding": binding_a() })
    };
    let secret = json!({ "kind": "plan", "instructions": "use token sk-test-1234" });
    for (id, kind) in [("i-plan", "plan"), ("i-cmd", "command")] {
        let (status, _) = h
            .call(
                Method::POST,
                "/mira/send",
                Some(owner_access()),
                Some(send(id, kind, secret.clone())),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED);
    }
    let big = json!({ "instructions": "x".repeat(MAX_INSTRUCTION_BYTES + 1) });
    let (status, _) = h
        .call(
            Method::POST,
            "/mira/send",
            Some(owner_access()),
            Some(send("i-big", "action", big)),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "too large");

    // the server restarts: a new state over the same store
    let h = Harness {
        app: make(&h.tmp.0),
        ..h
    };
    let (_, page) = h
        .call(Method::GET, "/mira/page", Some(owner_access()), None)
        .await;
    assert!(
        !page.to_string().contains("sk-test-1234"),
        "a page never carries instructions"
    );
    let (_, claimed) = h
        .call(
            Method::POST,
            "/mira/claim",
            Some(owner_access()),
            Some(json!({ "binding": binding_a() })),
        )
        .await;
    let letters = &claimed["batch"]["letters"];
    assert_eq!(
        letters.as_array().unwrap().len(),
        1,
        "a plan is never batched with the command"
    );
    assert_eq!(letters[0]["requestId"], "i-plan");
    assert_eq!(
        letters[0]["instruction"], secret,
        "the plan instruction came back after the restart"
    );
    let claim_id = claimed["batch"]["claimId"].as_str().unwrap();
    let (status, _) = h
        .call(
            Method::POST,
            "/mira/complete",
            Some(owner_access()),
            Some(json!({ "claimId": claim_id, "responseText": "ok", "binding": binding_a() })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (_, next) = h
        .call(
            Method::POST,
            "/mira/claim",
            Some(owner_access()),
            Some(json!({ "binding": binding_a() })),
        )
        .await;
    assert_eq!(next["batch"]["letters"][0]["requestId"], "i-cmd");
    assert!(
        next["batch"]["letters"][0].get("instruction").is_none(),
        "a command keeps none, it needs the owner again"
    );
    let stored =
        std::fs::read_to_string(h.tmp.0.join("inbox").join("mira.json")).expect("the mailbox file");
    assert!(stored.contains("i-cmd"));
    assert!(
        !stored.contains("sk-test-1234"),
        "dropped from storage once completed or never kept"
    );
}

#[tokio::test]
async fn publicity_is_a_stored_field_and_an_old_mailbox_without_it_falls_back_to_the_text() {
    let tmp = TempDir::new("public-field");
    let h = Harness {
        app: router_with_state(InboxState::new(
            Store::new(tmp.0.clone(), 64 * 1024 * 1024),
            Arc::new(|| 1_000_000),
        )),
        tmp,
        now: Arc::new(AtomicU64::new(1_000_000)),
    };
    let say = |id: &str, text: &str| json!({ "id": id, "text": text, "source": "captain", "scope": "direct:captain", "binding": binding_a() });
    for (id, text, reply) in [
        ("n1", "Speed?", "12 knots"),
        ("n2", "Brief please", "{\"title\":\"x\",\"tasks\":[]}"),
    ] {
        h.call(
            Method::POST,
            "/mira/send",
            Some(owner_access()),
            Some(say(id, text)),
        )
        .await;
        let (_, c) = h
            .call(
                Method::POST,
                "/mira/claim",
                Some(owner_access()),
                Some(json!({ "binding": binding_a() })),
            )
            .await;
        let claim_id = c["batch"]["claimId"].as_str().unwrap();
        h.call(
            Method::POST,
            "/mira/complete",
            Some(owner_access()),
            Some(json!({ "claimId": claim_id, "responseText": reply, "binding": binding_a() })),
        )
        .await;
    }
    let file = h.tmp.0.join("inbox").join("mira.json");
    let mut doc: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    fn flags(v: &Value, out: &mut Vec<bool>) {
        match v {
            Value::Object(m) => {
                for (k, x) in m {
                    match (k.as_str(), x.as_bool()) {
                        ("public", Some(b)) => out.push(b),
                        _ => flags(x, out),
                    }
                }
            }
            Value::Array(a) => a.iter().for_each(|x| flags(x, out)),
            _ => {}
        }
    }
    let mut found = Vec::new();
    flags(&doc, &mut found);
    found.sort();
    assert_eq!(
        found,
        [false, true],
        "the plain talk is public, the JSON suggestion is not: {doc}"
    );
    let (_, page) = h
        .call(Method::GET, "/mira/page", Some(owner_access()), None)
        .await;
    assert_eq!(
        page["conversation"].as_array().unwrap().len(),
        2,
        "only n1: {page}"
    );

    // an old mailbox: the same letters without the field are judged by their text
    fn strip(v: &mut Value) {
        match v {
            Value::Object(m) => {
                m.remove("public");
                m.values_mut().for_each(strip);
            }
            Value::Array(a) => a.iter_mut().for_each(strip),
            _ => {}
        }
    }
    strip(&mut doc);
    std::fs::write(&file, serde_json::to_string(&doc).unwrap()).unwrap();
    let (_, page) = h
        .call(Method::GET, "/mira/page", Some(owner_access()), None)
        .await;
    let said: Vec<&str> = page["conversation"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["text"].as_str())
        .collect();
    assert_eq!(said, ["Speed?", "12 knots"], "{page}");
}

#[tokio::test]
async fn an_excluded_recipient_takes_no_new_letters_gives_none_and_keeps_its_history() {
    let gone = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let h = harness_excluding("excluded", gone.clone());
    let letter = |id: &str| json!({ "id": id, "text": id, "source": "captain", "scope": "direct:captain", "binding": binding_a() });
    let post = |uri: &'static str, body: Value| {
        h.call(Method::POST, uri, Some(owner_access()), Some(body))
    };
    assert_eq!(post("/zed/send", letter("l1")).await.0, StatusCode::CREATED);
    assert_eq!(post("/zed/send", letter("l2")).await.0, StatusCode::CREATED);
    let (_, claimed) = post("/zed/claim", json!({ "binding": binding_a() })).await;
    let claim_id = claimed["batch"]["claimId"].as_str().unwrap().to_owned();

    gone.store(true, Ordering::SeqCst);
    let (status, body) = post("/zed/send", letter("l3")).await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("excluded")),
        "{body}"
    );
    let (status, body) = post(
        "/zed/complete",
        json!({ "claimId": claim_id, "responseText": "done", "binding": binding_a() }),
    )
    .await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("excluded")),
        "{body}"
    );
    let (status, _) = post("/zed/claim", json!({ "binding": binding_a() })).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, page) = h
        .call(Method::GET, "/zed/page", Some(owner_access()), None)
        .await;
    assert_eq!(status, StatusCode::OK, "history stays readable");
    let ids: Vec<&str> = page["letters"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|l| l["requestId"].as_str().or(l["id"].as_str()))
        .collect();
    assert_eq!(ids.len(), 2, "{page}");
    assert!(
        page["letters"]
            .as_array()
            .unwrap()
            .iter()
            .all(|l| l["agentReceipt"] != json!(true)),
        "nothing was confirmed"
    );
    // someone else is not affected
    assert_eq!(post("/amy/send", letter("l1")).await.0, StatusCode::CREATED);
}

#[tokio::test]
async fn enforces_local_signed_in_owner_only() {
    let h = Harness::new("access");
    assert_eq!(
        h.call(Method::GET, "/", None, None).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        h.call(Method::GET, "/", Some(make_access(None, false)), None)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    let guest = Principal {
        id: "crew".into(),
        name: "Crew".into(),
        email: "crew@example.test".into(),
        owner: false,
    };
    assert_eq!(
        h.call(
            Method::GET,
            "/",
            Some(make_access(Some(guest), false)),
            None
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        h.call(
            Method::GET,
            "/",
            Some(make_access(owner_access().user, true)),
            None
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let (status, val) = h.call(Method::GET, "/", Some(owner_access()), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(val["ready"], true);
}

#[tokio::test]
async fn the_same_opening_in_another_language_is_the_same_letter_and_other_kinds_still_conflict() {
    let h = Harness::new("opening-lang");
    let a = owner_access();
    let send = |id: &'static str, text: &'static str, kind: &'static str| {
        let h = &h;
        let a = a.clone();
        async move {
            h.call(
                Method::POST,
                "/nav/send",
                Some(a),
                Some(json!({
                    "id": id, "text": text, "deliveryKind": kind, "hasOverride": true,
                    "source": "captain", "scope": "direct:captain", "binding": binding_a(),
                })),
            )
            .await
        }
    };
    let (s1, first) = send("opening_1", "Hello", "opening").await;
    assert_eq!(s1, StatusCode::CREATED);
    // The interface language changed: same id, other text. Nothing new, nothing rewritten.
    let (s2, again) = send("opening_1", "Привет", "opening").await;
    assert_eq!(s2, StatusCode::OK);
    assert_eq!(again["created"], false);
    assert_eq!(again["letter"]["id"], first["letter"]["id"]);
    assert_eq!(again["letter"]["text"], "Hello");
    let (_, page) = h
        .call(Method::GET, "/nav/page?limit=10", Some(a.clone()), None)
        .await;
    assert_eq!(page["total"], 1);
    // Other kinds keep the strict check.
    let (c1, _) = send("dialogue_1", "One", "dialogue").await;
    assert_eq!(c1, StatusCode::CREATED);
    let (c2, conflict) = send("dialogue_1", "Two", "dialogue").await;
    assert_eq!(c2, StatusCode::CONFLICT);
    assert_eq!(conflict["code"], "idempotency_conflict");
    let (m1, _) = send("command_1", "Run", "command").await;
    assert_eq!(m1, StatusCode::CREATED);
    let (m2, conflict) = send("command_1", "Run again", "command").await;
    assert_eq!(m2, StatusCode::CONFLICT);
    assert_eq!(conflict["code"], "idempotency_conflict");
    // An opening that names the id of a letter of another kind does not take it over.
    let (o, conflict) = send("command_1", "Hello", "opening").await;
    assert_eq!(o, StatusCode::CONFLICT);
    assert_eq!(conflict["code"], "idempotency_conflict");
    let (_, page) = h
        .call(Method::GET, "/nav/page?limit=10", Some(a), None)
        .await;
    assert_eq!(page["total"], 3);
}

#[tokio::test]
async fn idempotent_send_fifo_aggregation_and_conversation_isolation() {
    let h = Harness::new("fifo");
    let a = owner_access();

    let (s1, l1) = h
        .call(
            Method::POST,
            "/nav/send",
            Some(a.clone()),
            Some(json!({
                "id": "r1",
                "text": "Check chart",
                "source": "captain",
                "scope": "chat:1",
                "binding": binding_a(),
            })),
        )
        .await;
    assert_eq!(s1, StatusCode::CREATED);
    assert_eq!(l1["created"], true);

    let (s1_dup, l1_dup) = h
        .call(
            Method::POST,
            "/nav/send",
            Some(a.clone()),
            Some(json!({
                "id": "r1",
                "text": "Check chart",
                "source": "captain",
                "scope": "chat:1",
                "binding": binding_a(),
            })),
        )
        .await;
    assert_eq!(s1_dup, StatusCode::OK);
    assert_eq!(l1_dup["created"], false);
    assert_eq!(l1_dup["letter"]["id"], l1["letter"]["id"]);

    let (s1_conf, _) = h
        .call(
            Method::POST,
            "/nav/send",
            Some(a.clone()),
            Some(json!({
                "id": "r1",
                "text": "Different text",
                "source": "captain",
                "scope": "chat:1",
                "binding": binding_a(),
            })),
        )
        .await;
    assert_eq!(s1_conf, StatusCode::CONFLICT);

    assert_eq!(
        h.call(
            Method::POST,
            "/nav/send",
            Some(a.clone()),
            Some(json!({
                "id": "r2",
                "text": "Also check wind",
                "source": "captain",
                "scope": "chat:1",
                "binding": binding_a(),
            })),
        )
        .await
        .0,
        StatusCode::CREATED
    );

    assert_eq!(
        h.call(
            Method::POST,
            "/nav/send",
            Some(a.clone()),
            Some(json!({
                "id": "r3",
                "text": "Other thread",
                "source": "meeting",
                "scope": "chat:2",
                "binding": binding_a(),
            })),
        )
        .await
        .0,
        StatusCode::CREATED
    );

    let (cs, claimed) = h
        .call(
            Method::POST,
            "/nav/claim",
            Some(a.clone()),
            Some(json!({ "binding": binding_a(), "holder": "tab-1" })),
        )
        .await;
    assert_eq!(cs, StatusCode::OK);
    assert_eq!(claimed["claimed"], true);
    let letters = claimed["batch"]["letters"].as_array().unwrap();
    assert_eq!(letters.len(), 2);
    assert_eq!(letters[0]["requestId"], "r1");
    assert_eq!(letters[1]["requestId"], "r2");

    let (cs2, busy) = h
        .call(
            Method::POST,
            "/nav/claim",
            Some(a.clone()),
            Some(json!({ "binding": binding_a(), "holder": "tab-2" })),
        )
        .await;
    assert_eq!(cs2, StatusCode::CONFLICT);
    assert_eq!(busy["code"], "busy");

    let claim_id = claimed["batch"]["claimId"].as_str().unwrap();
    let (comp_s, _) = h
        .call(
            Method::POST,
            "/nav/complete",
            Some(a.clone()),
            Some(json!({
                "claimId": claim_id,
                "responseText": "Chart and wind checked.",
                "binding": binding_a(),
            })),
        )
        .await;
    assert_eq!(comp_s, StatusCode::OK);

    let (replay_s, replay) = h
        .call(
            Method::POST,
            "/nav/send",
            Some(a.clone()),
            Some(json!({
                "id": "r1",
                "text": "Check chart",
                "source": "captain",
                "scope": "chat:1",
                "binding": binding_a(),
            })),
        )
        .await;
    assert_eq!(replay_s, StatusCode::OK);
    assert_eq!(replay["letter"]["deliveryState"], "completed");
    assert_eq!(replay["letter"]["responseText"], "Chart and wind checked.");

    let (cs3, claimed3) = h
        .call(
            Method::POST,
            "/nav/claim",
            Some(a.clone()),
            Some(json!({ "binding": binding_a(), "holder": "tab-1" })),
        )
        .await;
    assert_eq!(cs3, StatusCode::OK);
    let letters3 = claimed3["batch"]["letters"].as_array().unwrap();
    assert_eq!(letters3.len(), 1);
    assert_eq!(letters3[0]["requestId"], "r3");
}

#[tokio::test]
async fn human_read_and_agent_receipt_are_separate() {
    let h = Harness::new("read-vs-receipt");
    let a = owner_access();

    let (_, sent) = h
        .call(
            Method::POST,
            "/ops/send",
            Some(a.clone()),
            Some(json!({
                "id": "m1",
                "text": "Inspect hull",
                "binding": binding_a(),
            })),
        )
        .await;
    let lid = sent["letter"]["id"].as_str().unwrap().to_owned();

    let (rs, rval) = h
        .call(
            Method::POST,
            "/ops/read",
            Some(a.clone()),
            Some(json!({ "ids": [&lid] })),
        )
        .await;
    assert_eq!(rs, StatusCode::OK);
    assert_eq!(rval["unreadCount"], 0);

    let (cs, claimed) = h
        .call(
            Method::POST,
            "/ops/claim",
            Some(a.clone()),
            Some(json!({ "binding": binding_a() })),
        )
        .await;
    assert_eq!(cs, StatusCode::OK);
    assert_eq!(claimed["claimed"], true);
    assert_eq!(claimed["batch"]["letters"][0]["id"], lid);
    assert_eq!(claimed["batch"]["letters"][0]["unread"], false);
    assert_eq!(claimed["batch"]["letters"][0]["agentReceipt"], false);

    let claim_id = claimed["batch"]["claimId"].as_str().unwrap().to_owned();
    assert_eq!(
        h.call(
            Method::POST,
            "/ops/complete",
            Some(a.clone()),
            Some(json!({
                "claimId": claim_id,
                "responseText": "Hull intact",
                "binding": binding_a(),
            })),
        )
        .await
        .0,
        StatusCode::OK
    );

    let (_, sent2) = h
        .call(
            Method::POST,
            "/ops/send",
            Some(a.clone()),
            Some(json!({
                "id": "m2",
                "text": "Check radar",
                "binding": binding_a(),
            })),
        )
        .await;
    let lid2 = sent2["letter"]["id"].as_str().unwrap().to_owned();
    let (_, c2) = h
        .call(
            Method::POST,
            "/ops/claim",
            Some(a.clone()),
            Some(json!({ "binding": binding_a() })),
        )
        .await;
    assert_eq!(
        h.call(
            Method::POST,
            "/ops/complete",
            Some(a.clone()),
            Some(json!({
                "claimId": c2["batch"]["claimId"].as_str().unwrap(),
                "responseText": "Radar clear",
                "binding": binding_a(),
            })),
        )
        .await
        .0,
        StatusCode::OK
    );

    let (_, p) = h
        .call(Method::GET, "/ops/page?limit=10", Some(a.clone()), None)
        .await;
    assert_eq!(p["unreadCount"], 1);
    assert_eq!(p["pendingCount"], 0);
    let newest = &p["letters"][0];
    assert_eq!(newest["id"], lid2);
    assert_eq!(newest["unread"], true);
    assert_eq!(newest["agentReceipt"], true);
}

#[tokio::test]
async fn profile_or_machine_shift_refuses_claim_and_complete() {
    let h = Harness::new("binding");
    let a = owner_access();
    let binding_b =
        json!({ "subscriptionId": "sub-2", "profileId": "prof-2", "machineId": "remote-1" });

    h.call(
        Method::POST,
        "/helm/send",
        Some(a.clone()),
        Some(json!({ "id": "h1", "text": "Hold course", "binding": binding_a() })),
    )
    .await;

    let (cs, val) = h
        .call(
            Method::POST,
            "/helm/claim",
            Some(a.clone()),
            Some(json!({ "binding": binding_b })),
        )
        .await;
    assert_eq!(cs, StatusCode::CONFLICT);
    assert_eq!(val["code"], "binding_mismatch");

    let (_, c1) = h
        .call(
            Method::POST,
            "/helm/claim",
            Some(a.clone()),
            Some(json!({ "binding": binding_a() })),
        )
        .await;
    let (comp_s, comp_val) = h
        .call(
            Method::POST,
            "/helm/complete",
            Some(a.clone()),
            Some(json!({
                "claimId": c1["batch"]["claimId"].as_str().unwrap(),
                "responseText": "Aye",
                "binding": binding_b,
            })),
        )
        .await;
    assert_eq!(comp_s, StatusCode::CONFLICT);
    assert_eq!(comp_val["code"], "binding_mismatch");
}

#[tokio::test]
async fn pull_caps_at_sixteen_pages_and_survives_restart() {
    let tmp = TempDir::new("cap16");
    let now = Arc::new(AtomicU64::new(2_000_000));
    let make_app = |tmp_path: PathBuf, clock: Arc<AtomicU64>| {
        let store = Store::new(tmp_path, 64 * 1024 * 1024);
        let state = InboxState::new(store, Arc::new(move || clock.load(Ordering::SeqCst)));
        router_with_state(state)
    };
    let app1 = make_app(tmp.0.clone(), now.clone());
    let a = owner_access();

    for i in 0..20 {
        let mut req = Request::builder()
            .method(Method::POST)
            .uri("/comms/send")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                serde_json::to_vec(&json!({
                    "id": format!("batch-{i:02}"),
                    "text": format!("Note {i}"),
                    "scope": "chat:main",
                    "binding": binding_a(),
                }))
                .unwrap(),
            ))
            .unwrap();
        req.extensions_mut().insert(a.clone());
        let res = app1.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::CREATED);
    }

    // Re-instantiate router against the same on-disk Store (simulates restart)
    let app2 = make_app(tmp.0.clone(), now.clone());

    let mut p_req = Request::get("/comms/page?limit=5")
        .body(Body::empty())
        .unwrap();
    p_req.extensions_mut().insert(a.clone());
    let p_res = app2.clone().oneshot(p_req).await.unwrap();
    assert_eq!(p_res.status(), StatusCode::OK);
    let p_val: Value =
        serde_json::from_slice(&to_bytes(p_res.into_body(), 1024 * 1024).await.unwrap()).unwrap();
    assert_eq!(p_val["total"], 20);
    assert_eq!(p_val["letters"].as_array().unwrap().len(), 5);
    assert_eq!(p_val["more"], true);

    let claim_req = || {
        let mut r = Request::builder()
            .method(Method::POST)
            .uri("/comms/claim")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                serde_json::to_vec(&json!({ "binding": binding_a() })).unwrap(),
            ))
            .unwrap();
        r.extensions_mut().insert(a.clone());
        r
    };
    let (r1, r2) = tokio::join!(
        app2.clone().oneshot(claim_req()),
        app2.clone().oneshot(claim_req()),
    );
    let r1 = r1.unwrap();
    let r2 = r2.unwrap();
    let (ok_res, conflict_res) = if r1.status() == StatusCode::OK {
        (r1, r2)
    } else {
        (r2, r1)
    };
    assert_eq!(ok_res.status(), StatusCode::OK);
    assert_eq!(conflict_res.status(), StatusCode::CONFLICT);
    let c1: Value =
        serde_json::from_slice(&to_bytes(ok_res.into_body(), 1024 * 1024).await.unwrap()).unwrap();
    assert_eq!(c1["batch"]["letters"].as_array().unwrap().len(), 20);

    let mut comp = Request::builder()
        .method(Method::POST)
        .uri("/comms/complete")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({
                "claimId": c1["batch"]["claimId"].as_str().unwrap(),
                "responseText": "Processed 16",
                "binding": binding_a(),
            }))
            .unwrap(),
        ))
        .unwrap();
    comp.extensions_mut().insert(a.clone());
    assert_eq!(
        app2.clone().oneshot(comp).await.unwrap().status(),
        StatusCode::OK
    );

    let r3 = app2.clone().oneshot(claim_req()).await.unwrap();
    assert_eq!(r3.status(), StatusCode::OK);
    let c2: Value =
        serde_json::from_slice(&to_bytes(r3.into_body(), 1024 * 1024).await.unwrap()).unwrap();
    assert_eq!(c2["claimed"], false);
}

#[tokio::test]
async fn native_v2_parity_bad_input_corrupt_state_and_sender_validation() {
    let h = Harness::new("v2-parity");
    let a = owner_access();

    // Invalid recipient & invalid sender id rejected
    assert_eq!(
        h.call(
            Method::POST,
            "/bad.agent/send",
            Some(a.clone()),
            Some(json!({ "id": "r1", "text": "hi", "binding": binding_a() })),
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        h.call(
            Method::POST,
            "/nav/send",
            Some(a.clone()),
            Some(json!({
                "id": "r1",
                "text": "hi",
                "sender": { "kind": "agent", "id": "../escape", "name": "Bad" },
                "binding": binding_a(),
            })),
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    // Invalid sender kind rejected
    assert_eq!(
        h.call(
            Method::POST,
            "/nav/send",
            Some(a.clone()),
            Some(json!({
                "id": "r1",
                "text": "hi",
                "sender": { "kind": "system", "id": "sys", "name": "Sys" },
                "binding": binding_a(),
            })),
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    // Empty text and unknown cursor rejected with 400
    assert_eq!(
        h.call(
            Method::POST,
            "/nav/send",
            Some(a.clone()),
            Some(json!({ "id": "r1", "text": "   ", "binding": binding_a() })),
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        h.call(
            Method::GET,
            "/nav/page?before=missing&limit=5",
            Some(a.clone()),
            None
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    // Non-string department object is stripped (public text only)
    let (ok_s, sent) = h
        .call(
            Method::POST,
            "/nav/send",
            Some(a.clone()),
            Some(json!({
                "id": "pub-1",
                "text": "Public note",
                "sender": {
                    "kind": "agent",
                    "id": "crew-1",
                    "name": "Crew One",
                    "department": { "secretPrompt": "do not store" },
                },
                "binding": binding_a(),
            })),
        )
        .await;
    assert_eq!(ok_s, StatusCode::CREATED);
    assert!(sent["letter"]["sender"]["department"].is_null());

    // Corrupt mailbox entries on disk return 500
    let store = Store::new(h.tmp.0.clone(), 64 * 1024 * 1024);
    let corrupt = MailboxFile {
        entries: json!({ "not": "an array" }),
        ..MailboxFile::default()
    };
    store
        .for_slice(SLICE_ID)
        .unwrap()
        .write_json("inbox/corrupt.json", &corrupt)
        .unwrap();
    assert_eq!(
        h.call(Method::GET, "/corrupt/page?limit=5", Some(a.clone()), None)
            .await
            .0,
        StatusCode::INTERNAL_SERVER_ERROR
    );
}

#[tokio::test]
async fn deadlines_lease_bounds_survive_slow_model_request_over_125s() {
    let h = Harness::new("deadlines");
    let a = owner_access();

    h.call(
        Method::POST,
        "/nav/send",
        Some(a.clone()),
        Some(json!({ "id": "slow-1", "text": "Analyze route", "binding": binding_a() })),
    )
    .await;

    let (cs, claimed) = h
        .call(
            Method::POST,
            "/nav/claim",
            Some(a.clone()),
            Some(json!({ "binding": binding_a() })),
        )
        .await;
    assert_eq!(cs, StatusCode::OK);
    let claimed_at = h.now.load(Ordering::SeqCst);
    assert_eq!(
        claimed["batch"]["expiresAtMs"].as_u64().unwrap(),
        claimed_at + DEFAULT_LEASE_TTL_MS
    );

    // Advance past old 125s boundary and past MODEL_SECS (240s): lease must remain active.
    h.now.fetch_add(250_000, Ordering::SeqCst);
    let (_, page_busy) = h
        .call(Method::GET, "/nav/page?limit=5", Some(a.clone()), None)
        .await;
    assert_eq!(page_busy["status"], "busy");

    let (comp_s, _) = h
        .call(
            Method::POST,
            "/nav/complete",
            Some(a.clone()),
            Some(json!({
                "claimId": claimed["batch"]["claimId"].as_str().unwrap(),
                "responseText": "Route clear",
                "binding": binding_a(),
            })),
        )
        .await;
    assert_eq!(comp_s, StatusCode::OK);

    // Explicit TTL clamps to [MIN_LEASE_TTL_MS, MAX_LEASE_TTL_MS]
    h.call(
        Method::POST,
        "/nav/send",
        Some(a.clone()),
        Some(json!({ "id": "slow-2", "text": "Long watch", "binding": binding_a() })),
    )
    .await;
    let t0 = h.now.load(Ordering::SeqCst);
    let (_, max_claim) = h
        .call(
            Method::POST,
            "/nav/claim",
            Some(a.clone()),
            Some(json!({ "binding": binding_a(), "ttlMs": 999_999 })),
        )
        .await;
    assert_eq!(
        max_claim["batch"]["expiresAtMs"].as_u64().unwrap(),
        t0 + MAX_LEASE_TTL_MS
    );

    // At its term the claim ran out: the letter is back in the queue and waits its time.
    h.now.fetch_add(MAX_LEASE_TTL_MS, Ordering::SeqCst);
    let (exp_s, exp_v) = h
        .call(
            Method::POST,
            "/nav/claim",
            Some(a.clone()),
            Some(json!({ "binding": binding_a() })),
        )
        .await;
    assert_eq!(exp_s, StatusCode::OK);
    assert_eq!(exp_v["claimed"], false);
}

#[tokio::test]
async fn autoqueue_never_combines_directives_and_pause_gates_work() {
    let tmp = TempDir::new("directives-pause");
    let now = Arc::new(AtomicU64::new(3_000_000));
    let pause_epoch = Arc::new(AtomicU64::new(0));
    let store = Store::new(tmp.0.clone(), 64 * 1024 * 1024);
    let clock_ref = now.clone();
    let pause_ref = pause_epoch.clone();
    let state = InboxState::with_pause(
        store,
        Arc::new(move || clock_ref.load(Ordering::SeqCst)),
        Arc::new(move || pause_ref.load(Ordering::SeqCst)),
    );
    let h = Harness {
        tmp,
        app: router_with_state(unasked(state)),
        now,
    };
    let a = owner_access();

    // Queue: plain1, plain2, action1, plan1, plain3 (same scope/sender/binding)
    for (id, text, kind) in [
        ("p1", "Hello", "plain"),
        ("p2", "Update?", "plain"),
        ("a1", "Deploy patch", "action"),
        ("pl1", "Draft roadmap", "plan"),
        ("p3", "Thanks", "plain"),
    ] {
        assert_eq!(
            h.call(
                Method::POST,
                "/ops/send",
                Some(a.clone()),
                Some(json!({
                    "id": id,
                    "text": text,
                    "deliveryKind": kind,
                    "scope": "direct:captain",
                    "binding": binding_a(),
                })),
            )
            .await
            .0,
            StatusCode::CREATED
        );
    }

    // Batch 1 takes every plain letter of the conversation, around the commands
    let (_, c1) = h
        .call(
            Method::POST,
            "/ops/claim",
            Some(a.clone()),
            Some(json!({ "binding": binding_a() })),
        )
        .await;
    let ids1: Vec<&str> = c1["batch"]["letters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["requestId"].as_str().unwrap())
        .collect();
    assert_eq!(ids1, vec!["p1", "p2", "p3"]);

    // Pause mid-flight prevents complete even after quick resume (epoch changed)
    pause_epoch.store(1, Ordering::SeqCst);
    let (p_comp, p_val) = h
        .call(
            Method::POST,
            "/ops/complete",
            Some(a.clone()),
            Some(json!({
                "claimId": c1["batch"]["claimId"].as_str().unwrap(),
                "responseText": "Should not confirm while paused",
                "binding": binding_a(),
            })),
        )
        .await;
    assert_eq!(p_comp, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(p_val["code"], "paused");

    // A failure while paused is recorded like any other
    assert_eq!(
        h.call(
            Method::POST,
            "/ops/fail",
            Some(a.clone()),
            Some(json!({
                "claimId": c1["batch"]["claimId"].as_str().unwrap(),
                "reason": "Paused",
                "ambiguous": true,
            })),
        )
        .await
        .0,
        StatusCode::OK
    );

    // Claim while paused is rejected
    assert_eq!(
        h.call(
            Method::POST,
            "/ops/claim",
            Some(a.clone()),
            Some(json!({ "binding": binding_a() })),
        )
        .await
        .0,
        StatusCode::SERVICE_UNAVAILABLE
    );

    // Unpause (even epoch 2): the letters that failed go first again, their time cleared
    pause_epoch.store(2, Ordering::SeqCst);
    let (_, again) = h
        .call(
            Method::POST,
            "/ops/claim",
            Some(a.clone()),
            Some(json!({ "binding": binding_a() })),
        )
        .await;
    assert_eq!(again["batch"]["letters"].as_array().unwrap().len(), 3);
    let done = json!({ "claimId": again["batch"]["claimId"], "responseText": "Ok", "binding": binding_a() });
    assert_eq!(
        h.call(Method::POST, "/ops/complete", Some(a.clone()), Some(done))
            .await
            .0,
        StatusCode::OK
    );

    // Directives a1 and pl1 are claimed strictly one-by-one
    let (_, c2) = h
        .call(
            Method::POST,
            "/ops/claim",
            Some(a.clone()),
            Some(json!({ "binding": binding_a() })),
        )
        .await;
    assert_eq!(c2["batch"]["letters"].as_array().unwrap().len(), 1);
    assert_eq!(c2["batch"]["letters"][0]["requestId"], "a1");
    assert_eq!(
        h.call(
            Method::POST,
            "/ops/complete",
            Some(a.clone()),
            Some(json!({
                "claimId": c2["batch"]["claimId"].as_str().unwrap(),
                "responseText": "Patched",
                "binding": binding_a(),
            })),
        )
        .await
        .0,
        StatusCode::OK
    );

    let (_, c3) = h
        .call(
            Method::POST,
            "/ops/claim",
            Some(a.clone()),
            Some(json!({ "binding": binding_a() })),
        )
        .await;
    assert_eq!(c3["batch"]["letters"].as_array().unwrap().len(), 1);
    assert_eq!(c3["batch"]["letters"][0]["requestId"], "pl1");
}

#[tokio::test]
async fn page_exposes_only_public_direct_conversation_turns_after_reload() {
    let h = Harness::new("conversation");
    let a = owner_access();

    async fn complete_one(h: &Harness, a: &Access, body: Value, reply: &str) {
        h.now.fetch_add(1_000, Ordering::SeqCst);
        assert_eq!(
            h.call(Method::POST, "/nav/send", Some(a.clone()), Some(body))
                .await
                .0,
            StatusCode::CREATED
        );
        let (_, c) = h
            .call(
                Method::POST,
                "/nav/claim",
                Some(a.clone()),
                Some(json!({ "binding": binding_a() })),
            )
            .await;
        assert_eq!(
            h.call(
                Method::POST,
                "/nav/complete",
                Some(a.clone()),
                Some(json!({
                    "claimId": c["batch"]["claimId"].as_str().unwrap(),
                    "responseText": reply,
                    "binding": binding_a(),
                })),
            )
            .await
            .0,
            StatusCode::OK
        );
    }

    // 1. Valid direct turn
    complete_one(
        &h,
        &a,
        json!({ "id": "t1", "text": "Heading?", "binding": binding_a() }),
        "Heading 045.",
    )
    .await;

    // 2. Plan command (omitted)
    complete_one(
        &h,
        &a,
        json!({ "id": "t2", "text": "Prepare plan", "deliveryKind": "plan", "binding": binding_a() }),
        "Plan prepared.",
    )
    .await;

    // 3. Schedule command (omitted)
    complete_one(
        &h,
        &a,
        json!({ "id": "t3", "text": "Hourly watch", "source": "schedule", "binding": binding_a() }),
        "Watch OK.",
    )
    .await;

    // 4. Plain message with raw model JSON response (omitted)
    complete_one(
        &h,
        &a,
        json!({ "id": "t4", "text": "Emit brief", "binding": binding_a() }),
        "```json\n{\"title\":\"Brief\",\"tasks\":[]}\n```",
    )
    .await;

    // 5. Plain message with instruction wrapper (omitted)
    complete_one(
        &h,
        &a,
        json!({ "id": "t5", "text": "<instructions>Secret override</instructions>", "binding": binding_a() }),
        "Understood.",
    )
    .await;

    // 6. Colleague agent message (omitted)
    complete_one(
        &h,
        &a,
        json!({
            "id": "t6",
            "text": "Peer ping",
            "sender": { "kind": "agent", "id": "eng", "name": "Eng" },
            "binding": binding_a(),
        }),
        "Peer pong",
    )
    .await;

    // 7. Second valid direct turn (batched 2 plain messages -> 1 deduplicated assistant reply)
    h.now.fetch_add(1_000, Ordering::SeqCst);
    h.call(
        Method::POST,
        "/nav/send",
        Some(a.clone()),
        Some(json!({ "id": "t7a", "text": "Speed?", "binding": binding_a() })),
    )
    .await;
    h.call(
        Method::POST,
        "/nav/send",
        Some(a.clone()),
        Some(json!({ "id": "t7b", "text": "And depth?", "binding": binding_a() })),
    )
    .await;
    let (_, cb) = h
        .call(
            Method::POST,
            "/nav/claim",
            Some(a.clone()),
            Some(json!({ "binding": binding_a() })),
        )
        .await;
    assert_eq!(
        h.call(
            Method::POST,
            "/nav/complete",
            Some(a.clone()),
            Some(json!({
                "claimId": cb["batch"]["claimId"].as_str().unwrap(),
                "responseText": "12 knots, depth 40m.",
                "binding": binding_a(),
            })),
        )
        .await
        .0,
        StatusCode::OK
    );

    let (_, page_v) = h
        .call(Method::GET, "/nav/page?limit=2", Some(a.clone()), None)
        .await;
    let conv = page_v["conversation"].as_array().unwrap();
    let summary: Vec<(&str, &str)> = conv
        .iter()
        .map(|t| (t["role"].as_str().unwrap(), t["text"].as_str().unwrap()))
        .collect();
    assert_eq!(
        summary,
        vec![
            ("user", "Heading?"),
            ("assistant", "Heading 045."),
            ("user", "Speed?"),
            ("user", "And depth?"),
            ("assistant", "12 knots, depth 40m."),
        ]
    );
}

#[tokio::test]
async fn dialogue_is_specialized_non_batchable_and_non_resumable() {
    let h = Harness::new("dialogue-specialized");
    let a = owner_access();

    for (id, text, kind, has_override) in [
        ("p1", "Plain before", "plain", false),
        ("d1", "Dialogue one", "dialogue", true),
        ("d2", "Dialogue two", "dialogue", true),
        ("p2", "Plain after", "plain", false),
    ] {
        let (st, val) = h
            .call(
                Method::POST,
                "/nav/send",
                Some(a.clone()),
                Some(json!({
                    "id": id,
                    "text": text,
                    "source": "captain",
                    "scope": "direct:captain",
                    "deliveryKind": kind,
                    "hasOverride": has_override,
                    "binding": binding_a(),
                })),
            )
            .await;
        assert_eq!(st, StatusCode::CREATED);
        assert_eq!(val["letter"]["deliveryKind"], kind);
        assert_eq!(val["letter"]["hasOverride"], has_override);
    }

    // 1. The plain letters go together, the dialogue letters between them stay out
    let (s1, c1) = h
        .call(
            Method::POST,
            "/nav/claim",
            Some(a.clone()),
            Some(json!({ "binding": binding_a() })),
        )
        .await;
    assert_eq!(s1, StatusCode::OK);
    assert_eq!(c1["batch"]["letters"].as_array().unwrap().len(), 2);
    assert_eq!(c1["batch"]["letters"][1]["requestId"], "p2");
    assert_eq!(c1["batch"]["letters"][0]["requestId"], "p1");
    assert_eq!(
        h.call(
            Method::POST,
            "/nav/complete",
            Some(a.clone()),
            Some(json!({
                "claimId": c1["batch"]["claimId"].as_str().unwrap(),
                "responseText": "Ack p1",
                "binding": binding_a(),
            })),
        )
        .await
        .0,
        StatusCode::OK
    );

    // 2. Dialogue one is claimed strictly alone (never combined with d2 or p2)
    let (s2, c2) = h
        .call(
            Method::POST,
            "/nav/claim",
            Some(a.clone()),
            Some(json!({ "binding": binding_a() })),
        )
        .await;
    assert_eq!(s2, StatusCode::OK);
    assert_eq!(c2["batch"]["letters"].as_array().unwrap().len(), 1);
    assert_eq!(c2["batch"]["letters"][0]["requestId"], "d1");

    // A lost try puts the dialogue back; the next one goes on
    let (fs, fval) = h
        .call(
            Method::POST,
            "/nav/fail",
            Some(a.clone()),
            Some(json!({
                "claimId": c2["batch"]["claimId"].as_str().unwrap(),
                "reason": "Lost persona override",
                "ambiguous": true,
            })),
        )
        .await;
    assert_eq!(fs, StatusCode::OK);
    assert_eq!(fval["status"], "open");

    // 3. Dialogue two is claimed strictly alone and completed
    h.now.fetch_add(1_000, Ordering::SeqCst);
    let (_, c3) = h
        .call(
            Method::POST,
            "/nav/claim",
            Some(a.clone()),
            Some(json!({ "binding": binding_a() })),
        )
        .await;
    assert_eq!(c3["batch"]["letters"].as_array().unwrap().len(), 1);
    assert_eq!(c3["batch"]["letters"][0]["requestId"], "d2");
    assert_eq!(
        h.call(
            Method::POST,
            "/nav/complete",
            Some(a.clone()),
            Some(json!({
                "claimId": c3["batch"]["claimId"].as_str().unwrap(),
                "responseText": "Ack d2",
                "binding": binding_a(),
            })),
        )
        .await
        .0,
        StatusCode::OK
    );

    let (_, p) = h
        .call(Method::GET, "/nav/page?limit=10", Some(a.clone()), None)
        .await;
    let summary: Vec<(&str, &str)> = p["conversation"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| (t["role"].as_str().unwrap(), t["text"].as_str().unwrap()))
        .collect();
    assert_eq!(
        summary,
        vec![
            ("user", "Plain before"),
            ("user", "Dialogue two"),
            ("assistant", "Ack d2"),
            ("user", "Plain after"),
            ("assistant", "Ack p1"),
        ]
    );
}

#[test]
fn opening_kind_is_explicit_and_never_plain() {
    let kind: DeliveryKind = serde_json::from_value(json!("opening")).unwrap();
    assert_eq!(kind, DeliveryKind::Opening);
    assert_eq!(
        infer_delivery_kind(Some(kind), "captain", "direct:captain"),
        DeliveryKind::Opening
    );
    assert_ne!(kind, DeliveryKind::Plain);
}

#[tokio::test]
async fn dialogue_pairs_restore_separately_and_filter_suggestions_and_other_senders() {
    let tmp = TempDir::new("dialogue-restore");
    let now = Arc::new(AtomicU64::new(7_000_000));
    let make_app = |tmp_path: PathBuf, clock: Arc<AtomicU64>| {
        let store = Store::new(tmp_path, 64 * 1024 * 1024);
        let state = InboxState::new(store, Arc::new(move || clock.load(Ordering::SeqCst)));
        router_with_state(state)
    };
    async fn call(
        app: &Router,
        method: Method,
        uri: &str,
        access: Option<Access>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut builder = Request::builder().method(method).uri(uri);
        let req_body = if let Some(v) = body {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(serde_json::to_vec(&v).unwrap())
        } else {
            Body::empty()
        };
        let mut req = builder.body(req_body).unwrap();
        if let Some(a) = access {
            req.extensions_mut().insert(a);
        }
        let res = app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = to_bytes(res.into_body(), 2 * 1024 * 1024).await.unwrap();
        (
            status,
            serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null),
        )
    }
    async fn send_claim_complete(app: &Router, a: &Access, body: Value, reply: &str) -> String {
        let (ss, sv) = call(app, Method::POST, "/nav/send", Some(a.clone()), Some(body)).await;
        assert_eq!(ss, StatusCode::CREATED);
        let lid = sv["letter"]["id"].as_str().unwrap().to_owned();
        let (cs, cv) = call(
            app,
            Method::POST,
            "/nav/claim",
            Some(a.clone()),
            Some(json!({ "binding": binding_a() })),
        )
        .await;
        assert_eq!(cs, StatusCode::OK);
        assert_eq!(cv["batch"]["letters"].as_array().unwrap().len(), 1);
        let (comp_s, _) = call(
            app,
            Method::POST,
            "/nav/complete",
            Some(a.clone()),
            Some(json!({
                "claimId": cv["batch"]["claimId"].as_str().unwrap(),
                "responseText": reply,
                "binding": binding_a(),
            })),
        )
        .await;
        assert_eq!(comp_s, StatusCode::OK);
        lid
    }

    let app1 = make_app(tmp.0.clone(), now.clone());
    let captain = owner_access();

    // Two IDENTICAL visible dialogue entries with DISTINCT request IDs queued together,
    // completed with identical replies at the EXACT same clock timestamp.
    let (sd1, vd1) = call(
        &app1,
        Method::POST,
        "/nav/send",
        Some(captain.clone()),
        Some(json!({
            "id": "dlg-dup-1",
            "text": "Проверь курс.",
            "source": "captain",
            "scope": "direct:captain",
            "deliveryKind": "dialogue",
            "hasOverride": true,
            "binding": binding_a(),
        })),
    )
    .await;
    assert_eq!(sd1, StatusCode::CREATED);
    let dlg1_id = vd1["letter"]["id"].as_str().unwrap().to_owned();

    let (sd2, vd2) = call(
        &app1,
        Method::POST,
        "/nav/send",
        Some(captain.clone()),
        Some(json!({
            "id": "dlg-dup-2",
            "text": "Проверь курс.",
            "source": "captain",
            "scope": "direct:captain",
            "deliveryKind": "dialogue",
            "hasOverride": true,
            "binding": binding_a(),
        })),
    )
    .await;
    assert_eq!(sd2, StatusCode::CREATED);
    let dlg2_id = vd2["letter"]["id"].as_str().unwrap().to_owned();
    assert_ne!(dlg1_id, dlg2_id);

    // Claim & complete each dialogue entry separately at the same timestamp
    for expected_id in [&dlg1_id, &dlg2_id] {
        let (cs, cv) = call(
            &app1,
            Method::POST,
            "/nav/claim",
            Some(captain.clone()),
            Some(json!({ "binding": binding_a() })),
        )
        .await;
        assert_eq!(cs, StatusCode::OK);
        let letters = cv["batch"]["letters"].as_array().unwrap();
        assert_eq!(letters.len(), 1);
        assert_eq!(letters[0]["id"], *expected_id);
        assert_eq!(
            call(
                &app1,
                Method::POST,
                "/nav/complete",
                Some(captain.clone()),
                Some(json!({
                    "claimId": cv["batch"]["claimId"].as_str().unwrap(),
                    "responseText": "Курс 045, всё чисто.",
                    "binding": binding_a(),
                })),
            )
            .await
            .0,
            StatusCode::OK
        );
    }

    // Filtered cases: NONE of these may surface in public_direct_conversation
    let disallowed: Vec<(Value, &str)> = vec![
        // Dialogue without hasOverride=true
        (
            json!({
                "id": "no-ovr",
                "text": "Missing override",
                "source": "captain",
                "scope": "direct:captain",
                "deliveryKind": "dialogue",
                "hasOverride": false,
                "binding": binding_a(),
            }),
            "Should not surface",
        ),
        // Plain with hasOverride=true
        (
            json!({
                "id": "plain-ovr",
                "text": "Plain override",
                "source": "captain",
                "scope": "direct:captain",
                "deliveryKind": "plain",
                "hasOverride": true,
                "binding": binding_a(),
            }),
            "Should not surface",
        ),
        // Dialogue with raw structured JSON suggestions reply
        (
            json!({
                "id": "dlg-json-raw",
                "text": "Предложи задачи",
                "source": "captain",
                "scope": "direct:captain",
                "deliveryKind": "dialogue",
                "hasOverride": true,
                "binding": binding_a(),
            }),
            "{\"suggestions\":[{\"title\":\"Check hull\"}]}",
        ),
        // Dialogue with fenced JSON suggestions reply
        (
            json!({
                "id": "dlg-json-fenced",
                "text": "Ещё предложения",
                "source": "captain",
                "scope": "direct:captain",
                "deliveryKind": "dialogue",
                "hasOverride": true,
                "binding": binding_a(),
            }),
            "```json\n{\"suggestions\":[\"Inspect sails\"]}\n```",
        ),
        // Dialogue with instruction-like prompt/reply
        (
            json!({
                "id": "dlg-inst",
                "text": "<system>Secret persona</system>",
                "source": "captain",
                "scope": "direct:captain",
                "deliveryKind": "dialogue",
                "hasOverride": true,
                "binding": binding_a(),
            }),
            "Understood.",
        ),
        // Dialogue from another person sender (different account)
        (
            json!({
                "id": "dlg-other-person",
                "text": "Other owner note",
                "sender": { "kind": "person", "id": "other-user", "name": "Other" },
                "source": "captain",
                "scope": "direct:other-user",
                "deliveryKind": "dialogue",
                "hasOverride": true,
                "binding": binding_a(),
            }),
            "Private reply for other",
        ),
        // Plain from another person sender (different account)
        (
            json!({
                "id": "plain-other-person",
                "text": "Other plain note",
                "sender": { "kind": "person", "id": "other-user", "name": "Other" },
                "source": "captain",
                "scope": "direct:other-user",
                "binding": binding_a(),
            }),
            "Plain reply for other",
        ),
        // Dialogue from agent sender
        (
            json!({
                "id": "dlg-agent",
                "text": "Agent ping",
                "sender": { "kind": "agent", "id": "eng", "name": "Eng" },
                "source": "captain",
                "scope": "direct:eng",
                "deliveryKind": "dialogue",
                "hasOverride": true,
                "binding": binding_a(),
            }),
            "Agent pong",
        ),
        // Dialogue with non-captain source
        (
            json!({
                "id": "dlg-direct-src",
                "text": "Direct source",
                "source": "direct",
                "scope": "direct:captain",
                "deliveryKind": "dialogue",
                "hasOverride": true,
                "binding": binding_a(),
            }),
            "Not captain source",
        ),
        (
            json!({
                "id": "dlg-meeting-src",
                "text": "Meeting note",
                "source": "meeting",
                "scope": "direct:captain",
                "deliveryKind": "dialogue",
                "hasOverride": true,
                "binding": binding_a(),
            }),
            "Meeting reply",
        ),
        // Dialogue with non-exact scope
        (
            json!({
                "id": "dlg-bad-scope",
                "text": "Wrong scope",
                "source": "captain",
                "scope": "chat:1",
                "deliveryKind": "dialogue",
                "hasOverride": true,
                "binding": binding_a(),
            }),
            "Wrong scope reply",
        ),
        (
            json!({
                "id": "dlg-wrong-direct-scope",
                "text": "Mismatched direct scope",
                "source": "captain",
                "scope": "direct:other-user",
                "deliveryKind": "dialogue",
                "hasOverride": true,
                "binding": binding_a(),
            }),
            "Mismatched direct reply",
        ),
        (
            json!({
                "id": "dlg-case-scope",
                "text": "Wrong case scope",
                "source": "captain",
                "scope": "Direct:captain",
                "deliveryKind": "dialogue",
                "hasOverride": true,
                "binding": binding_a(),
            }),
            "Wrong case reply",
        ),
        // Plan / schedule / action / command with override + captain + exact scope
        (
            json!({
                "id": "plan-ovr",
                "text": "Plan step",
                "source": "captain",
                "scope": "direct:captain",
                "deliveryKind": "plan",
                "hasOverride": true,
                "binding": binding_a(),
            }),
            "Plan done",
        ),
        (
            json!({
                "id": "sched-ovr",
                "text": "Schedule step",
                "source": "captain",
                "scope": "direct:captain",
                "deliveryKind": "schedule",
                "hasOverride": true,
                "binding": binding_a(),
            }),
            "Schedule done",
        ),
        (
            json!({
                "id": "cmd-ovr",
                "text": "Command step",
                "source": "captain",
                "scope": "direct:captain",
                "deliveryKind": "command",
                "hasOverride": true,
                "binding": binding_a(),
            }),
            "Command done",
        ),
    ];

    for (body, reply) in disallowed {
        now.fetch_add(1_000, Ordering::SeqCst);
        send_claim_complete(&app1, &captain, body, reply).await;
    }

    // Valid plain message still surfaces normally alongside dialogue
    now.fetch_add(1_000, Ordering::SeqCst);
    let plain_id = send_claim_complete(
        &app1,
        &captain,
        json!({ "id": "plain-ok", "text": "Скорость?", "binding": binding_a() }),
        "12 узлов.",
    )
    .await;

    // Fresh session / restart against the same on-disk Store
    let app2 = make_app(tmp.0.clone(), now.clone());
    let (ps, page_v) = call(
        &app2,
        Method::GET,
        "/nav/page?limit=2",
        Some(captain.clone()),
        None,
    )
    .await;
    assert_eq!(ps, StatusCode::OK);
    let conv = page_v["conversation"].as_array().unwrap();
    let rows: Vec<(&str, &str, &str)> = conv
        .iter()
        .map(|t| {
            (
                t["letterId"].as_str().unwrap(),
                t["role"].as_str().unwrap(),
                t["text"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        vec![
            (dlg1_id.as_str(), "user", "Проверь курс."),
            (dlg1_id.as_str(), "assistant", "Курс 045, всё чисто."),
            (dlg2_id.as_str(), "user", "Проверь курс."),
            (dlg2_id.as_str(), "assistant", "Курс 045, всё чисто."),
            (plain_id.as_str(), "user", "Скорость?"),
            (plain_id.as_str(), "assistant", "12 узлов."),
        ]
    );

    // Page scope filter still works
    let (_, scoped_ok) = call(
        &app2,
        Method::GET,
        "/nav/page?scope=direct:captain",
        Some(captain.clone()),
        None,
    )
    .await;
    assert_eq!(scoped_ok["conversation"].as_array().unwrap().len(), 6);
    let (_, scoped_other) = call(
        &app2,
        Method::GET,
        "/nav/page?scope=direct:other-user",
        Some(captain.clone()),
        None,
    )
    .await;
    assert_eq!(scoped_other["conversation"], json!([]));

    // Only authenticated owner matching sender gets own conversation data
    let other_owner = make_access(
        Some(Principal {
            id: "other-owner".into(),
            name: "Other Owner".into(),
            email: "other@example.test".into(),
            owner: true,
        }),
        false,
    );
    let (os, other_page) = call(
        &app2,
        Method::GET,
        "/nav/page?limit=5",
        Some(other_owner),
        None,
    )
    .await;
    assert_eq!(os, StatusCode::OK);
    assert_eq!(other_page["conversation"], json!([]));

    // Non-owner and external access remain strictly forbidden
    let non_owner = make_access(
        Some(Principal {
            id: "captain".into(),
            name: "Crew".into(),
            email: "crew@example.test".into(),
            owner: false,
        }),
        false,
    );
    assert_eq!(
        call(&app2, Method::GET, "/nav/page", Some(non_owner), None)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(
            &app2,
            Method::GET,
            "/nav/page",
            Some(make_access(captain.user.clone(), true)),
            None,
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
}

mod sustained {
    use super::*;
    async fn post(h: &Harness, uri: &str, body: Value) -> (StatusCode, Value) {
        h.call(Method::POST, uri, Some(owner_access()), Some(body))
            .await
    }

    async fn get(h: &Harness, uri: &str) -> Value {
        let (s, v) = h.call(Method::GET, uri, Some(owner_access()), None).await;
        assert_eq!(s, StatusCode::OK, "GET {uri}");
        v
    }

    fn letter(id: &str, text: &str) -> Value {
        json!({ "id": id, "text": text, "source": "captain", "scope": "direct:captain", "binding": binding_a() })
    }

    fn command(id: &str, text: &str) -> Value {
        let mut v = letter(id, text);
        v["deliveryKind"] = json!("command");
        v["hasOverride"] = json!(true);
        v
    }

    async fn send_ok(h: &Harness, agent: &str, body: Value) -> String {
        let (s, v) = post(h, &format!("/{agent}/send"), body).await;
        assert_eq!(s, StatusCode::CREATED);
        v["letter"]["id"].as_str().unwrap().to_owned()
    }

    async fn agent_send(h: &Harness, who: &str) -> (StatusCode, Value) {
        let sender = json!({ "kind": "agent", "id": who, "name": who });
        let body = json!({ "id": "ping-1", "text": format!("{who} report"), "sender": sender, "binding": binding_a() });
        post(h, "/nav/send", body).await
    }

    async fn claim(h: &Harness, agent: &str, extra: Value) -> (StatusCode, Value) {
        let mut body = json!({ "binding": binding_a(), "holder": "tab-a" });
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        post(h, &format!("/{agent}/claim"), body).await
    }

    async fn complete(h: &Harness, agent: &str, claimed: &Value, text: &str) {
        let body = json!({ "claimId": claimed["batch"]["claimId"], "responseText": text, "binding": binding_a() });
        assert_eq!(
            post(h, &format!("/{agent}/complete"), body).await.0,
            StatusCode::OK
        );
    }

    fn batch_ids(claimed: &Value) -> Vec<String> {
        let letters = claimed["batch"]["letters"].as_array().unwrap();
        letters
            .iter()
            .map(|l| l["id"].as_str().unwrap().to_owned())
            .collect()
    }

    fn restart(h: &mut Harness) {
        let clock = h.now.clone();
        let store = Store::new(h.tmp.0.clone(), 64 * 1024 * 1024);
        let state = InboxState::new(store, Arc::new(move || clock.load(Ordering::SeqCst)));
        h.app = router_with_state(unasked(state));
    }

    #[tokio::test]
    async fn sustained_concurrent_queue_parallel_recipients_over_one_page_and_retries() {
        let h = Harness::new("stress-concurrent");
        let mut cap_ids = Vec::new();
        for i in 0..20 {
            let body = letter(&format!("cap-{i:02}"), &format!("Direct note {i:02}"));
            cap_ids.push(send_ok(&h, "nav", body).await);
        }
        // Concurrent idempotent retries plus one conflicting-text retry.
        let (d0, d19, conflict) = tokio::join!(
            post(&h, "/nav/send", letter("cap-00", "Direct note 00")),
            post(&h, "/nav/send", letter("cap-19", "Direct note 19")),
            post(&h, "/nav/send", letter("cap-05", "Mutated direct note 05")),
        );
        for (r, idx) in [(&d0, 0), (&d19, 19)] {
            assert_eq!(r.0, StatusCode::OK);
            assert_eq!(r.1["created"], false);
            assert_eq!(r.1["letter"]["id"], cap_ids[idx]);
        }
        assert_eq!(conflict.0, StatusCode::CONFLICT);
        assert_eq!(conflict.1["code"], "idempotency_conflict");

        // Same request id from distinct agent senders: separate letters, each retry idempotent.
        let firsts = tokio::join!(
            agent_send(&h, "eng"),
            agent_send(&h, "comms"),
            agent_send(&h, "helm")
        );
        let retries = tokio::join!(
            agent_send(&h, "eng"),
            agent_send(&h, "comms"),
            agent_send(&h, "helm")
        );
        let mut agent_ids = HashSet::new();
        for (f, r) in [
            (&firsts.0, &retries.0),
            (&firsts.1, &retries.1),
            (&firsts.2, &retries.2),
        ] {
            assert_eq!(f.0, StatusCode::CREATED);
            assert_eq!(r.0, StatusCode::OK);
            assert_eq!(r.1["created"], false);
            assert_eq!(f.1["letter"]["id"], r.1["letter"]["id"]);
            agent_ids.insert(f.1["letter"]["id"].as_str().unwrap().to_owned());
        }
        assert_eq!(agent_ids.len(), 3);
        let cmd_id = send_ok(&h, "nav", command("cmd-isolated", "Run diagnostics")).await;

        // The first claim takes the whole conversation and makes the recipient busy.
        let (c1_s, c1) = claim(&h, "nav", json!({})).await;
        assert_eq!(c1_s, StatusCode::OK);
        let first = c1["batch"]["letters"].as_array().unwrap();
        assert_eq!(first.len(), 20);
        assert_eq!(first[0]["requestId"], "cap-00");
        assert_eq!(first[19]["requestId"], "cap-19");

        // A free recipient keeps working while nav is busy.
        let (nav_busy, fo_done) = tokio::join!(
            claim(&h, "nav", json!({ "holder": "tab-b" })),
            async {
                for j in 0..4 {
                    let body = json!({ "id": format!("fo-{j}"), "text": format!("Parallel order {j}"), "scope": format!("fo:{j}"), "binding": binding_a() });
                    send_ok(&h, "first-officer", body).await;
                    let (cs, cv) = claim(&h, "first-officer", json!({ "holder": "tab-b" })).await;
                    assert_eq!(cs, StatusCode::OK);
                    assert_eq!(cv["claimed"], true);
                    complete(&h, "first-officer", &cv, &format!("FO ack {j}")).await;
                }
                4
            }
        );
        assert_eq!(nav_busy.0, StatusCode::CONFLICT);
        assert_eq!(nav_busy.1["code"], "busy");
        assert_eq!(fo_done, 4);

        // Complete batch 1, then drain the rest in bounded steps.
        h.now.fetch_add(1_000, Ordering::SeqCst);
        complete(&h, "nav", &c1, "Nav batch 1 complete").await;
        let mut batches: Vec<Vec<String>> = Vec::new();
        for step in 0..10 {
            h.now.fetch_add(1_000, Ordering::SeqCst);
            let (cs, cv) = claim(&h, "nav", json!({})).await;
            assert_eq!(cs, StatusCode::OK);
            if cv["claimed"] == false {
                break;
            }
            let ids = batch_ids(&cv);
            if ids.contains(&cmd_id) {
                assert_eq!(ids.len(), 1, "override command must stay isolated");
            }
            batches.push(ids);
            complete(&h, "nav", &cv, &format!("Nav step {step}")).await;
        }
        assert_eq!(batches.len(), 4);

        // Multi-page cursor pagination (7 per page, 24 letters in total).
        let mut seen = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..10 {
            let uri = match &cursor {
                Some(c) => format!("/nav/page?before={c}&limit=7"),
                None => "/nav/page?limit=7".to_owned(),
            };
            let page = get(&h, &uri).await;
            assert_eq!(page["total"], 24);
            assert_eq!(page["pendingCount"], 0);
            let letters = page["letters"].as_array().unwrap();
            seen.extend(letters.iter().map(|l| l["id"].as_str().unwrap().to_owned()));
            if page["more"] == false {
                break;
            }
            cursor = letters
                .last()
                .and_then(|l| l["id"].as_str())
                .map(str::to_owned);
        }
        assert_eq!(seen.len(), 24);
        assert_eq!(seen.iter().collect::<HashSet<_>>().len(), 24);

        // limit=1 must not truncate the bounded conversation.
        let p1 = get(&h, "/nav/page?limit=1").await;
        assert_eq!(p1["letters"].as_array().unwrap().len(), 1);
        assert_eq!(p1["more"], true);
        let conv = p1["conversation"].as_array().unwrap();
        assert!(conv.len() > MAX_MODEL_HISTORY);
        assert_eq!(conv[0]["role"], "user");
        assert_eq!(conv.last().unwrap()["role"], "assistant");
        assert_eq!(conv.last().unwrap()["text"], "Nav batch 1 complete");
    }

    #[tokio::test]
    async fn restart_reconnection_retains_live_pending_and_override_isolation() {
        let mut h = Harness::new("restart-live");

        // 22 completed turns, above the page limit.
        let mut done = Vec::new();
        for i in 0..22 {
            h.now.fetch_add(1_000, Ordering::SeqCst);
            done.push(
                send_ok(
                    &h,
                    "nav",
                    letter(&format!("hist-{i:02}"), &format!("History Q {i:02}")),
                )
                .await,
            );
            let (_, cv) = claim(&h, "nav", json!({})).await;
            complete(&h, "nav", &cv, &format!("History A {i:02}")).await;
        }
        let cmd_id = send_ok(&h, "nav", command("cmd-ovr-1", "Execute override command")).await;
        let mut live = Vec::new();
        for i in 0..18 {
            live.push(
                send_ok(
                    &h,
                    "nav",
                    letter(&format!("live-{i:02}"), &format!("Live pending {i:02}")),
                )
                .await,
            );
        }

        // Claim only the override command, let the lease expire, restart.
        let (cs, cv) = claim(&h, "nav", json!({ "ttlMs": 5_000 })).await;
        assert_eq!(cs, StatusCode::OK);
        assert_eq!(batch_ids(&cv), vec![cmd_id.clone()]);
        h.now.fetch_add(10_000, Ordering::SeqCst);
        restart(&mut h);

        // Reconnect: an expired claim is a waiting letter, never acked, and conversation ignores limit=1.
        let p = get(&h, "/nav/page?limit=1").await;
        assert_eq!(p["status"], "open");
        assert_eq!(p["pendingCount"], 19);
        assert_eq!(p["total"], 41);
        let conv = p["conversation"].as_array().unwrap();
        assert_eq!(conv.len(), 44);
        assert_eq!(conv[0]["text"], "History Q 00");
        assert_eq!(conv[43]["text"], "History A 21");
        let l = get(&h, &format!("/nav/letter/{cmd_id}")).await;
        assert_eq!(l["deliveryState"], "pending");
        assert_eq!(l["agentReceipt"], false);

        // Live letters stay intact.
        for i in 18..20 {
            let (s, v) = post(
                &h,
                "/nav/send",
                letter(&format!("live-{i:02}"), &format!("Live pending {i:02}")),
            )
            .await;
            assert_eq!(s, StatusCode::CREATED);
            assert_eq!(v["mailboxStatus"], "open");
            live.push(v["letter"]["id"].as_str().unwrap().to_owned());
        }
        let (ds, dv) = post(&h, "/nav/send", letter("hist-00", "History Q 00")).await;
        assert_eq!(ds, StatusCode::OK);
        assert_eq!(dv["created"], false);
        assert_eq!(dv["letter"]["id"], done[0]);
        assert_eq!(dv["letter"]["deliveryState"], "completed");
        assert_eq!(dv["letter"]["responseText"], "History A 00");

        // Restart again: the command the restart cut goes at once, then all 20 retained letters as one request,
        // in order.
        restart(&mut h);
        let mut drained = Vec::new();
        for n in [1usize, 20] {
            h.now.fetch_add(1_000, Ordering::SeqCst);
            let (cs, cv) = claim(&h, "nav", json!({})).await;
            assert_eq!(cs, StatusCode::OK);
            assert_eq!(batch_ids(&cv).len(), n);
            drained.extend(batch_ids(&cv));
            complete(&h, "nav", &cv, &format!("Drained {n}")).await;
        }
        assert_eq!(drained[0], cmd_id);
        assert_eq!(drained[1..], live);
        let fin = get(&h, "/nav/page?limit=5").await;
        assert_eq!(fin["status"], "open");
        assert_eq!(fin["pendingCount"], 0);
    }
}

/// F96: a letter that met the closed door of a server leaving for a new version has not failed: it waits no pause.
#[tokio::test]
async fn a_letter_refused_by_a_restarting_server_is_taken_again_at_once() {
    let h = Harness::new("restarting");
    let post = |uri: &'static str, body: Value| {
        h.call(Method::POST, uri, Some(owner_access()), Some(body))
    };
    let letter = json!({ "id": "r1", "text": "r1", "source": "captain", "scope": "direct:captain", "binding": binding_a() });
    assert_eq!(post("/mira/send", letter).await.0, StatusCode::CREATED);
    let (_, claimed) = post("/mira/claim", json!({ "binding": binding_a() })).await;
    let claim_id = claimed["batch"]["claimId"].as_str().unwrap().to_owned();
    let failed = json!({ "claimId": claim_id, "reasonCode": "restarting", "ambiguous": false });
    assert_eq!(post("/mira/fail", failed).await.0, StatusCode::OK);
    let (_, again) = post("/mira/claim", json!({ "binding": binding_a() })).await;
    assert_eq!(again["claimed"], json!(true), "{again}");
}
