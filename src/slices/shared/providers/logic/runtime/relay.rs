//! F69: one model request of a fleet machine's line, sent to the sealed point of the agent's profile on this server
//! and answered whole. The lane's gateway (gateway.rs) does the same for OpenCode on this server and streams; a
//! fleet machine's relay takes a request and gives back one answer, so the request is cut the same way (one JSON
//! object within BODY, no second `model`, the model the sealed one) and the answer is read whole within BODY. The
//! key is the point's and stays here: it is in the upstream request, and scrubbed from what is given back.
use super::{
    endpoint::{Endpoint, bounded_fields, completion_path, headers},
    filters::{BODY, Redactor},
    gateway::{REJECTED, Upstream, sanitize_content_type},
};
use serde_json::Value;

/// What the point answered, whole.
pub(in super::super) struct Relayed {
    pub(in super::super) status: u16,
    pub(in super::super) content_type: String,
    pub(in super::super) body: String,
}

/// Why nothing was relayed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in super::super) enum Refused {
    /// The request is no single JSON object within the bounds, or names the model twice.
    Invalid,
    /// The request or the answer is more than BODY.
    TooLarge,
    /// The point could not be reached, or did not answer.
    Unavailable,
    /// The profile's limit is reached: nothing is sent.
    Limit,
}

impl Refused {
    pub(in super::super) fn code(self) -> &'static str {
        match self {
            Self::Invalid => "invalid",
            Self::TooLarge => "too-large",
            Self::Unavailable => "unavailable",
            Self::Limit => "limit",
        }
    }
}

/// The request as the point gets it: one object, within BODY, with the sealed model whatever the caller put.
fn body_of(endpoint: &Endpoint, request: &Value) -> Result<Vec<u8>, Refused> {
    let raw = serde_json::to_vec(request).map_err(|_| Refused::Invalid)?;
    if raw.len() > BODY {
        return Err(Refused::TooLarge);
    }
    let mut fields = bounded_fields(&raw).ok_or(Refused::Invalid)?;
    // A second `model` under another spelling could be the one the point reads.
    if fields
        .keys()
        .any(|k| k != "model" && k.eq_ignore_ascii_case("model"))
    {
        return Err(Refused::Invalid);
    }
    fields.insert("model".into(), Value::String(endpoint.called().to_owned()));
    let out = serde_json::to_vec(&Value::Object(fields)).map_err(|_| Refused::Invalid)?;
    if out.len() > BODY {
        return Err(Refused::TooLarge);
    }
    Ok(out)
}

/// What the provider's refusal is given as: never its own words, which may echo the key or the input.
fn rejected() -> Relayed {
    Relayed {
        status: 400,
        content_type: "application/json".into(),
        body: REJECTED.into(),
    }
}

fn whole(endpoint: &Endpoint, status: u16, content_type: &str, bytes: &[u8]) -> Relayed {
    let text = String::from_utf8_lossy(bytes);
    Relayed {
        status,
        content_type: sanitize_content_type(Some(content_type)).to_owned(),
        body: Redactor::new(&[endpoint.key.as_str()]).scrub(&text),
    }
}

/// Sends `request` to the sealed point `endpoint` through `upstream` and reads the answer whole. `charge` is
/// asked once, for a request that passed and is about to be sent.
pub(super) async fn send(
    upstream: &Upstream,
    endpoint: &Endpoint,
    request: &Value,
    charge: impl FnOnce() -> bool,
) -> Result<Relayed, Refused> {
    let body = body_of(endpoint, request)?;
    if !charge() {
        return Err(Refused::Limit);
    }
    let url = format!(
        "{}/{}",
        endpoint.base_url,
        completion_path(endpoint.protocol)
    );
    match upstream {
        Upstream::Http(client) => {
            let mut up = headers(endpoint, client.post(url).body(body))
                .send()
                .await
                .map_err(|_| Refused::Unavailable)?;
            if !up.status().is_success() {
                return Ok(rejected());
            }
            let status = up.status().as_u16();
            let content_type = up
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            let mut all = Vec::new();
            while let Some(chunk) = up.chunk().await.map_err(|_| Refused::Unavailable)? {
                all.extend_from_slice(&chunk);
                if all.len() > BODY {
                    return Err(Refused::TooLarge);
                }
            }
            Ok(whole(
                endpoint,
                status,
                content_type.as_deref().unwrap_or_default(),
                &all,
            ))
        }
        #[cfg(test)]
        Upstream::Mock(handler) => {
            let auth_header = super::gateway::mock_auth(endpoint);
            let answered = handler(super::gateway::MockReq {
                url,
                auth_header,
                body,
            })
            .await;
            let Some(up) = answered.filter(|x| (200..300).contains(&x.status)) else {
                return Ok(rejected());
            };
            let all: Vec<u8> = up.chunks.concat();
            if all.len() > BODY {
                return Err(Refused::TooLarge);
            }
            Ok(whole(endpoint, up.status, &up.content_type, &all))
        }
    }
}
