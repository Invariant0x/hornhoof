//! The slice's files on disk: records, streaming a file or one range of it, undoing an upload
//! whose request went away, and removing drafts nobody sent.
use std::io::{self, Read, Seek};
use std::sync::{Arc, Mutex};

use app_platform::storage::{SliceStore, StoreError};
use axum::body::{Body, Bytes};

use super::media::{self, Thread};
use super::{Attachment, paths};

/// A draft (a file not sent with any letter) is removed after this long.
pub(crate) const DRAFT_TTL_MS: u64 = 24 * 60 * 60 * 1000;
/// A file bound to a letter that was never confirmed as written is a draft again after this long.
pub(crate) const PENDING_TTL_MS: u64 = 10 * 60 * 1000;
/// A look at a draft is written down at most this often.
const SEEN_EVERY_MS: u64 = 60 * 60 * 1000;
/// Bytes read from disk per piece of a streamed answer.
pub(crate) const CHUNK: usize = 64 * 1024;

pub(crate) fn record(
    store: &SliceStore,
    thread: &Thread,
    id: &str,
) -> io::Result<Option<Attachment>> {
    let (_, rel) = paths(thread, id);
    Ok(store
        .read_json::<Attachment>(&rel)?
        .filter(|a| a.id == id && a.thread == thread.key()))
}

/// Which part of the file an answer carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Part {
    Whole,
    Range(u64, u64),
    Unsatisfiable,
}

/// Opens the file and streams the part `range` asks for, a piece at a time: the file is never
/// held in memory whole. `None`: there is no such file.
pub(crate) async fn open(
    store: &SliceStore,
    blob: &str,
    range: Option<&str>,
) -> io::Result<Option<(Body, u64, Part)>> {
    let store = store.clone();
    let blob = blob.to_owned();
    let range = range.map(str::to_owned);
    // The platform hands out the opened file; opening, seeking and every read below run on the
    // blocking pool, so the slice never touches the file system itself.
    tokio::task::spawn_blocking(move || {
        let Some((mut file, len)) = store.open_blob(&blob)? else {
            return Ok(None);
        };
        let (start, count, part) = match media::range(range.as_deref(), len) {
            Err(()) => return Ok(Some((Body::empty(), len, Part::Unsatisfiable))),
            Ok(None) => (0, len, Part::Whole),
            Ok(Some((start, end))) => (start, end - start + 1, Part::Range(start, end)),
        };
        file.seek(io::SeekFrom::Start(start))?;
        Ok(Some((stream(file, count), len, part)))
    })
    .await
    .map_err(io::Error::other)?
}

/// Streams `count` bytes from where `file` stands, a piece of at most [`CHUNK`] bytes at a time;
/// each read runs on the blocking pool.
pub(crate) fn stream<R: Read + Send + 'static>(file: R, count: u64) -> Body {
    let pieces = futures_util::stream::unfold((Some(file), count), |(file, left)| async move {
        let mut file = file.filter(|_| left > 0)?;
        let want = CHUNK.min(left as usize);
        let read = tokio::task::spawn_blocking(move || {
            let mut buf = vec![0u8; want];
            let got = file.read(&mut buf);
            (file, buf, got)
        })
        .await;
        let (file, mut buf, got) = match read {
            Ok(done) => done,
            Err(e) => return Some((Err(io::Error::other(e)), (None, 0))),
        };
        match got {
            Ok(0) => Some((
                Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "the file became shorter",
                )),
                (None, 0),
            )),
            Ok(n) => {
                buf.truncate(n);
                Some((Ok(Bytes::from(buf)), (Some(file), left - n as u64)))
            }
            Err(e) => Some((Err(e), (None, 0))),
        }
    });
    Body::from_stream(pieces)
}

/// An upload being written, held by the request's handler. If the request is dropped before the
/// answer (cancel, broken connection, a pause that cancels it), the file and its record are
/// removed — by the writer when it ends, or right here if it has ended already.
pub(crate) struct Pending(Arc<Inner>);

/// The writer's side of a [`Pending`] upload.
pub(crate) struct Writer(Arc<Inner>);

struct Inner {
    store: SliceStore,
    blob: String,
    record: String,
    state: Mutex<Stage>,
}

#[derive(Default)]
struct Stage {
    written: bool,
    abandoned: bool,
    kept: bool,
}

impl Inner {
    fn stage(&self) -> std::sync::MutexGuard<'_, Stage> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn undo(&self) {
        let _ = self.store.remove(&self.blob);
        let _ = self.store.remove(&self.record);
    }
}

impl Pending {
    pub(crate) fn new(store: SliceStore, blob: String, record: String) -> (Self, Writer) {
        let inner = Arc::new(Inner {
            store,
            blob,
            record,
            state: Mutex::new(Stage::default()),
        });
        (Self(Arc::clone(&inner)), Writer(inner))
    }

    /// The answer is being sent: the file stays.
    pub(crate) fn keep(&self) {
        self.0.stage().kept = true;
    }
}

impl Writer {
    /// The write ended. If the request was given up meanwhile, undo it now.
    pub(crate) fn finish(self, ok: bool) {
        let mut s = self.0.stage();
        s.written = ok;
        if ok && s.abandoned {
            drop(s);
            self.0.undo();
        }
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        let mut s = self.0.stage();
        if s.kept {
            return;
        }
        s.abandoned = true;
        if s.written {
            drop(s);
            let inner = Arc::clone(&self.0);
            // Removing touches the disk; it never runs on the async worker.
            std::thread::spawn(move || inner.undo());
        }
    }
}

/// Taken by whoever changes a record's state: attaching a draft to a letter, sweeping old
/// drafts. A draft is never swept while a letter takes it.
pub(crate) static RECORDS: Mutex<()> = Mutex::new(());

/// What the sweep does to one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Due {
    /// A draft nobody sent or looked at for a day: removed, its space freed.
    Remove,
    /// Taken by a letter that was never confirmed as written (cancelled, broken, crashed) for ten
    /// minutes: a draft again, with a new day.
    Release,
}

/// What is due for this record at `now`, if anything.
fn due(a: &Attachment, now: u64) -> Option<Due> {
    let age = |at: u64| now.saturating_sub(at);
    if a.key.is_some() {
        // A group's or meeting's file: a letter written for an agent stays; one not written for ten minutes goes.
        return a
            .recipients
            .iter()
            .any(|s| !a.is_confirmed(s) && age(s.since_ms) >= PENDING_TTL_MS)
            .then_some(Due::Release);
    }
    match (&a.attached_to, a.pending_since_ms) {
        (Some(_), Some(at)) if age(at) >= PENDING_TTL_MS => Some(Due::Release),
        (None, _) if age(a.created_at_ms.max(a.seen_at_ms.unwrap_or(0))) >= DRAFT_TTL_MS => {
            Some(Due::Remove)
        }
        _ => None,
    }
}

/// Every record of the slice, read without the records lock (records are written whole, so a read never sees half
/// of one).
pub(crate) fn records(store: &SliceStore) -> Vec<(Thread, Attachment)> {
    // The platform lists only this slice's folders, never through a link.
    let Ok(folders) = store.list("message-media") else {
        return Vec::new();
    };
    folders
        .iter()
        .filter(|(_, is_folder)| *is_folder)
        .filter_map(|(folder, _)| Thread::from_folder(folder))
        .flat_map(|thread| {
            let here = records_of(store, &thread);
            here.into_iter().map(move |a| (thread.clone(), a))
        })
        .collect()
}

/// The records of one conversation, as [`records`] reads them: no other folder is opened.
pub(crate) fn records_of(store: &SliceStore, thread: &Thread) -> Vec<Attachment> {
    let files = store.list(&thread.folder()).unwrap_or_default();
    files
        .iter()
        .filter(|(_, is_folder)| !*is_folder)
        .filter_map(|(name, _)| name.strip_suffix(".json"))
        .filter(|id| media::valid_id(id))
        .filter_map(|id| record(store, thread, id).ok()?)
        .collect()
}

/// Writes a new file: the record first. Bytes without one are what a stopped server left and the sweep removes
/// them, so no file may lie so even for a moment. The record is taken away if the bytes fail.
pub(crate) fn write_new(
    store: &SliceStore,
    thread: &Thread,
    attachment: &Attachment,
    bytes: &[u8],
) -> Result<(), StoreError> {
    let (blob, record) = paths(thread, &attachment.id);
    store.write_json(&record, attachment)?;
    store.write_blob(&blob, bytes).inspect_err(|_| {
        let _ = store.remove(&record);
    })?;
    Ok(())
}

/// The words of the recording at `blob`, where they were written beside it.
pub(crate) fn words(store: &SliceStore, blob: &str) -> Option<String> {
    let (mut file, _) = store.open_blob(&beside(blob)).ok()??;
    let mut text = String::new();
    file.read_to_string(&mut text).ok()?;
    Some(text)
}

pub(super) fn beside(blob: &str) -> String {
    format!("{}-text.bin", blob.trim_end_matches(".bin"))
}

/// Removes bytes that have no record: the server stopped between the two writes, nothing names them and nothing
/// else frees their space. A new file is written record first ([`write_new`]) and every removal takes the bytes first, so no file
/// in use is ever without one.
fn drop_orphans(store: &SliceStore) -> usize {
    let Ok(folders) = store.list("message-media") else {
        return 0;
    };
    let mut removed = 0;
    for (folder, _) in folders.iter().filter(|(_, is_folder)| *is_folder) {
        if Thread::from_folder(folder).is_none() {
            continue;
        }
        let Ok(files) = store.list(&format!("message-media/{folder}")) else {
            continue;
        };
        for (name, _) in files.iter().filter(|(_, is_folder)| !*is_folder) {
            // The words of a voice message are the record's as its bytes are.
            let Some(leaf) = name.strip_suffix(".bin") else {
                continue;
            };
            let id = leaf.strip_suffix("-text").unwrap_or(leaf);
            if !media::valid_id(id) {
                continue;
            }
            if files.binary_search(&(format!("{id}.json"), false)).is_ok() {
                continue;
            }
            let at = format!("message-media/{folder}/{id}");
            // An upload may have begun after the listing; a record that cannot be read keeps its bytes.
            let record = store.read_json::<serde_json::Value>(&format!("{at}.json"));
            let lost = format!("message-media/{folder}/{name}");
            if matches!(record, Ok(None)) && matches!(store.remove(&lost), Ok(true)) {
                removed += 1;
            }
        }
    }
    removed
}

/// Every file that looks due.
pub(crate) fn candidates(store: &SliceStore, now: u64) -> Vec<(Thread, String)> {
    records(store)
        .into_iter()
        .filter(|(_, a)| due(a, now).is_some())
        .map(|(thread, a)| (thread, a.id))
        .collect()
}

/// Does what is due for one file, after reading its record again under the records lock: a file
/// a letter took meanwhile, or a draft just looked at, is left alone.
pub(crate) fn settle(store: &SliceStore, thread: &Thread, id: &str, now: u64) -> Option<Due> {
    let _one = RECORDS.lock().unwrap_or_else(|e| e.into_inner());
    let mut a = record(store, thread, id).ok()??;
    let due = due(&a, now)?;
    let (blob, rec) = paths(thread, id);
    let done = match due {
        Due::Remove => store.remove(&blob).is_ok() && store.remove(&rec).is_ok(),
        Due::Release if a.key.is_some() => {
            let stale: Vec<_> = a
                .recipients
                .iter()
                .filter(|s| !a.is_confirmed(s) && now.saturating_sub(s.since_ms) >= PENDING_TTL_MS)
                .cloned()
                .collect();
            a.drop_seats(|s| stale.contains(s), now);
            store.write_json(&rec, &a).is_ok()
        }
        Due::Release => {
            a.attached_to = None;
            a.pending_since_ms = None;
            a.created_at_ms = now;
            store.write_json(&rec, &a).is_ok()
        }
    };
    done.then_some(due)
}

/// One pass over all conversations; the lock is held for one file at a time, never for the walk.
/// Returns how many files were removed or released.
pub(crate) fn sweep_now(store: &SliceStore, now: u64) -> usize {
    let due = candidates(store, now)
        .iter()
        .filter(|(thread, id)| settle(store, thread, id, now).is_some())
        .count();
    due + drop_orphans(store)
}

/// A draft the owner looks at (GET or HEAD) lives a day from then; written at most once an hour.
pub(crate) fn seen(store: &SliceStore, thread: &Thread, id: &str, now: u64) {
    let _one = RECORDS.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(Some(mut a)) = record(store, thread, id) else {
        return;
    };
    let last = a.created_at_ms.max(a.seen_at_ms.unwrap_or(0));
    if a.attached_to.is_none() && now.saturating_sub(last) >= SEEN_EVERY_MS {
        a.seen_at_ms = Some(now);
        let _ = store.write_json(&paths(thread, id).1, &a);
    }
}
