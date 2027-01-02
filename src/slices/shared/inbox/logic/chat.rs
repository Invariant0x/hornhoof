//! The chat of the ship: a way to reach the terminals of its agents. It is five functions: `send`, `deliver`,
//! `letters`, `read_up_to` and `run`.

use super::{
    crew::{Addressed, CAPTAIN, Crew, bad, no},
    deliver::{Post, Ring},
    files,
    log::{GROUP, Kind, Letter, Log},
    ship::Ship,
};
use app_core::{access::Principal, secrets::hide};
use app_platform::ports::incoming;
use app_platform::{documents::crew_principal, errors::Refusal, storage::StoreError, work::valid_id};
use axum::http::StatusCode;
use rand_core::{OsRng, RngCore};
use serde::Deserialize;
use serde_json::Value;
use std::sync::{Arc, Mutex, PoisonError};
use tokio::sync::watch;

pub struct Chat {
    pub ship: Arc<dyn Ship>,
    log: Mutex<Option<Log>>,
    pub post: Post,
    /// Another number each time there is something new to show.
    pub news: watch::Sender<u64>,
}

/// What somebody sends.
#[derive(Default, Deserialize)]
pub struct Draft {
    pub id: Option<String>,
    pub to: Vec<String>,
    #[serde(default)]
    pub text: String,
    pub below: Option<String>,
    pub via: Option<String>,
    /// Files that an agent passes on, each by its id or name.
    #[serde(default)]
    pub files: Vec<String>,
    pub on: Option<String>,
    #[serde(default)]
    pub reaction: bool,
    /// Only the ship says so, of the first words that a core tells.
    #[serde(skip)]
    pub first: bool,
}

/// Which letters somebody asks for: those of one talk, those that an agent has not answered, or all they may see.
#[derive(Default, Deserialize)]
pub struct Ask {
    pub with: Option<String>,
    #[serde(rename = "box")]
    pub of_box: Option<String>,
    pub before: Option<u64>,
    pub after: Option<u64>,
    pub limit: Option<usize>,
}

pub fn unwritten(error: StoreError) -> Refusal {
    let status = match error.is_quota() {
        true => StatusCode::INSUFFICIENT_STORAGE,
        false => StatusCode::INTERNAL_SERVER_ERROR,
    };
    no(status, "storage_error", &error.to_string())
}

impl Chat {
    pub fn new(ship: Box<dyn Ship>) -> Self {
        Self {
            ship: ship.into(),
            log: Mutex::new(None),
            post: Post::default(),
            news: watch::Sender::new(app_core::clock::now_ms()),
        }
    }

    /// Writes one letter down, and hands it to every agent it is for. The same letter under its id again gets the one
    /// that is there.
    pub fn send(&self, who: &Principal, draft: Draft) -> Result<Letter, Refusal> {
        let line = |said: Option<String>| match said {
            Some(said) => valid_id(&said)
                .map(|said| Some(said.to_owned()))
                .ok_or_else(|| bad("`id` and `via` are one line each, of at most 128 characters")),
            None => Ok(None),
        };
        let (id, via) = (line(draft.id)?, line(draft.via)?);
        let id = id.unwrap_or_else(|| format!("{:016x}", OsRng.next_u64()));
        let (letter, agents) = self.with(|log, crew| {
            // Its writer too: an answer may end what stood open with them.
            let agents = |l: &Letter| {
                let them = l.to.iter().chain(&l.also).chain([&l.from.id]);
                them.filter(|id| crew.is_agent(id)).cloned().collect::<Vec<_>>()
            };
            let from = crew.writer(who)?;
            let id = log.id_for(&from.id, &id);
            let said = (&*draft.text, draft.reaction);
            let Addressed { to, also, to_all } = crew.addressed(log, &from, &draft.to, said)?;
            let mut text = draft.text;
            if from.kind == Kind::Agent {
                text = hide(&text, "[private]");
            }
            // A person's words are all of their letter.
            let below = draft.below.filter(|_| from.kind == Kind::Agent);
            let below = below.map(|below| hide(&below, "[private]"));
            if let Some(there) = log.letter(&id) {
                // The lines of its files aside: a repeat brings them again, under other ids.
                let words = incoming::trailing(&text).0;
                // Who is to answer in a group may be another by now.
                let same = match there.group() {
                    Some(group) => to.iter().any(|one| one == group),
                    None => there.to == to,
                };
                if !same || incoming::trailing(&there.text).0 != words {
                    let used = "another letter has this id; send this one with a new id";
                    return Err(no(StatusCode::CONFLICT, "used_id", used));
                }
                return Ok((there.clone(), agents(there)));
            }
            if from.kind == Kind::Agent {
                let group = to.iter().find(|to| to.starts_with(GROUP));
                for file in &draft.files {
                    let passed = (&*from.id, &**file, &**group.unwrap_or(&to[0]));
                    text = format!("{text}\n{}", files::hand(&*self.ship, who, crew, passed)?);
                }
            }
            if text.trim().is_empty() {
                return Err(bad("a letter needs words or a file"));
            }
            let person = from.kind == Kind::Person;
            let letter = Letter {
                id,
                from,
                to,
                also,
                to_all,
                text,
                below,
                at: 0,
                via,
                on: draft.on,
                reaction: draft.reaction,
                first: draft.first,
            };
            let mut add = |letter| log.add(letter).map_err(unwritten);
            let letter = match person {
                true => files::bind(&*self.ship, who, crew, letter, add)?,
                false => add(letter)?,
            };
            let agents = agents(&letter);
            Ok((letter, agents))
        })?;
        self.tell();
        for agent in agents {
            self.ring(Ring::Agent(agent));
        }
        Ok(letter)
    }

    /// The event `agent.said` of a core: the first words of an agent on a person's letter, as a letter of its own.
    /// Told again, it is the letter that is there.
    pub fn said(&self, said: &Value) {
        let field = |key: &str| said[key].as_str().unwrap_or_default();
        let agent = field("agent_id");
        // In a turn that holds more they may be about that: then they are for the captain, while nobody else asks there.
        let alone = said["alone"] == true;
        if !alone && (field("reply_ref") != CAPTAIN || !self.only_captain_asks(agent)) {
            return;
        }
        let draft = Draft {
            id: Some(format!("first-{}", field("delivery_id"))),
            to: vec![field("reply_ref").to_owned()],
            text: field("text").to_owned(),
            first: true,
            ..Draft::default()
        };
        if let Err((_, refused)) = self.send(&crew_principal(agent, agent), draft) {
            eprintln!("inbox: the first words of {agent} are not kept: {}", refused["error"]);
        }
    }

    /// A page of what somebody may see, oldest first, and whether there is more: the first letters after `after`,
    /// else the last ones before `before`. About `bytes` of words at most, but always one letter whole.
    pub fn letters(
        &self,
        who: &Principal,
        ask: &Ask,
        bytes: usize,
    ) -> Result<(Vec<Letter>, bool), Refusal> {
        self.with(|log, crew| {
            let me = crew.writer(who)?;
            let (after, before) = (ask.after.unwrap_or(0), ask.before.unwrap_or(u64::MAX));
            let all = || log.letters().filter(|l| after < l.at && l.at < before);
            let mut found: Vec<&Letter> = match (&ask.of_box, &ask.with) {
                (Some(agent), _) if me.id == CAPTAIN => {
                    let open = log.open_of(agent).into_iter().filter(|open| !open.answered);
                    let shown = |l: &&Letter| {
                        after < l.at && l.at < before && crew.may_read(CAPTAIN, l)
                    };
                    open.map(|open| open.letter).filter(shown).collect()
                }
                (Some(_), _) => {
                    let words = "only the captain looks into the box of an agent";
                    return Err(no(StatusCode::FORBIDDEN, "forbidden", words));
                }
                (None, Some(with)) => {
                    let with = crew.talk(&me, with)?;
                    all().filter(|l| l.in_talk(&me.id, with)).collect()
                }
                (None, None) => all().filter(|l| crew.may_see(&me.id, l)).collect(),
            };
            let backwards = ask.after.is_none();
            if backwards {
                found.reverse();
            }
            let mut size = 0;
            let fits = found
                .iter()
                .take(ask.limit.unwrap_or(usize::MAX))
                .take_while(|l| {
                    size += l.text.len() + l.below.as_ref().map_or(0, String::len);
                    size <= bytes
                });
            let fits = fits.count().max(1);
            let more = found.len() > fits;
            found.truncate(fits);
            if backwards {
                found.reverse();
            }
            Ok((found.into_iter().cloned().collect(), more))
        })
    }

    /// Somebody has seen a talk up to here.
    pub fn read_up_to(&self, who: &Principal, with: &str, at: u64) -> Result<(), Refusal> {
        let new = self.with(|log, crew| {
            let me = crew.writer(who)?;
            let talk = crew.talk(&me, with)?;
            let read = log.change(|state| {
                let seen = state.seen.entry(me.id.clone()).or_default();
                let seen = seen.entry(talk.to_owned()).or_default();
                *seen = at.max(*seen);
            });
            read.map_err(unwritten)
        })?;
        if new {
            self.tell();
        }
        Ok(())
    }

    /// Works on the log, one at a time, with the crew as it is now.
    pub fn with<T>(
        &self,
        work: impl FnOnce(&mut Log, &Crew) -> Result<T, Refusal>,
    ) -> Result<T, Refusal> {
        let mut log = self.log.lock().unwrap_or_else(PoisonError::into_inner);
        let log = match &mut *log {
            Some(log) => log,
            unread => unread.insert(self.ship.store().and_then(Log::open).map_err(unwritten)?),
        };
        let crew = Crew::read(&*self.ship, &log.state.groups)?;
        work(log, &crew)
    }

    /// There is something new to show.
    pub fn tell(&self) {
        self.news.send_modify(|n| *n += 1);
    }
}
