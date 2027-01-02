//! MEDIA delivery 3 (tests): files of a department's group. The server asks `departments`
//! (here: a stand-in that answers as its contract says) who is in the group, and only an agent who is in
//! it now and whose letter was written receives the file.
use super::super::operations::{attach, confirm, peers, release};
use super::letters::{Rig, person, rig_known, send};
use super::*;
use app_core::access::Principal;
use app_platform::operations::OperationError;
use axum::http::Request;
use serde_json::{Value, json};
use std::{cell::RefCell, rc::Rc};

pub(super) const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR a picture";
pub(super) const OGG: &[u8] = b"OggS\0\x02\0\0\0\0\0\0\0\0a voice";

/// What the stand-ins know: the departments and what was asked of them.
#[derive(Default)]
pub(super) struct World {
    pub(super) roster: Vec<(&'static str, Vec<&'static str>)>,
    /// `(subject id, owner slice, operation, input)` of every question.
    pub(super) asked: Vec<(String, String, String, Value)>,
}

impl World {
    pub(super) fn asked_of(&self, op: &str) -> Vec<&(String, String, String, Value)> {
        self.asked.iter().filter(|a| a.2 == op).collect()
    }
}

pub(super) type Shared = Rc<RefCell<World>>;

/// The stand-ins in place of the real slices, for the test running on this thread.
pub(super) fn install(world: &Shared) {
    let w = world.clone();
    peers::set(Rc::new(
        move |who: &Principal, owner: &str, op: &str, input: Value| {
            w.borrow_mut().asked.push((
                who.id.clone(),
                owner.to_owned(),
                op.to_owned(),
                input.clone(),
            ));
            let w = w.borrow();
            match (owner, op) {
            ("shared/departments", "roster") if who.id.trim().is_empty() => {
                Err(OperationError::Forbidden)
            }
            ("shared/departments", "roster") => Ok(Value::Array(
                w.roster
                    .iter()
                    .map(|(id, agents)| {
                        json!({ "id": id, "name": id, "agentIds": agents, "personIds": [] })
                    })
                    .collect(),
            )),
            _ => Err(OperationError::UnknownOperation),
        }
        },
    ));
}

pub(super) struct Room {
    pub(super) rig: Rig,
    pub(super) world: Shared,
}

/// Departments ops (mira, lev) and dev (ada).
pub(super) fn room() -> Room {
    let rig = rig_known(Arc::new(|t: &Thread| match t {
        Thread::Direct(a) => ["mira", "lev", "ada"].contains(&a.as_str()),
        Thread::Group(d) => d == "ops" || d == "dev" || d == "crew" || d == "room-a",
        Thread::Meeting(s) => s == "task/b",
    }));
    let world = Rc::new(RefCell::new(World {
        roster: vec![("ops", vec!["mira", "lev"]), ("dev", vec!["ada"])],
        asked: Vec::new(),
    }));
    install(&world);
    Room { rig, world }
}

pub(super) fn captain() -> Principal {
    person("captain", true)
}

pub(super) fn crew(agent: &str) -> Principal {
    app_platform::documents::crew_principal(agent, agent)
}

pub(super) fn run(
    op: fn(&SliceStore, &Principal, &Value) -> Result<Value, OperationError>,
    room: &Room,
    who: &Principal,
    input: Value,
) -> Value {
    op(&room.rig.store, who, &input).unwrap_or_else(|e| json!({ "error": format!("{e:?}") }))
}

/// A draft the owner uploads to the conversation at `path` (as the address spells it): its id.
pub(super) async fn draft_in(
    room: &Room,
    path: &str,
    name: &str,
    bytes: &[u8],
    mime: &str,
) -> String {
    let req = Request::post(format!("/{path}/media"))
        .header("x-file-name", name)
        .header(header::CONTENT_TYPE, mime)
        .body(Body::from(bytes.to_vec()))
        .unwrap();
    let res = send(&room.rig, req).await;
    assert_eq!(res.status(), StatusCode::CREATED, "upload to {path}");
    let body = axum::body::to_bytes(res.into_body(), 1 << 16)
        .await
        .unwrap();
    serde_json::from_slice::<Value>(&body).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

pub(super) async fn picture_in(room: &Room, path: &str) -> String {
    draft_in(room, path, "%D1%84%D0%BE%D1%82%D0%BE.png", PNG, "image/png").await
}

pub(super) fn file(id: &str) -> Value {
    json!([{ "id": id, "size": PNG.len() }])
}

pub(super) fn g_attach(room: &Room, line: &str, letter: &str, to: &str, id: &str) -> Value {
    let input = json!({ "thread": "group:ops", "letter": letter, "line": line, "recipient": to, "files": file(id) });
    run(attach, room, &captain(), input)
}

pub(super) fn g_confirm(room: &Room, letter: &str, to: &str, id: &str) -> Value {
    let input = json!({ "thread": "group:ops", "letter": letter, "recipient": to, "ids": [id] });
    run(confirm, room, &captain(), input)
}

pub(super) fn g_release(room: &Room, letter: &str, to: &str, id: &str) -> Value {
    let input = json!({ "thread": "group:ops", "letter": letter, "recipient": to, "ids": [id] });
    run(release, room, &captain(), input)
}

pub(super) fn refused_as(out: &Value, reason: &str) -> bool {
    out["outcome"] == "refused" && out["reason"] == reason
}

pub(super) fn record(room: &Room, folder: &str, id: &str) -> Value {
    room.rig
        .store
        .read_json(&format!("message-media/{folder}/{id}.json"))
        .unwrap()
        .unwrap()
}

pub(super) async fn delete_draft(room: &Room, path: &str, id: &str) -> StatusCode {
    let req = Request::delete(format!("/{path}/media/{id}"))
        .body(Body::empty())
        .unwrap();
    send(&room.rig, req).await.status()
}
