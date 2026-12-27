//! Sending to Slack: what is ready goes out, one line per channel in order, and only with the owner's
//! decision. Rights are checked again before each send. Notices (a hint or a refusal) go the same way.

use super::engine::Engine;
use super::flow::next_page;
use super::model::{App, Failed, Inflight, Outgoing, State};
use super::structure::{admit, connection};
use super::web::{WebApi, WebError};
use app_core::relay;
use app_platform::{
    operations::OperationError,
    ports::{incoming, incoming::MOST_FILE, linking},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

/// Slack shows about 4000 characters of a message well: the text goes in pieces of at most this many.
const MAX_TEXT: usize = 3900;
/// The mark every part of ours carries as metadata, with its id and number.
const OUT_EVENT: &str = "hornhoof_out";
/// The code the owner sees for a part that Slack could not say anything about.
pub(super) const UNKNOWN: &str = "delivery_unknown";
/// How many hints and refusals wait at once.
const MAX_NOTICES: usize = 200;
/// How many messages of unknown fate are kept.
const MAX_FAILED: usize = 50;
/// How many pages of history are read to find a part.
const LOOKUP_PAGES: usize = 5;

/// What became of the file of a part.
enum Filed {
    Sent,
    /// It cannot go: the part is said by its name.
    Named,
    /// Nothing more now: the item waits or is closed.
    Stop,
}

/// Slack reads `<…>` as its own markup and `&` as the start of an entity: the three are sent as entities.
pub(super) fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn is_ours(m: &Value, bot: &str, id: &str, part: usize) -> bool {
    let mark = &m["metadata"];
    m["user"] == bot
        && mark["event_type"] == OUT_EVENT
        && mark["event_payload"]["id"] == id
        && mark["event_payload"]["part"] == part
}

impl Engine {
    /// A refusal or hint to one account, at most one per window; the answer to a valid code always goes.
    /// It goes to the direct channel it came in, or to the person themselves when it came from a channel.
    pub(super) fn notice(&self, s: &mut State, user: &str, channel: &str, key: &str) {
        if key != "link_requested" && !linking::may_notice(&mut s.noticed, user, self.now()) {
            return;
        }
        let text = linking::notice_text(key, &s.language, "Slack");
        self.hint(s, user, channel, &text);
    }

    /// Queues one line of the bot itself to an account; a full queue drops it.
    pub(super) fn hint(&self, s: &mut State, user: &str, channel: &str, text: &str) {
        if s.outgoing.iter().filter(|o| o.kind == "notice").count() >= MAX_NOTICES {
            return;
        }
        let now = self.now();
        let to = if channel.starts_with('D') {
            channel
        } else {
            s.member_by_slack(user).map_or(user, |(_, l)| l.dm.as_str())
        }
        .to_owned();
        let base = format!("n-{user}-{now}");
        let mut id = base.clone();
        let mut n = 0;
        while s.outgoing.iter().any(|o| o.id == id) {
            n += 1;
            id = format!("{base}-{n}");
        }
        s.outgoing.push(Outgoing {
            id,
            channel: to,
            text: text.to_owned(),
            kind: "notice".into(),
            ..Default::default()
        });
    }

    /// Sends what is ready, the first item of each channel. Without the owner's `send` decision nothing
    /// leaves and the queue waits.
    pub async fn send_ready(&self) {
        // A revoked token holds every send until the owner connects the app again.
        if (self.paused)()
            || self.status() == "token_revoked"
            || !self.read(|s| s.consent.send).unwrap_or(false)
        {
            return;
        }
        let Some((app, api)) = self.app().zip(self.api()) else {
            return;
        };
        let now = self.now();
        let Ok(items) = self.read(|s| s.outgoing.clone()) else {
            return;
        };
        relay::send_heads(
            &items,
            |o| o.channel.clone(),
            |o| o.next_at,
            now,
            || (self.paused)(),
            |o| self.send_one(api.as_ref(), &app, o),
        )
        .await;
    }

    /// Whether this item may still go out, asked right before each send: it is still in the queue, the person is
    /// still linked and membership still lets them in, the channel still bound. `None` is a pause or no answer
    /// from membership: the item waits, it is neither sent nor dropped.
    fn still_wanted(&self, item: &Outgoing) -> Option<bool> {
        if (self.paused)() {
            return None;
        }
        // A disconnect empties the queue while an item is being sent.
        if !self
            .read(|s| s.outgoing.iter().any(|o| o.id == item.id))
            .unwrap_or(false)
        {
            return Some(false);
        }
        match (&item.member_id, item.kind.as_str()) {
            (Some(member), _) => {
                if !self.read(|s| s.links.contains_key(member)).unwrap_or(false) {
                    return Some(false);
                }
                Some(self.person(member)?.active)
            }
            (None, "line") => Some(
                self.read(|s| {
                    s.channels
                        .get(&item.channel)
                        .is_some_and(|c| c.conversation.is_some())
                })
                .unwrap_or(false),
            ),
            _ => Some(true),
        }
    }

    async fn send_one(&self, api: &dyn WebApi, app: &App, item: Outgoing) {
        let id = item.id.clone();
        let now = self.now();
        // A line goes out only into a channel that holds those who may read it, checked right now.
        if item.kind == "line" {
            let started = self.read(connection).ok().flatten();
            let bound = self.read(|s| {
                let channel = s.channels.get(&item.channel);
                channel.and_then(|c| c.conversation.clone())
            });
            if let Ok(Some(conversation)) = bound
                && let Err(error) = admit(self, api, &started, &item.channel, &conversation).await
            {
                if error.permanent() && !error.rate_limited() {
                    return self.send_failed(app, &item, &error, now);
                }
                return self.wait(&id, now, error.retry_after);
            }
        }
        // The words first, then each file they ended with: a file that cannot go takes nothing with it.
        let (words, files) = incoming::trailing(&item.text);
        let mut parts: Vec<(String, Option<&str>)> = relay::split(words, MAX_TEXT, |_| 1)
            .into_iter()
            .filter(|p| files.is_empty() || !p.trim().is_empty())
            .map(|p| (p, None))
            .collect();
        parts.extend(
            files
                .iter()
                .map(|line| (incoming::named(line), Some(*line))),
        );
        for (n, (part, file)) in parts.iter().enumerate().skip(item.sent_parts) {
            // The right is asked again before every part: a person turned away between two parts gets no more.
            match self.still_wanted(&item) {
                None => return,
                Some(false) => {
                    let _ = self.change(|s| s.outgoing.retain(|o| o.id != id));
                    return;
                }
                Some(true) => {}
            }
            let mark = item.inflight.as_ref().filter(|m| m.part == n);
            // A mark without a file's id on a file's part is of its name: the name is on its way.
            let named = mark.is_some_and(|m| m.file.is_none());
            if let Some(line) = file.filter(|_| !named) {
                match self.send_file(api, app, &item, n, line, now).await {
                    Filed::Sent => {
                        self.mark_sent(&id, n);
                        continue;
                    }
                    // The name is a send too, and the refusal may have come after a long upload.
                    Filed::Named if self.still_wanted(&item) == Some(true) => {}
                    Filed::Named | Filed::Stop => return,
                }
            }
            // A part that was handed to Slack and not marked as sent may be there already: look first.
            if let Some(mark) = mark.filter(|m| m.file.is_none()) {
                match self.find_sent(api, &item, n, mark.at, None).await {
                    Ok(true) => {
                        self.mark_sent(&id, n);
                        continue;
                    }
                    Ok(false) => {}
                    Err(e) => return self.delivery_unknown(app, &item, now, e.retry_after),
                }
            }
            // The mark is kept before the call. A mark that could not be kept means no call.
            let kept = self.amend(&id, |o| {
                o.inflight = Some(Inflight {
                    part: n,
                    at: now,
                    file: None,
                });
            });
            if kept.is_err() {
                return;
            }
            let mut params = json!({
                "channel": item.channel,
                "text": escaped(part),
                "metadata": { "event_type": OUT_EVENT, "event_payload": { "id": id, "part": n } },
            });
            if let Some(thread) = &item.thread_ts {
                params["thread_ts"] = json!(thread);
            }
            match api.call("chat.postMessage", params).await {
                Ok(_) => self.mark_sent(&id, n),
                Err(e) => return self.send_failed(app, &item, &e, now),
            }
        }
        let _ = self.change(|s| {
            s.outgoing.retain(|o| o.id != id);
            s.failed.retain(|f| !(f.id == id && f.code == UNKNOWN));
        });
    }

    /// One file, by the three steps of Slack's upload: an address, the bytes there, and the file into the
    /// channel. Until the last step nothing is seen there, so only that one is marked and looked for.
    async fn send_file(
        &self,
        api: &dyn WebApi,
        app: &App,
        item: &Outgoing,
        part: usize,
        line: &str,
        now: u64,
    ) -> Filed {
        let Some((file, ..)) = incoming::file_of(line) else {
            return Filed::Named;
        };
        let mark = item.inflight.as_ref().filter(|m| m.part == part);
        if let Some((mark, sent)) = mark.and_then(|m| Some((m, m.file.as_deref()?))) {
            match self.find_sent(api, item, part, mark.at, Some(sent)).await {
                Ok(true) => return Filed::Sent,
                Ok(false) => {}
                Err(e) => {
                    self.delivery_unknown(app, item, now, e.retry_after);
                    return Filed::Stop;
                }
            }
        }
        let conversation = if item.conversation.is_empty() {
            let bound = self.read(|s| {
                let channel = s.channels.get(&item.channel);
                channel.and_then(|c| c.conversation.clone())
            });
            bound.ok().flatten().unwrap_or_default()
        } else {
            item.conversation.clone()
        };
        let got = (self.carry)(json!({ "thread": conversation, "id": file, "most": MOST_FILE }));
        let got = match got {
            Ok(got) => got,
            Err(OperationError::Internal) => {
                self.wait(&item.id, now, None);
                return Filed::Stop;
            }
            // Any other refusal the same question will always get.
            Err(_) => return Filed::Named,
        };
        let bytes = got["data"].as_str().and_then(|d| STANDARD.decode(d).ok());
        let Some(bytes) = bytes else {
            return Filed::Named;
        };
        let name = got["name"].as_str().unwrap_or("file");
        let asked = json!({ "filename": name, "length": bytes.len() });
        let given = match api.call("files.getUploadURLExternal", asked).await {
            Ok(given) => given,
            Err(e) => return self.file_refused(app, item, &e, now),
        };
        let (Some(url), Some(sent)) = (given["upload_url"].as_str(), given["file_id"].as_str())
        else {
            return self.file_refused(app, item, &WebError::unreachable(), now);
        };
        if let Err(e) = api.upload(url, bytes).await {
            return self.file_refused(app, item, &e, now);
        }
        // The right is asked again: the upload may have taken long.
        if self.still_wanted(item) != Some(true) {
            return Filed::Stop;
        }
        let kept = self.amend(&item.id, |o| {
            o.inflight = Some(Inflight {
                part,
                at: now,
                file: Some(sent.to_owned()),
            });
        });
        if kept.is_err() {
            return Filed::Stop;
        }
        let mut params = json!({
            "files": [{ "id": sent, "title": name }],
            "channel_id": item.channel,
        });
        if let Some(thread) = &item.thread_ts {
            params["thread_ts"] = json!(thread);
        }
        match api.call("files.completeUploadExternal", params).await {
            Ok(_) => {
                if self.still_connected(app) {
                    let _ = self.change(|s| {
                        if let Some(app) = &mut s.app {
                            app.no_files = false;
                        }
                    });
                }
                Filed::Sent
            }
            Err(e) => self.file_refused(app, item, &e, now),
        }
    }

    /// Slack refused the file for certain: its name goes instead. Anything that may pass is waited for.
    fn file_refused(&self, app: &App, item: &Outgoing, error: &WebError, now: u64) -> Filed {
        if !error.permanent() {
            self.send_failed(app, item, error, now);
            return Filed::Stop;
        }
        let current = self.still_connected(app);
        let _ = self.change(|s| {
            if current
                && error.error.as_deref() == Some("missing_scope")
                && let Some(app) = &mut s.app
            {
                app.no_files = true;
            }
            if let Some(o) = s.outgoing.iter_mut().find(|o| o.id == item.id) {
                o.inflight = None;
            }
        });
        Filed::Named
    }

    /// Changes the item while it is still in the queue.
    fn amend(&self, id: &str, f: impl FnOnce(&mut Outgoing)) -> Result<(), ()> {
        self.change(|s| {
            if let Some(o) = s.outgoing.iter_mut().find(|o| o.id == id) {
                f(o);
            }
        })
    }

    /// The item waits for another try.
    fn wait(&self, id: &str, now: u64, retry_after: Option<u64>) {
        let _ = self.amend(id, |o| {
            relay::postpone(&mut o.attempts, &mut o.next_at, now, retry_after);
        });
    }

    /// The part is sent: counted, and its mark is taken off.
    fn mark_sent(&self, id: &str, part: usize) {
        let _ = self.amend(id, |o| {
            o.sent_parts = part + 1;
            o.attempts = 0;
            o.inflight = None;
        });
    }

    /// Whether the bot's own message with the mark of this part is in the channel (or thread) since the mark
    /// was kept. An answer of Slack that does not tell is an error: then nothing is sent blindly.
    async fn find_sent(
        &self,
        api: &dyn WebApi,
        item: &Outgoing,
        part: usize,
        at: u64,
        file: Option<&str>,
    ) -> Result<bool, WebError> {
        let bot = self.app().map(|a| a.bot_user_id).unwrap_or_default();
        let oldest = format!("{}.000000", at.saturating_sub(60_000) / 1000);
        let method = if item.thread_ts.is_some() {
            "conversations.replies"
        } else {
            "conversations.history"
        };
        let mut cursor: Option<String> = None;
        for _ in 0..LOOKUP_PAGES {
            let mut params = json!({
                "channel": item.channel,
                "oldest": oldest,
                "limit": 200,
                "include_all_metadata": true,
            });
            if let Some(thread) = &item.thread_ts {
                params["ts"] = json!(thread);
            }
            if let Some(next) = &cursor {
                params["cursor"] = json!(next);
            }
            let page = api.call(method, params).await?;
            let messages = page["messages"].as_array();
            let ours = |m: &Value| match file {
                Some(file) => {
                    let mut files = m["files"].as_array().into_iter().flatten();
                    files.any(|f| f["id"] == file)
                }
                None => is_ours(m, &bot, &item.id, part),
            };
            if messages.is_some_and(|m| m.iter().any(ours)) {
                return Ok(true);
            }
            cursor = next_page(&page);
            if cursor.is_none() {
                return Ok(false);
            }
        }
        Err(WebError::unreachable())
    }

    /// Slack could not say whether the part is there: it is kept, not sent, and the owner sees why.
    fn delivery_unknown(&self, app: &App, item: &Outgoing, now: u64, retry_after: Option<u64>) {
        if !self.still_connected(app) {
            return;
        }
        let _ = self.change(|s| {
            if !s
                .failed
                .iter()
                .any(|f| f.id == item.id && f.code == UNKNOWN)
            {
                s.failed.push(Failed {
                    id: item.id.clone(),
                    channel: item.channel.clone(),
                    code: UNKNOWN.to_owned(),
                    at: now,
                });
                let extra = s.failed.len().saturating_sub(MAX_FAILED);
                s.failed.drain(..extra);
            }
            if let Some(o) = s.outgoing.iter_mut().find(|o| o.id == item.id) {
                relay::postpone(&mut o.attempts, &mut o.next_at, now, retry_after);
            }
        });
    }

    fn send_failed(&self, app: &App, item: &Outgoing, error: &WebError, now: u64) {
        let id = item.id.clone();
        let current = self.still_connected(app);
        if error.app_refused() {
            if current {
                self.set_status("token_revoked");
            }
            return;
        }
        if current && (error.channel_gone() || (error.permanent() && !error.rate_limited())) {
            let code = error.error.as_deref().unwrap_or_default();
            let _ = self.change(|s| {
                s.outgoing.retain(|o| o.id != id);
                s.block(&item.channel, code);
            });
            return;
        }
        let _ = self.amend(&id, |o| {
            relay::postpone(&mut o.attempts, &mut o.next_at, now, error.retry_after);
            // Slack said no in so many words: the part is not there, so its mark goes and the retry posts it.
            // No answer, or a 5xx, leaves the mark: the history is looked at before anything is sent again.
            if refused_outright(error) {
                o.inflight = None;
            }
        });
    }
}

/// An answer of Slack that refuses the call (`ok: false` with its error), as opposed to no answer or a 5xx,
/// after which the message may be there all the same.
fn refused_outright(error: &WebError) -> bool {
    error
        .error
        .as_deref()
        .is_some_and(|e| !e.starts_with("http_5"))
}
