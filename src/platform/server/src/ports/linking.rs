//! What the two messengers share of what their bots say: the limit on hints and refusals, and their words.

use std::{collections::BTreeMap, future::Future, sync::Mutex};

/// One refusal or hint to an account in this time.
const NOTICE_WINDOW_MS: u64 = 10 * 60 * 1000;

/// Says one refusal or hint to an account in the window, by `say`; it counts once it was said. `None`: not now.
pub async fn notice_once(
    noticed: &Mutex<BTreeMap<String, u64>>,
    who: &str,
    now: u64,
    say: impl Future<Output = Option<()>>,
) -> Option<()> {
    let mut seen = noticed.lock().ok()?.clone();
    if !may_notice(&mut seen, who, now) {
        return Some(());
    }
    say.await?;
    may_notice(&mut *noticed.lock().ok()?, who, now);
    Some(())
}

/// Whether this account may get another refusal or hint now; records it when so.
fn may_notice(noticed: &mut BTreeMap<String, u64>, who: &str, now: u64) -> bool {
    noticed.retain(|_, at| *at + NOTICE_WINDOW_MS > now);
    if noticed.contains_key(who) {
        return false;
    }
    noticed.insert(who.to_owned(), now);
    true
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// What a messenger's bot says on its own, in `lang` (`ru`, `pt-BR` or else English): one table for both.
pub fn notice_text(key: &str, lang: &str, messenger: &str) -> String {
    let english = match key {
        // Where Slack has more to say than the common sentence: its own way to send a code and its threads.
        "code_invalid" if messenger == "Slack" => {
            "The code is wrong or expired. Get a new one in the app and send it here as: link <code>."
        }
        "no_agent" | "pick_agent" if messenger == "Slack" => {
            "No agent takes this message. Write in the thread of an agent."
        }
        "not_allowed" if messenger == "Slack" => "You may not write to this agent.",
        "greeting" => "Hello! Write here or in an agent's topic, and the team will answer.",
        "greeting_group" => {
            "Hello, captain. Create a group with topics turned on, then add me to it with the button below: the ship's talks go there, and everyone you add to it reads them."
        }
        "choose_group" => "Add to your group",
        "take_group" => "The bot is in the group «{g}». Move the team's talks there?",
        "take_button" => "Move the talks",
        "group_taken" => "Accepted.",
        "link_requested" => "Code accepted. Confirm {m} in the Hornhoof app.",
        "too_many_attempts" => "Too many attempts. Try again in an hour.",
        "slack_taken" => "This {m} account is already linked to another profile.",
        "link_revoked" => "Your access to the team is not active; messages are not delivered.",
        "not_linked" if messenger == "Telegram" => {
            "I do not know you. Have your Telegram nick written in your card on the ship."
        }
        "not_linked" => "I do not know you: your {m} is not linked to the ship.",
        "no_agent" => "Nobody to pass the message to: the team has no such agent.",
        "no_own_agent" => {
            "You have no agent of your own yet, so nobody takes this message. Add one in the Hornhoof app or ask the captain."
        }
        "pick_agent" => "No agent takes a message here. Write in the topic of your agent.",
        "not_delivered" => "The message was not delivered. Open the app.",
        _ => "You have no access to this conversation.",
    };
    crate::words::said(english, lang, &[]).replace("{m}", messenger)
}
