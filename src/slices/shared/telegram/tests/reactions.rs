//! Reactions and replies: what a person puts on a line of the bot reaches whom the line came from.

use super::talk::event;
use super::*;

fn chat(w: &World) -> Arc<Mutex<Vec<Value>>> {
    let written = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&written);
    let at = w.state().links["eve"].linked_at + 1;
    w.company.respond(move |_, sub, body| {
        if sub == "send" {
            kept.lock().unwrap().push(body.clone().unwrap());
            return Ok((201, json!({})));
        }
        let after: u64 = sub.split_once("after=").ok_or(())?.1.parse().map_err(|_| ())?;
        let from = json!({"kind": "agent", "id": "ada", "name": "Agent ada"});
        let letter = json!({"from": from, "to": ["eve"], "text": "done", "at": at});
        let new: Vec<Value> = (after < at).then_some(letter).into_iter().collect();
        Ok((200, json!({"letters": new})))
    });
    written
}

fn reaction(id: &str, message: i64, old: &[&str], new: &[&str]) -> Value {
    let signs = |list: &[&str]| {
        let all = list.iter().map(|e| json!({"type": "emoji", "emoji": e}));
        all.collect::<Vec<_>>()
    };
    let mut said = event(id, 501, "", "");
    said["address"]["message_id"] = json!(message);
    said["message"]["telegram"]["kind"] = json!("reaction");
    said["message"]["telegram"]["old_reaction"] = json!(signs(old));
    said["message"]["telegram"]["new_reaction"] = json!(signs(new));
    said
}

#[tokio::test]
async fn a_reaction_put_or_taken_away_goes_to_the_agent_of_its_message() {
    let w = world();
    w.link("eve", 501);
    let written = chat(&w);
    w.engine.carry().await;
    assert_eq!(w.engine.take(&reaction("1", 40, &[], &["👍"])).await, Some(true));
    assert!(written.lock().unwrap().is_empty());
    assert_eq!(w.engine.take(&reaction("3", 9, &[], &["👍"])).await, Some(true));
    let letter = written.lock().unwrap()[0].clone();
    assert_eq!((&letter["to"], &letter["text"]), (&json!(["ada"]), &json!("👍 «done»")));
    assert_eq!(letter["reaction"], true);
    assert_eq!(w.state().sent["501"][0].ids, [9]);
    for (id, old, new) in [("4", "👍", &["❤"][..]), ("5", "❤", &[])] {
        assert_eq!(w.engine.take(&reaction(id, 9, &[old], new)).await, Some(true));
    }
    let said: Vec<Value> = written.lock().unwrap()[1..].iter().map(|l| l["text"].clone()).collect();
    assert_eq!(said, [json!("❤, removed: 👍 «done»"), json!("removed: ❤ «done»")]);
}

#[tokio::test]
async fn a_changed_line_is_a_letter_and_a_change_without_words_is_none() {
    let w = world();
    w.link("eve", 501);
    let written = chat(&w);
    let mut said = event("1", 501, "", "at nine");
    said["message"]["telegram"]["edited"] = json!(true);
    assert_eq!(w.engine.take(&said).await, Some(true));
    said["event_id"] = json!("2");
    said["message"]["text"] = json!("");
    assert_eq!(w.engine.take(&said).await, Some(true));
    let written = written.lock().unwrap();
    assert_eq!(written.len(), 1);
    assert_eq!(written[0]["text"], "changed: at nine");
}

#[tokio::test]
async fn a_reply_to_a_line_of_an_agent_goes_to_that_agent() {
    let w = world();
    w.link("eve", 501);
    let written = chat(&w);
    w.engine.carry().await;
    let mut said = event("1", 501, "", "and then?");
    said["message"]["telegram"]["reply_to_message"] = json!({"message_id": 9});
    assert_eq!(w.engine.take(&said).await, Some(true));
    assert_eq!(written.lock().unwrap()[0]["to"], json!(["ada"]));
}

#[tokio::test]
async fn an_agent_answers_and_reacts_to_the_very_letter_of_a_person() {
    let w = world();
    w.link("eve", 501);
    let at = w.state().links["eve"].linked_at;
    let mut asked = event("1", 501, "", "ready?");
    asked["address"]["message_id"] = json!(40);
    let heard = w.state().links["eve"].linked_at + 1;
    w.company.respond(move |_, sub, _| {
        if sub == "send" {
            return Ok((201, json!({})));
        }
        let from = json!({"kind": "agent", "id": "ada", "name": "Agent ada"});
        let letter = |at: u64, text: &str, reaction: bool| {
            json!({"from": from, "to": ["eve"], "text": text, "at": at,
                   "on": "telegram-999-1", "reaction": reaction})
        };
        let after: u64 = sub.split_once("after=").ok_or(())?.1.parse().map_err(|_| ())?;
        let new = [letter(heard, "👍", true), letter(heard + 1, "yes", false)];
        let new = if after < heard { new.to_vec() } else { Vec::new() };
        Ok((200, json!({"letters": new})))
    });
    assert_eq!(w.engine.take(&asked).await, Some(true));
    w.engine.carry().await;
    let sent = w.core.asked("channel.send");
    assert_eq!(sent.len(), 2, "{sent:?} since {at}");
    let place = json!({"chat_id": 501, "message_id": 40});
    assert_eq!(sent[0]["address"], place);
    assert_eq!(sent[0]["message"], json!({"reaction": {"emoji": "👍"}}));
    assert_eq!(sent[1]["address"], place);
    assert_eq!(sent[1]["message"]["telegram"]["reply"], true);
}

#[tokio::test]
async fn a_live_location_moving_is_no_letter() {
    let w = world();
    w.link("eve", 501);
    let written = chat(&w);
    // As the core tells every update of a place shared live.
    let mut moved = event("1", 501, "", "[Telegram location]");
    moved["message"]["telegram"]["kind"] = json!("location");
    moved["message"]["telegram"]["edited"] = json!(true);
    assert_eq!(w.engine.take(&moved).await, Some(true));
    assert!(written.lock().unwrap().is_empty());
}

#[tokio::test]
async fn an_emoji_telegram_refuses_as_a_reaction_goes_as_a_line() {
    let w = world();
    w.link("eve", 501);
    let at = w.state().links["eve"].linked_at + 1;
    let mut asked = event("1", 501, "", "ready?");
    asked["address"]["message_id"] = json!(40);
    w.company.respond(move |_, sub, _| {
        if sub == "send" {
            return Ok((201, json!({})));
        }
        let from = json!({"kind": "agent", "id": "ada", "name": "Agent ada"});
        let letter = json!({"from": from, "to": ["eve"], "text": "✅", "at": at,
                            "on": "telegram-999-1", "reaction": true});
        let after: u64 = sub.split_once("after=").ok_or(())?.1.parse().map_err(|_| ())?;
        let new: Vec<Value> = (after < at).then_some(letter).into_iter().collect();
        Ok((200, json!({"letters": new})))
    });
    assert_eq!(w.engine.take(&asked).await, Some(true));
    w.engine.carry().await;
    let reaction = w.core.asked("channel.send")[0].clone();
    w.core.sending.store(true, Ordering::Relaxed);
    w.engine.carry().await;
    w.core.sending.store(false, Ordering::Relaxed);
    w.core.gone.lock().unwrap().push(reaction["outgoing_id"].clone());
    w.engine.carry().await;
    w.engine.carry().await;
    // The same letter again, as after a restart that lost the place: the same two keys, so the core sends nothing
    // twice.
    w.engine
        .change(|s| s.links.get_mut("eve").unwrap().after = None)
        .unwrap();
    w.engine.carry().await;
    w.engine.carry().await;
    let sent = w.core.asked("channel.send");
    let keys: Vec<&Value> = sent.iter().map(|s| &s["outgoing_id"]).collect();
    let line = format!("{}-line", reaction["outgoing_id"].as_str().unwrap());
    assert_eq!(keys, [&keys[0].clone(), &json!(line), &keys[0].clone(), &json!(line)]);
    assert_eq!((&sent[0], &sent[1]), (&sent[2], &sent[3]));
    assert_eq!(sent[1]["message"]["text"], "✅");
}
