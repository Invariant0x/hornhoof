//! Room for one more line: the answer about memory is handed in.

use super::{LINE, Lines, OPENCODE_LINE, Starts, Step, make_room, relieve};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};
use std::time::Duration;

/// Lines of one kind: how long each idle one has stood (`None`: at work).
struct Fake(Mutex<Vec<Option<u64>>>);

impl Lines for Fake {
    fn look(&self, _task: bool) -> Step<'_, (bool, Option<Duration>)> {
        Box::pin(async move {
            let lines = self.0.lock().unwrap();
            let idle = lines.iter().flatten().max().copied();
            (!lines.is_empty(), idle.map(Duration::from_secs))
        })
    }

    fn end_idlest(&self, _task: bool) -> Step<'_, bool> {
        Box::pin(async move {
            let mut lines = self.0.lock().unwrap();
            let idlest = (0..lines.len()).max_by_key(|&i| lines[i]);
            let ended = idlest.filter(|&i| lines[i].is_some());
            ended.map(|i| lines.remove(i)).is_some()
        })
    }
}

/// Two kinds, and room while no more than `most` lines run.
async fn ask(
    kinds: [&[Option<u64>]; 2],
    most: usize,
    starting: bool,
) -> (bool, [Vec<Option<u64>>; 2]) {
    let fakes = kinds.map(|lines| Arc::new(Fake(Mutex::new(lines.to_vec()))));
    let lines: Vec<Arc<dyn Lines>> = fakes.iter().map(|f| f.clone() as Arc<dyn Lines>).collect();
    let fits = || {
        fakes
            .iter()
            .map(|f| f.0.lock().unwrap().len())
            .sum::<usize>()
            < most
    };
    let taken = make_room(&lines, starting, fits).await;
    (taken, fakes.map(|f| f.0.lock().unwrap().clone()))
}

#[tokio::test]
async fn with_room_nothing_ends() {
    let (taken, left) = ask([&[Some(9)], &[None]], 3, false).await;
    assert!(taken);
    assert_eq!(left, [vec![Some(9)], vec![None]]);
}

#[tokio::test]
async fn without_room_the_longest_idle_line_of_any_kind_ends_and_only_it() {
    // As while the kernel has not yet given the memory back: still no room after it.
    let (taken, left) = ask([&[Some(5), None], &[Some(9), Some(1)]], 1, false).await;
    assert!(taken);
    assert_eq!(left, [vec![Some(5), None], vec![Some(1)]]);
}

#[tokio::test]
async fn with_every_line_at_work_the_caller_is_busy() {
    let (taken, left) = ask([&[None], &[None]], 2, false).await;
    assert!(!taken);
    assert_eq!(left, [vec![None], vec![None]]);
    // A line that is still starting is one at work.
    assert!(!ask([&[], &[]], 0, true).await.0);
}

#[tokio::test]
async fn with_no_line_at_all_one_starts_anyway() {
    assert!(ask([&[], &[]], 0, false).await.0);
    assert!(ask([&[Some(3)], &[]], 0, false).await.0);
}

#[tokio::test]
async fn a_start_counts_only_while_its_line_lives() {
    let starts = Starts::new();
    let one = || Some(LINE);
    let line = starts
        .take(&[], one, LINE, true)
        .await
        .expect("the first line");
    assert!(
        starts.take(&[], one, LINE, true).await.is_none(),
        "it is still there"
    );
    // The line ended, or its start failed after it got its place.
    drop(line);
    assert!(
        starts.take(&[], one, LINE, true).await.is_some(),
        "its place stayed taken"
    );
}

#[tokio::test]
async fn lines_asked_for_at_once_see_each_other() {
    let starts = Starts::new();
    let one = || Some(LINE);
    let (a, b) = tokio::join!(
        starts.take(&[], one, LINE, true),
        starts.take(&[], one, LINE, true)
    );
    assert!(a.is_some() != b.is_some());
}

#[tokio::test]
async fn a_person_who_found_no_room_takes_the_freed_one_though_a_task_asks_first() {
    let starts = Starts::new();
    let at_work: Vec<Arc<dyn Lines>> = vec![Arc::new(Fake(Mutex::new(vec![None])))];
    let free = AtomicU64::new(0);
    let room = || Some(free.load(Ordering::SeqCst));
    assert!(starts.take(&at_work, room, LINE, false).await.is_none());
    assert!(starts.take(&at_work, room, LINE, true).await.is_none());
    free.store(LINE, Ordering::SeqCst);
    let task = starts.take(&at_work, room, LINE, false).await;
    assert!(task.is_none(), "the task went before the person");
    let person = starts.take(&at_work, room, LINE, true).await;
    assert!(person.is_some(), "the freed room is the person's");
    // Served, the person holds nobody back.
    drop(person);
    assert!(starts.take(&at_work, room, LINE, false).await.is_some());
}

#[tokio::test]
async fn with_nothing_running_a_task_starts_while_a_person_waits() {
    let starts = Starts::new();
    let at_work: Vec<Arc<dyn Lines>> = vec![Arc::new(Fake(Mutex::new(vec![None])))];
    assert!(
        starts
            .take(&at_work, || Some(0), LINE, true)
            .await
            .is_none()
    );
    assert!(starts.take(&[], || Some(0), LINE, false).await.is_some());
}

#[tokio::test]
async fn a_short_memory_ends_one_idle_line_and_waits_before_the_next() {
    let fake = Arc::new(Fake(Mutex::new(vec![Some(9), None, Some(1)])));
    let lines: [Arc<dyn Lines>; 1] = [fake.clone()];
    let mut last = None;
    relieve(&lines, Some(LINE), &mut last).await;
    assert_eq!(fake.0.lock().unwrap().len(), 3, "there is room");
    relieve(&lines, Some(LINE - 1), &mut last).await;
    relieve(&lines, Some(0), &mut last).await;
    assert_eq!(*fake.0.lock().unwrap(), vec![None, Some(1)]);
}

#[tokio::test]
async fn a_larger_line_takes_more_of_the_room() {
    let starts = Starts::new();
    let free = || Some(LINE * 2);
    let _larger = starts.take(&[], free, OPENCODE_LINE, true).await;
    assert!(starts.take(&[], free, LINE, true).await.is_none());
}
