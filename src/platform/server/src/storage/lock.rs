//! The lock a slice puts around the read-modify-write of its own store file, and the way to run
//! that work off the async threads. It carries no texts: the slice says what it answers.

use std::sync::{Mutex, MutexGuard};

/// Orders one slice's store work. A panic of a holder poisons it, as with a plain `Mutex`: the
/// slice then answers its own refusal, and so on until the server restarts.
#[derive(Default)]
pub struct StoreLock(Mutex<()>);

impl StoreLock {
    pub const fn new() -> Self {
        Self(Mutex::new(()))
    }

    /// The guard, or `None` when an earlier holder panicked.
    pub fn hold(&self) -> Option<MutexGuard<'_, ()>> {
        self.0.lock().ok()
    }

    /// Runs `work` under the lock on a blocking thread. A poisoned lock answers `poisoned`; a
    /// `work` that panics (or a runtime that went away) answers `lost`.
    pub async fn run<T, E>(
        &'static self,
        work: impl FnOnce() -> Result<T, E> + Send + 'static,
        poisoned: E,
        lost: E,
    ) -> Result<T, E>
    where
        T: Send + 'static,
        E: Send + 'static,
    {
        let job = tokio::task::spawn_blocking(move || {
            let _guard = self.hold().ok_or(poisoned)?;
            work()
        });
        job.await.unwrap_or(Err(lost))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::Duration;

    #[tokio::test]
    async fn work_keeps_its_own_answer_and_runs_one_at_a_time() {
        static LOCK: StoreLock = StoreLock::new();
        static INSIDE: AtomicU32 = AtomicU32::new(0);
        static OVERLAPS: AtomicU32 = AtomicU32::new(0);
        let job = |n: u32| {
            LOCK.run(
                move || {
                    if INSIDE.fetch_add(1, Ordering::SeqCst) != 0 {
                        OVERLAPS.fetch_add(1, Ordering::SeqCst);
                    }
                    std::thread::sleep(Duration::from_millis(15));
                    INSIDE.fetch_sub(1, Ordering::SeqCst);
                    if n == 3 { Err("refused") } else { Ok(n) }
                },
                "poisoned",
                "lost",
            )
        };
        let (a, b, c, d) = tokio::join!(job(1), job(2), job(3), job(4));
        assert_eq!((a, b, c, d), (Ok(1), Ok(2), Err("refused"), Ok(4)));
        assert_eq!(OVERLAPS.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn a_panic_is_lost_and_poisons_the_lock_as_a_plain_mutex_does() {
        static LOCK: StoreLock = StoreLock::new();
        let lost = LOCK
            .run(
                || -> Result<u8, &str> { panic!("a holder dies") },
                "poisoned",
                "lost",
            )
            .await;
        assert_eq!(lost, Err("lost"));
        let after = LOCK.run(|| Ok::<_, &str>(1), "poisoned", "lost").await;
        assert_eq!(after, Err("poisoned"));
        assert!(LOCK.hold().is_none());
    }

    #[test]
    fn hold_gives_the_guard_while_the_lock_is_sound() {
        static LOCK: StoreLock = StoreLock::new();
        assert!(LOCK.hold().is_some());
    }
}
