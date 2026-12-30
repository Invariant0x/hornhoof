use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{io::Read, time::Duration};
use tokio::io::{AsyncRead, AsyncReadExt};

pub const WORKER_ARG: &str = "--module-runner-worker";

pub(crate) const MAX_SOURCE_BYTES: usize = 64 * 1024;
pub(crate) const MAX_INPUT_BYTES: usize = 512 * 1024;
pub(crate) const MAX_OUTPUT_BYTES: usize = 128 * 1024;
pub(crate) const JS_MEMORY_LIMIT_BYTES: usize = 16 * 1024 * 1024;
pub(crate) const JS_MAX_STACK_BYTES: usize = 512 * 1024;
pub(crate) const JS_GC_THRESHOLD_BYTES: usize = 4 * 1024 * 1024;
pub(crate) const EXECUTION_TIMEOUT: Duration = Duration::from_secs(15);
pub(crate) const WORKER_EXIT_GRACE: Duration = Duration::from_millis(500);
pub(crate) const SLOT_WAIT_TIMEOUT: Duration = Duration::from_secs(5);
pub(crate) const MAX_CONCURRENT_RUNS: usize = 4;
pub(crate) const MAX_ERROR_CHARS: usize = 1_024;

pub(crate) const MAX_WEB_REQUESTS: usize = 8;
pub(crate) const MAX_WEB_REDIRECTS: usize = 5;
pub(crate) const MAX_WEB_URL_BYTES: usize = 2_048;
pub(crate) const MAX_WEB_RESPONSE_BYTES: usize = 256 * 1024;
pub(crate) const MAX_WEB_TOTAL_BYTES: usize = 1024 * 1024;
pub(crate) const WEB_REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

// JSON escaping may expand a 64 KiB source or 512 KiB input; keep a firm ceiling above valid envelopes.
pub(crate) const MAX_WORKER_STDIN_BYTES: usize = 1024 * 1024;
pub(crate) const MAX_WORKER_STDOUT_BYTES: usize = 192 * 1024;
pub(crate) const MAX_WORKER_STDERR_BYTES: usize = 8 * 1024;

pub(crate) const TIMEOUT_MESSAGE: &str = "The script ran out of time";
pub(crate) const WEB_TIMEOUT_MESSAGE: &str = "The network request timed out";
pub(crate) const PAUSED_MESSAGE: &str = "Run cancelled: work is paused";

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WorkerRequest {
    pub source: String,
    pub input: Value,
    pub timeout_ms: u64,
}

#[derive(Debug, Serialize)]
pub(crate) struct WorkerOk<'a> {
    pub ok: bool,
    pub value: &'a Value,
}

#[derive(Debug, Serialize)]
pub(crate) struct WorkerErr<'a> {
    pub ok: bool,
    pub error: &'a str,
}

#[derive(Debug, Deserialize)]
pub(crate) struct WorkerResponse {
    pub ok: bool,
    #[serde(default)]
    pub value: Value,
    #[serde(default)]
    pub error: Option<String>,
}

pub(crate) fn validate_source(source: &str) -> Result<(), String> {
    if source.trim().is_empty() {
        return Err("The script source is empty".into());
    }
    if source.len() > MAX_SOURCE_BYTES {
        return Err("The script source is larger than allowed (64 KiB)".into());
    }
    Ok(())
}

pub(crate) fn serialize_and_validate_input(input: &Value) -> Result<String, String> {
    let encoded =
        serde_json::to_string(input).map_err(|_| "Could not serialize the input".to_owned())?;
    if encoded.len() > MAX_INPUT_BYTES {
        return Err("The input is larger than allowed (512 KiB)".into());
    }
    Ok(encoded)
}

pub(crate) fn validate_output_value(value: &Value) -> Result<(), String> {
    let encoded = serde_json::to_string(value)
        .map_err(|_| "Could not serialize the script result".to_owned())?;
    if encoded.len() > MAX_OUTPUT_BYTES {
        return Err("The script result is larger than allowed (128 KiB)".into());
    }
    Ok(())
}

pub(crate) fn clamp_timeout(timeout: Duration) -> Duration {
    let min = Duration::from_millis(1);
    if timeout < min {
        min
    } else if timeout > EXECUTION_TIMEOUT {
        EXECUTION_TIMEOUT
    } else {
        timeout
    }
}

pub(crate) fn sanitize_error(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if out.chars().count() >= MAX_ERROR_CHARS {
            out.push('…');
            break;
        }
        if ch == '\n' || ch == '\t' || !ch.is_control() {
            out.push(ch);
        }
    }
    let trimmed = out.trim();
    if trimmed.is_empty() {
        "The script failed".into()
    } else {
        trimmed.to_owned()
    }
}

pub(crate) fn read_bounded_sync<R: Read>(reader: R, max_bytes: usize) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    reader
        .take((max_bytes as u64).saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|_| "Could not read the data stream".to_owned())?;
    if buf.len() > max_bytes {
        return Err("The data stream is larger than allowed".into());
    }
    Ok(buf)
}

pub(crate) async fn read_bounded_async<R: AsyncRead + Unpin>(
    reader: R,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    reader
        .take((max_bytes as u64).saturating_add(1))
        .read_to_end(&mut buf)
        .await
        .map_err(|_| "Could not read the worker output".to_owned())?;
    if buf.len() > max_bytes {
        return Err("The worker output is larger than allowed".into());
    }
    Ok(buf)
}
