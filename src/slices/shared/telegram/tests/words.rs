//! What the bot says on its own, and what a group of Telegram is to the ship.

use super::talk::event;
use super::*;

fn sent(w: &World) -> Vec<Value> {
    w.core.asked("channel.send")
}

fn words(lang: &str, key: &str) -> String {
    app_platform::ports::linking::notice_text(key, lang, "Telegram")
}

/// The chat takes every letter and lists `said`; its groups are the lounge and a department.
fn chat(w: &World, said: Vec<Value>) -> Arc<Mutex<Vec<Value>>> {
    let written = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&written);
    w.company.respond(move |_, sub, body| {
        if sub == "send" {
            kept.lock().unwrap().push(body.clone().unwrap());
            return Ok((201, json!({})));
        }
        if sub == "groups" {
            let groups = json!([{"id": "crew", "name": "Crew lounge"}, {"id": "eng", "name": "Dept eng"}]);
            return Ok((200, json!({"groups": groups})));
        }
        let of = sub.strip_prefix("letters?with=");
        let letters: Vec<&Value> = said.iter().filter(|l| {
            of.is_some_and(|of| of.starts_with(&format!("{}&", l["to"][0].as_str().unwrap())))
                && sub.split_once("after=").is_none_or(|(_, at)| {
                    l["at"].as_u64() > at.parse().ok()
                })
        }).collect();
        Ok((200, json!({"letters": letters, "more": false})))
    });
    written
}

/// A message of a supergroup, in the topic `thread` or in General.
fn in_group(id: &str, from: i64, thread: Option<i64>, text: &str) -> Value {
    let mut said = event(id, from, "", text);
    said["address"] = json!({"chat_id": -100, "message_id": 5});
    if let Some(thread) = thread {
        said["address"]["message_thread_id"] = json!(thread);
    }
    said["message"]["telegram"]["chat"] = json!({"id": -100, "type": "supergroup", "title": "Ship"});
    said
}

/// The bot was put into the supergroup `-100` by this account.
fn added_by(from: i64) -> Value {
    let mut said = in_group("m1", from, None, "");
    said["message"]["telegram"]["kind"] = json!("my_chat_member");
    said["message"]["telegram"]["old_chat_member"] = json!({"status": "left"});
    said["message"]["telegram"]["new_chat_member"] = json!({"status": "member"});
    said
}

fn take_press(id: &str, from: i64) -> Value {
    let mut said = event(id, from, "", "");
    said["message"]["telegram"]["kind"] = json!("callback_query");
    said["message"]["telegram"]["data"] = json!("take:-100");
    said
}

#[tokio::test]
async fn a_stranger_is_answered_once_in_each_chat_and_nothing_of_theirs_goes_further() {
    let w = world();
    let written = chat(&w, vec![]);
    assert_eq!(w.engine.take(&event("1", 700, "x", "let me in")).await, Some(false));
    assert_eq!(w.engine.take(&event("2", 700, "x", "/start")).await, Some(false));
    assert!(written.lock().unwrap().is_empty());
    let sent = sent(&w);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0]["agent_id"], "telegram");
    assert_eq!(sent[0]["address"], json!({"chat_id": 700}));
    assert_eq!(sent[0]["message"]["text"], words("ru", "not_linked"));
}

#[tokio::test]
async fn start_is_greeted_and_the_captain_without_a_group_gets_the_button_that_adds_the_bot() {
    let w = world();
    let written = chat(&w, vec![]);
    w.link("cap", 1);
    w.link("eve", 501);
    assert_eq!(w.engine.take(&event("1", 1, "", "/start")).await, Some(true));
    assert_eq!(w.engine.take(&event("2", 501, "", "/start ship")).await, Some(true));
    assert!(written.lock().unwrap().is_empty());
    let sent = sent(&w);
    assert_eq!(sent[0]["message"]["text"], words("ru", "greeting_group"));
    assert_eq!(
        sent[0]["message"]["telegram"]["buttons"][0][0]["url"],
        "https://t.me/hornbot?startgroup=ship&admin=manage_topics+restrict_members"
    );
    assert_eq!(sent[1]["message"], json!({"text": words("ru", "greeting")}));
}

#[tokio::test]
async fn the_greeting_comes_after_the_topics_of_a_person_just_met() {
    let w = world();
    chat(&w, vec![]);
    w.nick("eve", "eve_a");
    assert_eq!(w.engine.take(&event("1", 501, "eve_a", "/start")).await, Some(true));
    let asked: Vec<&str> = w.core.asked.lock().unwrap().iter().map(|(op, _)| *op).collect();
    assert_eq!(asked.last(), Some(&"channel.send"));
    assert!(!w.bot.of("create_forum_topic").is_empty());
}

#[tokio::test]
async fn whom_nobody_answers_is_told_what_to_do_in_their_language() {
    let w = world();
    chat(&w, vec![]);
    w.link("eve", 501);
    *w.dir.orchestrator.lock().unwrap() = None;
    assert_eq!(w.engine.take(&event("1", 501, "", "anybody?")).await, Some(false));
    assert_eq!(sent(&w)[0]["message"]["text"], words("ru", "pick_agent"));
}

#[tokio::test]
async fn a_group_somebody_else_brought_the_bot_into_is_the_captains_only_by_their_press() {
    let w = world();
    chat(&w, vec![]);
    w.link("cap", 1);
    w.link("eve", 501);
    assert_eq!(w.engine.take(&added_by(501)).await, Some(true));
    w.engine.keep_up().await;
    w.clock.fetch_add(60_000, Ordering::SeqCst);
    w.engine.keep_up().await;
    let asked = sent(&w);
    assert_eq!(asked.len(), 1, "asked once: {asked:?}");
    assert_eq!(asked[0]["address"], json!({"chat_id": 1}));
    assert_eq!(asked[0]["message"]["telegram"]["buttons"][0][0]["callback_data"], "take:-100");
    assert!(w.state().groups["-100"].topics.is_empty());
    assert_eq!(w.engine.take(&take_press("2", 501)).await, Some(true));
    assert_eq!(w.state().groups["-100"].added_by, Some(501));
    assert_eq!(w.engine.take(&take_press("3", 1)).await, Some(true));
    assert_eq!(w.state().groups["-100"].added_by, Some(1));
    assert_eq!(sent(&w)[1]["message"]["text"], words("ru", "group_taken"));
    w.engine.keep_up().await;
    assert_eq!(w.state().groups["-100"].topics.len(), 2);
}

#[tokio::test]
async fn a_captain_who_brought_the_bot_themselves_is_not_asked() {
    let w = world();
    chat(&w, vec![]);
    w.link("cap", 1);
    assert_eq!(w.engine.take(&added_by(1)).await, Some(true));
    w.engine.keep_up().await;
    assert!(sent(&w).is_empty());
    assert_eq!(w.state().groups["-100"].topics.len(), 2);
}

#[tokio::test]
async fn each_topic_of_the_supergroup_is_its_own_conversation_and_general_is_the_lounge() {
    let w = world();
    let written = chat(&w, vec![]);
    w.link("eve", 501);
    w.group(-100, "group:eng", &[501]);
    w.engine
        .change(|s| {
            let group = s.groups.get_mut("-100").unwrap();
            group.topics.entry("group:crew".into()).or_default().thread_id = Some(1);
        })
        .unwrap();
    assert_eq!(w.engine.take(&in_group("1", 501, Some(77), "to eng")).await, Some(true));
    assert_eq!(w.engine.take(&in_group("2", 501, None, "to all")).await, Some(true));
    assert_eq!(w.engine.take(&in_group("3", 501, Some(5), "elsewhere")).await, Some(true));
    let to: Vec<(Value, Value)> = written
        .lock()
        .unwrap()
        .iter()
        .map(|l| (l["to"].clone(), l["via"].clone()))
        .collect();
    let via = json!("telegram");
    assert_eq!(to, [(json!(["group:eng"]), via.clone()), (json!(["group:crew"]), via)]);
}

#[tokio::test]
async fn the_lounge_starts_empty_and_a_department_brings_its_last_lines() {
    let w = world();
    let line = |at: u64, to: &str, from: &str, text: &str| {
        json!({"id": format!("L{at}"), "from": {"kind": "agent", "id": from, "name": "Ada"},
               "to": [to], "text": text, "at": at})
    };
    let mut from_telegram = line(3, "group:eng", "ada", "came from there");
    from_telegram["via"] = json!("telegram");
    chat(
        &w,
        vec![line(1, "group:crew", "ada", "old talk"), line(2, "group:eng", "ada", "answer"), from_telegram],
    );
    a_supergroup_of_the_owner(&w);
    w.engine.keep_up().await;
    w.engine.carry().await;
    w.engine.carry().await;
    let sent = sent(&w);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0]["message"], json!({"text": "answer", "telegram": {"name": "Ada"}}));
    assert_eq!(sent[0]["outgoing_id"], "telegram-999-2--100-103");
    assert!(sent[0]["address"]["message_thread_id"].is_i64());
    let topics = &w.state().groups["-100"].topics;
    assert_eq!((topics["group:crew"].after, topics["group:eng"].after), (Some(1), Some(3)));
}

#[tokio::test]
async fn the_line_of_a_removed_agent_goes_to_the_topic_and_does_not_hold_the_next_one() {
    let w = world();
    let line = |at: u64, from: &str| {
        json!({"from": {"kind": "agent", "id": from, "name": from}, "to": ["group:eng"],
               "text": format!("line {at}"), "at": at})
    };
    chat(&w, vec![line(1, "gone"), line(2, "ada")]);
    w.link("cap", 1);
    w.group(-100, "group:eng", &[1]);
    w.engine.carry().await;
    let sent = sent(&w);
    let under: Vec<(&Value, &Value)> = sent
        .iter()
        .map(|s| (&s["agent_id"], &s["message"]["text"]))
        .collect();
    let ship = json!("telegram");
    assert_eq!(
        under,
        [(&ship, &json!("line 1")), (&ship, &json!("line 2"))]
    );
    assert_eq!(w.state().groups["-100"].topics["group:eng"].after, Some(2));
}
