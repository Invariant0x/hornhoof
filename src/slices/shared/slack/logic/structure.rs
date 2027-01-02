//! The Centre of communication moved to Slack by one action of the owner: a private channel per group and the
//! thread of each agent in a person's own direct channel. What appears later is added by the loop.

use super::engine::{Engine, INBOX, Refusal};
use super::model::{self, Link};
use super::manage::SlackError;
use super::{Answer, Failure, storage};
use app_core::access::Access;
use app_core::relay::LOUNGE;
use app_platform::{
    access::captain,
    errors::{body, coded},
    ports::company::principal,
};
use axum::{
    Extension, Json,
    extract::{State, rejection::JsonRejection},
    http::Method,
    http::StatusCode,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, atomic::Ordering},
};

/// The Slack name of a group's channel: lowercase letters, digits, `-` and `_`, at most 80.
fn channel_name(name: &str, conversation: &str) -> String {
    let kept = |c: char| {
        if c.is_alphanumeric() || c == '_' {
            c
        } else {
            '-'
        }
    };
    let slug: String = name.to_lowercase().chars().map(kept).take(80).collect();
    let slug = slug.trim_matches('-');
    if slug.is_empty() {
        conversation.trim_start_matches("group:").to_owned()
    } else {
        slug.to_owned()
    }
}

/// Whose state this is: the workspace and since when. A new token for the same workspace keeps both and the
/// state with them; another workspace or a disconnect does not.
pub(super) type Connection = Option<(String, u64)>;

pub(super) fn connection(s: &model::State) -> Connection {
    let app = s.app.as_ref()?;
    Some((app.team_id.clone(), app.connected_at))
}

/// A move to Slack, or a walk over everybody, takes long. Nothing more of it is begun while the company is paused or once the state is
/// not the one it was `started` on, and what Slack answers then is not kept.
pub(super) fn goes_on(engine: &Engine, started: &Connection) -> bool {
    !(engine.paused)() && engine.read(connection).is_ok_and(|now| now == *started)
}

impl Engine {
    /// Keeps what Slack answered only while the state is still the one it was asked by.
    pub(super) fn change_on<T: Default>(
        &self,
        started: &Connection,
        f: impl FnOnce(&mut model::State) -> T,
    ) -> Result<T, ()> {
        self.change(|s| {
            if connection(s) == *started {
                f(s)
            } else {
                T::default()
            }
        })
    }
}

/// The private channel of one group, our own and kept by its id: the one already made, else a new one. Only a
/// channel that is gone is replaced; one that Slack refused something in stays ours.
/// A channel of somebody else is never taken over by its name. The second answer is whether it was made now.
async fn channel(
    engine: &Engine,
    started: &Connection,
    conversation: &str,
    name: &str,
) -> Result<(String, bool), SlackError> {
    let gone = |code: &String| {
        SlackError {
            error: Some(code.clone()),
            retry_after: None,
        }
        .channel_gone()
    };
    let bound = engine
        .read(|s| {
            let mut channels = s.channels.iter();
            channels
                .find(|(_, c)| {
                    c.conversation.as_deref() == Some(conversation)
                        && !c.blocked.as_ref().is_some_and(gone)
                })
                .map(|(id, _)| id.clone())
        })
        .map_err(|_| SlackError::unreachable())?;
    if let Some(id) = bound {
        return Ok((id, false));
    }
    let create = |name: String| engine.slack("create_private_channel", json!({ "name": name }));
    let mut slug = channel_name(name, conversation);
    let mut made = create(slug.clone()).await;
    let taken = |made: &Result<Value, SlackError>| {
        made.as_ref()
            .is_err_and(|e| e.error.as_deref() == Some("name_taken"))
    };
    // A taken name gets the short number of the department.
    if taken(&made) {
        let short: String = channel_name("", conversation).chars().take(6).collect();
        slug = format!("{}-{short}", slug.chars().take(73).collect::<String>());
        made = create(slug.clone()).await;
    }
    // Archived channels hold their names, so both may be held: the seconds make one nobody has.
    if taken(&made) {
        let seconds = engine.now() / 1000;
        slug = format!("{}-{seconds}", slug.chars().take(68).collect::<String>());
        made = create(slug.clone()).await;
    }
    let id = made?["channel"]
        .as_str()
        .ok_or_else(SlackError::unreachable)?
        .to_owned();
    let kept = engine
        .change_on(started, |s| {
            // The shared room made anew goes on from where it stood: it starts empty only the first time.
            let mut former = s.channels.values();
            let former = former.find(|c| c.conversation.as_deref() == Some(conversation));
            let after = former.and_then(|c| c.after).filter(|_| conversation == LOUNGE);
            s.channels
                .retain(|_, c| c.conversation.as_deref() != Some(conversation));
            let c = s.channels.entry(id.clone()).or_default();
            c.after = after;
            c.name = slug.clone();
            c.conversation = Some(conversation.to_owned());
            true
        })
        .map_err(|_| SlackError::unreachable())?;
    // Made in a workspace that was left: nobody is invited to it.
    if !kept {
        return Err(SlackError::unreachable());
    }
    Ok((id, true))
}

/// The groups of the Centre of each linked person, as the inbox lists them to that very person.
pub(super) struct Seen {
    /// The Slack id of a linked person and their groups as (conversation, name).
    people: Vec<(String, Vec<(String, String)>)>,
}

impl Seen {
    /// Who may read the conversation on the ship.
    pub(super) fn allowed(&self, conversation: &str) -> BTreeSet<String> {
        let sees = self
            .people
            .iter()
            .filter(|(_, groups)| groups.iter().any(|(c, _)| c == conversation));
        sees.map(|(slack, _)| slack.clone()).collect()
    }

    fn conversations(&self) -> BTreeMap<String, String> {
        self.people
            .iter()
            .flat_map(|(_, groups)| groups.clone())
            .collect()
    }
}

/// Asked afresh: a person whose access ended sees nothing, and a question without an answer changes nothing.
pub(super) async fn seen(engine: &Engine) -> Result<Seen, SlackError> {
    let links = engine
        .read(|s| s.links.clone())
        .map_err(|_| SlackError::unreachable())?;
    let company = engine.company().ok_or_else(SlackError::unreachable)?;
    let mut people = Vec::new();
    for (member, link) in links {
        let person = engine.person(&member).ok_or_else(SlackError::unreachable)?;
        let mut groups = Vec::new();
        if person.active {
            let principal = principal(&member, &link.name, person.owner);
            let answer = company
                .ask(principal, INBOX, Method::GET, "groups".into(), None)
                .await;
            let Ok((200, answer)) = answer else {
                return Err(SlackError::unreachable());
            };
            for group in answer["groups"].as_array().into_iter().flatten() {
                if let (Some(id), Some(name)) = (group["id"].as_str(), group["name"].as_str()) {
                    groups.push((format!("group:{id}"), name.to_owned()));
                }
            }
        }
        people.push((link.slack_id, groups));
    }
    Ok(Seen { people })
}

/// Makes the channel hold exactly the linked people who may read the conversation on the ship: they are
/// invited, everyone else is removed. When membership cannot say, nothing is changed and it is an error.
/// Nobody is invited while the company is paused or once the state is not the one of `started`: the channel
/// is then not admitted, and is looked at again.
/// Gives back whom Slack refused to invite, as (Slack id, its code).
pub(super) async fn admit(
    engine: &Engine,
    started: &Connection,
    channel: &str,
    conversation: &str,
) -> Result<Vec<(String, String)>, SlackError> {
    let bot = engine
        .read(|s| s.app.as_ref().map(|a| a.bot_user_id.clone()))
        .map_err(|_| SlackError::unreachable())?
        .unwrap_or_default();
    let allowed = seen(engine).await?.allowed(conversation);
    let listed = engine.slack("members", json!({ "channel": channel })).await?;
    let members = listed["members"].as_array().into_iter().flatten();
    let members: BTreeSet<String> = members
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    for user in members.difference(&allowed).filter(|id| **id != bot) {
        let params = json!({ "channel": channel, "user": user });
        if let Err(e) = engine.slack("kick", params).await
            && !e.is(&["not_in_channel", "user_not_in_channel"])
        {
            return Err(e);
        }
    }
    // An invitation only adds a reader: one Slack refuses (a removed or guest user) holds nothing up.
    let mut refused = Vec::new();
    for user in allowed.difference(&members) {
        if !goes_on(engine, started) {
            return Ok(refused);
        }
        let params = json!({ "channel": channel, "user": user });
        if let Err(e) = engine.slack("invite", params).await {
            // A limit or no answer is no refusal of this person: the channel stays not admitted and is tried again.
            if !e.permanent() {
                return Err(e);
            }
            // Slack archives a private channel no person is left in: it is gone, and the next look makes
            // another.
            if e.error.as_deref() == Some("is_archived") {
                let blocked = engine.change_on(started, |s| s.block(channel, "is_archived"));
                blocked.map_err(|_| SlackError::unreachable())?;
                return Err(e);
            }
            if let Some(code) = e.error
                && code != "already_in_channel"
                && code != "cant_invite_self"
            {
                refused.push((user.clone(), code));
            }
        }
    }
    engine.admitted(channel, allowed);
    Ok(refused)
}

/// Every group channel is brought to the rights on the ship: at once when a person is unlinked or revoked.
pub(super) async fn admit_all(engine: &Engine) {
    let bound = engine.read(|s| {
        let channels = s.channels.iter();
        channels
            .filter_map(|(id, c)| Some((id.clone(), c.conversation.clone()?)))
            .collect::<Vec<_>>()
    });
    if engine.connection().is_none() {
        return;
    }
    let started = engine.read(connection).ok().flatten();
    for (id, conversation) in bound.unwrap_or_default() {
        // A look that fails changes nothing: the next one, or the next line into the channel, does it.
        let _ = admit(engine, &started, &id, &conversation).await;
    }
}

/// One thread per agent the person may write to, in their own direct channel with the bot: the bot posts a
/// root message per agent and replies to it go to that agent.
async fn threads(
    engine: &Engine,
    started: &Connection,
    member: &str,
    link: &Link,
) -> Result<(), SlackError> {
    let active = engine.person(member).is_some_and(|p| p.active);
    let Some(reach) = engine.directory.reachable(member).filter(|_| active) else {
        return Ok(());
    };
    for (agent, name) in &reach.agents {
        let has = engine
            .read(|s| {
                s.links
                    .get(member)
                    .is_some_and(|l| l.slack_id == link.slack_id && l.threads.contains_key(agent))
            })
            .map_err(|_| SlackError::unreachable())?;
        if has {
            continue;
        }
        if !goes_on(engine, started) {
            return Ok(());
        }
        let root = json!({ "channel": link.dm, "text": name });
        let posted = engine.slack("start_thread", root).await;
        let posted = match posted {
            // A person the bot cannot write to does not hold up the others.
            Err(e) if e.channel_gone() => return Ok(()),
            posted => posted?,
        };
        let Some(ts) = posted["thread_ts"].as_str().map(str::to_owned) else {
            return Err(SlackError::unreachable());
        };
        engine
            .change_on(started, |s| {
                if let Some(l) = s
                    .links
                    .get_mut(member)
                    .filter(|l| l.slack_id == link.slack_id)
                {
                    l.threads.insert(agent.clone(), ts.clone());
                }
            })
            .map_err(|_| SlackError::unreachable())?;
        // Lines that cannot go now are not tried again: the thread is there for what comes.
        let _ = engine.begin_thread(member, agent).await;
    }
    Ok(())
}

/// The code of a failure as the owner's panel explains it.
fn reason(error: &SlackError) -> String {
    if error.app_refused() {
        "app_refused".into()
    } else if error.rate_limited() {
        "rate_limited".into()
    } else {
        let code = error.error.clone();
        code.unwrap_or_else(|| "slack_unreachable".into())
    }
}

/// Brings Slack to what the Centre of communication holds now: a channel for every group a linked person sees,
/// with exactly its readers, and a thread for every agent of each person. What is there already is left as it
/// is. What Slack refuses for one group or person holds up none of the others, only a limit or a refused app
/// stops at once; what was refused is kept by name and tried again the next time.
async fn bring(engine: &Engine) {
    // Taken before the wait below.
    let started = engine.read(connection).ok().flatten();
    let _setup = engine.setup.lock().await;
    // A refused invitation stays on the list until its channel is admitted again, however far a round gets.
    let mut invitations: Vec<Refusal> = engine.refused.lock().map_or_else(
        |_| Vec::new(),
        |r| r.iter().filter(|r| r.channel.is_some()).cloned().collect(),
    );
    let mut refused = Vec::new();
    let _ = attempt(engine, &started, &mut refused, &mut invitations).await;
    refused.extend(invitations);
    let same = engine.read(connection).is_ok_and(|now| now == started);
    if let Some(mut kept) = engine.refused.lock().ok().filter(|_| same) {
        *kept = refused;
    }
}

async fn attempt(
    engine: &Engine,
    started: &Connection,
    refused: &mut Vec<Refusal>,
    invitations: &mut Vec<Refusal>,
) -> Result<(), ()> {
    let again: BTreeSet<String> = invitations
        .iter()
        .filter_map(|r| r.channel.clone())
        .collect();
    let links = engine.read(|s| s.links.clone())?;
    // Keeps a failure by name; an error means that nothing further is worth asking now.
    let hold = |refused: &mut Vec<Refusal>, name: &str, result: Result<(), SlackError>| {
        let Err(e) = result else { return Ok(()) };
        refused.push(Refusal {
            name: name.to_owned(),
            reason: reason(&e),
            channel: None,
        });
        if e.rate_limited() || e.app_refused() {
            Err(())
        } else {
            Ok(())
        }
    };
    let seen = match seen(engine).await {
        Ok(seen) => seen,
        Err(_) => {
            refused.push(Refusal {
                name: String::new(),
                reason: "membership_unavailable".into(),
                channel: None,
            });
            return Ok(());
        }
    };
    // A group that is gone takes its refusals with it.
    let groups = seen.conversations();
    let channels = engine.read(|s| s.channels.clone())?;
    invitations.retain(|r| {
        let channel = r.channel.as_ref().and_then(|id| channels.get(id));
        channel
            .and_then(|c| c.conversation.as_ref())
            .is_some_and(|c| groups.contains_key(c))
    });
    for (conversation, name) in groups {
        if !goes_on(engine, started) {
            return Err(());
        }
        let group = async {
            let (id, new) = channel(engine, started, &conversation, &name).await?;
            // A blocked channel is tried again: admitted, it is looked after once more.
            let blocked = channels.get(&id).is_some_and(|c| c.blocked.is_some());
            if new
                || blocked
                || again.contains(&id)
                || !engine.holds(&id, &seen.allowed(&conversation))
            {
                let turned_down = admit(engine, started, &id, &conversation).await?;
                Ok((Some(turned_down), id))
            } else {
                Ok((None, id))
            }
        };
        match group.await {
            Ok((None, _)) => {}
            Ok((Some(turned_down), id)) => {
                engine.change_on(started, |s| {
                    if let Some(c) = s.channels.get_mut(&id) {
                        c.blocked = None;
                    }
                })?;
                invitations.retain(|r| r.channel.as_ref() != Some(&id));
                for (user, code) in turned_down {
                    let link = links.values().find(|l| l.slack_id == user);
                    refused.push(Refusal {
                        name: link.map_or(user, |l| l.name.clone()),
                        reason: code,
                        channel: Some(id.clone()),
                    });
                }
            }
            Err(e) => hold(refused, &name, Err(e))?,
        }
    }
    for (member, link) in &links {
        let result = threads(engine, started, member, link).await;
        hold(refused, &link.name, result)?;
    }
    Ok(())
}

/// Once a minute after the move: a new group, agent or person appears in Slack by itself. Not while the company
/// is paused; who lost the right to read is still removed by the look of the loop.
pub(super) async fn keep_up(engine: &Engine) {
    let now = engine.now();
    if (engine.paused)()
        || !engine.read(|s| s.consent.send).unwrap_or(false)
        || now.saturating_sub(engine.brought.load(Ordering::Relaxed)) < 60_000
    {
        return;
    }
    engine.brought.store(now, Ordering::Relaxed);
    bring(engine).await;
}

#[derive(Deserialize)]
pub(super) struct Press {
    /// The language of the screen the button was pressed on.
    language: String,
}

/// «Move to Slack»: pressing it is the owner's consent to send, from now on for everything in the Centre.
pub(super) async fn repeat(
    State(engine): State<Arc<Engine>>,
    access: Option<Extension<Access>>,
    input: Result<Json<Press>, JsonRejection>,
) -> Answer {
    captain(access)?;
    move_to_slack(&engine, body(input)?.language).await?;
    Ok(Json(json!({})))
}

pub(super) async fn move_to_slack(engine: &Arc<Engine>, language: String) -> Result<(), Failure> {
    if (engine.paused)() {
        return Err(coded(StatusCode::LOCKED, "paused"));
    }
    if engine.connection().is_none() {
        return Err(coded(StatusCode::CONFLICT, "no_app"));
    }
    engine
        .change(|s| {
            s.consent.send = true;
            if ["en", "ru", "pt-BR"].contains(&language.as_str()) {
                s.language = language;
            }
        })
        .map_err(|_| storage())?;
    bring(engine).await;
    engine.stirred.notify_one();
    Ok(())
}
