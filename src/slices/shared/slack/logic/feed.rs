//! The one way out: what is written in the ship's chat goes through `channel.send`, to each person's direct channel
//! with the bot, into its threads, and into the channels of the groups. The words are those the chat keeps, so what
//! the chat hides is hidden here too. The core queues and sends; a letter given again is the same send.

use super::engine::{Engine, INBOX};
use super::model::{Channel, Link, Sign, under};
use super::structure::{admit, connection as connection_stamp};
use app_core::relay::LOUNGE;
use app_platform::ports::{
    company::principal,
    incoming::{named, outside, parts},
};
use axum::http::Method;
use serde_json::Value;

/// How many of its last lines a new channel or thread gets.
const LAST_LINES: usize = 6;

/// A letter in a person's direct channel.
#[derive(Debug, PartialEq)]
struct Line {
    /// The agent whose talk it is.
    agent: String,
    thread: Option<String>,
    text: String,
    /// The letter it puts an emoji on.
    reacts: Option<(String, String)>,
}

/// The letter an emoji is put on, and the emoji.
fn reacts(letter: &Value) -> Option<(String, String)> {
    let on = letter["on"].as_str().filter(|_| letter["reaction"] == true)?;
    Some((on.to_owned(), letter["text"].as_str()?.to_owned()))
}

/// What one letter is for this person in the direct channel with the bot.
fn line(member: &str, link: &Link, letter: &Value) -> Option<Line> {
    let to: Vec<&str> = letter["to"].as_array()?.iter().filter_map(Value::as_str).collect();
    // What came from Slack is not carried back, and a group is no private talk.
    if letter["via"] == "slack" || to.iter().any(|to| to.starts_with("group:")) {
        return None;
    }
    let from = &letter["from"];
    let name = from["name"].as_str().unwrap_or_default();
    let text = &outside(letter);
    if from["kind"] == "agent" && to.contains(&member) {
        let agent = from["id"].as_str()?.to_owned();
        let thread = link.threads.get(&agent).cloned();
        // In the agent's own thread its words need no name.
        let name = if thread.is_some() { "" } else { name };
        let text = under(name, text);
        return Some(Line {
            agent,
            thread,
            text,
            reacts: reacts(letter),
        });
    }
    // The person's own words have a place only in the thread of the agent they wrote to.
    let [agent] = to[..] else {
        return None;
    };
    let thread = link.threads.get(agent).filter(|_| from["id"] == member)?;
    Some(Line {
        agent: agent.to_owned(),
        thread: Some(thread.clone()),
        text: under(name, text),
        reacts: None,
    })
}

impl Engine {
    /// Brings out what was written in the chat since the last look. Nothing goes before the owner's decision; a
    /// pause holds it all. `true`: something could not go.
    pub(super) async fn carry(&self) -> bool {
        let found = self.read(|s| (s.consent.send, s.links.clone(), s.channels.clone()));
        let Ok((true, links, channels)) = found else {
            return false;
        };
        if (self.paused)() {
            return false;
        }
        let Some(connection) = self.connection() else {
            return false;
        };
        let mut left = self.refused_signs(&connection).await.is_none();
        left |= self.lost_channels(&connection).await.is_none();
        for (member, link) in &links {
            // What could not go stays behind the place and is looked at again.
            left |= self.carry_to(&connection, member, link).await.is_none();
        }
        // A blocked channel waits for nothing.
        for (id, channel) in channels.iter().filter(|(_, c)| c.blocked.is_none()) {
            left |= self.carry_into(&connection, id, channel).await.is_none();
        }
        left
    }

    /// Holds until the chat has something new since `seen`. With nobody to ask as, it holds for good.
    pub(super) async fn news(&self, seen: &mut Option<u64>) {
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

    /// What the chat answers this person under `sub`.
    async fn asked(&self, member: &str, link: &Link, sub: String) -> Option<Value> {
        let person = self.person(member).filter(|p| p.active)?;
        let asked_by = principal(member, &link.name, person.owner);
        let company = self.company()?;
        let answer = company.ask(asked_by, INBOX, Method::GET, sub, None).await;
        let (200, page) = answer.ok()? else {
            return None;
        };
        Some(page)
    }

    /// The letters the chat shows to this person under `sub`.
    async fn letters(&self, member: &str, link: &Link, sub: String) -> Option<Vec<Value>> {
        let page = self.asked(member, link, sub).await?;
        page["letters"].as_array().cloned()
    }

    async fn carry_to(&self, connection: &str, member: &str, link: &Link) -> Option<()> {
        let sub = format!("letters?after={}", link.after.unwrap_or(link.linked_at));
        for letter in &self.letters(member, link, sub).await? {
            let at = letter["at"].as_u64()?;
            if let Some(line) = line(member, link, letter) {
                self.personal(connection, member, link, line, at).await?;
            }
            self.change(|s| {
                let same = s.links.get_mut(member);
                if let Some(same) = same.filter(|l| l.slack_id == link.slack_id) {
                    same.after = Some(at);
                }
            })
            .ok()?;
        }
        Some(())
    }

    /// Hands one line of a direct channel to the core, by the rights of this moment. `None`: not now.
    async fn personal(
        &self,
        connection: &str,
        member: &str,
        link: &Link,
        line: Line,
        at: u64,
    ) -> Option<()> {
        let still = self.read(|s| {
            let same = s.links.get(member);
            same.is_some_and(|l| l.slack_id == link.slack_id)
        });
        let active = self.person(member)?.active;
        if still != Ok(true) || !active || !self.directory.may_reach(member, &line.agent)? {
            return Some(());
        }
        let key = format!("{connection}-{at}-{}", link.dm);
        let thread = format!("direct:{}", line.agent);
        // On a letter not written in Slack the emoji is a line like any other.
        if let Some((on, emoji)) = &line.reacts
            && let Some(ts) = self.written_at(&link.dm, on)
        {
            let sign = Sign {
                key,
                channel: link.dm.clone(),
                thread: line.thread.clone(),
                conversation: thread,
                text: line.text.clone(),
            };
            return self.put_on(sign, &ts, emoji).await;
        }
        let place = (link.dm.as_str(), line.thread.as_deref());
        self.deliver(&key, place, &thread, &line.text).await
    }

    /// A new thread of an agent gets the last lines of the talk. `None`: not now.
    pub(super) async fn begin_thread(&self, member: &str, agent: &str) -> Option<()> {
        let connection = self.connection()?;
        let link = self.read(|s| s.links.get(member).cloned()).ok()??;
        let sub = format!("letters?with={agent}&limit={LAST_LINES}");
        for letter in &self.letters(member, &link, sub).await? {
            if let Some(line) = line(member, &link, letter) {
                let at = letter["at"].as_u64()?;
                self.personal(&connection, member, &link, line, at).await?;
            }
        }
        Some(())
    }

    /// A group conversation into its channel, read as a linked person the channel holds. A new channel of a
    /// department gets its last lines; the lounge starts empty.
    async fn carry_into(&self, connection: &str, id: &str, channel: &Channel) -> Option<()> {
        let with = channel.conversation.as_deref()?;
        if channel.blocked.is_some() {
            return None;
        }
        let held = self.held(id);
        let links = self.read(|s| s.links.clone()).ok()?;
        let (member, link) = links.iter().find(|(member, link)| {
            held.contains(&link.slack_id) && self.person(member).is_some_and(|p| p.active)
        })?;
        let sub = match channel.after {
            Some(at) => format!("letters?with={with}&after={at}"),
            None => format!("letters?with={with}&limit={LAST_LINES}"),
        };
        let letters = self.letters(member, link, sub).await?;
        if channel.after.is_none() && with == LOUNGE {
            let end = letters.last().and_then(|l| l["at"].as_u64());
            return self.passed(id, with, end.unwrap_or_default());
        }
        // Who was added by hand in Slack leaves before the channel is shown anything more.
        if letters.iter().any(|l| l["via"] != "slack") {
            let started = self.read(connection_stamp).ok()?;
            if let Err(e) = admit(self, &started, id, with).await {
                self.block_refused(&started, id, &e);
                return None;
            }
        }
        for letter in &letters {
            let at = letter["at"].as_u64()?;
            if letter["via"] != "slack" {
                let name = letter["from"]["name"].as_str().unwrap_or_default();
                let text = under(name, &outside(letter));
                let key = format!("{connection}-{at}-{id}");
                let on = reacts(letter)
                    .and_then(|(on, emoji)| Some((self.written_at(id, &on)?, emoji)));
                match on {
                    Some((ts, emoji)) => {
                        let sign = Sign {
                            key,
                            channel: id.to_owned(),
                            thread: None,
                            conversation: with.to_owned(),
                            text,
                        };
                        self.put_on(sign, &ts, &emoji).await?;
                    }
                    None => self.deliver(&key, (id, None), with, &text).await?,
                }
            }
            self.passed(id, with, at)?;
        }
        // An empty conversation is carried from its beginning.
        match channel.after {
            None if letters.is_empty() => self.passed(id, with, 0),
            _ => Some(()),
        }
    }

    fn passed(&self, channel: &str, conversation: &str, at: u64) -> Option<()> {
        self.change(|s| {
            let bound = s.channels.get_mut(channel);
            let same = bound.filter(|c| c.conversation.as_deref() == Some(conversation));
            if let Some(channel) = same {
                channel.after = Some(at);
            }
        })
        .ok()
    }

    /// Hands the words and files of one letter of `thread` to the core. `None`: not now.
    pub(super) async fn deliver(
        &self,
        key: &str,
        (channel, root): (&str, Option<&str>),
        thread: &str,
        text: &str,
    ) -> Option<()> {
        let russian = self.read(|s| s.language.starts_with("ru")).ok()?;
        // A send of a file the token may not make would stop the whole connection.
        let text = match self.app()?.no_files {
            true => named(text),
            false => text.to_owned(),
        };
        for (part, message) in parts(&self.carry, thread, &text, russian, "Slack")? {
            let key = format!("{key}{part}");
            let to = thread.strip_prefix("direct:").unwrap_or(thread);
            self.remember(channel, &key, to, &message);
            self.send_out(key, channel, root.map(|t| ("thread_ts", t)), message)
                .await?;
        }
        Some(())
    }
}
