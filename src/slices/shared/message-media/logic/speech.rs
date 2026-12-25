//! Voice messages become text by themselves. One thread takes them in turn and has the platform hear each on this
//! machine; the words lie beside the bytes, so every record of the same bytes reads them. A recording that could not
//! be heard stays what it was. Those still waiting are named in one record of the slice, so that a server that
//! started again hears them too; one the model did not come for stays there for that, or for the model to come.

use app_platform::storage::SliceStore;
use std::{
    collections::BTreeMap,
    io::Read,
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    sync::{
        Mutex, MutexGuard, OnceLock,
        mpsc::{Sender, channel},
    },
    time::Duration,
};

/// The one model, fetched once when the first voice message comes and kept across updates.
const MODEL: &str = "ggml-small-q5_1.bin";
const URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small-q5_1.bin";
const SHA256: &str = "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb";

/// The recordings waiting, each with how often a server began to hear it.
const WAITING: &str = "message-media/voices.json";
/// A recording the server stopped on this many times is not heard again.
const TRIES: u32 = 2;

/// A recording in the queue: it stands in [`QUEUED`] as long as this lives, so one the thread never finished
/// leaves it too.
pub(crate) struct Voice {
    blob: String,
}

impl Drop for Voice {
    fn drop(&mut self) {
        queued().remove(&self.blob);
    }
}

/// Empty until the server starts it: nothing is heard elsewhere.
static QUEUE: OnceLock<Sender<Voice>> = OnceLock::new();
/// The recordings not heard yet, by the path of their bytes: true where the model was there when it came, so that
/// a letter waits for its words.
static QUEUED: Mutex<BTreeMap<String, bool>> = Mutex::new(BTreeMap::new());

fn queued() -> MutexGuard<'static, BTreeMap<String, bool>> {
    QUEUED.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn start(store: SliceStore) {
    let (queue, voices) = channel::<Voice>();
    let mut left = recall(&store).lock().unwrap_or_else(|e| e.into_inner());
    for voice in left.drain(..) {
        let _ = queue.send(voice);
    }
    drop(left);
    if QUEUE.set(queue).is_err() {
        return;
    }
    std::thread::spawn(move || serve(&store, voices, ready, |blob| work(&store, blob)));
}

/// The recordings that waited when the server stopped are in the queue again, once, for [`start`] to take. A
/// letter asks too: the mailbox starts before this slice does.
pub(crate) fn recall(store: &SliceStore) -> &'static Mutex<Vec<Voice>> {
    static RECALLED: OnceLock<Mutex<Vec<Voice>>> = OnceLock::new();
    RECALLED.get_or_init(|| Mutex::new(restore(store, || model().is_some())))
}

/// Lines up what the record names; a recording that is gone, or that the server stopped on too often, leaves it.
pub(super) fn restore(store: &SliceStore, held: impl Fn() -> bool) -> Vec<Voice> {
    let mut voices = Vec::new();
    note(store, |waiting| {
        waiting
            .retain(|blob, begun| *begun < TRIES && matches!(store.open_blob(blob), Ok(Some(_))));
        voices.extend(waiting.keys().map(|blob| line_up(blob, held())));
    });
    voices
}

/// Changes the record of the recordings waiting.
fn note(store: &SliceStore, change: impl FnOnce(&mut BTreeMap<String, u32>)) {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let was: BTreeMap<String, u32> = store.read_json(WAITING).ok().flatten().unwrap_or_default();
    let mut waiting = was.clone();
    change(&mut waiting);
    if waiting != was && store.write_json(WAITING, &waiting).is_err() {
        eprintln!("[message-media] the waiting voice messages were not written down");
    }
}

/// A new recording lies at `blob`.
pub(super) fn hear(store: &SliceStore, blob: &str) {
    let Some(queue) = QUEUE.get() else { return };
    let _ = queue.send(enter(store, blob, model().is_some()));
}

/// Into the queue and into its record.
pub(super) fn enter(store: &SliceStore, blob: &str, held: bool) -> Voice {
    note(store, |waiting| {
        waiting.insert(blob.to_owned(), 0);
    });
    line_up(blob, held)
}

/// The queue's turns. A recording is tried only once the model is `ready`: without it the recording only leaves
/// the queue. When it is, those left behind earlier are heard too.
pub(super) fn serve(
    store: &SliceStore,
    voices: impl IntoIterator<Item = Voice>,
    ready: impl Fn() -> Result<(), String>,
    heard: impl Fn(&str) -> Result<(), String>,
) {
    let mut left = Vec::new();
    for voice in voices {
        let came = catch_unwind(AssertUnwindSafe(&ready));
        if let Err(why) = came.unwrap_or_else(|_| Err("its download broke".into())) {
            eprintln!("[message-media] a voice message waits for the model: {why}");
            left.push(voice.blob.clone());
            continue;
        }
        take(store, voice, &heard);
        for blob in left.drain(..) {
            take(store, line_up(&blob, true), &heard);
        }
    }
}

/// One recording's recognition. However it ends, the recording leaves the queue and the thread goes on.
pub(super) fn take(
    store: &SliceStore,
    voice: Voice,
    heard: impl FnOnce(&str) -> Result<(), String>,
) {
    note(store, |waiting| {
        if let Some(begun) = waiting.get_mut(&voice.blob) {
            *begun += 1;
        }
    });
    match catch_unwind(AssertUnwindSafe(|| heard(&voice.blob))) {
        Ok(Ok(())) => {}
        Ok(Err(why)) => eprintln!("[message-media] a voice message was not recognized: {why}"),
        Err(_) => eprintln!("[message-media] the recognition of a voice message broke"),
    }
    note(store, |waiting| {
        waiting.remove(&voice.blob);
    });
}

pub(super) fn line_up(blob: &str, held: bool) -> Voice {
    queued().insert(blob.to_owned(), held);
    Voice {
        blob: blob.to_owned(),
    }
}

/// Whether a letter with the recording at `blob` has something to wait for. A download of the model is no such thing.
pub(crate) fn holds(blob: &str) -> bool {
    queued().get(blob) == Some(&true)
}

/// Whether the words of the recording at `blob` may still come.
pub(super) fn busy(blob: &str) -> bool {
    queued().contains_key(blob)
}

/// The words of the recording at `blob`, once it was heard.
pub(crate) fn words(store: &SliceStore, blob: &str) -> Option<String> {
    let (mut file, _) = store.open_blob(&beside(blob)).ok()??;
    let mut text = String::new();
    file.read_to_string(&mut text).ok()?;
    Some(text)
}

pub(super) fn beside(blob: &str) -> String {
    format!("{}-text.bin", blob.trim_end_matches(".bin"))
}

fn model() -> Option<PathBuf> {
    let dir = super::super::resources().dir("speech").ok()?;
    dir.exists(MODEL).then(|| dir.join(MODEL).ok()).flatten()
}

/// Fetches the model unless it is there.
fn ready() -> Result<(), String> {
    match model() {
        Some(_) => Ok(()),
        None => fetch(),
    }
}

fn work(store: &SliceStore, blob: &str) -> Result<(), String> {
    let model = model().ok_or("the model is not there")?;
    let (audio, _) = store
        .open_blob(blob)
        .map_err(|e| e.to_string())?
        .ok_or("the recording is gone")?;
    let text = app_platform::speech::recognize(&model, audio).map_err(|e| e.to_string())?;
    if text.is_empty() {
        return Ok(());
    }
    store
        .write_blob(&beside(blob), text.as_bytes())
        .map_err(|e| e.to_string())
}

fn fetch() -> Result<(), String> {
    let dir = super::super::resources()
        .dir("speech")
        .map_err(|e| e.to_string())?;
    let sum = (0..SHA256.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&SHA256[i..i + 2], 16))
        .collect::<Result<Vec<u8>, _>>()
        .map_err(|e| e.to_string())?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    // A download that stops giving must not hold the one thread of the queue for good.
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(30))
        .read_timeout(Duration::from_secs(120))
        .build()
        .map_err(|e| e.to_string())?;
    runtime
        .block_on(app_platform::download::download(
            &client,
            URL,
            sum,
            dir,
            PathBuf::from(MODEL),
        ))
        .map_err(|e| format!("the model did not come: {e:?}"))
}
