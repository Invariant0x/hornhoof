//! MEDIA delivery 2: a letter takes the drafts it names (`attach`), lets go of them if it is not
//! written (`release`), and a sent file is no longer a draft.
use super::*;
use app_core::access::Principal;
use axum::http::Request;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering};
use tower::ServiceExt;

use super::super::operations::{attach, carry, confirm, lines::visible, release};
use base64::{Engine, engine::general_purpose::STANDARD};

static N: AtomicU64 = AtomicU64::new(0);
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR a picture";

pub(super) struct Rig {
    dir: std::path::PathBuf,
    pub(super) app: Router,
    pub(super) store: SliceStore,
    /// The rig's clock (ms); uploads and looks at drafts are stamped with it.
    clock: Arc<AtomicU64>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn rig() -> Rig {
    rig_known(Arc::new(
        |t: &Thread| matches!(t, Thread::Direct(a) if a == "mira" || a == "lev"),
    ))
}

/// A rig whose conversations are the ones `known` lets in.
pub(super) fn rig_known(known: Known) -> Rig {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("hornhoof-letters-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let clock = Arc::new(AtomicU64::new(1_000_000));
    let state = MediaState::new(Store::new(dir.join("data"), 64 * 1024 * 1024), known, {
        let clock = clock.clone();
        Arc::new(move || clock.load(Ordering::SeqCst))
    });
    let store = state.store.clone();
    Rig {
        dir,
        app: routes(state),
        store,
        clock,
    }
}

pub(super) fn person(id: &str, owner: bool) -> Principal {
    Principal {
        id: id.into(),
        name: id.into(),
        email: String::new(),
        owner,
    }
}

pub(super) fn owner_access() -> Access {
    Access {
        user: Some(person("captain", true)),
        external: false,
        begin: Arc::new(|_| None),
        end: Arc::new(String::new),
    }
}

pub(super) async fn send(rig: &Rig, req: Request<Body>) -> Response {
    let mut req = req;
    req.extensions_mut().insert(owner_access());
    rig.app.clone().oneshot(req).await.unwrap()
}

/// A draft of `direct:mira`, as the owner uploads it: its id.
async fn draft(rig: &Rig) -> String {
    let req = Request::post("/direct:mira/media")
        .header("x-file-name", "%D1%84%D0%BE%D1%82%D0%BE.png")
        .header(header::CONTENT_TYPE, "image/png")
        .body(Body::from(PNG.to_vec()))
        .unwrap();
    let res = send(rig, req).await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let body = axum::body::to_bytes(res.into_body(), 1 << 16)
        .await
        .unwrap();
    serde_json::from_slice::<Value>(&body).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn take(rig: &Rig, who: &Principal, thread: &str, letter: &str, files: &[(&str, usize)]) -> Value {
    let files: Vec<Value> = files
        .iter()
        .map(|(id, size)| json!({ "id": id, "size": size }))
        .collect();
    let input = json!({ "thread": thread, "letter": letter, "files": files });
    attach(&rig.store, who, &input).unwrap_or_else(|e| json!({ "error": format!("{e:?}") }))
}

/// The letter was written: inbox confirms the files it took.
fn sent(rig: &Rig, letter: &str, ids: &[&str]) -> Value {
    let input = json!({ "thread": "direct:mira", "letter": letter, "ids": ids });
    confirm(&rig.store, &person("captain", true), &input)
        .unwrap_or_else(|e| json!({ "error": format!("{e:?}") }))
}

fn let_go(rig: &Rig, who: &Principal, letter: &str, ids: &[&str]) -> Value {
    let input = json!({ "thread": "direct:mira", "letter": letter, "ids": ids });
    release(&rig.store, who, &input).unwrap_or_else(|e| json!({ "error": format!("{e:?}") }))
}

#[tokio::test]
async fn only_the_owner_binds_a_draft_of_this_conversation_with_its_exact_size() {
    let rig = rig();
    let id = draft(&rig).await;
    let id = id.as_str();
    let size = PNG.len();
    let captain = person("captain", true);
    let refused = |v: Value| v["reason"].as_str().map(str::to_owned);
    let other_size = take(&rig, &captain, "direct:mira", "l1", &[(id, size + 1)]);
    assert_eq!(refused(other_size).as_deref(), Some("size_mismatch"));
    let other_thread = take(&rig, &captain, "direct:lev", "l1", &[(id, size)]);
    assert_eq!(refused(other_thread).as_deref(), Some("media_not_found"));
    let made_up = take(
        &rig,
        &captain,
        "direct:mira",
        "l1",
        &[("ab".repeat(16).as_str(), size)],
    );
    assert_eq!(refused(made_up).as_deref(), Some("media_not_found"));
    let five = take(&rig, &captain, "direct:mira", "l1", &[(id, size); 5]);
    assert_eq!(refused(five).as_deref(), Some("too_many"));
    let agent = app_platform::documents::crew_principal("mira", "Mira");
    assert_eq!(
        take(&rig, &agent, "direct:mira", "l1", &[(id, size)])["error"],
        "Forbidden"
    );
    let bad_id = take(&rig, &captain, "direct:mira", "l1", &[("../x", size)]);
    assert!(
        bad_id["error"]
            .as_str()
            .is_some_and(|e| e.starts_with("Invalid"))
    );
    // None of that bound it: it is still a draft and can be removed.
    let rec: Value = rig
        .store
        .read_json(&format!("message-media/direct-mira/{id}.json"))
        .unwrap()
        .unwrap();
    assert!(rec.get("attachedTo").is_none());
}

#[tokio::test]
async fn a_bound_file_answers_with_its_record_and_is_no_longer_a_draft() {
    let rig = rig();
    let id = draft(&rig).await;
    let id = id.as_str();
    let size = PNG.len();
    let captain = person("captain", true);
    let out = take(&rig, &captain, "direct:mira", "l1", &[(id, size)]);
    assert_eq!(out["outcome"], "attached");
    assert_eq!(out["files"][0]["name"], "фото.png");
    assert_eq!(out["files"][0]["type"], "image/png");
    assert_eq!(out["files"][0]["size"], size);
    assert_eq!(out["taken"], json!([id]));
    // The same letter again is the same answer, with nothing newly taken; another letter is refused.
    let again = take(&rig, &captain, "direct:mira", "l1", &[(id, size)]);
    assert_eq!(again["files"], out["files"]);
    assert_eq!(again["taken"], json!([]));
    let other = take(&rig, &captain, "direct:mira", "l2", &[(id, size)]);
    assert_eq!(other["reason"], "already_attached");
    // While its letter is being written, the agent gets nothing yet; then the letter is written.
    assert!(!gets(&rig, "mira", id));
    assert_eq!(sent(&rig, "l2", &[id])["ids"], json!([]));
    assert_eq!(sent(&rig, "l1", &[id])["ids"], json!([id]));
    assert!(gets(&rig, "mira", id));
    // Not removed by hand, not swept however old.
    let req = Request::delete(format!("/direct:mira/media/{id}"))
        .body(Body::empty())
        .unwrap();
    let res = send(&rig, req).await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    assert_eq!(store::sweep_now(&rig.store, u64::MAX), 0);
}

#[tokio::test]
async fn a_letter_that_was_not_written_lets_go_of_only_the_files_it_took() {
    let rig = rig();
    let (a, b) = (draft(&rig).await, draft(&rig).await);
    let (a, b) = (a.as_str(), b.as_str());
    let size = PNG.len();
    let captain = person("captain", true);
    assert_eq!(
        take(&rig, &captain, "direct:mira", "l1", &[(a, size)])["taken"],
        json!([a])
    );
    let both = take(&rig, &captain, "direct:mira", "l1", &[(a, size), (b, size)]);
    assert_eq!(both["taken"], json!([b]));
    // Another letter's name lets go of nothing; an agent may not let go at all.
    assert_eq!(let_go(&rig, &captain, "l2", &[a, b])["ids"], json!([]));
    let agent = app_platform::documents::crew_principal("mira", "Mira");
    assert_eq!(let_go(&rig, &agent, "l1", &[a])["error"], "Forbidden");
    assert_eq!(let_go(&rig, &captain, "l1", &[b])["ids"], json!([b]));
    // b is a draft again (removable); a stays with l1.
    let remove = |id: &str| {
        Request::delete(format!("/direct:mira/media/{id}"))
            .body(Body::empty())
            .unwrap()
    };
    assert_eq!(send(&rig, remove(b)).await.status(), StatusCode::NO_CONTENT);
    assert_eq!(send(&rig, remove(a)).await.status(), StatusCode::CONFLICT);
}

/// Whether the file is among those the agent may see and take.
pub(super) fn gets(rig: &Rig, agent: &str, id: &str) -> bool {
    visible(&rig.store, agent).iter().any(|(_, a)| a.id == id)
}

#[tokio::test]
async fn a_letter_never_confirmed_lets_its_files_go_after_ten_minutes() {
    let rig = rig();
    let (a, b) = (draft(&rig).await, draft(&rig).await);
    let (a, b) = (a.as_str(), b.as_str());
    let captain = person("captain", true);
    take(&rig, &captain, "direct:mira", "lost", &[(a, PNG.len())]);
    take(&rig, &captain, "direct:mira", "kept", &[(b, PNG.len())]);
    sent(&rig, "kept", &[b]);
    let now = super::now_ms();
    assert_eq!(
        store::sweep_now(&rig.store, now + store::PENDING_TTL_MS - 60_000),
        0
    );
    assert_eq!(
        store::sweep_now(&rig.store, now + store::PENDING_TTL_MS + 60_000),
        1
    );
    // a is a draft again, with a new day; b stays with its letter.
    let rec = |id: &str| -> Value {
        rig.store
            .read_json(&format!("message-media/direct-mira/{id}.json"))
            .unwrap()
            .unwrap()
    };
    assert!(rec(a).get("attachedTo").is_none() && rec(a).get("pendingSinceMs").is_none());
    assert_eq!(rec(b)["attachedTo"], "kept");
    let again = take(&rig, &captain, "direct:mira", "retry", &[(a, PNG.len())]);
    assert_eq!(again["outcome"], "attached");
}

const HOUR: u64 = 60 * 60 * 1000;

#[tokio::test]
async fn a_draft_the_owner_looks_at_lives_a_day_from_that_look() {
    let rig = rig();
    let id = draft(&rig).await;
    // Created at 1_000_000; looked at 23 hours later.
    rig.clock.store(1_000_000 + 23 * HOUR, Ordering::SeqCst);
    let look = Request::get(format!("/direct:mira/media/{id}"))
        .body(Body::empty())
        .unwrap();
    assert_eq!(send(&rig, look).await.status(), StatusCode::OK);
    assert_eq!(store::sweep_now(&rig.store, 1_000_000 + 24 * HOUR), 0);
    assert_eq!(store::sweep_now(&rig.store, 1_000_000 + 47 * HOUR), 1);
}

#[tokio::test]
async fn the_sweep_checks_each_file_again_under_the_lock_before_it_acts() {
    let rig = rig();
    let id = draft(&rig).await;
    let later = 1_000_000 + 25 * HOUR;
    let found = store::candidates(&rig.store, later);
    assert_eq!(found.len(), 1);
    // A letter takes the draft between the walk and the removal: it stays.
    let captain = person("captain", true);
    take(
        &rig,
        &captain,
        "direct:mira",
        "l1",
        &[(id.as_str(), PNG.len())],
    );
    let (thread, found_id) = &found[0];
    assert_eq!(store::settle(&rig.store, thread, found_id, later), None);
    let rec: Option<Value> = rig
        .store
        .read_json(&format!("message-media/direct-mira/{id}.json"))
        .unwrap();
    assert_eq!(rec.unwrap()["attachedTo"], "l1");
}

#[tokio::test]
async fn only_a_sent_file_of_the_conversation_is_carried_outside_and_telegram_may_ask() {
    let rig = rig();
    let id = draft(&rig).await;
    let id = id.as_str();
    let ask = |thread: &str, most: usize| {
        let input = json!({ "thread": thread, "id": id, "most": most });
        carry(&rig.store, &person("telegram", false), &input).unwrap()
    };
    assert_eq!(ask("direct:mira", PNG.len())["reason"], "media_not_found");
    take(
        &rig,
        &person("captain", true),
        "direct:mira",
        "l1",
        &[(id, PNG.len())],
    );
    sent(&rig, "l1", &[id]);
    let whole = ask("direct:mira", PNG.len());
    assert_eq!(whole["outcome"], "carried");
    assert_eq!(whole["data"], STANDARD.encode(PNG));
    assert_eq!(ask("direct:lev", PNG.len())["reason"], "media_not_found");
    let large = ask("direct:mira", PNG.len() - 1);
    assert_eq!(large["outcome"], "carried");
    assert_eq!(large["data"], Value::Null);
    let contract: Value =
        serde_json::from_str(include_str!("../contract/operations.json")).unwrap();
    assert_eq!(
        contract["carry"]["callers"],
        json!(["shared/telegram", "shared/slack", "shared/inbox", "shared/terminals"])
    );
    assert_eq!(
        contract["carry"]["serviceActors"],
        json!({"shared/telegram": "telegram", "shared/slack": "slack"})
    );
}

#[tokio::test]
async fn a_draft_is_carried_only_to_the_one_who_brought_it() {
    let rig = rig();
    let id = draft(&rig).await;
    let ask = |who: Principal| {
        let input = json!({ "thread": "direct:mira", "id": id, "most": PNG.len() });
        carry(&rig.store, &who, &input).unwrap()
    };
    assert_eq!(ask(person("captain", true))["data"], STANDARD.encode(PNG));
    for other in ["ana", "telegram"] {
        assert_eq!(ask(person(other, false))["reason"], "media_not_found");
    }
}
