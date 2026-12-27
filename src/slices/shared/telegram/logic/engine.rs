//! The worker of shared/telegram: takes updates from Telegram, carries messages into the conversations of
//! the company and the answers back. State changes are made on a copy, saved, and only then kept in memory,
//! so a failed save changes nothing.

use super::bot::{BotApi, BotError, Bots, updates_params};
use super::content;
use super::model::{
    Awaiting, Group, Incoming, Kept, KeptWhat, Link, Outgoing, Person, State, request_id,
};
use app_core::access::Principal;
use app_core::relay::{self, LOUNGE};
use app_platform::operations::OperationError;
use app_platform::ports::company::{letter, principal};
use app_platform::ports::incoming::{
    self, Brought, Carry, File, MOST_FILE, Message, Miss, Receive,
};
use app_platform::ports::linking;
use axum::http::Method;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    future::Future,
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicU64, Ordering},
    },
};

pub(crate) use app_platform::ports::company::{Agent, Company, Directory};
#[cfg(test)]
pub(crate) use app_platform::ports::company::{Fut, Reach};

/// Where the state and the token are kept. The token is never in the state.
pub(crate) trait Keep: Send + Sync {
    fn load(&self) -> Result<State, ()>;
    fn save(&self, state: &State) -> Result<(), ()>;
    fn token(&self) -> Option<String>;
    fn set_token(&self, token: Option<&str>) -> Result<(), ()>;
}

pub(crate) struct Engine {
    keep: Arc<dyn Keep>,
    state: relay::Journal<State>,
    bots: Bots,
    directory: Arc<dyn Directory>,
    receive: Receive,
    carry: Carry,
    company: RwLock<Option<Arc<dyn Company>>>,
    clock: Arc<dyn Fn() -> u64 + Send + Sync>,
    paused: Arc<dyn Fn() -> bool + Send + Sync>,
    status: Mutex<&'static str>,
    /// Held through bot connect/disconnect so two changes never interleave.
    pub bot_change: tokio::sync::Mutex<()>,
    /// Held through a whole topics setup, Telegram calls included, so two of them never
    /// interleave (K8).
    pub setup: tokio::sync::Mutex<()>,
    /// Strangers already answered, by chat and account. Forgotten at a restart.
    answered: Mutex<BTreeSet<(i64, i64)>>,
    /// When each chat got its last messages: Telegram takes one a second, a group twenty a minute.
    paced: Mutex<BTreeMap<i64, VecDeque<u64>>>,
    /// When the structure was last brought to Telegram.
    pub brought: AtomicU64,
    /// When the own dialogues of the people in the app were last looked at.
    pub heard_at: AtomicU64,
    /// When «typing» was last sent.
    typed_at: AtomicU64,
    /// The topics of the group whose talk an agent has a turn for, as their feed last said.
    at_work: Mutex<Vec<(i64, i64)>>,
    /// What the move still lacks (a machine code), shown to the owner.
    pub lacking: Mutex<Option<&'static str>>,
    /// Who left the project and could not be taken out of the group, by name.
    pub still_in: Mutex<Vec<String>>,
}

pub(crate) struct Parts {
    pub keep: Arc<dyn Keep>,
    pub bots: Bots,
    pub directory: Arc<dyn Directory>,
    pub receive: Receive,
    pub carry: Carry,
    pub clock: Arc<dyn Fn() -> u64 + Send + Sync>,
    pub paused: Arc<dyn Fn() -> bool + Send + Sync>,
}

pub(super) const INBOX: &str = "shared/inbox";
/// The id of General, the topic of the ship's lounge, which every forum has. Telegram marks a message there with no topic and refuses a message
/// sent with this id.
pub(super) const GENERAL: i64 = 1;
/// What the Bot API takes of a photo and of any other file, in bytes.
const MOST_PHOTO: usize = 10_000_000;
const GROUP_RECHECK_MS: u64 = 30_000;
const PER_CHAT_MS: u64 = 1_000;
const GROUP_PER_MINUTE: usize = 20;
/// Telegram shows «typing» for about five seconds: it is said again before that.
const TYPING_MS: u64 = 4_000;
pub(crate) const POLL_TIMEOUT_S: u64 = 25;

impl Engine {
    pub fn new(parts: Parts) -> Result<Arc<Self>, ()> {
        let state = parts.keep.load()?;
        Ok(Arc::new(Self {
            keep: parts.keep,
            state: relay::Journal::new(state),
            bots: parts.bots,
            directory: parts.directory,
            receive: parts.receive,
            carry: parts.carry,
            company: RwLock::new(None),
            clock: parts.clock,
            paused: parts.paused,
            status: Mutex::new("idle"),
            bot_change: tokio::sync::Mutex::new(()),
            setup: tokio::sync::Mutex::new(()),
            answered: Mutex::default(),
            paced: Mutex::default(),
            brought: AtomicU64::new(0),
            heard_at: AtomicU64::new(0),
            typed_at: AtomicU64::new(0),
            at_work: Mutex::default(),
            lacking: Mutex::default(),
            still_in: Mutex::default(),
        }))
    }

    pub fn now(&self) -> u64 {
        (self.clock)()
    }

    /// The port to the other slices, given once at start; `false` when it was given already.
    pub fn attach(&self, company: Arc<dyn Company>) -> bool {
        match self.company.write() {
            Ok(mut slot) if slot.is_none() => {
                *slot = Some(company);
                true
            }
            _ => false,
        }
    }

    pub(super) fn company(&self) -> Option<Arc<dyn Company>> {
        self.company.read().ok().and_then(|c| c.clone())
    }

    pub fn status(&self) -> &'static str {
        self.status.lock().map(|s| *s).unwrap_or("idle")
    }

    pub fn set_status(&self, value: &'static str) {
        if let Ok(mut s) = self.status.lock() {
            *s = value;
        }
    }

    pub(super) fn reset_runtime(&self) {
        self.set_status("idle");
        self.brought.store(0, Ordering::Relaxed);
        self.heard_at.store(0, Ordering::Relaxed);
        self.typed_at.store(0, Ordering::Relaxed);
        if let Ok(mut lacking) = self.lacking.lock() {
            *lacking = None;
        }
        if let Ok(mut still_in) = self.still_in.lock() {
            still_in.clear();
        }
        if let Ok(mut answered) = self.answered.lock() {
            answered.clear();
        }
        if let Ok(mut at_work) = self.at_work.lock() {
            at_work.clear();
        }
        if let Ok(mut paced) = self.paced.lock() {
            paced.clear();
        }
    }

    pub fn read<T>(&self, f: impl FnOnce(&State) -> T) -> Result<T, ()> {
        self.state.read(f).map_err(|_| ())
    }

    /// Applies `f` to a copy, saves it, and keeps it only when the save succeeded (`relay::Journal`).
    pub fn change<T>(&self, f: impl FnOnce(&mut State) -> T) -> Result<T, ()> {
        self.state
            .change(|next| self.keep.save(next).is_ok(), f)
            .map_err(|_| ())
    }

    pub fn keep(&self) -> &dyn Keep {
        self.keep.as_ref()
    }

    pub fn api(&self) -> Option<Arc<dyn BotApi>> {
        let token = self.keep.token()?;
        self.read(|s| s.bot.is_some())
            .ok()?
            .then(|| (self.bots)(&token))
    }

    /// Whether the walk that brings Telegram up to date may start anything more: the company is not paused
    /// and the bot it began with is still connected.
    pub(super) fn goes_on(&self, bot_id: i64) -> bool {
        !(self.paused)()
            && self.keep.token().is_some()
            && self.read(|s| s.is_bot(bot_id)) == Ok(true)
    }

    /// Whether `token` is still the bot's: what an earlier one was answered says nothing about the one put
    /// in since, of another bot or of the same.
    pub(super) fn still_connected(&self, token: &str) -> bool {
        self.keep.token().as_deref() == Some(token)
    }

    pub(super) fn may_reach(&self, member: &str, agent: &str) -> Option<bool> {
        self.directory.may_reach(member, agent)
    }

    pub fn api_for(&self, token: &str) -> Arc<dyn BotApi> {
        (self.bots)(token)
    }

    pub fn account(&self, member: &str) -> Option<Option<(String, bool)>> {
        self.directory.account(member)
    }

    /// Live owner flag from directory, falling back to the cached link flag if unavailable.
    pub(super) fn is_owner(&self, member: &str, cached: bool) -> bool {
        self.person(member).map_or(cached, |p| p.owner)
    }

    pub(super) fn active_owner(
        &self,
        links: &BTreeMap<String, Link>,
    ) -> Option<(String, Link, Person)> {
        links.iter().find_map(|(m, l)| {
            let p = self.person(m).filter(|p| p.active && p.owner)?;
            Some((m.clone(), l.clone(), p))
        })
    }

    /// The person behind a link, by the server's records right now (M1).
    pub fn person(&self, member: &str) -> Option<Person> {
        self.directory.person(member)
    }

    // ----- polling -----

    /// One `getUpdates`: whatever arrives is kept together with the new offset.
    pub async fn poll_once(&self, timeout: u64) -> Result<usize, BotError> {
        let Some((token, api)) = self.keep.token().zip(self.api()) else {
            self.set_status("idle");
            return Ok(0);
        };
        let Some((bot_id, offset)) = self
            .read(|s| s.bot.as_ref().map(|b| (b.id, b.offset)))
            .ok()
            .flatten()
        else {
            return Ok(0);
        };
        let result = match api
            .call("getUpdates", updates_params(offset, timeout))
            .await
        {
            Ok(result) => result,
            Err(error) => {
                if self.still_connected(&token) {
                    self.set_status(match error.code {
                        Some(401 | 404) => "token_revoked",
                        Some(409) => "bot_taken",
                        _ => "telegram_unreachable",
                    });
                }
                return Err(error);
            }
        };
        if self.still_connected(&token) {
            self.set_status("running");
        }
        let kept: Vec<Kept> = result
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|u| parse_update(u, bot_id))
            .collect();
        let count = kept.len();
        let groups_changed = kept
            .iter()
            .flat_map(|k| &k.what)
            .any(|w| matches!(w, KeptWhat::Group { .. }));
        let now = self.now();
        let bound = self
            .change(|s| {
                let before = s.links.len();
                // A long poll may be answered after the bot was disconnected.
                if self.keep.token().is_some() && s.bot.as_ref().is_some_and(|b| b.id == bot_id) {
                    for k in kept {
                        s.keep(k, now);
                    }
                }
                s.links.len() > before
            })
            .map_err(|_| BotError::unreachable())?;
        // A person the bot has just met, or a group it has just come into, is brought up at once.
        let empty = || self.read(|s| !s.groups.values().any(|g| !g.topics.is_empty()));
        if bound || groups_changed && empty().unwrap_or(false) {
            self.brought.store(0, Ordering::Relaxed);
        }
        Ok(count)
    }

    // ----- processing -----

    /// One round (`relay::round`): at most 50 incoming messages, answers, group lines, then sending. A pause
    /// holds everything.
    pub async fn work_once(&self) {
        if (self.paused)() || self.keep.token().is_none() {
            return;
        }
        let Some(company) = self.company() else {
            return;
        };
        let _ = self.change(|s| {
            for to in std::mem::take(&mut s.overflow) {
                let lang = s
                    .member_by_telegram(to)
                    .map(|(m, l)| self.persons_tongue(self.is_owner(m, l.owner), &l.lang))
                    .unwrap_or_default();
                self.notice(s, to, &lang, "too_many_messages");
            }
        });
        let company = company.as_ref();
        self.keep_up().await;
        self.personal_once(company).await;
        relay::round(&Turn {
            engine: self,
            company,
        })
        .await;
        self.typing_once(company).await;
    }

    /// «typing» in every topic whose talk an agent has a turn for, as the inbox says it to the ship's chat.
    async fn typing_once(&self, company: &dyn Company) {
        let now = self.now();
        if now.saturating_sub(self.typed_at.load(Ordering::Relaxed)) < TYPING_MS {
            return;
        }
        self.typed_at.store(now, Ordering::Relaxed);
        let Some((token, api)) = self.keep.token().zip(self.api()) else {
            return;
        };
        let Ok(links) = self.read(|s| s.links.clone()) else {
            return;
        };
        let type_in = |chat: i64, thread: i64| {
            let mut params = json!({"chat_id": chat, "action": "typing"});
            if let Some(t) = thread_param(chat, thread) {
                params["message_thread_id"] = json!(t);
            }
            let api = Arc::clone(&api);
            let token = token.as_str();
            async move {
                if (self.paused)() || !self.still_connected(token) {
                    return;
                }
                let _ = api.call("sendChatAction", params).await;
            }
        };
        for (member, link) in links {
            let Some(person) = self.person(&member).filter(|p| p.active) else {
                continue;
            };
            let principal = principal(&member, &link.name, person.owner);
            if link.topics.is_empty() {
                continue;
            }
            let answer = company
                .ask(principal, INBOX, Method::GET, "writing".into(), None)
                .await;
            let Ok((200, at_work)) = answer else {
                continue;
            };
            for agent in at_work["writing"].as_array().into_iter().flatten() {
                if let Some(thread) = agent.as_str().and_then(|a| link.topics.get(a)) {
                    type_in(link.telegram_id, *thread).await;
                }
            }
        }
        let at_work = self.at_work.lock().map(|w| w.clone()).unwrap_or_default();
        for (chat, thread) in at_work {
            type_in(chat, thread).await;
        }
    }

    /// A refusal or hint to one account, at most one per window (K4).
    fn notice(&self, s: &mut State, to: i64, lang: &str, key: &str) {
        let now = self.now();
        if !s.may_notice(to, now) {
            return;
        }
        self.say(s, to, None, lang, key);
    }

    /// The ship's language is the captain's; anybody else has the one their Telegram says.
    fn persons_tongue(&self, captain: bool, own: &str) -> String {
        let ship = self.directory.locale().filter(|_| captain);
        ship.unwrap_or_else(|| own.to_owned())
    }

    /// The answer to «Start»: a greeting and, for a captain without a group, the button that adds the bot to one.
    fn greet(&self, s: &mut State, item: &Incoming) {
        let captain = s
            .member_by_telegram(item.from_id)
            .is_some_and(|(m, l)| self.is_owner(m, l.owner));
        let lang = self.persons_tongue(captain, &item.lang);
        let choose = captain && s.groups.values().all(|g| g.topics.is_empty());
        let key = if choose { "greeting_group" } else { "greeting" };
        let bot = s
            .bot
            .as_ref()
            .map(|b| b.username.clone())
            .unwrap_or_default();
        if self.say(s, item.chat_id, item.thread_id, &lang, key)
            && choose
            && let Some(said) = s.outgoing.last_mut()
        {
            let label = linking::notice_text("choose_group", &lang, "Telegram");
            // The person picks a group, and Telegram adds the bot to it with these rights.
            let url =
                format!("https://t.me/{bot}?startgroup=ship&admin=manage_topics+restrict_members");
            said.markup = Some(button(&label, "url", &url));
        }
    }

    /// A group the captain did not bring the bot into is theirs only by their own press: asked once. Being an
    /// admin there is not enough, anybody can make such a group and read the ship's talks in it.
    pub(super) fn ask_about_groups(&self, links: &BTreeMap<String, Link>) {
        let Some((_, link, _)) = self.active_owner(links) else {
            return;
        };
        let captain = link.telegram_id;
        let Ok(groups) = self.read(|s| {
            let mine = |g: &Group| g.added_by == Some(captain);
            // The captain's group in use keeps the talks, and so does one from before it was recorded who
            // brought the bot: nothing is asked then. A former captain's group does not.
            let kept =
                |g: &Group| !g.topics.is_empty() && g.added_by.is_none_or(|by| by == captain);
            if s.groups.values().any(kept) {
                return Vec::new();
            }
            let open = s.groups.iter();
            let open = open.filter(|(_, g)| !mine(g) && g.asked != Some(captain));
            open.map(|(c, g)| (c.clone(), g.title.clone())).collect()
        }) else {
            return;
        };
        let lang = self.persons_tongue(true, &link.lang);
        for (chat, title) in groups {
            let _ = self.change(|s| {
                if !self.say(s, captain, None, &lang, "take_group") {
                    return;
                }
                if let Some(said) = s.outgoing.last_mut() {
                    said.text = said.text.replace("{g}", &title);
                    let label = linking::notice_text("take_button", &lang, "Telegram");
                    said.markup = Some(button(&label, "callback_data", &format!("take:{chat}")));
                }
                if let Some(g) = s.groups.get_mut(&chat) {
                    g.asked = Some(captain);
                }
            });
        }
    }

    /// One line of the bot itself into a chat (a topic of it).
    fn say(&self, s: &mut State, to: i64, thread: Option<i64>, lang: &str, key: &str) -> bool {
        let id = format!("n-{}-{}", to, self.now());
        let mut unique = id.clone();
        let mut n = 0;
        while s.outgoing.iter().any(|o| o.id == unique) {
            n += 1;
            unique = format!("{id}-{n}");
        }
        s.push_notice(Outgoing {
            id: unique,
            conversation: "notice".into(),
            chat_id: to,
            thread_id: thread,
            text: linking::notice_text(key, lang, "Telegram"),
            ..Default::default()
        })
    }

    /// The text of the letter a message becomes, its files put into `thread` first.
    /// `Ok(None)`: deferred to retry later; `Err(())`: failed to persist state.
    async fn compose(
        &self,
        api: Arc<dyn BotApi>,
        item: &Incoming,
        person: &Principal,
        thread: &str,
    ) -> Result<Option<String>, ()> {
        let message = Message::new(
            "Telegram",
            &item.text,
            &item.rest,
            &item.files,
            item.attempts,
        );
        let mut save_failed = false;
        let get = |file: &File| download(Some(Arc::clone(&api)), file.source.clone());
        let save = |brought: Brought| {
            let now = self.now();
            let kept = self.change(|s| {
                let mut all = s.incoming.iter_mut();
                if let Some(i) = all.find(|i| i.update_id == item.update_id) {
                    brought.keep(&mut i.files, &mut i.attempts, &mut i.next_at, now);
                }
            });
            if kept.is_err() {
                save_failed = true;
            }
            kept.is_ok()
        };
        match message
            .letter(thread, person, &self.receive, get, save)
            .await
        {
            Some(text) => Ok(Some(text)),
            None if save_failed => Err(()),
            None => Ok(None),
        }
    }

    fn finish_recheck(&self, item: &Incoming, now: u64, next: Step) -> bool {
        let update = item.update_id;
        let done = |s: &mut State| s.incoming.retain(|i| i.update_id != update);
        match next {
            Step::Refuse(key) => self
                .change(|s| {
                    self.notice(s, item.from_id, &item.lang, key);
                    done(s);
                })
                .is_ok(),
            Step::Drop | Step::Stranger => self.change(done).is_ok(),
            _ => self.change(|s| postpone_incoming(s, update, now)).is_ok(),
        }
    }

    /// Takes the next incoming message; `false` when nothing is ready.
    pub(super) async fn incoming_once(&self, company: &dyn Company) -> bool {
        let Some((token, api)) = self.keep.token().zip(self.api()) else {
            return false;
        };
        let now = self.now();
        let Ok(Some((item, bot_id))) = self.read(|s| {
            let at = s.next_incoming(now)?;
            Some((s.incoming[at].clone(), s.bot.as_ref()?.id))
        }) else {
            return false;
        };
        let update = item.update_id;
        let done = |s: &mut State| s.incoming.retain(|i| i.update_id != update);
        match self.route(&item) {
            Step::Refuse(key) => self
                .change(|s| {
                    self.notice(s, item.from_id, &item.lang, key);
                    done(s);
                })
                .is_ok(),
            Step::Drop => self.change(done).is_ok(),
            Step::Greet => {
                // The topics of a person just met are made first, so the greeting stays under them.
                self.keep_up().await;
                self.change(|s| {
                    self.greet(s, &item);
                    done(s);
                })
                .is_ok()
            }
            Step::Claim(chat) => {
                let claimed = self
                    .change(|s| {
                        if let Some(g) = s.groups.get_mut(&chat.to_string()) {
                            g.added_by = Some(item.from_id);
                        }
                        done(s);
                    })
                    .is_ok();
                self.brought.store(0, Ordering::Relaxed);
                let lang = self.persons_tongue(true, &item.lang);
                let said = linking::notice_text("group_taken", &lang, "Telegram");
                // Only the button's spinner: a press without this answer has still been taken.
                let params = json!({"callback_query_id": item.rest["press"], "text": said});
                let _ = api.call("answerCallbackQuery", params).await;
                claimed
            }
            Step::Stranger => {
                let key = (item.chat_id, item.from_id);
                let first = self.answered.lock().is_ok_and(|a| !a.contains(&key));
                if self
                    .change(|s| {
                        if first {
                            self.say(s, item.chat_id, item.thread_id, &item.lang, "not_linked");
                        }
                        done(s);
                    })
                    .is_err()
                {
                    return false;
                }
                if first && let Ok(mut a) = self.answered.lock() {
                    a.insert(key);
                }
                true
            }
            Step::Wait => self.change(|s| postpone_incoming(s, update, now)).is_ok(),
            Step::Letter {
                principal,
                agent,
                member,
            } => {
                let thread = format!("direct:{}", agent.id);
                let text = match self.compose(api, &item, &principal, &thread).await {
                    Ok(Some(text)) => text,
                    Ok(None) => return true,
                    Err(()) => return false,
                };
                if (self.paused)()
                    || !self.still_connected(&token)
                    || self.read(|s| s.is_bot(bot_id)) != Ok(true)
                {
                    return false;
                }
                match self.route(&item) {
                    Step::Letter {
                        principal,
                        agent: next_agent,
                        member: next_member,
                    } if next_member == member && next_agent.id == agent.id => {
                        let id = request_id(bot_id, item.chat_id, update);
                        let body = json!({
                            "id": id,
                            "text": text,
                            "sender": {"kind": "person", "id": next_member, "name": principal.name},
                            "source": "telegram",
                            "scope": format!("direct:{next_member}"),
                            "binding": next_agent.binding,
                        });
                        let sub = format!("{}/send", next_agent.id);
                        let answer = company
                            .ask(principal, INBOX, Method::POST, sub, Some(body))
                            .await;
                        self.after_delivery(bot_id, &item, answer, |s| {
                            let (chat, message) = (item.chat_id, item.message_id);
                            s.remember(chat, message, &next_agent.id, item.thread_id, &item.text);
                            s.awaiting.push(Awaiting {
                                request_id: id.clone(),
                                agent_id: next_agent.id.clone(),
                                member_id: next_member.clone(),
                                conversation: format!("direct:{}", next_agent.id),
                                chat_id: item.chat_id,
                                thread_id: item.thread_id,
                                told: false,
                            });
                        });
                        true
                    }
                    other => self.finish_recheck(&item, now, other),
                }
            }
            Step::Group {
                principal,
                department,
            } => {
                let thread = format!("group:{department}");
                let text = match self.compose(api, &item, &principal, &thread).await {
                    Ok(Some(text)) => text,
                    Ok(None) => return true,
                    Err(()) => return false,
                };
                if (self.paused)()
                    || !self.still_connected(&token)
                    || self.read(|s| s.is_bot(bot_id)) != Ok(true)
                {
                    return false;
                }
                match self.route(&item) {
                    Step::Group {
                        principal,
                        department: next_department,
                    } if next_department == department => {
                        let body = json!({
                            "text": text,
                            "clientId": request_id(bot_id, item.chat_id, update),
                            "via": "telegram",
                        });
                        let sub = format!("groups/{next_department}/messages");
                        let answer = company
                            .ask(principal, INBOX, Method::POST, sub, Some(body))
                            .await;
                        self.after_delivery(bot_id, &item, answer, |s| {
                            let (chat, message) = (item.chat_id, item.message_id);
                            s.remember(chat, message, "", item.thread_id, &item.text);
                        });
                        true
                    }
                    other => self.finish_recheck(&item, now, other),
                }
            }
        }
    }

    /// 2xx keeps the message, a refusal tells the sender; anything else waits for a retry.
    fn after_delivery(
        &self,
        bot_id: i64,
        item: &Incoming,
        answer: Result<(u16, Value), ()>,
        kept: impl FnOnce(&mut State),
    ) {
        let update = item.update_id;
        let now = self.now();
        let _ = self.change(|s| match relay::taken(&answer, false) {
            // Another bot was connected meanwhile: the message and its chat were the former one's.
            _ if !s.is_bot(bot_id) => {}
            relay::Taken::Kept => {
                s.incoming.retain(|i| i.update_id != update);
                kept(s);
            }
            relay::Taken::Refused => {
                s.incoming.retain(|i| i.update_id != update);
                let key = match answer {
                    Ok((403 | 404, _)) => "not_allowed",
                    _ => "not_delivered",
                };
                self.notice(s, item.from_id, &item.lang, key);
            }
            relay::Taken::Later => postpone_incoming(s, update, now),
        });
    }

    /// What to do with one incoming message. Every right comes from the server's records now (D1, D4).
    fn route(&self, item: &Incoming) -> Step {
        let text = item.text.trim();
        // «Start» is no letter: it shows the bot who the person is, and the bot greets them.
        let start = text == "/start" || text.starts_with("/start@") || text.starts_with("/start ");
        // A press of the button under the bot's question: only the captain's makes the group theirs.
        if !item.rest["press"].is_null() {
            let captain = self.read(|s| {
                s.member_by_telegram(item.from_id)
                    .is_some_and(|(m, l)| self.is_owner(m, l.owner))
            });
            let data = item.rest["take"].as_str().unwrap_or_default();
            return match data.strip_prefix("take:").and_then(|c| c.parse().ok()) {
                Some(chat) if item.private && captain == Ok(true) => Step::Claim(chat),
                _ => Step::Drop,
            };
        }
        if !item.private {
            return if start {
                Step::Drop
            } else {
                self.route_group(item)
            };
        }
        self.if_linked(item.from_id, |member, link, person| {
            if start {
                Step::Greet
            } else {
                self.route_letter(item, member, link, person)
            }
        })
    }

    /// The step for a message of a linked person who is active by the server's records now; a stranger, a person
    /// not allowed and records that do not answer have their own.
    fn if_linked(&self, from_id: i64, step: impl FnOnce(String, Link, Person) -> Step) -> Step {
        let Ok(Some((member, link))) = self.read(|s| {
            s.member_by_telegram(from_id)
                .map(|(m, l)| (m.clone(), l.clone()))
        }) else {
            return Step::Stranger;
        };
        let Some(person) = self.person(&member) else {
            return Step::Wait;
        };
        if !person.active {
            return Step::Refuse("not_allowed");
        }
        step(member, link, person)
    }

    /// A private message goes to the agent of its topic or of the message it replies to, else to the orchestrator.
    fn route_letter(&self, item: &Incoming, member: String, link: Link, person: Person) -> Step {
        let chosen = item
            .thread_id
            .and_then(|t| {
                link.topics
                    .iter()
                    .find(|(_, id)| **id == t)
                    .map(|(a, _)| a.clone())
            })
            .or_else(|| {
                item.reply_to.and_then(|m| {
                    self.read(|s| s.reply_agent(item.chat_id, m).map(str::to_owned))
                        .ok()
                        .flatten()
                })
            });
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

    fn route_group(&self, item: &Incoming) -> Step {
        let Ok(Some(group)) = self.read(|s| s.groups.get(&item.chat_id.to_string()).cloned())
        else {
            return Step::Drop;
        };
        let thread = item.thread_id.unwrap_or(GENERAL);
        let mut topics = group.topics.iter();
        let own = topics.find(|(_, t)| t.thread_id == Some(thread));
        // A lounge with a topic of its own, made before, still takes what is said in General.
        let lounge = || {
            (thread == GENERAL)
                .then(|| group.topics.get_key_value(LOUNGE))
                .flatten()
        };
        let Some(conversation) = own.or_else(lounge).map(|(c, _)| c.clone()) else {
            return Step::Drop;
        };
        // Whether they may write here is the history's to say, with the message itself.
        let department = conversation.trim_start_matches("group:").to_owned();
        self.if_linked(item.from_id, |member, link, person| Step::Group {
            principal: principal(&member, &link.name, person.owner),
            department,
        })
    }

    /// Answers of the agents to letters from Telegram go back to the same chat (I2).
    async fn answers_once(&self, company: &dyn Company) {
        relay::answers_once(&Waiting {
            engine: self,
            company,
        })
        .await;
    }

    /// New lines of each repeated group conversation go to its topic, except those that came from Telegram.
    async fn feed_once(&self, company: &dyn Company) {
        let Some(token) = self.keep.token() else {
            return;
        };
        let Ok(Some(bot_id)) = self.read(|s| s.bot.as_ref().map(|b| b.id)) else {
            return;
        };
        let Ok((groups, links)) = self.read(|s| (s.groups.clone(), s.links.clone())) else {
            return;
        };
        let topics = groups.into_iter().flat_map(|(chat, group)| {
            let topics = group.topics.into_iter();
            topics.map(move |(conversation, topic)| (chat.clone(), conversation, topic))
        });
        if let Ok(mut at_work) = self.at_work.lock() {
            at_work.clear();
        }
        // The owner sees every conversation that has a topic.
        let Some((member, link, person)) = self.active_owner(&links) else {
            return;
        };
        for (chat, conversation, topic) in topics {
            let Some(thread) = topic.thread_id else {
                continue;
            };
            // A held group is not read further: its lines stay in the history and its cursor stays (K12).
            let chat_id: i64 = chat.parse().unwrap_or_default();
            if self.read(|s| s.group_held(chat_id)).unwrap_or(usize::MAX)
                >= super::model::MAX_GROUP_HELD
            {
                continue;
            }
            if (self.paused)() || !self.still_connected(&token) {
                return;
            }
            let department = conversation.trim_start_matches("group:");
            let body = match &topic.after {
                Some(after) => json!({"after": after, "limit": 50, "via": "telegram"}),
                None => json!({"limit": relay::LAST_LINES, "via": "telegram"}),
            };
            let principal = principal(&member, &link.name, person.owner);
            let sub = format!("groups/{department}/feed");
            let answer = company
                .ask(principal, INBOX, Method::POST, sub, Some(body))
                .await;
            let feed = match relay::page(answer) {
                relay::Page::Lines(feed) => feed,
                relay::Page::Restart => {
                    // The cursor fell out of the history: start again from its end, as on binding.
                    let _ = self.change(|s| {
                        if !self.still_connected(&token) || !s.is_bot(bot_id) {
                            return;
                        }
                        let g = s.groups.get_mut(&chat);
                        if let Some(t) = g.and_then(|g| g.topics.get_mut(&conversation))
                            && t.thread_id == Some(thread)
                        {
                            relay::feed_restart(&mut t.after, &mut t.feed_started);
                        }
                    });
                    continue;
                }
                relay::Page::Skip => continue,
            };
            if (self.paused)() || !self.still_connected(&token) {
                return;
            }
            if feed["writing"].as_array().is_some_and(|w| !w.is_empty())
                && let Ok(mut at_work) = self.at_work.lock()
            {
                at_work.push((chat_id, thread));
            }
            let Some(agents) = self.directory.agents() else {
                continue;
            };
            let authors: BTreeMap<String, Agent> =
                agents.into_iter().map(|a| (a.id.clone(), a)).collect();
            let cursor = feed["cursor"].as_str().map(str::to_owned);
            let lines: Vec<Value> = feed["messages"].as_array().cloned().unwrap_or_default();
            let _ = self.change(|s| {
                if !self.still_connected(&token) || !s.is_bot(bot_id) {
                    return;
                }
                let g = s.groups.get_mut(&chat);
                let Some(t) = g
                    .and_then(|g| g.topics.get_mut(&conversation))
                    .filter(|t| t.thread_id == Some(thread))
                else {
                    return;
                };
                // A topic just made gets the last lines, once.
                let taken = relay::take_portion(
                    true,
                    relay::Cursor {
                        after: &mut t.after,
                        started: &mut t.feed_started,
                    },
                    cursor,
                    &lines,
                    "telegram",
                    |_| false,
                    |line: &Value, path| path.iter().try_fold(line, |v, k| v.get(k))?.as_str(),
                );
                for line in taken {
                    let (line_id, text) = (line.id, line.text);
                    let place = format!("{chat}/{conversation}");
                    let id = relay::line_out_id(&place, line_id);
                    // One message per (chat, line): a line read again, in a repeated portion or after a
                    // restart, is not queued a second time.
                    if s.outgoing.iter().any(|o| o.id == id) || !s.carry_line(&place, line_id) {
                        continue;
                    }
                    let agent = line.agent.and_then(|a| authors.get(a));
                    let name = line
                        .author
                        .or_else(|| agent.map(|a| a.name.as_str()))
                        .unwrap_or("");
                    let role = agent.map_or("", |a| a.role.as_str());
                    let item = Outgoing {
                        id,
                        conversation: conversation.clone(),
                        chat_id,
                        ..Default::default()
                    };
                    s.outgoing.extend(items(item, name, role, text));
                }
            });
        }
    }

    /// Sends what is ready, one item per chat in order. Rights are checked again before each send (D4).
    pub async fn send_ready(&self) {
        // A revoked token holds every send until the owner connects a bot again (K11).
        if (self.paused)() || self.status() == "token_revoked" {
            return;
        }
        let Some((token, api)) = self.keep.token().zip(self.api()) else {
            return;
        };
        let now = self.now();
        let Ok(items) = self.read(|s| s.outgoing.clone()) else {
            return;
        };
        let (api, token) = (api.as_ref(), token.as_str());
        relay::send_heads(
            &items,
            |o| o.chat_id,
            |o| o.next_at,
            now,
            // What a disconnect or another token leaves of the round is not sent with the earlier one.
            || (self.paused)() || !self.still_connected(token),
            |o| async move {
                if self.may_pace(o.chat_id) {
                    self.send_one(api, token, o).await;
                }
            },
        )
        .await;
    }

    fn may_pace(&self, chat: i64) -> bool {
        let now = self.now();
        let Ok(mut paced) = self.paced.lock() else {
            return false;
        };
        let sent = paced.entry(chat).or_default();
        sent.retain(|at| at + 60_000 > now);
        sent.back().is_none_or(|at| at + PER_CHAT_MS <= now)
            && (chat > 0 || sent.len() < GROUP_PER_MINUTE)
    }

    async fn send_one(&self, api: &dyn BotApi, token: &str, item: Outgoing) {
        let id = item.id.clone();
        // A part handed to Telegram whose success was never kept may have arrived: it is not sent again, and the
        // rest of the text goes on.
        if let Ok(Some((_, part))) = self.read(|s| s.inflight.get(&id).copied()) {
            let _ = self.change(|s| {
                s.inflight.remove(&id);
                if let Some(o) = s.outgoing.iter_mut().find(|o| o.id == id) {
                    o.sent_parts = o.sent_parts.max(part + 1);
                }
            });
            return;
        }
        let drop = |s: &mut State| s.outgoing.retain(|o| o.id != id);
        let mut thread = item.thread_id;
        if item.conversation == "notice" {
            let ours = item.chat_id > 0
                || self
                    .read(|s| s.groups.contains_key(&item.chat_id.to_string()))
                    .unwrap_or(false);
            if !ours {
                let _ = self.change(drop);
                return;
            }
        } else if let Some(member) = &item.member_id {
            match self.may_send_direct(member, &item) {
                Some(true) => {}
                Some(false) => {
                    let _ = self.change(drop);
                    return;
                }
                None => {
                    let now = self.now();
                    let _ = self.change(|s| {
                        if let Some(o) = s.outgoing.iter_mut().find(|o| o.id == id) {
                            relay::postpone(&mut o.attempts, &mut o.next_at, now, None);
                        }
                    });
                    return;
                }
            }
        } else {
            match self.topic_of(&item) {
                Ok(t) => thread = Some(t),
                Err(None) => {
                    let _ = self.change(drop);
                    return;
                }
                Err(Some(code)) => {
                    let now = self.now();
                    let _ = self.change(|s| {
                        if let Some(g) = s.groups.get_mut(&item.chat_id.to_string()) {
                            g.blocked = Some(code.to_owned());
                        }
                        if let Some(o) = s.outgoing.iter_mut().find(|o| o.id == id) {
                            o.next_at = now + GROUP_RECHECK_MS;
                        }
                    });
                    return;
                }
            }
        }
        // One part a call: the pace of the chat holds between the parts of a long text too. A file is one part.
        let pieces = match item.file {
            Some(_) => vec![item.text.trim_end().to_owned()],
            None => item.pieces(),
        };
        if let Some((at, piece)) = pieces.iter().enumerate().nth(item.sent_parts) {
            let file = match &item.file {
                Some(file) => match self.file(&item, file) {
                    Some(file) => Some(file),
                    None => return,
                },
                None => None,
            };
            let mut params = json!({"chat_id": item.chat_id});
            if let Some(markup) = &item.markup {
                params["reply_markup"] = markup.clone();
            }
            if let Some(t) = thread.and_then(|t| thread_param(item.chat_id, t)) {
                params["message_thread_id"] = json!(t);
            }
            // The part is marked in flight before it goes; a mark that cannot be kept sends nothing.
            let marked = self.change(|s| {
                s.inflight.insert(id.clone(), (item.chat_id, at));
            });
            if marked.is_err() {
                return;
            }
            if let Ok(mut paced) = self.paced.lock() {
                paced.entry(item.chat_id).or_default().push_back(self.now());
            }
            match post(api, params, piece, item.bold, file).await {
                Ok(sent) => {
                    let message_id = sent["message_id"].as_i64();
                    // The success is kept in one change with the mark taken off; if it cannot be kept, the
                    // mark stays and the part is never sent again.
                    let kept = self.change(|s| {
                        s.inflight.remove(&id);
                        if let Some(o) = s.outgoing.iter_mut().find(|o| o.id == id) {
                            o.sent_parts = at + 1;
                        }
                        if let Some(m) = message_id {
                            let agent = item.agent_id.as_deref().unwrap_or_default();
                            s.remember(item.chat_id, m, agent, thread, piece);
                            // Every part of a signed line starts with its author.
                            if let Some(route) = s.replies.last_mut() {
                                route.signed = item.bold > 0;
                            }
                        }
                    });
                    if kept.is_err() || at + 1 < pieces.len() {
                        return;
                    }
                }
                Err(error) => {
                    self.send_failed(token, &item, thread, error);
                    return;
                }
            }
        }
        let _ = self.change(|s| {
            s.outgoing.retain(|o| o.id != id);
            if item.member_id.is_none()
                && let Some(g) = s.groups.get_mut(&item.chat_id.to_string())
            {
                g.blocked = None;
            }
        });
    }

    /// The file of an item. Without it the item waits, or becomes words when the file is refused.
    fn file(&self, item: &Outgoing, id: &str) -> Option<Value> {
        let got = (self.carry)(json!({"thread": item.conversation, "id": id, "most": MOST_FILE}));
        if let Ok(file) = &got
            && file["outcome"] == "carried"
        {
            return got.ok();
        }
        let now = self.now();
        let russian = self.tongue().starts_with("ru");
        let lost = match russian {
            true => "⚠ Файл не отправлен: в этом разговоре его нет.",
            false => "⚠ A file was not sent: this conversation does not have it.",
        };
        let _ = self.change(|s| {
            let Some(o) = s.outgoing.iter_mut().find(|o| o.id == item.id) else {
                return;
            };
            if matches!(got, Err(OperationError::Internal)) {
                relay::postpone(&mut o.attempts, &mut o.next_at, now, None);
            } else {
                // Never without a word: the item goes on as the line that says so.
                o.file = None;
                o.text = format!("{}\n{lost}", o.text.trim_end())
                    .trim_start()
                    .to_owned();
            }
        });
        None
    }

    fn send_failed(&self, token: &str, item: &Outgoing, thread: Option<i64>, error: BotError) {
        let now = self.now();
        let id = item.id.clone();
        // Telegram answered with an error or was never reached: the part was not sent, its mark goes and a
        // later try may send it. Without an answer it may be there: the mark stays and it is not sent again.
        if error.code.is_some() || error.unsent {
            let _ = self.change(|s| {
                s.inflight.remove(&id);
            });
        }
        if error.bot_refused() {
            // The token was revoked or replaced: the item waits for a working bot (K11).
            if self.still_connected(token) {
                self.set_status("token_revoked");
            }
            return;
        }
        let _ = self.change(|s| {
            if error.chat_gone() {
                s.outgoing.retain(|o| o.id != id);
                if let Some(g) = s.groups.get_mut(&item.chat_id.to_string()) {
                    g.blocked = Some("chat_gone".into());
                }
                return;
            }
            if error.topic_gone() && thread.is_some() {
                if let Some(g) = s.groups.get_mut(&item.chat_id.to_string()) {
                    for t in g.topics.values_mut().filter(|t| t.thread_id == thread) {
                        t.thread_id = None;
                    }
                    g.blocked = Some("topic_gone".into());
                }
                if let Some(member) = &item.member_id
                    && let Some(link) = s.links.get_mut(member)
                {
                    link.topics.retain(|_, t| Some(*t) != thread);
                }
                if let Some(o) = s.outgoing.iter_mut().find(|o| o.id == id) {
                    o.thread_id = None;
                }
                return;
            }
            if error.permanent() {
                // No retry can cure it (too long, empty, unparsable): it is closed and the chat goes on.
                eprintln!(
                    "telegram: a message was dropped, Telegram refused it: {:?} {}",
                    error.code, error.description
                );
                s.outgoing.retain(|o| o.id != id);
                return;
            }
            if let Some(o) = s.outgoing.iter_mut().find(|o| o.id == id) {
                relay::postpone(&mut o.attempts, &mut o.next_at, now, error.retry_after);
            }
        });
    }

    /// `None` when the people directory did not answer: the item waits (K13).
    fn may_send_direct(&self, member: &str, item: &Outgoing) -> Option<bool> {
        let Ok(Some(link)) = self.read(|s| s.links.get(member).cloned()) else {
            return Some(false);
        };
        if link.telegram_id != item.chat_id {
            return Some(false);
        }
        let person = self.person(member)?;
        if !person.active {
            return Some(false);
        }
        let Some(agent) = &item.agent_id else {
            return Some(true);
        };
        self.directory.may_reach(member, agent)
    }

    /// The topic of the conversation in the group. `Err(None)` drops the item, `Err(Some)` holds it. Everybody
    /// the owner added to the group reads every topic: nothing is asked about them.
    fn topic_of(&self, item: &Outgoing) -> Result<i64, Option<&'static str>> {
        let Ok(Some(group)) = self.read(|s| s.groups.get(&item.chat_id.to_string()).cloned())
        else {
            return Err(None);
        };
        let topic = group.topics.get(&item.conversation);
        topic.and_then(|t| t.thread_id).ok_or(Some("topic_gone"))
    }

    /// The language of the bot's own words about the ship: the one somebody chose for it, else the one the
    /// captain's Telegram names, else English.
    pub(super) fn tongue(&self) -> String {
        let captains = || {
            let links = self
                .read(|s| {
                    s.links
                        .iter()
                        .map(|(m, l)| (m.clone(), l.owner, l.lang.clone()))
                        .collect::<Vec<_>>()
                })
                .ok()?;
            links
                .into_iter()
                .find(|(m, owner, _)| self.is_owner(m, *owner))
                .map(|(_, _, lang)| lang)
        };
        self.directory
            .locale()
            .or_else(captains)
            .unwrap_or_default()
    }

    pub(super) fn directory_agents(&self) -> Option<Vec<Agent>> {
        self.directory.agents()
    }

    pub(super) fn agent(&self, id: &str) -> Option<Agent> {
        self.directory.agents()?.into_iter().find(|a| a.id == id)
    }

    /// Everyone the person may write to by membership `reachable`, in crew order, for topics of the private
    /// chat. `None` when membership gives no answer.
    pub fn reachable(&self, member: &str) -> Option<Vec<Agent>> {
        let reach = self.directory.reachable(member)?;
        let agents = self.directory.agents()?.into_iter();
        Some(
            agents
                .filter(|a| reach.agents.iter().any(|(id, _)| *id == a.id))
                .collect(),
        )
    }
}

/// The one button under a line of the bot, which every client shows: a link (`url`) or a press (`callback_data`).
fn button(label: &str, does: &str, what: &str) -> Value {
    json!({"inline_keyboard": [[{"text": label, does: what}]]})
}

/// One message to Telegram: a text, or a file as a photo or a document with the text under it; a file over
/// Telegram's size goes as its name.
async fn post(
    api: &dyn BotApi,
    mut params: Value,
    text: &str,
    bold: usize,
    file: Option<Value>,
) -> Result<Value, BotError> {
    let bold = (bold > 0).then(|| json!([{"type": "bold", "offset": 0, "length": bold}]));
    let file = file.unwrap_or_default();
    let name = file["name"].as_str();
    let bytes = file["data"].as_str().and_then(|d| STANDARD.decode(d).ok());
    let Some(bytes) = bytes else {
        params["text"] = json!(name.map_or_else(|| text.to_owned(), |n| format!("{text}\n{n}")));
        if let Some(bold) = bold {
            params["entities"] = bold;
        }
        return api.call("sendMessage", params).await;
    };
    params["caption"] = json!(text);
    if let Some(bold) = bold {
        params["caption_entities"] = bold;
    }
    let name = name.unwrap_or("file");
    let mime = file["type"].as_str().unwrap_or_default();
    if matches!(mime, "image/jpeg" | "image/png" | "image/webp") && bytes.len() <= MOST_PHOTO {
        let sent = api
            .upload("sendPhoto", "photo", params.clone(), name, &bytes)
            .await;
        // Refused for certain as a photo: it goes once as a document.
        if !matches!(&sent, Err(e) if e.code == Some(400) && !e.chat_gone() && !e.topic_gone()) {
            return sent;
        }
    }
    api.upload("sendDocument", "document", params, name, &bytes)
        .await
}

/// A message as it goes out: who writes, their role in brackets, and from the next line the words. The second
/// value is how much of its start is the name, in UTF-16 units, shown in bold.
fn signed(name: &str, role: &str, words: &str) -> (String, usize) {
    let bold = name.encode_utf16().count();
    let text = match (name, role) {
        ("", _) => words.to_owned(),
        (name, "") => format!("{name}\n{words}"),
        (name, role) => format!("{name} ({role})\n{words}"),
    };
    (text, bold)
}

/// The queue items of one line: its words, then each file named at its end, under the author's line. The words
/// are never a file's caption: a file that cannot go does not take them with it.
pub(super) fn items(base: Outgoing, name: &str, role: &str, said: &str) -> Vec<Outgoing> {
    let (words, lines) = incoming::trailing(said);
    let mut all = Vec::new();
    if !words.is_empty() || lines.is_empty() {
        let (text, bold) = signed(name, role, words);
        all.push(Outgoing {
            text,
            bold,
            ..base.clone()
        });
    }
    for (n, (file, ..)) in lines.into_iter().filter_map(incoming::file_of).enumerate() {
        let (text, bold) = signed(name, role, "");
        all.push(Outgoing {
            id: format!("{}-f{n}", base.id),
            file: Some(file.to_owned()),
            text,
            bold,
            ..base.clone()
        });
    }
    all
}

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

    fn serve(&self, item: &Awaiting) -> Result<Principal, relay::Gate> {
        let link = self
            .engine
            .read(|s| s.links.get(&item.member_id).cloned())
            .ok()
            .flatten()
            .filter(|l| l.telegram_id == item.chat_id);
        let person = link
            .as_ref()
            .and_then(|_| self.engine.person(&item.member_id));
        match (relay::gate(link.is_some(), person), link) {
            (relay::Gate::Pass(person), Some(link)) => {
                Ok(principal(&item.member_id, &link.name, person.owner))
            }
            (gate, _) => Err(gate),
        }
    }

    fn letter(
        &self,
        item: &Awaiting,
        principal: &Principal,
    ) -> impl Future<Output = Option<relay::Letter>> + Send {
        let sub = format!("{}/letters/{}", item.agent_id, item.request_id);
        let asked = self
            .company
            .ask(principal.clone(), INBOX, Method::GET, sub, None);
        async move { letter(asked.await) }
    }

    fn settle(&self, item: &Awaiting, reply: relay::Reply) {
        let agent = self.engine.agent(&item.agent_id);
        let (name, role) = agent.map_or_else(
            || (item.agent_id.clone(), String::new()),
            |a| (a.name, a.role),
        );
        let _ = self.engine.change(|s| {
            if reply == relay::Reply::Held {
                // Said once for all that wait for this agent here.
                let here =
                    |a: &Awaiting| (a.chat_id, a.thread_id) == (item.chat_id, item.thread_id);
                let said = |a: &Awaiting| a.told && a.agent_id == item.agent_id && here(a);
                let known = s.awaiting.iter().any(said);
                let mut waited = s.awaiting.iter_mut();
                let Some(a) = waited.find(|a| a.request_id == item.request_id) else {
                    return;
                };
                a.told = true;
                let link = s.links.get(&item.member_id).filter(|_| !known);
                if let Some((owner, own)) = link.map(|l| (l.owner, l.lang.clone())) {
                    let live = self.engine.is_owner(&item.member_id, owner);
                    let lang = self.engine.persons_tongue(live, &own);
                    self.engine
                        .say(s, item.chat_id, item.thread_id, &lang, "limit");
                }
                return;
            }
            let gone = relay::settle(&mut s.awaiting, |a| a.request_id == item.request_id, reply);
            if let Some((entry, text)) = gone {
                let item = Outgoing {
                    id: format!("a-{}", entry.request_id),
                    member_id: Some(entry.member_id),
                    agent_id: Some(entry.agent_id),
                    conversation: entry.conversation,
                    chat_id: entry.chat_id,
                    thread_id: entry.thread_id,
                    ..Default::default()
                };
                s.outgoing.extend(items(item, &name, &role, &text));
            }
        });
    }
}

/// The incoming message waits for its retry.
fn postpone_incoming(s: &mut State, update: i64, now: u64) {
    if let Some(i) = s.incoming.iter_mut().find(|i| i.update_id == update) {
        relay::postpone(&mut i.attempts, &mut i.next_at, now, None);
    }
}

/// The steps of one round as `relay::round` orders them, done by the engine through the port it was given.
struct Turn<'a> {
    engine: &'a Engine,
    company: &'a dyn Company,
}

impl relay::Round for Turn<'_> {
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

/// One file of Telegram: where it is by `getFile`, then its bytes; its name is the one in that path.
async fn download(api: Option<Arc<dyn BotApi>>, id: String) -> Result<(String, Vec<u8>), Miss> {
    let miss = |e: BotError| {
        if e.permanent() {
            Miss::Never(e.description)
        } else {
            Miss::Later {
                reason: e.description,
                retry_after: e.retry_after,
            }
        }
    };
    let api = api.ok_or_else(|| miss(BotError::unreachable()))?;
    let found = api.call("getFile", json!({"file_id": id})).await;
    let found = found.map_err(miss)?;
    let path = found["file_path"]
        .as_str()
        .ok_or_else(|| Miss::Never("Telegram gave no path".into()))?;
    let bytes = api.download(path).await.map_err(miss)?;
    let name = path.rsplit('/').next().unwrap_or_default();
    Ok((name.to_owned(), bytes))
}

pub(crate) fn in_chat(member: &Value) -> bool {
    match member["status"].as_str() {
        Some("creator" | "administrator" | "member") => true,
        Some("restricted") => member["is_member"].as_bool().unwrap_or(false),
        _ => false,
    }
}

enum Step {
    Refuse(&'static str),
    Drop,
    /// «Start» of a linked person.
    Greet,
    /// The captain said this group is theirs.
    Claim(i64),
    /// Somebody whose Telegram is not linked: answered once, and nothing of theirs goes further.
    Stranger,
    /// The server's records did not answer: try again later.
    Wait,
    Letter {
        principal: Principal,
        agent: Agent,
        member: String,
    },
    Group {
        principal: Principal,
        department: String,
    },
}

/// Who sent it, by id: a message in the name of a chat (an anonymous admin, a channel) is from nobody we know,
/// and another bot's is nobody's.
fn sender(from: &Value, behalf: &Value) -> Option<i64> {
    behalf["id"].as_i64().or_else(|| {
        let bot = from["is_bot"].as_bool().unwrap_or(false);
        from["id"].as_i64().filter(|_| !bot)
    })
}

/// A message of this sender in this chat, with nothing in it yet.
fn incoming_of(update_id: i64, chat: &Value, from_id: i64, from: &Value) -> Incoming {
    let short = |key: &str, max: usize| {
        let value = from[key].as_str().unwrap_or_default();
        value.chars().take(max).collect()
    };
    Incoming {
        update_id,
        chat_id: chat["id"].as_i64().unwrap_or_default(),
        private: chat["type"].as_str() == Some("private"),
        thread_id: None,
        from_id,
        username: short("username", 64),
        lang: short("language_code", 8),
        text: String::new(),
        message_id: 0,
        reply_to: None,
        rest: Value::Null,
        files: Vec::new(),
        attempts: 0,
        next_at: 0,
    }
}

fn thread_param(chat: i64, thread: i64) -> Option<i64> {
    (chat > 0 || thread != GENERAL).then_some(thread)
}

/// What one update means to this slice. Anything else only moves the offset.
pub(crate) fn parse_update(update: &Value, bot_id: i64) -> Option<Kept> {
    let update_id = update["update_id"].as_i64()?;
    let mut what = Vec::new();
    let group_of = |chat: &Value, present: bool, added_by: Option<i64>| KeptWhat::Group {
        chat_id: chat["id"].as_i64().unwrap_or_default(),
        title: chat["title"].as_str().unwrap_or_default().to_owned(),
        present,
        added_by,
    };
    if let Some(message) = update.get("message") {
        let chat = &message["chat"];
        chat["id"].as_i64()?;
        if chat["type"].as_str() != Some("private") {
            what.push(group_of(
                chat,
                message["left_chat_member"]["id"].as_i64() != Some(bot_id),
                None,
            ));
        }
        let content = content::read(message);
        let sent = sender(&message["from"], &message["sender_chat"]);
        if let (Some(from_id), Some(content)) = (sent, content) {
            let thread_id = message["is_topic_message"]
                .as_bool()
                .unwrap_or(false)
                .then(|| message["message_thread_id"].as_i64())
                .flatten();
            let reply = &message["reply_to_message"];
            let reply_to = (reply["from"]["id"].as_i64() == Some(bot_id))
                .then(|| reply["message_id"].as_i64())
                .flatten();
            what.push(KeptWhat::Message(Incoming {
                thread_id,
                message_id: message["message_id"].as_i64().unwrap_or_default(),
                reply_to,
                text: content.words.chars().take(super::model::MAX_TEXT).collect(),
                rest: content.rest,
                files: content.files,
                ..incoming_of(update_id, chat, from_id, &message["from"])
            }));
        }
    } else if let Some(press) = update.get("callback_query") {
        let chat = &press["message"]["chat"];
        chat["id"].as_i64()?;
        if let Some(from_id) = sender(&press["from"], &Value::Null) {
            what.push(KeptWhat::Message(Incoming {
                rest: json!({"press": press["id"], "take": press["data"]}),
                ..incoming_of(update_id, chat, from_id, &press["from"])
            }));
        }
    } else if let Some(reaction) = update.get("message_reaction") {
        let chat = &reaction["chat"];
        chat["id"].as_i64()?;
        if let Some(from_id) = sender(&reaction["user"], &reaction["actor_chat"]) {
            what.push(KeptWhat::Reaction(Incoming {
                reply_to: reaction["message_id"].as_i64(),
                rest: json!({
                    "old_reaction": reaction["old_reaction"],
                    "new_reaction": reaction["new_reaction"],
                }),
                ..incoming_of(update_id, chat, from_id, &reaction["user"])
            }));
        }
    } else if let Some(change) = update.get("my_chat_member") {
        let chat = &change["chat"];
        if chat["type"].as_str() != Some("private") {
            let present = in_chat(&change["new_chat_member"]);
            // Who put the bot there, not who promoted it afterwards.
            let added = present && !in_chat(&change["old_chat_member"]);
            let by = change["from"]["id"].as_i64().filter(|_| added);
            what.push(group_of(chat, present, by));
        }
    }
    Some(Kept { update_id, what })
}
