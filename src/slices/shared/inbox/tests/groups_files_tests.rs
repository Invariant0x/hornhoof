//! F08 · the files of a letter beyond the owner's direct talk: a department's group message and a letter of a
//! meeting. message-media is stood in for here: the tests watch what inbox asks it (thread, letter, line, recipient)
//! and what it does with the answers (confirm what was written, release the rest, write nothing on a refusal).
use super::tests::{Harness, who};
use app_core::access::{Access, Principal};
use app_platform::operations::OperationError;
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use std::{cell::RefCell, collections::HashSet, sync::Arc};

const FILE: &str = "0123456789abcdef0123456789abcdef";
const WITH_FILE: &str =
    "Look at this\n[[hh-file:0123456789abcdef0123456789abcdef:5:image/png:a.png]]";

thread_local! {
    /// What this test's thread asked message-media: the operation and its input.
    static CALLS: RefCell<Vec<(String, Value)>> = const { RefCell::new(Vec::new()) };
    /// The (thread, letter, recipient) keys already bound: a second `attach` of one is a repeat.
    static BOUND: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn forget() {
    CALLS.with(|c| c.borrow_mut().clear());
    BOUND.with(|b| b.borrow_mut().clear());
}

fn calls(op: &str) -> Vec<Value> {
    CALLS.with(|c| {
        c.borrow()
            .iter()
            .filter(|(name, _)| name == op)
            .map(|(_, input)| input.clone())
            .collect()
    })
}

fn recipients(calls: &[Value]) -> Vec<String> {
    let mut names: Vec<String> = calls
        .iter()
        .map(|c| c["recipient"].as_str().unwrap_or_default().to_owned())
        .collect();
    names.sort();
    names
}

/// message-media taking every file: a 5-byte picture; a repeat of one key takes nothing new.
fn media(_: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    CALLS.with(|c| c.borrow_mut().push((op.to_owned(), input.clone())));
    if op != "attach" {
        return Ok(json!({ "outcome": op }));
    }
    let key = format!(
        "{}|{}|{}",
        input["thread"], input["letter"], input["recipient"]
    );
    let repeat = BOUND.with(|b| {
        let mut bound = b.borrow_mut();
        let seen = bound.contains(&key);
        if !seen {
            bound.push(key);
        }
        seen
    });
    let taken = if repeat { json!([]) } else { json!([FILE]) };
    Ok(json!({
        "outcome": "attached",
        "files": [{ "id": FILE, "size": 5, "type": "image/png", "name": "a.png" }],
        "taken": taken,
    }))
}

/// message-media taking the files of everybody but Zed.
fn media_not_for_zed(by: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    if op == "attach" && input["recipient"] == "zed" {
        CALLS.with(|c| c.borrow_mut().push((op.to_owned(), input)));
        return Ok(json!({ "outcome": "refused", "reason": "media_not_found", "id": FILE }));
    }
    media(by, op, input)
}

/// message-media as it is today: a group is refused (Forbidden), a meeting is no thread it knows (invalid_thread).
fn media_direct_only(by: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    let thread = input["thread"].as_str().unwrap_or_default();
    if thread.starts_with("group:") || thread.starts_with("meeting:") {
        CALLS.with(|c| c.borrow_mut().push((op.to_owned(), input.clone())));
    }
    if thread.starts_with("group:") {
        return Err(OperationError::Forbidden);
    }
    if thread.starts_with("meeting:") {
        return Ok(json!({ "outcome": "refused", "reason": "invalid_thread" }));
    }
    media(by, op, input)
}

#[tokio::test]
async fn the_files_of_a_group_message_are_bound_to_each_agents_letter_and_confirmed_once_written() {
    forget();
    let h = Harness::custom("group-files", |s| s.with_media(media));
    let (status, sent) = h.say("anna", WITH_FILE, "c-1").await;
    assert_eq!(status, StatusCode::ACCEPTED, "{sent}");
    let line = sent["message"]["id"].as_str().unwrap().to_owned();
    let attached = calls("attach");
    assert_eq!(recipients(&attached), ["mira", "zed"]);
    for call in &attached {
        assert_eq!(call["thread"], "group:dept-1");
        assert_eq!(call["line"], line.as_str());
        assert_eq!(call["files"], json!([{ "id": FILE, "size": 5 }]));
        let agent = call["recipient"].as_str().unwrap();
        // The letter of the files is the request id of the very letter the agent's mailbox holds.
        assert_eq!(
            vec![call["letter"].as_str().unwrap().to_owned()],
            h.letters(agent).await
        );
    }
    let confirmed = calls("confirm");
    assert_eq!(recipients(&confirmed), ["mira", "zed"]);
    for call in &confirmed {
        assert_eq!(
            (&call["thread"], &call["ids"]),
            (&json!("group:dept-1"), &json!([FILE]))
        );
        let own = attached
            .iter()
            .find(|a| a["recipient"] == call["recipient"])
            .unwrap();
        assert_eq!(call["letter"], own["letter"]);
    }
    assert!(calls("release").is_empty());
    // The history keeps the file line as message-media's own record has it, not as the request had it.
    let page = h.history("anna").await;
    assert_eq!(
        page["messages"][0]["body"],
        format!("Look at this\n\n[[hh-file:{FILE}:5:image/png:a.png]]")
    );
}

#[tokio::test]
async fn a_group_message_without_files_asks_message_media_for_nothing() {
    forget();
    let h = Harness::custom("group-plain", |s| s.with_media(media));
    let (status, sent) = h.say("anna", "No files here", "c-1").await;
    assert_eq!(status, StatusCode::ACCEPTED, "{sent}");
    assert!(CALLS.with(|c| c.borrow().is_empty()));
}

#[tokio::test]
async fn when_only_one_agent_is_written_the_others_files_are_released_and_the_written_ones_confirmed()
 {
    forget();
    // Zed leaves after the files were bound: its mailbox takes no letter, Mira's does.
    let h = Harness::custom("group-partial", |s| {
        s.with_media(media).with_excluded(Arc::new(|id: &str| {
            id == "zed" && !calls("attach").is_empty()
        }))
    });
    let (status, sent) = h.say("anna", WITH_FILE, "c-1").await;
    assert_eq!(status, StatusCode::ACCEPTED, "{sent}");
    assert_eq!(recipients(&calls("attach")), ["mira", "zed"]);
    assert_eq!(recipients(&calls("confirm")), ["mira"]);
    let released = calls("release");
    assert_eq!(recipients(&released), ["zed"]);
    assert_eq!(released[0]["ids"], json!([FILE]));
    assert_eq!(released[0]["thread"], "group:dept-1");
    assert_eq!(h.letters("mira").await.len(), 1);
    assert!(h.letters("zed").await.is_empty());
}

#[tokio::test]
async fn a_refusal_of_message_media_writes_no_line_sends_no_letter_and_lets_go_of_the_files_taken()
{
    forget();
    let h = Harness::custom("group-refused", |s| s.with_media(media_not_for_zed));
    let (status, body) = h.say("anna", WITH_FILE, "c-1").await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::BAD_REQUEST, Some("media_not_found")),
        "{body}"
    );
    assert!(
        h.history("anna").await["messages"]
            .as_array()
            .unwrap()
            .is_empty(),
        "a line was written"
    );
    assert!(h.letters("mira").await.is_empty() && h.letters("zed").await.is_empty());
    assert!(calls("confirm").is_empty());
    let released = calls("release");
    assert_eq!(
        recipients(&released),
        ["mira"],
        "what Mira's attach took was not let go"
    );
    assert_eq!(released[0]["ids"], json!([FILE]));
}

#[tokio::test]
async fn a_repeat_of_the_same_client_id_binds_the_same_keys_and_adds_nothing() {
    forget();
    let h = Harness::custom("group-repeat", |s| s.with_media(media));
    let (first, a) = h.say("anna", WITH_FILE, "c-1").await;
    let (again, b) = h.say("anna", WITH_FILE, "c-1").await;
    assert_eq!((first, again), (StatusCode::ACCEPTED, StatusCode::OK));
    assert_eq!(a, b);
    let keys: HashSet<String> = calls("attach")
        .iter()
        .map(|c| {
            format!(
                "{}|{}|{}|{}",
                c["thread"], c["letter"], c["line"], c["recipient"]
            )
        })
        .collect();
    assert_eq!(keys.len(), 2, "a repeat asked for a new key: {keys:?}");
    assert_eq!(
        h.history("anna").await["messages"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        (h.letters("mira").await.len(), h.letters("zed").await.len()),
        (1, 1)
    );
}

async fn post(h: &Harness, id: &str, source: &str, scope: &str) -> (StatusCode, Value) {
    let body = json!({
        "id": id, "text": WITH_FILE, "source": source, "scope": scope,
        "binding": { "subscriptionId": "sub-1", "profileId": "prof-1" },
    });
    h.call(Method::POST, "/mira/send", who("captain", true), Some(body))
        .await
}

#[tokio::test]
async fn a_letter_of_a_meeting_binds_its_files_to_that_meeting_for_the_agent_it_goes_to() {
    forget();
    let h = Harness::custom("meeting-files", |s| s.with_media(media));
    for (id, scope) in [("meeting_r1", "task/t1"), ("meeting_r2", "project")] {
        let (status, out) = post(&h, id, "meeting", scope).await;
        assert!(status.is_success(), "{status} {out}");
    }
    let attached = calls("attach");
    let threads: Vec<_> = attached.iter().map(|c| c["thread"].clone()).collect();
    assert_eq!(
        threads,
        [json!("meeting:task/t1"), json!("meeting:project")]
    );
    for (call, id) in attached.iter().zip(["meeting_r1", "meeting_r2"]) {
        assert_eq!(
            (&call["letter"], &call["recipient"]),
            (&json!(id), &json!("mira"))
        );
        assert!(
            call.get("line").is_none(),
            "a meeting letter has no group line"
        );
    }
    assert_eq!(calls("confirm").len(), 2);
}

#[tokio::test]
async fn a_direct_letter_binds_as_before_and_no_other_letter_passes_for_a_meeting_or_a_group() {
    forget();
    let h = Harness::custom("meeting-scopes", |s| s.with_media(media));
    for (n, (source, scope)) in [
        ("captain", "direct:captain"),
        ("captain", "task/t1"),
        ("captain", "project"),
        ("meeting", "direct:captain"),
        ("meeting", "group:dept-1"),
    ]
    .into_iter()
    .enumerate()
    {
        let (status, out) = post(&h, &format!("letter_{n}"), source, scope).await;
        assert!(status.is_success(), "{source}/{scope}: {status} {out}");
    }
    let attached = calls("attach");
    assert_eq!(attached.len(), 5);
    for (call, what) in attached.iter().zip([
        "direct",
        "task",
        "project",
        "meeting scope",
        "meeting group",
    ]) {
        assert_eq!(
            call["thread"], "direct:mira",
            "{what} letter went to another conversation"
        );
    }
    // The direct letter keeps its old input exactly: no recipient, no line.
    assert_eq!(attached[0].as_object().unwrap().len(), 3);
}

#[tokio::test]
async fn a_meeting_or_group_that_message_media_does_not_take_refuses_the_letter_with_the_existing_codes()
 {
    forget();
    let h = Harness::custom("refused-by-media", |s| s.with_media(media_direct_only));
    let (status, out) = post(&h, "meeting_r1", "meeting", "task/t1").await;
    assert_eq!(
        (status, out["code"].as_str()),
        (StatusCode::BAD_REQUEST, Some("invalid_thread")),
        "{out}"
    );
    let (_, page) = h
        .call(Method::GET, "/mira/page", who("captain", true), None)
        .await;
    assert!(
        page["conversation"].as_array().is_none_or(Vec::is_empty),
        "a letter was written: {page}"
    );
    let (status, out) = h.say("anna", WITH_FILE, "c-1").await;
    assert_eq!(
        (status, out["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("attachments_not_allowed")),
        "{out}"
    );
    assert!(
        h.history("anna").await["messages"]
            .as_array()
            .unwrap()
            .is_empty(),
        "a line was written"
    );
    assert!(calls("confirm").is_empty());
}

#[tokio::test]
async fn a_meeting_letter_that_is_not_written_lets_go_of_its_files() {
    forget();
    let h = Harness::custom("meeting-unwritten", |s| {
        s.with_media(media)
            .with_excluded(Arc::new(|id: &str| id == "mira"))
    });
    let (status, out) = post(&h, "meeting_r1", "meeting", "task/t1").await;
    assert!(!status.is_success(), "{status} {out}");
    assert!(calls("confirm").is_empty());
    let released = calls("release");
    assert_eq!(released.len(), 1);
    assert_eq!(
        (
            &released[0]["thread"],
            &released[0]["recipient"],
            &released[0]["ids"]
        ),
        (&json!("meeting:task/t1"), &json!("mira"), &json!([FILE]))
    );
}

#[tokio::test]
async fn a_letter_sent_by_send_never_binds_files_to_a_group_and_an_empty_task_is_no_meeting() {
    forget();
    let h = Harness::custom("send-not-group", |s| s.with_media(media));
    for (n, (source, scope)) in [("captain", "group:dept-1"), ("group", "group:dept-1")]
        .into_iter()
        .enumerate()
    {
        let (status, out) = post(&h, &format!("letter_{n}"), source, scope).await;
        assert_eq!(
            (status, out["code"].as_str()),
            (StatusCode::BAD_REQUEST, Some("invalid_thread")),
            "{source}/{scope}: {out}"
        );
    }
    assert!(
        calls("attach").is_empty(),
        "files were bound for a group through send"
    );
    let (_, page) = h
        .call(Method::GET, "/mira/page", who("captain", true), None)
        .await;
    assert!(
        page["conversation"].as_array().is_none_or(Vec::is_empty),
        "a letter was written: {page}"
    );
    let (status, out) = post(&h, "meeting_r9", "meeting", "task/").await;
    assert!(status.is_success(), "{status} {out}");
    assert_eq!(calls("attach")[0]["thread"], "direct:mira");
}

/// They were passed into the lounge before it: the note takes any number of them, and binds none.
#[tokio::test]
async fn an_agents_note_stands_with_more_files_than_a_letter_takes() {
    forget();
    let h = Harness::custom("crew-files", |s| s.with_media(media));
    let access = Access {
        user: Some(app_platform::documents::crew_principal("mira", "Mira")),
        ..who("mira", false)
    };
    let file = format!("\n[[hh-file:{FILE}:5:image/png:a.png]]");
    let note = format!("@Zed, look{}", file.repeat(5));
    let (status, sent) = h
        .call(
            Method::POST,
            "/groups/crew/messages",
            access,
            Some(json!({"text":note,"clientId":"report","via":"crew"})),
        )
        .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{sent}");
    assert_eq!(sent["message"]["who"], "agent");
    assert_eq!(sent["message"]["body"], note);
    assert_eq!(sent["pending"], json!(["zed"]));
    assert!(calls("attach").is_empty());
}

#[tokio::test]
async fn a_persons_lounge_attachment_with_no_name_is_for_every_agent() {
    forget();
    let h = Harness::custom("lounge-person", |s| s.with_media(media));
    let path = "/groups/crew/messages";
    let line = json!({"text":WITH_FILE, "clientId":"note-1"});
    let (status, body) = h
        .call(Method::POST, path, who("anna", false), Some(line))
        .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    assert_eq!(body["message"]["who"], "me");
    assert_eq!(body["pending"], json!(["mira", "zed"]));
    assert_eq!(recipients(&calls("confirm")), ["mira", "zed"]);
    assert!(calls("attach").iter().all(|c| c["thread"] == "group:crew"));
}
