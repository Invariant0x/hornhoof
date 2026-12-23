use super::*;
use axum::body::{Body, to_bytes};
use model::Status;
use rand_core::RngCore;
use serde_json::Value;
use std::sync::Arc;
use tower::ServiceExt;

pub(super) fn user(id: &str) -> Principal {
    Principal {
        id: id.into(),
        name: "Captain".into(),
        email: String::new(),
        owner: true,
    }
}
pub(super) fn agent(id: &str) -> Value {
    json!({"id":id,"name":id,"role":"Member","source":"Account A","fingerprint":"a".repeat(64)})
}
pub(super) fn update(version: u64, event: Value) -> Update {
    serde_json::from_value(json!({"scope":"task/a","version":version,"event":event})).unwrap()
}
pub(super) fn members() -> Value {
    json!({"type":"members","members":[agent("mira"),agent("ada")]})
}
pub(super) fn send() -> Value {
    json!({"type":"send","to":["mira","ada"],"text":"Any ideas?","mode":"chat"})
}
pub(super) fn answer(id: &str, text: &str) -> Value {
    json!({"type":"answer","id":id,"text":text,"truncated":false})
}

#[test]
fn invitations_and_replies_are_scoped_versioned_and_attributed() {
    let owner = user("captain");
    let mut log = Journal::default();
    log.update(&owner, update(0, members())).unwrap();
    let sent = log.update(&owner, update(1, send())).unwrap();
    assert_eq!(sent.lines[0].author.id, owner.id);
    assert_eq!(sent.lines[1].author.id, "mira");
    let mut routed_event = answer(&sent.lines[1].id, "Please check this.");
    routed_event["recipientId"] = json!("ada");
    let routed = log.update(&owner, update(2, routed_event)).unwrap();
    assert_eq!(routed.lines.len(), 4);
    assert!(routed.lines[3].automatic);
    assert_eq!(routed.lines[3].reply_to.as_ref(), Some(&routed.lines[1].id));
    let mut second = answer(&routed.lines[2].id, "@mira, yours?");
    second["recipientId"] = json!("mira");
    let latest = log.update(&owner, update(3, second)).unwrap();
    assert_eq!(latest.lines.len(), 4);
    let mut recursive = answer(&latest.lines[3].id, "More?");
    recursive["recipientId"] = json!("mira");
    let done = log.update(&owner, update(4, recursive)).unwrap();
    assert_eq!(done.lines.len(), 4);
    for event in [
        answer(&sent.lines[1].id, "Overwrite"),
        json!({"type":"send","mode":"chat","text":"x","to":["unknown"]}),
        json!({"type":"send","mode":"chat","text":"x","to":["ada","ada"]}),
    ] {
        assert!(log.update(&owner, update(5, event)).is_err());
    }
    let summary =
        json!({"type":"send","mode":"summary","request":"summary-1","text":"Summary","to":["ada"]});
    let first = log.update(&owner, update(5, summary.clone())).unwrap();
    assert_eq!(first.lines.len(), 6);
    assert!(log.update(&owner, update(6, summary)).is_err());
}

#[test]
fn interrupted_messages_survive_member_removal_without_rewriting_history() {
    let owner = user("captain");
    let mut log = Journal::default();
    log.update(&owner, update(0, members())).unwrap();
    let sent = log.update(&owner, update(1, send())).unwrap();
    log.update(
        &owner,
        update(2, answer(&sent.lines[1].id, "Concrete answer")),
    )
    .unwrap();
    let next = log
        .update(
            &owner,
            update(3, json!({"type":"members","members":[agent("ada")]})),
        )
        .unwrap();
    assert_eq!(next.lines[1].text, "Concrete answer");
    assert_eq!(next.lines[1].author.id, "mira");
    assert_eq!(next.lines[2].status, Status::Changed);
    let mut restored: Journal =
        serde_json::from_str(&serde_json::to_string(&log).unwrap()).unwrap();
    let resumed = restored
        .update(
            &owner,
            update(4, json!({"type":"retry","id":next.lines[2].id})),
        )
        .unwrap();
    assert_eq!(resumed.lines[2].status, Status::Pending);
    assert_eq!(resumed.lines[1].status, Status::Answered);
    // What an agent says is kept as said.
    let kept = restored
        .update(
            &owner,
            update(
                5,
                answer(&resumed.lines[2].id, "Authorization: Bearer private"),
            ),
        )
        .unwrap();
    assert_eq!(kept.lines[2].text, "Authorization: Bearer private");
}

fn session(owner: bool, external: bool) -> Access {
    Access {
        user: Some(Principal {
            owner,
            ..user("captain")
        }),
        external,
        begin: Arc::new(|_| None),
        end: Arc::new(String::new),
    }
}
fn post(body: Value) -> Request {
    Request::post("/")
        .header("host", "localhost:3000")
        .header("origin", "http://localhost:3000")
        .header("x-hornhoof", "bridge")
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

#[tokio::test]
async fn local_owner_only_uses_private_files_and_rejects_stale_or_extra_data() {
    let dir = std::env::temp_dir().join(format!(
        "team-log-test-{}-{}",
        std::process::id(),
        rand_core::OsRng.next_u64()
    ));
    let store = Store::new(dir.clone(), 8 * 1024 * 1024)
        .for_slice(SLICE_ID)
        .unwrap();
    let base = routes(store.clone());
    let body = json!({"scope":"project","version":0,"event":members()});
    for access in [session(true, true), session(false, false)] {
        let response = base
            .clone()
            .layer(Extension(access))
            .oneshot(post(body.clone()))
            .await
            .unwrap();
        assert_eq!(response.status(), 403);
    }
    let service = base.layer(Extension(session(true, false)));
    for key in ["host", "origin", "x-hornhoof"] {
        let mut req = post(body.clone());
        req.headers_mut().remove(key);
        assert_eq!(service.clone().oneshot(req).await.unwrap().status(), 403);
    }
    let mut bad = body.clone();
    bad["event"]["members"][0]["prompt"] = json!("private");
    assert_eq!(
        service.clone().oneshot(post(bad)).await.unwrap().status(),
        422
    );
    assert!(!dir.exists());
    assert_eq!(
        service
            .clone()
            .oneshot(post(body.clone()))
            .await
            .unwrap()
            .status(),
        200
    );
    assert_eq!(
        service.clone().oneshot(post(body)).await.unwrap().status(),
        409
    );
    let request = Request::get("/")
        .header("host", "localhost:3000")
        .header("x-hornhoof", "bridge")
        .body(Body::empty())
        .unwrap();
    let response = service.oneshot(request).await.unwrap();
    assert_eq!(
        response.headers()[header::CACHE_CONTROL],
        "private, no-store"
    );
    let bytes = to_bytes(response.into_body(), 16384).await.unwrap();
    assert_eq!(
        serde_json::from_slice::<Journal>(&bytes)
            .unwrap()
            .meetings
            .len(),
        1
    );
    assert!(read(&store, &user("other")).unwrap().meetings.is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn large_department_roster_respects_150_member_and_240_line_capacity_and_persists_across_reload()
 {
    let dir = std::env::temp_dir().join(format!(
        "team-log-large-{}-{}",
        std::process::id(),
        rand_core::OsRng.next_u64()
    ));
    let store = Store::new(dir.clone(), 16 * 1024 * 1024)
        .for_slice(SLICE_ID)
        .unwrap();
    let service = routes(store.clone()).layer(Extension(session(true, false)));

    let ids_150: Vec<String> = (1..=150).map(|i| format!("agent-{i:03}")).collect();
    let roster_150: Vec<Value> = ids_150.iter().map(|id| agent(id)).collect();
    let mut roster_151 = roster_150.clone();
    roster_151.push(agent("agent-151"));

    // 151 valid members must be rejected explicitly with 507 Limit before writing anything.
    let overflow = json!({
        "scope": "task/dept",
        "version": 0,
        "event": { "type": "members", "members": roster_151 }
    });
    assert_eq!(
        service
            .clone()
            .oneshot(post(overflow))
            .await
            .unwrap()
            .status(),
        507
    );
    assert!(!dir.exists());

    // Exact 150-member roster fits inside the 384 KiB body limit and persists cleanly.
    let set_150 = json!({
        "scope": "task/dept",
        "version": 0,
        "event": { "type": "members", "members": roster_150 }
    });
    assert_eq!(
        service
            .clone()
            .oneshot(post(set_150))
            .await
            .unwrap()
            .status(),
        200
    );

    // Broadcasting to all 150 members creates 151 lines (1 captain + 150 pending <= 240).
    let broadcast_1 = json!({
        "scope": "task/dept",
        "version": 1,
        "event": { "type": "send", "to": ids_150, "text": "Department check-in", "mode": "chat" }
    });
    let res = service.clone().oneshot(post(broadcast_1)).await.unwrap();
    assert_eq!(res.status(), 200);
    let bytes = to_bytes(res.into_body(), 1024 * 1024).await.unwrap();
    let after_b1: Meeting = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(after_b1.members.len(), 150);
    assert_eq!(after_b1.lines.len(), 151);

    // A second broadcast pushing protected pending lines past 240 fails with 507 without mutating state.
    let broadcast_2 = json!({
        "scope": "task/dept",
        "version": 2,
        "event": { "type": "send", "to": &ids_150[..90], "text": "Overlap", "mode": "chat" }
    });
    assert_eq!(
        service
            .clone()
            .oneshot(post(broadcast_2))
            .await
            .unwrap()
            .status(),
        507
    );

    // Persisted journal survives reload with all 150 members and 151 lines intact.
    let reloaded = read(&store, &user("captain")).unwrap();
    assert_eq!(reloaded.meetings.len(), 1);
    assert_eq!(reloaded.meetings[0].members.len(), 150);
    assert_eq!(reloaded.meetings[0].lines.len(), 151);
    assert_eq!(reloaded.meetings[0].version, 2);

    // Paid answer with recipientId at the exact 240 protected-line ceiling must still save (not fail 507).
    let owner = user("captain");
    let mut packed = Journal::default();
    let roster_120: Vec<Value> = (1..=120).map(|i| agent(&format!("p-{i:03}"))).collect();
    let ids_119: Vec<String> = (1..=119).map(|i| format!("p-{i:03}")).collect();
    packed
        .update(
            &owner,
            update(0, json!({"type": "members", "members": roster_120})),
        )
        .unwrap();
    let first = packed
        .update(
            &owner,
            update(
                1,
                json!({"type": "send", "to": ids_119, "text": "Batch 1", "mode": "chat"}),
            ),
        )
        .unwrap();
    let full = packed
        .update(
            &owner,
            update(
                2,
                json!({"type": "send", "to": ids_119, "text": "Batch 2", "mode": "chat"}),
            ),
        )
        .unwrap();
    assert_eq!(full.lines.len(), 240);
    let mut reply = answer(&first.lines[1].id, "Answered at ceiling");
    reply["recipientId"] = json!("p-120");
    let saved = packed.update(&owner, update(3, reply)).unwrap();
    assert_eq!(saved.lines[1].status, Status::Answered);
    assert_eq!(saved.lines[1].text, "Answered at ceiling");
    assert_eq!(saved.lines.len(), 240);

    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_answer_paid_for_before_a_pause_is_still_accepted_and_only_once() {
    let owner = user("captain");
    let mut log = Journal::default();
    log.update(&owner, update(0, members())).unwrap();
    let sent = log.update(&owner, update(1, send())).unwrap();
    let id = sent.lines[1].id.clone();
    let stopped = log
        .update(&owner, update(2, json!({"type":"stop","cause":"paused"})))
        .unwrap();
    assert_eq!(stopped.lines[1].status, Status::Paused);
    let kept = log
        .update(&owner, update(3, answer(&id, "Paid answer")))
        .unwrap();
    assert_eq!(kept.lines[1].status, Status::Answered);
    assert_eq!(kept.lines[1].text, "Paid answer");
    // The reply is closed: a second answer cannot overwrite it.
    assert!(log.update(&owner, update(4, answer(&id, "Again"))).is_err());
    // The other reply, stopped by the same pause, may also end as unavailable.
    let other = sent.lines[2].id.clone();
    let failed = log
        .update(
            &owner,
            update(4, json!({"type":"fail","id":other,"cause":"unavailable"})),
        )
        .unwrap();
    assert_eq!(failed.lines[2].status, Status::Unavailable);
}

#[test]
fn a_repeated_host_request_is_refused_long_after_the_lines_were_trimmed() {
    let owner = user("captain");
    let mut log = Journal::default();
    log.update(&owner, update(0, members())).unwrap();
    let mut version = 1;
    // More host requests than lines are kept: the first key must still be remembered.
    for n in 0..400 {
        let event = json!({"type":"members","members":[agent("mira"),agent("ada")],"request":format!("action/{n}")});
        log.update(&owner, update(version, event)).unwrap();
        version += 1;
    }
    let again =
        json!({"type":"members","members":[agent("mira"),agent("ada")],"request":"action/0"});
    assert!(matches!(
        log.update(&owner, update(version, again)),
        Err(Error::Conflict)
    ));
}

#[tokio::test]
async fn a_company_pause_leaves_the_journal_a_plain_record_it_starts_no_work() {
    let _pause = app_platform::work::pause_test_guard().await;
    app_core::pause::set(true);
    let dir = std::env::temp_dir().join(format!(
        "team-log-pause-{}-{}",
        std::process::id(),
        rand_core::OsRng.next_u64()
    ));
    let service = routes(
        Store::new(dir.clone(), 8 * 1024 * 1024)
            .for_slice(SLICE_ID)
            .unwrap(),
    )
    .layer(Extension(session(true, false)));
    let members = json!({"scope":"project","version":0,"event":members()});
    let first = service.clone().oneshot(post(members)).await.unwrap();
    let sent = json!({"scope":"project","version":1,"event":send()});
    let second = service.clone().oneshot(post(sent)).await.unwrap();
    app_core::pause::set(false);
    // The server stores what the owner writes and answers; it asks no model and sends nothing.
    assert_eq!(first.status(), 200);
    assert_eq!(second.status(), 200);
    let body: Value =
        serde_json::from_slice(&to_bytes(second.into_body(), 1 << 20).await.unwrap()).unwrap();
    assert!(body.to_string().contains("Any ideas?"), "{body}");
    let _ = std::fs::remove_dir_all(dir);
}
