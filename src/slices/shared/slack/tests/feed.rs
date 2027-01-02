//! The way out: what is written in the ship's chat goes to Slack, and what the core is told to listen to.

use super::stand::*;
use serde_json::{Value, json};
use std::sync::atomic::Ordering;

pub fn letter(at: u64, from: &str, to: &str, text: &str) -> Value {
    let kind = if from == "mira" { "agent" } else { "person" };
    let name = if from == "mira" { "Mira" } else { from };
    let at = START + at;
    json!({ "id": format!("l{at}"), "from": { "kind": kind, "id": from, "name": name }, "to": [to],
        "text": text, "at": at })
}

/// What was sent: (channel, thread, text).
fn sent(stand: &Stand) -> Vec<(String, String, String)> {
    let field = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let sends = stand.fake.sends();
    let line = |s: &Value| {
        let address = &s["address"];
        (
            field(&address["channel"]),
            field(&address["thread_ts"]),
            field(&s["message"]["text"]),
        )
    };
    sends.iter().map(line).collect()
}

fn triple(a: &str, b: &str, c: &str) -> (String, String, String) {
    (a.into(), b.into(), c.into())
}

async fn anna() -> Stand {
    let stand = Stand::new();
    stand.anna_with_mira();
    stand.consent(true);
    stand.engine.configure().await.unwrap();
    stand
}

#[tokio::test]
async fn what_was_said_in_the_app_goes_to_the_thread_of_the_agent_once() {
    let stand = anna().await;
    let mut from_slack = letter(3, "anna", "mira", "from slack");
    from_slack["via"] = json!("slack");
    lock(&stand.inbox.letters).extend([
        letter(1, "anna", "mira", "do it"),
        letter(2, "mira", "anna", "<!channel> done"),
        from_slack,
        letter(4, "anna", "group:ops", "to all"),
    ]);
    stand.engine.carry().await;
    stand.engine.carry().await;
    let expected = [
        triple("D1", ROOT, "anna: do it"),
        // In the agent's own thread its words are not signed; the core makes markup into text.
        triple("D1", ROOT, "<!channel> done"),
    ];
    assert_eq!(sent(&stand), expected);
    assert_eq!(state_of(&stand).links["anna"].after, Some(START + 4));
}

#[tokio::test]
async fn a_plan_reaches_slack_below_the_words_that_come_with_it() {
    let stand = anna().await;
    let mut plan = letter(1, "mira", "anna", "Here is how.");
    plan["below"] = json!("Shop\nIt sells");
    lock(&stand.inbox.letters).push(plan);
    stand.engine.carry().await;
    assert_eq!(
        sent(&stand),
        [triple("D1", ROOT, "Here is how.\n\nShop\nIt sells")]
    );
}

#[tokio::test]
async fn without_a_thread_the_agent_is_named_and_the_persons_own_words_stay() {
    let stand = anna().await;
    let _ = stand.engine.change(|s| s.links.get_mut("anna").unwrap().threads.clear());
    lock(&stand.inbox.letters).extend([
        letter(1, "anna", "mira", "do it"),
        letter(2, "mira", "anna", "done"),
    ]);
    stand.engine.carry().await;
    assert_eq!(sent(&stand), [triple("D1", "", "Mira: done")]);
}

#[tokio::test]
async fn a_line_with_files_goes_with_its_words_over_the_first_file() {
    let stand = anna().await;
    let id = "0".repeat(32);
    let text = format!("here\n[[hh-file:{id}:3:text/plain:a.txt]]");
    lock(&stand.inbox.letters).push(letter(1, "mira", "anna", &text));
    stand.engine.carry().await;
    let sends = stand.fake.sends();
    assert_eq!(sends.len(), 1);
    assert_eq!(sends[0]["message"]["text"], "here");
    assert_eq!(sends[0]["message"]["files"][0]["name"], "a.txt");
}

#[tokio::test]
async fn a_department_brings_its_last_six_lines_and_the_lounge_starts_empty() {
    let stand = anna().await;
    stand.fake.set("members", Ok(json!({ "members": ["U0BOT", "U1"] })));
    stand.people.may_join("anna", "group:ops", Some(true));
    stand.people.may_join("anna", "group:crew", Some(true));
    let _ = stand.engine.change(|s| {
        for (id, conversation) in [("C1", "group:ops"), ("C2", "group:crew")] {
            let channel = s.channels.entry(id.into()).or_default();
            channel.conversation = Some(conversation.into());
        }
    });
    stand.engine.admitted("C1", ["U1".to_owned()].into());
    stand.engine.admitted("C2", ["U1".to_owned()].into());
    let _ = stand.engine.change(|s| s.links.get_mut("anna").unwrap().after = Some(START + 9));
    for at in 1..=8 {
        lock(&stand.inbox.letters).push(letter(at, "mira", "group:ops", &format!("{at}")));
    }
    lock(&stand.inbox.letters).push(letter(9, "mira", "group:crew", "old talk"));
    stand.engine.carry().await;
    let texts: Vec<String> = sent(&stand).into_iter().map(|s| s.2).collect();
    assert_eq!(texts, ["Mira: 3", "Mira: 4", "Mira: 5", "Mira: 6", "Mira: 7", "Mira: 8"]);
    lock(&stand.inbox.letters).push(letter(10, "mira", "group:crew", "new talk"));
    stand.engine.carry().await;
    assert_eq!(sent(&stand)[6], triple("C2", "", "Mira: new talk"));
}

#[tokio::test]
async fn a_right_lost_before_the_send_holds_the_line_back() {
    let stand = anna().await;
    stand.people.may_reach("anna", "mira", Some(false));
    lock(&stand.inbox.letters).push(letter(1, "mira", "anna", "secret"));
    stand.engine.carry().await;
    assert!(stand.fake.sends().is_empty());
}

#[tokio::test]
async fn the_connection_listens_to_the_channels_every_thread_and_what_linked_people_react_to() {
    let stand = anna().await;
    let _ = stand.engine.change(|s| {
        for n in 0..300 {
            let link = s.links.get_mut("anna").unwrap();
            link.threads.insert(format!("a{n}"), format!("1.{n:06}"));
        }
        let channel = s.channels.entry("C1".into()).or_default();
        channel.conversation = Some("group:ops".into());
    });
    stand.engine.configure().await.unwrap();
    stand.engine.configure().await.unwrap();
    let connects = stand.fake.connects();
    assert_eq!(connects.len(), 2, "only what changed is given again");
    assert!(connects[1]["revision"].as_u64() > connects[0]["revision"].as_u64());
    let config = &connects[1]["config"];
    assert_eq!(connects[1]["connection_id"], "slack-T1-U0BOT");
    assert_eq!(connects[1]["adapter"], "channel-slack");
    assert_eq!(config["channels"], json!(["C1"]));
    assert_eq!(config["direct_messages"], true);
    assert_eq!(config["reaction_users"], json!(["U1"]));
    assert_eq!(config["threads"].as_array().map(Vec::len), Some(301));
    assert_eq!(config["bot_token"], TOKEN);
}

#[tokio::test]
async fn a_token_without_the_right_to_send_files_is_told_to_the_owner() {
    let stand = Stand::new();
    stand.fake.set(
        "auth_test",
        Ok(json!({ "team_id": "T1", "user_id": "U0BOT", "scopes": ["chat:write"] })),
    );
    let (code, _) = call(&stand, "PUT", "/app", json!({ "token": TOKEN }), captain()).await;
    assert_eq!(code, 200);
    let (_, shown) = call(&stand, "GET", "/", Value::Null, captain()).await;
    assert_eq!(shown["admin"]["noFiles"], true);
}

#[tokio::test]
async fn another_workspace_takes_the_former_connection_off_the_core() {
    let stand = anna().await;
    assert_eq!(stand.fake.connections(), ["slack-T1-U0BOT"]);
    stand.fake.set("auth_test", Ok(json!({ "team_id": "T2", "user_id": "U0BOT" })));
    let (code, _) = call(&stand, "PUT", "/app", json!({ "token": TOKEN }), captain()).await;
    assert_eq!(code, 200);
    assert!(stand.fake.connections().is_empty());
    let (code, _) = call(&stand, "DELETE", "/app", Value::Null, captain()).await;
    assert_eq!(code, 200);
}

/// Anna's channel C1 of `ops`, with one line to carry.
async fn ops_with_a_line(text: &str) -> Stand {
    let stand = anna().await;
    stand.people.may_join("anna", "group:ops", Some(true));
    let _ = stand.engine.change(|s| {
        let channel = s.channels.entry("C1".into()).or_default();
        channel.conversation = Some("group:ops".into());
        channel.after = Some(0);
        s.links.get_mut("anna").unwrap().after = Some(START + 9);
    });
    stand.engine.admitted("C1", ["U1".to_owned()].into());
    lock(&stand.inbox.letters).push(letter(1, "mira", "group:ops", text));
    stand
}

#[tokio::test]
async fn who_was_added_by_hand_leaves_before_the_channel_is_shown_more() {
    let stand = ops_with_a_line("secret").await;
    stand.fake.set("members", Ok(json!({ "members": ["U0BOT", "U1", "U9"] })));
    stand.fake.set("kick", Err(super::super::manage::SlackError::unreachable()));
    stand.engine.carry().await;
    assert!(stand.fake.sends().is_empty(), "not while the stranger is there");
    stand.fake.set("kick", Ok(json!({})));
    stand.engine.carry().await;
    assert_eq!(stand.fake.calls().last().unwrap().1["user"], "U9");
    assert_eq!(stand.fake.sends().len(), 1);
    // Nothing to carry, nothing asked.
    let asked = stand.fake.count("members");
    stand.engine.carry().await;
    assert_eq!(stand.fake.count("members"), asked);
}

#[tokio::test]
async fn without_the_right_to_send_files_their_names_go_as_words() {
    let id = "0".repeat(32);
    let stand = ops_with_a_line(&format!("here\n[[hh-file:{id}:3:text/plain:a.txt]]")).await;
    stand.fake.set("members", Ok(json!({ "members": ["U0BOT", "U1"] })));
    let _ = stand.engine.change(|s| s.app.as_mut().unwrap().no_files = true);
    stand.engine.carry().await;
    let message = &stand.fake.sends()[0]["message"];
    assert_eq!(message, &json!({ "text": "Mira: here\na.txt" }));
}

#[tokio::test]
async fn without_the_right_to_read_reactions_nobody_is_named_for_them() {
    let stand = anna().await;
    let _ = stand.engine.change(|s| s.app.as_mut().unwrap().no_reactions = true);
    stand.engine.configure().await.unwrap();
    assert_eq!(stand.fake.connects().last().unwrap()["config"]["reaction_users"], json!([]));
}

#[tokio::test]
async fn another_app_of_the_workspace_is_another_connection() {
    let stand = anna().await;
    stand.fake.set("auth_test", Ok(json!({ "team_id": "T1", "user_id": "U0NEW" })));
    let (code, _) = call(&stand, "PUT", "/app", json!({ "token": TOKEN }), captain()).await;
    assert_eq!(code, 200);
    assert!(stand.fake.connections().is_empty(), "the former one is taken off");
    stand.engine.configure().await.expect("the new app connects");
    assert_eq!(stand.fake.connections(), ["slack-T1-U0NEW"]);
}

#[tokio::test]
async fn what_was_written_while_nothing_was_connected_is_not_raised() {
    let stand = anna().await;
    let (code, _) = call(&stand, "DELETE", "/app", Value::Null, captain()).await;
    assert_eq!(code, 200);
    stand.advance(1_000);
    stand.fake.set("auth_test", auth_ok());
    let (code, _) = call(&stand, "PUT", "/app", json!({ "token": TOKEN }), captain()).await;
    assert_eq!(code, 200);
    assert_eq!(state_of(&stand).links["anna"].after, Some(START + 1_000));
}

#[tokio::test]
async fn nothing_is_given_to_the_core_while_the_app_is_taken_off() {
    let stand = anna().await;
    let engine = stand.engine.clone();
    let held = std::sync::Arc::new(std::sync::Mutex::new(None));
    let seen = held.clone();
    stand.fake.on_call(move |what| {
        if what == "disconnect" {
            *lock(&seen) = Some(engine.given.try_lock().is_err());
        }
    });
    let (code, _) = call(&stand, "DELETE", "/app", Value::Null, captain()).await;
    assert_eq!(code, 200);
    assert_eq!(*lock(&held), Some(true));
}

#[tokio::test]
async fn a_look_that_waited_for_the_app_to_go_gives_the_core_nothing() {
    let stand = anna().await;
    let connects = stand.fake.connects().len();
    let mut given = stand.engine.given.lock().await;
    let gone = async {
        stand.engine.change(|s| s.app = None).unwrap();
        *given = None;
        drop(given);
    };
    let (look, ()) = tokio::join!(biased; stand.engine.configure(), gone);
    look.unwrap();
    assert_eq!(stand.fake.connects().len(), connects);
}

#[tokio::test]
async fn an_emoji_of_an_agent_is_put_on_the_line_of_slack_it_answers() {
    let stand = anna().await;
    let written = ("l-person", "ready?");
    stand.engine.remember_written("D1", "1700000000.000100", "mira", written);
    let mut reaction = letter(1, "mira", "anna", "👍");
    reaction["on"] = json!("l-person");
    reaction["reaction"] = json!(true);
    lock(&stand.inbox.letters).push(reaction);
    stand.engine.carry().await;
    let sends = stand.fake.sends();
    let last = sends.last().unwrap();
    assert_eq!(last["address"]["ts"], "1700000000.000100");
    assert_eq!(last["message"], json!({"reaction": {"emoji": "👍"}}));
}

#[tokio::test]
async fn an_emoji_slack_refuses_as_a_reaction_goes_as_a_line() {
    let stand = anna().await;
    stand.engine.remember_written("D1", "1700000000.000100", "mira", ("l-person", "ready?"));
    let mut reaction = letter(1, "mira", "anna", "👍");
    reaction["on"] = json!("l-person");
    reaction["reaction"] = json!(true);
    lock(&stand.inbox.letters).push(reaction);
    stand.engine.carry().await;
    let first = stand.fake.sends()[0].clone();
    stand.fake.sending.store(true, Ordering::Relaxed);
    stand.engine.carry().await;
    stand.fake.sending.store(false, Ordering::Relaxed);
    lock(&stand.fake.refused).push(first["outgoing_id"].clone());
    stand.engine.carry().await;
    // The same letter again, as after a restart that lost the place. The fake keeps each key once, as the core does.
    let _ = stand.engine.change(|s| s.links.get_mut("anna").unwrap().after = None);
    stand.engine.carry().await;
    stand.engine.carry().await;
    let sends = stand.fake.sends();
    assert_eq!(sends.len(), 2, "{sends:?}");
    let line = format!("{}-line", first["outgoing_id"].as_str().unwrap());
    assert_eq!(sends[1]["outgoing_id"], line);
    assert_eq!(sends[1]["message"]["text"], "👍");
}

#[tokio::test]
async fn a_channel_that_refuses_a_line_as_archived_is_blocked() {
    let stand = ops_with_a_line("plan").await;
    stand.fake.set("members", Ok(json!({ "members": ["U0BOT", "U1"] })));
    stand.engine.carry().await;
    let first = stand.fake.sends()[0].clone();
    lock(&stand.fake.refused).push(first["outgoing_id"].clone());
    *lock(&stand.fake.why) = Some("is_archived");
    stand.engine.carry().await;
    let blocked = stand.engine.read(|s| s.channels["C1"].blocked.clone());
    assert_eq!(blocked, Ok(Some("is_archived".to_owned())));
}

#[tokio::test]
async fn the_lounge_made_anew_goes_on_from_where_the_archived_channel_stood() {
    let stand = anna().await;
    stand.fake.set("members", Ok(json!({ "members": ["U0BOT", "U1"] })));
    lock(&stand.people.groups).push(("group:crew".into(), "Crew".into()));
    stand.people.may_join("anna", "group:crew", Some(true));
    let _ = stand.engine.change(|s| {
        let channel = s.channels.entry("C1".into()).or_default();
        channel.conversation = Some("group:crew".into());
        channel.after = Some(START);
    });
    stand.engine.admitted("C1", ["U1".to_owned()].into());
    lock(&stand.inbox.letters).push(letter(1, "mira", "group:crew", "refused"));
    stand.engine.carry().await;
    let first = stand.fake.sends()[0].clone();
    lock(&stand.fake.refused).push(first["outgoing_id"].clone());
    *lock(&stand.fake.why) = Some("is_archived");
    stand.engine.carry().await;
    lock(&stand.inbox.letters).push(letter(2, "mira", "group:crew", "written since"));
    stand.fake.set("create_private_channel", Ok(json!({ "channel": "C2" })));
    stand.advance(61_000);
    let _ = stand.engine.look_once().await;
    stand.engine.carry().await;
    let new: Vec<String> = sent(&stand)
        .into_iter()
        .filter(|s| s.0 == "C2")
        .map(|s| s.2)
        .collect();
    assert_eq!(new, ["Mira: written since"]);
}

/// On a clock that moves only when nothing else does: what waits for the chat's news takes no time, what looks every
/// so often takes what is left to its next look.
#[tokio::test(start_paused = true)]
async fn what_is_said_goes_out_the_moment_the_chat_tells_of_it() {
    let stand = anna().await;
    let worker = tokio::spawn(stand.engine.clone().follow());
    tokio::time::sleep(std::time::Duration::from_millis(30_137)).await;
    let told = tokio::time::Instant::now();
    lock(&stand.inbox.letters).push(letter(1, "mira", "anna", "done"));
    stand.inbox.news.send_modify(|n| *n += 1);
    while sent(&stand).is_empty() {
        tokio::time::sleep(std::time::Duration::from_millis(1)).await;
    }
    assert!(
        told.elapsed() <= std::time::Duration::from_millis(1),
        "{:?}",
        told.elapsed()
    );
    worker.abort();
}

#[tokio::test]
async fn nothing_waits_for_a_person_who_has_left_the_project() {
    let stand = anna().await;
    lock(&stand.inbox.letters).push(letter(1, "mira", "anna", "done"));
    stand.people.add("anna", false, false);
    assert!(!stand.engine.carry().await);
    assert!(sent(&stand).is_empty());
}
