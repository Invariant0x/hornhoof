//! Files both ways. What a person sends is kept by shared/message-media and named at the end of their letter; a
//! file named at the end of a letter goes to Telegram after the words.

use super::engine::Engine;
use app_core::access::Principal;
use app_platform::ports::incoming::{kept, parts, quote};
use serde_json::{Value, json};

/// The most characters of what a message held beside words and files.
const MOST_DETAILS: usize = 1000;

/// What a message held beside its words and files, on one line.
fn details(telegram: &Value) -> Option<String> {
    let held: serde_json::Map<String, Value> = ["forward_origin", "location", "contact"]
        .iter()
        .filter_map(|key| Some(((*key).to_owned(), telegram.get(key)?.clone())))
        .collect();
    if held.is_empty() {
        return None;
    }
    let mut said = format!("[Telegram] {}", Value::Object(held));
    if let Some((end, _)) = said.char_indices().nth(MOST_DETAILS) {
        said.truncate(end);
        said.push('…');
    }
    Some(said)
}

impl Engine {
    /// What the message replies to, quoted as a reaction quotes it. A line of the bot goes without the name over it.
    fn replied_to(&self, telegram: &Value) -> Option<String> {
        let reply = &telegram["reply_to_message"];
        let said = reply["text"].as_str().or(reply["caption"].as_str())?;
        let author = reply["author"]["id"].as_i64();
        let by_bot = self.read(|s| author.is_some_and(|id| s.is_bot(id)));
        let under = said.split_once('\n').filter(|_| by_bot == Ok(true));
        quote(under.map_or(said, |(_, words)| words))
    }

    /// The text of the letter a message becomes, its files kept in `thread` first. `None`: they cannot be kept
    /// now; an empty text: the message held nothing.
    pub(super) fn composed(
        &self,
        message: &Value,
        thread: &str,
        person: &Principal,
    ) -> Option<String> {
        let words = message["text"].as_str().unwrap_or_default().trim();
        let mut text: Vec<String> = Vec::new();
        text.extend(Some(words.to_owned()).filter(|w| !w.is_empty()));
        text.extend(details(&message["telegram"]));
        text.extend(kept(&self.receive, person, thread, &message["files"], "Telegram")?);
        // Over a message that held something; files stay at the end.
        if let Some(on) = self.replied_to(&message["telegram"]).filter(|_| !text.is_empty()) {
            text.insert(0, on);
        }
        Some(text.join("\n"))
    }

    /// What one letter of `thread` is in Telegram: the words go with the first file, which shows them as its
    /// caption, and every message has the name over it.
    pub(super) fn parts(
        &self,
        thread: &str,
        name: &str,
        text: &str,
    ) -> Option<Vec<(String, Value)>> {
        let russian = self.tongue().starts_with("ru");
        let mut parts = parts(&self.carry, thread, text, russian, "Telegram")?;
        for (_, message) in &mut parts {
            message["telegram"] = json!({ "name": name });
        }
        Some(parts)
    }
}
