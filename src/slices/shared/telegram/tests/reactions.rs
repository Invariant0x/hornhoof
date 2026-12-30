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
async fn a_reaction_goes_to_the_agent_of_its_message_and_one_taken_away_says_nothing() {
    let w = world();
    w.link("eve", 501);
    let written = chat(&w);
    w.engine.carry().await;
    assert_eq!(w.engine.take(&reaction("1", 40, &[], &["👍"])).await, Some(true));
    assert_eq!(w.engine.take(&reaction("2", 9, &["👍"], &[])).await, Some(true));
    assert!(written.lock().unwrap().is_empty());
    assert_eq!(w.engine.take(&reaction("3", 9, &[], &["👍"])).await, Some(true));
    let letter = written.lock().unwrap()[0].clone();
    assert_eq!((&letter["to"], &letter["text"]), (&json!(["ada"]), &json!("👍 «done»")));
    assert_eq!(w.state().sent["501"][0].ids, [9]);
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
