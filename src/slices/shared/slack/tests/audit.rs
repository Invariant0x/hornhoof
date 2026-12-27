//! Regression tests from the shared/slack audit.

use super::super::engine::{Engine, Keep, Parts, Reach};
use super::super::model::{App, Awaiting, Incoming, Link, Outgoing};
use super::super::web::{Live, WebApi, WebError};
use super::helpers::{inbox_says, loopback};
use super::stand::*;
use app_core::access::Principal;
use app_platform::ports::incoming::File;
use axum::{Json, Router, http::Method, routing::any};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

#[tokio::test]
async fn post_ephemeral_uses_post_with_json_body() {
    let seen: Arc<Mutex<Option<(Method, String, Value)>>> = Arc::default();
    let recorded = seen.clone();
    let app = Router::new().route(
        "/chat.postEphemeral",
        any(
            move |method: Method, headers: axum::http::HeaderMap, body: axum::body::Bytes| {
                let recorded = recorded.clone();
                async move {
                    let content_type = headers
                        .get(axum::http::header::CONTENT_TYPE)
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or_default()
                        .to_owned();
                    let parsed = serde_json::from_slice(&body).unwrap_or(Value::Null);
                    *lock(&recorded) = Some((method, content_type, parsed));
                    Json(json!({ "ok": true, "message_ts": "1.2" }))
                }
            },
        ),
    );
    let base = loopback(app).await;
    let params = json!({ "channel": "C1", "user": "U1", "text": "hi" });
    let answer = Live::new(TOKEN, &base)
        .call("chat.postEphemeral", params.clone())
        .await;
    assert_eq!(answer.map(|v| v["ok"].clone()), Ok(json!(true)));
    let Some((method, content_type, body)) = lock(&seen).clone() else {
        panic!("request captured");
    };
    assert_eq!(method, Method::POST);
    assert!(
        content_type.starts_with("application/json"),
        "{content_type}"
    );
    assert_eq!(body, params);
}

#[tokio::test]
async fn notice_for_linked_member_in_channel_routes_to_dm_and_recovers_after_lost_post() {
    let stand = Stand::new();
    stand.connect_app();
    stand.link("anna", "U1", "D1", false);
    stand.consent(true);
    let _ = stand.engine.change(|s| {
        s.channels.entry("C1".into()).or_default().conversation = Some("group:ops".into());
        stand.engine.notice(s, "U1", "C1", "not_delivered");
    });
    assert_eq!(state_of(&stand).outgoing[0].channel, "D1");
    stand
        .fake
        .then("chat.postMessage", Err(WebError::unreachable()));
    stand.fake.set(
        "chat.postMessage",
        Ok(json!({ "ok": true, "ts": "1700000009.000100" })),
    );
    stand.fake.set(
        "conversations.history#D1",
        Ok(json!({ "ok": true, "messages": [] })),
    );
    stand.engine.work_once().await;
    stand.advance(60_000);
    stand.engine.work_once().await;
    let state = state_of(&stand);
    assert!(state.outgoing.is_empty(), "{:?}", state.outgoing);
    assert!(state.failed.is_empty(), "{:?}", state.failed);
    assert_eq!(stand.fake.unexpected(), 0);
    let history: Vec<Value> = stand
        .fake
        .calls()
        .into_iter()
        .filter(|(m, _)| m == "conversations.history")
        .map(|(_, p)| p["channel"].clone())
        .collect();
    assert_eq!(history, [json!("D1")]);
}

#[tokio::test]
async fn follow_dialogs_moves_awaiting_and_outgoing_to_new_dm_without_old_thread() {
    let stand = Stand::new();
    stand.connect_app();
    stand.link("anna", "U1", "D0", false);
    stand.consent(true);
    stand.people.agent("mira", "Mira");
    stand.people.may_reach("anna", "mira", Some(true));
    let _ = stand.engine.change(|s| {
        if let Some(l) = s.links.get_mut("anna") {
            l.threads.insert("mira".into(), ROOT.into());
        }
        s.awaiting.push(Awaiting {
            request_id: "req-1".into(),
            agent_id: "mira".into(),
            member_id: "anna".into(),
            channel: "D0".into(),
            thread_ts: Some(ROOT.into()),
            told: false,
        });
        s.outgoing.push(Outgoing {
            id: "out-1".into(),
            member_id: Some("anna".into()),
            channel: "D0".into(),
            thread_ts: Some(ROOT.into()),
            text: "Queued.".into(),
            conversation: "direct:mira".into(),
            kind: "answer".into(),
            ..Default::default()
        });
    });
    stand.fake.set(
        "conversations.list",
        Ok(json!({ "ok": true, "channels": [{ "id": "D1", "user": "U1", "is_im": true }] })),
    );
    stand.fake.set(
        "conversations.history#D1",
        Ok(json!({ "ok": true, "messages": [] })),
    );
    stand.fake.set(
        "chat.postMessage",
        Ok(json!({ "ok": true, "ts": "1700000009.000100" })),
    );
    inbox_says(
        &stand,
        200,
        json!({ "deliveryState": "completed", "responseText": "Done." }),
    );
    assert!(stand.engine.poll_once().await.is_ok());
    let moved = state_of(&stand);
    assert_eq!(moved.links["anna"].dm, "D1");
    assert!(moved.links["anna"].threads.is_empty());
    assert_eq!(moved.awaiting[0].channel, "D1");
    assert_eq!(moved.awaiting[0].thread_ts, None);
    assert_eq!(moved.outgoing[0].channel, "D1");
    assert_eq!(moved.outgoing[0].thread_ts, None);
    stand.engine.work_once().await;
    stand.engine.work_once().await;
    let posted = stand.posted();
    assert_eq!(posted.len(), 2, "{posted:?}");
    for post in posted {
        assert_eq!(post["channel"], "D1");
        assert!(post.get("thread_ts").is_none(), "{post}");
    }
    assert_eq!(stand.fake.unexpected(), 0);
}

#[tokio::test]
async fn rate_limit_on_old_thread_keeps_cut_so_next_round_reads_bound_channel() {
    let stand = Stand::new();
    stand.connect_app();
    stand.advance(2 * 86_400_000);
    stand.link("anna", "U1", "D1", false);
    stand.people.may_join("anna", "group:ops", Some(true));
    let _ = stand.engine.change(|s| {
        if let Some(l) = s.links.get_mut("anna") {
            l.threads.insert("mira".into(), ROOT.into());
        }
        s.channels.entry("C1".into()).or_default().conversation = Some("group:ops".into());
    });
    stand.fake.set(
        "conversations.list",
        Ok(json!({ "ok": true, "channels": [{ "id": "D1", "user": "U1", "is_im": true }] })),
    );
    stand.fake.set(
        "conversations.history#D1",
        Ok(json!({ "ok": true, "messages": [] })),
    );
    stand.fake.set(
        "conversations.history#C1",
        Ok(json!({ "ok": true, "messages": [] })),
    );
    stand.fake.set(
        "conversations.members",
        Ok(json!({ "ok": true, "members": ["U0BOT", "U1"] })),
    );
    stand.fake.then(
        "conversations.replies#D1",
        Err(WebError {
            error: Some("ratelimited".into()),
            retry_after: Some(1),
        }),
    );
    stand.fake.set(
        "conversations.replies#D1",
        Ok(json!({ "ok": true, "messages": [] })),
    );
    let first = stand.engine.poll_once().await;
    assert!(first.is_err_and(|e| e.rate_limited()));
    let second = stand.engine.poll_once().await;
    assert!(second.is_ok(), "{second:?}");
    let history: Vec<Value> = stand
        .fake
        .calls()
        .into_iter()
        .filter(|(m, _)| m == "conversations.history")
        .map(|(_, p)| p["channel"].clone())
        .collect();
    assert_eq!(history, [json!("D1"), json!("C1")]);
    assert_eq!(stand.fake.unexpected(), 0);
}

#[tokio::test]
async fn channel_keeps_non_code_link_text_and_burns_real_link_code() {
    let stand = Stand::new();
    stand.connect_app();
    stand.link("anna", "U1", "D1", false);
    let _ = stand.engine.change(|s| {
        s.channels.entry("C1".into()).or_default().conversation = Some("group:ops".into());
    });
    let secret = code_for(&stand, "anna").await;
    let _ = stand.engine.change(|s| {
        for (ts, text) in [
            ("1700000001.000100", "link https://example.com".to_owned()),
            ("1700000002.000100", format!("link {secret}")),
        ] {
            s.incoming.push(Incoming {
                channel: "C1".into(),
                ts: ts.into(),
                thread_ts: None,
                user: "U1".into(),
                text,
                rest: Value::Null,
                files: Vec::new(),
                direct: false,
                attempts: 0,
                next_at: 0,
            });
        }
    });
    stand.engine.work_once().await;
    stand.engine.work_once().await;
    let texts: Vec<Value> = stand
        .inbox
        .sent_to("groups/ops/messages")
        .into_iter()
        .filter_map(|(_, _, _, body)| Some(body?["text"].clone()))
        .collect();
    assert_eq!(texts, [json!("link https://example.com")]);
    assert!(state_of(&stand).codes.is_empty());
    assert_eq!(send_code(&stand, &secret, "U2", "D2"), Err("code_invalid"));
}

fn engine_with_receive(
    on_receive: impl Fn() + Send + Sync + 'static,
) -> (Arc<Engine>, Arc<People>, Arc<Inbox>, Arc<AtomicBool>) {
    let fake = Arc::new(Fake::default());
    let memory = Memory::new(true);
    let _ = memory.set_token(Some(TOKEN));
    let people = Arc::new(People::default());
    let inbox = Arc::new(Inbox::default());
    *lock(&inbox.people) = people.clone();
    let clock = Arc::new(AtomicU64::new(START));
    let paused = Arc::new(AtomicBool::new(false));
    let (tick, flag) = (clock.clone(), paused.clone());
    let receive: app_platform::ports::incoming::Receive =
        Arc::new(move |_: &Principal, input: Value| {
            on_receive();
            Ok(json!({
                "outcome": "received",
                "id": "00000000000000000000000000000001",
                "name": input["name"],
                "type": "image/png",
                "size": 3,
            }))
        });
    let engine = Engine::new(Parts {
        keep: memory.clone(),
        clients: clients(&fake),
        directory: people.clone(),
        clock: Arc::new(move || tick.load(Ordering::Relaxed)),
        random: Arc::new(|| [7; 16]),
        paused: Arc::new(move || flag.load(Ordering::Relaxed)),
        receive,
        carry: carried(),
    })
    .unwrap_or_else(|_| panic!("engine initializes"));
    engine.attach(inbox.clone());
    let _ = engine.change(|s| {
        s.app = Some(App {
            team_id: "T1".into(),
            team: "Crew".into(),
            url: "https://crew.slack.com/".into(),
            bot_user_id: "U0BOT".into(),
            bot_name: "hornhoof".into(),
            connected_at: START,
            connections: 1,
            no_files: false,
        });
        s.links.insert(
            "anna".into(),
            Link {
                slack_id: "U1".into(),
                dm: "D1".into(),
                name: "anna".into(),
                owner: false,
                linked_at: START,
                threads: BTreeMap::new(),
                heard: BTreeMap::new(),
                reactions: None,
            },
        );
        s.incoming.push(Incoming {
            channel: "D1".into(),
            ts: "1700000001.000100".into(),
            thread_ts: None,
            user: "U1".into(),
            text: "with file".into(),
            rest: json!({ "files": [{ "name": "a.png", "mimetype": "image/png" }] }),
            files: vec![File {
                source: "https://files.slack.com/files-pri/T1-F1/a.png".into(),
                name: "a.png".into(),
                mime: "image/png".into(),
                at: "/files/0".into(),
                line: None,
                lost: None,
            }],
            direct: true,
            attempts: 0,
            next_at: 0,
        });
    });
    people.add("anna", true, false);
    people.agent("mira", "Mira");
    people.may_reach("anna", "mira", Some(true));
    people.can_reach(
        "anna",
        Reach {
            agents: vec![("mira".into(), "Mira".into())],
            orchestrator: Some("mira".into()),
        },
    );
    (engine, people, inbox, paused)
}

#[tokio::test]
async fn compose_rechecks_pause_and_revocation_before_sending_to_inbox() {
    let pause_slot: Arc<Mutex<Option<Arc<AtomicBool>>>> = Arc::default();
    let slot = pause_slot.clone();
    let (engine, _people, inbox, paused) = engine_with_receive(move || {
        if let Some(flag) = lock(&slot).as_ref() {
            flag.store(true, Ordering::Relaxed);
        }
    });
    *lock(&pause_slot) = Some(paused.clone());
    engine.work_once().await;
    assert_eq!(inbox.sends(), 0);
    assert_eq!(engine.read(|s| s.incoming.len()).ok(), Some(1));
    *lock(&pause_slot) = None;
    paused.store(false, Ordering::Relaxed);
    engine.work_once().await;
    assert_eq!(inbox.sends(), 1);
    assert_eq!(engine.read(|s| s.incoming.len()).ok(), Some(0));

    let people_slot: Arc<Mutex<Option<Arc<People>>>> = Arc::default();
    let slot = people_slot.clone();
    let (engine, people, inbox, _paused) = engine_with_receive(move || {
        if let Some(p) = lock(&slot).as_ref() {
            p.add("anna", false, false);
        }
    });
    *lock(&people_slot) = Some(people);
    engine.work_once().await;
    assert_eq!(inbox.sends(), 0);
    assert_eq!(engine.read(|s| s.incoming.len()).ok(), Some(0));
    assert_eq!(
        engine
            .read(|s| s.outgoing.iter().any(|o| o.kind == "notice"))
            .ok(),
        Some(true)
    );
}
