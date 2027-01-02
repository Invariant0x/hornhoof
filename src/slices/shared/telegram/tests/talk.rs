//! A person's private talk with an agent: from an event of the core to one letter.

use super::*;

/// The event of a private message as the core's adapter gives it.
pub(super) fn event(id: &str, from: i64, username: &str, text: &str) -> Value {
    json!({
        "connection_id": "telegram-999",
        "event_id": id,
        "address": { "chat_id": from, "message_id": 5 },
        "message": {
            "author": from.to_string(),
            "text": text,
            "files": [],
            "telegram": {
                "kind": "text",
                "chat": { "id": from, "type": "private" },
                "author": { "id": from, "username": username, "language_code": "ru" },
            },
        },
    })
}

/// The letters the chat was asked to write, which it takes.
fn letters(w: &World) -> Arc<Mutex<Vec<Value>>> {
    let sent = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&sent);
    w.company.respond(move |_, sub, body| {
        // «Start» makes the person's topics, and asks which groups they see.
        if sub == "groups" {
            return Ok((200, json!({"groups": []})));
        }
        assert_eq!(sub, "send");
        kept.lock().unwrap().push(body.clone().unwrap());
        Ok((201, json!({})))
    });
    sent
}

#[tokio::test]
async fn a_private_message_of_a_linked_person_is_one_letter_to_their_agent() {
    let w = world();
    let sent = letters(&w);
    w.nick("eve", "Eve_A".to_lowercase().as_str());
    let said = event("41", 501, "Eve_A", "hello");
    assert_eq!(w.engine.take(&said).await, Some(true));
    assert_eq!(w.engine.take(&said).await, Some(true));
    let letter = json!({"id": "telegram-999-41", "to": ["mira"], "text": "hello", "via": "telegram", "reaction": false});
    // Told twice under one id: the chat keeps one.
    assert_eq!(*sent.lock().unwrap(), [letter.clone(), letter]);
    assert_eq!(w.state().links["eve"].telegram_id, 501);
    assert_eq!(w.state().links["eve"].lang, "ru");
}

#[tokio::test]
async fn a_message_in_the_topic_of_an_agent_goes_to_that_agent() {
    let w = world();
    let sent = letters(&w);
    w.link("eve", 501);
    w.engine
        .change(|s| s.links.get_mut("eve").unwrap().topics.insert("ada".into(), 9))
        .unwrap();
    let mut said = event("1", 501, "", "to Ada");
    said["address"]["message_thread_id"] = json!(9);
    assert_eq!(w.engine.take(&said).await, Some(true));
    assert_eq!(sent.lock().unwrap()[0]["to"], json!(["ada"]));
}

#[tokio::test]
async fn nothing_of_a_strangers_message_is_kept() {
    let w = world();
    let sent = letters(&w);
    let said = event("1", 700, "nobody", "let me in");
    assert_eq!(w.engine.take(&said).await, Some(false));
    assert!(sent.lock().unwrap().is_empty());
    assert!(w.state().links.is_empty());
}

#[tokio::test]
async fn when_the_company_cannot_answer_a_message_waits_and_is_neither_lost_nor_delivered() {
    let w = world();
    w.link("eve", 501);
    let said = event("1", 501, "", "hello");
    w.dir.no_person.store(true, Ordering::SeqCst);
    assert_eq!(w.engine.take(&said).await, None);
    w.dir.no_person.store(false, Ordering::SeqCst);
    for unanswered in [Ok((503, Value::Null)), Err(())] {
        w.company.respond(move |_, _, _| unanswered.clone());
        assert_eq!(w.engine.take(&said).await, None);
    }
}

#[tokio::test]
async fn what_the_chat_refuses_and_what_is_no_letter_goes_no_further() {
    let w = world();
    w.link("eve", 501);
    w.company.respond(|_, _, _| Ok((403, Value::Null)));
    assert_eq!(w.engine.take(&event("1", 501, "", "no")).await, Some(false));
    let sent = letters(&w);
    assert_eq!(w.engine.take(&event("3", 501, "", "/start")).await, Some(true));
    let mut former = event("4", 501, "", "hello");
    former["connection_id"] = json!("telegram-1");
    assert_eq!(w.engine.take(&former).await, Some(false));
    assert!(sent.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_reply_carries_the_quote_of_what_it_answers() {
    let w = world();
    let sent = letters(&w);
    w.link("eve", 501);
    w.group(-100, "group:eng", &[501]);
    let answering = |id: &str, on: Value| {
        let mut said = event(id, 501, "", "yes");
        said["message"]["telegram"]["reply_to_message"] = on;
        said
    };
    let of_agent = json!({"message_id": 9, "text": "Agent ada\nShall I?", "author": {"id": BOT}});
    let of_person = json!({"message_id": 8, "text": "one\ntwo", "author": {"id": 2}});
    let topic = json!({"message_id": 7, "author": {"id": 2}});
    assert_eq!(w.engine.take(&answering("1", of_agent.clone())).await, Some(true));
    assert_eq!(w.engine.take(&answering("2", of_person)).await, Some(true));
    assert_eq!(w.engine.take(&answering("3", topic)).await, Some(true));
    let mut in_group = answering("4", of_agent);
    in_group["address"]["message_thread_id"] = json!(77);
    in_group["message"]["telegram"]["chat"] = json!({"id": -100, "type": "supergroup"});
    assert_eq!(w.engine.take(&in_group).await, Some(true));
    let texts: Vec<Value> = sent.lock().unwrap().iter().map(|l| l["text"].clone()).collect();
    assert_eq!(
        texts,
        ["«Shall I?»\nyes", "«one\ntwo»\nyes", "yes", "«Shall I?»\nyes"]
    );
}

#[tokio::test]
async fn what_a_linked_person_forwards_is_theirs_and_an_anonymous_admin_is_nobody() {
    let w = world();
    let sent = letters(&w);
    w.link("eve", 501);
    w.group(-100, "group:eng", &[501]);
    let in_group = |id: &str, from: i64| {
        let mut said = event(id, from, "", "words");
        said["address"] = json!({"chat_id": -100, "message_thread_id": 77, "message_id": 5});
        said["message"]["telegram"]["chat"] = json!({"id": -100, "type": "supergroup"});
        said
    };
    let mut forwarded = in_group("1", 501);
    forwarded["message"]["telegram"]["forward_origin"] = json!({"sender_user": {"id": 999}});
    assert_eq!(w.engine.take(&forwarded).await, Some(true));
    assert_eq!(w.engine.take(&in_group("2", -100)).await, Some(true));
    assert_eq!(sent.lock().unwrap().len(), 1);
    assert!(
        w.core
            .asked("channel.send")
            .iter()
            .all(|m| m["message"]["text"].is_null())
    );
}
