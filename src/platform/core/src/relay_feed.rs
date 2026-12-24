//! The feed of a group: the cursor, which lines are carried, one portion applied to a binding.

use std::{
    collections::BTreeSet,
    sync::atomic::{AtomicU64, Ordering},
};

/// After a portion of the feed: moves the cursor (the cursor the company gave, else the last line, else the
/// old one) and says whether the lines of this portion are to be carried. The first portion only sets the
/// cursor, so what was said before the binding is not poured into the service.
pub(super) fn feed_advance(
    after: &mut Option<String>,
    started: &mut bool,
    cursor: Option<String>,
    last: Option<String>,
) -> bool {
    let was = *started;
    *started = true;
    *after = cursor.or(last).or_else(|| after.take());
    was
}

/// The cursor fell out of the history, or the channel was bound or unbound again: begin at the end.
pub fn feed_restart(after: &mut Option<String>, started: &mut bool) {
    *after = None;
    *started = false;
}

/// Whether a line of the feed goes out: not one that came from this service, not one this service wrote
/// itself, and not an empty one.
pub fn carry(via: Option<&str>, service: &str, own_line: bool, text: &str) -> bool {
    via != Some(service) && !own_line && !text.trim().is_empty()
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
                text: format!("{who}: {}", field(turn, "text").unwrap_or_default()),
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

/// A line of the feed to be carried: the slice's own line, borrowed, with what the contract read from it.
pub struct FeedLine<'a, L> {
    pub line: &'a L,
    pub id: &'a str,
    pub text: &'a str,
    pub author: Option<&'a str>,
    pub agent: Option<&'a str>,
}

/// Where a binding has read the feed up to: the cursor and whether the first portion was seen.
pub struct Cursor<'a> {
    pub after: &'a mut Option<String>,
    pub started: &'a mut bool,
}

/// One portion of a group feed applied to a binding. Nothing when the binding changed meanwhile (`same_binding`
/// is false; the cursor is left as it is) or when it is the first portion (only the cursor moves). Else the
/// lines with an id and a text (`body`, else `text`) that [`carry`] lets through. The slice reads a field of its
/// line by the path of keys: `id`, `body`, `text`, `via`, `name`, `agentId`.
pub fn take_portion<'a, L>(
    same_binding: bool,
    at: Cursor<'_>,
    cursor: Option<String>,
    lines: &'a [L],
    service: &str,
    own: impl Fn(&str) -> bool,
    field: impl Fn(&'a L, &[&str]) -> Option<&'a str>,
) -> Vec<FeedLine<'a, L>> {
    if !same_binding {
        return Vec::new();
    }
    let last = lines
        .last()
        .and_then(|l| field(l, &["id"]))
        .map(str::to_owned);
    if !feed_advance(at.after, at.started, cursor, last) {
        return Vec::new();
    }
    let mut taken = Vec::new();
    for line in lines {
        let text = field(line, &["body"]).or_else(|| field(line, &["text"]));
        let (Some(id), Some(text)) = (field(line, &["id"]), text) else {
            continue;
        };
        if carry(field(line, &["via"]), service, own(id), text) {
            taken.push(FeedLine {
                line,
                id,
                text,
                author: field(line, &[NAME_KEY]),
                agent: field(line, &[AGENT_KEY]),
            });
        }
    }
    taken
}
