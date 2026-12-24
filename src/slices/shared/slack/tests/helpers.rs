//! Small helpers of the scenarios that are not about the stand itself: queues, loopback Slack.

use super::super::engine::Reach;
use super::stand::*;
use axum::Router;
use serde_json::{Value, json};

/// What the agents of `reach` and their orchestrator are, as the company names them.
pub fn reach_of(agents: &[(&str, &str)], orchestrator: Option<&str>) -> Reach {
    Reach {
        agents: agents
            .iter()
            .map(|(id, name)| ((*id).into(), (*name).into()))
            .collect(),
        orchestrator: orchestrator.map(str::to_owned),
    }
}

/// The inbox answers every question with this status and body from now on.
pub fn inbox_says(stand: &Stand, status: u16, body: Value) {
    lock(&stand.inbox.otherwise).replace((status, body));
}

/// An answer for Anna waits in the queue to go out.
pub fn queue_answer(stand: &Stand, id: &str, text: &str) {
    let _ = stand.engine.change(|s| {
        s.outgoing.push(super::super::model::Outgoing {
            id: id.into(),
            member_id: Some("anna".into()),
            channel: "D1".into(),
            thread_ts: None,
            text: text.into(),
            conversation: "direct:mira".into(),
            kind: "answer".into(),
            sent_parts: 0,
            attempts: 0,
            next_at: 0,
            inflight: None,
        });
    });
}

/// A line of a department's conversation waits in the queue to go into its channel.
pub fn queue_line(stand: &Stand, channel: &str, text: &str) {
    queue_answer(stand, "line-1", text);
    let _ = stand.engine.change(|s| {
        if let Some(o) = s.outgoing.last_mut() {
            o.member_id = None;
            o.channel = channel.into();
            o.kind = "line".into();
        }
    });
}

/// A direct message of Slack waiting to be taken in.
pub fn incoming(channel: &str, ts: &str, user: &str, text: &str) -> super::super::model::Incoming {
    super::super::model::Incoming {
        channel: channel.into(),
        ts: ts.into(),
        thread_ts: None,
        user: user.into(),
        text: text.into(),
        rest: Value::Null,
        files: Vec::new(),
        direct: true,
        attempts: 0,
        next_at: 0,
    }
}

/// The owner puts a token in, as in the app.
pub async fn put_app(stand: &Stand, token: &str) -> (u16, Value) {
    call(stand, "PUT", "/app", json!({ "token": token }), captain()).await
}

/// A Slack of the test on a loopback port: the address to give the live client.
pub async fn loopback(app: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap_or_else(|_| panic!("a loopback port"));
    let at = listener
        .local_addr()
        .unwrap_or_else(|_| panic!("an address"));
    tokio::spawn(async move { axum::serve(listener, app).await.ok() });
    format!("http://{at}")
}

/// The owner connects the app with this token; Slack knows the token.
pub async fn connect_with(stand: &Stand, token: &str) -> (u16, Value) {
    stand.fake.set("auth.test", auth_ok());
    put_app(stand, token).await
}
