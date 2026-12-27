//! The way back: answers of agents to letters from Slack, and new lines of bound group conversations.

use super::engine::{Company, Engine, INBOX};
use super::model::{Awaiting, Outgoing, Person};
use super::structure::{Connection, connection, goes_on};
use app_core::{
    access::Principal,
    relay::{self, Gate, LAST_LINES, Letter, Reply},
};
use app_platform::ports::{
    company::{letter, principal},
    incoming, linking,
};
use axum::http::Method;
use serde_json::{Value, json};
use std::future::Future;

/// How many of the last lines carried to a channel are remembered.
const MAX_CARRIED: usize = 500;

/// The letters waited for, as `relay::answers_once` walks them: the entries, the people and the inbox are ours.
struct Waiting<'a> {
    engine: &'a Engine,
    company: &'a dyn Company,
}

impl relay::Answers for Waiting<'_> {
    type Item = Awaiting;
    type Served = Principal;

    fn waiting(&self) -> Vec<Awaiting> {
        self.engine.read(|s| s.awaiting.clone()).unwrap_or_default()
    }

    fn serve(&self, item: &Awaiting) -> Result<Principal, Gate> {
        let link = self
            .engine
            .read(|s| s.links.get(&item.member_id).cloned())
            .ok()
            .flatten()
            .filter(|l| l.dm == item.channel);
        let person = link
            .as_ref()
            .and_then(|_| self.engine.person(&item.member_id));
        match (relay::gate(link.is_some(), person), link) {
            (Gate::Pass(person), Some(link)) => {
                Ok(principal(&item.member_id, &link.name, person.owner))
            }
            (gate, _) => Err(gate),
        }
    }

    fn letter(
        &self,
        item: &Awaiting,
        principal: &Principal,
    ) -> impl Future<Output = Option<Letter>> + Send {
        let sub = format!("{}/letters/{}", item.agent_id, item.request_id);
        let asked = self
            .company
            .ask(principal.clone(), INBOX, Method::GET, sub, None);
        async move { letter(asked.await) }
    }

    fn settle(&self, item: &Awaiting, reply: Reply) {
        // Out of a thread the answer starts with the name of the agent, so that it is clear who speaks.
        let name = item.thread_ts.is_none().then(|| self.agent_name(item));
        let _ = self.engine.change(|s| {
            if reply == Reply::Held {
                // Said once for all that wait for this agent here.
                let here =
                    |a: &Awaiting| a.channel == item.channel && a.thread_ts == item.thread_ts;
                let said = |a: &Awaiting| a.told && a.agent_id == item.agent_id && here(a);
                let known = s.awaiting.iter().any(said);
                let mut waited = s.awaiting.iter_mut();
                let Some(a) = waited.find(|a| a.request_id == item.request_id) else {
                    return;
                };
                a.told = true;
                if !known {
                    s.outgoing.push(Outgoing {
                        id: format!("l-{}", a.request_id),
                        member_id: Some(a.member_id.clone()),
                        channel: a.channel.clone(),
                        thread_ts: a.thread_ts.clone(),
                        text: linking::notice_text("limit", &s.language, "Slack"),
                        conversation: format!("direct:{}", a.agent_id),
                        kind: "answer".into(),
                        ..Default::default()
                    });
                }
                return;
            }
            let gone = relay::settle(&mut s.awaiting, |a| a.request_id == item.request_id, reply);
            if let Some((entry, text)) = gone {
                s.outgoing.push(Outgoing {
                    id: format!("a-{}", entry.request_id),
                    member_id: Some(entry.member_id),
                    channel: entry.channel,
                    thread_ts: entry.thread_ts,
                    text: under(name.as_deref().unwrap_or_default(), &text),
                    conversation: format!("direct:{}", entry.agent_id),
                    kind: "answer".into(),
                    ..Default::default()
                });
            }
        });
    }
}

impl Waiting<'_> {
    fn agent_name(&self, item: &Awaiting) -> String {
        self.engine
            .directory
            .agents()
            .and_then(|all| all.into_iter().find(|a| a.id == item.agent_id))
            .map_or_else(|| item.agent_id.clone(), |a| a.name)
    }
}

/// The words under the name of who says them; no name, the words alone. A file's line stays a line of its own,
/// or it would not be read as one.
fn under(name: &str, words: &str) -> String {
    if name.is_empty() {
        words.to_owned()
    } else if words.starts_with(incoming::LINE) {
        format!("{name}:\n{words}")
    } else {
        format!("{name}: {words}")
    }
}

impl Engine {
    /// Answers of the agents to letters from Slack go back to the same channel and thread.
    pub(super) async fn answers_once(&self, company: &dyn Company) {
        relay::answers_once(&Waiting {
            engine: self,
            company,
        })
        .await;
    }

    /// What a linked person and an agent said in their own dialogue in the app goes to the person's direct
    /// channel, into the agent's thread when there is one. It is read as that person: nobody else's talk leaves.
    async fn personal_once(&self, company: &dyn Company) {
        let Ok((true, started, links)) =
            self.read(|s| (s.consent.send, connection(s), s.links.clone()))
        else {
            return;
        };
        if !relay::own_due(&self.heard_at, self.now()) {
            return;
        }
        for (member, link) in links {
            if self
                .read(|s| s.outgoing.iter().filter(|o| o.channel == link.dm).count())
                .unwrap_or(usize::MAX)
                >= 100
            {
                continue;
            }
            let Some(person) = self.person(&member).filter(|p| p.active) else {
                continue;
            };
            let reach = self.directory.reachable(&member);
            for (agent, name) in reach.map(|r| r.agents).unwrap_or_default() {
                // The lines go into the thread of the agent: before it is made there is nowhere to put them.
                let Some(thread_ts) = link.threads.get(&agent) else {
                    continue;
                };
                if !goes_on(self, &started) {
                    return;
                }
                let principal = principal(&member, &link.name, person.owner);
                let sub = format!("{agent}/recent");
                let answer = company.ask(principal, INBOX, Method::GET, sub, None).await;
                let Ok((200, Value::Array(turns))) = answer else {
                    continue;
                };
                let known = link.heard.get(&agent);
                let (seen, new) =
                    relay::own_lines(known, &turns, field, "slack", &name, &link.name);
                if known == Some(&seen) {
                    continue;
                }
                let _ = self.change_on(&started, |s| {
                    let linked = s.links.get_mut(&member);
                    let Some(l) = linked.filter(|l| {
                        l.slack_id == link.slack_id
                            && l.dm == link.dm
                            && l.threads.get(&agent) == Some(thread_ts)
                    }) else {
                        return;
                    };
                    l.heard.insert(agent.clone(), seen);
                    for line in new {
                        s.outgoing.push(Outgoing {
                            id: format!("own-{member}-{}", line.name),
                            member_id: Some(member.clone()),
                            channel: link.dm.clone(),
                            thread_ts: Some(thread_ts.clone()),
                            text: under(&line.who, &line.text),
                            conversation: format!("direct:{agent}"),
                            kind: "answer".into(),
                            ..Default::default()
                        });
                    }
                });
            }
        }
    }

    /// New lines of each bound group conversation go to its channel, except those that came from Slack.
    pub(super) async fn feed_once(&self, company: &dyn Company) {
        self.personal_once(company).await;
        let Ok((started, channels)) = self.read(|s| (connection(s), s.channels.clone())) else {
            return;
        };
        for (id, channel) in channels {
            if channel.blocked.is_some() {
                continue;
            }
            let Some(conversation) = channel.conversation.clone() else {
                continue;
            };
            // A held channel is not read further: its lines stay in the history and its cursor stays.
            if self
                .read(|s| s.outgoing.iter().filter(|o| o.channel == id).count())
                .unwrap_or(usize::MAX)
                >= 100
            {
                continue;
            }
            let Ok(links) = self.read(|s| s.links.clone()) else {
                return;
            };
            let held = self.held(&id);
            let Some((member, link, person)) = links.into_iter().find_map(|(m, l)| {
                let p: Person = self.person(&m)?;
                (p.active && held.contains(&l.slack_id)).then_some((m, l, p))
            }) else {
                continue;
            };
            let department = conversation.trim_start_matches("group:");
            let body = match &channel.after {
                Some(after) => json!({ "after": after, "limit": 50, "via": "slack" }),
                None => json!({ "limit": LAST_LINES, "via": "slack" }),
            };
            let principal = principal(&member, &link.name, person.owner);
            let answer = company
                .ask(
                    principal,
                    INBOX,
                    Method::POST,
                    format!("groups/{department}/feed"),
                    Some(body),
                )
                .await;
            let feed = match relay::page(answer) {
                relay::Page::Lines(feed) => feed,
                relay::Page::Restart => {
                    // The cursor fell out of the history: start again from its end, as on binding.
                    let _ = self.change_on(&started, |s| {
                        if let Some(c) = s.channels.get_mut(&id) {
                            relay::feed_restart(&mut c.after, &mut c.feed_started);
                        }
                    });
                    continue;
                }
                relay::Page::Skip => continue,
            };
            self.carry_lines(&started, &id, &conversation, &feed);
        }
    }

    fn carry_lines(&self, started: &Connection, id: &str, conversation: &str, feed: &Value) {
        let cursor = feed["cursor"].as_str().map(str::to_owned);
        let lines: Vec<Value> = feed["messages"].as_array().cloned().unwrap_or_default();
        // Without the crew a line would go out with nobody's name: it is read again the next time.
        let Some(agents) = self.directory.agents() else {
            return;
        };
        let _ = self.change_on(started, |s| {
            let Some(c) = s.channels.get_mut(id) else {
                return;
            };
            let own = c.own_lines.clone();
            let taken = relay::take_portion(
                c.conversation.as_deref() == Some(conversation),
                relay::Cursor {
                    after: &mut c.after,
                    started: &mut c.feed_started,
                },
                cursor,
                &lines,
                "slack",
                |line_id| own.iter().any(|o| o == line_id),
                at,
            );
            for line in taken {
                let (line_id, text) = (line.id, line.text);
                let out_id = relay::line_out_id(id, line_id);
                if c.carried.iter().any(|done| done == line_id)
                    || s.outgoing.iter().any(|o| o.id == out_id)
                {
                    continue;
                }
                c.carried.push(line_id.to_owned());
                let extra = c.carried.len().saturating_sub(MAX_CARRIED);
                c.carried.drain(..extra);
                let name: String = line
                    .author
                    .map(str::to_owned)
                    .or_else(|| {
                        line.agent
                            .and_then(|id| agents.iter().find(|a| a.id == id))
                            .map(|a| a.name.clone())
                    })
                    .unwrap_or_default();
                s.outgoing.push(Outgoing {
                    id: out_id,
                    channel: id.to_owned(),
                    text: under(&name, text),
                    kind: "line".into(),
                    ..Default::default()
                });
            }
        });
    }
}

/// A field of a line of the feed by its path of keys: the contract's way to read the slice's JSON.
fn at<'a>(line: &'a Value, path: &[&str]) -> Option<&'a str> {
    path.iter().try_fold(line, |v, key| v.get(key))?.as_str()
}

fn field<'a>(turn: &'a Value, name: &str) -> Option<&'a str> {
    turn[name].as_str()
}
