//! The machine's side of an order for a phone: the server (the order it took from phones) names a phone this machine reported and one act on it; this machine has
//! the phones slice of its own installation do it (`phone_act` of `shared/phones`, the operation that slice offers to this one) and answers `done` or
//! `refused` with a word. What the act is made of, and the phone itself, is that slice's: nothing here runs adb.
use super::{
    Result,
    client::{Client, taken},
    directory::Directory,
    fleet,
    protocol::PhoneReport,
    protocol::{Command, valid_id, valid_name},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::sync::Arc;

/// An order for a phone as this machine accepts it.
#[derive(Debug, Clone, PartialEq)]
pub struct Act {
    pub order: String,
    pub hardware_key: String,
    pub verb: &'static str,
    pub args: Value,
    pub limit_ms: u64,
}
/// Why a phone did not do an act: the words a machine may answer with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActError {
    NotConnected,
    Invalid,
    NotSupported,
    /// Nothing was sent to the phone.
    Timeout,
    /// It may have been done on the phone.
    TimeoutDelivered,
}
impl ActError {
    pub fn code(self) -> &'static str {
        match self {
            Self::NotConnected => "not_connected",
            Self::Invalid => "invalid",
            Self::NotSupported => "not_supported",
            Self::Timeout => "timeout",
            Self::TimeoutDelivered => "timeout_delivered",
        }
    }
}
/// What does an act on a phone of this installation: the fingerprint, the verb, its arguments and how long it may take (milliseconds). The
/// application asks the operation `phone_act` of `shared/phones`; the tests give their own. It is called on a thread that may wait.
pub(super) type Acts =
    Arc<dyn Fn(&str, &str, &Value, u64) -> std::result::Result<Done, ActError> + Send + Sync>;
/// What an act came to besides being done: a capture has the picture (a PNG, at most 8 MiB), a command what it printed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Done {
    pub frame: Option<Vec<u8>>,
    pub output: Option<String>,
}
/// The acts of the application. A phones slice that is not there, or does not offer the operation, is `not_supported`: nothing is made up.
pub(super) fn phones_acts() -> Acts {
    Arc::new(|hardware_key, verb, args, limit_ms| {
        let input =
            json!({"hardwareKey": hardware_key, "verb": verb, "args": args, "limitMs": limit_ms});
        let said = app_platform::operations::call(
            "shared/phones",
            &super::copies::service_account(),
            "phone_act",
            input,
            super::super::resources(),
        )
        .map_err(|_| ActError::NotSupported)?;
        done_of(&said)
    })
}
/// What the phones slice said of an act, as `phone_act` answers (the form of `finish_order`): `{"status":"done"}`, a command's with `"output"`, a capture's with `"frame": {"mime":
/// "image/png", "base64"}` of at most 8 MiB, or `{"status":{"refused":{"code"}}}`. A picture of another kind, one that is not base64 or is too big is
/// `invalid`. The act was asked for, so a word nobody knows, or an answer of a form nobody knows, is `timeout_delivered`: it may have been done.
pub(super) fn done_of(said: &Value) -> std::result::Result<Done, ActError> {
    if said["status"] == "done" {
        let frame = &said["frame"];
        if frame.is_null() {
            let output = said["output"].as_str().map(str::to_owned);
            return Ok(Done {
                output,
                ..Done::default()
            });
        }
        let text = frame["base64"].as_str().ok_or(ActError::Invalid)?;
        // Not decoded when it cannot be a picture of the most: base64 is 4 characters for 3 bytes.
        if frame["mime"] != "image/png" || text.len() > fleet::FRAME_MOST / 3 * 4 + 4 {
            return Err(ActError::Invalid);
        }
        let bytes = STANDARD.decode(text).map_err(|_| ActError::Invalid)?;
        if bytes.len() > fleet::FRAME_MOST {
            return Err(ActError::Invalid);
        }
        return Ok(Done {
            frame: Some(bytes),
            output: None,
        });
    }
    Err(match said["status"]["refused"]["code"].as_str() {
        Some("not_connected") => ActError::NotConnected,
        Some("invalid") => ActError::Invalid,
        Some("timeout") => ActError::Timeout,
        Some("not_supported") => ActError::NotSupported,
        _ => ActError::TimeoutDelivered,
    })
}
/// The order, when it is one for a phone of this machine and whole: the machine is this one, the fingerprint an id, the verb and its arguments of the
/// form the server lets through, the limit a whole number of 1 to 15000 milliseconds.
pub fn accepted(order: &Value, me: &str) -> Option<Act> {
    if order["op"] != "phone" || order["machineId"].as_str() != Some(me) {
        return None;
    }
    let id = order["order"]
        .as_str()
        .filter(|id| !id.is_empty() && id.len() <= 100)?;
    let hardware_key = order["hardwareKey"].as_str().filter(|key| valid_id(key))?;
    let verb = order["verb"].as_str()?;
    let (verb, args) = fleet::check_phone_order(&json!({ verb: order["args"] }))?;
    let limit_ms = order["limitMs"]
        .as_u64()
        .filter(|limit| (1..=fleet::PHONE_MOST_MS).contains(limit))?;
    Some(Act {
        order: id.to_owned(),
        hardware_key: hardware_key.to_owned(),
        verb,
        args,
        limit_ms,
    })
}
impl Directory {
    /// Does the act and answers the order, whatever went wrong in it: `done`, or `refused` with the word. An act that is not over in its limit is not
    /// answered (the server gives the order up at the same limit and says it is not known whether it was done); an act that panics is `timeout_delivered`.
    pub(super) async fn run_act(self: &Arc<Self>, client: &Client, act: Act) -> Result<()> {
        let acts = self.acts();
        let (key, verb, args, limit) = (
            act.hardware_key.clone(),
            act.verb,
            act.args.clone(),
            act.limit_ms,
        );
        let doing = tokio::task::spawn_blocking(move || acts(&key, verb, &args, limit));
        let Ok(finished) =
            tokio::time::timeout(std::time::Duration::from_millis(act.limit_ms), doing).await
        else {
            return Ok(());
        };
        let remote = client.server_remote();
        let (status, data) = match finished {
            Ok(Ok(done)) if act.verb == "capture" => {
                // A capture has its picture, of 1 byte to 8 MiB, which goes up in chunks in order before the reply that names it; what the server
                // refuses (the order is over) ends it: nothing more is sent, not even a reply.
                let Some(picture) = done
                    .frame
                    .filter(|picture| !picture.is_empty() && picture.len() <= fleet::FRAME_MOST)
                else {
                    return self
                        .answer_act(client, act.order, "refused", json!({"code": "invalid"}))
                        .await;
                };
                for (n, chunk) in picture.chunks(fleet::FRAME_CHUNK).enumerate() {
                    let sent = self
                        .exchange_waiting(
                            &client.server,
                            &remote,
                            || true,
                            || Command::Frame {
                                order: act.order.clone(),
                                offset: (n * fleet::FRAME_CHUNK) as u64,
                                data: STANDARD.encode(chunk),
                            },
                        )
                        .await?;
                    taken(sent.status)?;
                }
                (
                    "done",
                    json!({"frame": {"mime": "image/png", "size": picture.len()}}),
                )
            }
            Ok(Ok(Done {
                output: Some(output),
                ..
            })) => ("done", json!({ "output": output })),
            Ok(Ok(_)) => ("done", json!({})),
            Ok(Err(refusal)) => ("refused", json!({"code": refusal.code()})),
            // It fell over with the phone, maybe after the act had gone to it.
            Err(_) => (
                "refused",
                json!({"code": ActError::TimeoutDelivered.code()}),
            ),
        };
        self.answer_act(client, act.order, status, data).await
    }
    /// The Reply to an order for a phone.
    async fn answer_act(
        self: &Arc<Self>,
        client: &Client,
        order: String,
        status: &str,
        data: Value,
    ) -> Result<()> {
        let reply = self
            .exchange_waiting(
                &client.server,
                &client.server_remote(),
                || true,
                || Command::Reply {
                    order: order.clone(),
                    status: status.into(),
                    data: data.clone(),
                },
            )
            .await?;
        taken(reply.status)
    }
}

/// What the phones of this installation are, now, as the phones slice tells them (`local_phones`): fingerprints, names, transports, statuses. None
/// when there is nothing to ask (no phones slice, or it does not offer the operation); a list, maybe empty, when there is. Called on a thread that may wait.
pub(super) type Locals = Arc<dyn Fn() -> Option<Vec<PhoneReport>> + Send + Sync>;
pub(super) fn no_locals() -> Locals {
    Arc::new(|| None)
}
/// The phones of the application: `local_phones{}` of `shared/phones`, asked as this slice's service account. A slice that is not there, does not offer
/// the operation, or answers what is not a list of phones: none (the machine says nothing of phones; nothing is made up).
pub(super) fn phones_locals() -> Locals {
    Arc::new(|| {
        let said = app_platform::operations::call(
            "shared/phones",
            &super::copies::service_account(),
            "local_phones",
            json!({}),
            super::super::resources(),
        )
        .ok()?;
        locals_of(&said)
    })
}
/// The answer of `local_phones`: a list of `{hardwareKey, model, transport: "usb"|"wifi", status}` and nothing else in a phone. A list that is not that
/// (not an array, a phone of another form) is none.
pub(super) fn locals_of(said: &Value) -> Option<Vec<PhoneReport>> {
    // A phone of `PhoneReport` allows no field more and no field less, and a transport that is usb or wifi.
    serde_json::from_value(said.clone()).ok()
}
/// The most phones a machine tells of: the server takes no more.
const MOST_PHONES: usize = 32;
impl Directory {
    /// The phones of this computer as the server is told of them: those the phones slice tells of whose fingerprint is one (64 lower-case hex), whose name
    /// the server would take and whose status is one it knows (the server refuses a whole poll for one that is not); a phone seen twice once; no more than
    /// 32; in the order of the fingerprints. None when there is no source.
    pub(super) async fn phone_report(self: &Arc<Self>) -> Option<Vec<PhoneReport>> {
        let locals = self.locals();
        let here = tokio::task::spawn_blocking(move || locals()).await.ok()??;
        let mut reported: Vec<PhoneReport> = Vec::new();
        for phone in here {
            if !valid_id(&phone.hardware_key)
                || !valid_name(&phone.model)
                || !fleet::PHONE_STATUSES.contains(&phone.status.as_str())
            {
                continue;
            }
            if reported
                .iter()
                .all(|seen| seen.hardware_key != phone.hardware_key)
            {
                reported.push(phone);
            }
        }
        reported.sort_by(|a, b| a.hardware_key.cmp(&b.hardware_key));
        reported.truncate(MOST_PHONES);
        Some(reported)
    }
}
