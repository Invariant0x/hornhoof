//! A letter's request id makes a chat repeat safe, also across a restart.
//!
//! The same request id for the same profile and agent never reaches the model twice: a repeat while
//! the first call is running is refused, a repeat after it returns the reply that was already paid
//! for, including a reply that arrived during a pause. The reply is written to the private data
//! directory (owner-only directory and file, nothing in any log) before it is handed back, so a
//! restart of the server keeps it. A kept reply expires after a day, and the directory is bounded by
//! count and size; the oldest go first.

use std::{
    collections::HashMap,
    fs,
    io::Write,
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const MAX_KEPT: usize = 256;
const MAX_KEPT_BYTES: u64 = 8 << 20;
const MAX_REPLY_BYTES: usize = 1 << 20;
const LIFETIME_MS: u64 = 24 * 60 * 60 * 1000;
const FOLDER: &str = "replies";

#[derive(Serialize, Deserialize)]
struct Kept {
    at: u64,
    reply: String,
}

struct Shared {
    running: Mutex<HashMap<String, ()>>,
    /// `None`: the private data directory of the application, looked up when needed.
    dir: Option<PathBuf>,
    clock: fn() -> u64,
}

#[derive(Clone)]
pub(super) struct Replays(Arc<Shared>);

impl Default for Replays {
    fn default() -> Self {
        Self(Arc::new(Shared {
            running: Mutex::default(),
            dir: None,
            clock: now_ms,
        }))
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

pub(super) enum Begin {
    Fresh(Guard),
    Done(String),
    Running,
}

pub(super) struct Guard {
    owner: Replays,
    key: String,
    finished: bool,
}

pub(super) fn key(profile: &str, agent: &str, request: &str) -> String {
    format!("{profile}\u{0}{agent}\u{0}{request}")
}

impl Replays {
    #[cfg(test)]
    pub(super) fn in_dir(dir: PathBuf) -> Self {
        Self::with_clock(dir, now_ms)
    }

    #[cfg(test)]
    fn with_clock(dir: PathBuf, clock: fn() -> u64) -> Self {
        Self(Arc::new(Shared {
            running: Mutex::default(),
            dir: Some(dir),
            clock,
        }))
    }

    fn folder(&self) -> Option<PathBuf> {
        match &self.0.dir {
            Some(dir) => Some(dir.clone()),
            None => super::profiles::private_root()
                .ok()
                .map(|root| root.join("provider").join(FOLDER)),
        }
    }

    fn file(folder: &Path, key: &str) -> PathBuf {
        let hash: String = Sha256::digest(key.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        folder.join(format!("{hash}.json"))
    }

    pub(super) fn begin(&self, key: String) -> Begin {
        if let Some(reply) = self.read(&key) {
            return Begin::Done(reply);
        }
        let Ok(mut running) = self.0.running.lock() else {
            return Begin::Fresh(Guard::new(self.clone(), key));
        };
        if running.contains_key(&key) {
            return Begin::Running;
        }
        running.insert(key.clone(), ());
        Begin::Fresh(Guard::new(self.clone(), key))
    }

    fn read(&self, key: &str) -> Option<String> {
        let path = Self::file(&self.folder()?, key);
        let meta = fs::symlink_metadata(&path).ok()?;
        if !meta.is_file() || meta.len() > (MAX_REPLY_BYTES as u64) + 1024 {
            return None;
        }
        let kept: Kept = serde_json::from_slice(&fs::read(&path).ok()?).ok()?;
        if (self.0.clock)().saturating_sub(kept.at) >= LIFETIME_MS {
            let _ = fs::remove_file(&path);
            return None;
        }
        Some(kept.reply)
    }

    /// Writes the reply to disk (owner-only, atomically) and frees the id. The client has the reply
    /// whatever happens here; a failure is one line in the log, without the text of the reply.
    fn keep(&self, key: &str, reply: &str) {
        if let Ok(mut running) = self.0.running.lock() {
            running.remove(key);
        }
        if let Err(error) = self.persist(key, reply) {
            eprintln!("reply not persisted: {:?}", error.kind());
        }
    }

    fn persist(&self, key: &str, reply: &str) -> std::io::Result<()> {
        if reply.len() > MAX_REPLY_BYTES {
            return Err(std::io::ErrorKind::InvalidInput.into());
        }
        let folder = self.folder().ok_or(std::io::ErrorKind::NotFound)?;
        super::session::private_dir(&folder).map_err(|_| std::io::ErrorKind::PermissionDenied)?;
        let bytes = serde_json::to_vec(&Kept {
            at: (self.0.clock)(),
            reply: reply.to_owned(),
        })?;
        let path = Self::file(&folder, key);
        let tmp = path.with_extension("tmp");
        let _ = fs::remove_file(&tmp);
        let written = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)
            .and_then(|mut f| f.write_all(&bytes).and_then(|()| f.sync_all()))
            .and_then(|()| fs::rename(&tmp, &path));
        if let Err(error) = written {
            let _ = fs::remove_file(&tmp);
            return Err(error);
        }
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        self.sweep(&folder);
        Ok(())
    }

    /// Removes expired entries, then the oldest ones beyond the count and size bounds.
    fn sweep(&self, folder: &Path) {
        let now = (self.0.clock)();
        let mut entries: Vec<(u64, u64, PathBuf)> = Vec::new();
        let Ok(dir) = fs::read_dir(folder) else {
            return;
        };
        for entry in dir.flatten() {
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if !meta.is_file() || path.extension().is_none_or(|e| e != "json") {
                continue;
            }
            let at = fs::read(&path)
                .ok()
                .and_then(|b| serde_json::from_slice::<Kept>(&b).ok())
                .map(|k| k.at);
            match at {
                Some(at) if now.saturating_sub(at) < LIFETIME_MS => {
                    entries.push((at, meta.len(), path))
                }
                _ => {
                    let _ = fs::remove_file(&path);
                }
            }
        }
        entries.sort_by_key(|(at, _, _)| *at);
        let mut total: u64 = entries.iter().map(|(_, len, _)| len).sum();
        let mut count = entries.len();
        for (_, len, path) in &entries {
            if count <= MAX_KEPT && total <= MAX_KEPT_BYTES {
                break;
            }
            if fs::remove_file(path).is_ok() {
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

impl Guard {
    fn new(owner: Replays, key: String) -> Self {
        Self {
            owner,
            key,
            finished: false,
        }
    }

    /// The model answered: a repeat gets this reply, also after a restart.
    pub(super) fn finish(&mut self, reply: &str) {
        self.finished = true;
        self.owner.keep(&self.key, reply);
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
    use std::sync::atomic::{AtomicU64, Ordering};

    static CLOCK: AtomicU64 = AtomicU64::new(1_000_000);
    fn clock() -> u64 {
        CLOCK.load(Ordering::SeqCst)
    }
    fn dir(tag: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("hh-replay-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        path
    }

    #[test]
    fn a_reply_survives_a_restart_and_only_for_the_same_profile_agent_and_request() {
        let path = dir("restart");
        let k = key("p1", "mira", "req-1");
        let first = Replays::with_clock(path.clone(), || 5_000);
        let Begin::Fresh(mut guard) = first.begin(k.clone()) else {
            panic!("first call is fresh")
        };
        assert!(matches!(first.begin(k.clone()), Begin::Running));
        guard.finish("paid answer");
        // a restart: new state over the same directory
        let second = Replays::with_clock(path.clone(), || 5_000);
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
        let _ = fs::remove_dir_all(&path);
    }

    #[test]
    fn a_reply_that_cannot_be_written_is_not_kept_but_nothing_breaks() {
        let path = dir("unwritable");
        fs::write(&path, b"a file where the directory should be").unwrap();
        let replays = Replays::with_clock(path.clone(), || 5_000);
        let k = key("p1", "mira", "req-3");
        let Begin::Fresh(mut guard) = replays.begin(k.clone()) else {
            panic!()
        };
        guard.finish("answer");
        assert!(
            replays.persist(&k, "answer").is_err(),
            "the failure is reported to the log line"
        );
        assert!(
            matches!(replays.begin(k), Begin::Fresh(_)),
            "nothing was kept, the id is free"
        );
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn a_call_that_fails_frees_the_id() {
        let path = dir("fail");
        let replays = Replays::with_clock(path.clone(), || 5_000);
        let k = key("p1", "mira", "req-2");
        drop(replays.begin(k.clone()));
        assert!(matches!(replays.begin(k), Begin::Fresh(_)));
        let _ = fs::remove_dir_all(&path);
    }

    #[test]
    fn an_expired_reply_is_removed_and_the_directory_is_bounded() {
        let path = dir("expiry");
        let replays = Replays::with_clock(path.clone(), clock);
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
        assert_eq!(
            fs::read_dir(&path).unwrap().count(),
            0,
            "the expired file is gone"
        );
        // the bound by count: the oldest go first
        for i in 0..(MAX_KEPT + 5) {
            CLOCK.fetch_add(1, Ordering::SeqCst);
            if let Begin::Fresh(mut g) = replays.begin(key("p", "a", &i.to_string())) {
                g.finish("x");
            }
        }
        assert!(fs::read_dir(&path).unwrap().count() <= MAX_KEPT);
        assert!(
            matches!(replays.begin(key("p", "a", "0")), Begin::Fresh(_)),
            "the oldest was dropped"
        );
        assert!(matches!(
            replays.begin(key("p", "a", &(MAX_KEPT + 4).to_string())),
            Begin::Done(_)
        ));
        let _ = fs::remove_dir_all(&path);
    }
}
