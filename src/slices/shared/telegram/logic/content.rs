//! What a message of Telegram holds (F89): its words, everything else but the envelope, and the files in it.
//! No kind of what a person sends is named here, only the lines about the chat itself: any object with a `file_id` is a file.

use app_platform::ports::incoming::File;
use serde_json::{Map, Value};
use std::collections::BTreeSet;

/// Keys that say who, where and in reply to what, or are the words: not the content.
const ENVELOPE: [&str; 24] = [
    "message_id",
    "message_thread_id",
    "is_topic_message",
    "from",
    "sender_chat",
    "sender_boost_count",
    "sender_business_bot",
    "business_connection_id",
    "chat",
    "date",
    "edit_date",
    "text",
    "caption",
    "entities",
    "caption_entities",
    "link_preview_options",
    "reply_to_message",
    "external_reply",
    "quote",
    "author_signature",
    "has_protected_content",
    "is_from_offline",
    "effect_id",
    "media_group_id",
];
/// Beginnings of the keys of a line about the chat itself: who came or left, its name, picture, pin, topics.
const SERVICE: [&str; 13] = [
    "new_chat_",
    "left_chat_",
    "delete_chat_photo",
    "group_chat_created",
    "supergroup_chat_created",
    "channel_chat_created",
    "message_auto_delete_timer_changed",
    "migrate_",
    "pinned_message",
    "forum_topic_",
    "general_forum_topic_",
    "video_chat_",
    "chat_background_set",
];
/// Small pictures of a file that is fetched itself.
const PREVIEWS: [&str; 4] = ["thumbnail", "thumb", "cover", "qualities"];

pub(super) struct Content {
    pub words: String,
    /// The rest of the message, without the ids Telegram fetches files by.
    pub rest: Value,
    pub files: Vec<File>,
}

/// `None` for a line about the chat itself and for a message with nothing in it.
pub(super) fn read(message: &Value) -> Option<Content> {
    let mut object = message.as_object()?.clone();
    let service = |key: &String| SERVICE.iter().any(|start| key.starts_with(start));
    if object.keys().any(service) {
        return None;
    }
    let words = message["text"].as_str().or(message["caption"].as_str());
    let words = words.unwrap_or_default().to_owned();
    object.retain(|key, _| !ENVELOPE.contains(&key.as_str()));
    let mut rest = Value::Object(object);
    let mut files = Vec::new();
    collect(&mut rest, "", &mut BTreeSet::new(), &mut files);
    let empty = words.is_empty() && rest.as_object().is_none_or(Map::is_empty);
    (!empty).then_some(Content { words, rest, files })
}

/// Takes the ids out of `value` and lists the files they named, each once.
fn collect(value: &mut Value, at: &str, seen: &mut BTreeSet<String>, files: &mut Vec<File>) {
    match value {
        Value::Array(items) => {
            // One photo comes in several sizes: the largest alone is the file.
            let sizes = items
                .iter()
                .all(|i| i["file_id"].is_string() && i["width"].is_number());
            let largest = sizes
                .then(|| {
                    (0..items.len()).max_by_key(|&n| {
                        let size = |key: &str| items[n][key].as_u64().unwrap_or_default();
                        (size("file_size"), size("width") * size("height"))
                    })
                })
                .flatten();
            for (n, item) in items.iter_mut().enumerate() {
                if largest.is_none_or(|l| l == n) {
                    collect(item, &format!("{at}/{n}"), seen, files);
                } else {
                    strip(item);
                }
            }
        }
        Value::Object(object) => {
            let id = object.remove("file_id");
            let unique = object.remove("file_unique_id");
            if let Some(Value::String(source)) = id {
                let key = unique.as_ref().and_then(Value::as_str).unwrap_or(&source);
                if seen.insert(key.to_owned()) {
                    let text = |key: &str| {
                        object
                            .get(key)
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned()
                    };
                    files.push(File {
                        name: text("file_name"),
                        mime: text("mime_type"),
                        source,
                        at: at.to_owned(),
                        ..Default::default()
                    });
                }
            }
            for (key, inner) in object.iter_mut() {
                if PREVIEWS.contains(&key.as_str()) {
                    strip(inner);
                } else {
                    collect(inner, &format!("{at}/{key}"), seen, files);
                }
            }
        }
        _ => {}
    }
}

fn strip(value: &mut Value) {
    collect(value, "", &mut BTreeSet::new(), &mut Vec::new());
}
