//! The page's requests: what each asks of the core and what it is answered.
use super::stand_in::{Core, Ship, crew, ship};
use super::*;
use app_core::access::{Access, Principal};
use app_platform::work::{PauseTestReader, pause_test_reader};
use axum::{body::Body, http::Request};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::sync::{Arc, Mutex};
use tower::ServiceExt;

struct Page {
    router: Router,
    ways: &'static Ways,
    core: Arc<Mutex<Core>>,
    /// A pause that another test sets would shut the page.
    _running: PauseTestReader,
}

impl Page {
    fn new() -> Self {
        Self::of(ship(crew()))
    }

    fn of(ship: Ship) -> Self {
        let Ship { ways, core, .. } = ship;
        core.lock().unwrap().screen = STANDARD.encode("hello");
        let ways: &'static Ways = Box::leak(Box::new(ways));
        Page {
            router: routes(ways),
            ways,
            core,
            _running: pause_test_reader(),
        }
    }

    /// An update of the mirror, as the core sends it.
    fn update(&self, seq: u64, session: Option<&str>) {
        let state = if session.is_some() { "starting" } else { "sleeping" };
        self.ways.lookers.update(&json!({ "agent_id": "mira", "watch_id": "w1", "seq": seq,
            "session_id": session, "state": state, "reason": null, "reset": true, "data_base64": "" }));
    }

    async fn ask(&self, method: &str, path: &str, body: Value) -> (u16, Value) {
        let request = Request::builder().method(method).uri(path);
        let request = request.header("content-type", "application/json");
        let body = match body {
            Value::Null => Body::empty(),
            body => Body::from(body.to_string()),
        };
        let router = self.router.clone();
        let answer = router.oneshot(request.body(body).unwrap()).await.unwrap();
        let status = answer.status().as_u16();
        let bytes = axum::body::to_bytes(answer.into_body(), 1 << 20).await;
        let said = serde_json::from_slice(&bytes.unwrap()).unwrap_or_default();
        (status, said)
    }

    async fn opened(&self) -> String {
        let (status, said) = self.ask("POST", "/mira/view", json!({ "cols": 80, "rows": 24 })).await;
        assert_eq!(status, 200, "{said}");
        said["view"].as_str().unwrap().to_owned()
    }

    fn core(&self) -> std::sync::MutexGuard<'_, Core> {
        self.core.lock().unwrap()
    }
}

#[tokio::test]
async fn opening_a_view_declares_the_agent_opens_its_terminal_and_reads_its_screen() {
    let page = Page::new();
    let (status, about) = page.ask("GET", "/mira", Value::Null).await;
    assert_eq!((status, about), (200, json!({ "state": "shut", "since": 0, "mayType": true })));
    let view = page.opened().await;
    {
        let core = page.core();
        let ops: Vec<&str> = core.asked.iter().map(|(op, _)| op.as_str()).collect();
        let order = ["agent.ensure", "catalog.replace", "terminal.open", "terminal.watch", "terminal.resize"];
        let at = |wanted: &str| ops.iter().position(|op| *op == wanted).unwrap();
        assert!(order.windows(2).all(|pair| at(pair[0]) < at(pair[1])), "{ops:?}");
        assert_eq!(
            core.of("terminal.resize")[0],
            json!({ "agent_id": "mira", "session_id": "p1", "watch_id": "w1", "cols": 80, "rows": 24 })
        );
    }
    let (status, said) = page.ask("GET", &format!("/mira/view/{view}?after=0&wait=0"), Value::Null).await;
    assert_eq!(status, 200);
    assert_eq!((said["data"].as_str(), said["agent"]["state"].as_str()), (Some("\x1bchello"), Some("opening")));
    let (_, about) = page.ask("GET", "/mira", Value::Null).await;
    assert_eq!((&about["model"], &about["effort"]), (&json!("opus"), &json!("high")));
    // A second window joins what runs.
    page.opened().await;
    assert_eq!(page.core().of("terminal.open").len(), 1);
}

#[tokio::test]
async fn a_view_opened_while_the_client_starts_anew_ends_in_the_asked_size() {
    let page = Page::new();
    page.opened().await;
    // The declaration has just put the client to sleep, and the mirror has heard of it.
    page.core().frames.insert("mira".into(), json!({ "session_id": null, "state": "sleeping", "program": "claude" }));
    page.update(1, None);
    let size = json!({ "cols": 142, "rows": 32 });
    let (_, said) = page.ask("POST", "/mira/view", size.clone()).await;
    let view = said["view"].as_str().unwrap().to_owned();
    page.update(2, Some("p1"));
    let (status, said) = page.ask("GET", &format!("/mira/view/{view}?after=0&wait=0"), Value::Null).await;
    assert_eq!((status, said["code"].as_str()), (404, Some("unknown_view")));
    page.ask("POST", "/mira/view", size).await;
    let last = page.core().of("terminal.resize").pop().unwrap();
    assert_eq!((&last["cols"], &last["rows"]), (&json!(142), &json!(32)));
}

#[tokio::test]
async fn keys_go_to_the_session_and_again_only_while_the_core_is_busy() {
    let page = Page::new();
    let view = page.opened().await;
    let keys = format!("/mira/view/{view}/keys");
    let (status, _) = page.ask("POST", &keys, json!({ "keys": "ls\r" })).await;
    assert_eq!(status, 200);
    assert_eq!(
        page.core().of("terminal.input"),
        [json!({ "agent_id": "mira", "session_id": "p1", "watch_id": "w1", "text": "ls\r" })]
    );
    page.core().refusing.insert("terminal.input", "unknown");
    let (status, said) = page.ask("POST", &keys, json!({ "keys": "x" })).await;
    assert_eq!((status, said["code"].as_str()), (409, Some("unknown")));
    assert_eq!(page.core().of("terminal.input").len(), 2);
    page.core().refusing.insert("terminal.input", "busy");
    let (status, _) = page.ask("POST", &keys, json!({ "keys": "y" })).await;
    assert_eq!(status, 409);
    assert_eq!(page.core().of("terminal.input").len(), 2 + AGAIN.0 as usize);
}

#[tokio::test]
async fn a_size_is_told_and_a_closed_view_is_gone() {
    let page = Page::new();
    let view = page.opened().await;
    let size = format!("/mira/view/{view}/size");
    page.ask("POST", &size, json!({ "cols": 1000, "rows": 1 })).await;
    let sizes = page.core().of("terminal.resize");
    assert_eq!((&sizes[1]["cols"], &sizes[1]["rows"]), (&json!(400), &json!(2)));
    let (status, _) = page.ask("DELETE", &format!("/mira/view/{view}"), Value::Null).await;
    assert_eq!(status, 200);
    assert_eq!(page.core().of("terminal.unwatch").len(), 1);
    for (method, path, body) in [
        ("GET", format!("/mira/view/{view}?after=1"), Value::Null),
        ("POST", size, json!({ "cols": 80, "rows": 24 })),
        ("POST", format!("/mira/view/{view}/keys"), json!({ "keys": "x" })),
    ] {
        let (status, said) = page.ask(method, &path, body).await;
        assert_eq!((status, said["code"].as_str()), (404, Some("unknown_view")), "{path}");
    }
}

#[tokio::test]
async fn a_terminal_that_does_not_open_says_why() {
    let page = Page::new();
    let size = json!({ "cols": 80, "rows": 24 });
    page.core().refusing.insert("agent.declare", "away");
    for (agent, why) in [("idle", "no_subscription"), ("left", "excluded"), ("far", "away")] {
        let (status, said) = page.ask("POST", &format!("/{agent}/view"), size.clone()).await;
        assert_eq!((status, said["code"].as_str()), (409, Some(why)), "{agent}");
    }
    page.core().refusing.insert("terminal.open", "blocked");
    let (status, said) = page.ask("POST", "/mira/view", size).await;
    assert_eq!((status, said["code"].as_str()), (409, Some("blocked")));
    assert!(page.core().of("terminal.watch").is_empty());
}

/// The core has a session of this agent's terminal that runs.
fn running(page: &Page, agent: &str) {
    let frame = json!({ "session_id": "p1", "state": "blocked", "program": "claude", "reason": "rate_limit" });
    page.core().frames.insert(agent.to_owned(), frame);
}

#[tokio::test]
async fn a_session_that_runs_is_shown_and_takes_keys_whatever_the_declaration_answers() {
    let size = json!({ "cols": 80, "rows": 24 });
    for why in ["limit", "sign_in"] {
        let mut ship = ship(crew());
        ship.ways.place = Box::new(move |_, _| Ok(json!({ "refused": { "code": why } })));
        let page = Page::of(ship);
        // With nothing to show the refusal is the answer, and nothing is started.
        let (status, said) = page.ask("POST", "/mira/view", size.clone()).await;
        assert_eq!((status, said["code"].as_str()), (409, Some(why)));
        assert!(page.core().of("terminal.open").is_empty());
        running(&page, "mira");
        let view = page.opened().await;
        let (status, _) = page.ask("POST", &format!("/mira/view/{view}/keys"), json!({ "keys": "1" })).await;
        assert_eq!(status, 200, "{why}");
        assert_eq!(page.core().of("terminal.input")[0]["text"], "1");
        assert!(page.core().of("terminal.open").is_empty());
    }
}

#[tokio::test]
async fn a_computer_that_is_away_is_said_at_once_and_one_that_only_refuses_shows_its_session() {
    let page = Page::new();
    let size = json!({ "cols": 80, "rows": 24 });
    page.core().refusing.insert("agent.declare", "away");
    running(&page, "far");
    let (status, said) = page.ask("POST", "/far/view", size.clone()).await;
    assert_eq!(status, 200, "{said}");
    page.core().refusing.insert("terminal.inspect", "away");
    let (status, said) = page.ask("POST", "/far/view", size).await;
    assert_eq!((status, said["code"].as_str()), (409, Some("away")));
    assert!(page.core().of("terminal.open").is_empty());
}

#[tokio::test]
async fn a_dropped_file_is_answered_with_its_path_at_the_agent() {
    let Ship { mut ways, .. } = ship(crew());
    ways.carry = Box::new(|person, _, _| {
        (person.id == "captain").then(|| ("note.txt".into(), b"hi".to_vec()))
    });
    let access = Access {
        user: Some(Principal {
            id: "captain".into(),
            name: "Captain".into(),
            email: String::new(),
            owner: true,
        }),
        external: false,
        begin: Arc::new(|_| None),
        end: Arc::new(String::new),
    };
    let ways: &'static Ways = Box::leak(Box::new(ways));
    let page = Page {
        router: routes(ways).layer(Extension(access)),
        ways,
        core: Default::default(),
        _running: pause_test_reader(),
    };
    let line = "[[hh-file:0123456789abcdef0123456789abcdef:2:text%2Fplain:note.txt]]";
    let (status, said) = page.ask("POST", "/mira/file", json!({ "file": line })).await;
    assert_eq!((status, said["path"].as_str()), (200, Some("imports/x/note.txt")));
    let (status, said) = page.ask("POST", "/mira/file", json!({ "file": "note" })).await;
    assert_eq!((status, said["code"].as_str()), (409, Some("file")));
}
