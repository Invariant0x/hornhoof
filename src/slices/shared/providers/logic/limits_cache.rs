//! F45: reading the limits of a subscription starts provider CLI processes (Codex: `login status` and
//! `app-server`, up to 40 s; Antigravity: its CLI, up to 45 s). The roster asks again each time the
//! crew screen opens, in every open window. Here one profile is read by one process at a time:
//! concurrent requests wait for that read (single flight), a fresh answer is reused for `TTL`, and at
//! most `PARALLEL` reads of different profiles run at once. By 93b04110.
//!
//! Why 60 s: the windows are 5 hours or longer and the percentage moves slowly; the countdown to the
//! reset is computed by the client from the reset time, so it stays live without a new read. A minute
//! removes the bursts of switching screens and of several windows, and the figure is never older
//! than one minute.
//!
//! An answer that says "unavailable" is kept for the minute as well: that is what keeps a broken or
//! missing client from being started again by every request. A sign-in, a disconnect or the removal
//! of the profile forgets it at once (`forget`).
//!
//! The last figures of each profile also stay on disk (`FILE`). While a new read runs they are answered at once
//! with the status `refreshing`, after a restart too; when the read fails they are answered as `kept`.
//!
//! The time is a `Clock` given to the cache (the real one counts from its start; a test moves its own
//! by hand), so no test needs to wait.
use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::sync::{Mutex as Flight, Semaphore};

use super::super::Dir;
use super::{lane, native, profiles::Target, rates, runtime::Runtime, session, usage};

pub(super) const TTL: Duration = Duration::from_secs(60);
pub(super) const PARALLEL: usize = 2;
/// Claude refuses its usage page to a client that opens it often, so its answer, and that refusal, last longer.
const CLAUDE_TTL: Duration = Duration::from_secs(300);
/// A subscription is not asked a question again this soon: each one costs the owner tokens.
const QUESTION_WAIT: Duration = Duration::from_secs(3600);
/// The last figures of every profile, in the provider's data folder.
const FILE: &str = "limits.json";
/// The file is small; a larger one is not ours and is not read.
const MAX_BYTES: u64 = 256 << 10;

/// The time since the cache began, as the cache reads it.
pub(super) type Clock = Arc<dyn Fn() -> Duration + Send + Sync>;

/// The folder of `FILE`; none: nothing is kept over a restart.
pub(super) type Disk = Arc<dyn Fn() -> Option<Dir> + Send + Sync>;

/// A profile's place: held while its CLI is read (the single flight), and the last answer with the time
/// it lasts until.
type Slot = Arc<Flight<Option<(Duration, Value)>>>;

pub(super) struct LimitsCache {
    slots: Mutex<HashMap<String, Slot>>,
    /// The last figures of each profile; `None` until the file is read.
    figures: Mutex<Option<BTreeMap<String, Value>>>,
    /// F45: profiles the limit refused, with when each may be asked again (unix seconds). Not kept over a
    /// restart: the next turn is then refused once more, before any work.
    spent: Mutex<HashMap<String, i64>>,
    /// When the figure of a profile was last measured, by a turn's answer or by a question. Not kept over a restart.
    measured: Mutex<HashMap<String, Duration>>,
    disk: Disk,
    processes: Semaphore,
    ttl: Duration,
    clock: Clock,
}

impl Default for LimitsCache {
    fn default() -> Self {
        let began = Instant::now();
        // The tests of the whole slice share one data folder, so there the figures stay in memory.
        let disk: Disk = Arc::new(|| {
            (!cfg!(test))
                .then(|| super::super::resources().dir("data").ok())
                .flatten()
        });
        Self::new(TTL, PARALLEL, Arc::new(move || began.elapsed()), disk)
    }
}

/// The server's one cache: the screen, the turns' threshold and the crew's question read the same figures.
pub(super) fn shared() -> Arc<LimitsCache> {
    static SHARED: OnceLock<Arc<LimitsCache>> = OnceLock::new();
    SHARED.get_or_init(Arc::default).clone()
}

impl LimitsCache {
    pub(super) fn new(ttl: Duration, parallel: usize, clock: Clock, disk: Disk) -> Self {
        Self {
            slots: Mutex::new(HashMap::new()),
            figures: Mutex::new(None),
            spent: Mutex::default(),
            measured: Mutex::default(),
            disk,
            processes: Semaphore::new(parallel.max(1)),
            ttl,
            clock,
        }
    }

    fn slot(&self, profile: &str) -> Slot {
        let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        slots.entry(profile.to_string()).or_default().clone()
    }

    /// Runs `with` on the last figures, read from the file the first time; saves them when it says so.
    fn figures<T>(&self, with: impl FnOnce(&mut BTreeMap<String, Value>) -> (T, bool)) -> T {
        let mut held = self.figures.lock().unwrap_or_else(|e| e.into_inner());
        let map = held.get_or_insert_with(|| {
            (self.disk)()
                .filter(|dir| {
                    dir.stat(FILE)
                        .is_ok_and(|m| m.is_file() && m.len <= MAX_BYTES)
                })
                .and_then(|dir| dir.read(FILE).ok())
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                .unwrap_or_default()
        });
        let (out, changed) = with(map);
        if changed
            && let Some(dir) = (self.disk)()
            && let Ok(bytes) = serde_json::to_vec(map)
        {
            let _ = dir.write(FILE, &bytes, 0o600);
        }
        out
    }

    /// The last figures while the profile has no fresh answer: shown at once, `refreshing`, while the caller has
    /// the CLI read. `None`: a fresh answer is there, or nothing was ever read.
    pub(super) fn stored(&self, profile: &str) -> Option<Value> {
        if let Ok(held) = self.slot(profile).try_lock()
            && held
                .as_ref()
                .is_some_and(|(until, _)| (self.clock)() < *until)
        {
            return None;
        }
        self.last(profile, "refreshing")
    }

    /// The last figures of the profile, however old: what the threshold of a turn is judged by.
    pub(super) fn latest(&self, profile: &str) -> Option<Value> {
        self.figures(|map| (map.get(profile).cloned(), false))
    }

    /// Whether the profile has no fresh answer and no read on the way.
    pub(super) fn stale(&self, profile: &str) -> bool {
        self.slot(profile).try_lock().is_ok_and(|held| {
            held.as_ref()
                .is_none_or(|(until, _)| (self.clock)() >= *until)
        })
    }

    fn last(&self, profile: &str, status: &str) -> Option<Value> {
        let mut value = self.figures(|map| (map.get(profile).cloned(), false))?;
        value["status"] = json!(status);
        Some(value)
    }

    /// Keeps the figures of a read, or gives the last ones when it brought none. A read that a `forget` left
    /// behind is the old account's: nothing of it is kept.
    fn settled(&self, profile: &str, slot: &Slot, value: Value) -> Value {
        let current = self
            .slots
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(profile)
            .is_some_and(|s| Arc::ptr_eq(s, slot));
        if !current {
            return value;
        }
        // The figures of an ended sign-in are not shown again while it is asked anew.
        if value["status"] == "signed_out" {
            self.figures(|map| ((), map.remove(profile).is_some()));
            return value;
        }
        if value["available"] == true {
            self.figures(|map| {
                let old = map.insert(profile.to_owned(), value.clone());
                ((), old.as_ref() != Some(&value))
            });
            return value;
        }
        // A sign-in that may not read its usage was not refused anything new: the last figures are what there is.
        if value["status"] == "no_usage" {
            return self.latest(profile).unwrap_or(value);
        }
        self.last(profile, "kept").unwrap_or(value)
    }

    /// The answer for `profile`: a fresh stored one, or one `fetch` shared by all who ask meanwhile.
    #[cfg(test)]
    pub(super) async fn read<F, Fut>(&self, profile: &str, fetch: F) -> Value
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Value>,
    {
        self.read_for(profile, |_| self.ttl, fetch).await
    }

    /// [`Self::read`], the answer lasting as long as `life` says.
    async fn read_for<F, Fut>(
        &self,
        profile: &str,
        life: impl FnOnce(&Value) -> Duration,
        fetch: F,
    ) -> Value
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Value>,
    {
        let slot = self.slot(profile);
        // Holding the slot is the single flight: the others wait here and then find the answer.
        let mut held = slot.lock().await;
        if let Some((until, value)) = held.as_ref()
            && (self.clock)() < *until
        {
            return value.clone();
        }
        let Ok(_process) = self.processes.acquire().await else {
            return usage::unavailable();
        };
        let value = fetch().await;
        let life = life(&value);
        let value = self.settled(profile, &slot, value);
        *held = Some(((self.clock)() + life, value.clone()));
        value
    }

    /// Figures the CLI was told with an answer: as fresh as a read of its usage page.
    pub(super) async fn answered(&self, profile: &str, value: Value) {
        let slot = self.slot(profile);
        let mut held = slot.lock().await;
        let value = self.settled(profile, &slot, value);
        self.measured
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(profile.to_owned(), (self.clock)());
        *held = Some(((self.clock)() + CLAUDE_TTL, value));
    }

    /// The limits of `target` (pinned to `profile`) from its provider CLI, through this cache, for the list
    /// somebody looks at.
    pub(super) async fn of(&self, profile: &str, target: &Target, runtime: &Runtime) -> Value {
        self.from(profile, target, runtime, true).await
    }

    /// [`Self::of`] with nobody looking: a question only where no figure stands.
    pub(super) async fn behind(&self, profile: &str, target: &Target, runtime: &Runtime) -> Value {
        self.from(profile, target, runtime, false).await
    }

    async fn from(&self, profile: &str, target: &Target, runtime: &Runtime, looked: bool) -> Value {
        let life = |value: &Value| {
            let spared = value["available"] == true
                || matches!(value["status"].as_str(), Some("limited" | "no_usage"));
            if target.kind == "claude" && spared {
                CLAUDE_TTL
            } else {
                self.ttl
            }
        };
        self.read_for(profile, life, || async {
            let lacking = self.due(profile, looked, app_core::pause::is_paused());
            from_cli(target, runtime, lacking).await
        })
        .await
    }

    /// Whether this reading also asks the subscription its question: nobody measured its figure for an hour,
    /// and either somebody looks at it or none stands.
    fn due(&self, profile: &str, looked: bool, paused: bool) -> bool {
        // A question is a model call, and the company's pause makes none.
        if paused {
            return false;
        }
        let now = chrono::Utc::now().timestamp();
        let stands = || {
            self.latest(profile).is_some_and(|last| {
                let mut windows = last["windows"].as_array().into_iter().flatten();
                windows.any(|w| w["reset"].as_i64() > Some(now))
            })
        };
        if !looked && stands() {
            return false;
        }
        let mut measured = self.measured.lock().unwrap_or_else(|e| e.into_inner());
        let due = measured
            .get(profile)
            .is_none_or(|at| (self.clock)() >= *at + QUESTION_WAIT);
        // Noted before the reading: a reader who leaves drops it halfway, with the question already gone.
        if due {
            measured.insert(profile.to_string(), (self.clock)());
        }
        due
    }

    pub(super) fn used_up(&self, profile: &str, until: i64) {
        let mut spent = self.spent.lock().unwrap_or_else(|e| e.into_inner());
        spent.insert(profile.to_owned(), until);
    }

    /// Whether the limit refused this profile and its reset is still ahead of `now`.
    pub(super) fn is_used_up(&self, profile: &str, now: i64) -> bool {
        let spent = self.spent.lock().unwrap_or_else(|e| e.into_inner());
        spent.get(profile).is_some_and(|until| *until > now)
    }

    /// A profile whose account changed or that went keeps no stored answer. A read still running keeps its
    /// own, now unreachable, place: the next read of the profile makes a new one and does not wait for it.
    pub(super) fn forget(&self, profile: &str) {
        self.measured
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(profile);
        self.spent
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(profile);
        self.slots
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(profile);
        self.figures(|map| ((), map.remove(profile).is_some()));
    }
}

/// F45: keeps what the status line of a Claude lane was told with the answer of a turn on `profile`. The CLI
/// writes it moments after the answer (within half a second on a loaded bench), so the turn does not wait.
pub(super) fn after_turn(line: Arc<lane::NativeLane>, profile: String) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(2)).await;
        if let Some(value) = line.limits() {
            shared().answered(&profile, value).await;
        }
    });
}

/// One read of the limits from the provider CLI (Claude, Codex or Antigravity); anything else has none.
async fn from_cli(target: &Target, runtime: &Runtime, lacking: bool) -> Value {
    if target.kind == "claude" {
        return usage::claude(&target.home, lacking).await;
    }
    if target.kind == "antigravity" {
        return native::query_antigravity(target, false)
            .await
            .unwrap_or_else(usage::unavailable);
    }
    if target.kind == "plan"
        && matches!(session::signed_in(target, runtime).await, Ok(true))
        && let Some(data) = rates::read(target).await
    {
        return data;
    }
    usage::unavailable()
}

#[cfg(test)]
#[path = "../tests/limits_cache_tests.rs"]
mod limits_cache_tests;
