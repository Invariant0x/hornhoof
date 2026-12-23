use super::{Error, Result};
use app_core::access::Principal;
use app_core::clock::now_ms;
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

const KEEP_MEETINGS: usize = 16;
const KEEP_LINES: usize = 240;
// Idempotency keys outlive the lines: a repeated host request must not be applied twice.
const KEEP_KEYS: usize = 1024;
const MAX_MEMBERS: usize = 150;
const MAX_FILE: usize = 4 * 1024 * 1024;
fn identifier() -> String {
    let mut bytes = [0_u8; 16];
    OsRng.fill_bytes(&mut bytes);
    format!("{:032x}", u128::from_be_bytes(bytes))
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Journal {
    pub meetings: Vec<Meeting>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Meeting {
    pub scope: String,
    pub version: u64,
    pub members: Vec<Member>,
    pub lines: Vec<Line>,
    #[serde(default)]
    pub applied: Vec<String>,
}

// Store a public attribution and a binding digest, never provider credentials,
// profile IDs or the instructions supplied to an agent.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Member {
    pub id: String,
    name: String,
    role: String,
    source: String,
    fingerprint: String,
}
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub(super) enum Mode {
    Chat,
    Summary,
    Reply,
}
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub(super) enum Status {
    Captain,
    Pending,
    Answered,
    Declined,
    Unavailable,
    Withheld,
    Paused,
    Changed,
    Cancelled,
    Interrupted,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Line {
    pub id: String,
    pub at: u64,
    pub author: Member,
    pub status: Status,
    pub mode: Mode,
    pub text: String,
    pub reply_to: Option<String>,
    pub truncated: bool,
    pub automatic: bool,
}
impl Line {
    fn pending(author: Member, mode: Mode, parent: &str, automatic: bool) -> Self {
        Self {
            id: identifier(),
            at: now_ms(),
            author,
            status: Status::Pending,
            mode,
            text: String::new(),
            reply_to: Some(parent.to_owned()),
            truncated: false,
            automatic,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Update {
    pub scope: String,
    pub version: u64,
    pub event: Event,
}
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub(super) enum Event {
    Members {
        members: Vec<Member>,
        request: Option<String>,
    },
    Send {
        text: String,
        mode: Mode,
        to: Vec<String>,
        request: Option<String>,
    },
    Follow {
        parent: String,
        to: String,
    },
    Answer {
        id: String,
        text: String,
        truncated: bool,
        #[serde(rename = "recipientId")]
        recipient_id: Option<String>,
    },
    Fail {
        id: String,
        cause: Status,
    },
    Stop {
        cause: Status,
    },
    Retry {
        id: String,
    },
}

fn safe(s: &str, max: usize, optional: bool) -> bool {
    if (!optional && s.trim().is_empty())
        || s.encode_utf16().count() > max
        || s.chars()
            .any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t'))
    {
        return false;
    }
    let lower = s.to_lowercase();
    ![
        "private key-----",
        "bearer ",
        "password=",
        "password:",
        "api_key=",
        "api-key:",
        "authorization:",
        "access_token=",
        "refresh_token=",
        "пароль:",
        "senha:",
    ]
    .iter()
    .any(|key| lower.contains(key))
        && !lower.split_whitespace().any(|s| {
            s.len() > 20
                && ["sk-", "ghp_", "github_pat_", "xoxb-", "akia"]
                    .iter()
                    .any(|p| {
                        s.trim_start_matches(|c: char| !c.is_ascii_alphanumeric())
                            .starts_with(p)
                    })
        })
}

impl Member {
    fn valid(&self) -> bool {
        safe(&self.id, 96, false)
            && safe(&self.name, 160, false)
            && safe(&self.role, 160, true)
            && safe(&self.source, 400, false)
            && self.fingerprint.len() == 64
            && self.fingerprint.bytes().all(|b| b.is_ascii_hexdigit())
    }
    fn same(&self, other: &Member) -> bool {
        self.id == other.id && self.fingerprint == other.fingerprint
    }
}
impl Meeting {
    fn agent(&self, id: &str) -> Result<&Member> {
        self.members
            .iter()
            .find(|m| m.id == id)
            .ok_or(Error::Invalid)
    }
    fn line(&self, id: &str) -> Result<&Line> {
        self.lines
            .iter()
            .find(|l| l.id == id)
            .ok_or(Error::Conflict)
    }
    /// A reply that is waiting or was stopped by a pause may still receive the answer
    /// that was already paid for.
    fn open(&mut self, id: &str) -> Result<&mut Line> {
        self.lines
            .iter_mut()
            .find(|l| l.id == id && matches!(l.status, Status::Pending | Status::Paused))
            .ok_or(Error::Conflict)
    }
    fn interrupt(&mut self, cause: Status) {
        for line in &mut self.lines {
            if line.status == Status::Pending {
                line.status = cause;
            }
        }
    }
    /// A reply that a pause stopped belongs to its author: once the author is out of the meeting the reply
    /// is closed too, so neither the answer already paid for nor a retry can reopen it.
    fn close_paused_of(&mut self, gone: &[Member]) {
        for line in &mut self.lines {
            if line.status == Status::Paused && gone.iter().any(|m| m.same(&line.author)) {
                line.status = Status::Changed;
            }
        }
    }
    fn apply(&mut self, user: &Principal, event: Event) -> Result<()> {
        // An idempotency key is required for host-initiated, replayable intents.
        let key = match &event {
            Event::Members { request, .. } | Event::Send { request, .. } => request.as_ref(),
            _ => None,
        };
        if let Some(key) = key {
            if !safe(key, 180, false) {
                return Err(Error::Invalid);
            }
            if self.applied.contains(key) {
                return Err(Error::Conflict);
            }
            self.applied.push(key.clone());
            if self.applied.len() > KEEP_KEYS {
                self.applied.remove(0);
            }
        }
        match event {
            Event::Members { members, .. } => {
                if members.len() > 1000 {
                    return Err(Error::Limit);
                }
                let mut ids = HashSet::new();
                if members
                    .iter()
                    .any(|m| !m.valid() || m.id == user.id || !ids.insert(&m.id))
                {
                    return Err(Error::Invalid);
                }
                if members.len() > MAX_MEMBERS {
                    return Err(Error::Limit);
                }
                let gone: Vec<Member> = self
                    .members
                    .iter()
                    .filter(|old| !members.iter().any(|m| m.same(old)))
                    .cloned()
                    .collect();
                if !gone.is_empty() {
                    self.interrupt(Status::Changed);
                    self.close_paused_of(&gone);
                }
                self.members = members;
            }
            Event::Send { text, mode, to, .. } => {
                if !safe(&text, 1600, false)
                    || !matches!(mode, Mode::Chat | Mode::Summary)
                    || to.is_empty()
                    || to.len() > self.members.len()
                    || (mode == Mode::Summary && to.len() != 1)
                {
                    return Err(Error::Invalid);
                }
                let mut seen = HashSet::new();
                let parent = identifier();
                let mut replies = Vec::new();
                for id in to {
                    if !seen.insert(id.clone()) {
                        return Err(Error::Invalid);
                    }
                    replies.push(Line::pending(
                        self.agent(&id)?.clone(),
                        mode,
                        &parent,
                        false,
                    ));
                }
                let author = Member {
                    id: user.id.clone(),
                    name: user.name.clone(),
                    role: String::new(),
                    source: String::new(),
                    fingerprint: String::new(),
                };
                self.lines.push(Line {
                    id: parent,
                    at: now_ms(),
                    author,
                    status: Status::Captain,
                    mode,
                    text,
                    reply_to: None,
                    truncated: false,
                    automatic: false,
                });
                self.lines.extend(replies);
            }
            Event::Follow { parent, to } => {
                let original = self.line(&parent)?;
                if original.status != Status::Answered || to == original.author.id {
                    return Err(Error::Invalid);
                }
                self.lines.push(Line::pending(
                    self.agent(&to)?.clone(),
                    Mode::Reply,
                    &parent,
                    false,
                ));
            }
            Event::Answer {
                id,
                text,
                truncated,
                recipient_id,
            } => {
                if !safe(&text, 6000, false) {
                    return Err(Error::Invalid);
                }
                let line = self.open(&id)?;
                line.text = text;
                line.truncated = truncated;
                line.at = now_ms();
                line.status = Status::Answered;
                let parent = line.reply_to.clone();
                let may_forward =
                    line.mode == Mode::Chat && recipient_id.as_ref() != Some(&line.author.id);
                // A structured destination can request one follow-up. Plain
                // text never controls routing, and a reply cannot recurse.
                if may_forward
                    && let Some(to) = recipient_id
                    && let Ok(target) = self.agent(&to).cloned()
                    && (self.lines.len() < KEEP_LINES || self.trimmable_index(Some(&id)).is_some())
                    && !self.lines.iter().any(|l| {
                        l.automatic
                            && l.reply_to.as_ref().is_some_and(|id| {
                                self.line(id).is_ok_and(|other| other.reply_to == parent)
                            })
                    })
                {
                    self.lines
                        .push(Line::pending(target, Mode::Reply, &id, true));
                }
            }
            Event::Fail { id, cause } => {
                if !matches!(
                    cause,
                    Status::Declined | Status::Unavailable | Status::Withheld
                ) {
                    return Err(Error::Invalid);
                }
                let line = self.open(&id)?;
                line.status = cause;
                line.at = now_ms();
            }
            Event::Stop { cause } => {
                if !matches!(
                    cause,
                    Status::Paused | Status::Changed | Status::Cancelled | Status::Interrupted
                ) {
                    return Err(Error::Invalid);
                }
                self.interrupt(cause);
            }
            Event::Retry { id } => {
                let old = self.line(&id)?;
                if !matches!(
                    old.status,
                    Status::Pending
                        | Status::Paused
                        | Status::Changed
                        | Status::Cancelled
                        | Status::Interrupted
                        | Status::Unavailable
                ) || !self.agent(&old.author.id)?.same(&old.author)
                    || old
                        .reply_to
                        .as_ref()
                        .is_none_or(|id| self.line(id).is_err())
                {
                    return Err(Error::Conflict);
                }
                let line = self
                    .lines
                    .iter_mut()
                    .find(|l| l.id == id)
                    .ok_or(Error::Conflict)?;
                line.at = now_ms();
                line.status = Status::Pending;
            }
        }
        while self.lines.len() > KEEP_LINES {
            if !self.trim_one() {
                return Err(Error::Limit);
            }
        }
        self.version = self.version.checked_add(1).ok_or(Error::Conflict)?;
        Ok(())
    }
    fn trimmable_index(&self, protect: Option<&str>) -> Option<usize> {
        self.lines.iter().position(|l| {
            protect != Some(l.id.as_str())
                && l.status != Status::Pending
                && !self.lines.iter().any(|child| {
                    child.status == Status::Pending && child.reply_to.as_ref() == Some(&l.id)
                })
        })
    }
    fn trim_one(&mut self) -> bool {
        let Some(index) = self.trimmable_index(None) else {
            return false;
        };
        self.lines.remove(index);
        true
    }
}

impl Journal {
    pub fn update(&mut self, user: &Principal, request: Update) -> Result<Meeting> {
        let Update {
            scope,
            version,
            event,
        } = request;
        if !(scope == "project"
            || scope
                .strip_prefix("task/")
                .is_some_and(|s| safe(s, 160, false)))
        {
            return Err(Error::Invalid);
        }
        let prior = self.meetings.iter().position(|m| m.scope == scope);
        let mut meeting = if let Some(i) = prior {
            self.meetings[i].clone()
        } else if matches!(event, Event::Members { .. }) && version == 0 {
            Meeting {
                scope,
                version: 0,
                members: vec![],
                lines: vec![],
                applied: vec![],
            }
        } else {
            return Err(Error::Conflict);
        };
        if meeting.version != version {
            return Err(Error::Conflict);
        }
        meeting.apply(user, event)?;
        if let Some(i) = prior {
            self.meetings.remove(i);
        }
        self.meetings.insert(0, meeting);
        while self.meetings.len() > KEEP_MEETINGS
            || serde_json::to_vec_pretty(self)
                .map_err(|_| Error::Storage)?
                .len()
                > MAX_FILE
        {
            let Some(i) = self
                .meetings
                .iter()
                .rposition(|m| !m.lines.iter().any(|l| l.status == Status::Pending))
            else {
                return Err(Error::Limit);
            };
            if i == 0 {
                return Err(Error::Limit);
            }
            self.meetings.remove(i);
        }
        Ok(self.meetings[0].clone())
    }
}
