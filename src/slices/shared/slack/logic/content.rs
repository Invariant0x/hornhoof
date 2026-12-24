//! What a message of Slack holds (F90): its words, everything else but the envelope, and the files in it.
//! No kind of message is named here: what a person sent is taken, whatever its subtype.

use app_platform::ports::incoming::File;
use serde_json::{Map, Value};

/// Keys that say who, where and in reply to what, or are the words: not the content.
const ENVELOPE: [&str; 30] = [
    "type",
    "ts",
    "event_ts",
    "channel",
    "user",
    "user_profile",
    "team",
    "user_team",
    "source_team",
    "text",
    "blocks",
    "client_msg_id",
    "thread_ts",
    "parent_user_id",
    "root",
    "reply_count",
    "reply_users",
    "reply_users_count",
    "latest_reply",
    "reactions",
    "subscribed",
    "last_read",
    "edited",
    "is_locked",
    "is_starred",
    "pinned_to",
    "pinned_info",
    "permalink",
    "upload",
    "display_as_bot",
];
/// What of a file object says what it is. Its ids, addresses and previews stay out.
const FILE: [&str; 13] = [
    "name",
    "title",
    "mimetype",
    "filetype",
    "pretty_type",
    "subject",
    "subtype",
    "mode",
    "size",
    "duration_ms",
    "external_type",
    "original_w",
    "original_h",
];

pub(super) struct Content {
    pub ts: String,
    pub user: String,
    pub thread_ts: Option<String>,
    pub words: String,
    /// The rest of the message, without the ids and addresses Slack fetches files by.
    pub rest: Value,
    pub files: Vec<File>,
}

/// The text as the person typed it: Slack gives `&`, `<` and `>` as entities.
pub(super) fn typed(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// A message a person sent; `None` for a bot's, a hidden one, a line about the channel itself (Hornhoof makes
/// them when it invites people) and one with nothing in it.
pub(super) fn read(message: &Value, bot: &str) -> Option<Content> {
    let subtype = message["subtype"].as_str().unwrap_or_default();
    let user = message["user"].as_str()?;
    if message.get("bot_id").is_some()
        || user == bot
        || message["hidden"] == true
        || subtype.starts_with("channel_")
        || subtype.starts_with("group_")
    {
        return None;
    }
    let ts = message["ts"].as_str()?;
    let words = typed(message["text"].as_str().unwrap_or_default());
    let words = if words.trim().is_empty() {
        String::new()
    } else {
        words
    };
    let mut rest = message.as_object().cloned().unwrap_or_default();
    rest.retain(|key, _| !ENVELOPE.contains(&key.as_str()));
    // A reply also sent to the channel is an ordinary reply, and a message that brought a file an ordinary one.
    if subtype == "thread_broadcast" || subtype == "file_share" {
        rest.remove("subtype");
    }
    // Beside words attachments are the previews of the links in them, save for a message passed on.
    if !words.is_empty()
        && let Some(Value::Array(items)) = rest.get_mut("attachments")
    {
        items.retain(|a| a["is_share"] == true);
        if items.is_empty() {
            rest.remove("attachments");
        }
    }
    let mut rest = Value::Object(rest);
    // The files of the message and of what was passed on in it.
    let passed = rest["attachments"].as_array().map_or(0, Vec::len);
    let lists = std::iter::once("/files".to_owned())
        .chain((0..passed).map(|n| format!("/attachments/{n}/files")));
    let named: Vec<(String, Value)> = lists
        .flat_map(|list| {
            let items = rest.pointer(&list).and_then(Value::as_array);
            let items = items.into_iter().flatten().enumerate();
            items.map(move |(n, object)| (format!("{list}/{n}"), object.clone()))
        })
        .collect();
    clean(&mut rest);
    let mut files = Vec::new();
    for (at, object) in named {
        // A file kept elsewhere is named by its address: it is all there is of it.
        let link = ["external_url", "url_private"]
            .iter()
            .find_map(|key| object[*key].as_str());
        if external(&object)
            && let Some(link) = link
            && let Some(Value::Object(kept)) = rest.pointer_mut(&at)
        {
            kept.insert("link".into(), link.into());
        }
        files.push(file(at, &object));
    }
    let empty = words.is_empty() && rest.as_object().is_none_or(Map::is_empty);
    (!empty).then(|| Content {
        ts: ts.to_owned(),
        user: user.to_owned(),
        thread_ts: message["thread_ts"].as_str().map(str::to_owned),
        words,
        rest,
        files,
    })
}

/// A file Slack only points at: the token is never sent there.
fn external(file: &Value) -> bool {
    file["is_external"] == true || file["mode"] == "external"
}

fn file(at: String, object: &Value) -> File {
    let text = |key: &str| object[key].as_str().unwrap_or_default().to_owned();
    let address = ["url_private_download", "url_private"]
        .iter()
        .find_map(|key| object[*key].as_str());
    let lost = if external(object) {
        Some("an external file, not fetched")
    } else if address.is_none() {
        Some("Slack gave no link to the file")
    } else {
        None
    };
    File {
        source: address
            .filter(|_| lost.is_none())
            .unwrap_or_default()
            .into(),
        name: text("name"),
        mime: text("mimetype"),
        at,
        line: None,
        lost: lost.map(str::to_owned),
    }
}

/// Takes addresses, pictures and ids of files out, at any depth.
fn clean(value: &mut Value) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(clean),
        Value::Object(object) => {
            object.retain(|key, _| {
                !["url_", "thumb_", "permalink", "preview"]
                    .iter()
                    .any(|prefix| key.starts_with(prefix))
            });
            for (key, inner) in object.iter_mut() {
                if key == "files" {
                    for file in inner.as_array_mut().into_iter().flatten() {
                        if let Value::Object(file) = file {
                            file.retain(|key, _| FILE.contains(&key.as_str()));
                        }
                    }
                }
                clean(inner);
            }
        }
        _ => {}
    }
}
