//! The groups of Communications as topics of each linked person's private chat with the bot.

use super::talk::event;
use super::*;

const LOUNGE: (&str, &str) = ("crew", "Lounge");
const ENG: (&str, &str) = ("eng", "Engineering");

type Said = Arc<Mutex<Vec<Value>>>;

/// A letter of a group as the chat lists it.
fn letter(at: u64, from: &str, group: &str, text: &str) -> Value {
    let kind = if ["eve", "oz", "cap"].contains(&from) {
        "person"
    } else {
        "agent"
    };
    json!({"id": format!("L{at}"), "from": {"kind": kind, "id": from, "name": format!("{from}!")},
           "to": [format!("group:{group}")], "text": text, "at": at})
}

/// The chat holds these letters, pages them as it does, and takes what is sent into it.
fn chat(w: &World) -> (Said, Said) {
    let (said, posted): (Said, Said) = Default::default();
    let (held, taken) = (Arc::clone(&said), Arc::clone(&posted));
    w.company.respond(move |_, sub, body| {
        if sub == "send" {
            taken.lock().unwrap().push(body.clone().unwrap());
            return Ok((201, json!({})));
        }
        let query = sub.strip_prefix("letters?").ok_or(())?;
        let value = |key: &str| {
            let mut pairs = query.split('&').filter_map(|p| p.split_once('='));
            pairs.find(|(k, _)| *k == key).map(|(_, v)| v.to_owned())
        };
        let after: Option<u64> = value("after").and_then(|v| v.parse().ok());
        let with = value("with");
        let mut letters = held.lock().unwrap().clone();
        letters.retain(|l| after.is_none_or(|after| l["at"].as_u64().unwrap() > after));
        letters.retain(|l| with.as_ref().is_none_or(|with| l["to"][0] == with.as_str()));
        if let Some(most) = value("limit").and_then(|v| v.parse::<usize>().ok()) {
            letters.drain(..letters.len().saturating_sub(most));
        }
        Ok((200, json!({ "letters": letters })))
    });
    (said, posted)
}

fn sees(w: &World, member: &str, groups: &[(&'static str, &'static str)]) {
    let mut seen = w.company.seen.lock().unwrap();
    seen.insert(member.into(), groups.to_vec());
}

fn topic(w: &World, member: &str, group: &str) -> Option<i64> {
    let topics = &w.state().links[member].topics;
    topics.get(&format!("group:{group}")).copied()
}

/// What went into the topic of the group in the private chat of the person: the words, in order.
fn in_topic(w: &World, member: &str, group: &str) -> Vec<String> {
    let (chat, thread) = (w.state().links[member].telegram_id, topic(w, member, group));
    let there = |m: &&Value| {
        m["address"]["chat_id"] == chat && m["address"]["message_thread_id"].as_i64() == thread
    };
    let sends = w.core.asked("channel.send");
    let words = sends.iter().filter(there);
    words
        .filter_map(|m| m["message"]["text"].as_str().map(str::to_owned))
        .collect()
}

/// `eve` of the department and `oz` outside it, both linked, with their topics made.
async fn two() -> (World, Said, Said, u64) {
    let w = world();
    w.link("eve", 501);
    w.link("oz", 502);
    sees(&w, "eve", &[LOUNGE, ENG]);
    sees(&w, "oz", &[LOUNGE]);
    let (said, posted) = chat(&w);
    press(&w).await;
    let at = w.state().links["eve"].linked_at;
    (w, said, posted, at)
}

#[tokio::test]
async fn a_word_in_a_group_goes_into_its_topic_for_each_who_sees_the_group() {
    let (w, said, _, at) = two().await;
    let first = &w.bot.of("create_forum_topic")[0];
    assert_eq!(
        (&first["chat_id"], &first["name"]),
        (&json!(501), &json!("Lounge"))
    );
    assert!(topic(&w, "eve", "eng").is_some() && topic(&w, "oz", "eng").is_none());
    said.lock().unwrap().extend([
        letter(at + 1, "mira", "crew", "hello"),
        letter(at + 2, "ada", "crew", "hello too"),
        letter(at + 3, "ada", "eng", "done"),
        letter(at + 4, "eve", "crew", "from the ship"),
    ]);
    w.engine.carry().await;
    w.engine.carry().await;
    let lounge = ["hello", "hello too", "from the ship"];
    assert_eq!(in_topic(&w, "eve", "crew"), lounge);
    assert_eq!(in_topic(&w, "oz", "crew"), lounge);
    assert_eq!(in_topic(&w, "eve", "eng"), ["done"]);
    let sends = w.core.asked("channel.send");
    assert_eq!(sends.len(), 7, "nothing else anywhere: {sends:?}");
    assert_eq!(sends[0]["message"]["telegram"]["name"], "mira!");
}

#[tokio::test]
async fn a_word_written_in_the_topic_of_a_group_is_said_to_the_group_once_and_not_sent_back() {
    let (w, said, posted, at) = two().await;
    let mut written = event("7", 501, "", "to all");
    written["address"]["message_thread_id"] = json!(topic(&w, "eve", "crew").unwrap());
    assert_eq!(w.engine.take(&written).await, Some(true));
    let sent = posted.lock().unwrap().clone();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["to"], json!(["group:crew"]));
    let mut line = letter(at + 1, "eve", "crew", "to all");
    line["via"] = json!("telegram");
    said.lock().unwrap().push(line);
    w.engine.carry().await;
    assert_eq!(in_topic(&w, "oz", "crew"), ["to all"]);
    assert!(in_topic(&w, "eve", "crew").is_empty());
}

#[tokio::test]
async fn while_the_common_group_is_in_use_the_groups_are_not_doubled_in_private_chats() {
    let w = world();
    a_supergroup_of_the_owner(&w);
    sees(&w, "cap", &[LOUNGE]);
    let (said, _) = chat(&w);
    press(&w).await;
    w.engine.carry().await;
    assert_eq!(topic(&w, "cap", "crew"), None);
    let at = w.state().links["cap"].linked_at;
    said.lock()
        .unwrap()
        .push(letter(at + 1, "mira", "crew", "hello"));
    w.engine.carry().await;
    let sends = w.core.asked("channel.send");
    assert!(
        !sends.is_empty() && sends.iter().all(|m| m["address"]["chat_id"] == -100),
        "{sends:?}"
    );
}

#[tokio::test]
async fn a_ship_already_connected_gets_the_topics_with_the_last_lines_only() {
    let w = world();
    w.link("eve", 501);
    sees(&w, "eve", &[LOUNGE]);
    let at = w.state().links["eve"].linked_at;
    w.engine
        .change(|s| {
            let link = s.links.get_mut("eve").unwrap();
            link.topics.insert("mira".into(), 9);
            link.after = Some(at + 8);
        })
        .unwrap();
    let (said, _) = chat(&w);
    said.lock()
        .unwrap()
        .extend((1..=8).map(|n| letter(at + n, "mira", "crew", &n.to_string())));
    press(&w).await;
    assert_eq!(w.state().links["eve"].topics["mira"], 9);
    w.engine.carry().await;
    w.engine.carry().await;
    assert_eq!(in_topic(&w, "eve", "crew"), ["3", "4", "5", "6", "7", "8"]);
}

#[tokio::test]
async fn a_topic_whose_lines_the_chat_refuses_is_not_filled_for_ever() {
    for refusal in [403, 404] {
        let (w, ..) = two().await;
        assert!(w.state().links["eve"].unfilled.contains("group:eng"));
        // Taken out of the department, or the department is gone, before the topic was filled.
        w.company.respond(move |_, sub, _| {
            Ok(match sub.contains("with=group:eng") {
                true => (refusal, json!({})),
                false => (200, json!({"letters": []})),
            })
        });
        assert_eq!(w.engine.carry().await, None, "{refusal}");
        assert!(w.state().links["eve"].unfilled.is_empty(), "{refusal}");
    }
}

#[tokio::test]
async fn nothing_waits_for_a_person_who_has_left_the_project() {
    let (w, ..) = two().await;
    assert!(w.state().links["eve"].unfilled.contains("group:eng"));
    w.dir.people.lock().unwrap().insert("eve".into(), person(false, false));
    assert_eq!(w.engine.carry().await, None);
}
