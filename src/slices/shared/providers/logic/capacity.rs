//! Room in memory for one more line (an agent's CLI kept running between turns). The three places that start
//! one ask [`room`]: an API key's or a local model's, Codex's, and a lane.

use axum::http::StatusCode;
use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, LazyLock, Mutex as StdMutex},
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

/// What one line takes at work: an OpenCode server and the client that shows it were measured at up to 710 MB
/// together. A line at rest is smaller, so its size at rest lets one too many in.
const LINE: u64 = 750 << 20;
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

pub(super) type Step<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The lines of one kind.
pub(super) trait Lines: Send + Sync {
    /// Whether any runs, and how long the longest idle one has stood.
    fn look(&self) -> Step<'_, (bool, Option<Duration>)>;
    /// The longest idle one ends; `false`: there was none to end.
    fn end_idlest(&self) -> Step<'_, bool>;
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

/// Makes room for one more line and takes it; `false`: every line is at work, the caller is busy.
pub(super) async fn room() -> bool {
    // A test starts its lines whatever the machine that runs it has free.
    if cfg!(test) {
        return true;
    }
    // One at a time: lines asked for at the same moment would each see the same room.
    static STARTED: Mutex<Vec<Instant>> = Mutex::const_new(Vec::new());
    let mut started = STARTED.lock().await;
    started.retain(|at| at.elapsed() < GROWING);
    let lines: Vec<_> = {
        let all = ALL.lock().unwrap_or_else(|e| e.into_inner());
        all.iter().filter_map(|held| held()).collect()
    };
    let growing = started.len() as u64;
    let fits = || app_platform::memory::free().is_none_or(|free| free >= LINE * (growing + 1));
    let taken = make_room(&lines, growing > 0, fits).await;
    if taken {
        started.push(Instant::now());
    }
    taken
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
    let mut running = starting;
    let mut idlest: Option<(Duration, &Arc<dyn Lines>)> = None;
    for of_a_kind in lines {
        let (runs, idle) = of_a_kind.look().await;
        running |= runs;
        if let Some(idle) = idle
            && idlest.is_none_or(|(longest, _)| idle > longest)
        {
            idlest = Some((idle, of_a_kind));
        }
    }
    match idlest {
        Some((_, of_a_kind)) if of_a_kind.end_idlest().await => true,
        _ => !running,
    }
}

#[cfg(test)]
#[path = "../tests/capacity_tests.rs"]
mod tests;
