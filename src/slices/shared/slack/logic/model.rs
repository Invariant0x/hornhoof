//! Rules of shared/slack with no I/O: link codes, links, channels bound to one conversation, the
//! owner's decisions, the incoming and outgoing queues. Every function takes `now` (ms) so tests drive time.
//! Who may read or write what is not decided here: that is asked of the server's records (membership).

use app_platform::ports::incoming::File;
use app_platform::ports::linking::{self, Code, Expires, Linking, PENDING_TTL_MS};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const MAX_NOTICES: usize = 200;

/// The Slack workspace and the bot as `auth.test` named them. The token lives in a private file, never here.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct App {
    pub team_id: String,
    pub team: String,
    /// The address of the workspace, for the link «Open Slack».
    #[serde(default)]
    pub url: String,
    pub bot_user_id: String,
    pub bot_name: String,
    /// When the app was connected (ms): messages older than that are never carried in.
    #[serde(default)]
    pub connected_at: u64,
    /// How many times a token was put in: a new token is a change of the state, so it is saved and a failure
    /// of the place of keeping is noticed.
    #[serde(default)]
    pub connections: u32,
}

/// Nothing leaves for Slack until the owner has pressed «Move to Slack»: that press is the consent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Consent {
    #[serde(default)]
    pub send: bool,
}

/// A Slack account that sent `link <code>`: the person still confirms it in the app.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Pending {
    pub slack_id: String,
    pub slack_name: String,
    pub dm: String,
    pub owner: bool,
    pub name: String,
    pub expires_at: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Link {
    pub slack_id: String,
    /// The direct channel between the bot and this person.
    pub dm: String,
    pub name: String,
    pub owner: bool,
    pub linked_at: u64,
    /// The root message of the bot per agent in that channel: replies to it go to that agent.
    #[serde(default)]
    pub threads: BTreeMap<String, String>,
    /// The turns of the person's own dialogue in the app already seen, per agent.
    #[serde(default)]
    pub heard: BTreeMap<String, BTreeSet<String>>,
    /// The person's reactions already seen as `(ts, channel, name)`; `None` until Slack was first asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reactions: Option<BTreeSet<Reaction>>,
}

/// A reaction on a message: the message's `ts` first, so the set is ordered by age.
pub(crate) type Reaction = (String, String, String);

/// The channel that carries one group conversation.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Channel {
    pub name: String,
    #[serde(default)]
    pub conversation: Option<String>,
    /// The last line of the group conversation already carried to Slack.
    #[serde(default)]
    pub after: Option<String>,
    /// Lines written before the channel was bound stay where they are; only new lines are carried.
    #[serde(default)]
    pub feed_started: bool,
    /// Why nothing goes to the channel right now (a machine code), shown to the owner.
    #[serde(default)]
    pub blocked: Option<String>,
    /// Lines of the group history that this slice wrote itself from Slack: they are not carried back.
    #[serde(default)]
    pub own_lines: Vec<String>,
    /// Ids of the lines of the group history that were already put in the queue for this channel (the last
    /// ones): a portion that comes again, with the same lines, queues nothing.
    #[serde(default)]
    pub carried: Vec<String>,
}

/// One Slack message waiting to be carried into the company. Its key is `(channel, ts)`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Incoming {
    pub channel: String,
    pub ts: String,
    #[serde(default)]
    pub thread_ts: Option<String>,
    pub user: String,
    pub text: String,
    /// What else the message held, and its files (F90). Both stay empty for a stranger.
    #[serde(default)]
    pub rest: Value,
    #[serde(default)]
    pub files: Vec<File>,
    /// Direct channel (`im`) or a channel of the workspace.
    pub direct: bool,
    #[serde(default)]
    pub attempts: u32,
    #[serde(default)]
    pub next_at: u64,
}

/// A letter delivered to a conversation whose answer still has to go back to Slack.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Awaiting {
    pub request_id: String,
    pub agent_id: String,
    pub member_id: String,
    pub channel: String,
    #[serde(default)]
    pub thread_ts: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Outgoing {
    pub id: String,
    /// The person a private message goes to; `None` for a channel line or a notice.
    #[serde(default)]
    pub member_id: Option<String>,
    pub channel: String,
    #[serde(default)]
    pub thread_ts: Option<String>,
    pub text: String,
    /// What the line is: `answer`, `line` (of a channel conversation) or `notice`.
    pub kind: String,
    #[serde(default)]
    pub sent_parts: usize,
    #[serde(default)]
    pub attempts: u32,
    #[serde(default)]
    pub next_at: u64,
    /// The part that is being sent, kept before the call to Slack: if the call is lost or its result is not
    /// saved, the part is looked for in the history of the channel before it is sent again.
    #[serde(default)]
    pub inflight: Option<Inflight>,
}

/// A part of a message that was handed to Slack and not yet marked as sent.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Inflight {
    pub part: usize,
    /// When it was kept (ms): the history is read from there.
    pub at: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Failed {
    pub id: String,
    pub channel: String,
    pub code: String,
    pub at: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct State {
    #[serde(default)]
    pub app: Option<App>,
    #[serde(default)]
    pub consent: Consent,
    /// The language of the screen the owner moved the Centre in, for the lines the bot says on its own.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub language: String,
    #[serde(default)]
    pub codes: Vec<Code>,
    #[serde(default)]
    pub pending: BTreeMap<String, Pending>,
    #[serde(default)]
    pub links: BTreeMap<String, Link>,
    #[serde(default)]
    pub channels: BTreeMap<String, Channel>,
    /// Per channel (or per thread, `channel/thread_ts`) the `ts` already read from Slack.
    #[serde(default)]
    pub cursors: BTreeMap<String, String>,
    /// Keys of the last messages taken, to recognise a repeat of the same event.
    #[serde(default)]
    pub seen: Vec<String>,
    #[serde(default)]
    pub incoming: Vec<Incoming>,
    #[serde(default)]
    pub awaiting: Vec<Awaiting>,
    #[serde(default)]
    pub outgoing: Vec<Outgoing>,
    #[serde(default)]
    pub failed: Vec<Failed>,
    #[serde(default)]
    pub bad_tries: BTreeMap<String, Vec<u64>>,
    #[serde(default)]
    pub noticed: BTreeMap<String, u64>,
    #[serde(default)]
    pub dropped: u64,
}

/// What one person is by the server's records of this company (membership `person`).
pub(crate) use app_core::relay::Person;
pub(crate) use app_platform::ports::linking::hex;

impl Expires for Pending {
    fn expires_at(&self) -> u64 {
        self.expires_at
    }
}

impl State {
    fn linking(&mut self) -> Linking<'_, Pending> {
        Linking {
            codes: &mut self.codes,
            pending: &mut self.pending,
            wrong: &mut self.bad_tries,
        }
    }

    pub fn issue_code(
        &mut self,
        member: &str,
        name: &str,
        owner: bool,
        now: u64,
        random: [u8; 16],
    ) -> (String, u64) {
        self.linking().issue(member, name, owner, now, random)
    }

    pub fn quiet(&self) -> bool {
        linking::quiet(&self.bad_tries)
    }

    pub fn may_notice(&mut self, who: &str, now: u64) -> bool {
        linking::may_notice(&mut self.noticed, who, now)
    }

    /// Queues a hint or refusal; a full queue drops it and counts the loss.
    pub fn push_notice(&mut self, item: Outgoing) -> bool {
        if self.outgoing.iter().filter(|o| o.kind == "notice").count() >= MAX_NOTICES {
            self.dropped += 1;
            return false;
        }
        self.outgoing.push(item);
        true
    }

    /// `link <code>` in a direct channel: a request the person confirms in the app. One Slack account belongs
    /// to one profile at most.
    pub fn request_link(
        &mut self,
        code: &str,
        slack_id: &str,
        slack_name: &str,
        dm: &str,
        now: u64,
    ) -> Result<String, &'static str> {
        let found = self.linking().redeem(slack_id, code, now)?;
        if self
            .links
            .iter()
            .any(|(m, l)| l.slack_id == slack_id && *m != found.member_id)
        {
            return Err("slack_taken");
        }
        self.pending.insert(
            found.member_id.clone(),
            Pending {
                slack_id: slack_id.to_owned(),
                slack_name: slack_name.chars().take(64).collect(),
                dm: dm.to_owned(),
                owner: found.owner,
                name: found.name,
                expires_at: now + PENDING_TTL_MS,
            },
        );
        Ok(found.member_id)
    }

    /// A code seen anywhere but in a direct channel is spent and links nobody.
    pub fn burn_code(&mut self, code: &str, now: u64) {
        self.linking().burn(code, now);
    }

    /// The person confirms in the app the Slack account that asked. The id must still be free.
    pub fn confirm_link(
        &mut self,
        member: &str,
        slack_id: &str,
        now: u64,
    ) -> Result<(), &'static str> {
        self.linking().prune(now);
        let pending = self
            .pending
            .get(member)
            .filter(|p| p.slack_id == slack_id)
            .ok_or("no_request")?;
        if self
            .links
            .iter()
            .any(|(m, l)| l.slack_id == slack_id && m != member)
        {
            self.pending.remove(member);
            return Err("slack_taken");
        }
        let link = Link {
            slack_id: slack_id.to_owned(),
            dm: pending.dm.clone(),
            name: pending.name.clone(),
            owner: pending.owner,
            linked_at: now,
            threads: BTreeMap::new(),
            heard: Default::default(),
            reactions: None,
        };
        self.pending.remove(member);
        self.unlink(member);
        self.links.insert(member.to_owned(), link);
        Ok(())
    }

    /// Unlinking or revoking is immediate: what still waits for this person is dropped.
    pub fn unlink(&mut self, member: &str) -> bool {
        let gone = self.links.remove(member).is_some();
        self.pending.remove(member);
        self.outgoing
            .retain(|o| o.member_id.as_deref() != Some(member));
        self.awaiting.retain(|a| a.member_id != member);
        gone
    }

    pub fn member_by_slack(&self, slack_id: &str) -> Option<(&String, &Link)> {
        self.links.iter().find(|(_, l)| l.slack_id == slack_id)
    }
}
