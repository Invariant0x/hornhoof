use super::*;
use std::cell::RefCell;

/// The neighbours: what waits, what the engineer answered, and every operation asked.
#[derive(Default)]
struct Ship {
    waiting: Value,
    answer: Value,
    usage: Value,
    machines: Value,
    signals: Vec<Signal>,
    /// What each agent's line shows, by agent.
    screens: Value,
    /// The operation that refuses.
    refused: &'static str,
    asked: RefCell<Vec<(String, Value)>>,
}

const NOW: u64 = 10_000_000;

fn crew() -> Value {
    json!({ "locale": "ru", "firstOfficer": "mira", "members": [
        { "id": "mira", "kind": "agent", "name": "Мира", "subscriptionId": "s1" },
        { "id": "eng", "kind": "agent", "name": "Эли", "skills": [SKILL] },
        { "id": "lev", "kind": "agent", "name": "Лев", "machineId": "m1" },
    ], "subscriptions": [{ "id": "s1", "profileId": "p1", "name": "Claude" }] })
}

impl Ship {
    fn round(&self, crew: &Value, now: u64, duty: &mut Duty) -> Vec<(String, Value)> {
        self.run(patrol, crew, now, duty)
    }

    /// What `step` did: the operations it asked that change something.
    fn run(
        &self,
        step: fn(&Seen, &Ask, &mut Duty),
        crew: &Value,
        now: u64,
        duty: &mut Duty,
    ) -> Vec<(String, Value)> {
        let call = |op: &str, input: Value| {
            self.asked.borrow_mut().push((op.to_owned(), input.clone()));
            if op == self.refused {
                return None;
            }
            Some(match op {
                "waiting" => self.waiting.clone(),
                "answer" => json!({ "answers": [self.answer.clone()] }),
                "usage" => self.usage.clone(),
                "fleet_machines" => self.machines.clone(),
                "screen" => self.screens[input["agent"].as_str().unwrap()].clone(),
                "withdraw" => json!({ "withdrawn": 1 }),
                _ => json!({ "state": "pending" }),
            })
        };
        step(
            &Seen {
                crew,
                signals: &self.signals,
                now,
            },
            &call,
            duty,
        );
        let acts = ["send", "drop", "note", "press", "withdraw"];
        self.asked
            .take()
            .into_iter()
            .filter(|a| acts.contains(&a.0.as_str()))
            .collect()
    }
}

fn letter(agent: &str, id: &str, since: u64) -> Value {
    json!({ "agent": agent, "id": id, "sender": "Капитан", "sinceMs": since })
}

fn signal(agent: &str, state: State) -> Signal {
    Signal {
        agent: agent.into(),
        state,
        done_ms: 0,
    }
}

#[test]
fn what_stands_goes_to_the_engineer_in_one_letter_and_only_once() {
    let ship = Ship {
        waiting: json!({ "letters": [letter("lev", "l1", 1), letter("lev", "l2", NOW - 1)] }),
        usage: json!({ "usage": { "p1": { "confirmed": false } } }),
        machines: json!([{ "id": "m1", "name": "Mac mini", "revoked": true }]),
        signals: vec![signal("lev", State::Failure)],
        answer: json!({ "state": "completed", "text": "Вижу." }),
        ..Ship::default()
    };
    let mut duty = Duty::default();
    let acts = ship.round(&crew(), NOW, &mut duty);
    assert_eq!(acts.len(), 1, "{acts:?}");
    assert_eq!(acts[0].1["agent"], "eng");
    let text = acts[0].1["text"].as_str().unwrap();
    for part in [
        "letter 1: for Лев from Капитан",
        "Лев: the turn ended with an error",
        "subscription \"Claude\"",
        "Mac mini",
    ] {
        assert!(text.contains(part), "{part} in {text}");
    }
    assert!(
        !text.contains("letter 2"),
        "a fresh letter is no trouble: {text}"
    );
    assert!(
        ship.round(&crew(), NOW + 600_000, &mut duty).is_empty(),
        "told once"
    );
}

#[test]
fn the_same_refusal_repeated_is_told_once_until_a_turn_goes_well() {
    let mut ship = Ship {
        signals: vec![signal("lev", State::SignIn)],
        answer: json!({ "state": "completed", "text": "Вижу." }),
        ..Ship::default()
    };
    let mut duty = Duty::default();
    assert_eq!(ship.round(&crew(), NOW, &mut duty).len(), 1);
    // The letter is tried again every minute and refused the same way.
    assert!(ship.round(&crew(), NOW + 600_000, &mut duty).is_empty());
    // A round that falls on the attempt itself forgets nothing.
    ship.signals = vec![signal("lev", State::Working)];
    assert!(ship.round(&crew(), NOW + 900_000, &mut duty).is_empty());
    ship.signals = vec![signal("lev", State::SignIn)];
    assert!(ship.round(&crew(), NOW + 1_200_000, &mut duty).is_empty());
    assert_eq!(duty.told.len(), 1);
    // A good turn between two rounds makes the next refusal news.
    ship.signals[0].done_ms = NOW + 1_500_000;
    assert_eq!(ship.round(&crew(), NOW + 1_800_000, &mut duty).len(), 1);
}

#[test]
fn a_limit_is_no_letter() {
    let ship = Ship {
        signals: vec![signal("lev", State::Limit)],
        usage: json!({ "usage": { "p1": { "confirmed": true, "percent": 100.0 } } }),
        ..Ship::default()
    };
    assert!(
        ship.round(&crew(), NOW, &mut Duty::default()).is_empty(),
        "the engineer can do nothing about it, and every screen says it"
    );
}

#[test]
fn a_waiting_letter_is_taken_back_once_nothing_it_tells_stands() {
    let mut ship = Ship {
        signals: vec![signal("lev", State::SignIn)],
        answer: json!({ "state": "waiting" }),
        ..Ship::default()
    };
    let mut duty = Duty::default();
    let sent = ship.round(&crew(), NOW, &mut duty);
    let id = sent[0].1["id"].clone();
    assert!(
        ship.round(&crew(), NOW + 600_000, &mut duty).is_empty(),
        "it still stands"
    );
    // The turn went well since.
    ship.signals.clear();
    let acts = ship.round(&crew(), NOW + 1_200_000, &mut duty);
    assert_eq!(acts.len(), 1);
    assert_eq!(acts[0].0, "withdraw");
    assert_eq!(acts[0].1["ids"], json!([id]));
    assert!(duty.open.is_none() && duty.told.is_empty());
}

#[test]
fn the_engineer_is_not_told_of_its_own_late_letter() {
    let mut ship = Ship {
        signals: vec![signal("lev", State::SignIn)],
        answer: json!({ "state": "waiting" }),
        ..Ship::default()
    };
    let mut duty = Duty::default();
    let sent = ship.round(&crew(), NOW, &mut duty);
    let own =
        json!({ "agent": "eng", "id": sent[0].1["id"], "sender": "operations", "sinceMs": 1 });
    ship.waiting = json!({ "letters": [own] });
    ship.signals.clear();
    let acts = ship.round(&crew(), NOW + 1_200_000, &mut duty);
    let names: Vec<&str> = acts.iter().map(|a| a.0.as_str()).collect();
    assert_eq!(
        names,
        ["note", "withdraw"],
        "the owner hears of the silence, no new letter goes"
    );
}

#[test]
fn a_long_turn_goes_to_the_engineer_with_its_screen_and_not_to_the_owner() {
    let ship = Ship {
        waiting: json!({ "letters": [{ "agent": "mira", "id": "l1", "sender": "Капитан", "sinceMs": 1, "busy": true }] }),
        screens: json!({ "mira": { "question": null, "screen": "Thinking…" } }),
        answer: json!({ "state": "completed", "text": "Still at work." }),
        ..Ship::default()
    };
    let mut duty = Duty::default();
    let acts = ship.round(&crew(), NOW, &mut duty);
    assert_eq!(acts.len(), 1, "{acts:?}");
    // Looked at and left alone, the same turn does not wake the engineer again.
    assert!(ship.round(&crew(), NOW + 1, &mut duty).is_empty());
    let own = Ship {
        waiting: json!({ "letters": [{ "agent": "eng", "id": "l2", "sender": "Капитан", "sinceMs": 1, "busy": true }] }),
        ..Ship::default()
    };
    assert!(own.round(&crew(), NOW, &mut Duty::default()).is_empty());
    let text = acts[0].1["text"].as_str().unwrap();
    assert!(
        text.contains("at work without an answer") && text.contains("Thinking…"),
        "{text}"
    );
}

#[test]
fn a_ship_without_an_engineer_is_left_alone() {
    let nobody = json!({ "members": [{ "id": "mira", "kind": "agent" }] });
    let failed = Ship {
        signals: vec![signal("mira", State::Failure)],
        ..Ship::default()
    };
    assert!(failed.round(&nobody, NOW, &mut Duty::default()).is_empty());
}

#[test]
fn the_answer_takes_a_letter_off_and_writes_to_somebody() {
    let mut ship = Ship {
        waiting: json!({ "letters": [letter("lev", "l1", 1)] }),
        answer: json!({ "state": "waiting" }),
        ..Ship::default()
    };
    let mut duty = Duty::default();
    ship.round(&crew(), NOW, &mut duty);
    assert!(
        ship.round(&crew(), NOW + 1, &mut duty).is_empty(),
        "nothing while the engineer reads"
    );
    ship.answer = json!({ "state": "completed", "text": "Снимаю.\nснять письмо 1\nснять письмо 9\nнаписать Мира: повтори задачу" });
    ship.waiting = json!({ "letters": [] });
    let acts = ship.round(&crew(), NOW + 2, &mut duty);
    assert_eq!(
        acts[0],
        ("drop".into(), json!({ "agent": "lev", "id": "l1" }))
    );
    assert_eq!(
        (acts[1].1["agent"].as_str(), acts[1].1["text"].as_str()),
        (Some("mira"), Some("повтори задачу"))
    );
    assert_eq!(acts.len(), 2);
    assert!(duty.open.is_none());
}

#[test]
fn the_answer_is_obeyed_between_rounds_and_the_short_look_tells_nothing_of_its_own() {
    let mut ship = Ship {
        waiting: json!({ "letters": [letter("lev", "l1", 1)] }),
        answer: json!({ "state": "waiting" }),
        ..Ship::default()
    };
    let mut duty = Duty::default();
    assert_eq!(ship.round(&crew(), NOW, &mut duty).len(), 1);
    ship.signals = vec![signal("lev", State::Failure)];
    assert!(ship.run(heed, &crew(), NOW + 1, &mut duty).is_empty());
    assert!(duty.open.is_some());
    ship.answer = json!({ "state": "completed", "text": "написать Лев: проверь почту" });
    let acts = ship.run(heed, &crew(), NOW + 2, &mut duty);
    assert_eq!(acts.len(), 1, "{acts:?}");
    assert_eq!(acts[0].1["agent"], "lev");
    assert!(duty.open.is_none());
    // Nothing is open: the new trouble waits for the round.
    assert!(ship.run(heed, &crew(), NOW + 3, &mut duty).is_empty());
}

#[test]
fn the_owner_is_told_once_that_the_first_officer_is_silent() {
    let ship = Ship {
        waiting: json!({ "letters": [letter("mira", "l1", 1)] }),
        answer: json!({ "state": "waiting" }),
        ..Ship::default()
    };
    let mut duty = Duty::default();
    let notes = |acts: Vec<(String, Value)>| acts.into_iter().filter(|a| a.0 == "note").count();
    assert_eq!(notes(ship.round(&crew(), NOW, &mut duty)), 1);
    assert_eq!(notes(ship.round(&crew(), NOW + 1, &mut duty)), 0);
}

#[test]
fn the_engineers_own_silence_is_told_too() {
    let ship = Ship {
        waiting: json!({ "letters": [letter("eng", "duty-1", 1)] }),
        answer: json!({ "state": "waiting" }),
        ..Ship::default()
    };
    let mut duty = Duty::default();
    let acts = ship.round(&crew(), NOW, &mut duty);
    let notes: Vec<_> = acts.iter().filter(|a| a.0 == "note").collect();
    assert_eq!(notes.len(), 1, "{acts:?}");
    assert_eq!(
        notes[0].1["text"],
        "Эли: письмо ждёт ответа больше 30 минут."
    );
    assert!(
        ship.round(&crew(), NOW + 1, &mut duty)
            .iter()
            .all(|a| a.0 != "note")
    );
}

#[test]
fn a_round_that_could_not_read_changes_nothing() {
    let mut ship = Ship {
        waiting: json!({ "letters": [letter("mira", "l1", 1)] }),
        answer: json!({ "state": "completed", "text": "Вижу." }),
        usage: json!({ "usage": { "p1": { "confirmed": false } } }),
        machines: json!([]),
        ..Ship::default()
    };
    let mut duty = Duty::default();
    let mut acts = ship.round(&crew(), NOW, &mut duty);
    for (n, op) in ["waiting", "usage", "fleet_machines"]
        .into_iter()
        .enumerate()
    {
        ship.refused = op;
        assert!(
            ship.round(&crew(), NOW + n as u64 + 1, &mut duty)
                .is_empty(),
            "{op}"
        );
    }
    ship.refused = "";
    acts.extend(ship.round(&crew(), NOW + 10, &mut duty));
    let done: Vec<&str> = acts.iter().map(|a| a.0.as_str()).collect();
    assert_eq!(done, ["note", "send"]);
}

#[test]
fn a_letter_taken_off_unanswered_is_told_again() {
    for state in ["gone", "absent"] {
        let mut ship = Ship {
            waiting: json!({ "letters": [letter("lev", "l1", 1)] }),
            answer: json!({ "state": "waiting" }),
            ..Ship::default()
        };
        let mut duty = Duty::default();
        ship.round(&crew(), NOW, &mut duty);
        ship.answer = json!({ "state": state });
        let acts = ship.round(&crew(), NOW + 1, &mut duty);
        assert_eq!(acts.len(), 1, "{state}: {acts:?}");
        assert_eq!(acts[0].1["agent"], "eng");
    }
}

fn asked_to_trust() -> Value {
    json!({ "mira": { "question": "trust", "screen": "Trust this folder?\n> Yes" } })
}

#[test]
fn a_line_at_a_question_is_shown_to_the_engineer_and_the_named_key_is_pressed_once() {
    let mut ship = Ship {
        screens: asked_to_trust(),
        answer: json!({ "state": "waiting" }),
        ..Ship::default()
    };
    let mut duty = Duty::default();
    let acts = ship.round(&crew(), NOW, &mut duty);
    let text = acts[0].1["text"].as_str().unwrap();
    for part in ["Screen of Мира", "Trust this folder?", "press <who>"] {
        assert!(text.contains(part), "{part} in {text}");
    }
    ship.answer = json!({ "state": "completed", "text": "Доверяю.\npress Мира: Down\nнажать Мира: Enter.\nнажать Мира: 2\nнажать Лев: Enter" });
    let acts = ship.round(&crew(), NOW + 1, &mut duty);
    let pressed: Vec<_> = acts.iter().filter(|a| a.0 == "press").collect();
    assert_eq!(
        pressed
            .iter()
            .map(|a| a.1["data"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["\u{1b}[B", "\r", "2"],
        "{acts:?}"
    );
    assert_eq!(
        (&pressed[0].1["agent"], &pressed[0].1["profile"]),
        (&json!("mira"), &json!("p1"))
    );
    let notes: Vec<&str> = acts
        .iter()
        .filter(|a| a.0 == "note")
        .filter_map(|a| a.1["text"].as_str())
        .collect();
    assert_eq!(
        notes,
        [
            "Эли: на экране Мира нажата клавиша Down.",
            "Эли: на экране Мира нажата клавиша Enter.",
            "Эли: на экране Мира нажата клавиша 2."
        ]
    );
}

#[test]
fn after_a_refused_key_nothing_more_is_pressed_there() {
    let mut ship = Ship {
        screens: asked_to_trust(),
        answer: json!({ "state": "waiting" }),
        ..Ship::default()
    };
    let mut duty = Duty::default();
    ship.round(&crew(), NOW, &mut duty);
    ship.refused = "press";
    ship.answer = json!({ "state": "completed", "text": "press Мира: n\npress Мира: Enter" });
    let acts = ship.run(heed, &crew(), NOW + 1, &mut duty);
    assert_eq!(acts.len(), 1, "{acts:?}");
    assert_eq!(acts[0].1["data"], "n");
}

#[test]
fn screens_of_many_agents_fit_in_one_letter() {
    let members: Vec<Value> = (0..9)
        .map(|n| json!({ "id": format!("a{n}"), "kind": "agent", "name": format!("A{n}"), "subscriptionId": "s1" }))
        .chain([json!({ "id": "eng", "kind": "agent", "name": "Эли", "skills": [SKILL] })])
        .collect();
    let mut crew = crew();
    crew["members"] = json!(members);
    let screen = format!("{}> Yes", format!("{}\n", "─".repeat(120)).repeat(19));
    let screens: Value = (0..9)
        .map(|n| {
            (
                format!("a{n}"),
                json!({ "question": "trust", "screen": screen }),
            )
        })
        .collect::<serde_json::Map<_, _>>()
        .into();
    let ship = Ship {
        screens,
        ..Ship::default()
    };
    let acts = ship.round(&crew, NOW, &mut Duty::default());
    let text = acts[0].1["text"].as_str().unwrap();
    // The mailbox takes no letter over 16 KB.
    assert!(text.len() <= 16_384, "{}", text.len());
    assert_eq!(text.matches("> Yes\n(end of the screen").count(), 9);
}

#[test]
fn many_late_letters_still_reach_the_engineer_and_the_rest_come_after_the_first() {
    let letters = |ids: std::ops::Range<usize>| {
        let list: Vec<Value> = ids.map(|n| letter("lev", &format!("l{n}"), 1)).collect();
        json!({ "letters": list })
    };
    let mut ship = Ship {
        waiting: letters(0..300),
        answer: json!({ "state": "completed", "text": "Вижу." }),
        ..Ship::default()
    };
    let mut duty = Duty::default();
    let acts = ship.round(&crew(), NOW, &mut duty);
    let text = acts[0].1["text"].as_str().unwrap();
    // The mailbox takes no letter over 16 KB.
    assert!(text.len() <= 16_384, "{}", text.len());
    ship.waiting = letters(LETTERS_MAX..300);
    let acts = ship.round(&crew(), NOW + 600_000, &mut duty);
    assert_eq!(acts.len(), 1, "{acts:?}");
}

#[test]
fn a_computer_that_was_away_for_a_round_makes_nothing_news() {
    let mut ship = Ship {
        screens: json!({ "mira": { "question": "login" } }),
        ..Ship::default()
    };
    let mut duty = Duty::default();
    assert_eq!(ship.round(&crew(), NOW, &mut duty).len(), 1);
    ship.refused = "screen";
    assert!(ship.round(&crew(), NOW + 1, &mut duty).is_empty());
    ship.refused = "";
    assert!(ship.round(&crew(), NOW + 2, &mut duty).is_empty());

    ship.screens = asked_to_trust();
    ship.answer = json!({ "state": "completed", "text": "Вижу." });
    assert_eq!(ship.round(&crew(), NOW + 3, &mut duty).len(), 1);
    ship.refused = "screen";
    assert!(ship.round(&crew(), NOW + 4, &mut duty).is_empty());
    ship.refused = "";
    assert!(ship.round(&crew(), NOW + 5, &mut duty).is_empty());
}

#[test]
fn esc_stops_a_ticking_turn_only_while_its_letter_waits() {
    let mut ship = Ship {
        waiting: json!({ "letters": [{ "agent": "mira", "id": "l1", "sender": "Капитан", "sinceMs": 1, "busy": true }] }),
        screens: json!({ "mira": { "question": null, "screen": "Thinking (1s)" } }),
        answer: json!({ "state": "waiting" }),
        ..Ship::default()
    };
    let mut duty = Duty::default();
    ship.round(&crew(), NOW, &mut duty);
    ship.screens["mira"]["screen"] = json!("Pondering (900s)");
    ship.answer = json!({ "state": "completed", "text": "press Мира: Enter\npress Мира: Esc" });
    let acts = ship.run(heed, &crew(), NOW + 1, &mut duty);
    let pressed: Vec<_> = acts
        .iter()
        .filter(|a| a.0 == "press")
        .map(|a| &a.1["data"])
        .collect();
    assert_eq!(pressed, [&json!("\u{1b}")], "{acts:?}");

    let mut duty = Duty::default();
    ship.answer = json!({ "state": "waiting" });
    ship.round(&crew(), NOW, &mut duty);
    ship.waiting = json!({ "letters": [] });
    ship.answer = json!({ "state": "completed", "text": "press Мира: Esc" });
    let acts = ship.run(heed, &crew(), NOW + 1, &mut duty);
    assert!(acts.iter().all(|a| a.0 != "press"), "{acts:?}");
}

#[test]
fn a_screen_that_changed_since_the_letter_is_not_pressed() {
    let mut ship = Ship {
        screens: asked_to_trust(),
        answer: json!({ "state": "waiting" }),
        ..Ship::default()
    };
    let mut duty = Duty::default();
    ship.round(&crew(), NOW, &mut duty);
    ship.screens["mira"]["screen"] = json!("Delete everything?\n> Yes");
    ship.answer = json!({ "state": "completed", "text": "press Мира: Enter" });
    let acts = ship.round(&crew(), NOW + 1, &mut duty);
    assert!(acts.iter().all(|a| a.0 != "press"), "{acts:?}");
    let new = acts.iter().find(|a| a.0 == "send").expect("the new screen");
    assert!(
        new.1["text"]
            .as_str()
            .unwrap()
            .contains("Delete everything?")
    );
}

#[test]
fn a_sign_in_is_told_to_the_owner_once_and_never_shown_to_the_engineer() {
    let ship = Ship {
        screens: json!({ "mira": { "question": "login" } }),
        ..Ship::default()
    };
    let mut duty = Duty::default();
    let acts = ship.round(&crew(), NOW, &mut duty);
    assert_eq!(acts.len(), 1, "{acts:?}");
    assert_eq!(
        (acts[0].0.as_str(), acts[0].1["text"].as_str()),
        ("note", Some("Мира: нужен вход."))
    );
    assert!(ship.round(&crew(), NOW + 1, &mut duty).is_empty());
}

#[test]
fn a_late_letter_carries_the_screen_and_a_screen_that_ticks_is_not_news() {
    let mut ship = Ship {
        waiting: json!({ "letters": [letter("mira", "l1", 1)] }),
        screens: json!({ "mira": { "question": null, "screen": "working 1s" } }),
        answer: json!({ "state": "completed", "text": "Вижу." }),
        ..Ship::default()
    };
    let mut duty = Duty::default();
    let acts = ship.round(&crew(), NOW, &mut duty);
    let sent = acts.iter().find(|a| a.0 == "send").unwrap();
    assert!(sent.1["text"].as_str().unwrap().contains("working 1s"));
    ship.screens["mira"]["screen"] = json!("working 601s");
    let again = ship.round(&crew(), NOW + 600_000, &mut duty);
    assert!(again.iter().all(|a| a.0 != "send"), "{again:?}");
}

/// Lev is on a subscription of the joined computer `m1`, Mira on one of this server with a computer left in
/// her record.
fn crew_of_two_computers() -> Value {
    json!({ "locale": "ru", "members": [
        { "id": "eng", "kind": "agent", "name": "Эли", "skills": [SKILL] },
        { "id": "mira", "kind": "agent", "name": "Мира", "subscriptionId": "here", "machineId": "m1" },
        { "id": "lev", "kind": "agent", "name": "Лев", "subscriptionId": "far" },
    ], "subscriptions": [
        { "id": "here", "profileId": "p1", "name": "Здесь", "machineId": "local" },
        { "id": "far", "profileId": "p2", "name": "Там", "machineId": "m1" },
    ] })
}

#[test]
fn a_subscription_of_another_computer_is_not_asked_of_this_server() {
    // providers here knows only its own profiles: another one it answers as not confirmed.
    let ship = Ship {
        usage: json!({ "usage": { "p2": { "confirmed": false } } }),
        machines: json!([]),
        ..Ship::default()
    };
    let acts = ship.round(&crew_of_two_computers(), NOW, &mut Duty::default());
    assert!(acts.is_empty(), "{acts:?}");
}

#[test]
fn a_late_letter_names_its_sender() {
    let mut late = letter("lev", "l1", 1);
    late["sender"] = json!("mira");
    let ship = Ship {
        waiting: json!({ "letters": [late] }),
        ..Ship::default()
    };
    let acts = ship.round(&crew(), NOW, &mut Duty::default());
    let text = acts[0].1["text"].as_str().unwrap();
    assert!(text.contains("for Лев from Мира has waited"), "{text}");
}

#[test]
fn the_computer_of_the_subscription_is_where_the_agent_works() {
    let crew = crew_of_two_computers();
    let machine = |id: &str| {
        let agent = agents(&crew).find(|a| a["id"] == id).unwrap();
        line_of(&crew, agent).unwrap()["machine"].clone()
    };
    assert_eq!(machine("mira"), Value::Null);
    assert_eq!(machine("lev"), json!("m1"));
    let ship = Ship {
        machines: json!([{ "id": "m1", "name": "Mac mini", "revoked": true }]),
        ..Ship::default()
    };
    let acts = ship.round(&crew, NOW, &mut Duty::default());
    let text = acts[0].1["text"].as_str().unwrap();
    assert!(
        text.contains("\"Mac mini\" is not connected, on it: Лев\n"),
        "{text}"
    );
}
