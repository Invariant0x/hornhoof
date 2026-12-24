//! The mark of a line (`app_platform::processes`): what its client started stays when the line ends in an
//! ordinary way (idle, another model, another subscription), goes with the turn that is stopped, and all of it
//! goes with the agent, the task or the sign-in that is removed.

use app_platform::processes::end_marked;
use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};

/// The marks one manager of lines has given out, by the key of the line.
#[derive(Clone)]
pub(super) struct Tags<K>(Arc<Mutex<HashMap<K, String>>>);

impl<K> Default for Tags<K> {
    fn default() -> Self {
        Self(Arc::default())
    }
}

impl<K: Eq + Hash> Tags<K> {
    /// The mark of the line of `key`: a later line of the key has the same one.
    pub(super) fn line(&self, key: K) -> String {
        // No two keys of any manager share a mark, nor do two processes of this server.
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let mut given = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let fresh = || {
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            format!("{}.{number}", std::process::id())
        };
        given.entry(key).or_insert_with(fresh).clone()
    }

    /// Ends what was started by the lines `pick` takes, also by those that ended before. With none taken,
    /// no process is looked at.
    pub(super) fn end(&self, pick: impl Fn(&K) -> bool) {
        let mut marks = HashSet::new();
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|key, mark| {
                let taken = pick(key);
                if taken {
                    marks.insert(mark.clone());
                }
                !taken
            });
        if !marks.is_empty() {
            end_marked(0, None, |mark| marks.contains(mark));
        }
    }
}
