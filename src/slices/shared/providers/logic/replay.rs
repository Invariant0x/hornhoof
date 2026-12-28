//! A letter's request id makes a chat repeat safe, also across a restart.
//!
//! The same request id for the same profile and agent never reaches the model twice: a repeat while
//! the first call is running is refused, a repeat after it returns the reply that was already paid
//! for, including a reply that arrived during a pause. The same request id given with another letter
//! (another task or turn on it) is refused, never answered with the first one's reply (Liza, R6). The reply is written to the private data
//! directory (owner-only directory and file, nothing in any log) before it is handed back, so a
//! restart of the server keeps it. A kept reply expires after a day, and the directory is bounded by
//! count and size; the oldest go first.
//!
//! A turn given to a fleet machine is answered elsewhere, maybe after a restart of this server. Before its
//! lane is given the letter is marked started, in the same folder and under the same bounds; the reply takes the
//! mark's place. While only the mark is there, a repeat, of a chat too, is told the outcome is unknown.
//!
//! A turn of this server is marked the same way just before its client is asked, with where its answer will be
//! written ([`Trace`]), so that the outcome of the letter can be found later (`outcome.rs`). The mark is on the
//! disk before the client is asked, so for a letter handed over since this installation marks ([`SINCE`], and
//! after the newest record swept to make room, [`SWEPT`]) the absence of a record proves it was never given.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex},
};

use super::super::{Dir, Kind};

use app_core::clock::now_ms;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const MAX_KEPT: usize = 256;
const MAX_KEPT_BYTES: u64 = 8 << 20;
const MAX_REPLY_BYTES: usize = app_platform::TEXT_BYTES;
const LIFETIME_MS: u64 = 24 * 60 * 60 * 1000;
const NOT_MARKED: &str = "Could not record the turn's mark, the turn was not started";
const FOLDER: &str = "replies";
/// Called just before a client is asked, with where its turn can be found again (F72).
pub(super) type Sent<'a> = dyn FnMut(Option<Trace>) -> Result<(), String> + Send + 'a;

/// The session of the mark of a turn the core's program has: the turn's id follows.
pub(super) const PROGRAM_TURN: &str = "program:";
/// Beside the records: the time since which this installation marks every turn, written once.
const SINCE: &str = "replies/marking-since";
/// The time of the newest record that was removed to keep the bounds.
const SWEPT: &str = "replies/swept";

/// Why a repeat of a request id gets no reply, `(code, words)`: the same for a chat and for a fleet machine.
pub(super) const MISMATCH: (&str, &str) = (
    "request_mismatch",
    "This requestId is already given to another letter (another task or turn)",
);
pub(super) const UNKNOWN: (&str, &str) = (
    "outcome_unknown",
    "The previous request may have run and been paid for. To get an answer, take the letter off the queue and send it again: it may cost once more.",
);

#[derive(Serialize, Deserialize)]
struct Kept {
    at: u64,
    reply: String,
    /// The letter the reply was paid for (a reply kept before letters were: one with no task).
    #[serde(default)]
    letter: Letter,
    /// The mark of a turn given to a client and not answered yet: `reply` is empty.
    #[serde(default)]
    started: bool,
    /// Whose letter it is, to find it under whatever profile it was given to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    of: Option<Of>,
    /// Where the answer of a marked turn of this server is written, when its client keeps a journal we read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    trace: Option<Trace>,
}

/// When this server last ended the lines of an agent on a profile: (profile, agent).
static CUT: LazyLock<Mutex<HashMap<(String, String), u64>>> = LazyLock::new(Default::default);

#[derive(Serialize, Deserialize)]
struct Of {
    profile: String,
    agent: String,
    request: String,
}

impl Of {
    /// From a key ([`key`]).
    fn key(key: &str) -> Option<Self> {
        let mut parts = key.split('\0').map(str::to_owned);
        Some(Self {
            profile: parts.next()?,
            agent: parts.next()?,
            request: parts.next()?,
        })
    }
}

/// The session of a mark of a turn on another installation's line: it keeps no journal to read.
pub(super) const FLEET_LINE: &str = "fleet-line";

/// The place of a turn in a client's journal (Claude Code, Codex): the session and the journal's length before
/// the letter.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Trace {
    pub(super) session: String,
    pub(super) offset: u64,
    /// The folder of a line that keeps the journal in itself, when the profile does not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) store: Option<String>,
}

/// Liza (R6, 4): what a request id is given with beside its profile and agent (which are in the key):
/// the task and whose turn on it. A repeat with another one is not that letter.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Letter {
    #[serde(default)]
    task: Option<String>,
    #[serde(default)]
    turn: Option<String>,
    /// The hash of the letter's words, where the caller says them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    words: Option<String>,
}

impl Letter {
    pub(super) fn of(task: Option<&str>, turn: Option<&str>) -> Self {
        Self {
            task: task.map(str::to_owned),
            turn: turn.map(str::to_owned),
            words: None,
        }
    }

    pub(super) fn saying(mut self, words: Option<&str>) -> Self {
        self.words =
            words.map(|w| app_platform::ports::linking::hex(&Sha256::digest(w.as_bytes())));
        self
    }

    /// Whether this may be the same letter: words that either side did not say tell nothing apart.
    fn fits(&self, other: &Self) -> bool {
        let words = self.words.as_ref().zip(other.words.as_ref());
        self.task == other.task && self.turn == other.turn && words.is_none_or(|(a, b)| a == b)
    }
}

struct Shared {
    running: Mutex<HashMap<String, Letter>>,
    /// The folder the `replies` folder lives in. `None`: the provider's private grant (`<private>/provider`),
    /// looked up when needed; a test gives a folder of its own.
    dir: Option<Dir>,
    clock: fn() -> u64,
    /// When this process took up the marks. A test's own folder: after every mark, unless it says otherwise.
    born: u64,
}

#[derive(Clone)]
pub(super) struct Replays(Arc<Shared>);

/// One state for the whole process: a chat, a fleet machine's turn and a question about an outcome see the
/// same running turns and the same letters begun.
static PROCESS: LazyLock<Arc<Shared>> = LazyLock::new(|| {
    Arc::new(Shared {
        running: Mutex::default(),
        dir: None,
        clock: now_ms,
        born: now_ms(),
    })
});

impl Default for Replays {
    fn default() -> Self {
        Self(PROCESS.clone())
    }
}

pub(super) enum Begin {
    Fresh(Guard),
    Done(String),
    Running,
    /// The request id was given with another letter (another task or turn): refused.
    Mismatch,
    /// The letter was given to a fleet machine and no reply came: nothing is asked of the model.
    Unknown,
}

/// What the disk holds for a request id given with a letter.
pub(super) enum Known {
    Reply(String),
    /// Kept or marked for another letter.
    Mismatch,
    /// Only the mark of a turn given to a client.
    Unknown,
}

/// What this server knows of one letter, for a question about its outcome.
pub(super) enum Record {
    /// A turn of it runs now.
    Running,
    Reply(String),
    /// Marked, no reply kept.
    Marked(Option<Trace>),
    /// Kept for another letter, or kept and unreadable.
    Unclear,
    Nothing,
}

pub(super) struct Guard {
    owner: Replays,
    key: String,
    letter: Letter,
    finished: bool,
}

pub(super) fn key(profile: &str, agent: &str, request: &str) -> String {
    let epoch = app_core::exclusion::memory_reset_at(agent);
    let key = format!("{profile}\u{0}{agent}\u{0}{request}");
    if epoch > 0 {
        format!("{key}\u{0}{epoch}")
    } else {
        key
    }
}

impl Replays {
    /// Replies kept in `dir/replies` (a test's own folder).
    #[cfg(test)]
    pub(super) fn in_dir(dir: Dir) -> Self {
        Self::with_clock(dir, now_ms)
    }

    #[cfg(test)]
    pub(super) fn with_clock(dir: Dir, clock: fn() -> u64) -> Self {
        let replays = Self(Arc::new(Shared {
            running: Mutex::default(),
            dir: Some(dir),
            clock,
            born: u64::MAX,
        }));
        replays.marking_since();
        replays
    }

    /// Whether the mark of `key`, else a letter handed over at `since`, is of an earlier process: its client is
    /// gone with it (the container of a server ends with everything in it).
    pub(super) fn earlier(&self, key: &str, since: Option<u64>) -> bool {
        let at = self.read(key).map(|kept| kept.at).or(since);
        let cut = Of::key(key).and_then(|of| {
            let cut = CUT.lock().ok()?;
            cut.get(&(of.profile, of.agent)).copied()
        });
        at.is_some_and(|at| at < self.0.born || cut.is_some_and(|cut| at <= cut))
    }

    /// The folder that holds `replies`, through the platform (no link is followed below it).
    fn parent(&self) -> Option<Dir> {
        match &self.0.dir {
            Some(dir) => dir.try_clone().ok(),
            None => super::super::resources().dir("private").ok(),
        }
    }

    /// `replies/<sha256 of the key>.json`, relative to [`Self::parent`].
    fn file(key: &str) -> PathBuf {
        let hash = app_platform::ports::linking::hex(&Sha256::digest(key.as_bytes()));
        Path::new(FOLDER).join(format!("{hash}.json"))
    }

    /// Test fixture for a letter with no task.
    #[cfg(test)]
    pub(super) fn begin(&self, key: String) -> Begin {
        self.begin_letter(key, Letter::default())
    }

    /// The request id `key` given with `letter`: its kept reply only for the same letter, and a repeat of
    /// another letter while it runs or after is [`Begin::Mismatch`].
    pub(super) fn begin_letter(&self, key: String, letter: Letter) -> Begin {
        let Ok(mut running) = self.0.running.lock() else {
            return Begin::Fresh(Guard::new(self.clone(), key, letter));
        };
        // A running turn is marked too: it is busy, not unknown.
        if let Some(first) = running.get(&key) {
            return if first.fits(&letter) {
                Begin::Running
            } else {
                Begin::Mismatch
            };
        }
        if let Some(known) = self.known(&key, &letter) {
            return match known {
                Known::Reply(reply) => Begin::Done(reply),
                Known::Mismatch => Begin::Mismatch,
                Known::Unknown => Begin::Unknown,
            };
        }
        running.insert(key.clone(), letter.clone());
        Begin::Fresh(Guard::new(self.clone(), key, letter))
    }

    /// What is kept for `key`, as `letter` asks for it; `None` when nothing is, or a day has passed.
    pub(super) fn known(&self, key: &str, letter: &Letter) -> Option<Known> {
        let kept = self.read(key)?;
        Some(if !kept.letter.fits(letter) {
            Known::Mismatch
        } else if kept.started {
            Known::Unknown
        } else {
            Known::Reply(kept.reply)
        })
    }

    /// Marks the letter of `key` started. `Err`: it could not be written, so the turn must not be given.
    pub(super) fn mark(&self, key: &str, letter: &Letter) -> std::io::Result<()> {
        self.persist(key, letter, "", true, None)
    }

    /// The profile a record of the letter (`agent`, `request`) is kept under, if one is.
    pub(super) fn begun_on(&self, agent: &str, request: &str) -> Option<String> {
        let dir = self.parent()?;
        dir.list(FOLDER)
            .ok()?
            .into_iter()
            .map(|entry| Path::new(FOLDER).join(entry.name))
            .filter(|path| path.extension().is_some_and(|e| e == "json"))
            .filter_map(|path| {
                serde_json::from_slice::<Kept>(&dir.read(path).ok()?)
                    .ok()?
                    .of
            })
            .find(|of| of.agent == agent && of.request == request)
            .map(|of| of.profile)
    }

    /// Since when this installation marks its turns: what is written down, else now, written down once. The
    /// server asks at its start. `None`: it cannot be kept, so nothing is proven.
    pub(super) fn marking_since(&self) -> Option<u64> {
        let dir = self.parent()?;
        if let Some(at) = number(&dir, SINCE) {
            return Some(at);
        }
        // A file there that cannot be read is not written over: its time would move later.
        if dir.stat(SINCE).is_ok() {
            return None;
        }
        let now = (self.0.clock)();
        folder(&dir).ok()?;
        dir.write(SINCE, now.to_string().as_bytes(), 0o600).ok()?;
        Some(now)
    }

    /// Whether a letter first handed over at `since` would still have its record, had it been given to a client:
    /// marks were written then, a day has not passed and nothing as new was swept since.
    pub(super) fn remembers_since(&self, since: u64) -> bool {
        let Some(dir) = self.parent() else {
            return false;
        };
        self.marking_since().is_some_and(|from| since >= from)
            && (self.0.clock)().saturating_sub(since) < LIFETIME_MS
            && (dir.stat(SWEPT).is_err() || number(&dir, SWEPT).is_some_and(|swept| since > swept))
    }

    pub(super) fn record(&self, key: &str, letter: &Letter) -> Record {
        // Under any profile: a turn may have been moved to a reserve one and not be marked yet.
        let whose = |key: &str| Of::key(key).map(|of| (of.agent, of.request));
        let asked = whose(key);
        let running = self.0.running.lock();
        if running.is_ok_and(|running| running.keys().any(|key| whose(key) == asked)) {
            return Record::Running;
        }
        match self.read(key) {
            Some(kept) if !kept.letter.fits(letter) => Record::Unclear,
            Some(kept) if kept.started => Record::Marked(kept.trace),
            Some(kept) => Record::Reply(kept.reply),
            None if self
                .parent()
                .is_none_or(|dir| dir.stat(Self::file(key)).is_ok()) =>
            {
                Record::Unclear
            }
            None => Record::Nothing,
        }
    }

    /// Takes the mark of this letter off; a kept reply is never removed.
    pub(super) fn unmark(&self, key: &str, letter: &Letter) {
        let marked = self
            .read(key)
            .is_some_and(|kept| kept.started && kept.letter.fits(letter));
        if marked && let Some(parent) = self.parent() {
            let _ = parent.remove_file(Self::file(key));
        }
    }

    /// Keeps the reply of a turn given elsewhere in place of its mark; whether a reply of this letter is kept
    /// now. A reply already kept stays, and another letter's record is left as it is.
    pub(super) fn answer(&self, key: &str, letter: &Letter, reply: &str) -> bool {
        match self.read(key) {
            Some(kept) if !kept.letter.fits(letter) => false,
            Some(kept) if !kept.started => true,
            _ => match self.persist(key, letter, reply, false, None) {
                Ok(()) => true,
                Err(error) => {
                    eprintln!("reply not persisted: {:?}", error.kind());
                    false
                }
            },
        }
    }

    fn read(&self, key: &str) -> Option<Kept> {
        let dir = self.parent()?;
        let file = Self::file(key);
        let meta = dir.stat(&file).ok()?;
        if !meta.is_file() || meta.len > app_platform::BODY_BYTES as u64 {
            return None;
        }
        let kept: Kept = serde_json::from_slice(&dir.read(&file).ok()?).ok()?;
        if (self.0.clock)().saturating_sub(kept.at) >= LIFETIME_MS {
            let _ = dir.remove_file(&file);
            return None;
        }
        Some(kept)
    }

    /// Writes the reply to disk (owner-only, atomically) and frees the id. The client has the reply
    /// whatever happens here; a failure is one line in the log, without the text of the reply.
    fn keep(&self, key: &str, letter: &Letter, reply: &str) {
        if let Ok(mut running) = self.0.running.lock() {
            running.remove(key);
        }
        if let Err(error) = self.persist(key, letter, reply, false, None) {
            eprintln!("reply not persisted: {:?}", error.kind());
        }
    }

    fn persist(
        &self,
        key: &str,
        letter: &Letter,
        reply: &str,
        started: bool,
        trace: Option<Trace>,
    ) -> std::io::Result<()> {
        if reply.len() > MAX_REPLY_BYTES {
            return Err(std::io::ErrorKind::InvalidInput.into());
        }
        let dir = self.parent().ok_or(std::io::ErrorKind::NotFound)?;
        folder(&dir)?;
        let bytes = serde_json::to_vec(&Kept {
            at: (self.0.clock)(),
            reply: reply.to_owned(),
            letter: letter.clone(),
            started,
            of: Of::key(key),
            trace,
        })?;
        // Atomic, owner-only, synced; a link at the name is refused.
        dir.write(Self::file(key), &bytes, 0o600)?;
        self.sweep(&dir);
        Ok(())
    }

    /// Removes expired entries, then the oldest ones beyond the count and size bounds.
    fn sweep(&self, dir: &Dir) {
        let now = (self.0.clock)();
        let mut entries: Vec<(u64, u64, PathBuf)> = Vec::new();
        let Ok(listed) = dir.list(FOLDER) else {
            return;
        };
        for entry in listed {
            let path = Path::new(FOLDER).join(&entry.name);
            if entry.kind != Kind::File || path.extension().is_none_or(|e| e != "json") {
                continue;
            }
            let Ok(meta) = dir.stat(&path) else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let at = dir
                .read(&path)
                .ok()
                .and_then(|b| serde_json::from_slice::<Kept>(&b).ok())
                .map(|k| k.at);
            match at {
                Some(at) if now.saturating_sub(at) < LIFETIME_MS => {
                    entries.push((at, meta.len, path))
                }
                _ => {
                    let _ = dir.remove_file(&path);
                }
            }
        }
        entries.sort_by_key(|(at, _, _)| *at);
        let mut swept = None;
        let mut total: u64 = entries.iter().map(|(_, len, _)| len).sum();
        let mut count = entries.len();
        for (at, len, path) in &entries {
            if count <= MAX_KEPT && total <= MAX_KEPT_BYTES {
                break;
            }
            // Written first: a record must not go without the trace that one of its time did.
            if swept != Some(*at) && dir.write(SWEPT, at.to_string().as_bytes(), 0o600).is_err() {
                break;
            }
            swept = Some(*at);
            if dir.remove_file(path).is_ok() {
                count -= 1;
                total = total.saturating_sub(*len);
            }
        }
    }

    fn release(&self, key: &str) {
        if let Ok(mut running) = self.0.running.lock() {
            running.remove(key);
        }
    }
}

/// The owner-only folder of the records, never a link or a file in its place.
fn folder(dir: &Dir) -> std::io::Result<()> {
    dir.create_dir_all(FOLDER, 0o700)?;
    let folder = dir.stat(FOLDER)?;
    if !folder.is_dir() {
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
    if folder.mode & 0o777 != 0o700 {
        dir.set_mode(FOLDER, 0o700)?;
    }
    Ok(())
}

fn number(dir: &Dir, file: &str) -> Option<u64> {
    String::from_utf8(dir.read(file).ok()?).ok()?.parse().ok()
}

impl Guard {
    fn new(owner: Replays, key: String, letter: Letter) -> Self {
        Self {
            owner,
            key,
            letter,
            finished: false,
        }
    }

    /// The client is about to be asked: from now on the letter is never given again on its own. `Err`: the
    /// mark could not be written, so it must not be given now either.
    pub(super) fn sent(&mut self, trace: Option<Trace>) -> Result<(), String> {
        self.owner
            .persist(&self.key, &self.letter, "", true, trace)
            .map_err(|_| NOT_MARKED.to_owned())
    }

    /// The client refused the turn itself (its limit, its sign-in): nothing was done for this letter.
    pub(super) fn refused(&mut self) {
        self.owner.unmark(&self.key, &self.letter);
    }

    /// The model answered: a repeat gets this reply, also after a restart.
    pub(super) fn finish(&mut self, reply: &str) {
        self.finished = true;
        self.owner.keep(&self.key, &self.letter, reply);
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        if !self.finished {
            self.owner.release(&self.key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::fs::PermissionsExt,
        sync::atomic::{AtomicU64, Ordering},
    };

    static CLOCK: AtomicU64 = AtomicU64::new(1_000_000);
    fn clock() -> u64 {
        CLOCK.load(Ordering::SeqCst)
    }
    /// A test's own folder in the slice's temporary space (removed when dropped) and the `replies` folder in it.
    fn dir(tag: &str) -> (super::super::super::TempDir, PathBuf) {
        let t = super::super::super::resources()
            .temp(&format!("replay-{tag}"))
            .unwrap();
        let replies = t.path().join(FOLDER);
        (t, replies)
    }

    #[test]
    fn a_reply_survives_a_restart_and_only_for_the_same_profile_agent_and_request() {
        let (t, path) = dir("restart");
        let k = key("p1", "mira", "req-1");
        let first = Replays::with_clock(t.try_clone().unwrap(), || 5_000);
        let Begin::Fresh(mut guard) = first.begin(k.clone()) else {
            panic!("first call is fresh")
        };
        assert!(matches!(first.begin(k.clone()), Begin::Running));
        guard.finish("paid answer");
        // a restart: new state over the same directory
        let second = Replays::with_clock(t.try_clone().unwrap(), || 5_000);
        assert!(matches!(second.begin(k.clone()), Begin::Done(r) if r == "paid answer"));
        assert!(
            matches!(second.begin(key("p1", "bo", "req-1")), Begin::Fresh(_)),
            "another agent"
        );
        assert!(
            matches!(second.begin(key("p2", "mira", "req-1")), Begin::Fresh(_)),
            "another profile"
        );
        assert!(
            matches!(second.begin(key("p1", "mira", "req-2")), Begin::Fresh(_)),
            "another request"
        );
        // owner-only on disk, and the reply is not in the file name
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&path), 0o700);
        let file = fs::read_dir(&path).unwrap().next().unwrap().unwrap().path();
        assert_eq!(mode(&file), 0o600);
        assert!(!file.to_string_lossy().contains("paid"));
    }

    /// Liza (R6, 4): a request id answers only the letter it was given with: the same task and turn
    /// (the agent and the profile are in the key). Another one, while the first runs or after, also
    /// after a restart, is a mismatch and never gets the first one's reply.
    #[test]
    fn a_request_id_answers_only_the_same_letter() {
        let (t, _) = dir("letter");
        let k = key("p1", "lead", "req-review");
        let review = Letter::of(Some("t1"), Some("review"));
        let first = Replays::with_clock(t.try_clone().unwrap(), || 5_000);
        let Begin::Fresh(mut guard) = first.begin_letter(k.clone(), review.clone()) else {
            panic!("first call is fresh")
        };
        assert!(matches!(
            first.begin_letter(k.clone(), Letter::of(Some("t2"), Some("review"))),
            Begin::Mismatch
        ));
        assert!(matches!(
            first.begin_letter(k.clone(), review.clone()),
            Begin::Running
        ));
        guard.finish("the review");
        for other in [
            Letter::of(Some("t2"), Some("review")),
            Letter::of(Some("t1"), Some("work")),
            Letter::of(None, None),
        ] {
            assert!(
                matches!(
                    first.begin_letter(k.clone(), other.clone()),
                    Begin::Mismatch
                ),
                "{other:?}"
            );
        }
        assert!(matches!(first.begin(k.clone()), Begin::Mismatch));
        let second = Replays::with_clock(t.try_clone().unwrap(), || 5_000);
        assert!(matches!(
            second.begin_letter(k.clone(), review.clone()),
            Begin::Done(r) if r == "the review"
        ));
        assert!(matches!(
            second.begin_letter(k, Letter::of(Some("t1"), Some("work"))),
            Begin::Mismatch
        ));
    }

    #[test]
    fn a_reply_that_cannot_be_written_is_not_kept_but_nothing_breaks() {
        let (t, path) = dir("unwritable");
        fs::write(&path, b"a file where the directory should be").unwrap();
        let replays = Replays::with_clock(t.try_clone().unwrap(), || 5_000);
        let k = key("p1", "mira", "req-3");
        let Begin::Fresh(mut guard) = replays.begin(k.clone()) else {
            panic!()
        };
        guard.finish("answer");
        assert!(
            replays
                .persist(&k, &Letter::default(), "answer", false, None)
                .is_err(),
            "the failure is reported to the log line"
        );
        assert!(
            matches!(replays.begin(k), Begin::Fresh(_)),
            "nothing was kept, the id is free"
        );
    }

    /// A mark of a turn given elsewhere lives as a reply does: across a restart, for a day. A record kept before
    /// marks were is a reply.
    #[test]
    fn a_mark_lasts_a_day_and_survives_a_restart() {
        let (t, path) = dir("mark");
        static NOW: AtomicU64 = AtomicU64::new(1_000_000);
        let now = || NOW.load(Ordering::SeqCst);
        let k = key("p1", "mira", "req-4");
        let first = Replays::with_clock(t.try_clone().unwrap(), now);
        first.mark(&k, &Letter::default()).unwrap();
        let second = Replays::with_clock(t.try_clone().unwrap(), now);
        assert!(matches!(
            second.known(&k, &Letter::default()),
            Some(Known::Unknown)
        ));
        assert!(matches!(second.begin(k.clone()), Begin::Unknown));
        assert!(matches!(
            second.known(&k, &Letter::of(Some("t1"), Some("work"))),
            Some(Known::Mismatch)
        ));
        NOW.fetch_add(LIFETIME_MS, Ordering::SeqCst);
        assert!(second.known(&k, &Letter::default()).is_none());
        let file = path.join(Replays::file(&k).file_name().unwrap());
        fs::write(&file, format!(r#"{{"at":{},"reply":"old"}}"#, now())).unwrap();
        assert!(matches!(second.begin(k), Begin::Done(r) if r == "old"));
    }

    /// F69: a mark is taken off by its own letter only, and a kept reply is no mark.
    #[test]
    fn a_mark_is_taken_off_by_its_own_letter_only() {
        let (t, _) = dir("unmark");
        let replays = Replays::with_clock(t.try_clone().unwrap(), || 5_000);
        let k = key("p1", "mira", "req-5");
        let letter = Letter::default();
        replays.mark(&k, &letter).unwrap();
        replays.unmark(&k, &Letter::of(Some("t1"), None));
        assert!(matches!(replays.known(&k, &letter), Some(Known::Unknown)));
        replays.unmark(&k, &letter);
        assert!(replays.known(&k, &letter).is_none());
        replays.mark(&k, &letter).unwrap();
        assert!(replays.answer(&k, &letter, "done"));
        replays.unmark(&k, &letter);
        assert!(matches!(replays.known(&k, &letter), Some(Known::Reply(r)) if r == "done"));
    }

    #[test]
    fn a_call_that_fails_frees_the_id() {
        let (t, _) = dir("fail");
        let replays = Replays::with_clock(t.try_clone().unwrap(), || 5_000);
        let k = key("p1", "mira", "req-2");
        drop(replays.begin(k.clone()));
        assert!(matches!(replays.begin(k), Begin::Fresh(_)));
    }

    /// The records in the folder, beside which the ledger keeps its own two times.
    fn records(path: &std::path::Path) -> usize {
        fs::read_dir(path)
            .unwrap()
            .filter(|e| {
                let path = e.as_ref().unwrap().path();
                path.extension().is_some_and(|e| e == "json")
            })
            .count()
    }

    #[test]
    fn an_expired_reply_is_removed_and_the_directory_is_bounded() {
        let (t, path) = dir("expiry");
        let replays = Replays::with_clock(t.try_clone().unwrap(), clock);
        let old = key("p1", "mira", "old");
        let Begin::Fresh(mut g) = replays.begin(old.clone()) else {
            panic!()
        };
        g.finish("x");
        assert!(matches!(replays.begin(old.clone()), Begin::Done(_)));
        CLOCK.fetch_add(LIFETIME_MS + 1, Ordering::SeqCst);
        assert!(
            matches!(replays.begin(old.clone()), Begin::Fresh(_)),
            "expired"
        );
        assert_eq!(records(&path), 0, "the expired file is gone");
        // the bound by count: the oldest go first
        for i in 0..(MAX_KEPT + 5) {
            CLOCK.fetch_add(1, Ordering::SeqCst);
            if let Begin::Fresh(mut g) = replays.begin(key("p", "a", &i.to_string())) {
                g.finish("x");
            }
        }
        assert!(records(&path) <= MAX_KEPT);
        assert!(
            matches!(replays.begin(key("p", "a", "0")), Begin::Fresh(_)),
            "the oldest was dropped"
        );
        assert!(matches!(
            replays.begin(key("p", "a", &(MAX_KEPT + 4).to_string())),
            Begin::Done(_)
        ));
    }

    #[test]
    fn an_answer_that_grows_when_escaped_is_given_back() {
        let (t, _) = dir("escaped");
        let replays = Replays::in_dir(t.try_clone().unwrap());
        let long = "\"".repeat(MAX_REPLY_BYTES);
        let Begin::Fresh(mut guard) = replays.begin(key("p1", "mira", "long")) else {
            panic!()
        };
        guard.finish(&long);
        assert!(matches!(
            replays.begin(key("p1", "mira", "long")),
            Begin::Done(reply) if reply == long
        ));
    }
}
