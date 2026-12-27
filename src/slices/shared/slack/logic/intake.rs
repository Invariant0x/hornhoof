//! The way in: what was read from Slack, who it is from and the letter or group line it becomes. Rights come
//! from the server's records at the moment of each step; a question the server cannot answer keeps the message
//! waiting. It is neither delivered nor lost.

use super::engine::{Agent, Company, Engine, INBOX};
use super::model::{Awaiting, Incoming, Link, Person, State};
use super::queue::request_id;
use super::structure::{Connection, connection, goes_on};
use super::web::WebApi;
use app_core::{
    access::Principal,
    relay::{self, Gate},
};
use app_platform::ports::company::principal;
use app_platform::ports::incoming::{Brought, File, Message, Miss};
use app_platform::ports::linking;
use axum::http::Method;
use serde_json::{Value, json};
use std::{future::Future, sync::Arc};

/// The message is done with: taken in, refused or dropped.
fn forget(s: &mut State, item: &Incoming) {
    s.incoming
        .retain(|i| !(i.channel == item.channel && i.ts == item.ts));
}

/// The message waits for a retry.
fn postpone(s: &mut State, item: &Incoming, now: u64) {
    if let Some(i) = s
        .incoming
        .iter_mut()
        .find(|i| i.channel == item.channel && i.ts == item.ts)
    {
        relay::postpone(&mut i.attempts, &mut i.next_at, now, None);
    }
}

/// The line of the group history that was written from Slack is remembered, so it is not carried back.
fn remember_line(s: &mut State, channel: &str, line: Option<String>) {
    if let (Some(line), Some(c)) = (line, s.channels.get_mut(channel)) {
        c.own_lines.push(line);
        let extra = c.own_lines.len().saturating_sub(200);
        c.own_lines.drain(..extra);
    }
}

enum Step {
    /// `link <code>` in a direct channel.
    Link(String),
    /// A hint or refusal to the account, by machine code.
    Refuse(&'static str),
    /// Somebody whose Slack is not linked: answered once, and nothing of theirs goes further.
    Stranger,
    /// Not for us (a channel that is not bound, a bot's own line).
    Drop,
    /// The server could not answer yet.
    Wait,
    Letter {
        principal: Principal,
        agent: Agent,
        member: String,
    },
    Group {
        principal: Principal,
        department: String,
        channel: String,
    },
}

/// One round of work for `relay::round`: the steps are the engine's, the order and the pause are the contract's.
struct Working<'a> {
    engine: &'a Engine,
    company: &'a dyn Company,
}

impl relay::Round for Working<'_> {
    fn paused(&self) -> bool {
        (self.engine.paused)()
    }

    fn incoming_once(&self) -> impl Future<Output = bool> + Send {
        self.engine.incoming_once(self.company)
    }

    fn answers_once(&self) -> impl Future<Output = ()> + Send {
        self.engine.answers_once(self.company)
    }

    fn feed_once(&self) -> impl Future<Output = ()> + Send {
        self.engine.feed_once(self.company)
    }

    fn send_ready(&self) -> impl Future<Output = ()> + Send {
        self.engine.send_ready()
    }
}

impl Engine {
    /// One round of work: incoming messages, answers, channel lines, then sending. A pause holds everything.
    pub async fn work_once(&self) {
        let Some(company) = self.company() else {
            return;
        };
        relay::round(&Working {
            engine: self,
            company: company.as_ref(),
        })
        .await;
    }

    /// The text of the letter a message becomes, its files put first into the conversation the step is for.
    /// `None`: it waits. A step that writes no letter has no text.
    async fn compose(&self, item: &Incoming, step: &Step) -> Option<String> {
        let (person, thread) = match step {
            Step::Letter {
                principal, agent, ..
            } => (principal, format!("direct:{}", agent.id)),
            Step::Group {
                principal,
                department,
                ..
            } => (principal, format!("group:{department}")),
            _ => return Some(String::new()),
        };
        let message = Message::new("Slack", &item.text, &item.rest, &item.files, item.attempts);
        let get = |file: &File| download(self.api(), file.source.clone(), file.mime.clone());
        let save = |brought| self.keep_files(item, brought);
        message
            .letter(&thread, person, &self.receive, get, save)
            .await
    }

    fn keep_files(&self, item: &Incoming, brought: Brought) -> bool {
        let now = self.now();
        let kept = self.change(|s| {
            let mut all = s.incoming.iter_mut();
            if let Some(i) = all.find(|i| i.channel == item.channel && i.ts == item.ts) {
                brought.keep(&mut i.files, &mut i.attempts, &mut i.next_at, now);
            }
        });
        kept.is_ok()
    }

    /// Takes the next incoming message; `false` when nothing is ready.
    async fn incoming_once(&self, company: &dyn Company) -> bool {
        let now = self.now();
        let Ok(Some((item, team, started))) = self.read(|s| {
            Some((
                s.incoming.get(s.next_incoming(now)?)?.clone(),
                s.app.as_ref()?.team_id.clone(),
                connection(s),
            ))
        }) else {
            return false;
        };
        let step = self.route(&item);
        let Some(text) = self.compose(&item, &step).await else {
            return false;
        };
        if matches!(step, Step::Letter { .. } | Step::Group { .. }) {
            if !goes_on(self, &started) {
                return false;
            }
            // The files took their time: a person revoked meanwhile is routed anew and told so.
            if self.served(&item.user).is_err() {
                return true;
            }
        }
        match step {
            Step::Link(code) => self.link_request(&item, &code, now),
            Step::Refuse(key) => {
                let _ = self.change(|s| {
                    self.notice(s, &item.user, &item.channel, key);
                    forget(s, &item);
                });
            }
            Step::Drop => {
                let _ = self.change(|s| forget(s, &item));
            }
            Step::Stranger => self.stranger(&item).await,
            Step::Wait => {
                let _ = self.change(|s| postpone(s, &item, now));
            }
            Step::Letter {
                principal,
                agent,
                member,
            } => {
                let id = request_id(&team, &item.channel, &item.ts);
                let body = json!({
                    "id": id, "text": text,
                    "sender": { "kind": "person", "id": member, "name": principal.name },
                    "source": "slack", "scope": format!("direct:{member}"), "binding": agent.binding,
                });
                let sub = format!("{}/send", agent.id);
                let answer = company
                    .ask(principal, INBOX, Method::POST, sub, Some(body))
                    .await;
                self.after_delivery(&item, &started, answer, |s| {
                    s.awaiting.push(Awaiting {
                        request_id: id.clone(),
                        agent_id: agent.id.clone(),
                        member_id: member.clone(),
                        channel: item.channel.clone(),
                        thread_ts: item.thread_ts.clone(),
                        told: false,
                    });
                });
            }
            Step::Group {
                principal,
                department,
                channel,
            } => {
                let body = json!({
                    "text": text,
                    "clientId": request_id(&team, &item.channel, &item.ts),
                    "via": "slack",
                });
                let sub = format!("groups/{department}/messages");
                let answer = company
                    .ask(principal, INBOX, Method::POST, sub, Some(body))
                    .await;
                let line = answer
                    .as_ref()
                    .ok()
                    .and_then(|(_, v)| v["message"]["id"].as_str().map(str::to_owned));
                self.after_delivery(&item, &started, answer, |s| {
                    remember_line(s, &channel, line)
                });
            }
        }
        true
    }

    /// `link <code>` in a direct channel: a request the person confirms in the app, and one word back.
    fn link_request(&self, item: &Incoming, code: &str, now: u64) {
        // Who was excluded holds the account no longer: it may be linked to another profile.
        let holder = self.read(|s| s.member_by_slack(&item.user).map(|(m, _)| m.clone()));
        let gone = holder.ok().flatten().filter(|m| self.excluded(m));
        let _ = self.change(|s| {
            if let Some(member) = &gone {
                s.unlink(member);
            }
            let key = match s.request_link(code, &item.user, &item.channel, now) {
                Ok(_) => Some("link_requested"),
                Err(_) if s.quiet() => None,
                Err(e) => Some(e),
            };
            if let Some(key) = key {
                self.notice(s, &item.user, &item.channel, key);
            }
            forget(s, item);
        });
    }

    /// 2xx keeps the message, a refusal tells the sender, anything else waits for a retry (a pause of the
    /// company, 423, is not a refusal).
    fn after_delivery(
        &self,
        item: &Incoming,
        started: &Connection,
        answer: Result<(u16, Value), ()>,
        kept: impl FnOnce(&mut State),
    ) {
        let now = self.now();
        let _ = self.change_on(started, |s| match relay::taken(&answer, false) {
            relay::Taken::Kept => {
                forget(s, item);
                kept(s);
            }
            relay::Taken::Refused => {
                forget(s, item);
                self.notice(s, &item.user, &item.channel, "not_delivered");
            }
            relay::Taken::Later => postpone(s, item, now),
        });
    }

    /// The sender as the company has them: linked, and what the company says, or why they are not served.
    fn served(&self, slack: &str) -> Result<(String, Link, Person), Gate> {
        let linked = self.read(|s| {
            let found = s.member_by_slack(slack);
            found.map(|(m, l)| (m.clone(), l.clone()))
        });
        let linked = linked.ok().flatten();
        let person = linked.as_ref().and_then(|(m, _)| self.person(m));
        match (relay::gate(linked.is_some(), person), linked) {
            (Gate::Pass(person), Some((member, link))) => Ok((member, link, person)),
            (gate, _) => Err(gate),
        }
    }

    /// «I do not know you», once per person and channel; in a channel it is shown to that person alone.
    async fn stranger(&self, item: &Incoming) {
        let key = (item.channel.clone(), item.user.clone());
        let first = self.answered.lock().is_ok_and(|a| !a.contains(&key));
        let language = self.read(|s| s.language.clone()).unwrap_or_default();
        let words = linking::notice_text("not_linked", &language, "Slack");
        let shown = first && !item.direct;
        let kept = self.change(|s| {
            if first && item.direct {
                self.hint(s, &item.user, &item.channel, &words);
            }
            forget(s, item);
        });
        // Not saved, the message comes again: it is not answered yet.
        if kept.is_err() {
            return;
        }
        if first && let Ok(mut answered) = self.answered.lock() {
            answered.insert(key);
        }
        let consent = self.read(|s| s.consent.send).unwrap_or(false);
        if shown
            && consent
            && let Some(api) = self.api()
        {
            let params = json!({ "channel": item.channel, "user": item.user, "text": words });
            let _ = api.call("chat.postEphemeral", params).await;
        }
    }

    /// What to do with one message. Every right comes from the server's records now.
    fn route(&self, item: &Incoming) -> Step {
        let text = item.text.trim();
        let code = text
            .get(..5)
            .filter(|head| head.eq_ignore_ascii_case("link "))
            .map(|_| text[5..].trim().to_owned());
        if item.direct {
            if let Some(code) = code {
                return if code.is_empty() || code.len() > 64 || code.contains(char::is_whitespace) {
                    Step::Refuse("code_invalid")
                } else {
                    Step::Link(code)
                };
            }
            return self.route_direct(item);
        }
        if let Some(code) = code {
            // A code seen in a channel is spent and links nobody.
            let now = self.now();
            match self.change(|s| s.burn_code(&code, now)) {
                Ok(true) => return Step::Drop,
                Ok(false) => {}
                Err(()) => return Step::Wait,
            }
        }
        self.route_channel(item)
    }

    fn route_direct(&self, item: &Incoming) -> Step {
        let (member, link, person) = match self.served(&item.user) {
            Ok(served) => served,
            Err(Gate::NotLinked) => return Step::Stranger,
            Err(Gate::Revoked) => return Step::Refuse("link_revoked"),
            Err(_) => return Step::Wait,
        };
        let root = item.thread_ts.as_deref();
        let chosen = root
            .and_then(|t| link.threads.iter().find(|(_, root)| root.as_str() == t))
            .map(|(agent, _)| agent.clone());
        let agent = match self.directory.addressee(&member, chosen) {
            Ok(agent) => agent,
            Err(None) => return Step::Wait,
            Err(Some(code)) => return Step::Refuse(code),
        };
        Step::Letter {
            principal: principal(&member, &link.name, person.owner),
            agent,
            member,
        }
    }

    fn route_channel(&self, item: &Incoming) -> Step {
        let Ok(Some(channel)) = self.read(|s| s.channels.get(&item.channel).cloned()) else {
            return Step::Drop;
        };
        let Some(conversation) = channel.conversation else {
            return Step::Drop;
        };
        let (member, link, person) = match self.served(&item.user) {
            Ok(served) => served,
            Err(Gate::Wait) => return Step::Wait,
            Err(Gate::NotLinked) => return Step::Stranger,
            Err(_) => return Step::Drop,
        };
        Step::Group {
            principal: principal(&member, &link.name, person.owner),
            department: conversation.trim_start_matches("group:").to_owned(),
            channel: item.channel.clone(),
        }
    }
}

/// One file of Slack. The message has named it, so there is no other name to give.
async fn download(
    api: Option<Arc<dyn WebApi>>,
    url: String,
    mime: String,
) -> Result<(String, Vec<u8>), Miss> {
    let api = api.ok_or_else(|| Miss::Later {
        reason: "Slack is not connected".to_owned(),
        retry_after: None,
    })?;
    let bytes = api.download(&url, &mime).await?;
    let address = url.split(['?', '#']).next().unwrap_or_default();
    let name = address.rsplit('/').next().unwrap_or_default();
    Ok((name.to_owned(), bytes))
}
