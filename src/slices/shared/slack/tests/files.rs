//! A file of an answer goes to Slack as a file; one that cannot go is said by its name.

use super::super::{model::Awaiting, web::WebError};
use super::helpers::{inbox_says, queue_answer};
use super::stand::*;
use serde_json::json;
use std::sync::atomic::Ordering;

fn line(n: u32, name: &str) -> String {
    format!("[[hh-file:{n:032}:3:application/pdf:{name}]]")
}

fn stand() -> Stand {
    let stand = Stand::new();
    stand.anna_with_mira();
    stand.consent(true);
    stand.fake.set(
        "chat.postMessage",
        Ok(json!({ "ok": true, "ts": "1700000009.000100" })),
    );
    stand.fake.set(
        "files.getUploadURLExternal",
        Ok(json!({ "ok": true, "upload_url": "https://files.slack.com/upload/v1/x", "file_id": "F1" })),
    );
    stand
        .fake
        .set("files.completeUploadExternal", Ok(json!({ "ok": true })));
    stand
}

fn said(stand: &Stand) -> Vec<String> {
    let posted = stand.posted();
    posted
        .iter()
        .map(|p| p["text"].as_str().unwrap_or_default().to_owned())
        .collect()
}

fn no_files(stand: &Stand) -> bool {
    let kept = stand
        .engine
        .read(|s| s.app.as_ref().is_some_and(|a| a.no_files));
    kept.unwrap_or(false)
}

#[tokio::test]
async fn the_words_go_and_then_the_file_into_the_same_channel_once() {
    let stand = stand();
    let text = format!("Here it is.\n{}", line(1, "report.pdf"));
    queue_answer(&stand, "a-x", &text);
    stand.engine.work_once().await;
    stand.engine.work_once().await;
    assert_eq!(said(&stand), ["Here it is."]);
    let sent = vec![(
        "https://files.slack.com/upload/v1/x".to_owned(),
        b"abc".to_vec(),
    )];
    assert_eq!(stand.fake.uploads(), sent);
    let calls = stand.fake.calls();
    let done = calls
        .iter()
        .find(|(m, _)| m == "files.completeUploadExternal");
    assert_eq!(
        done.map(|(_, p)| (p["channel_id"].clone(), p["files"][0]["id"].clone())),
        Some((json!("D1"), json!("F1")))
    );
    assert_eq!(stand.fake.count("files.completeUploadExternal"), 1);
    assert_eq!(stand.fake.unexpected(), 0);
}

#[tokio::test]
async fn a_file_that_is_too_large_or_gone_is_said_by_its_name() {
    let stand = stand();
    let text = format!("{}\n{}", line(2, "film.mp4"), line(3, "gone.txt"));
    queue_answer(&stand, "a-x", &text);
    stand.engine.work_once().await;
    assert_eq!(said(&stand), ["film.mp4", "gone.txt"]);
    assert!(stand.fake.uploads().is_empty());
    assert_eq!(stand.fake.unexpected(), 0);
}

#[tokio::test]
async fn an_app_without_the_right_sends_the_name_and_the_owner_is_told() {
    let stand = stand();
    stand.fake.set(
        "files.getUploadURLExternal",
        Err(WebError {
            error: Some("missing_scope".into()),
            retry_after: None,
        }),
    );
    queue_answer(&stand, "a-x", &line(1, "report.pdf"));
    stand.engine.work_once().await;
    assert_eq!(said(&stand), ["report.pdf"]);
    assert!(no_files(&stand));
    assert!(
        stand
            .engine
            .read(|s| s.outgoing.is_empty() && s.failed.is_empty())
            .unwrap_or(false),
        "nothing is left over and the channel is not blocked"
    );
}

#[tokio::test]
async fn a_file_whose_outcome_is_open_is_looked_for_before_it_goes_again() {
    let stand = stand();
    stand
        .fake
        .then("files.completeUploadExternal", Err(WebError::unreachable()));
    let there = json!({ "ts": "1700000009.000100", "user": "U0BOT", "files": [{ "id": "F1" }] });
    stand.fake.set(
        "conversations.history#D1",
        Ok(json!({ "ok": true, "messages": [there] })),
    );
    queue_answer(&stand, "a-x", &line(1, "report.pdf"));
    stand.engine.work_once().await;
    stand.advance(60_000);
    stand.engine.work_once().await;
    assert_eq!(stand.fake.count("files.completeUploadExternal"), 1);
    assert!(said(&stand).is_empty());
    assert!(
        stand
            .engine
            .read(|s| s.outgoing.is_empty())
            .unwrap_or(false)
    );
}

#[tokio::test]
async fn a_file_without_words_goes_as_a_file_under_the_name_outside_a_thread_and_from_the_app() {
    let stand = stand();
    let _ = stand.engine.change(|s| {
        s.awaiting.push(Awaiting {
            request_id: "L1".into(),
            agent_id: "mira".into(),
            member_id: "anna".into(),
            channel: "D1".into(),
            thread_ts: None,
            told: false,
        });
    });
    let answered = json!({ "deliveryState": "completed", "responseText": line(1, "report.pdf") });
    inbox_says(&stand, 200, answered);
    stand.engine.work_once().await;
    let said_in_app =
        json!([{ "letterId": "L2", "role": "assistant", "text": line(1, "report.pdf") }]);
    inbox_says(&stand, 200, said_in_app);
    stand.advance(10_000);
    stand.engine.work_once().await;
    assert_eq!(said(&stand), ["Mira:", "Mira:"]);
    assert_eq!(stand.fake.count("files.completeUploadExternal"), 2);
}

#[tokio::test]
async fn a_limit_is_told_once_for_all_that_wait_in_one_place() {
    let stand = stand();
    let waits = |id: &str| Awaiting {
        request_id: id.into(),
        agent_id: "mira".into(),
        member_id: "anna".into(),
        channel: "D1".into(),
        thread_ts: None,
        told: false,
    };
    let _ = stand
        .engine
        .change(|s| s.awaiting.extend(["L1", "L2"].map(waits)));
    let held = json!({ "deliveryState": "queued", "errorCode": "limit" });
    inbox_says(&stand, 200, held);
    // Slack takes one message at a time into a channel.
    for _ in 0..3 {
        stand.engine.work_once().await;
        stand.advance(10_000);
    }
    assert_eq!(said(&stand).len(), 1);
    let told = stand.engine.read(|s| s.awaiting.iter().all(|a| a.told));
    assert!(told.unwrap_or(false));
}

#[tokio::test]
async fn nothing_more_of_an_answer_goes_after_the_app_is_disconnected() {
    let stand = stand();
    let engine = stand.engine.clone();
    stand.fake.on_call(move |method| {
        if method == "files.getUploadURLExternal" {
            let _ = engine.change(|s| {
                s.app = None;
                s.forget_workspace();
            });
        }
    });
    let text = format!("{}\n{}", line(1, "one.pdf"), line(1, "two.pdf"));
    queue_answer(&stand, "a-x", &text);
    stand.engine.work_once().await;
    assert_eq!(stand.fake.count("files.completeUploadExternal"), 0);
    assert_eq!(stand.fake.count("files.getUploadURLExternal"), 1);
    assert!(said(&stand).is_empty());
}

/// The pause is pressed while Slack is being asked where to put the file.
fn pause_during_the_upload(stand: &Stand) {
    let paused = stand.paused.clone();
    stand.fake.on_call(move |method| {
        if method == "files.getUploadURLExternal" {
            paused.store(true, Ordering::Relaxed);
        }
    });
}

fn resume(stand: &Stand) {
    stand.fake.on_call(|_| {});
    stand.paused.store(false, Ordering::Relaxed);
}

#[tokio::test]
async fn a_pause_during_an_upload_holds_the_file_until_the_pause_is_over() {
    let stand = stand();
    pause_during_the_upload(&stand);
    queue_answer(&stand, "a-x", &line(1, "report.pdf"));
    stand.engine.work_once().await;
    assert_eq!(stand.fake.count("files.completeUploadExternal"), 0);
    resume(&stand);
    stand.engine.work_once().await;
    assert_eq!(stand.fake.count("files.completeUploadExternal"), 1);
    assert!(
        stand
            .engine
            .read(|s| s.outgoing.is_empty())
            .unwrap_or(false)
    );
}

#[tokio::test]
async fn a_pause_during_a_refused_upload_holds_the_name_of_the_file_too() {
    let stand = stand();
    stand.fake.set(
        "files.getUploadURLExternal",
        Err(WebError {
            error: Some("missing_scope".into()),
            retry_after: None,
        }),
    );
    pause_during_the_upload(&stand);
    queue_answer(&stand, "a-x", &line(1, "report.pdf"));
    stand.engine.work_once().await;
    assert!(said(&stand).is_empty());
    resume(&stand);
    stand.engine.work_once().await;
    assert_eq!(said(&stand), ["report.pdf"]);
}

#[tokio::test]
async fn a_file_that_cannot_be_asked_for_is_said_by_its_name_and_holds_nothing() {
    let stand = stand();
    queue_answer(&stand, "a-x", &line(1, "report.pdf"));
    // Kept by an older version: where its files stand is not said.
    let _ = stand.engine.change(|s| s.outgoing[0].conversation.clear());
    stand.engine.work_once().await;
    assert_eq!(said(&stand), ["report.pdf"]);
    assert!(
        stand
            .engine
            .read(|s| s.outgoing.is_empty())
            .unwrap_or(false)
    );
}
