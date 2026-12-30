use super::*;
use std::cell::RefCell;

/// The board (what is due) and the box, with every other call as it was made.
#[derive(Default)]
struct Ship {
    due: Value,
    /// The letter the box does not take.
    refused: &'static str,
    asked: RefCell<Vec<(String, Value)>>,
}

impl Calls for Ship {
    fn call(&self, _slice: &str, op: &str, input: Value) -> Option<Value> {
        if op == "due" {
            return Some(self.due.clone());
        }
        if op == "send" && input["id"] == self.refused {
            return None;
        }
        self.asked.borrow_mut().push((op.to_owned(), input));
        Some(json!({}))
    }
}

fn ship() -> Ship {
    Ship {
        due: json!({
            "letters": [
                { "agent": "lev", "id": "l1", "text": "Do it", "taskId": "t1" },
                { "agent": "mira", "id": "l2", "text": "Look at the board" },
            ],
        }),
        ..Ship::default()
    }
}

#[test]
fn what_is_due_goes_to_the_box_and_the_board_hears_what_it_has() {
    let ship = ship();
    tick(&ship, false);
    assert_eq!(
        ship.asked.take(),
        [
            (
                "send",
                json!({ "to": ["lev"], "id": "l1", "text": "Do it" })
            ),
            ("sent", json!({ "taskId": "t1", "id": "l1" })),
            (
                "send",
                json!({ "to": ["mira"], "id": "l2", "text": "Look at the board" })
            ),
        ]
        .map(|(op, input)| (op.to_owned(), input))
    );
}

#[test]
fn a_letter_the_box_refuses_is_not_marked_and_holds_back_none() {
    let ship = Ship {
        refused: "l1",
        ..ship()
    };
    tick(&ship, false);
    let asked = ship.asked.take();
    assert!(!asked.iter().any(|a| a.0 == "sent"), "{asked:?}");
    assert_eq!(asked[0].1["id"], "l2");
}

#[test]
fn on_pause_nothing_goes() {
    let ship = ship();
    tick(&ship, true);
    assert!(ship.asked.take().is_empty());
}
