//! The Slack Web API behind one trait. The live client talks HTTPS to slack.com; tests use a stand-in.
//! The token never leaves this file: every error is cut of it before anyone sees it.

use serde::Deserialize;
use serde_json::Value;
use std::{future::Future, pin::Pin, sync::Arc, time::Duration};

pub(crate) type Reply<'a> = Pin<Box<dyn Future<Output = Result<Value, WebError>> + Send + 'a>>;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WebError {
    /// Slack's `error` string (`invalid_auth`, `channel_not_found`, ...), `http_<status>` for a bare HTTP
    /// failure, or `None` when Slack did not answer at all.
    pub error: Option<String>,
    /// Seconds Slack asked to wait (`Retry-After` of a 429).
    pub retry_after: Option<u64>,
}

impl WebError {
    pub fn unreachable() -> Self {
        Self {
            error: None,
            retry_after: None,
        }
    }

    fn is(&self, names: &[&str]) -> bool {
        self.error.as_deref().is_some_and(|e| names.contains(&e))
    }

    /// The app itself is refused: the token was revoked, replaced or never valid. Nothing is closed for it.
    pub fn app_refused(&self) -> bool {
        self.is(&[
            "invalid_auth",
            "not_authed",
            "token_revoked",
            "account_inactive",
            "token_expired",
        ])
    }

    pub fn rate_limited(&self) -> bool {
        self.retry_after.is_some() || self.is(&["ratelimited", "rate_limited"])
    }

    /// The channel is gone or the bot may not post there any more: nothing more goes there.
    pub fn channel_gone(&self) -> bool {
        self.is(&[
            "channel_not_found",
            "is_archived",
            "not_in_channel",
            "user_not_found",
            "cannot_dm_bot",
        ])
    }

    /// A refusal the same request will always get. Rate limits, a missing answer, a 5xx and a refused app
    /// are worth waiting for.
    pub fn permanent(&self) -> bool {
        match self.error.as_deref() {
            None => false,
            Some(e) if e.starts_with("http_5") => false,
            Some(_) => {
                !self.app_refused()
                    && !self.rate_limited()
                    && !self.is(&["service_unavailable", "internal_error", "fatal_error"])
            }
        }
    }
}

/// One call of the Web API: `method` with JSON `params`; the body of a successful answer on success.
pub(crate) trait WebApi: Send + Sync {
    fn call<'a>(&'a self, method: &'static str, params: Value) -> Reply<'a>;
}

pub(crate) type Clients = Arc<dyn Fn(&str) -> Arc<dyn WebApi> + Send + Sync>;

const BASE: &str = "https://slack.com/api";

/// Methods that change something in Slack: sent as JSON. Everything else is a read with query parameters.
const WRITES: &[&str] = &[
    "chat.postMessage",
    "conversations.open",
    "conversations.kick",
    "conversations.create",
    "conversations.invite",
];

pub(crate) struct Live {
    client: reqwest::Client,
    token: String,
    base: String,
}

pub(crate) fn live() -> Clients {
    Arc::new(|token: &str| -> Arc<dyn WebApi> { Arc::new(Live::new(token, BASE)) })
}

impl Live {
    pub(super) fn new(token: &str, base: &str) -> Self {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            // The token goes straight to Slack, never through a proxy of the system.
            .no_proxy()
            .build()
            .unwrap_or_default();
        Self {
            client,
            token: token.to_owned(),
            base: base.trim_end_matches('/').to_owned(),
        }
    }
}

/// Cuts the token out of any text, whole or as anything shaped like a Slack token (`xox?-...`).
pub(crate) fn redact(text: &str, token: &str) -> String {
    let text = if token.is_empty() {
        text.to_owned()
    } else {
        text.replace(token, "[token]")
    };
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(at) = rest.find("xox") {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let end = tail
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .unwrap_or(tail.len());
        if tail.as_bytes().get(4) == Some(&b'-') && end > 5 {
            out.push_str("[token]");
        } else {
            out.push_str(&tail[..end.max(3)]);
        }
        rest = &tail[end.max(3)..];
    }
    out.push_str(rest);
    out
}

#[derive(Deserialize)]
struct Envelope {
    ok: bool,
    #[serde(default)]
    error: Option<String>,
}

impl WebApi for Live {
    fn call<'a>(&'a self, method: &'static str, params: Value) -> Reply<'a> {
        Box::pin(async move {
            let url = format!("{}/{method}", self.base);
            let request = if WRITES.contains(&method) {
                self.client.post(url).json(&params)
            } else {
                let pairs: Vec<(String, String)> = params
                    .as_object()
                    .into_iter()
                    .flatten()
                    .map(|(k, v)| {
                        (
                            k.clone(),
                            v.as_str().map_or_else(|| v.to_string(), str::to_owned),
                        )
                    })
                    .collect();
                self.client.get(url).query(&pairs)
            };
            let fail = |_: reqwest::Error| WebError::unreachable();
            let response = request
                .bearer_auth(&self.token)
                .send()
                .await
                .map_err(fail)?;
            let status = response.status();
            let retry_after = response
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.trim().parse::<u64>().ok());
            if status.as_u16() == 429 {
                return Err(WebError {
                    error: Some("ratelimited".into()),
                    retry_after: Some(retry_after.unwrap_or(30)),
                });
            }
            if !status.is_success() {
                return Err(WebError {
                    error: Some(format!("http_{}", status.as_u16())),
                    retry_after,
                });
            }
            let body: Value = response.json().await.map_err(fail)?;
            let envelope: Envelope =
                serde_json::from_value(body.clone()).map_err(|_| WebError::unreachable())?;
            if envelope.ok {
                return Ok(body);
            }
            Err(WebError {
                error: Some(redact(&envelope.error.unwrap_or_default(), &self.token)),
                retry_after,
            })
        })
    }
}

/// A bot token as Slack gives it: `xoxb-`, then digits and letters joined by dashes.
pub(crate) fn token_shape(token: &str) -> bool {
    token.strip_prefix("xoxb-").is_some_and(|rest| {
        (15..=200).contains(&rest.len())
            && rest.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}
