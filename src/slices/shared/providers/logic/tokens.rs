//! What each subscription spent, in tokens: sums per hour in `tokens.json` of the profile's folder, older ones
//! folded together. Sums of the folders it moved from are kept beside this folder's own.
//!
//! Claude's and Codex's are read from their own journals, from the mark of the last reading, so what a person
//! types in a terminal counts too. A model over a key or a local one keeps no
//! journal: its counts come from the answer. A count a program does not tell stays null.

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, ErrorKind, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

use super::super::{Dir, Kind};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub(super) const FILE: &str = "tokens.json";
const HOUR: u64 = 3600;
const DAY: u64 = 24 * HOUR;
/// Older hours go into `old`: the longest period is 30 days back from a midnight up to a day ago.
const KEPT: u64 = 31 * DAY;
/// The most of one answer looked at for its usage.
const ANSWER_LINE: usize = 1 << 20;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Counts {
    pub(super) input: Option<u64>,
    pub(super) output: Option<u64>,
    pub(super) cache_read: Option<u64>,
    pub(super) cache_write: Option<u64>,
}

impl Counts {
    fn add(&mut self, other: Self) {
        let sum = |a: Option<u64>, b: Option<u64>| match (a, b) {
            (Some(a), Some(b)) => Some(a.saturating_add(b)),
            (a, b) => a.or(b),
        };
        self.input = sum(self.input, other.input);
        self.output = sum(self.output, other.output);
        self.cache_read = sum(self.cache_read, other.cache_read);
        self.cache_write = sum(self.cache_write, other.cache_write);
    }
}

/// Anthropic's usage (Claude Code, a Messages answer): its input leaves the cache out.
pub(super) fn anthropic(usage: &Value) -> Counts {
    Counts {
        input: usage["input_tokens"].as_u64(),
        output: usage["output_tokens"].as_u64(),
        cache_read: usage["cache_read_input_tokens"].as_u64(),
        cache_write: usage["cache_creation_input_tokens"].as_u64(),
    }
}

/// OpenAI's usage (Codex, a Responses or a Chat Completions answer): its input counts the part read from the cache
/// and the part written there too (codex-rs `parses_cache_write_token_usage`: 100 = 40 cached + 60 written).
pub(super) fn openai(usage: &Value) -> Counts {
    let chat = usage.get("prompt_tokens").is_some();
    let (read, output, details) = match chat {
        true => (
            "prompt_tokens",
            "completion_tokens",
            "prompt_tokens_details",
        ),
        false => ("input_tokens", "output_tokens", "input_tokens_details"),
    };
    let cache_read = usage["cached_input_tokens"]
        .as_u64()
        .or_else(|| usage[details]["cached_tokens"].as_u64());
    let cache_write = usage["cache_write_input_tokens"]
        .as_u64()
        .or_else(|| usage[details]["cache_write_tokens"].as_u64());
    let cached = cache_read
        .unwrap_or(0)
        .saturating_add(cache_write.unwrap_or(0));
    Counts {
        input: usage[read].as_u64().map(|n| n.saturating_sub(cached)),
        output: usage[output].as_u64(),
        cache_read,
        cache_write,
    }
}

/// How far one journal was counted.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Mark {
    offset: u64,
    /// The latest time counted: a journal that became shorter is counted again only after it.
    at: u64,
    /// Claude repeats a message for every block: the last ids counted.
    seen: Vec<String>,
    /// Codex repeats a report: its running total at the last one counted.
    total: u64,
}

/// What one folder counted, as it travels with a subscription that moved.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Sums {
    hours: BTreeMap<u64, Counts>,
    old: Counts,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Spent {
    /// By the hour since 1970, so that the viewer's midnight may start today.
    hours: BTreeMap<u64, Counts>,
    old: Counts,
    files: BTreeMap<String, Mark>,
    /// What tells this folder's own sums from another's, given when they are first sent.
    id: String,
    /// The sums of the folders it moved from, by their `id`.
    moved: BTreeMap<String, Sums>,
}

impl Spent {
    fn add(&mut self, at: u64, counts: Counts) {
        self.hours.entry(at / HOUR).or_default().add(counts);
    }

    fn fold(&mut self, now: u64) {
        fold(&mut self.hours, &mut self.old, now);
        for sums in self.moved.values_mut() {
            fold(&mut sums.hours, &mut sums.old, now);
        }
    }
}

fn fold(hours: &mut BTreeMap<u64, Counts>, old: &mut Counts, now: u64) {
    let kept = hours.split_off(&(now.saturating_sub(KEPT) / HOUR));
    for (_, counts) in std::mem::replace(hours, kept) {
        old.add(counts);
    }
}

fn now() -> u64 {
    chrono::Utc::now().timestamp().max(0) as u64
}

/// One writer of a profile's file at a time; a long first reading holds back its own profile only.
fn lock(home: &Path) -> Arc<Mutex<()>> {
    static LOCKS: LazyLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> =
        LazyLock::new(Default::default);
    let mut locks = LOCKS.lock().unwrap_or_else(|e| e.into_inner());
    locks.entry(home.to_owned()).or_default().clone()
}

fn folder(home: &Path) -> Option<Dir> {
    let (dir, rel) = super::session::grant_of(home)?;
    dir.sub(rel).ok()
}

/// `None`: there are sums and they cannot be read now, which is no «nothing spent»: nothing is written then.
fn load(home: &Dir) -> Option<Spent> {
    match home.read(FILE) {
        Ok(bytes) => serde_json::from_slice(&bytes).ok(),
        Err(e) if e.kind() == ErrorKind::NotFound => Some(Spent::default()),
        Err(_) => None,
    }
}

/// `with` answers `None` when it could not look: the sums stay as they were. `true`: they are saved.
fn change(home: &Path, with: impl FnOnce(&Dir, &mut Spent) -> Option<()>) -> bool {
    let held = lock(home);
    let _held = held.lock().unwrap_or_else(|e| e.into_inner());
    let Some(dir) = folder(home) else {
        return false;
    };
    let Some(mut spent) = load(&dir) else {
        return false;
    };
    if with(&dir, &mut spent).is_none() {
        return false;
    }
    spent.fold(now());
    let saved =
        serde_json::to_vec(&spent).is_ok_and(|bytes| dir.write(FILE, &bytes, 0o600).is_ok());
    if !saved {
        eprintln!("[providers] the spent tokens were not saved");
    }
    saved
}

/// Everything this folder holds, by the folder that counted it, for where the subscription moved to.
/// Sums that cannot be read are given as none, or their sign-in would never leave. `None`: not kept now.
pub(super) fn give(home: &Path, kind: &str) -> Option<BTreeMap<String, Sums>> {
    if folder(home).is_some_and(|dir| load(&dir).is_none()) {
        return Some(BTreeMap::new());
    }
    catch_up(home, kind);
    let mut all = None;
    let saved = change(home, |_, spent| {
        if spent.id.is_empty() {
            spent.id = format!("{:016x}", OsRng.next_u64());
        }
        let mut sums = spent.moved.clone();
        if !spent.hours.is_empty() || spent.old != Counts::default() {
            let (hours, old) = (spent.hours.clone(), spent.old);
            sums.insert(spent.id.clone(), Sums { hours, old });
        }
        all = Some(sums);
        Some(())
    });
    all.filter(|_| saved)
}

/// Each folder's sums replace what was told of it before, so a repeat changes nothing; this folder's own, come
/// back to it, are left out. `false`: not kept.
pub(super) fn take(home: &Path, told: BTreeMap<String, Sums>) -> bool {
    change(home, |_, spent| {
        let own = &spent.id;
        spent
            .moved
            .extend(told.into_iter().filter(|(id, _)| id != own));
        Some(())
    })
}

/// What one answer told it spent, now. Written off a runtime's thread, where there is one.
pub(super) fn spent(home: &Path, counts: Counts) {
    if counts == Counts::default() {
        return;
    }
    let home = home.to_owned();
    let write = move || {
        change(&home, |_, spent| {
            spent.add(now(), counts);
            Some(())
        });
    };
    match tokio::runtime::Handle::try_current() {
        Ok(runtime) => drop(runtime.spawn_blocking(write)),
        Err(_) => write(),
    }
}

/// The journals of a profile's program, and what reads a line of them.
fn journals(kind: &str) -> Option<(&'static str, &'static str, Line)> {
    match kind {
        "claude" => Some(("projects", "", claude_line)),
        "plan" => Some(("sessions", "", codex_line)),
        "kimi" => Some(("sessions", "wire.jsonl", kimi_line)),
        // Its chunks and its short transcript beside the full one tell the same answers again.
        "antigravity" => Some((
            ".gemini/antigravity-cli/brain",
            "transcript_full.jsonl",
            antigravity_line,
        )),
        _ => None,
    }
}

type Line = fn(&[u8], &mut Mark) -> Option<(u64, Counts)>;

fn timed(line: &[u8]) -> Option<(u64, Value)> {
    let value: Value = serde_json::from_slice(line).ok()?;
    let at = chrono::DateTime::parse_from_rfc3339(value["timestamp"].as_str()?).ok()?;
    Some((at.timestamp().max(0) as u64, value))
}

fn has(line: &[u8], word: &[u8]) -> bool {
    line.windows(word.len()).any(|w| w == word)
}

fn claude_line(line: &[u8], mark: &mut Mark) -> Option<(u64, Counts)> {
    if !has(line, b"\"usage\"") {
        return None;
    }
    let (at, value) = timed(line)?;
    let message = &value["message"];
    let id = message["id"].as_str()?;
    if value["type"] != "assistant" || mark.seen.iter().any(|seen| seen == id) {
        return None;
    }
    // Blocks of a few messages may come in turns, when tools run side by side.
    mark.seen.push(id.to_owned());
    if mark.seen.len() > 16 {
        mark.seen.remove(0);
    }
    Some((at, anthropic(&message["usage"])))
}

fn codex_line(line: &[u8], mark: &mut Mark) -> Option<(u64, Counts)> {
    if !has(line, b"\"token_count\"") {
        return None;
    }
    let (at, value) = timed(line)?;
    let info = &value["payload"]["info"];
    let total = info["total_token_usage"]["total_tokens"].as_u64()?;
    if value["type"] != "event_msg" || total <= mark.total {
        return None;
    }
    mark.total = total;
    Some((at, openai(&info["last_token_usage"])))
}

/// Kimi Code's `usage.record`, one for each answer (2.10.0, main.mjs `UsageRecord`): `inputOther` is the new input.
fn kimi_line(line: &[u8], _: &mut Mark) -> Option<(u64, Counts)> {
    if !has(line, b"\"usage.record\"") {
        return None;
    }
    let value: Value = serde_json::from_slice(line).ok()?;
    if value["type"] != "usage.record" {
        return None;
    }
    let usage = &value["usage"];
    let counts = Counts {
        input: usage["inputOther"].as_u64(),
        output: usage["output"].as_u64(),
        cache_read: usage["inputCacheRead"].as_u64(),
        cache_write: usage["inputCacheCreation"].as_u64(),
    };
    Some((value["time"].as_u64()? / 1000, counts))
}

/// A step of Antigravity's journal that asked the model. Its `input_tokens` is the new input alone, unlike the
/// print run's: what was read from the cache is mostly larger than it.
fn antigravity_line(line: &[u8], _: &mut Mark) -> Option<(u64, Counts)> {
    if !has(line, b"\"input_tokens\"") {
        return None;
    }
    let value: Value = serde_json::from_slice(line).ok()?;
    let at = chrono::DateTime::parse_from_rfc3339(value["created_at"].as_str()?).ok()?;
    let counts = Counts {
        input: Some(value["input_tokens"].as_u64()?),
        output: value["output_tokens"].as_u64(),
        cache_read: value["cache_read_tokens"].as_u64(),
        cache_write: None,
    };
    Some((at.timestamp().max(0) as u64, counts))
}

/// Every journal below `rel` (`named`: only the files of that name), with its length. `None`: a folder did not list, so what is gone is not known.
fn files(
    dir: &Dir,
    rel: &Path,
    named: &str,
    depth: u8,
    found: &mut Vec<(PathBuf, u64)>,
) -> Option<()> {
    let entries = match dir.list(rel) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Some(()),
        Err(_) => return None,
    };
    for entry in entries {
        let path = rel.join(&entry.name);
        if entry.kind == Kind::Dir && depth < 8 {
            files(dir, &path, named, depth + 1, found)?;
        } else if path.extension().is_some_and(|e| e == "jsonl")
            && (named.is_empty() || entry.name == *named)
        {
            match dir.stat(&path) {
                Ok(meta) if meta.is_file() => found.push((path, meta.len)),
                Ok(_) => {}
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Err(_) => return None,
            }
        }
    }
    Some(())
}

/// Counts the whole lines of one journal past its mark.
fn read_journal(dir: &Dir, path: &Path, len: u64, line: Line, mark: &mut Mark, spent: &mut Spent) {
    if len == mark.offset {
        return;
    }
    // Opened first: a mark is taken back only for a journal that is then read.
    let Ok(mut file) = dir.open_read(path) else {
        return;
    };
    // Shorter than it was: read anew, and only what is later than what was counted.
    let after = if len < mark.offset {
        *mark = Mark {
            at: mark.at,
            ..Mark::default()
        };
        mark.at
    } else {
        0
    };
    if file.seek(SeekFrom::Start(mark.offset)).is_err() {
        return;
    }
    let mut reader = BufReader::new(file);
    let mut text = Vec::new();
    loop {
        text.clear();
        match reader.read_until(b'\n', &mut text) {
            Ok(n) if n > 0 && text.ends_with(b"\n") => mark.offset += n as u64,
            // The end, or a line still being written.
            _ => return,
        }
        if let Some((at, counts)) = line(&text, mark)
            && (after == 0 || at > after)
        {
            mark.at = mark.at.max(at);
            spent.add(at, counts);
        }
    }
}

/// Counts what the profile's journals hold past their marks. Blocking.
pub(super) fn catch_up(home: &Path, kind: &str) {
    let Some((root, named, line)) = journals(kind) else {
        return;
    };
    change(home, |dir, spent| {
        let mut found = Vec::new();
        files(dir, Path::new(root), named, 0, &mut found)?;
        let mut marks = std::mem::take(&mut spent.files);
        for (path, len) in found {
            let name = path.to_string_lossy().into_owned();
            // A journal that is gone takes its mark with it.
            let mut mark = marks.remove(&name).unwrap_or_default();
            read_journal(dir, &path, len, line, &mut mark, spent);
            spent.files.insert(name, mark);
        }
        Some(())
    });
}

/// [`catch_up`] off the caller's way.
pub(super) fn later(home: &Path, kind: &str) {
    let (home, kind) = (home.to_owned(), kind.to_owned());
    tokio::task::spawn_blocking(move || catch_up(&home, &kind));
}

/// The sums as the card shows them; `since` is the viewer's last midnight.
pub(super) fn report(home: &Path, kind: &str, since: u64) -> Value {
    if journals(kind).is_none() && !super::runtime::keeps(kind) {
        return json!({ "available": false });
    }
    // Sums that cannot be read are a dash, not zeros: the card names this computer beside the others' sum.
    let Some(spent) = folder(home).and_then(|dir| load(&dir)) else {
        return json!({ "available": false, "unread": true });
    };
    let from = |start: u64| {
        let mut sum = Counts::default();
        std::iter::once(&spent.hours)
            .chain(spent.moved.values().map(|sums| &sums.hours))
            .flat_map(|hours| hours.range(start / HOUR..))
            .for_each(|(_, counts)| sum.add(*counts));
        sum
    };
    let mut all = spent.old;
    spent.moved.values().for_each(|sums| all.add(sums.old));
    all.add(from(0));
    // A program that has told nothing yet has no block of empty numbers either.
    if all == Counts::default() {
        return json!({ "available": false });
    }
    // A count the program tells at all is a number in every period, nothing spent being 0.
    let shown = |mut sum: Counts| {
        let told = |sum: Option<u64>, ever: Option<u64>| sum.or(ever.map(|_| 0));
        sum.input = told(sum.input, all.input);
        sum.output = told(sum.output, all.output);
        sum.cache_read = told(sum.cache_read, all.cache_read);
        sum.cache_write = told(sum.cache_write, all.cache_write);
        sum
    };
    json!({
        "available": true,
        "today": shown(from(since)),
        "week": shown(from(since.saturating_sub(6 * DAY))),
        "month": shown(from(since.saturating_sub(29 * DAY))),
        "all": all,
    })
}

/// Reads the usage out of an answer as it goes past, a stream of events or one body, and counts it when
/// dropped: an answer cut short still spent what it told.
pub(super) struct Meter {
    home: Option<PathBuf>,
    line: Vec<u8>,
    usage: Map<String, Value>,
}

impl Meter {
    pub(super) fn new(home: Option<&Path>) -> Self {
        Self {
            home: home.map(Path::to_owned),
            line: Vec::new(),
            usage: Map::new(),
        }
    }

    pub(super) fn push(&mut self, bytes: &[u8]) {
        for part in bytes.split_inclusive(|b| *b == b'\n') {
            if self.line.len() + part.len() <= ANSWER_LINE {
                self.line.extend_from_slice(part);
            }
            // An answer that is one JSON body may be spread over lines: it is kept whole. No event starts so.
            if part.ends_with(b"\n") && !self.line.starts_with(b"{") {
                self.take();
                self.line.clear();
            }
        }
    }

    /// A later event tells more of the same answer: its counts replace the earlier ones.
    fn take(&mut self) {
        if !has(&self.line, b"\"usage\"") {
            return;
        }
        let line = self.line.strip_prefix(b"data:").unwrap_or(&self.line);
        let Ok(value) = serde_json::from_slice::<Value>(line) else {
            return;
        };
        for usage in [
            &value["usage"],
            &value["message"]["usage"],
            &value["response"]["usage"],
        ] {
            for (name, count) in usage.as_object().into_iter().flatten() {
                if !count.is_null() {
                    self.usage.insert(name.clone(), count.clone());
                }
            }
        }
    }

    fn counts(&mut self) -> Counts {
        self.take();
        let usage = Value::Object(std::mem::take(&mut self.usage));
        match usage.get("prompt_tokens").is_some() || usage.get("input_tokens_details").is_some() {
            true => openai(&usage),
            false => anthropic(&usage),
        }
    }
}

impl Drop for Meter {
    fn drop(&mut self) {
        let Some(home) = self.home.take() else { return };
        spent(&home, self.counts());
    }
}

#[cfg(test)]
#[path = "../tests/tokens_tests.rs"]
mod tests;
