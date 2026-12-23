//! F08/F93 · a file already sent in a conversation is taken into another one without a second copy: a draft that
//! points at the same bytes. Only sent files can be taken, so the source never goes away under the link.
use super::letters::{Rig, exported, owner_access, person, rig_known, send};
use super::rooms_world::{crew, g_attach, g_confirm, picture_in, room, run};
use super::*;
use axum::http::Request;
use serde_json::{Value, json};

use super::super::operations::{attach, confirm, export, receive};
use app_platform::operations::OperationError;
use base64::{Engine, engine::general_purpose::STANDARD};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR a picture";

fn rig() -> Rig {
    rig_known(Arc::new(
        |t: &Thread| matches!(t, Thread::Direct(a) if a == "mira" || a == "lev"),
    ))
}

async fn answer(rig: &Rig, req: Request<Body>) -> (StatusCode, Vec<u8>) {
    let res = send(rig, req).await;
    let status = res.status();
    let body = axum::body::to_bytes(res.into_body(), 1 << 20)
        .await
        .unwrap();
    (status, body.to_vec())
}

async fn json_answer(rig: &Rig, req: Request<Body>) -> (StatusCode, Value) {
    let (status, body) = answer(rig, req).await;
    (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

async fn upload(rig: &Rig, thread: &str) -> String {
    let req = Request::post(format!("/{thread}/media"))
        .header("x-file-name", "plan.png")
        .header(header::CONTENT_TYPE, "image/png")
        .body(Body::from(PNG.to_vec()))
        .unwrap();
    let (status, body) = json_answer(rig, req).await;
    assert_eq!(status, StatusCode::CREATED);
    body["id"].as_str().unwrap().to_owned()
}

/// The captain's letter takes the draft and is written: the file is sent.
fn send_letter(rig: &Rig, thread: &str, letter: &str, id: &str) {
    let captain = person("captain", true);
    let input =
        json!({ "thread": thread, "letter": letter, "files": [{ "id": id, "size": PNG.len() }] });
    assert_eq!(
        attach(&rig.store, &captain, &input).unwrap()["outcome"],
        "attached"
    );
    let input = json!({ "thread": thread, "letter": letter, "ids": [id] });
    assert_eq!(
        confirm(&rig.store, &captain, &input).unwrap()["ids"],
        json!([id])
    );
}

fn take_request(thread: &str, source: &str, id: &str) -> Request<Body> {
    Request::post(format!("/{thread}/media/take"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({ "thread": source, "id": id }).to_string(),
        ))
        .unwrap()
}

/// Takes a file and returns the id of the new draft.
async fn taken_any(rig: &Rig, thread: &str, source: &str, id: &str) -> String {
    let (status, body) = json_answer(rig, take_request(thread, source, id)).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body["id"].as_str().unwrap().to_owned()
}

/// The same for an uploaded plan.png: the draft shows the original's name, type and size.
async fn taken(rig: &Rig, thread: &str, source: &str, id: &str) -> String {
    let (status, body) = json_answer(rig, take_request(thread, source, id)).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["name"], "plan.png");
    assert_eq!(body["type"], "image/png");
    assert_eq!(body["size"], PNG.len());
    body["id"].as_str().unwrap().to_owned()
}

fn get(thread: &str, id: &str) -> Request<Body> {
    Request::get(format!("/{thread}/media/{id}"))
        .body(Body::empty())
        .unwrap()
}

fn delete(thread: &str, id: &str) -> Request<Body> {
    Request::delete(format!("/{thread}/media/{id}"))
        .body(Body::empty())
        .unwrap()
}

fn files_on_disk(rig: &Rig, folder: &str) -> Vec<String> {
    let mut names: Vec<String> = rig
        .store
        .list(&format!("message-media/{folder}"))
        .unwrap_or_default()
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    names.sort();
    names
}

async fn listed(rig: &Rig) -> Vec<Value> {
    let req = Request::get("/files").body(Body::empty()).unwrap();
    let (status, body) = json_answer(rig, req).await;
    assert_eq!(status, StatusCode::OK);
    body["files"].as_array().unwrap().clone()
}

#[tokio::test]
async fn a_sent_file_is_taken_into_another_conversation_without_a_second_copy() {
    let rig = rig();
    let source = upload(&rig, "direct:mira").await;
    send_letter(&rig, "direct:mira", "l1", &source);
    let link = taken(&rig, "direct:lev", "direct:mira", &source).await;
    assert_ne!(link, source);
    // Only a record in the other conversation: the bytes are not written again.
    assert_eq!(
        files_on_disk(&rig, "direct-lev"),
        vec![format!("{link}.json")]
    );
    assert_eq!(
        answer(&rig, get("direct:lev", &link)).await,
        (StatusCode::OK, PNG.to_vec())
    );
    // It is an ordinary draft: sent like any other, and the receiving agent gets the bytes.
    send_letter(&rig, "direct:lev", "l2", &link);
    let lev = app_platform::documents::crew_principal("lev", "Lev");
    assert_eq!(
        exported(&rig, &lev, "direct:lev", &link)["outcome"],
        "exported"
    );
    // A link to the link points at the original at once.
    let again = taken(&rig, "direct:mira", "direct:lev", &link).await;
    let record: Value = rig
        .store
        .read_json(&format!("message-media/direct-mira/{again}.json"))
        .unwrap()
        .unwrap();
    assert_eq!(
        record["source"],
        json!({ "thread": "direct:mira", "id": source })
    );
}

#[tokio::test]
async fn removing_a_draft_link_leaves_the_original_and_a_link_survives_a_restart() {
    let rig = rig();
    let source = upload(&rig, "direct:mira").await;
    send_letter(&rig, "direct:mira", "l1", &source);
    let link = taken(&rig, "direct:lev", "direct:mira", &source).await;
    assert_eq!(
        answer(&rig, delete("direct:lev", &link)).await.0,
        StatusCode::NO_CONTENT
    );
    assert!(files_on_disk(&rig, "direct-lev").is_empty());
    assert_eq!(
        answer(&rig, get("direct:mira", &source)).await,
        (StatusCode::OK, PNG.to_vec())
    );
    // An unsent link is swept after its day like any draft, and the sweep leaves the original too.
    let link = taken(&rig, "direct:lev", "direct:mira", &source).await;
    assert_eq!(
        store::sweep_now(&rig.store, 1_000_000 + store::DRAFT_TTL_MS),
        1
    );
    assert_eq!(
        answer(&rig, get("direct:lev", &link)).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        answer(&rig, get("direct:mira", &source)).await.0,
        StatusCode::OK
    );
    // A new router over the same folder (a restart) reads the link as before.
    let link = taken(&rig, "direct:lev", "direct:mira", &source).await;
    let restarted = routes(MediaState::new(
        Store::new(rig.store.data_dir().to_path_buf(), 64 * 1024 * 1024),
        Arc::new(|_: &Thread| true),
        Arc::new(|| false),
        Arc::new(|| 2_000_000),
    ));
    let mut req = get("direct:lev", &link);
    req.extensions_mut().insert(owner_access());
    let res = tower::ServiceExt::oneshot(restarted, req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
}

#[tokio::test]
async fn only_a_sent_file_can_be_taken_and_a_refusal_writes_nothing() {
    let rig = rig();
    let draft = upload(&rig, "direct:mira").await;
    let made_up = "ab".repeat(16);
    for (source, id) in [
        ("direct:mira", draft.as_str()),
        ("direct:mira", made_up.as_str()),
        ("direct:lev", draft.as_str()),
    ] {
        let (status, body) = json_answer(&rig, take_request("direct:lev", source, id)).await;
        assert_eq!(
            (status, body["code"].as_str()),
            (StatusCode::NOT_FOUND, Some("media_not_found")),
            "{source} {id}"
        );
    }
    for (source, id) in [
        ("direct:../x", made_up.as_str()),
        ("direct:mira", "../../state"),
    ] {
        let (status, _) = json_answer(&rig, take_request("direct:lev", source, id)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{source} {id}");
    }
    // The target is checked as for an upload: someone who is not there gets no file.
    send_letter(&rig, "direct:mira", "l1", &draft);
    let (status, _) = json_answer(&rig, take_request("direct:eve", "direct:mira", &draft)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(files_on_disk(&rig, "direct-lev").is_empty());
    assert!(files_on_disk(&rig, "direct-eve").is_empty());
}

#[tokio::test]
async fn the_project_files_are_the_sent_originals_newest_first() {
    let rig = rig();
    let first = upload(&rig, "direct:mira").await;
    send_letter(&rig, "direct:mira", "l1", &first);
    let second = upload(&rig, "direct:lev").await;
    send_letter(&rig, "direct:lev", "l2", &second);
    let _draft = upload(&rig, "direct:mira").await;
    let link = taken(&rig, "direct:lev", "direct:mira", &first).await;
    send_letter(&rig, "direct:lev", "l3", &link);
    let files = listed(&rig).await;
    let mut ids: Vec<&str> = files.iter().filter_map(|f| f["id"].as_str()).collect();
    ids.sort();
    let mut expected = vec![first.as_str(), second.as_str()];
    expected.sort();
    assert_eq!(ids, expected, "no draft and no second entry for a link");
    assert_eq!(files[0]["name"], "plan.png");
    assert_eq!(files[0]["size"], PNG.len());
    assert!(
        files[0]["thread"]
            .as_str()
            .is_some_and(|t| t.starts_with("direct:"))
    );
    assert!(files[0].get("path").is_none());
}

/// A router over the rig's folder with its own quota and pause: the project after a restart, or in another state.
fn router(rig: &Rig, quota: u64, paused: bool) -> Router {
    routes(MediaState::new(
        Store::new(rig.store.data_dir().to_path_buf(), quota),
        Arc::new(|_: &Thread| true),
        Arc::new(move || paused),
        Arc::new(|| 2_000_000),
    ))
}

async fn asked_of(app: Router, req: Request<Body>, access: Access) -> (StatusCode, Value) {
    let mut req = req;
    req.extensions_mut().insert(access);
    let res = tower::ServiceExt::oneshot(app, req).await.unwrap();
    let status = res.status();
    let body = axum::body::to_bytes(res.into_body(), 1 << 20)
        .await
        .unwrap();
    (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

#[tokio::test]
async fn only_the_captain_takes_and_lists_and_a_paused_project_or_a_failed_write_leaves_no_draft() {
    let rig = rig();
    let source = upload(&rig, "direct:mira").await;
    send_letter(&rig, "direct:mira", "l1", &source);
    let guest = || Access {
        user: Some(person("guest", false)),
        ..owner_access()
    };
    let take = || take_request("direct:lev", "direct:mira", &source);
    for req in [take(), Request::get("/files").body(Body::empty()).unwrap()] {
        let (status, _) = asked_of(router(&rig, 1 << 26, false), req, guest()).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }
    let (status, body) = asked_of(router(&rig, 1 << 26, true), take(), owner_access()).await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::SERVICE_UNAVAILABLE, Some("paused"))
    );
    let (status, body) = asked_of(router(&rig, 1, false), take(), owner_access()).await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::INSUFFICIENT_STORAGE, Some("quota_exceeded"))
    );
    assert!(files_on_disk(&rig, "direct-lev").is_empty());
    // A letter that took the source but is not written yet: not a sent file.
    let pending = upload(&rig, "direct:mira").await;
    let input = json!({ "thread": "direct:mira", "letter": "l9", "files": [{ "id": pending, "size": PNG.len() }] });
    attach(&rig.store, &person("captain", true), &input).unwrap();
    let (status, _) = json_answer(&rig, take_request("direct:lev", "direct:mira", &pending)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_file_goes_into_a_group_and_out_of_one_as_the_same_bytes() {
    let room = room();
    let source = picture_in(&room, "direct:mira").await;
    send_letter(&room.rig, "direct:mira", "l1", &source);
    let link = taken_any(&room.rig, "group:ops", "direct:mira", &source).await;
    assert_eq!(
        g_attach(&room, "line1", "g1", "lev", &link)["outcome"],
        "attached"
    );
    assert_eq!(g_confirm(&room, "g1", "lev", &link)["outcome"], "confirmed");
    let input = json!({ "thread": "direct:lev", "id": link });
    let out = run(export, &room, &crew("lev"), input);
    assert_eq!(out["outcome"], "exported", "{out}");
    assert_eq!(out["size"], super::rooms_world::PNG.len());
    // And from the group back into a direct conversation: the link points at the first upload.
    let back = taken_any(&room.rig, "direct:lev", "group:ops", &link).await;
    let record: Value = room
        .rig
        .store
        .read_json(&format!("message-media/direct-lev/{back}.json"))
        .unwrap()
        .unwrap();
    assert_eq!(
        record["source"],
        json!({ "thread": "direct:mira", "id": source })
    );
}

/// A sent record written straight into the store, as an upload and its letter would leave it.
fn record_of_a_sent_file(n: usize) -> (String, Value) {
    let id = format!("{n:032x}");
    let record = json!({
        "id": id, "thread": "direct:mira", "name": "a.png", "type": "image/png",
        "size": 1, "createdAtMs": n, "attachedTo": "l",
    });
    (format!("message-media/direct-mira/{id}.json"), record)
}

#[tokio::test]
async fn the_list_carries_the_newest_two_hundred_and_passes_over_a_broken_record() {
    let rig = rig();
    for n in 1..=201 {
        let (path, record) = record_of_a_sent_file(n);
        rig.store.write_json(&path, &record).unwrap();
    }
    let folder = rig.store.data_dir().join("message-media/direct-mira");
    std::fs::write(folder.join(format!("{}.json", "f".repeat(32))), b"not json").unwrap();
    let files = listed(&rig).await;
    assert_eq!(files.len(), 200);
    assert_eq!(files[0]["atMs"], 201);
    assert_eq!(files[199]["atMs"], 2);
    // A record whose source is no address of a file is simply not found.
    let (path, mut record) = record_of_a_sent_file(500);
    record["source"] = json!({ "thread": "direct:../x", "id": "../../state" });
    rig.store.write_json(&path, &record).unwrap();
    let id = format!("{:032x}", 500);
    assert_eq!(
        answer(&rig, get("direct:mira", &id)).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn a_file_a_member_brought_is_theirs_alone_and_no_file_of_the_project() {
    let rig = rig();
    let eve = person("eve", false);
    let input = json!({
        "thread": "direct:mira", "name": "../a.bin", "type": "",
        "data": STANDARD.encode([0u8, 1, 2]),
    });
    let got = receive(&rig.store, &|_| true, &eve, &input).unwrap();
    assert_eq!(
        (&got["outcome"], &got["name"], &got["type"]),
        (
            &json!("received"),
            &json!("a.bin"),
            &json!("application/octet-stream")
        )
    );
    let id = got["id"].as_str().unwrap();
    let ask = |file: &str, size: u64| json!({ "thread": "direct:mira", "letter": "l1", "files": [{ "id": file, "size": size }] });
    for other in [person("oz", false), person("captain", true)] {
        let refused = attach(&rig.store, &other, &ask(id, 3));
        assert_eq!(refused, Err(OperationError::Forbidden), "{}", other.id);
    }
    // Nor does the member bind a file of somebody else.
    let owners = upload(&rig, "direct:mira").await;
    let refused = attach(&rig.store, &eve, &ask(&owners, PNG.len() as u64));
    assert_eq!(refused, Err(OperationError::Forbidden));
    let attached = attach(&rig.store, &eve, &ask(id, 3)).unwrap();
    assert_eq!(attached["outcome"], "attached");
    let written = json!({ "thread": "direct:mira", "letter": "l1", "ids": [id] });
    let confirmed = confirm(&rig.store, &eve, &written).unwrap();
    assert_eq!(confirmed["ids"], json!([id]));
    assert!(listed(&rig).await.is_empty());
    let (status, _) = json_answer(&rig, take_request("direct:lev", "direct:mira", id)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
