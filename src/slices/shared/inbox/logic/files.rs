//! The files of a letter: each a line at its end and a record of shared/message-media.

use super::{
    crew::{Crew, no},
    log::{GROUP, Letter},
    ship::Ship,
};
use app_core::access::Principal;
use app_platform::{errors::Refusal, ports::incoming};
use axum::http::StatusCode;
use serde_json::{Value, json};

fn refused(code: &str, words: &str) -> Refusal {
    no(StatusCode::CONFLICT, code, words)
}

/// The line of a file that `agent` passes on to `to`.
pub fn hand(
    ship: &dyn Ship,
    who: &Principal,
    crew: &Crew,
    (agent, file, to): (&str, &str, &str),
) -> Result<String, Refusal> {
    let mut passed = json!({ "agent": agent, "file": file });
    if to.starts_with(GROUP) {
        passed["thread"] = to.into();
        let agents = crew.group(to).map(|g| g.members.clone());
        passed["agents"] = agents.unwrap_or_default().into();
    } else if crew.is_agent(to) {
        passed["thread"] = format!("direct:{to}").into();
    } else {
        passed["thread"] = format!("direct:{agent}").into();
        passed["person"] = to.into();
    }
    let handed = ship.media(who, "hand", passed).ok();
    handed.as_ref().and_then(incoming::line).ok_or_else(|| {
        let words = format!("there is no file {file} that you may pass on");
        refused("media_not_found", &words)
    })
}

/// Where the files of a letter lie: in the talk with the one it names first, or in the group for each agent of it.
/// A group of people only takes them for the letter itself.
fn places(crew: &Crew, letter: &Letter) -> Vec<Value> {
    let Some(group) = letter.group() else {
        let thread = format!("direct:{}", letter.to[0]);
        return vec![json!({ "thread": thread, "letter": letter.id })];
    };
    let agents = crew.group(group).into_iter().flat_map(|g| &g.members);
    let place = |agent| json!({ "thread": group, "letter": letter.id, "line": letter.id, "recipient": agent });
    let mut places: Vec<Value> = agents.map(place).collect();
    if places.is_empty() {
        places.push(json!({ "thread": group, "letter": letter.id }));
    }
    places
}

/// Writes a person's letter by `add`. Its files are taken for it first; then they are sent, or drafts again where
/// it was not written.
pub fn bind(
    ship: &dyn Ship,
    who: &Principal,
    crew: &Crew,
    letter: Letter,
    add: impl FnOnce(Letter) -> Result<Letter, Refusal>,
) -> Result<Letter, Refusal> {
    let (_, lines) = incoming::trailing(&letter.text);
    let files = lines.into_iter().filter_map(incoming::file_of);
    let files: Vec<Value> = files
        .map(|(id, size, ..)| json!({ "id": id, "size": size }))
        .collect();
    if files.is_empty() {
        return add(letter);
    }
    let mut taken = Vec::new();
    let mut failed = None;
    for place in places(crew, &letter) {
        let mut asked = place.clone();
        asked["files"] = json!(files);
        let said = ship.media(who, "attach", asked).unwrap_or_default();
        if said["outcome"] != "attached" {
            failed = Some(match said["reason"].as_str() {
                Some("too_many") => "too_many_attachments".to_owned(),
                Some("invalid_thread") | None => "attachments_not_allowed".to_owned(),
                Some(reason) => reason.to_owned(),
            });
            break;
        }
        taken.push((place, said["taken"].clone()));
    }
    let written = match failed {
        Some(code) => Err(refused(&code, "a file of this letter could not be taken")),
        None => add(letter),
    };
    let all: Value = files.iter().map(|file| file["id"].clone()).collect();
    for (mut place, new) in taken {
        let (op, ids) = if written.is_ok() {
            ("confirm", all.clone())
        } else {
            ("release", new)
        };
        place["ids"] = ids;
        if let Err(error) = ship.media(who, op, place) {
            eprintln!("inbox: {op} of a letter's files failed: {error:?}");
        }
    }
    written
}
