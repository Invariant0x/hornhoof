//! Voice messages become text by themselves. One thread takes them in turn and has the platform hear each on this
//! machine; the words lie beside the bytes, so every record of the same bytes reads them. A recording that could not
//! be heard stays what it was.

use app_platform::storage::SliceStore;
use std::{
    io::Read,
    path::PathBuf,
    sync::{
        OnceLock,
        atomic::{AtomicUsize, Ordering},
        mpsc::{Sender, channel},
    },
    time::Duration,
};

/// The one model, fetched once when the first voice message comes and kept across updates.
const MODEL: &str = "ggml-small-q5_1.bin";
const URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small-q5_1.bin";
const SHA256: &str = "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb";

struct Voice {
    blob: String,
    /// The model was there when it came: letters wait for its words.
    held: bool,
}

/// Empty until the server starts it: nothing is heard elsewhere.
static QUEUE: OnceLock<Sender<Voice>> = OnceLock::new();
static QUEUED: AtomicUsize = AtomicUsize::new(0);
static HELD: AtomicUsize = AtomicUsize::new(0);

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
            QUEUED.fetch_sub(1, Ordering::SeqCst);
            if voice.held {
                HELD.fetch_sub(1, Ordering::SeqCst);
            }
        }
    });
}

/// A new recording lies at `blob`.
pub(super) fn hear(blob: &str) {
    let Some(queue) = QUEUE.get() else { return };
    let held = model().is_some();
    QUEUED.fetch_add(1, Ordering::SeqCst);
    if held {
        HELD.fetch_add(1, Ordering::SeqCst);
    }
    let blob = blob.to_owned();
    let _ = queue.send(Voice { blob, held });
}

/// Whether a letter with a voice message has something to wait for. A download of the model is no such thing.
pub(crate) fn holds() -> bool {
    HELD.load(Ordering::SeqCst) > 0
}

/// Whether words may still come.
pub(super) fn busy() -> bool {
    QUEUED.load(Ordering::SeqCst) > 0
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
