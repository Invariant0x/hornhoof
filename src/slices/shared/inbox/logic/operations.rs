//! What the chat offers to the other slices, and its tools for the agents. See `contract/operations.json`.

use super::api::{
    CHAT, PAGE, bad,
    chat::{Ask, Chat, Draft},
};
use app_core::access::Principal;
use app_platform::{
    errors::Refusal,
    operations::{OperationError, text},
    ports::incoming::named,
};
use axum::{Json, http::StatusCode};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};

/// About the most bytes of letters an agent reads at a time.
const TOOL_PAGE: usize = 10_000;

pub(super) fn handle(who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    answer(&CHAT, who, op, input)
}

fn answer(chat: &Chat, who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
    let answer = match op {
        "send" => chat
            .send(who, draft(input)?)
            .map(|letter| json!({ "letter": letter })),
        "letters" => chat
            .letters(who, &read(input)?, PAGE)
            .map(|(letters, more)| json!({ "letters": letters, "more": more })),
        "groups" => chat.groups(who),
        "reach" => chat.reach(who, input["agent"].as_str()),
        "askers" => chat.askers(text(&input["agent"], "agent")?),
        "at_turn" => chat.at_turn(
            text(&input["agent"], "agent")?,
            // Empty is the ship's own core.
            input["computer"]
                .as_str()
                .ok_or(OperationError::Invalid("computer"))?,
        ),
        "unread" => chat.unread(
            text(&input["from"], "from")?,
            text(&input["to"], "to")?,
            input["id"].as_str(),
        ),
        "waiting" => chat.waiting(),
        "mail.write" => return told(write_mail(chat, who, read(input)?)),
        "read_letters" => return told(read_letters(chat, who, &read(input)?)),
        "set_group" => return told(chat.set_group(who, read(input)?)),
        _ => return Err(OperationError::UnknownOperation),
    };
    answer.map_err(|(status, _)| match status {
        StatusCode::FORBIDDEN => OperationError::Forbidden,
        status if status.is_client_error() => OperationError::Invalid("letter"),
        _ => OperationError::Internal,
    })
}

fn read<T: DeserializeOwned>(input: Value) -> Result<T, OperationError> {
    serde_json::from_value(input).map_err(|_| OperationError::Invalid("input"))
}

/// One address may stand by itself.
fn draft(mut input: Value) -> Result<Draft, OperationError> {
    if input["to"].is_string() {
        input["to"] = json!([input["to"]]);
    }
    read(input)
}

/// What a tool says to the agent.
fn told(came: Result<String, Refusal>) -> Result<Value, OperationError> {
    Ok(match came {
        Ok(words) => json!({ "done": words }),
        Err((_, Json(said))) => json!({ "refused": said["error"] }),
    })
}

/// The arguments of `mail.write`; the core has put the bytes of each file in.
#[derive(Deserialize)]
struct Mail {
    outgoing_id: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    files: Vec<MailFile>,
    reply_ref: Option<String>,
    address_ref: Option<String>,
    #[serde(default)]
    reply_to: Vec<String>,
    reaction: Option<Sign>,
}

#[derive(Deserialize)]
struct Sign {
    emoji: String,
}

#[derive(Deserialize)]
struct MailFile {
    name: String,
    data_b64: String,
}

fn write_mail(chat: &Chat, who: &Principal, mail: Mail) -> Result<String, Refusal> {
    let ((Some(to), None) | (None, Some(to))) = (mail.reply_ref, mail.address_ref) else {
        return Err(bad("say either reply_ref or address_ref"));
    };
    let reaction = mail.reaction.is_some();
    if reaction && (mail.reply_to.len() != 1 || !mail.text.is_empty() || !mail.files.is_empty()) {
        return Err(bad(
            "a reaction stands alone, on one letter named in reply_to",
        ));
    }
    let mut files = Vec::new();
    for file in mail.files {
        let agent = chat.with(|_, crew| crew.writer(who))?.id;
        let asked = json!({ "agent": agent, "name": file.name, "data": file.data_b64 });
        let kept = chat.ship.media(who, "keep", asked).unwrap_or_default();
        let Some(id) = kept["id"].as_str() else {
            let words = kept["reason"]
                .as_str()
                .unwrap_or("A file could not be kept.");
            return Err(bad(words));
        };
        files.push(id.to_owned());
    }
    let draft = Draft {
        id: Some(mail.outgoing_id),
        to: vec![to],
        text: mail.reaction.map_or(mail.text, |sign| sign.emoji),
        files,
        via: None,
        // Of several letters answered at once, the answer is tied to the last one named.
        on: mail.reply_to.last().cloned(),
        reaction,
        below: None,
        first: false,
    };
    chat.send(who, draft).map(|_| "Sent.".to_owned())
}

fn read_letters(chat: &Chat, who: &Principal, ask: &Ask) -> Result<String, Refusal> {
    let (letters, more) = chat.letters(who, ask, TOOL_PAGE)?;
    let letters = letters
        .iter()
        .map(|l| json!({ "at": l.at, "from": l.from.name, "text": named(&l.text) }));
    Ok(json!({ "letters": letters.collect::<Vec<_>>(), "more": more }).to_string())
}

#[cfg(test)]
#[path = "../tests/operations_tests.rs"]
mod tests;
