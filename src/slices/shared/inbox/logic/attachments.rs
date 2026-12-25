//! MEDIA (F08) in a letter: the files the owner attached are named by lines at the end of the
//! text, `[[hh-file:<id>:<size>:<type>:<name>]]` (at most four). Before the letter is written
//! they are checked and bound to it by shared/message-media (`attach`): each file must be a
//! draft of this same conversation with exactly this size. The lines are then written again from
//! the server's own records, so a name or a type in the request is never trusted.
use app_core::access::Principal;
use app_platform::operations::OperationError;
use app_platform::ports::incoming::{LINE, MAX_FILES, file_of, line};
use axum::http::StatusCode;
use serde_json::{Value, json};
use std::collections::HashMap;

use super::{Failure, fail_code};

const MEDIA: &str = "shared/message-media";

/// How an operation of message-media is called: [`media_op`] in the server, a stand-in in tests.
pub(super) type Call = fn(&Principal, &str, Value) -> Result<Value, OperationError>;

/// An operation of shared/message-media, called for real.
pub(super) fn media_op(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    app_platform::operations::call(MEDIA, who, op, input, super::super::resources())
}

/// Files bound to a letter by this request: confirmed once the letter is written, let go if it
/// is not. If neither happens (the request was dropped, the server stopped), message-media lets
/// them go itself ten minutes later.
pub(super) struct Bound {
    thread: String,
    /// The agent the letter goes to, named in a group or meeting thread (a direct thread is the agent's own).
    recipient: Option<String>,
    letter: String,
    /// Every file of the letter.
    ids: Vec<String>,
    /// The files this request bound (not those a repeat of the letter had bound already).
    taken: Vec<String>,
}

/// One `[[hh-file:…]]` line: the id and the size it names. The type and the name are not used.
fn parse(line: &str) -> Option<(String, u64)> {
    let inner = line.strip_prefix(LINE)?.strip_suffix("]]")?;
    let mut parts = inner.splitn(4, ':');
    let id = parts.next()?;
    let size = parts.next()?;
    let (_mime, _name) = (parts.next()?, parts.next()?);
    let hex = id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    let digits = !size.is_empty() && size.len() <= 20 && size.bytes().all(|b| b.is_ascii_digit());
    if !(hex && digits) {
        return None;
    }
    Some((id.to_owned(), size.parse().ok()?))
}

/// The file lines at the end of a letter: the id and the size each one names.
type FileLines = Vec<(String, u64)>;

/// The text without its trailing file lines, and those lines. `Err`: a line that starts like one
/// but is not, or more than four.
fn trailing(text: &str) -> Result<(&str, FileLines), Failure> {
    let mut files = Vec::new();
    let mut rest = text.trim_end();
    loop {
        let (before, last) = rest.rsplit_once('\n').unwrap_or(("", rest));
        let line = last.trim();
        if !line.starts_with(LINE) {
            break;
        }
        let Some(file) = parse(line) else {
            return Err(refusal(StatusCode::BAD_REQUEST, "invalid_attachment", None));
        };
        files.push(file);
        if files.len() > MAX_FILES {
            return Err(refusal(
                StatusCode::BAD_REQUEST,
                "too_many_attachments",
                None,
            ));
        }
        rest = before.trim_end();
        if before.is_empty() {
            break;
        }
    }
    files.reverse();
    Ok((rest, files))
}

/// Only text can address an agent. A file name containing an @ is not a mention.
pub(super) fn caption(text: &str) -> Result<&str, Failure> {
    trailing(text).map(|(body, _)| body)
}

fn refusal(status: StatusCode, code: &str, id: Option<&str>) -> Failure {
    let message = match code {
        "media_not_found" => "The attachment is not in this conversation",
        "size_mismatch" => "The attachment size does not match",
        "already_attached" => "The attachment is already sent with another letter",
        "too_many_attachments" | "too_many" => "A letter can have no more than 4 files",
        "attachments_not_allowed" => "Files cannot be attached in this conversation",
        "attachments_unsupported" => "Attachments are unavailable in this build",
        "attachments_failed" => "Could not attach the files",
        _ => "The attachment is named wrongly",
    };
    let extra = id.map_or(Value::Null, |id| json!({ "attachment": id }));
    fail_code(status, code, message, extra)
}

/// The files an agent names for a colleague or the crew: each is passed on into `thread` by message-media, and the
/// text gets their lines. `Err` with the name that is not among the agent's files.
pub(super) fn passed(
    call: Call,
    who: &Principal,
    agent: &str,
    files: &[String],
    thread: &str,
    mut text: String,
) -> Result<String, String> {
    for file in files {
        let input = json!({ "agent": agent, "file": file, "thread": thread });
        let out = call(who, "hand", input).ok();
        text.push('\n');
        text.push_str(&out.as_ref().and_then(line).ok_or_else(|| file.clone())?);
    }
    Ok(text)
}

/// `text` with each file line it already has passed on into `thread`: whoever carries the conversation finds the
/// file there. A line whose file is not the agent's stays as written.
pub(super) fn placed(call: Call, who: &Principal, agent: &str, thread: &str, text: &str) -> String {
    let lines = text.lines().map(|line| {
        let Some((id, ..)) = file_of(line.trim()) else {
            return line.to_owned();
        };
        let id = [id.to_owned()];
        match passed(call, who, agent, &id, thread, String::new()) {
            Ok(passed) => passed.trim_start().to_owned(),
            Err(_) => line.to_owned(),
        }
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// The conversation the files belong to: a department's group, or the owner's direct
/// conversation with the agent who receives the letter.
fn thread_of(recipient: &str, scope: &str) -> String {
    if scope.starts_with("group:") {
        scope.to_owned()
    } else {
        format!("direct:{recipient}")
    }
}

/// Where the files of one letter live: the conversation, the agent the letter goes to and, in a group, the line.
pub(super) struct Place {
    thread: String,
    recipient: String,
    line: Option<String>,
}

impl Place {
    fn of(recipient: &str, scope: &str) -> Self {
        Self {
            thread: thread_of(recipient, scope),
            recipient: recipient.to_owned(),
            line: None,
        }
    }

    /// A letter of `send`. A meeting's letter (source `meeting`, scope `project` or `task/<id>` with an id) goes
    /// to that meeting's conversation; any other meeting letter goes to the direct one. A group is never reached
    /// through `send`: a letter that names a group scope has no conversation for files (the empty thread), and
    /// only the group's own `post_message` binds files there.
    pub(super) fn sent(recipient: &str, source: &str, scope: &str) -> Self {
        let meeting = source.trim().eq_ignore_ascii_case("meeting");
        let task = scope.strip_prefix("task/").is_some_and(|id| !id.is_empty());
        let thread = match (meeting, scope) {
            (true, "project") => "meeting:project".to_owned(),
            (true, _) if task => format!("meeting:{scope}"),
            (false, _) if scope.starts_with("group:") => String::new(),
            _ => format!("direct:{recipient}"),
        };
        Self {
            thread,
            recipient: recipient.to_owned(),
            line: None,
        }
    }

    fn group(recipient: &str, scope: &str, line: &str) -> Self {
        Self {
            line: Some(line.to_owned()),
            ..Self::of(recipient, scope)
        }
    }

    /// The agent, and in a group the line, beside thread and letter. A direct input stays as it always was.
    fn name_in(&self, input: &mut Value) {
        if self.thread.starts_with("direct:") {
            return;
        }
        input["recipient"] = json!(self.recipient);
        if let Some(line) = &self.line {
            input["line"] = json!(line);
        }
    }
}

/// Whether a file of a written letter is still being recognized; `me` is the agent who asks, `recipient`.
pub(super) fn unheard(
    call: Call,
    me: &Principal,
    recipient: &str,
    source: &str,
    scope: &str,
    text: &str,
) -> bool {
    let Ok((_, files)) = trailing(text) else {
        return false;
    };
    if files.is_empty() {
        return false;
    }
    // A group's letter is not written by `send`: its files lie in the group.
    let place = if scope.starts_with("group:") {
        Place::of(recipient, scope)
    } else {
        Place::sent(recipient, source, scope)
    };
    let ids: Vec<&str> = files.iter().map(|(id, _)| id.as_str()).collect();
    let input = json!({ "thread": place.thread, "ids": ids });
    call(me, "hearing", input).is_ok_and(|out| out["hearing"] == true)
}

/// Checks and binds the files a letter names. Returns the text to write (its file lines written
/// again from the server's records) and what was bound, or the text untouched if it names none.
#[cfg(test)]
pub(super) fn bind(
    call: Call,
    owner: &Principal,
    recipient: &str,
    scope: &str,
    letter: &str,
    text: String,
) -> Result<(String, Option<Bound>), Failure> {
    bind_at(call, owner, &Place::of(recipient, scope), letter, text)
}

/// [`bind`] for a letter whose place is already worked out.
pub(super) fn bind_at(
    call: Call,
    owner: &Principal,
    place: &Place,
    letter: &str,
    text: String,
) -> Result<(String, Option<Bound>), Failure> {
    let (body, files) = trailing(&text)?;
    if files.is_empty() {
        return Ok((text, None));
    }
    if place.thread.is_empty() {
        return Err(refusal(StatusCode::BAD_REQUEST, "invalid_thread", None));
    }
    let thread = place.thread.clone();
    let asked: Vec<Value> = files
        .iter()
        .map(|(id, size)| json!({ "id": id, "size": size }))
        .collect();
    let mut input = json!({ "thread": thread, "letter": letter, "files": asked });
    place.name_in(&mut input);
    let out = call(owner, "attach", input).map_err(call_failed)?;
    if out["outcome"] != "attached" {
        let reason = out["reason"].as_str().unwrap_or("invalid_attachment");
        let status = if reason == "already_attached" {
            StatusCode::CONFLICT
        } else {
            StatusCode::BAD_REQUEST
        };
        return Err(refusal(status, reason, out["id"].as_str()));
    }
    let lines = lines_of(&out, files.len())?;
    let taken = out["taken"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect();
    let text = if body.is_empty() {
        lines.join("\n")
    } else {
        format!("{body}\n\n{}", lines.join("\n"))
    };
    Ok((
        text,
        Some(Bound {
            recipient: (!place.thread.starts_with("direct:")).then(|| place.recipient.clone()),
            thread,
            letter: letter.to_owned(),
            ids: files.iter().map(|(id, _)| id.clone()).collect(),
            taken,
        }),
    ))
}

fn call_failed(e: OperationError) -> Failure {
    match e {
        OperationError::Forbidden => {
            refusal(StatusCode::FORBIDDEN, "attachments_not_allowed", None)
        }
        OperationError::UnknownOwner | OperationError::UnknownOperation => {
            refusal(StatusCode::BAD_REQUEST, "attachments_unsupported", None)
        }
        OperationError::Invalid(_) => refusal(StatusCode::BAD_REQUEST, "invalid_attachment", None),
        OperationError::Internal => refusal(
            StatusCode::INTERNAL_SERVER_ERROR,
            "attachments_failed",
            None,
        ),
    }
}

/// The file lines written again from the records message-media answered with, one per file asked.
fn lines_of(out: &Value, asked: usize) -> Result<Vec<String>, Failure> {
    let broken = || {
        refusal(
            StatusCode::INTERNAL_SERVER_ERROR,
            "attachments_failed",
            None,
        )
    };
    let mut lines = Vec::with_capacity(asked);
    for f in out["files"].as_array().into_iter().flatten() {
        lines.push(line(f).ok_or_else(broken)?);
    }
    if lines.len() == asked {
        Ok(lines)
    } else {
        Err(broken())
    }
}

/// After `deliver`: a written letter confirms its files; one that was not lets go of the files
/// this request bound, which become drafts again.
pub(super) fn settle(call: Call, owner: &Principal, bound: Bound, written: bool) {
    let (op, ids) = if written {
        ("confirm", bound.ids)
    } else {
        ("release", bound.taken)
    };
    if ids.is_empty() {
        return;
    }
    let mut input = json!({ "thread": bound.thread, "letter": bound.letter, "ids": ids });
    if let Some(recipient) = &bound.recipient {
        input["recipient"] = json!(recipient);
    }
    if call(owner, op, input).is_err() {
        // message-media lets pending files go by itself after ten minutes.
        eprintln!("[inbox] attachments: {op} failed");
    }
}

/// The files of one group message, bound to the letter of each agent it goes to: all or nothing. The text to
/// write (its file lines written again from the records) and, by agent, what was bound. If one agent's files are
/// refused, what the others took is let go and the refusal is returned.
pub(super) fn bind_group(
    call: Call,
    owner: &Principal,
    agents: &[String],
    scope: &str,
    line: &str,
    text: &str,
    letter_of: impl Fn(&str) -> String,
) -> Result<(String, HashMap<String, Bound>), Failure> {
    let mut written = text.to_owned();
    let mut bound = HashMap::new();
    for agent in agents {
        let place = Place::group(agent, scope, line);
        match bind_at(call, owner, &place, &letter_of(agent), text.to_owned()) {
            Ok((out, taken)) => {
                written = out;
                bound.extend(taken.map(|b| (agent.clone(), b)));
            }
            Err(refused) => {
                release_all(call, owner, bound);
                return Err(refused);
            }
        }
    }
    Ok((written, bound))
}

/// Lets go of the files these letters took: none of them was written.
pub(super) fn release_all(call: Call, owner: &Principal, bound: HashMap<String, Bound>) {
    for (_, one) in bound {
        settle(call, owner, one, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const A: &str = "0123456789abcdef0123456789abcdef";
    const B: &str = "fedcba9876543210fedcba9876543210";
    thread_local! {
        /// The calls this test's thread made to message-media.
        static CALLS: RefCell<Vec<(String, Value)>> = const { RefCell::new(Vec::new()) };
    }

    fn calls() -> Vec<(String, Value)> {
        CALLS.with(|c| c.borrow().clone())
    }

    fn owner() -> Principal {
        Principal {
            id: "captain".into(),
            name: "Captain".into(),
            email: String::new(),
            owner: true,
        }
    }

    /// message-media as it answers: A is a 5-byte photo of `direct:mira`, B of nobody.
    fn media(_: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
        CALLS.with(|c| c.borrow_mut().push((op.to_owned(), input.clone())));
        if op != "attach" {
            return Ok(json!({ "outcome": op }));
        }
        let files = input["files"].as_array().unwrap();
        for f in files {
            if f["id"] != A || input["thread"] != "direct:mira" {
                return Ok(
                    json!({ "outcome": "refused", "reason": "media_not_found", "id": f["id"] }),
                );
            }
            if f["size"] != 5 {
                return Ok(json!({ "outcome": "refused", "reason": "size_mismatch", "id": A }));
            }
        }
        Ok(json!({
            "outcome": "attached",
            "files": [{ "id": A, "size": 5, "type": "image/png", "name": "фото.png" }],
            "taken": [A],
        }))
    }

    fn code(r: Result<(String, Option<Bound>), Failure>) -> (StatusCode, String) {
        let (status, body) = r.err().expect("refused");
        (
            status,
            body.0["code"].as_str().unwrap_or_default().to_owned(),
        )
    }

    #[test]
    fn a_letter_without_files_is_left_alone_and_nothing_is_called() {
        for text in ["привет", "see [[hh-file:x]] inline\nand more", ""] {
            let (out, bound) =
                bind(media, &owner(), "mira", "direct:captain", "l1", text.into()).unwrap();
            assert_eq!(out, text);
            assert!(bound.is_none());
        }
        assert!(calls().is_empty());
    }

    #[test]
    fn the_lines_are_written_again_from_the_record_never_from_the_request() {
        let text = format!("смотри\n\n[[hh-file:{A}:5:text/html:evil.html]]\n");
        let (out, bound) = bind(media, &owner(), "mira", "direct:captain", "l1", text).unwrap();
        assert_eq!(
            out,
            format!("смотри\n\n[[hh-file:{A}:5:image/png:фото.png]]")
        );
        let bound = bound.unwrap();
        assert_eq!(bound.thread, "direct:mira");
        assert_eq!(bound.taken, vec![A.to_owned()]);
    }

    #[test]
    fn a_name_that_would_break_its_line_is_written_encoded() {
        fn odd(_: &Principal, _: &str, _: Value) -> Result<Value, OperationError> {
            Ok(json!({
                "outcome": "attached",
                "files": [{ "id": A, "size": 5, "type": "image/png", "name": "50% [1].png" }],
                "taken": [A],
            }))
        }
        let text = format!("[[hh-file:{A}:5:image/png:a.png]]");
        let (out, _) = bind(odd, &owner(), "mira", "direct:captain", "l1", text).unwrap();
        assert_eq!(out, format!("[[hh-file:{A}:5:image/png:50%25 [1%5D.png]]"));
    }

    #[test]
    fn a_file_passed_to_a_colleague_is_written_the_same_way() {
        fn handed(_: &Principal, _: &str, _: Value) -> Result<Value, OperationError> {
            Ok(json!({ "id": A, "size": 5, "type": "image/png", "name": "50% [1].png" }))
        }
        let files = ["a.png".to_owned()];
        let text = passed(
            handed,
            &owner(),
            "mira",
            &files,
            "direct:lev",
            "look".into(),
        );
        assert_eq!(
            text,
            Ok(format!("look\n[[hh-file:{A}:5:image/png:50%25 [1%5D.png]]"))
        );
    }

    #[test]
    fn another_conversation_another_size_a_broken_line_or_five_files_are_refused() {
        let line = |id: &str, size: u64| format!("[[hh-file:{id}:{size}:image/png:a.png]]");
        let ask = |to: &str, text: String| bind(media, &owner(), to, "direct:captain", "l1", text);
        assert_eq!(
            code(ask("lev", line(A, 5))),
            (StatusCode::BAD_REQUEST, "media_not_found".into())
        );
        assert_eq!(
            code(ask("mira", line(B, 5))),
            (StatusCode::BAD_REQUEST, "media_not_found".into())
        );
        assert_eq!(
            code(ask("mira", line(A, 6))),
            (StatusCode::BAD_REQUEST, "size_mismatch".into())
        );
        for broken in [
            format!("[[hh-file:{A}:5]]"),
            format!("[[hh-file:{}:5:image/png:a]]", A.to_uppercase()),
            format!("[[hh-file:../../{A}:5:image/png:a]]"),
            format!("[[hh-file:{A}:-5:image/png:a]]"),
            format!("[[hh-file:{A}:5:image/png:a"),
        ] {
            assert_eq!(
                code(ask("mira", broken.clone())).1,
                "invalid_attachment",
                "{broken}"
            );
        }
        let five = (0..5).map(|_| line(A, 5)).collect::<Vec<_>>().join("\n");
        assert_eq!(code(ask("mira", five)).1, "too_many_attachments");
    }

    #[test]
    fn a_written_letter_is_asked_about_where_its_files_lie() {
        fn asked(_: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
            CALLS.with(|c| c.borrow_mut().push((op.to_owned(), input)));
            Ok(json!({ "hearing": true }))
        }
        let text = format!("[[hh-file:{A}:5:audio/ogg:a.ogg]]");
        for (source, scope, thread) in [
            ("captain", "direct:captain", "direct:mira"),
            ("group", "group:ops", "group:ops"),
            ("meeting", "project", "meeting:project"),
            ("meeting", "task/t1", "meeting:task/t1"),
        ] {
            assert!(unheard(asked, &owner(), "mira", source, scope, &text));
            let last = calls().pop().unwrap();
            assert_eq!(last.1, json!({ "thread": thread, "ids": [A] }));
        }
        let none = unheard(asked, &owner(), "mira", "captain", "direct:captain", "hi");
        assert!(!none && calls().len() == 4);
    }

    #[test]
    fn a_group_letter_names_the_group_and_refusals_of_the_owner_slice_map_to_codes() {
        let text = format!("[[hh-file:{A}:5:image/png:a.png]]");
        let _ = bind(media, &owner(), "mira", "group:ops", "l1", text.clone());
        assert!(
            calls()
                .iter()
                .any(|(op, v)| op == "attach" && v["thread"] == "group:ops")
        );
        fn forbidden(_: &Principal, _: &str, _: Value) -> Result<Value, OperationError> {
            Err(OperationError::Forbidden)
        }
        fn missing(_: &Principal, _: &str, _: Value) -> Result<Value, OperationError> {
            Err(OperationError::UnknownOwner)
        }
        let r = bind(
            forbidden,
            &owner(),
            "mira",
            "direct:captain",
            "l1",
            text.clone(),
        );
        assert_eq!(
            code(r),
            (StatusCode::FORBIDDEN, "attachments_not_allowed".into())
        );
        let r = bind(missing, &owner(), "mira", "direct:captain", "l1", text);
        assert_eq!(code(r).1, "attachments_unsupported");
    }

    #[test]
    fn a_written_letter_confirms_all_its_files_and_a_refused_one_lets_go_of_what_it_took() {
        let text = format!("[[hh-file:{A}:5:image/png:a.png]]");
        let bound = || {
            bind(
                media,
                &owner(),
                "mira",
                "direct:captain",
                "l1",
                text.clone(),
            )
            .unwrap()
            .1
            .unwrap()
        };
        CALLS.with(|c| c.borrow_mut().clear());
        settle(media, &owner(), bound(), true);
        settle(media, &owner(), bound(), false);
        let calls = calls();
        let ops: Vec<_> = calls
            .iter()
            .map(|(op, v)| (op.as_str(), v["ids"].clone()))
            .collect();
        assert_eq!(
            ops,
            vec![
                ("attach", Value::Null),
                ("confirm", json!([A])),
                ("attach", Value::Null),
                ("release", json!([A])),
            ]
        );
        assert!(
            calls
                .iter()
                .all(|(op, v)| op == "attach" || v["letter"] == "l1")
        );
    }
}
