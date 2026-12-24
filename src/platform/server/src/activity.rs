//! The beat of a long call for the operations watch. The signals themselves live in `app_core::activity`;
//! this is the one way a running call keeps saying it is alive.
use app_core::activity::{self, Source, State};
use std::{
    future::Future,
    sync::atomic::{AtomicUsize, Ordering::SeqCst},
    time::Duration,
};

/// At most this many beats per call: a call still running after them goes quiet, and the duty officer sees it.
const BEATS: usize = 60;

/// Runs `call`. While it runs, `agent` is reported as in progress every `every`, at most 60 times; nothing else
/// about the call is reported. Without an agent the call simply runs. The result is the call's own.
pub async fn with_beat<F: Future>(agent: Option<&str>, every: Duration, call: F) -> F::Output {
    let Some(agent) = agent else {
        return call.await;
    };
    beating(every, BEATS, call, || {
        activity::report(Source::Agent, agent, State::Progress);
    })
    .await
}

static TURNS: AtomicUsize = AtomicUsize::new(0);
/// The counter of a server that leaves: no turn begins any more.
const CLOSED: usize = usize::MAX;

/// A turn of an agent that is running, counted until it is dropped. No term applies: a turn has no time limit,
/// unlike its beats.
pub struct Turn(());
impl Drop for Turn {
    fn drop(&mut self) {
        // A stop closes the door over turns that still run: it stays closed.
        let _ = TURNS.fetch_update(SeqCst, SeqCst, |n| (n != CLOSED).then(|| n - 1));
    }
}

/// None once the server leaves for another version: the turn is refused, and its letter waits.
pub fn turn() -> Option<Turn> {
    TURNS
        .fetch_update(SeqCst, SeqCst, |n| (n != CLOSED).then(|| n + 1))
        .ok()
        .map(|_| Turn(()))
}

/// Closes the door to turns if none runs, in one step; true when it is closed.
pub(crate) fn close_turns() -> bool {
    TURNS.compare_exchange(0, CLOSED, SeqCst, SeqCst).is_ok() || TURNS.load(SeqCst) == CLOSED
}

/// The stop of the process by a signal: the door closes at once, whatever runs.
pub fn stop_turns() {
    TURNS.store(CLOSED, SeqCst);
}

/// Whether the server is going, for another version or on a signal: the door to turns is closed for good.
pub fn leaving() -> bool {
    TURNS.load(SeqCst) == CLOSED
}

/// For the test that closes the door: the other tests of the process have turns of their own.
#[cfg(test)]
pub(crate) fn open_turns() {
    TURNS.store(0, SeqCst);
}

/// `call`, with `beat` run every `every` while it runs, at most `times` times.
async fn beating<F: Future>(every: Duration, times: usize, call: F, beat: impl Fn()) -> F::Output {
    let beats = async {
        for _ in 0..times {
            tokio::time::sleep(every).await;
            beat();
        }
        std::future::pending::<F::Output>().await
    };
    tokio::select! {
        result = call => result,
        never = beats => never,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[tokio::test]
    async fn the_beat_stops_after_its_limit_and_the_call_keeps_its_result() {
        let count = AtomicUsize::new(0);
        let result = beating(
            Duration::from_millis(1),
            3,
            async {
                tokio::time::sleep(Duration::from_millis(80)).await;
                7
            },
            || {
                count.fetch_add(1, Ordering::Relaxed);
            },
        )
        .await;
        assert_eq!(result, 7);
        assert_eq!(count.load(Ordering::Relaxed), 3, "no beat after the limit");
    }

    #[tokio::test]
    async fn a_call_that_ends_before_the_first_beat_beats_never() {
        let count = AtomicUsize::new(0);
        let result = beating(Duration::from_secs(60), BEATS, async { 5 }, || {
            count.fetch_add(1, Ordering::Relaxed);
        })
        .await;
        assert_eq!(result, 5);
        assert_eq!(count.load(Ordering::Relaxed), 0);
    }

    #[tokio::test]
    async fn a_running_call_beats_for_its_agent_only_and_without_one_just_runs() {
        let agent = "beat-agent-platform";
        let result = with_beat(Some(agent), Duration::from_millis(5), async {
            tokio::time::sleep(Duration::from_millis(80)).await;
            7
        })
        .await;
        assert_eq!(result, 7);
        let seen = activity::snapshot()
            .into_iter()
            .find(|s| s.source == Source::Agent && s.subject == agent)
            .expect("a signal for the agent");
        assert_eq!(seen.state, State::Progress);
        assert_eq!(
            with_beat(None, Duration::from_millis(1), async { 8 }).await,
            8
        );
    }
}
