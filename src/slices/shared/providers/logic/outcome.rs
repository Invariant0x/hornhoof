//! F72: how the turn of a letter ended, for a letter that stands blocked because its answer was lost. It reads
//! what is kept (`replay.rs`) and the CLI's own journal; no model is ever asked. Only Claude Code's journal
//! settles a turn here. Kimi, Antigravity, Codex and OpenCode: a kept reply answers, a turn without one is
//! unknown.
use super::{
    super::{
        super::Dir,
        profiles::Target,
        replay::{self, Record as Kept, Replays, Trace},
        session::grant_of,
    },
    Cli, NativeLane, Progress, Record, Tail, autonomy, claude_record, fold, lane_dir, lanes_root,
    ripe,
};
use serde_json::Value;
use std::{
    collections::HashMap,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex, Weak},
    time::Duration,
};

/// The most of one journal that is read; a longer one cannot be searched whole.
const JOURNAL: u64 = 64 << 20;
/// The fewest characters of a letter that is looked for by its words.
const TOLD_APART: usize = 24;

#[derive(Debug, PartialEq, Eq)]
pub(in super::super) enum Outcome {
    Answered(String),
    Running,
    /// Proven never given to a client: it may be sent with the same id.
    NotSent,
    /// Not to be sent again; a later question may find the answer.
    Unknown,
}

pub(in super::super) struct Asked<'a> {
    pub(in super::super) agent: &'a str,
    /// The profile the letter was sent to.
    pub(in super::super) profile: &'a str,
    pub(in super::super) request: &'a str,
    pub(in super::super) letter: replay::Letter,
    /// The letter's own text, as it stands inside what was pasted.
    pub(in super::super) text: &'a str,
    /// When the letter was first handed to this slice, in ms.
    pub(in super::super) since: Option<u64>,
}

/// The line each letter's turn was last pasted into, by the letter's replay key; a line holds one.
static ASKING: LazyLock<Mutex<HashMap<String, Weak<NativeLane>>>> = LazyLock::new(Default::default);

/// Called just before the letter of `key` is pasted into `line`.
pub(in super::super) fn asking(key: String, line: &Arc<NativeLane>) {
    if let Ok(mut lines) = ASKING.lock() {
        lines.retain(|_, held| held.upgrade().is_some_and(|held| !Arc::ptr_eq(&held, line)));
        lines.insert(key, Arc::downgrade(line));
    }
}

/// Whether the line of the letter is still at its turn, however long it has been silent.
fn still_asked(key: &str) -> bool {
    let line = ASKING
        .lock()
        .ok()
        .and_then(|lines| lines.get(key).and_then(Weak::upgrade));
    line.is_some_and(|line| line.unfinished())
}

pub(in super::super) fn outcome(
    replays: &Replays,
    asked: &Asked,
    target: impl Fn(&str) -> Option<Target>,
) -> Outcome {
    // A turn moved to another profile (a reserve) is kept under that one.
    let begun = replays.begun_on(asked.agent, asked.request);
    let profile = begun.as_deref().unwrap_or(asked.profile);
    let key = replay::key(profile, asked.agent, asked.request);
    // A finished answer first; a turn still running is not judged by how long it has been silent.
    let found = kept(replays, asked, &key, profile, begun.is_some(), target);
    if found == Outcome::Unknown && still_asked(&key) {
        return Outcome::Running;
    }
    found
}

/// What is kept of the letter's turn and what the CLI's journal tells of it.
fn kept(
    replays: &Replays,
    asked: &Asked,
    key: &str,
    profile: &str,
    begun: bool,
    target: impl Fn(&str) -> Option<Target>,
) -> Outcome {
    let claude = || target(profile).filter(|target| target.kind == "claude");
    let text = asked.text.trim();
    match replays.record(key, &asked.letter) {
        Kept::Running => Outcome::Running,
        Kept::Reply(reply) => Outcome::Answered(reply),
        Kept::Unclear => Outcome::Unknown,
        Kept::Marked(trace) => {
            let Some((trace, target)) = trace.zip(claude()) else {
                return Outcome::Unknown;
            };
            let found = marked(&target, asked.agent, &trace, text);
            settle(replays, key, asked, found)
        }
        Kept::Nothing => {
            let Some(since) = asked.since else {
                return Outcome::Unknown;
            };
            // The memory comes first: a mark of this letter would be on the disk.
            if !begun && replays.remembers_since(since) {
                return Outcome::NotSent;
            }
            // Only a letter older than the marks is looked for by its words, and only one long enough to be
            // told from another: "да" stands inside "да, сделай".
            let older = replays.marking_since().is_some_and(|from| since < from);
            let target = claude().filter(|_| older && text.chars().count() >= TOLD_APART);
            let Some(target) = target else {
                return Outcome::Unknown;
            };
            let (matches, whole) = search(&target, asked.agent, text);
            let mut matches = matches.into_iter().filter(|found| found.at >= since);
            match (matches.next(), matches.next()) {
                (Some(found), None) if whole => settle(replays, key, asked, Some(found)),
                _ => Outcome::Unknown,
            }
        }
    }
}

/// One turn of a journal: the records from its message to the next one, when it was asked and how long the
/// journal has been quiet.
struct Found {
    records: Vec<Record>,
    at: u64,
    quiet: Duration,
}

/// A finished reply is kept, so that a repeat of the letter gets it; anything else stays as it was.
fn settle(replays: &Replays, key: &str, asked: &Asked, found: Option<Found>) -> Outcome {
    let Some(found) = found else {
        return Outcome::Unknown;
    };
    let progress = fold(&found.records);
    // A text with no stop on it may be the start of an answer that was cut off: it is never taken here.
    let reply = match &progress {
        Progress::Done(Ok(reply)) => Some(reply.clone()),
        Progress::Writing {
            tail: Tail::Stopped { texted: true },
            ..
        } => ripe(&progress, found.quiet).and_then(Result::ok),
        Progress::Done(Err(_)) => return Outcome::Unknown,
        _ => None,
    };
    match reply {
        Some(reply) => {
            replays.answer(key, &asked.letter, &reply);
            Outcome::Answered(reply)
        }
        None if found.quiet < super::QUIET => Outcome::Running,
        None => Outcome::Unknown,
    }
}

/// The homes a line of this agent may have written its journal in: the profile's and its own.
fn homes(target: &Target, agent: &str, own: Option<bool>) -> Vec<(Dir, PathBuf)> {
    let profile = || grant_of(&target.home);
    let line = || {
        let folder = lanes_root()
            .ok()?
            .sub(lane_dir(&target.id, agent, Cli::Claude, None))
            .ok()?;
        Some((folder, PathBuf::from(autonomy::HOME)))
    };
    match own {
        Some(false) => profile().into_iter().collect(),
        Some(true) => line().into_iter().collect(),
        None => profile().into_iter().chain(line()).collect(),
    }
}

/// Every journal file under `home` (`projects/<folder>/<session>.jsonl`).
fn journals(home: &Dir, rel: &Path) -> Vec<PathBuf> {
    let projects = rel.join("projects");
    let mut found = Vec::new();
    for folder in home.list(&projects).unwrap_or_default() {
        let folder = projects.join(folder.name);
        for file in home.list(&folder).unwrap_or_default() {
            let path = folder.join(file.name);
            if path.extension().is_some_and(|e| e == "jsonl") {
                found.push(path);
            }
        }
    }
    found
}

/// The complete lines of a journal after `from`, and how long it has been quiet. `None`: not readable whole.
fn lines(home: &Dir, path: &Path, from: u64) -> Option<(String, Duration)> {
    let meta = home.stat(path).ok()?;
    if meta.len.saturating_sub(from) > JOURNAL {
        return None;
    }
    let quiet = meta
        .modified
        .and_then(|at| at.elapsed().ok())
        .unwrap_or_default();
    let mut file = home.open_read(path).ok()?;
    file.seek(SeekFrom::Start(from)).ok()?;
    let mut bytes = Vec::new();
    file.take(JOURNAL).read_to_end(&mut bytes).ok()?;
    bytes.truncate(
        bytes
            .iter()
            .rposition(|b| *b == b'\n')
            .map_or(0, |at| at + 1),
    );
    Some((String::from_utf8_lossy(&bytes).into_owned(), quiet))
}

/// The message of a person on this line, when the line is one: its words, folder and time.
fn message(line: &str) -> Option<(String, String, u64)> {
    if claude_record(line) != Some(Record::User) {
        return None;
    }
    let v: Value = serde_json::from_str(line).ok()?;
    let content = &v["message"]["content"];
    let words = match content.as_str() {
        Some(words) => words.to_owned(),
        None => content
            .as_array()?
            .iter()
            .filter_map(|block| block["text"].as_str())
            .collect(),
    };
    let at = v["timestamp"]
        .as_str()
        .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
        .and_then(|at| u64::try_from(at.timestamp_millis()).ok())
        .unwrap_or(0);
    Some((words, v["cwd"].as_str().unwrap_or_default().to_owned(), at))
}

/// The turn that starts at `lines[0]`: up to the next message of a person.
fn turn(lines: &[&str]) -> Vec<Record> {
    let mut records = lines.iter().filter_map(|line| claude_record(line));
    let first = records.next();
    first
        .into_iter()
        .chain(records.take_while(|record| *record != Record::User))
        .collect()
}

/// The marked turn: the first message written after the mark, only if it is this letter.
fn marked(target: &Target, agent: &str, trace: &Trace, text: &str) -> Option<Found> {
    let name = format!("{}.jsonl", trace.session);
    let (home, rel) = homes(target, agent, Some(trace.own)).pop()?;
    let path = journals(&home, &rel)
        .into_iter()
        .find(|path| path.file_name().is_some_and(|f| f == name.as_str()))?;
    let (journal, quiet) = lines(&home, &path, trace.offset)?;
    let journal: Vec<&str> = journal.lines().collect();
    let start = journal.iter().position(|line| message(line).is_some())?;
    let (words, _, at) = message(journal[start])?;
    words.contains(text).then(|| Found {
        records: turn(&journal[start..]),
        at,
        quiet,
    })
}

/// Every message of this agent's own line that holds the letter, and whether every journal was read.
fn search(target: &Target, agent: &str, text: &str) -> (Vec<Found>, bool) {
    // The line's own folder tells its turns from those of other agents of the profile.
    let Ok(root) = lanes_root() else {
        return (Vec::new(), false);
    };
    let work = root
        .path()
        .join(lane_dir(&target.id, agent, Cli::Claude, None))
        .join("work");
    let (mut matches, mut whole) = (Vec::new(), true);
    for (home, rel) in homes(target, agent, None) {
        for path in journals(&home, &rel) {
            let Some((journal, quiet)) = lines(&home, &path, 0) else {
                whole = false;
                continue;
            };
            let journal: Vec<&str> = journal.lines().collect();
            for (index, line) in journal.iter().enumerate() {
                let Some((words, cwd, at)) = message(line) else {
                    continue;
                };
                if Path::new(&cwd) == work && words.contains(text) {
                    matches.push(Found {
                        records: turn(&journal[index..]),
                        at,
                        quiet,
                    });
                }
            }
        }
    }
    (matches, whole)
}

#[cfg(test)]
#[path = "../tests/outcome_tests.rs"]
mod tests;
