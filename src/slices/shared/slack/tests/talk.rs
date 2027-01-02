//! What comes from Slack: the events of the workspace's connection as the core gives them.

use super::helpers::reach_of;
use super::stand::*;
use serde_json::{Value, json};
use std::sync::atomic::Ordering;

/// Slack's `ts` of a moment after the app was connected.
const NOW_TS: &str = "1700000005.000100";

pub fn event(id: &str, channel: &str, user: &str, text: &str) -> Value {
    json!({
        "connection_id": "slack-T1-U0BOT",
        "event_id": format!("{channel}:{id}"),
        "address": { "team_id": "T1", "channel": channel, "ts": NOW_TS },
        "message": { "author": user, "text": text, "files": [] },
    })
}

/// Anna with the thread of Mira, the owner's decision to send taken.
fn anna() -> Stand {
    let stand = Stand::new();
    stand.anna_with_mira();
    stand.consent(true);
    stand
}

/// Anna's channel C1 carries the department `ops`.
fn bound(stand: &Stand) {
    stand.people.may_join("anna", "group:ops", Some(true));
    let _ = stand.engine.change(|s| {
        let channel = s.channels.entry("C1".into()).or_default();
        channel.conversation = Some("group:ops".into());
    });
}

fn written(stand: &Stand) -> Vec<(String, Value)> {
    lock(&stand.inbox.written).clone()
}

fn said(stand: &Stand) -> Vec<(String, String)> {
    let sends = stand.fake.sends();
    let pair = |s: &Value| {
        let channel = s["address"]["channel"].as_str()?.to_owned();
        Some((channel, s["message"]["text"].as_str()?.to_owned()))
    };
    sends.iter().filter_map(pair).collect()
}

async fn take(stand: &Stand, event: Value) -> Option<bool> {
    stand.engine.take(&event).await
}

#[tokio::test]
async fn a_message_in_the_thread_of_an_agent_is_one_letter_from_the_person() {
    let stand = anna();
    let mut came = event("1", "D1", "U1", "a &lt;b&gt; &amp;lt; c");
    came["address"]["thread_ts"] = json!(ROOT);
    assert_eq!(take(&stand, came.clone()).await, Some(true));
    let letter = json!({
        "id": "slack-T1-U0BOT-D1:1",
        "to": ["mira"],
        "text": "a <b> &lt; c",
        "via": "slack",
        "reaction": false,
    });
    assert_eq!(written(&stand), [("anna".to_owned(), letter)]);
    // Given again, it is the same letter for the chat.
    *lock(&stand.inbox.answer) = Some(409);
    assert_eq!(take(&stand, came).await, Some(true));
    assert!(said(&stand).is_empty());
}

#[tokio::test]
async fn a_line_that_is_not_in_a_thread_goes_to_the_agent_the_server_names() {
    let stand = anna();
    assert_eq!(take(&stand, event("1", "D1", "U1", "hi")).await, Some(true));
    assert_eq!(written(&stand)[0].1["to"], json!(["mira"]));
}

#[tokio::test]
async fn a_bound_channel_carries_a_line_into_the_group_and_an_unbound_one_nothing() {
    let stand = anna();
    bound(&stand);
    assert_eq!(take(&stand, event("1", "C1", "U1", "plan")).await, Some(true));
    assert_eq!(take(&stand, event("2", "C9", "U1", "noise")).await, Some(false));
    let all = written(&stand);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].1["to"], json!(["group:ops"]));
    assert_eq!(all[0].1["via"], "slack");
    assert!(said(&stand).is_empty());
}

#[tokio::test]
async fn what_was_written_before_the_connection_is_not_raised() {
    let stand = anna();
    let mut old = event("1", "D1", "U1", "old");
    old["address"]["ts"] = json!("1699999999.000100");
    assert_eq!(take(&stand, old).await, Some(true));
    assert!(written(&stand).is_empty());
}

#[tokio::test]
async fn a_stranger_is_told_once_and_alone_in_a_channel_and_nothing_of_theirs_is_kept() {
    let stand = anna();
    bound(&stand);
    stand.fake.set("post_ephemeral", Ok(json!({})));
    let mut came = event("1", "C1", "U9", "secret");
    came["message"]["files"] = json!([{ "name": "a", "data_b64": "eno=", "mime": "a/b" }]);
    assert_eq!(take(&stand, came.clone()).await, Some(false));
    assert_eq!(take(&stand, came).await, Some(false));
    assert_eq!(stand.fake.count("post_ephemeral"), 1);
    let told = stand.fake.calls()[0].1.clone();
    assert_eq!((&told["channel"], &told["user"]), (&json!("C1"), &json!("U9")));
    assert!(written(&stand).is_empty() && lock(&stand.files).is_empty());
    // In a direct channel it is a line of the bot.
    assert_eq!(take(&stand, event("2", "D9", "U8", "hello")).await, Some(false));
    assert_eq!(said(&stand).len(), 1);
    assert_eq!(said(&stand)[0].0, "D9");
}

#[tokio::test]
async fn nothing_leaves_for_slack_without_the_owners_decision() {
    let stand = Stand::new();
    stand.anna_with_mira();
    bound(&stand);
    lock(&stand.inbox.letters).push(super::feed::letter(1, "mira", "anna", "hi"));
    assert_eq!(take(&stand, event("1", "D9", "U8", "hello")).await, Some(false));
    assert_eq!(take(&stand, event("2", "C1", "U8", "hello")).await, Some(false));
    stand.engine.carry().await;
    assert!(stand.fake.sends().is_empty() && stand.fake.calls().is_empty());
}

#[tokio::test]
async fn a_refusal_says_why_in_private_in_the_language_of_the_move() {
    let stand = anna();
    bound(&stand);
    let _ = stand.engine.change(|s| s.language = "ru".into());
    *lock(&stand.inbox.answer) = Some(403);
    assert_eq!(take(&stand, event("1", "C1", "U1", "plan")).await, Some(false));
    let told = said(&stand);
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].0, "D1", "not into the channel");
    assert!(told[0].1.contains("агенту"), "{told:?}");
}

#[tokio::test]
async fn a_letter_waits_while_the_company_cannot_say_and_during_a_pause() {
    let stand = anna();
    let came = event("1", "D1", "U1", "hi");
    *lock(&stand.inbox.answer) = Some(423);
    assert_eq!(take(&stand, came.clone()).await, None);
    *lock(&stand.inbox.answer) = None;
    stand.paused.store(true, Ordering::Relaxed);
    let mut with_file = event("2", "D1", "U1", "see");
    with_file["message"]["files"] = json!([{ "name": "a", "data_b64": "eno=", "mime": "a/b" }]);
    assert_eq!(take(&stand, with_file).await, None);
    assert_eq!(take(&stand, event("3", "D9", "U8", "hello")).await, None);
    assert!(lock(&stand.files).is_empty() && said(&stand).is_empty());
    stand.paused.store(false, Ordering::Relaxed);
    lock(&stand.people.persons).remove("anna");
    assert_eq!(take(&stand, came.clone()).await, None);
    stand.people.add("anna", false, false);
    assert_eq!(take(&stand, came).await, Some(false));
    assert_eq!(written(&stand).len(), 1, "only the answered 423");
    assert!(said(&stand)[0].1.contains("not active"));
}

#[tokio::test]
async fn link_and_a_code_in_a_direct_channel_asks_to_be_linked() {
    let stand = anna();
    stand.people.add("bob", true, false);
    let code = code_for(&stand, "bob").await;
    let text = format!("Link {code}");
    assert_eq!(take(&stand, event("1", "D2", "U2", &text)).await, Some(true));
    assert_eq!(state_of(&stand).pending["bob"].dm, "D2");
    assert!(said(&stand)[0].1.contains("Confirm Slack"));
    assert_eq!(take(&stand, event("2", "D3", "U3", "link 1 2")).await, Some(true));
    assert!(said(&stand)[1].1.contains("code is wrong"));
    assert!(written(&stand).is_empty());
}

#[tokio::test]
async fn a_code_seen_in_a_channel_is_spent_and_other_words_are_a_letter() {
    let stand = anna();
    bound(&stand);
    stand.people.add("bob", true, false);
    let code = code_for(&stand, "bob").await;
    let text = format!("link {code}");
    assert_eq!(take(&stand, event("1", "C1", "U1", &text)).await, Some(true));
    assert!(written(&stand).is_empty());
    assert!(send_code(&stand, &code, "U2", "D2").is_err(), "spent");
    assert_eq!(take(&stand, event("2", "C1", "U1", "link these")).await, Some(true));
    assert_eq!(written(&stand).len(), 1);
}

#[tokio::test]
async fn an_excluded_person_holds_the_slack_account_no_longer() {
    let stand = anna();
    stand.people.add("anna", false, false);
    stand.people.add("bob", true, false);
    let code = code_for(&stand, "bob").await;
    let text = format!("link {code}");
    assert_eq!(take(&stand, event("1", "D1", "U1", &text)).await, Some(true));
    assert!(!state_of(&stand).links.contains_key("anna"));
    assert_eq!(state_of(&stand).pending["bob"].slack_id, "U1");
}

#[tokio::test]
async fn the_files_of_a_message_are_lines_of_the_letter_and_one_not_taken_is_told() {
    let stand = anna();
    stand
        .people
        .can_reach("anna", reach_of(&[("mira", "Mira")], Some("mira")));
    let mut came = event("1", "D1", "U1", "look");
    came["message"]["files"] = json!([{ "name": "a.txt", "data_b64": "eno=", "mime": "text/plain" }]);
    assert_eq!(take(&stand, came).await, Some(true));
    let id = format!("{:032x}", 1);
    let text = format!("look\n[[hh-file:{id}:3:text/plain:a.txt]]");
    assert_eq!(written(&stand)[0].1["text"], json!(text));
    assert_eq!(lock(&stand.files)[0]["thread"], "direct:mira");
}

#[tokio::test]
async fn a_reaction_goes_to_the_agent_of_its_line_and_one_taken_away_says_nothing() {
    let stand = anna();
    lock(&stand.inbox.letters).push(super::feed::letter(1, "mira", "anna", "done"));
    let _ = stand.engine.change(|s| {
        s.links.get_mut("anna").unwrap().after = Some(0);
    });
    let _ = stand.engine.configure().await;
    stand.engine.carry().await;
    assert_eq!(stand.fake.sends().len(), 1);
    // The core names the place of the line it sent.
    let mut came = event("reaction:1", "D1", "U1", "");
    came["address"]["ts"] = json!("1700000100.000000");
    came["message"] = json!({ "author": "U1", "reaction": { "emoji": "+1::skin-tone-2" } });
    assert_eq!(take(&stand, came.clone()).await, Some(true));
    assert_eq!(written(&stand)[0].1["text"], "👍 «done»");
    assert_eq!(written(&stand)[0].1["reaction"], true);
    assert_eq!(written(&stand)[0].1["to"], json!(["mira"]));
    came["message"]["kind"] = json!("reaction_removed");
    assert_eq!(take(&stand, came).await, Some(true));
    assert_eq!(written(&stand)[1].1["text"], "removed: 👍 «done»");
    let mut edited = event("D1:1700000100.000000:1", "D1", "U1", "at <https://ten.io> now");
    edited["message"]["slack"] = json!({ "edited": true });
    assert_eq!(take(&stand, edited).await, Some(true));
    assert_eq!(written(&stand)[2].1["text"], "changed: at https://ten.io now");
}

#[tokio::test]
async fn an_event_of_another_workspace_is_refused() {
    let stand = anna();
    let mut came = event("1", "D1", "U1", "hi");
    came["connection_id"] = json!("slack-T2");
    assert_eq!(take(&stand, came).await, Some(false));
}

#[tokio::test]
async fn a_link_follows_the_direct_channel_of_another_app() {
    let stand = anna();
    assert_eq!(take(&stand, event("1", "D7", "U1", "hi")).await, Some(true));
    let link = state_of(&stand).links["anna"].clone();
    assert_eq!(link.dm, "D7");
    assert!(link.threads.is_empty());
}

#[tokio::test]
async fn an_event_with_no_app_connected_is_not_given_again() {
    let stand = Stand::new();
    assert_eq!(take(&stand, event("1", "D1", "U1", "hi")).await, Some(false));
}

#[tokio::test]
async fn a_connection_the_core_cannot_serve_is_not_called_running() {
    let stand = anna();
    *lock(&stand.fake.health) = Some("unsupported");
    let _ = stand.engine.look_once().await;
    assert_eq!(stand.engine.status(), "slack_unreachable");
}

#[tokio::test]
async fn a_reaction_quotes_a_persons_line_and_the_second_part_of_a_long_one() {
    let stand = anna();
    lock(&stand.inbox.letters).push(super::feed::letter(1, "mira", "anna", "done"));
    let _ = stand.engine.change(|s| {
        s.links.get_mut("anna").unwrap().after = Some(0);
    });
    let _ = stand.engine.configure().await;
    stand.engine.carry().await;
    let mine = event("1", "D1", "U1", "do @Anna it");
    let on = mine["address"]["ts"].clone();
    assert_eq!(take(&stand, mine).await, Some(true));
    for (id, ts) in [
        ("reaction:1", on),
        ("reaction:2", json!("1700000200.000000")),
    ] {
        let mut came = event(id, "D1", "U1", "");
        came["address"]["ts"] = ts;
        came["message"] = json!({ "author": "U1", "reaction": { "emoji": "+1" } });
        assert_eq!(take(&stand, came).await, Some(true));
    }
    assert_eq!(written(&stand)[1].1["text"], "👍 «do @\u{2060}Anna it»");
    assert_eq!(written(&stand)[2].1["text"], "👍 «done»");
}

#[tokio::test]
async fn a_link_arrives_as_the_person_typed_it() {
    let stand = anna();
    let said = "see <https://example.com|https://example.com> and <https://a.example/?x=1&amp;y=2>, \
                <http://example.org|example.org>, <mailto:a@example.com|a@example.com>, \
                <https://example.com/doc|the doc>, a &lt; b &lt;x|y&gt; <@U5>";
    assert_eq!(take(&stand, event("1", "D1", "U1", said)).await, Some(true));
    assert_eq!(
        written(&stand)[0].1["text"],
        "see https://example.com and https://a.example/?x=1&y=2, example.org, a@example.com, \
         the doc (https://example.com/doc), a < b <x|y> <@U5>"
    );
}

#[tokio::test]
async fn a_corrected_link_code_still_asks_to_be_linked() {
    let stand = anna();
    stand.people.add("bob", true, false);
    let code = code_for(&stand, "bob").await;
    let mut edited = event("1", "D2", "U2", &format!("link {code}"));
    edited["message"]["slack"] = json!({ "edited": true });
    assert_eq!(take(&stand, edited).await, Some(true));
    assert_eq!(state_of(&stand).pending["bob"].dm, "D2");
    assert!(written(&stand).is_empty());
}

#[tokio::test]
async fn a_direct_reaction_reaches_the_lines_agent_without_an_orchestrator_and_checks_rights() {
    let stand = Stand::new();
    stand.connect_app();
    stand.link("anna", "U1", "D1", false);
    stand.consent(true);
    stand.people.agent("leo", "Leo");
    stand.people.may_reach("anna", "leo", Some(true));
    stand
        .people
        .can_reach("anna", reach_of(&[("leo", "Leo")], None));
    let mut reply = super::feed::letter(1, "leo", "anna", "done");
    reply["from"]["kind"] = json!("agent");
    lock(&stand.inbox.letters).push(reply);
    let _ = stand.engine.change(|s| {
        s.links.get_mut("anna").unwrap().after = Some(0);
    });
    let _ = stand.engine.configure().await;
    stand.engine.carry().await;
    assert_eq!(stand.fake.sends().len(), 1);
    let mut came = event("reaction:1", "D1", "U1", "");
    came["address"]["ts"] = json!("1700000100.000000");
    came["message"] = json!({ "author": "U1", "reaction": { "emoji": "+1" } });
    assert_eq!(take(&stand, came).await, Some(true));
    assert_eq!(written(&stand).len(), 1);
    assert_eq!(written(&stand)[0].1["to"], json!(["leo"]));
    assert_eq!(written(&stand)[0].1["reaction"], true);
    let sent = said(&stand).len();
    stand.people.may_reach("anna", "leo", Some(false));
    let mut denied = event("reaction:2", "D1", "U1", "");
    denied["address"]["ts"] = json!("1700000100.000000");
    denied["message"] = json!({ "author": "U1", "reaction": { "emoji": "+1" } });
    assert_eq!(take(&stand, denied).await, Some(false));
    assert_eq!(written(&stand).len(), 1);
    assert_eq!(said(&stand).len(), sent);
}
