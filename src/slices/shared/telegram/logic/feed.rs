//! The one way out: what is written in the ship's chat goes through `channel.send`, to a person's private chat with
//! the bot and into the topics of the common group. The words are those the chat keeps, so what the chat hides is
//! hidden here too. The core queues and sends; a letter given again is the same send.

use super::engine::{Agent, Engine, GENERAL, INBOX, Out};
use super::model::{Link, Sign, Topic};
use app_core::relay::LOUNGE;
use app_platform::ports::{company::principal, incoming::outside};
use axum::http::Method;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

/// How many of its last lines a new topic of a department gets.
const LAST_LINES: usize = 6;

/// Telegram shows «typing…» for about five seconds: it is said again before that.
const TYPING_MS: u64 = 4_000;
/// What could not go is tried again after this.
const RETRY: Duration = Duration::from_secs(1);
/// With no news and nothing to do again, how soon the worker looks at the structure and the outcomes all the same.
const QUIET: Duration = Duration::from_secs(20);

/// What one letter is in a chat of Telegram: under whose name it goes and where.
struct Line {
    thread: Option<i64>,
    name: String,
}

/// The name of the writer of a letter, with the role of an agent.
fn signed(from: &Value, agents: &[Agent]) -> String {
    let writer = from["name"].as_str().unwrap_or_default();
    let agent = agents
        .iter()
        .find(|a| from["kind"] == "agent" && from["id"] == a.id.as_str());
    match agent.map(|a| a.role.as_str()) {
        Some(role) if !role.is_empty() => format!("{writer} ({role})"),
        _ => writer.to_owned(),
    }
}

/// A letter in a person's private chat, and the talk it belongs to: an agent's, or a group's (`group:<id>`).
/// `common`: the groups stand in the common chat.
fn line(
    member: &str,
    link: &Link,
    letter: &Value,
    agents: &[Agent],
    common: bool,
) -> Option<(String, Line)> {
    let to: Vec<&str> = letter["to"].as_array()?.iter().filter_map(Value::as_str).collect();
    let from = &letter["from"];
    let name = signed(from, agents);
    if let Some(group) = to.iter().find(|to| to.starts_with("group:")) {
        // What a person wrote in Telegram stands in their own chat already.
        if common || (letter["via"] == "telegram" && from["id"] == member) {
            return None;
        }
        let thread = Some(*link.topics.get(*group)?);
        return Some(((*group).to_owned(), Line { thread, name }));
    }
    // What came from Telegram is not carried back.
    if letter["via"] == "telegram" {
        return None;
    }
    if from["kind"] == "agent" && to.contains(&member) {
        let agent = from["id"].as_str()?;
        let thread = link.topics.get(agent).copied();
        return Some((agent.to_owned(), Line { thread, name }));
    }
    // The person's own words have a place only in the topic of the agent they wrote to.
    let [agent] = to[..] else {
        return None;
    };
    let thread = link.topics.get(agent).filter(|_| from["id"] == member)?;
    let thread = Some(*thread);
    Some((agent.to_owned(), Line { thread, name }))
}

/// A topic of the common group and the conversation it carries.
struct Place<'a> {
    chat: &'a str,
    conversation: &'a str,
    topic: &'a Topic,
}

impl Engine {
    /// The worker: looks, then waits for the chat's news (the very wait of the page's summary), for a change of
    /// this service's own, or until something is to be done again.
    pub(super) async fn follow(self: Arc<Self>) {
        let mut seen = None;
        loop {
            self.keep_up().await;
            let again = self.carry().await;
            tokio::select! {
                () = self.news(&mut seen) => {}
                () = self.stirred.notified() => {}
                () = tokio::time::sleep(again.unwrap_or(QUIET)) => {}
            }
        }
    }

    /// Holds until the chat has something new since `seen`. With nobody to ask as, it holds for good.
    async fn news(&self, seen: &mut Option<u64>) {
        let sub = seen.map_or("summary".into(), |n| format!("summary?after={n}"));
        for (member, link) in self.read(|s| s.links.clone()).unwrap_or_default() {
            let told = self.asked(&member, &link, sub.clone()).await;
            if let Some(revision) = told.and_then(|told| told["revision"].as_u64()) {
                *seen = Some(revision);
                return;
            }
        }
        std::future::pending().await
    }

    /// Brings out what was written in the chat since the last look. A pause holds it all. `Some`: this long from
    /// now there is something to do again, news or not.
    pub(super) async fn carry(&self) -> Option<Duration> {
        if (self.paused)() {
            return None;
        }
        let connection = self.connection()?;
        // A lost topic is made before anything more is carried.
        if self.lost_topics(&connection).await {
            return Some(RETRY);
        }
        let (links, groups) = self.read(|s| (s.links.clone(), s.groups.clone())).ok()?;
        let mut left = self.refused_signs(&connection).await.is_none();
        let typing = self.show_typing(&connection, &links).await;
        for (member, link) in &links {
            for group in &link.unfilled {
                left |= self.fill(&connection, member, link, group).await.is_none();
            }
            // What could not go stays behind the place and is looked at again.
            left |= self.carry_to(&connection, member, link).await.is_none();
        }
        let again = |left: bool| left.then_some(RETRY).into_iter().chain(typing).min();
        let Some(captain) = self.captain(&links) else {
            return again(left);
        };
        for (chat, group) in &groups {
            for (conversation, topic) in &group.topics {
                let place = Place {
                    chat,
                    conversation,
                    topic,
                };
                left |= self.carry_into(&connection, captain, place).await.is_none();
            }
        }
        again(left)
    }

    /// «typing…» in every topic in whose talk an agent is at work: the topic of the agent in a private chat, the
    /// topic of the group for the captain's talks. Lost, it is said again. `Some`: when it is to be shown again.
    async fn show_typing(
        &self,
        connection: &str,
        links: &BTreeMap<String, Link>,
    ) -> Option<Duration> {
        let now = self.now();
        let since = now.saturating_sub(self.typed.load(Ordering::Relaxed));
        if since < TYPING_MS {
            return Some(Duration::from_millis(TYPING_MS - since));
        }
        let groups = self.read(|s| s.groups.clone()).ok()?;
        let in_use = self.common_chat_in_use();
        let mut shown = None;
        let captain = self.captain(links).map(|(member, _)| member);
        for (member, link) in links {
            let summary = self.asked(member, link, "summary".into()).await;
            let Some(summary) = summary else {
                continue;
            };
            let writing = summary["writing"].as_array().into_iter().flatten();
            for talk in writing.filter_map(Value::as_str) {
                let doubled = in_use && talk.starts_with("group:");
                let private = link.topics.get(talk).filter(|_| !doubled);
                let private = private.map(|t| (link.telegram_id, *t));
                let common = groups.iter().filter(|_| captain == Some(member));
                let common = common.filter_map(|(chat, group)| {
                    let thread = group.topics.get(talk)?.thread_id?;
                    Some((chat.parse().ok()?, thread))
                });
                for (chat, thread) in private.into_iter().chain(common) {
                    let out = Out {
                        connection,
                        // One key for a topic: while one waits, the next is the same send and adds nothing.
                        key: format!("typing-{connection}-{chat}-{thread}"),
                        chat,
                        thread: Some(thread),
                        on: None,
                        message: json!({ "telegram": { "typing": true } }),
                    };
                    self.typed.store(now, Ordering::Relaxed);
                    shown = Some(Duration::from_millis(TYPING_MS));
                    let _ = self.send_out(out).await;
                }
            }
        }
        shown
    }

    /// What the chat answers this person under `sub`.
    pub(super) async fn asked(&self, member: &str, link: &Link, sub: String) -> Option<Value> {
        let person = self.person(member).filter(|p| p.active)?;
        let asked_by = principal(member, &link.name, person.owner);
        let company = self.company()?;
        let answer = company.ask(asked_by, INBOX, Method::GET, sub, None).await;
        let (200, page) = answer.ok()? else {
            return None;
        };
        Some(page)
    }

    /// What the chat shows to this person under `sub`, and the crew that signs it.
    async fn letters(&self, member: &str, link: &Link, sub: String) -> Option<Vec<Value>> {
        let page = self.asked(member, link, sub).await?;
        page["letters"].as_array().cloned()
    }

    /// A new topic of a group gets its last lines, those `carry_to` will not bring: it brings what is past the
    /// place. `None`: not now.
    async fn fill(&self, connection: &str, member: &str, link: &Link, group: &str) -> Option<()> {
        let sub = format!("letters?with={group}&limit={LAST_LINES}");
        let letters = self.letters(member, link, sub).await?;
        let agents = self.directory.agents()?;
        let common = self.common_chat_in_use();
        let place = link.after.unwrap_or(link.linked_at);
        let behind = |letter: &&Value| letter["at"].as_u64().is_some_and(|at| at <= place);
        for letter in letters.iter().filter(behind) {
            if let Some(talk) = line(member, link, letter, &agents, common) {
                self.send(connection, member, link.telegram_id, talk, letter)
                    .await?;
            }
        }
        self.change(|s| {
            if let Some(link) = s.links.get_mut(member) {
                link.unfilled.remove(group);
            }
        })
        .ok()
    }

    async fn carry_to(&self, connection: &str, member: &str, link: &Link) -> Option<()> {
        let sub = format!("letters?after={}", link.after.unwrap_or(link.linked_at));
        let letters = self.letters(member, link, sub).await?;
        let agents = self.directory.agents()?;
        let common = self.common_chat_in_use();
        for letter in &letters {
            let at = letter["at"].as_u64()?;
            if let Some(talk) = line(member, link, letter, &agents, common) {
                self.send(connection, member, link.telegram_id, talk, letter)
                    .await?;
            }
            self.change(|s| {
                let same = s.links.get_mut(member);
                if let Some(link) = same.filter(|l| l.telegram_id == link.telegram_id) {
                    link.after = Some(at);
                }
            })
            .ok()?;
        }
        Some(())
    }

    /// A conversation of a group into its topic, as the captain sees it. A new topic of a department gets its
    /// last lines; the lounge starts empty.
    async fn carry_into(
        &self,
        connection: &str,
        captain: (&String, &Link),
        place: Place<'_>,
    ) -> Option<()> {
        let thread = place.topic.thread_id?;
        let (member, link) = captain;
        let with = place.conversation;
        let sub = match place.topic.after {
            Some(at) => format!("letters?with={with}&after={at}"),
            None => format!("letters?with={with}&limit={LAST_LINES}"),
        };
        let letters = self.letters(member, link, sub).await?;
        let agents = self.directory.agents()?;
        let chat: i64 = place.chat.parse().ok()?;
        if place.topic.after.is_none() && with == LOUNGE {
            let end = letters.last().and_then(|l| l["at"].as_u64());
            return self.passed(place.chat, with, end.unwrap_or_default());
        }
        for letter in &letters {
            let at = letter["at"].as_u64()?;
            if letter["via"] != "telegram" {
                let line = Line {
                    thread: Some(thread),
                    name: signed(&letter["from"], &agents),
                };
                self.deliver(connection, chat, with, &line, letter)
                    .await?;
            }
            self.passed(place.chat, with, at)?;
        }
        // An empty conversation is carried from its beginning.
        match place.topic.after {
            None if letters.is_empty() => self.passed(place.chat, with, 0),
            _ => Some(()),
        }
    }

    fn passed(&self, chat: &str, conversation: &str, at: u64) -> Option<()> {
        self.change(|s| {
            let group = s.groups.get_mut(chat);
            let topic = group.and_then(|g| g.topics.get_mut(conversation));
            if let Some(topic) = topic {
                topic.after = Some(at);
            }
        })
        .ok()
    }

    /// Hands one line of a private chat to the core, by the rights of this moment. `None`: not now.
    async fn send(
        &self,
        connection: &str,
        member: &str,
        chat: i64,
        (talk, line): (String, Line),
        letter: &Value,
    ) -> Option<()> {
        let still_linked = self.read(|s| s.links.get(member).is_some_and(|l| l.telegram_id == chat));
        let active = self.person(member)?.active;
        // Who reads a group is told by what the chat lists to them.
        let group = talk.starts_with("group:");
        if still_linked != Ok(true) || !active || (!group && !self.directory.may_reach(member, &talk)?) {
            return Some(());
        }
        let thread = match group {
            true => talk,
            false => format!("direct:{talk}"),
        };
        self.deliver(connection, chat, &thread, &line, letter)
            .await
    }

    /// Hands the words and files of one letter of `thread` to the core. `None`: not now.
    async fn deliver(
        &self,
        connection: &str,
        chat: i64,
        thread: &str,
        line: &Line,
        letter: &Value,
    ) -> Option<()> {
        let on = letter["on"].as_str();
        let on = on.and_then(|on| self.heard(chat, line.thread, on));
        let reaction = letter["reaction"] == true;
        let to = thread.strip_prefix("direct:").unwrap_or(thread);
        let mut parts = self.parts(thread, &line.name, &outside(letter))?;
        // A reaction goes as one; on a letter not written here it is a line like any other, as it is when
        // Telegram refuses the reaction.
        let mut refused = None;
        if on.is_some() && reaction {
            let sign = json!({ "reaction": { "emoji": letter["text"] } });
            refused = parts.pop().map(|(_, message)| message);
            parts = vec![(String::new(), sign)];
        }
        for (number, (part, mut message)) in parts.into_iter().enumerate() {
            // The first part of an answer is tied to what it answers.
            let on = on.filter(|_| number == 0);
            if on.is_some() && !reaction {
                message["telegram"]["reply"] = json!(true);
            }
            // The bot and the place of the letter in the chat, so the same letter is the same send.
            // A topic made again is another send.
            let topic = line.thread.filter(|thread| *thread != GENERAL);
            let again = topic.map(|thread| format!("-{thread}")).unwrap_or_default();
            let key = format!("{connection}-{}-{chat}{again}{part}", letter["at"]);
            let topic = topic.zip(letter["at"].as_u64());
            if message["reaction"].is_null() {
                self.remember(chat, to, &message, (&key, topic));
            }
            let sign = refused.take().map(|message| Sign {
                key: key.clone(),
                chat,
                thread: line.thread,
                to: to.to_owned(),
                message,
            });
            self.send_out(Out {
                connection,
                key,
                chat,
                thread: line.thread,
                on,
                message,
            })
            .await?;
            if let Some(sign) = sign {
                self.keep_sign(sign);
            }
        }
        Some(())
    }
}
