//! What comes from the workspace's connection: a message or a reaction becomes a letter of the chat, `link <code>`
//! in a direct channel asks to be linked. Rights are the company's answer at that moment; what it cannot say keeps
//! the event at the core.

use super::engine::{Engine, INBOX};
use super::model::Link;
use super::words::To;
use app_core::{access::Principal, relay::Gate};
use app_platform::ports::{
    channel::inbound,
    company::principal,
    incoming::{changed_line, kept, reaction, removed},
};
use axum::http::Method;
use serde_json::{Value, json};

/// One event of the connection as the core gives it.
struct Came<'a> {
    /// The connection and the event: the same event again is the same letter and the same word.
    key: String,
    channel: &'a str,
    ts: &'a str,
    thread: Option<&'a str>,
    user: &'a str,
    message: &'a Value,
}

impl Came<'_> {
    fn direct(&self) -> bool {
        self.channel.starts_with('D')
    }
}

/// Whose letter it is and where it goes.
struct Way {
    asked_by: Principal,
    to: String,
}

/// What is not a letter: the bot's word for it, when it has one.
enum Stop {
    /// The company gave no answer.
    Wait,
    Drop,
    Refuse(&'static str),
    Stranger,
}

/// Slack writes `<`, `>` and `&` of what a person typed as entities, and a link between `<` and `>`.
fn typed(text: &str) -> String {
    let mut parts = text.split('<');
    let mut plain = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        match part
            .split_once('>')
            .and_then(|(in_it, rest)| Some((link(in_it)?, rest)))
        {
            Some((address, rest)) => plain.extend([address.as_str(), rest]),
            None => plain.extend(["<", part]),
        }
    }
    let text = plain.replace("&lt;", "<").replace("&gt;", ">");
    text.replace("&amp;", "&")
}

/// A link as the person wrote it, with the address beside other words; `None`: no link, but a mention or the like.
fn link(in_it: &str) -> Option<String> {
    let (address, label) = in_it.split_once('|').unwrap_or((in_it, in_it));
    let bare = address
        .split_once("://")
        .map(|(_, rest)| rest)
        .or_else(|| address.strip_prefix("mailto:"))?;
    Some(match label == address || label == bare {
        true => label.to_owned(),
        false => format!("{label} ({address})"),
    })
}

/// The code of a `link <code>` message.
fn code(text: &str) -> Option<&str> {
    let head = text.get(..5)?;
    head.eq_ignore_ascii_case("link ").then(|| text[5..].trim())
}

impl Engine {
    /// One event: `Some(true)` it is done with, `Some(false)` it is refused for good, `None` not now. The core
    /// keeps it until one of the first two is said.
    pub(super) async fn take(&self, event: &Value) -> Option<bool> {
        let connection = match inbound(self.connection(), event, (self.paused)()) {
            Ok(connection) => connection,
            Err(told) => return told,
        };
        let (message, address) = (&event["message"], &event["address"]);
        let came = Came {
            key: format!("{connection}-{}", event["event_id"].as_str()?),
            channel: address["channel"].as_str()?,
            ts: address["ts"].as_str()?,
            thread: address["thread_ts"].as_str(),
            user: message["author"].as_str()?,
            message,
        };
        if let Some(sign) = message["reaction"]["emoji"].as_str() {
            let sign = match message["kind"] == "reaction_removed" {
                true => removed(&shown(sign)),
                false => shown(sign),
            };
            return self.reacted(&came, &sign).await;
        }
        // The first look at a conversation brings what was said before the app was connected.
        let since = self.read(|s| s.app.as_ref().map(|a| a.connected_at)).ok()??;
        let written: f64 = came.ts.parse().ok()?;
        if written * 1000.0 < since as f64 {
            return Some(true);
        }
        match code(message["text"].as_str().unwrap_or_default().trim()) {
            Some(code) if came.direct() => self.link_request(&came, code).await,
            // A code seen in a channel is spent and links nobody.
            Some(code) if self.spent(code)? => Some(true),
            _ => self.written(&came).await,
        }
    }

    fn spent(&self, code: &str) -> Option<bool> {
        let now = self.now();
        self.change(|s| s.burn_code(code, now)).ok()
    }

    /// `link <code>` in a direct channel: a request the person confirms in the app, and one word back.
    async fn link_request(&self, came: &Came<'_>, code: &str) -> Option<bool> {
        if code.is_empty() || code.len() > 64 || code.contains(char::is_whitespace) {
            let to = To::Direct(came.channel);
            self.hint(came.user, to, &came.key, "code_invalid").await?;
            return Some(true);
        }
        // Who was excluded holds the account no longer: it may be linked to another profile.
        let holder = self.read(|s| s.member_by_slack(came.user).map(|(m, _)| m.clone()));
        let gone = holder.ok()?.filter(|m| self.person(m).is_some_and(|p| !p.active));
        let now = self.now();
        let asked = self.change(|s| {
            if let Some(member) = &gone {
                s.unlink(member);
            }
            let asked = s.request_link(code, came.user, came.channel, now);
            match asked {
                Ok(_) => Some("link_requested"),
                Err(_) if s.quiet() => None,
                Err(refused) => Some(refused),
            }
        });
        let to = To::Direct(came.channel);
        match asked.ok()? {
            Some("link_requested") => self.say(to, &came.key, "link_requested").await?,
            Some(refused) => self.hint(came.user, to, &came.key, refused).await?,
            None => {}
        }
        Some(true)
    }

    /// Where a message of this person goes, by the rights of this moment.
    fn way(&self, came: &Came<'_>, chosen: Option<&str>) -> Result<Way, Stop> {
        let group = match came.direct() {
            true => None,
            false => {
                let bound = self.read(|s| {
                    let channel = s.channels.get(came.channel).filter(|c| c.blocked.is_none());
                    channel.and_then(|c| c.conversation.clone())
                });
                Some(bound.map_err(|()| Stop::Wait)?.ok_or(Stop::Drop)?)
            }
        };
        let (member, link, person) = match self.served(came.user) {
            Ok(served) => served,
            Err(Gate::NotLinked) => return Err(Stop::Stranger),
            Err(Gate::Revoked) if group.is_none() => return Err(Stop::Refuse("link_revoked")),
            Err(Gate::Revoked) => return Err(Stop::Drop),
            Err(_) => return Err(Stop::Wait),
        };
        if came.direct() && link.dm != came.channel {
            self.moved(&member, came.channel).map_err(|()| Stop::Wait)?;
        }
        let to = match group {
            Some(conversation) => conversation,
            None => self.addressee(came, &member, &link, chosen)?,
        };
        Ok(Way {
            asked_by: principal(&member, &link.name, person.owner),
            to,
        })
    }

    /// Another app of the workspace has a direct channel of its own with the person: the link follows it, and the
    /// threads are made there anew.
    fn moved(&self, member: &str, dm: &str) -> Result<(), ()> {
        self.change(|s| {
            if let Some(link) = s.links.get_mut(member) {
                link.dm = dm.to_owned();
                link.threads.clear();
            }
        })
    }

    /// The agent of the thread the message is in, else who takes what is addressed to nobody.
    fn addressee(
        &self,
        came: &Came<'_>,
        member: &str,
        link: &Link,
        chosen: Option<&str>,
    ) -> Result<String, Stop> {
        let chosen = chosen.map(str::to_owned).or_else(|| {
            let root = came.thread.unwrap_or(came.ts);
            link.threads
                .iter()
                .find(|(_, ts)| ts.as_str() == root)
                .map(|(agent, _)| agent.clone())
        });
        match self.directory.addressee(member, chosen) {
            Ok(agent) => Ok(agent.id),
            Err(None) => Err(Stop::Wait),
            Err(Some(code)) => Err(Stop::Refuse(code)),
        }
    }

    /// What is said instead of a letter.
    async fn stopped(&self, came: &Came<'_>, stop: Stop) -> Option<bool> {
        // A linked person is answered in private, wherever they wrote.
        let dm = self.read(|s| s.member_by_slack(came.user).map(|(_, l)| l.dm.clone()));
        let dm = dm.ok()?;
        let to = To::Direct(dm.as_deref().unwrap_or(came.channel));
        match stop {
            Stop::Wait => return None,
            Stop::Drop => {}
            Stop::Refuse(refused) => self.hint(came.user, to, &came.key, refused).await?,
            Stop::Stranger => {
                let to = match came.direct() {
                    true => to,
                    false => To::Alone {
                        channel: came.channel,
                        user: came.user,
                    },
                };
                self.hint(came.user, to, &came.key, "not_linked").await?;
            }
        }
        Some(false)
    }

    /// The words and files of a message as the letter has them; `None`: a file cannot be kept now.
    fn composed(&self, message: &Value, way: &Way) -> Option<String> {
        let thread = match way.to.starts_with("group:") {
            true => way.to.clone(),
            false => format!("direct:{}", way.to),
        };
        let mut text = vec![typed(message["text"].as_str().unwrap_or_default().trim())];
        let files = &message["files"];
        text.extend(kept(&self.receive, &way.asked_by, &thread, files, "Slack")?);
        text.retain(|line| !line.is_empty());
        Some(text.join("\n"))
    }

    async fn written(&self, came: &Came<'_>) -> Option<bool> {
        let way = match self.way(came, None) {
            Ok(way) => way,
            Err(stop) => return self.stopped(came, stop).await,
        };
        // A changed line brings its new words.
        let text = match came.message["slack"]["edited"] == true {
            true => {
                let new = came.message["text"].as_str().unwrap_or_default();
                changed_line(&typed(new.trim()))
            }
            false => self.composed(came.message, &way)?,
        };
        if text.is_empty() {
            return self.stopped(came, Stop::Refuse("not_delivered")).await;
        }
        let done = self.post(came, &way, &text, false).await?;
        if done {
            self.remember_written(came.channel, came.ts, &way.to, (&came.key, &text));
        }
        Some(done)
    }

    /// A reaction is a letter to whom the line it is on came from.
    async fn reacted(&self, came: &Came<'_>, sign: &str) -> Option<bool> {
        let line = self.standing(came.channel, came.ts).await?;
        let chosen = line.as_ref().filter(|_| came.direct()).map(|l| l.to.as_str());
        let way = match self.way(came, chosen) {
            Ok(way) => way,
            // Nobody is answered for a reaction.
            Err(Stop::Wait) => return None,
            Err(_) => return Some(false),
        };
        let on = line.as_ref().map_or("", |line| line.excerpt.as_str());
        self.post(came, &way, &reaction(sign, on), true).await
    }

    /// Writes the letter into the chat.
    async fn post(&self, came: &Came<'_>, way: &Way, text: &str, reaction: bool) -> Option<bool> {
        let letter = json!({
            "id": came.key,
            "to": [way.to],
            "text": text,
            "reaction": reaction,
            "via": "slack",
        });
        let company = self.company()?;
        let asked_by = way.asked_by.clone();
        let sent = company
            .ask(asked_by, INBOX, Method::POST, "send".into(), Some(letter))
            .await;
        match sent.ok()?.0 {
            // 409: the chat has a letter under this id already.
            200..=299 | 409 => Some(true),
            423 | 429 | 500.. => None,
            status => {
                let refused = match status {
                    403 | 404 => "not_allowed",
                    _ => "not_delivered",
                };
                self.stopped(came, Stop::Refuse(refused)).await
            }
        }
    }
}

/// Slack names a reaction by a word, a skin tone after `::`; the common ones are shown as their sign.
fn shown(name: &str) -> String {
    let sign = match name.split("::").next().unwrap_or(name) {
        "+1" | "thumbsup" => "👍",
        "-1" | "thumbsdown" => "👎",
        "heart" => "❤️",
        "fire" => "🔥",
        "eyes" => "👀",
        "joy" => "😂",
        "tada" => "🎉",
        "pray" => "🙏",
        "clap" => "👏",
        "rocket" => "🚀",
        "100" => "💯",
        "white_check_mark" => "✅",
        _ => return format!(":{name}:"),
    };
    sign.to_owned()
}
