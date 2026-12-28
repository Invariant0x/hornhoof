//! F90: whatever a person sends reaches the agent: words, files, what Slack names by a subtype of its own and
//! reactions, each with what it is. Nothing is lost silently, and nothing of a stranger is kept.

use super::super::{
    model::State,
    web::{Live, WebApi, WebError, refused_file},
};
use super::stand::*;
use app_platform::ports::incoming::Miss;
use serde_json::{Value, json};

const URL: &str = "https://files.slack.com/files-pri/T1-F1/download/a.png";

fn file(n: u8) -> Value {
    json!({
        "id": format!("FSECRET{n}"), "name": format!("a{n}.png"), "title": "A", "mimetype": "image/png", "size": 3,
        "url_private": format!("https://files.slack.com/files-pri/T1-F{n}/a.png"),
        "url_private_download": format!("https://files.slack.com/files-pri/T1-F{n}/download/a.png"),
        "thumb_64": "https://files.slack.com/files-tmb/x.png", "permalink": "https://crew.slack.com/files/x",
        "preview": "abc",
    })
}

/// A message of Anna with these keys beside who wrote it and when.
fn message(ts: &str, extra: Value) -> Value {
    let mut m = json!({ "type": "message", "ts": ts, "user": "U1" });
    for (key, value) in extra.as_object().into_iter().flatten() {
        m[key] = value.clone();
    }
    m
}

fn says(stand: &Stand, messages: Vec<Value>) {
    stand.fake.set(
        "conversations.history#D1",
        Ok(json!({ "ok": true, "messages": messages })),
    );
}

fn anna() -> Stand {
    let stand = Stand::new();
    stand.anna_with_mira();
    stand.in_thread(&[]);
    stand
}

async fn work(stand: &Stand) {
    round(stand).await;
    for _ in 0..3 {
        stand.engine.work_once().await;
    }
}

fn texts(stand: &Stand, sub: &str) -> Vec<String> {
    let sent = stand.inbox.sent_to(sub);
    sent.iter()
        .filter_map(|(_, _, _, body)| body.as_ref()?["text"].as_str().map(str::to_owned))
        .collect()
}

#[tokio::test]
async fn a_plain_upload_is_its_words_and_the_line_of_the_file() {
    let stand = anna();
    let mut upload = file(1);
    upload["title"] = upload["name"].clone();
    let extra =
        json!({ "text": "here", "subtype": "file_share", "files": [upload], "upload": true });
    says(&stand, vec![message("1700000001.000100", extra)]);
    work(&stand).await;
    let sent = texts(&stand, "mira/send");
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].starts_with("here\n\n[[hh-file:"), "{sent:?}");
}

#[tokio::test]
async fn a_file_with_a_caption_arrives_with_its_content_and_metadata() {
    let stand = anna();
    let extra = json!({ "text": "look &amp; see", "subtype": "file_share", "files": [file(1)], "upload": true });
    says(&stand, vec![message("1700000001.000100", extra)]);
    work(&stand).await;
    let sent = texts(&stand, "mira/send");
    assert_eq!(sent.len(), 1, "{sent:?}");
    let text = &sent[0];
    assert!(text.starts_with("look & see\n\n[Slack] "), "{text}");
    assert!(
        text.contains("name: a1.png") && text.contains("mimetype: image/png"),
        "{text}"
    );
    assert!(text.contains("[[hh-file:"), "{text}");
    for secret in ["FSECRET", "https://", "thumb", "preview"] {
        assert!(!text.contains(secret), "{secret}: {text}");
    }
    let brought = lock(&stand.brought).clone();
    assert_eq!(brought.len(), 1);
    assert_eq!(brought[0].0, "anna");
    assert_eq!(brought[0].1["thread"], "direct:mira");
    assert_eq!(brought[0].1["name"], "a1.png");
    assert_eq!(stand.fake.downloads(), [URL]);
}

#[tokio::test]
async fn a_file_in_a_department_channel_arrives_in_the_group() {
    let stand = anna();
    stand.people.may_join("anna", "group:ops", Some(true));
    let _ = stand.engine.change(|s| {
        let c = s.channels.entry("C1".into()).or_default();
        c.conversation = Some("group:ops".into());
        c.feed_started = true;
    });
    stand.fake.set(
        "conversations.members",
        Ok(json!({ "ok": true, "members": ["U0BOT", "U1"] })),
    );
    stand.fake.set(
        "conversations.history#C1",
        Ok(json!({ "ok": true, "messages": [message("1700000001.000100", json!({ "text": "", "files": [file(1)] }))] })),
    );
    work(&stand).await;
    let sent = texts(&stand, "groups/ops/messages");
    assert_eq!(sent.len(), 1, "{:?}", stand.inbox.recorded());
    assert!(
        sent[0].starts_with("[Slack] ") && sent[0].contains("[[hh-file:"),
        "{sent:?}"
    );
    assert_eq!(lock(&stand.brought)[0].1["thread"], "group:ops");
}

#[tokio::test]
async fn a_message_of_an_unknown_kind_arrives_and_a_line_about_the_channel_does_not() {
    let stand = anna();
    says(
        &stand,
        vec![
            message(
                "1700000002.000100",
                json!({ "subtype": "huddle_thread", "room": { "name": "talk" } }),
            ),
            message(
                "1700000001.000100",
                json!({ "subtype": "channel_join", "text": "joined" }),
            ),
            message("1700000003.000100", json!({ "text": "x", "bot_id": "B2" })),
            message("1700000004.000100", json!({ "text": "x", "hidden": true })),
            message("1700000005.000100", json!({ "text": "" })),
        ],
    );
    work(&stand).await;
    let sent = texts(&stand, "mira/send");
    assert_eq!(sent, ["[Slack] room (name: talk), subtype: huddle_thread"]);
}

#[tokio::test]
async fn plain_words_and_a_reply_also_sent_to_the_channel_are_only_their_words() {
    let stand = anna();
    let extra = json!({
        "text": "hi", "subtype": "thread_broadcast", "root": { "ts": ROOT }, "thread_ts": ROOT,
        "blocks": [], "attachments": [{ "from_url": "https://example.test" }], "client_msg_id": "c",
    });
    says(&stand, vec![message("1700000001.000100", extra)]);
    work(&stand).await;
    assert_eq!(texts(&stand, "mira/send"), ["hi"]);
}

#[tokio::test]
async fn a_message_passed_on_with_a_comment_arrives_with_its_words_and_file() {
    let stand = anna();
    let shared = json!({ "is_share": true, "text": "their words", "files": [file(1)] });
    let unfurl = json!({ "from_url": "https://example.test", "text": "preview of a link" });
    let extra = json!({ "text": "see this", "attachments": [unfurl, shared] });
    says(&stand, vec![message("1700000001.000100", extra)]);
    work(&stand).await;
    let sent = texts(&stand, "mira/send");
    let text = &sent[0];
    assert!(text.starts_with("see this\n\n[Slack] "), "{text}");
    assert!(
        text.contains("their words") && text.contains("name: a1.png"),
        "{text}"
    );
    assert!(text.contains("[[hh-file:"), "{text}");
    for secret in ["preview of a link", "FSECRET", "files.slack.com"] {
        assert!(!text.contains(secret), "{secret}: {text}");
    }
    assert_eq!(stand.fake.downloads(), [URL]);
    assert_eq!(lock(&stand.brought).len(), 1);
}

#[tokio::test]
async fn an_external_file_is_not_fetched_and_its_link_is_told() {
    let stand = anna();
    let external = json!({
        "name": "plan", "mode": "external", "is_external": true,
        "url_private": "https://drive.example.test/plan",
    });
    says(
        &stand,
        vec![message("1700000001.000100", json!({ "files": [external] }))],
    );
    work(&stand).await;
    let sent = texts(&stand, "mira/send");
    assert!(
        sent[0].contains("not received: an external file"),
        "{sent:?}"
    );
    assert!(
        sent[0].contains("https://drive.example.test/plan"),
        "{sent:?}"
    );
    assert!(stand.fake.downloads().is_empty() && lock(&stand.brought).is_empty());
}

#[tokio::test]
async fn a_sign_in_page_or_a_redirect_instead_of_a_file_leaves_with_the_reason() {
    for (status, html) in [(200, true), (302, false)] {
        let stand = anna();
        stand.fake.file(URL, status, html);
        says(
            &stand,
            vec![message("1700000001.000100", json!({ "files": [file(1)] }))],
        );
        work(&stand).await;
        let sent = texts(&stand, "mira/send");
        assert!(
            sent[0].contains("the app has no files:read"),
            "{status}: {sent:?}"
        );
        assert!(!sent[0].contains("[[hh-file:"));
        assert!(lock(&stand.brought).is_empty());
    }
}

#[tokio::test]
async fn of_five_files_four_arrive_and_the_fifth_is_named_with_the_reason() {
    let stand = anna();
    let files: Vec<Value> = (1..=5).map(file).collect();
    says(
        &stand,
        vec![message("1700000001.000100", json!({ "files": files }))],
    );
    work(&stand).await;
    let sent = texts(&stand, "mira/send");
    assert_eq!(sent[0].matches("[[hh-file:").count(), 4, "{sent:?}");
    assert!(sent[0].contains("not received: more than 4 files"));
    assert_eq!(stand.fake.downloads().len(), 4);
}

#[tokio::test]
async fn a_letter_tried_again_stores_its_file_once() {
    let stand = anna();
    lock(&stand.inbox.answers).push_back(Ok((503, json!({}))));
    says(
        &stand,
        vec![message("1700000001.000100", json!({ "files": [file(1)] }))],
    );
    work(&stand).await;
    stand.advance(600_000);
    stand.engine.work_once().await;
    let sent = texts(&stand, "mira/send");
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0], sent[1]);
    assert_eq!(lock(&stand.brought).len(), 1);
}

#[tokio::test]
async fn nothing_of_a_strangers_file_is_kept() {
    let stand = anna();
    let mut m = message(
        "1700000001.000100",
        json!({ "text": "secret", "files": [file(1)] }),
    );
    m["user"] = json!("U9");
    says(&stand, vec![m]);
    stand.engine.poll_once().await.ok();
    let kept = stand.memory.saved_text();
    assert!(
        !kept.contains("secret") && !kept.contains("FSECRET") && !kept.contains("a1.png"),
        "{kept}"
    );
    assert_eq!(state_of(&stand).incoming.len(), 1);
    stand.engine.work_once().await;
    assert!(stand.fake.downloads().is_empty() && lock(&stand.brought).is_empty());
}

fn reacted(stand: &Stand, items: &[(&str, &[&str])]) {
    let items: Vec<Value> = items
        .iter()
        .map(|(ts, names)| {
            let reactions: Vec<Value> = names
                .iter()
                .map(|n| json!({ "name": n, "users": ["U1"] }))
                .collect();
            json!({ "type": "message", "channel": "D1", "message": {
                "ts": ts, "user": "U0BOT", "text": "Done &amp; dusted", "thread_ts": ROOT, "reactions": reactions,
            }})
        })
        .collect();
    stand
        .fake
        .set("reactions.list", Ok(json!({ "ok": true, "items": items })));
}

async fn look(stand: &Stand) -> Vec<String> {
    stand.advance(5_000);
    work(stand).await;
    texts(stand, "mira/send")
}

#[tokio::test]
async fn a_reaction_on_an_answer_reaches_that_agent_once_and_the_first_look_is_silent() {
    let stand = anna();
    const OLD: &str = "1699000000.000100";
    const ANSWER: &str = "1700000000.900000";
    reacted(&stand, &[(OLD, &["eyes"])]);
    assert!(
        look(&stand).await.is_empty(),
        "the first look only remembers"
    );
    reacted(&stand, &[(ANSWER, &["+1"]), (OLD, &["eyes"])]);
    let sent = look(&stand).await;
    assert_eq!(sent, ["👍 «Done & dusted»"]);
    assert_eq!(look(&stand).await.len(), 1, "the same again is nothing new");
    // Taken off while the message is still listed.
    reacted(&stand, &[(ANSWER, &["+1"]), (OLD, &["tada"])]);
    let sent = look(&stand).await;
    assert_eq!(sent.len(), 2, "what was taken off says nothing: {sent:?}");
    assert!(sent.contains(&"🎉 «Done & dusted»".to_owned()), "{sent:?}");
    // The message left the whole list with its only reaction; put again, it is another letter.
    reacted(&stand, &[(OLD, &["tada"])]);
    assert_eq!(look(&stand).await.len(), 2);
    reacted(&stand, &[(ANSWER, &["+1"]), (OLD, &["tada"])]);
    assert_eq!(look(&stand).await.len(), 3);
    let ids: std::collections::BTreeSet<String> = stand
        .inbox
        .sent_to("mira/send")
        .into_iter()
        .filter_map(|(_, _, _, b)| b?["id"].as_str().map(str::to_owned))
        .collect();
    assert_eq!(ids.len(), 3);
}

#[tokio::test]
async fn what_a_list_cut_at_its_limit_leaves_out_is_neither_removed_nor_new() {
    let stand = anna();
    reacted(&stand, &[("1700000000.900000", &["+1"])]);
    look(&stand).await;
    stand.fake.set(
        "reactions.list",
        Ok(json!({ "ok": true, "items": [], "response_metadata": { "next_cursor": "more" } })),
    );
    look(&stand).await;
    reacted(&stand, &[("1700000000.900000", &["+1"])]);
    assert!(look(&stand).await.is_empty());
}

#[tokio::test]
async fn an_inbox_that_does_not_answer_is_no_failure_of_slack_where_no_department_has_a_channel() {
    let stand = anna();
    stand.people.may_join("anna", "group:ops", None);
    says(
        &stand,
        vec![message("1700000001.000100", json!({ "text": "hello" }))],
    );
    assert_eq!(stand.engine.poll_once().await.unwrap(), 1);
    assert_eq!(stand.engine.status(), "running");
    assert_eq!(stand.fake.count("reactions.list"), 1);
}

#[tokio::test]
async fn without_reactions_read_messages_are_read_and_slack_is_asked_hourly() {
    let stand = anna();
    stand.fake.set("reactions.list", refused("missing_scope"));
    says(
        &stand,
        vec![message("1700000001.000100", json!({ "text": "hello" }))],
    );
    work(&stand).await;
    stand.advance(60_000);
    stand.engine.poll_once().await.unwrap();
    assert_eq!(texts(&stand, "mira/send"), ["hello"]);
    assert_eq!(stand.fake.count("reactions.list"), 1);
    assert_eq!(stand.engine.status(), "running");
    stand.advance(3_600_000);
    stand.engine.poll_once().await.unwrap();
    assert_eq!(stand.fake.count("reactions.list"), 2);
}

#[test]
fn a_state_kept_before_is_read() {
    let kept = r#"{"incoming":[{"channel":"D1","ts":"1.1","user":"U1","text":"hi","direct":true}],
        "links":{"anna":{"slackId":"U1","dm":"D1","name":"Anna","owner":false,"linkedAt":1}}}"#;
    let state: State = serde_json::from_str(kept).unwrap();
    assert!(state.incoming[0].rest.is_null() && state.incoming[0].files.is_empty());
    assert!(state.links["anna"].reactions.is_none());
}

#[tokio::test]
async fn the_token_goes_to_no_address_but_slacks() {
    let api = Live::new(TOKEN, "https://slack.com/api");
    for url in [
        "http://files.slack.com/x",
        "https://files.slack.com.evil.test/x",
        "https://evil.test/files.slack.com",
        "https://files.slack.com@evil.test/x",
        "https://evilslack.com/x",
        "file:///etc/passwd",
    ] {
        let answer = api.download(url, "image/png").await;
        assert!(
            matches!(answer, Err(Miss::Never(ref r)) if r == "not an address of Slack"),
            "{url}"
        );
    }
    assert!(matches!(
        refused_file(429, Some(7), false, ""),
        Some(Miss::Later {
            retry_after: Some(7),
            ..
        })
    ));
    assert!(matches!(
        refused_file(503, None, false, ""),
        Some(Miss::Later { .. })
    ));
    assert!(refused_file(200, None, true, "text/html").is_none());
}

// ---------- replies in a thread the agent did not start ----------

/// A root of the bot's ordinary answer, later than the connection, with a reply after it.
const BOT_ROOT: &str = "1700000002.000100";
const REPLY: &str = "1700000003.000100";

fn threaded(root: &str, latest: &str) -> Value {
    json!({ "ts": root, "user": "U0BOT", "bot_id": "B1", "text": "done", "latest_reply": latest })
}

fn reply(ts: &str, root: &str) -> Value {
    json!({ "ts": ts, "user": "U1", "text": "why?", "thread_ts": root })
}

fn thread_says(stand: &Stand, channel: &str, messages: Vec<Value>) {
    stand.fake.set(
        &format!("conversations.replies#{channel}"),
        Ok(json!({ "ok": true, "messages": messages })),
    );
}

/// Anna whose agents have no thread of their own, so only the threads of the look are asked.
fn anna_without_roots() -> Stand {
    let stand = anna();
    let _ = stand.engine.change(|s| {
        if let Some(l) = s.links.get_mut("anna") {
            l.threads.clear();
        }
    });
    stand
}

fn oldest_asked(stand: &Stand) -> Vec<Value> {
    let calls = stand.fake.calls().into_iter();
    calls
        .filter(|(m, _)| m == "conversations.replies")
        .map(|(_, p)| p["oldest"].clone())
        .collect()
}

#[tokio::test]
async fn a_reply_under_an_ordinary_line_of_the_bot_reaches_the_orchestrator_once() {
    let stand = anna_without_roots();
    says(&stand, vec![threaded(BOT_ROOT, REPLY)]);
    thread_says(
        &stand,
        "D1",
        vec![threaded(BOT_ROOT, REPLY), reply(REPLY, BOT_ROOT)],
    );
    work(&stand).await;
    work(&stand).await;
    assert_eq!(texts(&stand, "mira/send"), ["why?"]);
    assert_eq!(oldest_asked(&stand), [json!(BOT_ROOT)]);
    let held = state_of(&stand);
    assert_eq!(held.awaiting[0].thread_ts.as_deref(), Some(BOT_ROOT));
}

#[tokio::test]
async fn a_reply_also_sent_to_the_channel_is_delivered_once() {
    let stand = anna_without_roots();
    let mut both = reply(REPLY, BOT_ROOT);
    both["subtype"] = json!("thread_broadcast");
    says(&stand, vec![both.clone(), threaded(BOT_ROOT, REPLY)]);
    thread_says(&stand, "D1", vec![threaded(BOT_ROOT, REPLY), both]);
    work(&stand).await;
    assert_eq!(texts(&stand, "mira/send"), ["why?"]);
}

#[tokio::test]
async fn replies_from_before_the_connection_are_not_raised() {
    let stand = anna_without_roots();
    let quiet = threaded("1600000000.000100", "1600000001.000100");
    let woken = threaded("1600000002.000100", REPLY);
    says(&stand, vec![woken.clone(), quiet]);
    thread_says(&stand, "D1", vec![woken, reply(REPLY, "1600000002.000100")]);
    work(&stand).await;
    assert_eq!(oldest_asked(&stand), [json!("1700000000.000000")]);
    assert_eq!(texts(&stand, "mira/send"), ["why?"]);
}

/// Anna's channel C1 carries the department `ops`; nothing was said there yet.
fn quiet_department() -> Stand {
    let stand = anna_without_roots();
    stand.people.may_join("anna", "group:ops", Some(true));
    let _ = stand.engine.change(|s| {
        let c = s.channels.entry("C1".into()).or_default();
        c.conversation = Some("group:ops".into());
        c.feed_started = true;
    });
    stand.fake.set(
        "conversations.members",
        Ok(json!({ "ok": true, "members": ["U0BOT", "U1"] })),
    );
    stand.fake.set(
        "conversations.history#C1",
        Ok(json!({ "ok": true, "messages": [] })),
    );
    stand
}

#[tokio::test]
async fn a_reply_in_a_department_channel_reaches_the_group_once_after_the_members_are_looked_at() {
    let stand = quiet_department();
    work(&stand).await;
    let looks = stand.fake.count("conversations.members");
    stand.fake.set(
        "conversations.history#C1",
        Ok(json!({ "ok": true, "messages": [threaded(BOT_ROOT, REPLY)] })),
    );
    thread_says(
        &stand,
        "C1",
        vec![threaded(BOT_ROOT, REPLY), reply(REPLY, BOT_ROOT)],
    );
    stand
        .fake
        .then("conversations.members", Err(WebError::unreachable()));
    work(&stand).await;
    assert_eq!(stand.fake.count("conversations.replies"), 0);
    assert!(texts(&stand, "groups/ops/messages").is_empty());
    work(&stand).await;
    work(&stand).await;
    assert_eq!(texts(&stand, "groups/ops/messages"), ["why?"]);
    assert_eq!(stand.fake.count("conversations.replies"), 1);
    assert_eq!(stand.fake.count("conversations.members"), looks + 2);
}

#[tokio::test]
async fn the_threads_of_a_channel_lengthen_the_pause_between_rounds() {
    let stand = quiet_department();
    let roots: Vec<Value> = (1..=6)
        .map(|n| threaded(&format!("170000000{n}.000100"), "1700000009.000100"))
        .collect();
    stand.fake.set(
        "conversations.history#C1",
        Ok(json!({ "ok": true, "messages": roots })),
    );
    thread_says(&stand, "C1", vec![]);
    stand.engine.poll_once().await.ok();
    assert_eq!(stand.fake.count("conversations.replies"), 6);
    assert_eq!(stand.engine.pause().as_secs(), 9);
}

#[tokio::test]
async fn an_app_that_read_no_threads_before_raises_no_old_reply_and_delivers_the_new_one_once() {
    let stand = quiet_department();
    let _ = stand
        .engine
        .change(|s| s.advance("C1", "1700000005.000100"));
    let look = |latest: &str| {
        let line = json!({ "ts": "1700000005.000100", "user": "U1", "text": "read long ago" });
        Ok(json!({ "ok": true, "messages": [line, threaded(BOT_ROOT, latest)] }))
    };
    stand.fake.set("conversations.history#C1", look(REPLY));
    thread_says(&stand, "C1", vec![reply(REPLY, BOT_ROOT)]);
    work(&stand).await;
    assert!(oldest_asked(&stand).is_empty());
    let new = "1700000006.000100";
    stand.fake.set("conversations.history#C1", look(new));
    thread_says(&stand, "C1", vec![reply(new, BOT_ROOT)]);
    work(&stand).await;
    work(&stand).await;
    assert_eq!(oldest_asked(&stand), [json!("1700000005.000100")]);
    assert_eq!(texts(&stand, "groups/ops/messages"), ["why?"]);
}

#[tokio::test]
async fn a_thread_that_did_not_answer_is_read_later_though_the_channel_went_on() {
    let stand = quiet_department();
    let line = json!({ "ts": "1700000004.000100", "user": "U1", "text": "next" });
    stand.fake.set(
        "conversations.history#C1",
        Ok(json!({ "ok": true, "messages": [line, threaded(BOT_ROOT, REPLY)] })),
    );
    thread_says(&stand, "C1", vec![reply(REPLY, BOT_ROOT)]);
    stand
        .fake
        .then("conversations.replies#C1", Err(WebError::unreachable()));
    work(&stand).await;
    assert_eq!(texts(&stand, "groups/ops/messages"), ["next"]);
    work(&stand).await;
    assert_eq!(texts(&stand, "groups/ops/messages"), ["next", "why?"]);
}
