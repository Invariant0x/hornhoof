//! Room in memory for one more line (an agent's CLI kept running between turns). The three places that start
//! one ask [`room`]: an API key's or a local model's, Codex's, and a lane.

use axum::http::StatusCode;
use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, LazyLock, Mutex as StdMutex, OnceLock, Weak},
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

/// The room one more line asks for. Lines measured at work on a ship: Claude Code 150-250 MB, Antigravity
/// 300-420 MB.
pub(super) const LINE: u64 = 500 << 20;
/// An OpenCode server with its client was measured at up to 710 MB: asking for less starts so many at once
/// that the kernel kills turns as they grow.
pub(super) const OPENCODE_LINE: u64 = 700 << 20;
/// What a start says when there is no room; a chat answers it as busy, so the letter waits.
pub(super) const FULL: StatusCode = StatusCode::TOO_EARLY;
/// A view has one word for a line that does not start now, whether for room, a pause or its end.
pub(super) fn for_view(status: StatusCode) -> StatusCode {
    match status {
        FULL => StatusCode::CONFLICT,
        other => other,
    }
}
/// A line takes its memory through its first turns, not at its start: for this long it is counted as if it
/// had taken none.
const GROWING: Duration = Duration::from_secs(120);
/// How long a person who found no room goes first: two tries of a waiting letter.
const PERSON_FIRST: Duration = Duration::from_secs(12);

/// How long the memory of an ended line has to come back before the next one ends for it.
const COMING_BACK: Duration = Duration::from_secs(10);

pub(super) type Step<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The lines of one kind. With `task`, only those that hold a task's copy are idle ones.
pub(super) trait Lines: Send + Sync {
    /// Whether any runs, and how long the longest idle one has stood.
    fn look(&self, task: bool) -> Step<'_, (bool, Option<Duration>)>;
    /// The longest idle one ends; `false`: there was none to end.
    fn end_idlest(&self, task: bool) -> Step<'_, bool>;
}

/// Of lines of one kind: whether any runs, and the longest idle one with its time. Each line says `None`: no
/// server runs there; `Some(None)`: one does and is not to be ended.
pub(super) fn idlest<K: Ord>(
    lines: impl Iterator<Item = (Option<Option<Duration>>, K)>,
) -> (bool, Option<(Duration, K)>) {
    let (mut runs, mut found) = (false, None);
    for (line, key) in lines {
        let Some(idle) = line else { continue };
        runs = true;
        found = found.max(idle.map(|idle| (idle, key)));
    }
    (runs, found)
}

/// The lines, while what holds them lives.
type Held = Box<dyn Fn() -> Option<Arc<dyn Lines>> + Send>;

static ALL: LazyLock<StdMutex<Vec<Held>>> = LazyLock::new(Default::default);

pub(super) fn register(lines: impl Fn() -> Option<Arc<dyn Lines>> + Send + 'static) {
    let mut all = ALL.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|held| held().is_some());
    all.push(Box::new(lines));
}

/// A line's place among those just started; the line holds it while it lives, and through it the log tells the
/// line's start and end.
pub(super) type Place = Arc<Told>;

#[derive(Default)]
pub(super) struct Told {
    agent: OnceLock<String>,
    why: OnceLock<&'static str>,
}

impl Told {
    pub(super) fn started(&self, agent: &str) {
        if self.agent.set(agent.to_owned()).is_ok() {
            eprintln!("lane: started: {agent}");
        }
    }

    /// The reason the end is told with; the first one stays.
    pub(super) fn ends_for(&self, why: &'static str) {
        let _ = self.why.set(why);
    }
}

impl Drop for Told {
    fn drop(&mut self) {
        // A place whose line never started tells nothing.
        if let Some(agent) = self.agent.get() {
            let why = self.why.get().unwrap_or(&"stopped");
            eprintln!("lane: ended: {agent}: {why}");
        }
    }
}

/// The lines just started, one at a time: lines asked for at the same moment would each see the same room.
pub(super) struct Starts {
    started: Mutex<Vec<(Instant, u64, Weak<Told>)>>,
    /// When a person last found no room.
    person_waits: StdMutex<Option<Instant>>,
}

impl Starts {
    pub(super) const fn new() -> Self {
        Self {
            started: Mutex::const_new(Vec::new()),
            person_waits: StdMutex::new(None),
        }
    }

    /// Makes room for one more line and takes it; `None`: every line is at work, the caller is busy, or a
    /// person waits and this start is not `for_person`: the next freed place is theirs.
    pub(super) async fn take(
        &self,
        lines: &[Arc<dyn Lines>],
        free: impl Fn() -> Option<u64> + Send + Sync,
        size: u64,
        for_person: bool,
    ) -> Option<Place> {
        let mut started = self.started.lock().await;
        // One that ended, or did not start after all, has given its place back.
        started.retain(|(at, _, line)| at.elapsed() < GROWING && line.strong_count() > 0);
        let growing = started.len() as u64;
        let waits = *self.person_waits.lock().unwrap_or_else(|e| e.into_inner());
        if !for_person
            && waits.is_some_and(|since| since.elapsed() < PERSON_FIRST)
            && (growing > 0 || longest(lines, false).await.0)
        {
            return None;
        }
        let asked = size + started.iter().map(|(_, size, _)| size).sum::<u64>();
        let fits = || free().is_none_or(|free| free >= asked);
        let made = make_room(lines, growing > 0, fits).await;
        if for_person {
            *self.person_waits.lock().unwrap_or_else(|e| e.into_inner()) =
                (!made).then(Instant::now);
        }
        if !made {
            return None;
        }
        let place = Place::default();
        started.push((Instant::now(), size, Arc::downgrade(&place)));
        Some(place)
    }
}

/// [`Starts::take`] of this server's lines and this machine's memory. `for_person`: not a turn on a task.
pub(super) async fn room(size: u64, for_person: bool) -> Option<Place> {
    // A test starts its lines whatever the machine that runs it has free.
    if cfg!(test) {
        return Some(Place::default());
    }
    static STARTS: Starts = Starts::new();
    STARTS
        .take(&all(), app_platform::memory::free, size, for_person)
        .await
}

/// Every kind of line of this server.
pub(super) fn all() -> Vec<Arc<dyn Lines>> {
    let all = ALL.lock().unwrap_or_else(|e| e.into_inner());
    all.iter().filter_map(|held| held()).collect()
}

/// Memory is short, here or on the whole computer, and no start of ours asks: the longest idle line still
/// ends, for whoever waits, in this ship or in a neighbouring one. One, then time for its memory to come back.
pub(super) async fn relieve(
    lines: &[Arc<dyn Lines>],
    free: Option<u64>,
    last: &mut Option<Instant>,
) {
    if free.is_none_or(|free| free >= LINE) || last.is_some_and(|at| at.elapsed() < COMING_BACK) {
        return;
    }
    if let (_, Some(of_a_kind)) = longest(lines, false).await
        && of_a_kind.end_idlest(false).await
    {
        *last = Some(Instant::now());
    }
}

/// When one more does not fit, the longest idle line of whatever kind ends for it, one and no more: the
/// memory of an ended line is not back at once. With nothing idle it starts only when no line runs or is
/// `starting` at all.
pub(super) async fn make_room(
    lines: &[Arc<dyn Lines>],
    starting: bool,
    fits: impl Fn() -> bool,
) -> bool {
    if fits() {
        return true;
    }
    let (runs, idlest) = longest(lines, false).await;
    match idlest {
        Some(of_a_kind) if of_a_kind.end_idlest(false).await => true,
        _ => !runs && !starting,
    }
}

/// Whether any line runs, and the kind that holds the longest idle one.
async fn longest(lines: &[Arc<dyn Lines>], task: bool) -> (bool, Option<&Arc<dyn Lines>>) {
    let mut running = false;
    let mut idlest: Option<(Duration, &Arc<dyn Lines>)> = None;
    for of_a_kind in lines {
        let (runs, idle) = of_a_kind.look(task).await;
        running |= runs;
        if let Some(idle) = idle
            && idlest.is_none_or(|(longest, _)| idle > longest)
        {
            idlest = Some((idle, of_a_kind));
        }
    }
    (running, idlest.map(|(_, of_a_kind)| of_a_kind))
}

/// A task that waits for room waits for the lines at rest too: each keeps its copy until it ends. The longest
/// idle one that holds a task ends.
pub(super) async fn end_task_line(lines: &[Arc<dyn Lines>]) {
    if let (_, Some(of_a_kind)) = longest(lines, true).await {
        of_a_kind.end_idlest(true).await;
    }
}

#[cfg(test)]
#[path = "../tests/capacity_tests.rs"]
mod tests;
