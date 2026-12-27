//! The Telegram Bot API behind one trait. The live client talks HTTPS to api.telegram.org; tests use a stand-in.
//! The token never leaves this file: every error is cut of it before anyone sees it (E3).

use app_platform::ports::incoming;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{future::Future, pin::Pin, sync::Arc, time::Duration};

pub(crate) type Reply<'a> = Pin<Box<dyn Future<Output = Result<Value, BotError>> + Send + 'a>>;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BotError {
    /// Telegram's error code, or `None` when Telegram did not answer.
    pub code: Option<u16>,
    pub description: String,
    pub retry_after: Option<u64>,
    /// The connection was never made: Telegram cannot have the request.
    pub unsent: bool,
}

impl BotError {
    pub fn unreachable() -> Self {
        Self {
            code: None,
            description: "unreachable".into(),
            retry_after: None,
            unsent: false,
        }
    }

    /// The chat blocked the bot or Telegram does not know it: nothing more goes there.
    pub fn chat_gone(&self) -> bool {
        self.code == Some(403)
            || (self.code == Some(400)
                && self.description.to_lowercase().contains("chat not found"))
    }

    /// The bot itself is refused (token revoked or replaced): nothing should be closed for it (K11).
    pub fn bot_refused(&self) -> bool {
        matches!(self.code, Some(401 | 404))
    }

    /// A refusal that the same request will always get. Only 429, 5xx, no answer and a refused bot are worth
    /// waiting for.
    pub fn permanent(&self) -> bool {
        matches!(self.code, Some(c) if (400..500).contains(&c) && !matches!(c, 401 | 404 | 429))
    }

    pub fn topic_gone(&self) -> bool {
        self.code == Some(400) && self.description.to_lowercase().contains("thread not found")
    }
}

pub(crate) type Bytes<'a> = Pin<Box<dyn Future<Output = Result<Vec<u8>, BotError>> + Send + 'a>>;

/// How long one file may take to come.
const DOWNLOAD: Duration = Duration::from_secs(120);

pub(crate) trait BotApi: Send + Sync {
    /// One call of the Bot API: `method` with JSON `params`, the `result` on success.
    fn call<'a>(&'a self, method: &'static str, params: Value) -> Reply<'a>;
    /// `method` with the file `name` as its `field`, beside `params`.
    fn upload<'a>(
        &'a self,
        method: &'static str,
        field: &'static str,
        params: Value,
        name: &'a str,
        bytes: &'a [u8],
    ) -> Reply<'a>;
    /// The file `getFile` named by `file_path`.
    fn download<'a>(&'a self, path: &'a str) -> Bytes<'a>;
}

pub(crate) type Bots = Arc<dyn Fn(&str) -> Arc<dyn BotApi> + Send + Sync>;

/// The one address of the live Bot API. Fixed: no setting or variable changes it.
const API: &str = "https://api.telegram.org";

/// The live client for one token.
pub(crate) struct Live {
    client: reqwest::Client,
    base: String,
    token: String,
}

/// The client every live call uses: a 40 s limit, no redirects, and no proxy. A proxy from the environment
/// (`HTTPS_PROXY`, `NO_PROXY`) would be reading it past resources.json; if one is ever needed, the host grants the
/// variable by name.
fn client() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(40))
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
}

/// A bot whose client could not be built: every call is "no answer", and nothing is sent.
struct Unreachable;

impl BotApi for Unreachable {
    fn call<'a>(&'a self, _method: &'static str, _params: Value) -> Reply<'a> {
        Box::pin(async { Err(BotError::unreachable()) })
    }

    fn upload<'a>(
        &'a self,
        _method: &'static str,
        _field: &'static str,
        _params: Value,
        _name: &'a str,
        _bytes: &'a [u8],
    ) -> Reply<'a> {
        Box::pin(async { Err(BotError::unreachable()) })
    }

    fn download<'a>(&'a self, _path: &'a str) -> Bytes<'a> {
        Box::pin(async { Err(BotError::unreachable()) })
    }
}

fn bots(base: String, client: reqwest::Client) -> Bots {
    Arc::new(move |token: &str| {
        Arc::new(Live {
            client: client.clone(),
            base: base.clone(),
            token: token.to_owned(),
        }) as Arc<dyn BotApi>
    })
}

/// The client of the working bot, `None` when it cannot be built.
pub(crate) fn live_client() -> Option<reqwest::Client> {
    client().build().ok()
}

pub(crate) fn live() -> Bots {
    match live_client() {
        Some(client) => bots(API.to_owned(), client),
        // Not `Client::default()`: that one would take the proxy from the environment again.
        None => Arc::new(|_: &str| Arc::new(Unreachable) as Arc<dyn BotApi>),
    }
}

/// The same client against a fake Bot API on this machine (tests only).
#[cfg(test)]
pub(crate) fn live_at(base: &str) -> Bots {
    bots(base.to_owned(), client().build().unwrap())
}

/// Cuts the token out of any text, whole or as the `bot<id>:<secret>` part of a Bot API address.
pub(crate) fn redact(text: &str, token: &str) -> String {
    let text = if token.is_empty() {
        text.to_owned()
    } else {
        text.replace(token, "[token]")
    };
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(at) = rest.find("/bot") {
        out.push_str(&rest[..at + 4]);
        rest = &rest[at + 4..];
        let end = rest
            .find(|c: char| c == '/' || c == '"' || c.is_whitespace())
            .unwrap_or(rest.len());
        if rest[..end].contains(':') {
            out.push_str("[token]");
            rest = &rest[end..];
        }
    }
    out.push_str(rest);
    out
}

#[derive(Deserialize)]
struct Envelope {
    ok: bool,
    #[serde(default)]
    result: Value,
    #[serde(default)]
    error_code: Option<u16>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    parameters: Option<Value>,
}

/// A `multipart/form-data` body: each of `params` as a field, then the file.
fn form(boundary: &str, params: &Value, field: &str, name: &str, bytes: &[u8]) -> Vec<u8> {
    let mut body = Vec::new();
    for (key, value) in params.as_object().into_iter().flatten() {
        let value = value
            .as_str()
            .map_or_else(|| value.to_string(), str::to_owned);
        let part = format!(
            "--{boundary}\r\ncontent-disposition: form-data; name=\"{key}\"\r\n\r\n{value}\r\n"
        );
        body.extend(part.into_bytes());
    }
    let name = name.replace(['"', '\r', '\n'], "_");
    let head = format!(
        "--{boundary}\r\ncontent-disposition: form-data; name=\"{field}\"; filename=\"{name}\"\r\n\r\n"
    );
    body.extend(head.into_bytes());
    body.extend_from_slice(bytes);
    body.extend(format!("\r\n--{boundary}--\r\n").into_bytes());
    body
}

impl Live {
    async fn answer(&self, request: reqwest::RequestBuilder) -> Result<Value, BotError> {
        let fail = |e| self.failed(e);
        let response = request.send().await.map_err(fail)?;
        let envelope: Envelope = response.json().await.map_err(fail)?;
        if envelope.ok {
            return Ok(envelope.result);
        }
        Err(BotError {
            unsent: false,
            code: envelope.error_code,
            description: redact(&envelope.description.unwrap_or_default(), &self.token),
            retry_after: envelope.parameters.and_then(|p| p["retry_after"].as_u64()),
        })
    }

    /// A transport error, its text cut of the token (the address holds it).
    fn failed(&self, e: reqwest::Error) -> BotError {
        BotError {
            unsent: e.is_connect(),
            code: None,
            description: redact(&e.to_string(), &self.token),
            retry_after: None,
        }
    }
}

/// A file the Bot API itself does not give, as a permanent refusal.
fn refused(code: u16, description: &str) -> BotError {
    BotError {
        unsent: false,
        code: Some(code),
        description: description.to_owned(),
        retry_after: None,
    }
}

impl BotApi for Live {
    fn call<'a>(&'a self, method: &'static str, params: Value) -> Reply<'a> {
        Box::pin(async move {
            let url = format!("{}/bot{}/{method}", self.base, self.token);
            self.answer(self.client.post(url).json(&params)).await
        })
    }

    fn upload<'a>(
        &'a self,
        method: &'static str,
        field: &'static str,
        params: Value,
        name: &'a str,
        bytes: &'a [u8],
    ) -> Reply<'a> {
        Box::pin(async move {
            let url = format!("{}/bot{}/{method}", self.base, self.token);
            // A file cannot hold its own hash: the boundary never stands inside it.
            let boundary = format!("hh-{:x}", Sha256::digest(bytes));
            let request = self
                .client
                .post(url)
                .timeout(DOWNLOAD)
                .header(
                    "content-type",
                    format!("multipart/form-data; boundary={boundary}"),
                )
                .body(form(&boundary, &params, field, name, bytes));
            self.answer(request).await
        })
    }

    fn download<'a>(&'a self, path: &'a str) -> Bytes<'a> {
        Box::pin(async move {
            let url = format!("{}/file/bot{}/{path}", self.base, self.token);
            let fail = |e| self.failed(e);
            let request = self.client.get(url).timeout(DOWNLOAD);
            let response = request.send().await.map_err(fail)?;
            let status = response.status();
            if !status.is_success() {
                return Err(refused(status.as_u16(), "Telegram did not give the file"));
            }
            incoming::body(response, fail, |why| refused(413, why)).await
        })
    }
}

/// A token as @BotFather gives it: the bot's number, a colon and its secret part.
pub(crate) fn token_shape(token: &str) -> bool {
    let Some((id, secret)) = token.split_once(':') else {
        return false;
    };
    (1..=20).contains(&id.len())
        && id.bytes().all(|b| b.is_ascii_digit())
        && (20..=200).contains(&secret.len())
        && secret
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub(crate) fn updates_params(offset: i64, timeout: u64) -> Value {
    json!({
        "offset": offset,
        "timeout": timeout,
        "allowed_updates": ["message", "message_reaction", "my_chat_member", "callback_query"],
    })
}
