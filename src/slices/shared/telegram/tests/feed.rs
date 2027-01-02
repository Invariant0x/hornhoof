//! From a letter of the chat to the person's private chat with the bot, by `channel.send`.

use super::*;

/// A letter as the chat lists it to a person.
fn letter(at: u64, kind: &str, from: &str, to: &str, text: &str) -> Value {
    let name = format!("Agent {from}");
    json!({"id": format!("L{at}"), "from": {"kind": kind, "id": from, "name": name},
           "to": [to], "text": text, "at": at})
}

/// The chat holds these letters and gives those after the place asked for.
fn chat(w: &World, said: Vec<Value>) {
    w.company.respond(move |_, sub, _| {
        let after: u64 = sub.strip_prefix("letters?after=").ok_or(())?.parse().map_err(|_| ())?;
        let new = said.iter().filter(|l| l["at"].as_u64().unwrap() > after);
        Ok((200, json!({"letters": new.collect::<Vec<_>>(), "more": false})))
    });
}

fn sent(w: &World) -> Vec<Value> {
    w.core.asked("channel.send")
}

fn said(w: &World) -> Vec<Value> {
    sent(w).iter().map(|m| m["message"]["text"].clone()).collect()
}

#[tokio::test]
async fn the_answer_of_an_agent_goes_to_the_private_chat_once() {
    let w = world();
    w.dir.agents.lock().unwrap()[1].role = "developer".into();
    w.link("eve", 501);
    w.engine
        .change(|s| s.links.get_mut("eve").unwrap().topics.insert("ada".into(), 9))
        .unwrap();
    let linked = w.state().links["eve"].linked_at;
    chat(
        &w,
        vec![
            letter(linked + 1, "agent", "mira", "eve", "hello"),
            letter(linked + 2, "agent", "ada", "eve", "in the topic"),
            // Not to them, to a group, of the ship, and from an agent they may not reach.
            letter(linked + 3, "agent", "mira", "ada", "between agents"),
            letter(linked + 4, "agent", "mira", "group:eng", "to a department"),
            letter(linked + 5, "ship", "ship", "eve", "a reminder"),
            letter(linked + 6, "agent", "stranger", "eve", "from nobody"),
        ],
    );
    w.engine.carry().await;
    w.engine.carry().await;
    let first = json!({
        "connection_id": "telegram-999",
        "agent_id": "telegram",
        "outgoing_id": format!("telegram-999-{}-501", linked + 1),
        "address": { "chat_id": 501 },
        "message": { "text": "hello", "telegram": { "name": "Agent mira" } },
    });
    let sent = sent(&w);
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert_eq!(sent[0], first);
    assert_eq!(sent[1]["address"]["message_thread_id"], 9);
    assert_eq!(sent[1]["message"]["telegram"]["name"], "Agent ada (developer)");
}

#[tokio::test]
async fn a_plan_reaches_telegram_below_the_words_that_come_with_it() {
    let w = world();
    w.link("eve", 501);
    let at = w.state().links["eve"].linked_at;
    let mut plan = letter(at + 1, "agent", "mira", "eve", "Here is how.");
    plan["below"] = json!("Shop\nIt sells");
    chat(&w, vec![plan]);
    w.engine.carry().await;
    assert_eq!(said(&w), [json!("Here is how.\n\nShop\nIt sells")]);
}

#[tokio::test]
async fn what_was_said_in_the_app_goes_to_the_topic_of_the_agent_once() {
    let w = world();
    w.link("eve", 501);
    w.engine
        .change(|s| s.links.get_mut("eve").unwrap().topics.insert("ada".into(), 9))
        .unwrap();
    let at = w.state().links["eve"].linked_at;
    let mut from_telegram = letter(at + 3, "person", "eve", "ada", "from telegram");
    from_telegram["via"] = json!("telegram");
    chat(
        &w,
        vec![
            letter(at + 1, "person", "eve", "ada", "from the app"),
            letter(at + 2, "person", "eve", "mira", "no topic, no place"),
            from_telegram,
        ],
    );
    w.engine.carry().await;
    w.engine.carry().await;
    assert_eq!(said(&w), [json!("from the app")]);
}

#[tokio::test]
async fn replies_from_before_the_connection_are_not_raised() {
    let w = world();
    w.link("eve", 501);
    w.engine.disconnect().await.unwrap();
    let at = w.state().links["eve"].linked_at;
    chat(&w, vec![letter(at + 1, "agent", "mira", "eve", "while away")]);
    w.clock.fetch_add(1000, Ordering::SeqCst);
    w.engine.connect(999, TOKEN).await.unwrap();
    w.engine.carry().await;
    assert!(sent(&w).is_empty());
}

#[tokio::test]
async fn what_cannot_go_now_waits_and_goes_later() {
    let w = world();
    w.link("eve", 501);
    let at = w.state().links["eve"].linked_at;
    chat(&w, vec![letter(at + 1, "agent", "mira", "eve", "hello")]);
    w.paused.store(true, Ordering::SeqCst);
    w.engine.carry().await;
    w.paused.store(false, Ordering::SeqCst);
    w.core.away.store(true, Ordering::SeqCst);
    w.engine.carry().await;
    assert_eq!(w.state().links["eve"].after, None);
    w.core.away.store(false, Ordering::SeqCst);
    w.core.asked.lock().unwrap().clear();
    w.engine.carry().await;
    assert_eq!(said(&w), [json!("hello")]);
    assert_eq!(w.state().links["eve"].after, Some(at + 1));
}

#[tokio::test]
async fn nothing_goes_to_who_left_the_project() {
    let w = world();
    w.link("eve", 501);
    let at = w.state().links["eve"].linked_at;
    chat(&w, vec![letter(at + 1, "agent", "mira", "eve", "hello")]);
    w.dir.people.lock().unwrap().remove("eve");
    w.engine.carry().await;
    assert!(sent(&w).is_empty());
}

#[tokio::test]
async fn a_letter_the_core_cannot_write_down_goes_once_it_writes_again() {
    let w = world();
    w.link("eve", 501);
    let at = w.state().links["eve"].linked_at;
    chat(&w, vec![letter(at + 1, "agent", "mira", "eve", "hello")]);
    for code in ["storage_error", "absent", "protocol", "not_found"] {
        *w.core.failing.lock().unwrap() = Some(code);
        w.engine.carry().await;
        assert_eq!(w.state().links["eve"].after, None, "{code}");
    }
    *w.core.failing.lock().unwrap() = None;
    w.core.asked.lock().unwrap().clear();
    w.engine.carry().await;
    assert_eq!(said(&w), [json!("hello")]);
    // What the core will never take does not hold what comes after it.
    chat(&w, vec![letter(at + 2, "agent", "mira", "eve", "refused")]);
    *w.core.failing.lock().unwrap() = Some("invalid_request");
    w.engine.carry().await;
    assert_eq!(w.state().links["eve"].after, Some(at + 2));
}

#[tokio::test]
async fn a_deleted_topic_is_made_again_and_the_line_lost_in_it_goes_once_more() {
    let w = world();
    w.link("eve", 501);
    w.engine
        .change(|s| {
            s.links
                .get_mut("eve")
                .unwrap()
                .topics
                .insert("ada".into(), 9)
        })
        .unwrap();
    let at = w.state().links["eve"].linked_at;
    chat(&w, vec![letter(at + 1, "agent", "ada", "eve", "report")]);
    w.engine.carry().await;
    let first = sent(&w)[0]["outgoing_id"].clone();
    w.core.gone.lock().unwrap().push(first.clone());
    w.engine.carry().await;
    assert!(!w.state().links["eve"].topics.contains_key("ada"));
    assert_eq!(sent(&w).len(), 1, "nothing goes before the topic is there");
    // The walk that keeps Telegram up makes it.
    w.engine
        .change(|s| {
            s.links
                .get_mut("eve")
                .unwrap()
                .topics
                .insert("ada".into(), 12)
        })
        .unwrap();
    w.engine.carry().await;
    w.engine.carry().await;
    let sent = sent(&w);
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert_eq!(sent[1]["address"]["message_thread_id"], 12);
    assert_eq!(sent[1]["message"]["text"], "report");
    assert_ne!(sent[1]["outgoing_id"], first);
}

#[tokio::test]
async fn a_deleted_topic_of_a_department_is_forgotten_with_its_place() {
    let w = world();
    a_supergroup_of_the_owner(&w);
    w.group(-100, "group:eng", &[1]);
    w.engine
        .change(|s| {
            let topic = s
                .groups
                .get_mut("-100")
                .unwrap()
                .topics
                .get_mut("group:eng")
                .unwrap();
            topic.after = Some(5);
        })
        .unwrap();
    w.company.respond(|_, sub, _| {
        let new = sub.contains("with=group:eng&after=5");
        let line = letter(6, "agent", "ada", "group:eng", "to all");
        let letters = if new { vec![line] } else { vec![] };
        Ok((200, json!({"letters": letters, "more": false})))
    });
    w.engine.carry().await;
    let first = sent(&w)[0]["outgoing_id"].clone();
    w.core.gone.lock().unwrap().push(first);
    w.engine.carry().await;
    let topic = w.state().groups["-100"].topics["group:eng"].clone();
    assert_eq!((topic.thread_id, topic.after), (None, Some(5)));
}

#[tokio::test]
async fn typing_is_shown_while_an_agent_is_at_work_and_no_longer() {
    let w = world();
    a_supergroup_of_the_owner(&w);
    w.group(-100, "group:eng", &[1]);
    w.engine
        .change(|s| {
            s.links
                .get_mut("cap")
                .unwrap()
                .topics
                .insert("ada".into(), 9)
        })
        .unwrap();
    let writing = Arc::new(Mutex::new(json!(["ada", "group:eng", "mira"])));
    let told = Arc::clone(&writing);
    w.company.respond(move |_, sub, _| match sub {
        "summary" => Ok((200, json!({"writing": *told.lock().unwrap()}))),
        _ => Ok((200, json!({"letters": [], "more": false}))),
    });
    let shown = || {
        let sends = sent(&w).into_iter();
        let typing = sends.filter(|s| s["message"]["telegram"]["typing"] == true);
        typing
            .map(|s| {
                (
                    s["address"]["chat_id"].clone(),
                    s["address"]["message_thread_id"].clone(),
                )
            })
            .collect::<Vec<_>>()
    };
    let both = [(json!(1), json!(9)), (json!(-100), json!(77))];
    w.engine.carry().await;
    assert_eq!(shown(), both);
    assert!(
        sent(&w).iter().all(|s| s["passing"] == true),
        "nothing of it is kept"
    );
    // Not again before Telegram lets it fade, and then again.
    w.clock.fetch_add(3_000, Ordering::SeqCst);
    w.engine.carry().await;
    assert_eq!(shown().len(), 2);
    w.clock.fetch_add(1_000, Ordering::SeqCst);
    w.paused.store(true, Ordering::SeqCst);
    w.engine.carry().await;
    assert_eq!(shown().len(), 2);
    w.paused.store(false, Ordering::SeqCst);
    w.engine.carry().await;
    assert_eq!(shown().len(), 4);
    let keys: std::collections::BTreeSet<String> = sent(&w)
        .iter()
        .map(|s| s["outgoing_id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(keys.len(), 2, "one key for each topic: {keys:?}");
    *writing.lock().unwrap() = json!([]);
    w.clock.fetch_add(4_000, Ordering::SeqCst);
    w.engine.carry().await;
    assert_eq!(shown().len(), 4);
}

/// On a clock that moves only when nothing else does: what waits for the chat's news takes no time, what looks every
/// so often takes what is left to its next look.
#[tokio::test(start_paused = true)]
async fn what_is_said_goes_out_the_moment_the_chat_tells_of_it() {
    let w = world();
    w.link("eve", 501);
    let at = w.state().links["eve"].linked_at;
    let said_now = Arc::new(Mutex::new(Vec::<Value>::new()));
    let held = Arc::clone(&said_now);
    w.company.respond(move |_, sub, _| {
        let after: u64 = sub
            .strip_prefix("letters?after=")
            .ok_or(())?
            .parse()
            .map_err(|_| ())?;
        let said = held.lock().unwrap().clone();
        let new = said.iter().filter(|l| l["at"].as_u64().unwrap() > after);
        Ok((
            200,
            json!({"letters": new.collect::<Vec<_>>(), "more": false}),
        ))
    });
    let worker = tokio::spawn(w.engine.clone().follow());
    tokio::time::sleep(std::time::Duration::from_millis(30_137)).await;
    let told = tokio::time::Instant::now();
    said_now
        .lock()
        .unwrap()
        .push(letter(at + 1, "agent", "mira", "eve", "done"));
    w.company.news.send_modify(|n| *n += 1);
    while sent(&w).is_empty() {
        tokio::time::sleep(std::time::Duration::from_millis(1)).await;
    }
    assert!(
        told.elapsed() <= std::time::Duration::from_millis(1),
        "{:?}",
        told.elapsed()
    );
    worker.abort();
}
