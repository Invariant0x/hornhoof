//! The words of a voice message: the core hears it, and they lie beside the recording, so it is heard once.
use app_platform::{aicore::Refused, operations::OperationError, storage::SliceStore};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::io::Read;

use super::media::{self, Thread};
use super::{Attachment, blob_of, store};

/// The largest recording that the core takes.
const MOST: u64 = 5 * 1024 * 1024;

/// One request to the core. Blocks.
pub(crate) type Core = dyn Fn(&str, Value) -> Result<Value, Refused> + Send + Sync;

/// `{text, hearing}` of a file: `hearing` where the core has no words yet and may have them later. Empty words: it
/// was heard and holds no speech that the core writes down. Blocks.
pub(crate) fn heard(store: &SliceStore, a: &Attachment, of: &Thread, core: &Core) -> Value {
    let said = |text: Option<&str>, hearing: bool| json!({ "text": text, "hearing": hearing });
    let Some(blob) = blob_of(a, of) else {
        return said(None, false);
    };
    if let Some(text) = store::words(store, &blob) {
        return said(Some(&text), false);
    }
    if !a.mime.starts_with("audio/") || a.size > MOST {
        return said(None, false);
    }
    let mut bytes = Vec::new();
    let file = store.open_blob(&blob).ok().flatten();
    if file.is_none_or(|(mut file, _)| file.read_to_end(&mut bytes).is_err()) {
        return said(None, false);
    }
    // The same bytes under other records are one recording.
    let id = a.source.as_ref().map_or(&a.id, |source| &source.id);
    let body = json!({ "agent_id": "ship", "letter_id": id, "audio_base64": STANDARD.encode(bytes) });
    match core("speech.transcribe", body) {
        Ok(answer) => {
            let text = answer["text"].as_str();
            // Where they are not written down, the core tells the same again.
            if let Some(text) = text
                && store.write_blob(&store::beside(&blob), text.as_bytes()).is_err()
            {
                eprintln!("[message-media] the words of a recording were not written down");
            }
            said(text, false)
        }
        Err(refused) => said(None, refused.retryable),
    }
}

/// `{thread, id}`: [`heard`] of a sent file of a conversation.
pub(crate) fn words_of(store: &SliceStore, input: &Value, core: &Core) -> Result<Value, OperationError> {
    let thread = input["thread"].as_str().and_then(Thread::parse);
    let thread = thread.ok_or(OperationError::Invalid("thread"))?;
    let id = input["id"].as_str().filter(|id| media::valid_id(id));
    let id = id.ok_or(OperationError::Invalid("id"))?;
    let found = store::record(store, &thread, id).map_err(|_| OperationError::Internal)?;
    Ok(match found {
        Some(a) => heard(store, &a, &thread, core),
        None => json!({ "text": null, "hearing": false }),
    })
}
