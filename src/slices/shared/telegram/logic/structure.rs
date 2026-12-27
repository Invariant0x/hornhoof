//! The Centre of communication in Telegram: a topic per group in the common chat and a topic per agent in each
//! linked person's private chat with the bot. The owner makes the group and adds the bot; the rest is made
//! here by itself, and what appears later is added by the worker.

use super::bot::{BotApi, BotError};
use super::engine::{Engine, GENERAL, INBOX, in_chat, items};
use super::model::{Link, Outgoing};
use app_core::relay::{self, LOUNGE};
use app_platform::ports::company::principal;
use axum::http::Method;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::atomic::Ordering,
};

/// The one supergroup of the move: one with topics the owner added the bot to and it manages the topics of. The one already used comes first.
async fn supergroup(
    engine: &Engine,
    api: &dyn BotApi,
    bot_id: i64,
    owner_telegram: i64,
) -> Result<String, &'static str> {
    let mut groups: Vec<(String, bool, bool)> = engine
        .read(|s| {
            let groups = s.groups.iter();
            groups
                .map(|(c, g)| {
                    let theirs = g.added_by == Some(owner_telegram);
                    (c.clone(), g.topics.is_empty(), theirs)
                })
                .collect()
        })
        .map_err(|_| "storage_unavailable")?;
    groups.sort_by_key(|(_, unused, _)| *unused);
    let mut reason = "no_supergroup";
    for (chat, _, theirs) in groups {
        // A group the bot was put into by somebody else is theirs to read: it gets nothing.
        if !theirs {
            // It does not hide what the owner's own group lacks.
            if reason == "no_supergroup" {
                reason = "not_added_by_owner";
            }
            continue;
        }
        let Ok(chat_id) = chat.parse::<i64>() else {
            continue;
        };
        let info = match api.call("getChat", json!({ "chat_id": chat_id })).await {
            Ok(info) => info,
            // A group the bot was taken out of while it was away does not stand in the way of the others.
            Err(e) if matches!(e.code, Some(400 | 403)) => continue,
            Err(_) => return Err("telegram_unreachable"),
        };
        if info["type"] != "supergroup" || info["is_forum"].as_bool() != Some(true) {
            reason = "not_forum";
            continue;
        }
        let params = json!({ "chat_id": chat_id, "user_id": bot_id });
        let me = api
            .call("getChatMember", params)
            .await
            .map_err(|_| "telegram_unreachable")?;
        if me["status"] != "administrator" {
            reason = "bot_not_admin";
            continue;
        }
        if me["can_manage_topics"].as_bool() != Some(true) {
            reason = "no_topic_rights";
            continue;
        }
        return Ok(chat);
    }
    Err(reason)
}

/// The groups of the Centre of communication as the inbox lists them to the owner: (conversation, name).
async fn groups(
    engine: &Engine,
    member: &str,
    link: &Link,
) -> Result<Vec<(String, String)>, &'static str> {
    const UNKNOWN: &str = "membership_unavailable";
    let company = engine.company().ok_or(UNKNOWN)?;
    let person = engine.person(member).ok_or(UNKNOWN)?;
    let principal = principal(member, &link.name, person.owner);
    let answer = company
        .ask(principal, INBOX, Method::GET, "groups".into(), None)
        .await;
    let Ok((200, answer)) = answer else {
        return Err(UNKNOWN);
    };
    let groups = answer["groups"].as_array().into_iter().flatten();
    Ok(groups
        .filter_map(|g| {
            Some((
                format!("group:{}", g["id"].as_str()?),
                g["name"].as_str()?.to_owned(),
            ))
        })
        .collect())
}

/// Topics of the private chat, one per agent the person may write to.
async fn private_topics(
    engine: &Engine,
    api: &dyn BotApi,
    bot_id: i64,
    member: &str,
    link: &Link,
) -> Result<(), &'static str> {
    let active = engine.person(member).is_some_and(|p| p.active);
    let Some(reachable) = engine.reachable(member).filter(|_| active) else {
        return Ok(());
    };
    for agent in reachable {
        // A topic whose creation got no answer may exist already: it is made again (K9).
        let missing = engine
            .read(|s| {
                s.links.get(member).is_some_and(|l| {
                    l.telegram_id == link.telegram_id && !l.topics.contains_key(&agent.id)
                })
            })
            .map_err(|_| "storage_unavailable")?;
        if !missing {
            continue;
        }
        if !engine.goes_on(bot_id) {
            break;
        }
        // The role is kept in the captain's language already.
        let name = match agent.role.as_str() {
            "" => agent.name.clone(),
            role => format!("{} · {role}", agent.name),
        };
        let name: String = name.chars().take(128).collect();
        let created = api
            .call(
                "createForumTopic",
                json!({ "chat_id": link.telegram_id, "name": name }),
            )
            .await;
        // A person who blocked the bot does not hold up the others.
        let refused = created.as_ref().is_err_and(|e| e.code.is_some());
        let thread = created.ok().and_then(|r| r["message_thread_id"].as_i64());
        if let Some(thread) = thread {
            engine
                .change(|s| {
                    // Another bot, or another account of the person, has other chats.
                    let same_bot = s.is_bot(bot_id);
                    let linked = s.links.get_mut(member);
                    let linked = linked.filter(|l| same_bot && l.telegram_id == link.telegram_id);
                    if let Some(l) = linked {
                        l.topics.insert(agent.id.clone(), thread);
                    }
                })
                .map_err(|_| "storage_unavailable")?;
        }
        if thread.is_none() && !refused {
            return Err("telegram_unreachable");
        }
    }
    Ok(())
}

/// Why a topic of the group could not be made, as the owner can act on it.
fn topic_refused(error: &BotError) -> &'static str {
    if error.code == Some(429) {
        "rate_limited"
    } else if error.permanent() {
        "no_topic_rights"
    } else {
        "telegram_unreachable"
    }
}

/// Brings Telegram to what the Centre of communication holds now. What is there already is left as it is; the
/// error says what is lacking.
pub(super) async fn bring(engine: &Engine) -> Result<(), &'static str> {
    let _setup = engine.setup.lock().await;
    let api = engine.api().ok_or("no_bot")?;
    let (bot_id, links) = engine
        .read(|s| (s.bot.as_ref().map(|b| b.id), s.links.clone()))
        .map_err(|_| "storage_unavailable")?;
    let bot_id = bot_id.ok_or("no_bot")?;
    turn_out(engine, api.as_ref(), bot_id, &links).await;
    engine.ask_about_groups(&links);
    let common = common_chat(engine, api.as_ref(), bot_id, &links).await;
    // A private chat needs no group: its topics are made whatever the group lacks.
    if !links.is_empty() && engine.goes_on(bot_id) {
        let me = api
            .call("getMe", json!({}))
            .await
            .map_err(|_| "telegram_unreachable")?;
        // The topics of private chats are a setting of the bot, which it turns on itself.
        if me["has_topics_enabled"].as_bool() != Some(true) {
            api.call("setMySettings", json!({ "has_topics_enabled": true }))
                .await
                .map_err(|_| "private_topics_off")?;
        }
        for (member, link) in &links {
            private_topics(engine, api.as_ref(), bot_id, member, link).await?;
        }
    }
    common
}

/// Takes who left the project out of the groups with our topics, as Slack's channels do. Who could not be
/// taken out is kept by name for the owner and tried again the next time.
async fn turn_out(engine: &Engine, api: &dyn BotApi, bot_id: i64, links: &BTreeMap<String, Link>) {
    let Ok(chats) = engine.read(|s| {
        let ours = s.groups.iter().filter(|(_, g)| !g.topics.is_empty());
        ours.filter_map(|(c, g)| Some((c.parse::<i64>().ok()?, g.added_by)))
            .collect::<Vec<_>>()
    }) else {
        return;
    };
    let prev_still: BTreeSet<String> = engine
        .still_in
        .lock()
        .map(|s| s.iter().cloned().collect())
        .unwrap_or_default();
    let mut stay = Vec::new();
    let mark = |member: &str, out: bool, telegram_id: i64| {
        let _ = engine.change(|s| {
            if s.is_bot(bot_id)
                && let Some(l) = s.links.get_mut(member)
                && l.telegram_id == telegram_id
            {
                l.out = out;
            }
        });
    };
    for (member, link) in links {
        let Some(person) = engine.person(member) else {
            if prev_still.contains(&link.name) {
                stay.push(link.name.clone());
            }
            continue;
        };
        if person.active {
            // Back in the project: leaving again takes them out again.
            if link.out {
                mark(member, false, link.telegram_id);
            }
            continue;
        }
        if person.owner || link.out || chats.is_empty() {
            continue;
        }
        // Broken off, the list of who is still in stays as it was.
        if !engine.goes_on(bot_id) {
            return;
        }
        let (mut out, mut refused) = (true, false);
        for (chat, added_by) in &chats {
            if *added_by == Some(link.telegram_id) {
                out = false;
                refused = true;
                continue;
            }
            if let Err(error) = remove(api, *chat, link.telegram_id).await {
                out = false;
                refused |= error.permanent() || prev_still.contains(&link.name);
            }
        }
        if refused {
            stay.push(link.name.clone());
        }
        if out {
            mark(member, true, link.telegram_id);
        }
    }
    if let Ok(mut still_in) = engine.still_in.lock() {
        *still_in = stay;
    }
}

/// Removes without a lasting ban: unbanned at once, so that they can be invited again.
async fn remove(api: &dyn BotApi, chat: i64, user: i64) -> Result<(), BotError> {
    let who = json!({ "chat_id": chat, "user_id": user });
    let member = api.call("getChatMember", who.clone()).await?;
    if in_chat(&member) {
        api.call("banChatMember", who).await?;
    } else if member["status"] != "kicked" {
        return Ok(());
    }
    let params = json!({ "chat_id": chat, "user_id": user, "only_if_banned": true });
    api.call("unbanChatMember", params).await?;
    Ok(())
}

/// A topic per group in the supergroup of the owner; the lounge is its General.
async fn common_chat(
    engine: &Engine,
    api: &dyn BotApi,
    bot_id: i64,
    links: &BTreeMap<String, Link>,
) -> Result<(), &'static str> {
    let (owner, mine) = links
        .iter()
        .find(|(m, l)| engine.person(m).map_or(l.owner, |p| p.active && p.owner))
        .ok_or("not_linked")?;
    let chat = supergroup(engine, api, bot_id, mine.telegram_id).await?;
    // A conversation has one place: a supergroup used before gets nothing more.
    engine
        .change(|s| {
            // Who was taken out was taken out of the former group: a group that has no topics yet is another one.
            if s.groups.get(&chat).is_some_and(|g| g.topics.is_empty()) {
                for link in s.links.values_mut() {
                    link.out = false;
                }
            }
            let earlier: Vec<String> = s
                .groups
                .iter()
                .filter(|(c, g)| **c != chat && !g.topics.is_empty())
                .map(|(c, _)| c.clone())
                .collect();
            for other in earlier {
                s.close_group(&other);
                if let Some(g) = s.groups.get_mut(&other) {
                    g.topics.clear();
                }
            }
        })
        .map_err(|_| "storage_unavailable")?;
    let chat_id: i64 = chat.parse().map_err(|_| "storage_unavailable")?;
    let listed = groups(engine, owner, mine).await?;
    // A conversation that is gone gets no new topic in place of a lost one: what waited for it is dropped,
    // or it would hold the whole group.
    engine
        .change(|s| {
            let Some(g) = s.groups.get_mut(&chat) else {
                return;
            };
            let gone: Vec<String> = g
                .topics
                .keys()
                .filter(|c| !listed.iter().any(|(l, _)| l == *c))
                .cloned()
                .collect();
            for conversation in gone {
                g.topics.remove(&conversation);
                g.blocked = None;
                s.outgoing
                    .retain(|o| o.chat_id != chat_id || o.conversation != conversation);
                s.carried.remove(&format!("{chat}/{conversation}"));
            }
        })
        .map_err(|_| "storage_unavailable")?;
    for (conversation, name) in listed {
        if !engine.goes_on(bot_id) {
            break;
        }
        let missing = engine
            .change(|s| {
                let Some(g) = s.groups.get_mut(&chat) else {
                    return false;
                };
                let topic = g.topics.entry(conversation.clone()).or_default();
                topic.thread_id.is_none()
            })
            .map_err(|_| "storage_unavailable")?;
        if !missing {
            continue;
        }
        let mut name: String = name.chars().take(128).collect();
        if name.trim().is_empty() {
            name = conversation.trim_start_matches("group:").to_owned();
        }
        if conversation == LOUNGE {
            name = app_platform::words::said(&name, &engine.tongue(), &[]);
        }
        let params = json!({ "chat_id": chat_id, "name": name });
        let thread = if conversation == LOUNGE {
            // Only its name: a General that keeps the old one carries the talk all the same.
            let _ = api.call("editGeneralForumTopic", params).await;
            GENERAL
        } else {
            let made = api
                .call("createForumTopic", params)
                .await
                .map_err(|e| topic_refused(&e))?;
            made["message_thread_id"]
                .as_i64()
                .ok_or("telegram_unreachable")?
        };
        engine
            .change(|s| {
                let Some(g) = s.groups.get_mut(&chat) else {
                    return;
                };
                if let Some(t) = g.topics.get_mut(&conversation) {
                    t.thread_id = Some(thread);
                    // A topic just made gets the last lines of its group, once. The lounge starts empty: its
                    // history is the ship's own working talk.
                    t.after = None;
                    t.feed_started = conversation != LOUNGE;
                }
                g.blocked = None;
                s.carried.remove(&format!("{chat}/{conversation}"));
            })
            .map_err(|_| "storage_unavailable")?;
    }
    Ok(())
}

impl Engine {
    /// Once a minute, and at once when the bot meets a person or comes into a group: a new group, agent or
    /// person appears in Telegram by itself.
    pub(super) async fn keep_up(&self) {
        let now = self.now();
        if self.api().is_none() || now.saturating_sub(self.brought.load(Ordering::Relaxed)) < 60_000
        {
            return;
        }
        self.brought.store(now, Ordering::Relaxed);
        let Ok(Some(bot_id)) = self.read(|s| s.bot.as_ref().map(|b| b.id)) else {
            return;
        };
        let result = bring(self).await;
        // A walk broken off does not know what is lacking.
        if self.goes_on(bot_id) {
            self.note_lacking(result);
        }
    }

    pub(super) fn note_lacking(&self, result: Result<(), &'static str>) {
        if let Ok(mut lacking) = self.lacking.lock() {
            *lacking = result.err();
        }
    }

    /// What was said in the app in a person's own dialogue with an agent goes into the topic of that agent.
    pub(super) async fn personal_once(&self, company: &dyn super::engine::Company) {
        if self.status() == "token_revoked" {
            return;
        }
        let Some(token) = self.keep().token() else {
            return;
        };
        let Ok((Some(bot_id), links)) =
            self.read(|s| (s.bot.as_ref().map(|b| b.id), s.links.clone()))
        else {
            return;
        };
        if !relay::own_due(&self.heard_at, self.now()) {
            return;
        }
        let Some(agents) = self.directory_agents() else {
            return;
        };
        for (member, link) in links {
            let Some(person) = self.person(&member).filter(|p| p.active) else {
                continue;
            };
            let held = self
                .read(|s| {
                    s.outgoing
                        .iter()
                        .filter(|o| o.chat_id == link.telegram_id)
                        .count()
                })
                .unwrap_or(usize::MAX);
            if held >= 100 {
                continue;
            }
            for agent in &agents {
                // The lines go into the topic of the agent: before it is made there is nowhere to put them.
                let Some(thread) = link.topics.get(&agent.id).copied() else {
                    continue;
                };
                if self.may_reach(&member, &agent.id) != Some(true) {
                    continue;
                }
                if !self.goes_on(bot_id) || !self.still_connected(&token) {
                    return;
                }
                let principal = principal(&member, &link.name, person.owner);
                let sub = format!("{}/recent", agent.id);
                let answer = company.ask(principal, INBOX, Method::GET, sub, None).await;
                let Ok((200, Value::Array(turns))) = answer else {
                    continue;
                };
                let known: Option<&BTreeSet<String>> = link.heard.get(&agent.id);
                let (seen, new) =
                    relay::own_lines(known, &turns, field, "telegram", &agent.name, &link.name);
                if known == Some(&seen) {
                    continue;
                }
                let _ = self.change(|s| {
                    // Asked for a bot that was since disconnected or replaced: its topic is not this one's.
                    let same_bot = self.still_connected(&token) && s.is_bot(bot_id);
                    let linked = s.links.get_mut(&member);
                    let linked = linked.filter(|l| {
                        same_bot
                            && l.telegram_id == link.telegram_id
                            && l.topics.get(&agent.id) == Some(&thread)
                    });
                    let Some(l) = linked else {
                        return;
                    };
                    l.heard.insert(agent.id.clone(), seen);
                    for line in new {
                        let role = if line.who == agent.name {
                            agent.role.as_str()
                        } else {
                            ""
                        };
                        let item = Outgoing {
                            id: format!("own-{member}-{}", line.name),
                            member_id: Some(member.clone()),
                            agent_id: Some(agent.id.clone()),
                            conversation: format!("direct:{}", agent.id),
                            chat_id: link.telegram_id,
                            thread_id: Some(thread),
                            ..Default::default()
                        };
                        s.outgoing.extend(items(item, &line.who, role, &line.text));
                    }
                });
            }
        }
    }
}

fn field<'a>(turn: &'a Value, name: &str) -> Option<&'a str> {
    turn[name].as_str()
}
