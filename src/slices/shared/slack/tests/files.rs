//! A file of an answer goes to Slack as a file; one that cannot go is said by its name.

use super::super::web::WebError;
use super::stand::*;
use serde_json::json;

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
