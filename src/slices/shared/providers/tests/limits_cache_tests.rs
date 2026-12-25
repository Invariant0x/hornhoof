//! F45 (N3, by 93b04110): the limits of a profile are read by one process at a time, kept for a minute, and
//! at most two profiles are read at once. No real time passes and no process starts: the clock is moved by
//! hand, and the stand-in provider CLI waits for a permit the test gives, so every count is exact.
use super::*;
use serde_json::json;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::SeqCst};
use tokio::sync::Semaphore;

/// A clock the test moves by hand.
#[derive(Clone, Default)]
struct Hand(Arc<AtomicU64>);

impl Hand {
    fn clock(&self) -> Clock {
        let now = self.0.clone();
        Arc::new(move || Duration::from_millis(now.load(SeqCst)))
    }
    fn advance(&self, by: Duration) {
        self.0.fetch_add(by.as_millis() as u64, SeqCst);
    }
}

/// The stand-in CLI: counts the reads started and the most running at once; a read ends when it is given a
/// permit.
#[derive(Clone)]
struct Cli {
    calls: Arc<AtomicUsize>,
    live: Arc<AtomicUsize>,
    peak: Arc<AtomicUsize>,
    gate: Arc<Semaphore>,
}

impl Cli {
    /// A stand-in CLI whose gate holds `permits` reads: closed (0) until the test opens it with `release`. A
    /// wrong count makes a read hang, not pass, so the asserts on the counts stand before any await of an answer.
    fn gated(permits: usize) -> Self {
        Self {
            calls: Arc::default(),
            live: Arc::default(),
            peak: Arc::default(),
            gate: Arc::new(Semaphore::new(permits)),
        }
    }
    fn release(&self, reads: usize) {
        self.gate.add_permits(reads);
    }
    fn calls(&self) -> usize {
        self.calls.load(SeqCst)
    }
    fn live(&self) -> usize {
        self.live.load(SeqCst)
    }
    fn peak(&self) -> usize {
        self.peak.load(SeqCst)
    }
    async fn read(&self) -> Value {
        let number = self.calls.fetch_add(1, SeqCst) + 1;
        let now = self.live.fetch_add(1, SeqCst) + 1;
        self.peak.fetch_max(now, SeqCst);
        self.gate.acquire().await.unwrap().forget();
        self.live.fetch_sub(1, SeqCst);
        json!({"available": true, "windows": [{"minutes": 300, "percent": 12.0, "reset": number}]})
    }
}

/// Lets every task that can run, run, until each waits for something (a permit or a lock).
async fn settle() {
    for _ in 0..200 {
        tokio::task::yield_now().await;
    }
}

fn start(cache: &Arc<LimitsCache>, cli: &Cli, profile: &str) -> tokio::task::JoinHandle<Value> {
    let (cache, cli, profile) = (cache.clone(), cli.clone(), profile.to_owned());
    tokio::spawn(async move { cache.read(&profile, || cli.read()).await })
}

fn cache(hand: &Hand) -> Arc<LimitsCache> {
    Arc::new(LimitsCache::new(
        TTL,
        PARALLEL,
        hand.clock(),
        Arc::new(|| None),
    ))
}

#[tokio::test]
async fn eight_requests_for_one_profile_start_one_read_and_share_its_answer() {
    let (hand, cli) = (Hand::default(), Cli::gated(0));
    let cache = cache(&hand);
    let all: Vec<_> = (0..8).map(|_| start(&cache, &cli, "p1")).collect();
    settle().await;
    assert_eq!(cli.calls(), 1, "the others wait for the one read");
    cli.release(1);
    let mut answers = vec![];
    for task in all {
        answers.push(task.await.unwrap());
    }
    assert_eq!(cli.calls(), 1);
    assert!(answers.iter().all(|a| *a == answers[0]), "{answers:?}");
}

#[tokio::test]
async fn an_answer_is_kept_for_the_ttl_and_a_forget_or_the_end_of_it_reads_again() {
    let (hand, cli) = (Hand::default(), Cli::gated(100));
    let cache = cache(&hand);
    let read = |profile: &'static str| {
        let (cache, cli) = (cache.clone(), cli.clone());
        async move { cache.read(profile, || cli.read()).await }
    };
    let first = read("p1").await;
    assert_eq!(read("p1").await, first);
    assert_eq!(cli.calls(), 1);
    // Just before the end of the ttl the answer is still the stored one.
    hand.advance(TTL - Duration::from_millis(1));
    assert_eq!(read("p1").await, first);
    assert_eq!(cli.calls(), 1);
    // At the ttl it is read again.
    hand.advance(Duration::from_millis(1));
    assert_ne!(read("p1").await, first);
    assert_eq!(cli.calls(), 2);
    // Another profile is its own reading.
    read("p2").await;
    assert_eq!(cli.calls(), 3);
    // A removed or disconnected profile is read again at once, inside the ttl.
    read("p1").await;
    assert_eq!(cli.calls(), 3);
    cache.forget("p1");
    read("p1").await;
    assert_eq!(cli.calls(), 4);
    // An answer that says "unavailable" is kept as well (a broken client is not asked over and over); a
    // sign-in or a forget is what lifts it.
    let broken = |profile: &'static str| {
        let cache = cache.clone();
        async move { cache.read(profile, || async { usage::unavailable() }).await }
    };
    assert_eq!(broken("p3").await["available"], false);
    assert_eq!(read("p3").await["available"], false, "kept for the ttl");
    assert_eq!(cli.calls(), 4);
    cache.forget("p3");
    assert_eq!(read("p3").await["available"], true);
}

#[tokio::test]
async fn at_most_two_profiles_are_read_at_once() {
    let (hand, cli) = (Hand::default(), Cli::gated(0));
    let cache = cache(&hand);
    let all: Vec<_> = (0..6)
        .map(|n| start(&cache, &cli, &format!("p{n}")))
        .collect();
    settle().await;
    assert_eq!((cli.calls(), cli.live(), cli.peak()), (2, 2, 2));
    cli.release(1);
    settle().await;
    assert_eq!((cli.calls(), cli.live()), (3, 2), "one ended, one began");
    cli.release(5);
    for task in all {
        task.await.unwrap();
    }
    assert_eq!(cli.calls(), 6);
    assert!(cli.peak() <= 2, "peak {}", cli.peak());
}

#[tokio::test]
async fn a_read_begun_after_a_forget_neither_waits_for_nor_takes_the_answer_before_it() {
    let (hand, cli) = (Hand::default(), Cli::gated(0));
    let cache = cache(&hand);
    let before = start(&cache, &cli, "p1");
    settle().await;
    assert_eq!(cli.calls(), 1);
    // The account changed while that read was running: what it brings is the old account's.
    cache.forget("p1");
    let after = start(&cache, &cli, "p1");
    settle().await;
    assert_eq!(cli.calls(), 2, "the new read is its own");
    // Two reads end; a third permit is only so that a cache that reads again here ends too, and fails the count.
    cli.release(3);
    let (old, new) = (before.await.unwrap(), after.await.unwrap());
    assert_ne!(old, new);
    // And what is stored afterwards is the new read's.
    let again = start(&cache, &cli, "p1").await.unwrap();
    assert_eq!(again, new);
    assert_eq!(cli.calls(), 2);
}

/// Figures as a provider gives them, and an answer without any.
fn figures(percent: f64) -> Value {
    json!({"available": true, "windows": [{"minutes": 300, "percent": percent, "reset": 2}]})
}

#[tokio::test]
async fn the_last_figures_are_answered_at_once_after_a_restart_and_outlive_a_failed_read() {
    let folder = super::super::super::resources()
        .temp("limits-kept")
        .unwrap();
    let kept = Arc::new(folder.sub_create("data", 0o700).unwrap());
    let server = |hand: &Hand| {
        let kept = kept.clone();
        let disk: Disk = Arc::new(move || kept.try_clone().ok());
        LimitsCache::new(TTL, PARALLEL, hand.clock(), disk)
    };
    let hand = Hand::default();
    let first = server(&hand);
    assert!(first.stored("p1").is_none(), "nothing was ever read");
    first.read("p1", || async { figures(12.0) }).await;
    assert!(
        first.stored("p1").is_none(),
        "the fresh answer is given itself"
    );

    // The server starts again: the figures are there before any CLI is read.
    let second = server(&hand);
    let shown = second.stored("p1").expect("kept on disk");
    assert_eq!(shown["status"], "refreshing");
    assert_eq!(shown["windows"], figures(12.0)["windows"]);
    // The read behind them fails: they stay and say so, and no new read starts within the ttl.
    let failed = second.read("p1", || async { usage::unavailable() }).await;
    assert_eq!(
        (&failed["status"], &failed["available"]),
        (&json!("kept"), &json!(true))
    );
    assert!(second.stored("p1").is_none());
    // An ended sign-in is said as it is, not hidden behind old figures.
    hand.advance(TTL);
    let ended = json!({"available": false, "status": "signed_out", "windows": []});
    let said = second.read("p1", || async { ended.clone() }).await;
    assert_eq!(said, ended);
    hand.advance(TTL);
    assert!(second.stored("p1").is_none());
    // Another account: nothing of the old one is left, here or after a restart.
    second.forget("p1");
    assert!(second.stored("p1").is_none());
    assert!(server(&hand).stored("p1").is_none());
}

#[tokio::test]
async fn figures_of_the_account_before_a_forget_are_not_kept() {
    let (hand, cli) = (Hand::default(), Cli::gated(0));
    let cache = cache(&hand);
    let before = start(&cache, &cli, "p1");
    settle().await;
    cache.forget("p1");
    cli.release(1);
    before.await.unwrap();
    assert!(cache.stored("p1").is_none());
}

/// What the CLI was told with an answer stands for a read of the usage page, for as long as one does.
#[tokio::test]
async fn figures_told_with_an_answer_are_a_fresh_read() {
    let hand = Hand::default();
    let cache = LimitsCache::new(TTL, PARALLEL, hand.clock(), Arc::new(|| None));
    let told = json!({"available":true,"windows":[{"minutes":10080,"percent":37.0,"reset":9}]});
    cache.answered("p", told.clone()).await;
    hand.advance(CLAUDE_TTL - Duration::from_secs(1));
    assert_eq!(
        cache.read("p", || async { usage::unavailable() }).await,
        told
    );
    hand.advance(Duration::from_secs(1));
    assert!(cache.stale("p"));
    // A page that says nothing then leaves the figures.
    let kept = cache.read("p", || async { usage::unavailable() }).await;
    assert_eq!(
        (&kept["status"], &kept["windows"]),
        (&json!("kept"), &told["windows"])
    );
}

/// A sign-in that may not read its usage page: what a question of it brought is shown until it is an hour old.
#[tokio::test]
async fn a_figure_nobody_measured_for_an_hour_is_asked_again() {
    const MINUTE: Duration = Duration::from_secs(60);
    let hand = Hand::default();
    let cache = LimitsCache::new(TTL, PARALLEL, hand.clock(), Arc::new(|| None));
    let asked = std::cell::Cell::new(0);
    let reset = chrono::Utc::now().timestamp() + 7 * 86_400;
    let figures = |percent: u32| json!({"available":true,"windows":[{"minutes":10080,"percent":percent,"reset":reset}]});
    // The reading of `of`, with a stand-in for the CLI, and past the time its last answer lasts.
    let look = async |looked: bool, paused: bool| {
        cache.slots.lock().unwrap().clear();
        let read = cache.read("p", || async {
            if cache.due("p", looked, paused) {
                asked.set(asked.get() + 1);
                figures(asked.get())
            } else {
                json!({"available":false,"status":"no_usage","windows":[]})
            }
        });
        read.await["windows"][0]["percent"].as_u64()
    };
    // After a start nothing is known of when the figure was measured: one question.
    assert_eq!(look(true, false).await, Some(1));
    hand.advance(59 * MINUTE);
    assert_eq!((look(true, false).await, asked.get()), (Some(1), 1));
    hand.advance(MINUTE);
    assert_eq!((look(true, false).await, asked.get()), (Some(2), 2));
    // The answer of a turn is a measurement and puts the question off.
    hand.advance(30 * MINUTE);
    cache.answered("p", figures(40)).await;
    hand.advance(30 * MINUTE);
    assert_eq!((look(true, false).await, asked.get()), (Some(40), 2));
    hand.advance(30 * MINUTE);
    // None on a pause, and none where nobody looks at the list and the figure still stands.
    assert_eq!((look(true, true).await, asked.get()), (Some(40), 2));
    assert_eq!((look(false, false).await, asked.get()), (Some(40), 2));
    assert_eq!((look(true, false).await, asked.get()), (Some(3), 3));
}
