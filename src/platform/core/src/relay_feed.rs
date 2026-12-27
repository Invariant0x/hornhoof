//! The feed of a group: the cursor and one portion applied to a binding; a person's own dialogue.

use std::{
    collections::BTreeSet,
    sync::atomic::{AtomicU64, Ordering},
};

/// The cursor fell out of the history, or the channel was bound or unbound again: begin at the end.
pub fn feed_restart(after: &mut Option<String>, started: &mut bool) {
    *after = None;
    *started = false;
}

/// How much of an earlier conversation a service gets when it is moved there.
pub const LAST_LINES: usize = 6;

/// The turns of a person's own dialogue with an agent that are not carried yet, and what is seen now. The
/// first reading (`seen` is `None`) carries the last [`LAST_LINES`] turns, once. Only what is still in the
/// history is remembered. A turn is named by its letter and role.
pub fn new_turns<T>(
    seen: Option<&BTreeSet<String>>,
    named: impl IntoIterator<Item = (String, T)>,
) -> (BTreeSet<String>, Vec<(String, T)>) {
    let mut now = BTreeSet::new();
    let mut new = Vec::new();
    for (name, turn) in named {
        if seen.is_none_or(|s| !s.contains(&name)) {
            new.push((name.clone(), turn));
        }
        now.insert(name);
    }
    if seen.is_none() {
        new.drain(..new.len().saturating_sub(LAST_LINES));
    }
    (now, new)
}

/// Whether it is time to look at the own dialogues again (every ten seconds); marks that it was done.
pub fn own_due(last: &AtomicU64, now: u64) -> bool {
    let due = now.saturating_sub(last.load(Ordering::Relaxed)) >= 10_000;
    if due {
        last.store(now, Ordering::Relaxed);
    }
    due
}

/// One line of the own dialogue to carry: its name (letter and role), who said it and the words.
pub struct OwnLine {
    pub name: String,
    pub who: String,
    pub text: String,
}

/// The turns of a person's own dialogue with an agent (the inbox `recent` answer, read through `field`) that
/// are new, and what is seen now. What came from the service itself is there already: its answer goes back
/// with the letter.
pub fn own_lines<T>(
    known: Option<&BTreeSet<String>>,
    turns: &[T],
    field: for<'a> fn(&'a T, &str) -> Option<&'a str>,
    service: &str,
    agent: &str,
    person: &str,
) -> (BTreeSet<String>, Vec<OwnLine>) {
    let named = turns.iter().filter_map(|t| {
        let name = format!("{}-{}", field(t, "letterId")?, field(t, "role")?);
        Some((name, t))
    });
    let (seen, new) = new_turns(known, named);
    let lines = new
        .into_iter()
        .filter(|(_, turn)| field(turn, "source") != Some(service))
        .map(|(name, turn)| {
            let who = match field(turn, "role") {
                Some("assistant") => agent,
                _ => person,
            };
            OwnLine {
                name,
                who: who.to_owned(),
                text: field(turn, "text").unwrap_or_default().to_owned(),
            }
        })
        .collect();
    (seen, lines)
}

/// The id of the outgoing entry of a line, one per place and line, so a line is never queued twice.
pub fn line_out_id(place: &str, line: &str) -> String {
    format!("g-{place}-{line}")
}

/// The author of a line of a group feed. The Centre of communication writes a line's author with [`Self::fields`]
/// and [`take_portion`] reads them, so the two cannot differ.
pub enum LineAuthor<'a> {
    Agent(&'a str),
    /// The person who reads the feed.
    Me,
    Person {
        id: &'a str,
        name: &'a str,
    },
}

const AGENT_KEY: &str = "agentId";
const NAME_KEY: &str = "name";

impl<'a> LineAuthor<'a> {
    pub fn fields(&self) -> Vec<(&'static str, &'a str)> {
        match *self {
            Self::Agent(id) => vec![("who", "agent"), (AGENT_KEY, id)],
            Self::Me => vec![("who", "me")],
            Self::Person { id, name } => {
                vec![("who", "person"), ("personId", id), (NAME_KEY, name)]
            }
        }
    }
}

/// A line of the feed to be carried.
pub struct FeedLine<'a> {
    pub id: &'a str,
    pub text: &'a str,
    pub author: Option<&'a str>,
    pub agent: Option<&'a str>,
}

/// One portion of a group feed applied to a binding: the cursor moves, and the lines that go out are those with
/// words that did not come from this `service`. The first portion only moves the cursor, so what was said before
/// the binding is not poured into the service. `field` reads a line by key.
pub fn take_portion<'a, L>(
    after: &mut Option<String>,
    started: &mut bool,
    cursor: Option<String>,
    lines: &'a [L],
    service: &str,
    field: for<'b> fn(&'b L, &str) -> Option<&'b str>,
) -> Vec<FeedLine<'a>> {
    if cursor.is_some() {
        *after = cursor;
    }
    if !std::mem::replace(started, true) {
        return Vec::new();
    }
    let out = lines.iter().filter_map(|line| {
        let text = field(line, "body").filter(|t| !t.trim().is_empty())?;
        (field(line, "via") != Some(service)).then_some(FeedLine {
            id: field(line, "id")?,
            text,
            author: field(line, NAME_KEY),
            agent: field(line, AGENT_KEY),
        })
    });
    out.collect()
}
