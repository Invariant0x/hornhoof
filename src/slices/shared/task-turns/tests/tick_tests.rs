use super::*;
use std::cell::RefCell;
use std::collections::BTreeMap;

/// The board (what is due, what it was told) and the mailbox (what was sent, where each letter stands).
#[derive(Default)]
struct Ship {
    due: Vec<Value>,
    /// The letters of tasks held by hand, and what the mailbox was asked to take off.
    held: Vec<Value>,
    withdrawn: RefCell<Vec<Value>>,
    told: RefCell<Vec<Value>>,
    sent: RefCell<Vec<Value>>,
    retold: RefCell<Vec<String>>,
    asked: RefCell<Vec<Value>>,
    /// Letters that lie in one agent\'s box only.
    held_by: BTreeMap<String, String>,
    dropped: RefCell<Vec<Value>>,
    words: RefCell<Vec<Value>>,
    letters: RefCell<BTreeMap<String, Value>>,
}

impl Calls for Ship {
    fn call(&self, slice: &str, op: &str, input: Value) -> Option<Value> {
        match (slice, op) {
            ("shared/assignments", "due") => {
                Some(json!({ "letters": self.due, "held": self.held }))
            }
            ("shared/inbox", "tell") => {
                self.words.borrow_mut().push(input);
                Some(json!({}))
            }
            ("shared/inbox", "withdraw") => {
                self.withdrawn.borrow_mut().push(input);
                Some(json!({ "withdrawn": 1 }))
            }
            ("shared/assignments", "turn") => {
                self.told.borrow_mut().push(input);
                Some(json!({ "outcome": "written" }))
            }
            ("shared/inbox", "answer") => {
                self.asked.borrow_mut().push(input.clone());
                let letters = self.letters.borrow();
                let answers: Vec<Value> = input["requestIds"]
                    .as_array()?
                    .iter()
                    .map(|id| {
                        let id = id.as_str().unwrap_or_default();
                        let theirs = self.held_by.get(id).is_none_or(|a| input["agent"] == **a);
                        let held = letters.get(id).filter(|_| theirs).cloned();
                        held.unwrap_or_else(|| json!({ "state": "absent" }))
                    })
                    .collect();
                Some(json!({ "answers": answers }))
            }
            ("shared/inbox", "taken") => {
                self.dropped.borrow_mut().push(input);
                Some(json!({ "taken": true }))
            }
            ("shared/inbox", "send") => {
                let id = input["id"].as_str()?.to_owned();
                // As the mailbox: a task goes with the kind of its turn or not at all.
                let turn = input["task"]["turn"].as_str();
                if id == "refused" || (input.get("task").is_some() && !matches!(turn, Some("work")))
                {
                    return None;
                }
                // A letter already there is not put twice: it gets the new words.
                if self.letters.borrow().contains_key(&id) {
                    self.retold.borrow_mut().push(id.clone());
                } else {
                    self.sent.borrow_mut().push(input);
                }
                self.letters
                    .borrow_mut()
                    .insert(id, json!({ "state": "waiting" }));
                Some(json!({ "state": "waiting" }))
            }
            _ => None,
        }
    }
}

impl Ship {
    fn of(due: Vec<Value>) -> Self {
        Self {
            due,
            ..Self::default()
        }
    }
    fn stands(&self, id: &str, letter: Value) {
        self.letters.borrow_mut().insert(id.into(), letter);
    }
    fn sent_ids(&self) -> Vec<String> {
        let sent = self.sent.borrow();
        sent.iter()
            .map(|l| l["id"].as_str().unwrap().into())
            .collect()
    }
    fn ends(&self) -> Vec<String> {
        let told = self.told.borrow();
        told.iter()
            .map(|t| t["end"].as_str().unwrap().into())
            .collect()
    }
}

fn letter(id: &str, agent: &str, send: &str) -> Value {
    json!({ "taskId": format!("t-{id}"), "agent": agent, "id": id, "text": "Do it", "send": send, "turn": "work", "taken": false })
}

#[test]
fn a_free_agent_gets_one_letter_and_a_restart_adds_none() {
    let ship = Ship::of(vec![
        letter("a", "dev", "free"),
        letter("b", "dev", "free"),
        letter("c", "qa", "free"),
        letter("d", "pm", "never"),
    ]);
    for _ in 0..3 {
        // Nothing is kept between ticks: each is as the first one after a restart.
        tick(&ship, false);
    }
    assert_eq!(ship.sent_ids(), ["a", "c"]);
    assert_eq!(
        ship.sent.borrow()[0]["task"],
        json!({"id": "t-a", "turn": "work"})
    );
}

#[test]
fn the_waiting_letters_of_held_tasks_are_taken_off_even_while_paused() {
    let ship = Ship {
        held: vec![
            json!({"agent": "dev", "id": "a"}),
            json!({"agent": "qa", "id": "b"}),
            json!({"agent": "dev", "id": "c"}),
        ],
        ..Ship::default()
    };
    tick(&ship, true);
    assert_eq!(
        *ship.withdrawn.borrow(),
        [
            json!({"agent": "dev", "ids": ["a", "c"]}),
            json!({"agent": "qa", "ids": ["b"]}),
        ]
    );
}

#[test]
fn nothing_is_sent_while_the_company_is_paused_or_the_agent_has_a_waiting_letter() {
    let ship = Ship::of(vec![letter("a", "dev", "free"), letter("b", "dev", "free")]);
    tick(&ship, true);
    ship.stands("b", json!({ "state": "waiting" }));
    tick(&ship, false);
    assert!(ship.sent_ids().is_empty());
    assert_eq!(ship.ends(), ["started"]);
}

#[test]
fn a_letter_that_waits_for_its_copy_holds_back_no_other_of_its_agent() {
    let ship = Ship::of(vec![letter("a", "dev", "free"), letter("b", "dev", "free")]);
    ship.stands("a", json!({ "state": "waiting", "reason": "storage" }));
    tick(&ship, false);
    assert_eq!(ship.sent_ids(), ["b"]);
}

#[test]
fn an_answer_a_lost_reply_and_a_given_up_letter_are_told_to_the_board() {
    let ship = Ship::of(vec![
        letter("a", "dev", "free"),
        letter("b", "qa", "never"),
        letter("c", "pm", "free"),
    ]);
    ship.stands(
        "a",
        json!({ "state": "completed", "text": "Report", "handIn": {"outcome": "taken"} }),
    );
    ship.stands("b", json!({ "state": "completed" }));
    ship.stands("c", json!({ "state": "gone", "reason": "turns_lost" }));
    tick(&ship, false);
    assert!(ship.sent_ids().is_empty());
    assert_eq!(ship.ends(), ["answered", "gone", "gone"]);
    assert_eq!(ship.told.borrow()[2]["why"], "turns_lost");
    let first = &ship.told.borrow()[0];
    assert_eq!(
        (&first["answer"], &first["handIn"]["outcome"]),
        (&json!("Report"), &json!("taken"))
    );
    // Only the reply that is now on the board is taken out of the box.
    assert_eq!(*ship.dropped.borrow(), [json!({"agent": "dev", "id": "a"})]);
}

#[test]
fn a_letter_the_box_does_not_take_holds_back_none_behind_it() {
    let ship = Ship::of(vec![
        letter("refused", "mira", "free"),
        letter("b", "mira", "free"),
        letter("c", "mira", "free"),
    ]);
    tick(&ship, false);
    tick(&ship, false);
    assert_eq!(ship.sent_ids(), ["b"]);
}

#[test]
fn a_letter_that_asks_for_a_decision_goes_as_a_plain_one() {
    // It names its task and no turn: the mailbox refuses a task without one, and the agent's queue stood.
    let decide = json!({ "taskId": "t", "agent": "mira", "id": "d", "text": "Decide", "send": "free", "taken": true });
    let ship = Ship::of(vec![decide]);
    tick(&ship, false);
    tick(&ship, false);
    assert_eq!(ship.sent_ids(), ["d"]);
    assert!(ship.sent.borrow()[0].get("task").is_none());
}

#[test]
fn the_button_puts_the_due_letter_once_and_nothing_while_paused() {
    let ship = Ship::of(vec![letter("a", "dev", "never")]);
    assert!(run_now(&ship, true, json!({})).is_err());
    run_now(&ship, false, json!({})).unwrap();
    // Pressed again, or after the tick was first: the letter is there, which is what was asked.
    run_now(&ship, false, json!({})).unwrap();
    // A remark is not in the letter that waits: it must not be lost without a word.
    assert!(run_now(&ship, false, json!({ "remark": "Fix it" })).is_err());
    assert_eq!(ship.sent_ids(), ["a"]);
    assert!(run_now(&Ship::default(), false, json!({})).is_err());
}

#[test]
fn a_tick_asks_each_box_once() {
    let ship = Ship::of(vec![
        letter("a", "dev", "never"),
        letter("b", "qa", "never"),
        letter("c", "dev", "never"),
    ]);
    tick(&ship, false);
    let asked: Vec<_> = ship
        .asked
        .borrow()
        .iter()
        .map(|a| a["requestIds"].clone())
        .collect();
    assert_eq!(asked, [json!(["a", "c"]), json!(["b"])]);
}

#[test]
fn a_letter_put_to_another_assignee_is_not_doubled_and_its_answer_is_read() {
    let mut both = letter("a", "dev", "free");
    both["also"] = json!(["qa"]);
    let mut ship = Ship::of(vec![both]);
    ship.held_by.insert("a".into(), "qa".into());
    ship.stands("a", json!({ "state": "waiting" }));
    tick(&ship, false);
    assert!(ship.sent_ids().is_empty());
    assert!(
        run_now(&ship, false, json!({})).is_err(),
        "asked for dev, held by qa"
    );
    ship.stands("a", json!({ "state": "completed", "text": "Report" }));
    tick(&ship, false);
    assert_eq!(ship.told.borrow().last().unwrap()["agent"], "qa");
}

/// The remark of the owner's button is in its letter only: the board's words do not go over it.
#[test]
fn the_waiting_letter_of_the_button_keeps_its_words() {
    let ship = Ship::of(vec![letter("a", "dev", "never"), letter("b", "qa", "free")]);
    ship.stands("a", json!({ "state": "waiting" }));
    ship.stands("b", json!({ "state": "waiting" }));
    tick(&ship, false);
    assert_eq!(*ship.retold.borrow(), ["b"]);
}

#[test]
fn a_letter_of_the_board_nobody_can_account_for_is_told_to_the_captain() {
    let mut asks = letter("a", "dev", "free");
    asks.as_object_mut().unwrap().remove("taskId");
    asks.as_object_mut().unwrap().remove("turn");
    let ship = Ship::of(vec![asks]);
    ship.stands("a", json!({ "state": "gone", "reason": "outcome_unknown" }));
    tick(&ship, false);
    assert_eq!(ship.words.borrow()[0]["person"], "captain");
    assert_eq!(ship.words.borrow()[0]["id"], "a-lost");
    assert!(ship.sent_ids().is_empty() && ship.ends().is_empty());
}
