//! Tests of shared/project-tools (F88): one call makes a module that is on, the bridge display, its runs.
use super::*;
use axum::{
    body::{Body, to_bytes},
    http::{Method, Request},
};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use tower::ServiceExt;

const COINS: &str = "return { summary: 'Coins', rows: [{ label: 'BTC', value: 67000, change: '-1.5%', points: [1, 3, 2] }, { label: 'ETH', value: '3 100', change: 0.4 }] };";

struct Rig {
    data: Arc<super::super::TempDir>,
    clock: Arc<AtomicU64>,
    paused: Arc<AtomicBool>,
    runs: Arc<AtomicUsize>,
    deps: Deps,
    /// The modules run for real: no other test stops the company meanwhile.
    _running: app_platform::work::PauseTestReader,
}

impl Rig {
    fn new(tag: &str) -> Self {
        let data = Arc::new(
            super::super::resources()
                .temp(&format!("project-tools-{tag}"))
                .unwrap(),
        );
        let dir = data.path().to_path_buf();
        let clock = Arc::new(AtomicU64::new(1_700_000_000_000));
        let paused = Arc::new(AtomicBool::new(false));
        let runs = Arc::new(AtomicUsize::new(0));
        let (now, held, counted) = (clock.clone(), paused.clone(), runs.clone());
        let deps = Deps {
            store: Arc::new(move || Store::new(dir.clone(), 4 * 1024 * 1024).for_slice(SLICE_ID)),
            lock: Default::default(),
            running: Default::default(),
            clock: Arc::new(move || now.load(Ordering::SeqCst)),
            paused: Arc::new(move || held.load(Ordering::SeqCst)),
            runner: Arc::new(move |source, input| {
                counted.fetch_add(1, Ordering::SeqCst);
                Box::pin(async move {
                    app_platform::work::module_runner::execute(&source, &input).await
                })
            }),
            project: Arc::new(|| module::input_of(&sample_board())),
        };
        Self {
            data,
            clock,
            paused,
            runs,
            deps,
            _running: app_platform::work::pause_test_reader(),
        }
    }

    async fn set(&self, input: Value) -> Result<Value, String> {
        set_with(&self.deps, "mira", input)
            .await
            .map_err(|e| e.message)
    }

    fn pass(&self, seconds: u64) {
        self.clock.fetch_add(seconds * 1000, Ordering::SeqCst);
    }

    async fn call(&self, method: Method, uri: &str, access: Access) -> (StatusCode, Value) {
        let app = routes(self.deps.clone()).layer(Extension(access));
        let request = Request::builder()
            .method(method)
            .uri(uri)
            .body(Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or_default())
    }

    async fn look(&self) -> Value {
        let (status, body) = self
            .call(Method::GET, "/display", person("captain", true, false))
            .await;
        assert_eq!(status, StatusCode::OK);
        body["display"].clone()
    }

    fn write_store(&self, path: &str, value: &Value) {
        (self.deps.store)()
            .unwrap()
            .write_json(path, value)
            .unwrap();
    }

    fn stored(&self) -> Value {
        (self.deps.store)()
            .unwrap()
            .read_json(STORE_PATH)
            .unwrap()
            .unwrap()
    }
}

fn person(id: &str, owner: bool, external: bool) -> Access {
    Access {
        user: Some(Principal {
            id: id.into(),
            name: id.into(),
            email: format!("{id}@example.test"),
            owner,
        }),
        external,
        begin: Arc::new(|_| None),
        end: Arc::new(String::new),
    }
}

fn sample_board() -> Value {
    json!({
        "goal": "Trade with care",
        "subgoals": [{ "id": "g1", "title": "Watch" }],
        "members": [{ "id": "a1", "name": "Mira" }],
        "tasks": [
            { "title": "Pick coins", "status": "done", "ownerIds": ["a1"], "goalId": "g1", "output": { "text": "BTC, ETH" } },
            { "title": "Watch them", "status": "active", "ownerIds": [] }
        ]
    })
}

#[tokio::test]
async fn one_call_turns_the_module_on_and_answers_what_it_gave() {
    let rig = Rig::new("one-call");
    let told = rig
        .set(json!({ "name": "HUD", "source": COINS }))
        .await
        .unwrap();
    assert_eq!(told["done"], "HUD v1 is on");
    assert_eq!(told["summary"], "Coins");
    assert_eq!(
        told["rows"][0],
        json!({ "label": "BTC", "value": "67000", "change": -1.5, "points": [1.0, 3.0, 2.0] })
    );
    assert_eq!(rig.stored()["tools"][0]["activeVersion"], 1);
    assert_eq!(rig.look().await["rows"][1]["value"], "3 100");
}

#[tokio::test]
async fn an_error_of_the_code_keeps_the_former_version_on() {
    let rig = Rig::new("error");
    rig.set(json!({ "name": "HUD", "source": COINS }))
        .await
        .unwrap();
    let why = rig
        .set(json!({ "name": "hud", "source": "return nothing.here;" }))
        .await
        .unwrap_err();
    assert!(
        why.starts_with("v2: ") && why.contains("nothing") && why.ends_with("v1 stays on"),
        "{why}"
    );
    let why = rig
        .set(json!({ "name": "HUD", "source": "return {};" }))
        .await
        .unwrap_err();
    assert!(why.contains("no summary and no rows"), "{why}");
    let tool = rig.stored()["tools"][0].clone();
    assert_eq!(tool["activeVersion"], 1);
    assert_eq!(tool["versions"].as_array().unwrap().len(), 3);
    assert_eq!(rig.look().await["stale"], false);
}

#[tokio::test]
async fn the_agent_and_the_captain_turn_off_and_an_earlier_version_on() {
    let rig = Rig::new("back");
    rig.set(json!({ "name": "HUD", "source": "return { summary: 'one' };" }))
        .await
        .unwrap();
    rig.set(json!({ "name": "HUD", "source": "return { summary: 'two' };" }))
        .await
        .unwrap();
    assert_eq!(
        rig.set(json!({ "name": "HUD", "version": 1 }))
            .await
            .unwrap()["summary"],
        "one"
    );
    assert_eq!(
        rig.set(json!({ "name": "HUD", "version": 0 }))
            .await
            .unwrap()["done"],
        "HUD is off"
    );
    assert_eq!(rig.look().await, Value::Null);
    let id = rig.stored()["tools"][0]["id"].as_str().unwrap().to_owned();
    let captain = person("captain", true, false);
    let (status, _) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/2/on"),
            captain.clone(),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(rig.look().await["summary"], "two");
    let member = person("crew", false, false);
    let (status, _) = rig.call(Method::POST, &format!("/{id}/off"), member).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    rig.paused.store(true, Ordering::SeqCst);
    let (status, _) = rig
        .call(
            Method::POST,
            &format!("/{id}/versions/1/on"),
            captain.clone(),
        )
        .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    let (status, _) = rig.call(Method::POST, &format!("/{id}/off"), captain).await;
    assert_eq!(status, StatusCode::OK);
    let why = rig
        .set(json!({ "name": "Other", "version": 1 }))
        .await
        .unwrap_err();
    assert!(why.ends_with("There are: HUD"), "{why}");
}

#[tokio::test]
async fn two_looks_within_ten_seconds_make_one_run_and_none_during_a_pause() {
    let rig = Rig::new("fresh");
    rig.set(json!({ "name": "HUD", "source": COINS }))
        .await
        .unwrap();
    rig.pass(11);
    rig.look().await;
    rig.pass(9);
    rig.look().await;
    assert_eq!(rig.runs.load(Ordering::SeqCst), 2);
    rig.pass(2);
    rig.look().await;
    assert_eq!(rig.runs.load(Ordering::SeqCst), 3);
    rig.paused.store(true, Ordering::SeqCst);
    rig.pass(120);
    assert_eq!(rig.look().await["stale"], true);
    assert_eq!(rig.runs.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn a_failed_run_leaves_the_last_values_marked_old() {
    let rig = Rig::new("old");
    rig.set(json!({ "name": "HUD", "source": COINS }))
        .await
        .unwrap();
    let first = rig.look().await;
    let path = rig.stored()["tools"][0]["versions"][0]["sourceFile"]
        .as_str()
        .unwrap()
        .to_owned();
    rig.write_store(
        &path,
        &json!({ "source": "throw new Error('exchange is down');" }),
    );
    rig.pass(11);
    let old = rig.look().await;
    assert_eq!(old["stale"], true);
    assert_eq!(old["rows"], first["rows"]);
    assert_eq!(old["checkedAt"], first["checkedAt"]);
    assert_eq!(rig.stored()["tools"][0]["activeVersion"], 1);
    drop(rig.data);
}

#[tokio::test]
async fn an_old_store_is_read_and_nothing_of_it_is_lost() {
    let rig = Rig::new("old-store");
    let old = json!({ "revision": 7, "tools": [{
        "id": "hud", "name": "HUD", "kind": "dashboard", "grantedPermissions": ["web:read"],
        "versions": [{
            "version": 1, "createdAt": 5, "createdBy": "mira", "purpose": "Coins", "inputs": ["web"],
            "permissions": ["web:read"], "verificationHint": "look", "sourceFile": "project-tools/hud/v1.json",
            "sourceBytes": 20, "status": "draft", "consentRequired": false
        }],
        "history": [{ "id": "ev-5-7", "at": 5, "actor": "mira", "kind": "created", "detail": "Draft" }],
        "createdAt": 5, "updatedAt": 5
    }] });
    rig.write_store(STORE_PATH, &old);
    rig.write_store("project-tools/hud/v1.json", &json!({ "toolId": "hud", "version": 1, "source": "return { summary: 'old' };", "sha256": "x" }));
    assert_eq!(
        rig.look().await,
        Value::Null,
        "a draft is a version that is not on"
    );
    assert_eq!(
        rig.set(json!({ "name": "HUD", "version": 1 }))
            .await
            .unwrap()["summary"],
        "old"
    );
    let kept = rig.stored();
    assert_eq!(kept["revision"], 7);
    for (key, value) in old["tools"][0].as_object().unwrap() {
        if key != "versions" {
            assert_eq!(&kept["tools"][0][key], value, "{key}");
        }
    }
    for (key, value) in old["tools"][0]["versions"][0].as_object().unwrap() {
        assert_eq!(&kept["tools"][0]["versions"][0][key], value, "{key}");
    }
}

#[tokio::test]
async fn every_member_sees_the_display_and_nothing_else_from_outside() {
    let rig = Rig::new("access");
    rig.set(json!({ "name": "HUD", "source": COINS }))
        .await
        .unwrap();
    let outside = person("crew", false, true);
    let (status, body) = rig.call(Method::GET, "/display", outside.clone()).await;
    assert_eq!(
        (status, &body["display"]["name"]),
        (StatusCode::OK, &json!("HUD"))
    );
    let (status, _) = rig.call(Method::GET, "/", outside).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[test]
fn a_module_gets_the_board_and_a_huge_one_without_the_results() {
    let input = module::input_of(&sample_board());
    assert_eq!(input["goalTitle"], "Trade with care");
    assert_eq!(
        input["tasks"][0],
        json!({ "title": "Pick coins", "status": "done", "owners": ["Mira"], "subgoal": "Watch", "resultText": "BTC, ETH" })
    );
    assert_eq!(input["results"], json!(["BTC, ETH"]));
    let task = json!({ "title": "t", "output": { "text": "x".repeat(5000) } });
    let input = module::input_of(&json!({ "tasks": vec![task; 600] }));
    assert_eq!(
        (
            input["results"].as_array().unwrap().len(),
            input["tasks"].as_array().unwrap().len()
        ),
        (0, 600)
    );
}

#[test]
fn the_officer_alone_is_told_of_set_module() {
    let mira = json!({ "id": "mira" });
    let told = super::super::instructions::of(Some("mira"), &mira);
    assert!(told.starts_with("set_module "));
    assert_eq!(super::super::instructions::of(Some("oleg"), &mira), "");
}

#[tokio::test]
async fn a_module_is_renamed_and_keeps_its_versions_and_what_is_on() {
    let h = Rig::new("rename");
    h.set(json!({ "name": "Coins", "source": COINS }))
        .await
        .unwrap();
    h.set(json!({ "name": "Other", "source": COINS }))
        .await
        .unwrap();
    let said = h
        .set(json!({ "name": "coins", "rename": " Market " }))
        .await
        .unwrap();
    assert_eq!(said["done"], "coins is now Market");
    let stored = h.stored();
    assert_eq!(stored["tools"][0]["name"], "Market");
    assert_eq!(stored["tools"][0]["activeVersion"], 1);
    for bad in [
        json!({ "name": "Nothing", "rename": "X" }),
        json!({ "name": "Market", "rename": "other" }),
        json!({ "name": "Market", "rename": " " }),
    ] {
        assert!(h.set(bad.clone()).await.is_err(), "{bad}");
    }
}
