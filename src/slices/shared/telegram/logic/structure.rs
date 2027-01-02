//! The Centre of communication in Telegram: a topic per agent and per group in each linked person's private chat
//! with the bot; the groups stand in the common chat instead, where the owner made one and added the bot. The rest is made here by
//! itself, and what appears later is added by the worker.

use super::bot::BotError;
use super::engine::{Engine, GENERAL, in_chat};
use super::model::Link;
use app_core::relay::LOUNGE;
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::atomic::Ordering,
};

/// The one supergroup of the move: one with topics the owner added the bot to and it manages the topics of. The one already used comes first.
async fn supergroup(
    engine: &Engine,
    bot_id: i64,
    owner_telegram: i64,
) -> Result<Option<String>, &'static str> {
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
    // No group at all is nothing lacking: the private chats hold everything.
    let mut reason = None;
    for (chat, _, theirs) in groups {
        // A group the bot was put into by somebody else is theirs to read: it gets nothing.
        if !theirs {
            // It does not hide what the owner's own group lacks.
            reason = reason.or(Some("not_added_by_owner"));
            continue;
        }
        let Ok(chat_id) = chat.parse::<i64>() else {
            continue;
        };
        let info = match engine.bot("get_chat", json!({ "chat_id": chat_id })).await {
            Ok(info) => info,
            // A group the bot was taken out of while it was away does not stand in the way of the others.
            Err(e) if matches!(e.code, Some(400 | 403)) => continue,
            Err(_) => return Err("telegram_unreachable"),
        };
        if info["type"] != "supergroup" || info["is_forum"].as_bool() != Some(true) {
            reason = Some("not_forum");
            continue;
        }
        let params = json!({ "chat_id": chat_id, "user_id": bot_id });
        let me = engine
            .bot("get_chat_member", params)
            .await
            .map_err(|_| "telegram_unreachable")?;
        if me["status"] != "administrator" {
            reason = Some("bot_not_admin");
            continue;
        }
        if me["can_manage_topics"].as_bool() != Some(true) {
            reason = Some("no_topic_rights");
            continue;
        }
        return Ok(Some(chat));
    }
    reason.map_or(Ok(None), Err)
}

/// The groups of the Centre of communication as the inbox lists them to the owner: (conversation, name).
async fn groups(
    engine: &Engine,
    member: &str,
    link: &Link,
) -> Result<Vec<(String, String)>, &'static str> {
    let answer = engine
        .chat()
        .asked(member, &link.name, "groups".into())
        .await
        .ok_or("membership_unavailable")?;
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

/// The name of a group's topic: as the ship shows it.
fn group_name(engine: &Engine, conversation: &str, name: &str) -> String {
    let mut name: String = name.chars().take(128).collect();
    if name.trim().is_empty() {
        name = conversation.trim_start_matches("group:").to_owned();
    }
    if conversation == LOUNGE {
        name = app_platform::words::said(&name, &engine.tongue(), &[]);
    }
    name
}

/// Topics of the private chat: one per group the person sees, unless the common chat holds the groups, and one per
/// agent they may write to.
async fn private_topics(
    engine: &Engine,
    bot_id: i64,
    member: &str,
    link: &Link,
    common: bool,
) -> Result<(), &'static str> {
    let active = engine.person(member).is_some_and(|p| p.active);
    let Some(reachable) = engine.reachable(member).filter(|_| active) else {
        return Ok(());
    };
    // The lounge first, as the chat lists them. What cannot be listed now is made by the next walk.
    let seen = match common {
        true => Vec::new(),
        false => groups(engine, member, link).await.unwrap_or_default(),
    };
    let seen = seen.into_iter().map(|(conversation, name)| {
        let name = group_name(engine, &conversation, &name);
        (conversation, name)
    });
    // The role is kept in the captain's language already.
    let agents = reachable.into_iter().map(|agent| {
        let name = match agent.role.as_str() {
            "" => agent.name,
            role => format!("{} · {role}", agent.name),
        };
        (agent.id, name.chars().take(128).collect())
    });
    let wanted: Vec<(String, String)> = seen.chain(agents).collect();
    for (conversation, name) in wanted {
        // A topic whose creation got no answer may exist already: it is made again (K9).
        let missing = engine
            .read(|s| {
                s.links.get(member).is_some_and(|l| {
                    l.telegram_id == link.telegram_id && !l.topics.contains_key(&conversation)
                })
            })
            .map_err(|_| "storage_unavailable")?;
        if !missing {
            continue;
        }
        if !engine.goes_on(bot_id) {
            break;
        }
        let created = engine
            .bot(
                "create_forum_topic",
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
                        l.topics.insert(conversation.clone(), thread);
                        if conversation.starts_with("group:") {
                            l.unfilled.insert(conversation.clone());
                        }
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
    let (bot_id, links) = engine
        .read(|s| (s.bot.as_ref().map(|b| b.id), s.links.clone()))
        .map_err(|_| "storage_unavailable")?;
    let bot_id = bot_id.ok_or("no_bot")?;
    turn_out(engine, bot_id, &links).await;
    let common = common_chat(engine, bot_id, &links).await;
    // A private chat needs no group: its topics are made whatever the group lacks.
    if !links.is_empty() && engine.goes_on(bot_id) {
        let me = engine
            .bot("get_me", json!({}))
            .await
            .map_err(|_| "telegram_unreachable")?;
        // The topics of private chats are a setting of the bot, which it turns on itself. People make none: each
        // message outside them would become a new one.
        if me["has_topics_enabled"] != true || me["allows_users_to_create_topics"] == true {
            engine.bot("enable_private_topics", json!({}))
                .await
                .map_err(|_| "private_topics_off")?;
        }
        let in_use = engine.common_chat_in_use();
        for (member, link) in &links {
            private_topics(engine, bot_id, member, link, in_use).await?;
        }
    }
    common
}

/// Takes who left the project out of the groups with our topics, as Slack's channels do. Who could not be
/// taken out is kept by name for the owner and tried again the next time.
async fn turn_out(engine: &Engine, bot_id: i64, links: &BTreeMap<String, Link>) {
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
            if let Err(error) = remove(engine, *chat, link.telegram_id).await {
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

/// Removes without a lasting ban, so that they can be invited again.
async fn remove(engine: &Engine, chat: i64, user: i64) -> Result<(), BotError> {
    let who = json!({ "chat_id": chat, "user_id": user });
    let member = engine.bot("get_chat_member", who.clone()).await?;
    if in_chat(&member) {
        engine.bot("remove_chat_member", who).await?;
    }
    Ok(())
}

/// A topic per group in the supergroup of the owner; the lounge is its General.
async fn common_chat(
    engine: &Engine,
    bot_id: i64,
    links: &BTreeMap<String, Link>,
) -> Result<(), &'static str> {
    let (owner, mine) = engine.captain(links).ok_or("not_linked")?;
    let Some(chat) = supergroup(engine, bot_id, mine.telegram_id).await? else {
        return Ok(());
    };
    // A conversation has one place: a supergroup used before gets nothing more.
    engine
        .change(|s| {
            // Who was taken out was taken out of the former group: a group that has no topics yet is another one.
            if s.groups.get(&chat).is_some_and(|g| g.topics.is_empty()) {
                for link in s.links.values_mut() {
                    link.out = false;
                }
            }
            for (_, g) in s.groups.iter_mut().filter(|(c, _)| **c != chat) {
                g.topics.clear();
            }
        })
        .map_err(|_| "storage_unavailable")?;
    let chat_id: i64 = chat.parse().map_err(|_| "storage_unavailable")?;
    let listed = groups(engine, owner, mine).await?;
    // A conversation that is gone gets no new topic in place of a lost one.
    engine
        .change(|s| {
            let Some(g) = s.groups.get_mut(&chat) else {
                return;
            };
            g.topics
                .retain(|c, _| listed.iter().any(|(l, _)| l == c));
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
        let name = group_name(engine, &conversation, &name);
        let params = json!({ "chat_id": chat_id, "name": name });
        let thread = if conversation == LOUNGE {
            // Only its name: a General that keeps the old one carries the talk all the same.
            let _ = engine.bot("edit_general_forum_topic", params).await;
            GENERAL
        } else {
            let made = engine
                .bot("create_forum_topic", params)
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
                }
            })
            .map_err(|_| "storage_unavailable")?;
    }
    Ok(())
}

impl Engine {
    /// Whether the groups stand in a common supergroup, and so not in the private chats.
    pub(super) fn common_chat_in_use(&self) -> bool {
        self.read(|s| s.groups.values().any(|g| !g.topics.is_empty())) == Ok(true)
    }

    /// Once a minute, and at once when a nick is written or a bot is connected: a new group, agent or
    /// person appears in Telegram by itself. A pause holds it.
    pub(super) async fn keep_up(&self) {
        let _walk = self.walk.lock().await;
        let now = self.now();
        if (self.paused)() || now.saturating_sub(self.brought.load(Ordering::Relaxed)) < 60_000 {
            return;
        }
        let Some(bot_id) = self.connected_bot() else {
            return;
        };
        self.brought.store(now, Ordering::Relaxed);
        let result = bring(self).await;
        // A walk broken off does not know what is lacking.
        if self.goes_on(bot_id)
            && let Ok(mut lacking) = self.lacking.lock()
        {
            *lacking = result.err();
        }
        self.ask_captain(bot_id).await;
    }
}
