//! Voice messages become text by themselves. One thread takes them in turn and has the platform hear each on this
//! machine; the words lie beside the bytes, so every record of the same bytes reads them. A recording that could not
//! be heard stays what it was.

use app_platform::storage::SliceStore;
use std::{
    collections::BTreeMap,
    io::Read,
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

/// A recording in the queue: it stands in [`QUEUED`] as long as this lives, so one the thread never finished
/// leaves it too.
pub(super) struct Voice {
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
    if QUEUE.set(queue).is_err() {
        return;
    }
    std::thread::spawn(move || {
        for voice in voices {
            if let Err(why) = work(&store, &voice.blob) {
                eprintln!("[message-media] a voice message was not recognized: {why}");
            }
        }
    });
}

/// A new recording lies at `blob`.
pub(super) fn hear(blob: &str) {
    let Some(queue) = QUEUE.get() else { return };
    let _ = queue.send(line_up(blob, model().is_some()));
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

fn work(store: &SliceStore, blob: &str) -> Result<(), String> {
    let model = match model() {
        Some(model) => model,
        None => {
            fetch()?;
            model().ok_or("the model is not there")?
        }
    };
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
