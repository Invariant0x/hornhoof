//! Rules of shared/slack with no I/O: link codes, links, channels bound to one conversation, the
//! owner's decisions, how a line is signed. Every function takes `now` (ms) so tests drive time.
//! Who may read or write what is not decided here: that is asked of the server's records (membership).

use super::codes::{Code, PENDING_TTL_MS};
use app_platform::ports::incoming;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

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
    /// When the app was connected (ms): kept while the workspace is the same.
    #[serde(default)]
    pub connected_at: u64,
    /// How many times a token was put in: a new token is a change of the state, so it is saved and a failure
    /// of the place of keeping is noticed.
    #[serde(default)]
    pub connections: u32,
    /// The token was given without the right to send files.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_files: bool,
    /// The token was given without the right to read reactions.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_reactions: bool,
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
    /// The place in the chat up to which their letters were carried to them; none: since the linking.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u64>,
}

/// The channel that carries one group conversation.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Channel {
    pub name: String,
    #[serde(default)]
    pub conversation: Option<String>,
    /// Why nothing goes to the channel right now (a machine code), shown to the owner.
    #[serde(default)]
    pub blocked: Option<String>,
    /// The place in the chat up to which the conversation was carried here; none: not looked at yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u64>,
}

/// A line handed to the core for a conversation of Slack: what a reaction on it is about.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Sent {
    /// The send at the core.
    pub key: String,
    /// The agent or group the line came from.
    pub to: String,
    pub excerpt: String,
    /// The `ts` of each message it stands in, once the core has told them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<String>,
    /// The letter a person's line became: what a reaction is put on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub letter: Option<String>,
}

/// A reaction handed to the core, and the line that goes if Slack refuses it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Sign {
    pub key: String,
    pub channel: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    pub conversation: String,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct State {
    /// Reactions not yet known to have been taken.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub signs: Vec<Sign>,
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
    #[serde(default)]
    pub bad_tries: BTreeMap<String, Vec<u64>>,
    /// The latest lines of each conversation of Slack.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sent: BTreeMap<String, Vec<Sent>>,
}

/// What one person is by the server's records of this company (membership `person`).
pub(crate) use app_core::relay::Person;

impl State {
    /// `link <code>` in a direct channel: a request the person confirms in the app. One Slack account belongs
    /// to one profile at most.
    pub fn request_link(
        &mut self,
        code: &str,
        slack_id: &str,
        dm: &str,
        now: u64,
    ) -> Result<String, &'static str> {
        let found = self.redeem_code(slack_id, code, now)?;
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
                dm: dm.to_owned(),
                owner: found.owner,
                name: found.name,
                expires_at: now + PENDING_TTL_MS,
            },
        );
        Ok(found.member_id)
    }

    /// The person confirms in the app the Slack account that asked. The id must still be free.
    pub fn confirm_link(
        &mut self,
        member: &str,
        slack_id: &str,
        now: u64,
    ) -> Result<(), &'static str> {
        self.prune_codes(now);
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
            after: None,
        };
        self.pending.remove(member);
        self.unlink(member);
        self.links.insert(member.to_owned(), link);
        Ok(())
    }

    /// Another workspace means other channels: links stay (they are people), the rest of the old one is dropped.
    pub fn set_app(&mut self, mut app: App, now: u64) -> bool {
        let same_team = self.app.as_ref().is_some_and(|a| a.team_id == app.team_id);
        app.connections = self
            .app
            .as_ref()
            .map_or(1, |a| a.connections.saturating_add(1));
        app.connected_at = self
            .app
            .as_ref()
            .filter(|_| same_team)
            .map_or(now, |a| a.connected_at);
        if !same_team {
            self.forget_workspace(now);
        }
        self.app = Some(app);
        !same_team
    }

    /// What belongs to the workspace left behind, the owner's consent to send there too. Links stay.
    pub fn forget_workspace(&mut self, now: u64) {
        self.consent = Consent::default();
        self.codes.clear();
        self.pending.clear();
        self.channels.clear();
        self.sent.clear();
        for link in self.links.values_mut() {
            link.threads.clear();
            // What was written while nothing was connected is not raised.
            link.after = Some(now);
        }
    }

    /// Unlinking or revoking is immediate.
    pub fn unlink(&mut self, member: &str) -> bool {
        let gone = self.links.remove(member).is_some();
        self.pending.remove(member);
        gone
    }

    /// Nothing more goes to or from the channel under this code; a gone one is made anew.
    pub fn block(&mut self, channel: &str, code: &str) {
        if let Some(c) = self.channels.get_mut(channel) {
            c.blocked = Some(code.to_owned());
        }
    }

    pub fn member_by_slack(&self, slack_id: &str) -> Option<(&String, &Link)> {
        self.links.iter().find(|(_, l)| l.slack_id == slack_id)
    }
}

/// The words under the name of who says them; no name, the words alone. A file's line, a heading, a quotation,
/// a list and a block of code stay at the start of a line, or they would not be read as such.
pub(crate) fn under(name: &str, words: &str) -> String {
    if name.is_empty() {
        words.to_owned()
    } else if [incoming::LINE, "#", ">", "- ", "* ", "```"]
        .iter()
        .any(|mark| words.starts_with(mark))
    {
        format!("{name}:\n{words}")
    } else {
        format!("{name}: {words}")
    }
}
