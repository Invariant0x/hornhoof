//! The walks of the contract: what is settled, the portions of the feed, the sending of heads, the waiting letters.

use super::*;
use std::cell::RefCell;

// ----- settle -----

fn waiting_list() -> Vec<(u32, &'static str)> {
    vec![(1, "a"), (2, "b"), (3, "c")]
}

#[test]
fn a_wait_leaves_the_list_as_it_is() {
    let mut list = waiting_list();
    assert!(settle(&mut list, |x| x.0 == 2, Reply::Wait).is_none());
    assert_eq!(list, waiting_list());
}

#[test]
fn a_done_takes_the_entry_off_and_gives_nothing_back() {
    let mut list = waiting_list();
    assert!(settle(&mut list, |x| x.0 == 2, Reply::Done).is_none());
    assert_eq!(list, [(1, "a"), (3, "c")]);
}

#[test]
fn a_send_takes_the_entry_off_and_gives_it_back_with_the_text() {
    let mut list = waiting_list();
    let out = settle(&mut list, |x| x.0 == 3, Reply::Send("Mira: hi".into()));
    assert_eq!(out, Some(((3, "c"), "Mira: hi".to_owned())));
    assert_eq!(list, [(1, "a"), (2, "b")]);
}

#[test]
fn an_entry_that_is_not_there_any_more_gives_nothing_and_changes_nothing() {
    let mut list = waiting_list();
    for reply in [Reply::Wait, Reply::Done, Reply::Send("x".into())] {
        assert!(settle(&mut list, |x| x.0 == 9, reply).is_none());
    }
    assert_eq!(list, waiting_list());
}

// ----- the portion of the feed -----

#[test]
fn a_portion_is_its_lines_on_200_a_restart_on_410_and_nothing_otherwise() {
    assert!(matches!(
        page::<_, ()>(Ok((200, "lines"))),
        Page::Lines("lines")
    ));
    assert!(matches!(page::<_, ()>(Ok((410, "gone"))), Page::Restart));
    for status in [201, 204, 400, 403, 404, 429, 500, 503] {
        assert!(
            matches!(page::<_, ()>(Ok((status, "x"))), Page::Skip),
            "{status}"
        );
    }
    assert!(matches!(page::<&str, &str>(Err("port down")), Page::Skip));
}

// ----- sending the heads -----

#[test]
fn the_heads_go_out_one_by_one_in_order_one_to_a_key() {
    let items = [("a", 1), ("a", 2), ("b", 3), ("b", 4)];
    let sent = RefCell::new(Vec::new());
    block_on(send_heads(
        &items,
        |i| i.0,
        |_| 0,
        10,
        || false,
        |i| {
            sent.borrow_mut().push(i.1);
            async {}
        },
    ));
    assert_eq!(*sent.borrow(), [1, 3]);
}

#[test]
fn a_pause_before_the_first_head_sends_nothing_and_a_pause_in_the_middle_stops_the_rest() {
    let items = [("a", 1), ("b", 2), ("c", 3)];
    let sent = RefCell::new(Vec::new());
    block_on(send_heads(
        &items,
        |i| i.0,
        |_| 0,
        10,
        || true,
        |i| {
            sent.borrow_mut().push(i.1);
            async {}
        },
    ));
    assert!(sent.borrow().is_empty());
    let sent = RefCell::new(Vec::new());
    block_on(send_heads(
        &items,
        |i| i.0,
        |_| 0,
        10,
        || !sent.borrow().is_empty(),
        |i| {
            sent.borrow_mut().push(i.1);
            async {}
        },
    ));
    assert_eq!(*sent.borrow(), [1]);
}

#[test]
fn a_head_of_the_future_is_not_sent() {
    let items = [("a", 1, 50), ("b", 2, 0)];
    let sent = RefCell::new(Vec::new());
    block_on(send_heads(
        &items,
        |i| i.0,
        |i| i.2,
        10,
        || false,
        |i| {
            sent.borrow_mut().push(i.1);
            async {}
        },
    ));
    assert_eq!(*sent.borrow(), [2]);
}

// ----- the walk over the waiting letters -----

type ReplyFixture = (&'static str, Option<&'static str>);

struct Walk {
    serve: Vec<(u32, Result<(), Gate>)>,
    letters: Vec<(u32, Option<ReplyFixture>)>,
    settled: RefCell<Vec<(u32, Reply)>>,
}

impl Answers for Walk {
    type Item = u32;
    type Served = ();

    fn waiting(&self) -> Vec<u32> {
        self.serve.iter().map(|(item, _)| *item).collect()
    }

    fn serve(&self, item: &u32) -> Result<(), Gate> {
        self.serve
            .iter()
            .find(|(i, _)| i == item)
            .map_or(Err(Gate::Wait), |(_, r)| *r)
    }

    fn letter(&self, item: &u32, _: &()) -> impl Future<Output = Option<Letter>> + Send {
        let found = self
            .letters
            .iter()
            .find(|(i, _)| i == item)
            .and_then(|(_, l)| *l);
        async move {
            found.map(|(state, text)| Letter {
                state: if state == "lost" {
                    "abandoned".to_owned()
                } else {
                    state.to_owned()
                },
                text: text.map(str::to_owned),
                held: state == "held",
                unknown: state == "lost",
            })
        }
    }

    fn settle(&self, item: &u32, reply: Reply) {
        self.settled.borrow_mut().push((*item, reply));
    }
}

#[test]
fn each_letter_is_settled_once_by_what_the_person_and_the_inbox_say() {
    let walk = Walk {
        serve: vec![
            (1, Ok(())),
            (2, Ok(())),
            (3, Err(Gate::NotLinked)),
            (4, Err(Gate::Revoked)),
            (5, Err(Gate::Wait)),
            (6, Ok(())),
            (7, Ok(())),
            (8, Ok(())),
            (9, Ok(())),
        ],
        letters: vec![
            (1, Some(("completed", Some("Done.")))),
            (2, Some(("completed", Some("Done.")))),
            (6, None),
            (7, Some(("queued", None))),
            (8, Some(("held", None))),
            (9, Some(("lost", None))),
        ],
        settled: RefCell::new(Vec::new()),
    };
    block_on(answers_once(&walk));
    assert_eq!(
        *walk.settled.borrow(),
        [
            (1, Reply::Send("Done.".into())),
            (2, Reply::Send("Done.".into())),
            (3, Reply::Done),
            (4, Reply::Done),
            (8, Reply::Held),
            (9, Reply::Unknown),
        ],
        "5 waits for the company, 6 and 7 for the inbox: none is settled"
    );
}

// ----- a portion of a group feed applied to a binding -----

type Line = &'static [(&'static str, &'static str)];

fn field<'a>(line: &'a Line, key: &str) -> Option<&'a str> {
    line.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

const LINES: [Line; 2] = [
    &[("id", "l1"), ("body", "hi"), ("name", "Anna")],
    &[("id", "l2"), ("body", "there"), ("agentId", "mira")],
];

#[test]
fn the_first_portion_only_moves_the_cursor_and_an_empty_one_keeps_it() {
    let (mut after, mut started) = (None, false);
    let mut portion = |cursor: Option<&str>, lines: &[Line]| {
        let cursor = cursor.map(str::to_owned);
        let taken = take_portion(&mut after, &mut started, cursor, lines, "slack", field);
        (taken.len(), after.clone().unwrap_or_default())
    };
    assert_eq!(portion(Some("l2"), &LINES), (0, "l2".into()));
    assert_eq!(portion(Some("l4"), &LINES), (2, "l4".into()));
    assert_eq!(portion(None, &[]), (0, "l4".into()));
}

#[test]
fn a_line_goes_with_its_author_unless_it_came_from_the_service_or_is_empty() {
    let lines: [Line; 6] = [
        LINES[0],
        LINES[1],
        &[("id", "l3"), ("body", "from us"), ("via", "slack")],
        &[("id", "l4"), ("body", "from another"), ("via", "telegram")],
        &[("id", "l5"), ("body", " \n")],
        &[("id", "l6")],
    ];
    let (mut after, mut started) = (None, true);
    let taken = take_portion(&mut after, &mut started, None, &lines, "slack", field);
    let seen: Vec<_> = taken
        .iter()
        .map(|l| (l.id, l.text, l.author, l.agent))
        .collect();
    assert_eq!(
        seen,
        [
            ("l1", "hi", Some("Anna"), None),
            ("l2", "there", None, Some("mira")),
            ("l4", "from another", None, None),
        ]
    );
}
