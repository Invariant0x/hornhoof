//! What comes from the bot's connection: a message becomes a letter of the chat, a press and a change of the bot's
//! place in a group change what the ship knows.

use super::engine::{Engine, GENERAL, INBOX, in_chat};
use super::model::{Heard, Link};
use super::words::Said;
use app_core::{access::Principal, relay::LOUNGE};
use app_platform::ports::{
    channel::inbound, company::principal, incoming::changed_line, linking::notice_text,
};
use axum::http::Method;
use serde_json::{Value, json};

/// One event of the bot's connection as the core gives it.
struct Came<'a> {
    connection: String,
    id: &'a str,
    message: &'a Value,
    telegram: &'a Value,
    thread: Option<i64>,
    /// The number of the message in its chat.
    number: Option<i64>,
    from: i64,
}

impl Came<'_> {
    /// The id of the letter this event becomes: the same event again is the same letter.
    fn letter(&self) -> String {
        format!("{}-{}", self.connection, self.id)
    }
}

/// The person who wrote, and whether they are the captain.
struct Writer {
    member: String,
    link: Link,
    owner: bool,
}

impl Engine {
    /// One event of the bot's connection: `Some(true)` it is done with, `Some(false)` it is refused for good,
    /// `None` not now. The core keeps it until one of the first two is said.
    pub(super) async fn take(&self, event: &Value) -> Option<bool> {
        let connection = match inbound(self.connection(), event, (self.paused)()) {
            Ok(connection) => connection,
            Err(told) => return told,
        };
        let message = &event["message"];
        let telegram = &message["telegram"];
        // A count of reactions names nobody.
        let Some(from) = message["author"].as_str() else {
            return Some(true);
        };
        let came = Came {
            connection,
            id: event["event_id"].as_str()?,
            message,
            telegram,
            thread: event["address"]["message_thread_id"].as_i64(),
            number: event["address"]["message_id"].as_i64(),
            from: from.parse().ok()?,
        };
        match telegram["kind"].as_str() {
            Some("my_chat_member") => self.moved(&came),
            Some("callback_query") => self.pressed(&came).await,
            Some("reaction") => {
                let id = event["address"]["message_id"].as_i64();
                self.reaction(&came, id?).await
            }
            _ => self.written(&came).await,
        }
    }

    /// The bot came into a group or left it.
    fn moved(&self, came: &Came<'_>) -> Option<bool> {
        let chat = &came.telegram["chat"];
        if chat["type"] == "private" {
            return Some(true);
        }
        let present = in_chat(&came.telegram["new_chat_member"]);
        // Who added the bot, not who promoted it afterwards.
        let added = present && !in_chat(&came.telegram["old_chat_member"]);
        let title = chat["title"].as_str().unwrap_or_default().to_owned();
        let id = chat["id"].as_i64()?;
        self.change(|s| s.seen_group(id, title, present, added.then_some(came.from)))
            .ok()?;
        self.stir();
        Some(true)
    }

    /// The captain's press under the bot's question makes the group theirs; anybody else's does nothing.
    async fn pressed(&self, came: &Came<'_>) -> Option<bool> {
        let data = came.telegram["data"].as_str().unwrap_or_default();
        let chat = data.strip_prefix("take:");
        self.meet(came)?;
        let found = self.writer(came.from)?;
        let (Some(chat), Some(writer)) = (chat, found) else {
            return Some(true);
        };
        if !writer.owner || came.telegram["chat"]["type"] != "private" {
            return Some(true);
        }
        let taken = self.change(|s| {
            let group = s.groups.get_mut(chat);
            group.map(|g| g.added_by = Some(came.from)).is_some()
        });
        if !taken.ok()? {
            return Some(true);
        }
        self.stir();
        let lang = self.tongue_of(true, &writer.link.lang);
        let said = Said {
            key: format!("{}-{}", came.connection, came.id),
            chat: came.from,
            text: notice_text("group_taken", &lang, "Telegram"),
            connection: &came.connection,
            button: None,
        };
        self.say(said).await?;
        Some(true)
    }

    /// A reaction put on a line of the bot, as a letter to whom the line came from.
    async fn reaction(&self, came: &Came<'_>, id: i64) -> Option<bool> {
        let Some(writer) = self.writer(came.from)? else {
            return Some(false);
        };
        let chat = came.telegram["chat"]["id"].as_i64()?;
        let found = self.reacted(&came.connection, chat, id, came.telegram);
        let Some((line, text)) = found.await? else {
            return Some(true);
        };
        let asked_by = principal(&writer.member, &writer.link.name, writer.owner);
        match self.post(came, &asked_by, &line.to, &text, true).await? {
            429 | 500.. => None,
            200..=299 | 409 => Some(true),
            _ => Some(false),
        }
    }

    /// The person behind an account who is in the project now. `Some(None)`: a stranger or one who left;
    /// `None`: no answer yet.
    fn writer(&self, from: i64) -> Option<Option<Writer>> {
        let found = self.read(|s| {
            s.member_by_telegram(from)
                .map(|(member, link)| (member.clone(), link.clone()))
        });
        let Some((member, link)) = found.ok()? else {
            return Some(None);
        };
        let person = self.person(&member)?;
        Some(person.active.then_some(Writer {
            member,
            link,
            owner: person.owner,
        }))
    }

    /// Binds a nick written in a card at its first word and keeps the language the account names.
    fn meet(&self, came: &Came<'_>) -> Option<()> {
        let author = &came.telegram["author"];
        let username = author["username"].as_str().unwrap_or_default();
        let lang = author["language_code"].as_str().unwrap_or_default();
        let now = self.now();
        let known = self.read(|s| {
            s.member_by_telegram(came.from)
                .map(|(_, link)| link.lang == lang)
        });
        let known = known.ok()?;
        if known == Some(true) {
            return Some(());
        }
        self.change(|s| {
            if known.is_none() {
                s.bind(username, came.from, now);
            }
            let found = s.links.values_mut().find(|l| l.telegram_id == came.from);
            if let Some(link) = found.filter(|_| !lang.is_empty()) {
                link.lang = lang.to_owned();
            }
        })
        .ok()
    }

    /// The conversation a message of a group stands in: that of its topic, the lounge for General.
    fn conversation(&self, came: &Came<'_>) -> Option<Option<String>> {
        let chat = came.telegram["chat"]["id"].as_i64()?.to_string();
        let thread = came.thread.unwrap_or(GENERAL);
        self.read(|s| {
            let topics = &s.groups.get(&chat)?.topics;
            let own = topics.iter().find(|(_, t)| t.thread_id == Some(thread));
            // A lounge with a topic of its own, made before, still takes what is said in General.
            let lounge = || {
                (thread == GENERAL)
                    .then(|| topics.get_key_value(LOUNGE))
                    .flatten()
            };
            own.or_else(lounge).map(|(c, _)| c.clone())
        })
        .ok()
    }

    async fn written(&self, came: &Came<'_>) -> Option<bool> {
        // An anonymous admin or a channel writes under the id of a chat: nobody, and nobody to answer.
        if came.from < 0 {
            return Some(true);
        }
        let private = came.telegram["chat"]["type"] == "private";
        // What is said outside a topic of ours is read by nobody.
        let group = match private {
            true => None,
            false => match self.conversation(came)? {
                Some(conversation) => Some(conversation),
                None => return Some(true),
            },
        };
        self.meet(came)?;
        let lang = came.telegram["author"]["language_code"].as_str();
        let Some(writer) = self.writer(came.from)? else {
            let stranger = self.read(|s| s.member_by_telegram(came.from).is_none());
            let key = if stranger.ok()? {
                "not_linked"
            } else {
                "not_allowed"
            };
            let lang = self.tongue_of(false, lang.unwrap_or_default());
            self.hint(&came.connection, came.from, &lang, key).await?;
            return Some(false);
        };
        let text = came.message["text"].as_str().unwrap_or_default().trim();
        // «Start» shows the bot who the person is and is no letter.
        if text == "/start" || text.starts_with("/start ") || text.starts_with("/start@") {
            if private {
                let link = &writer.link;
                self.greet(&came.connection, link, writer.owner, came.id)
                    .await?;
            }
            return Some(true);
        }
        let lang = self.tongue_of(writer.owner, &writer.link.lang);
        let to = match group {
            Some(conversation) => Ok(conversation),
            None => self.addressee(came, &writer).await,
        };
        let to = match to {
            Ok(to) => to,
            Err(None) => return None,
            Err(Some(code)) => {
                self.hint(&came.connection, came.from, &lang, code).await?;
                return Some(false);
            }
        };
        let thread = match to.starts_with("group:") {
            true => to.clone(),
            false => format!("direct:{to}"),
        };
        let asked_by = principal(&writer.member, &writer.link.name, writer.owner);
        // A changed line brings its new words; its files are in the chat since the first time.
        let edited = came.telegram["edited"] == true;
        let text = match edited {
            // A place shared live changes all the time and says nothing.
            true if text.is_empty() || came.telegram["kind"] == "location" => return Some(true),
            true => changed_line(text),
            false => self.composed(came.message, &thread, &asked_by)?,
        };
        if text.is_empty() {
            self.hint(&came.connection, came.from, &lang, "not_delivered")
                .await?;
            return Some(true);
        }
        match self.post(came, &asked_by, &to, &text, false).await? {
            // 409: the chat has a letter under this id already.
            200..=299 | 409 => {
                let chat = came.telegram["chat"]["id"].as_i64();
                if let Some((chat, id)) = chat.zip(came.number) {
                    let heard = Heard {
                        letter: came.letter(),
                        id,
                        thread: came.thread.filter(|thread| *thread != GENERAL),
                    };
                    self.keep_heard(chat, heard);
                }
                Some(true)
            }
            429 | 500.. => None,
            status => {
                let key = match status {
                    403 | 404 => "not_allowed",
                    _ => "not_delivered",
                };
                self.hint(&came.connection, came.from, &lang, key).await?;
                Some(false)
            }
        }
    }

    /// The agent whose line this message replies to.
    async fn replied(&self, came: &Came<'_>) -> Option<Option<String>> {
        let Some(id) = came.telegram["reply_to_message"]["message_id"].as_i64() else {
            return Some(None);
        };
        let line = self.standing(&came.connection, came.from, id).await?;
        // A line of a group came from no one agent.
        Some(line.map(|l| l.to).filter(|to| !to.starts_with("group:")))
    }

    /// The agent or group of the topic a private message is in, else of the line it replies to, else who takes what is
    /// addressed to nobody.
    async fn addressee(
        &self,
        came: &Came<'_>,
        writer: &Writer,
    ) -> Result<String, Option<&'static str>> {
        let topics = &writer.link.topics;
        let chosen = topics.iter().find(|(_, id)| Some(**id) == came.thread);
        let chosen = chosen.map(|(agent, _)| agent.clone());
        let chosen = match chosen {
            Some(agent) => Some(agent),
            None => self.replied(came).await.ok_or(None)?,
        };
        // A topic of a group says to the group; the chat tells who may.
        if let Some(group) = chosen.as_ref().filter(|to| to.starts_with("group:")) {
            return Ok(group.clone());
        }
        let agent = self.directory.addressee(&writer.member, chosen)?;
        Ok(agent.id)
    }

    /// Writes the letter into the chat; `None`: the chat did not answer.
    async fn post(
        &self,
        came: &Came<'_>,
        asked_by: &Principal,
        to: &str,
        text: &str,
        reaction: bool,
    ) -> Option<u16> {
        let letter = json!({
            "id": came.letter(),
            "to": [to],
            "text": text,
            "reaction": reaction,
            "via": "telegram",
        });
        let company = self.company()?;
        let sent = company
            .ask(asked_by.clone(), INBOX, Method::POST, "send".into(), Some(letter))
            .await;
        Some(sent.ok()?.0)
    }
}
