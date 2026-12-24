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
fn a_drop_and_a_done_take_the_entry_off_and_give_nothing_back() {
    for reply in [Reply::Drop, Reply::Done] {
        let mut list = waiting_list();
        assert!(settle(&mut list, |x| x.0 == 2, reply).is_none());
        assert_eq!(list, [(1, "a"), (3, "c")]);
    }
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
    for reply in [
        Reply::Wait,
        Reply::Drop,
        Reply::Done,
        Reply::Send("x".into()),
    ] {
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
                state: state.to_owned(),
                text: text.map(str::to_owned),
            })
        }
    }

    fn agent_name(&self, _: &u32) -> String {
        "Mira".into()
    }

    fn threaded(&self, item: &u32) -> bool {
        *item == 2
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
        ],
        letters: vec![
            (1, Some(("completed", Some("Done.")))),
            (2, Some(("completed", Some("Done.")))),
            (6, None),
            (7, Some(("queued", None))),
        ],
        settled: RefCell::new(Vec::new()),
    };
    block_on(answers_once(&walk));
    assert_eq!(
        *walk.settled.borrow(),
        [
            (1, Reply::Send("Mira: Done.".into())),
            (2, Reply::Send("Done.".into())),
            (3, Reply::Drop),
            (4, Reply::Drop),
            (7, Reply::Wait),
        ],
        "5 waits for the company and 6 for the inbox: neither is settled"
    );
}

// ----- a portion of a group feed applied to a binding -----

struct Line {
    id: Option<&'static str>,
    body: Option<&'static str>,
    text: Option<&'static str>,
    via: Option<&'static str>,
    name: Option<&'static str>,
    agent: Option<&'static str>,
}

fn said(id: &'static str, text: &'static str) -> Line {
    Line {
        id: Some(id),
        body: None,
        text: Some(text),
        via: None,
        name: None,
        agent: None,
    }
}

fn field<'a>(l: &'a Line, path: &[&str]) -> Option<&'a str> {
    match path {
        ["id"] => l.id,
        ["body"] => l.body,
        ["text"] => l.text,
        ["via"] => l.via,
        ["name"] => l.name,
        ["agentId"] => l.agent,
        _ => None,
    }
}

/// Applies a portion; `after`/`started` are the state of the binding, `same` says if it is still the same one.
fn portion<'a>(
    same: bool,
    after: &mut Option<String>,
    started: &mut bool,
    cursor: Option<&str>,
    lines: &'a [Line],
) -> Vec<FeedLine<'a, Line>> {
    let at = Cursor { after, started };
    take_portion(
        same,
        at,
        cursor.map(str::to_owned),
        lines,
        "slack",
        |id| id == "own",
        field,
    )
}

fn ids(taken: &[FeedLine<'_, Line>]) -> Vec<String> {
    taken.iter().map(|l| l.id.to_owned()).collect()
}

#[test]
fn a_binding_that_changed_meanwhile_gives_nothing_and_leaves_the_cursor() {
    let (mut after, mut started) = (Some("c1".to_owned()), true);
    let lines = [said("l1", "hi")];
    let taken = portion(false, &mut after, &mut started, Some("c2"), &lines);
    assert!(taken.is_empty());
    assert_eq!((after.as_deref(), started), (Some("c1"), true));
}

#[test]
fn the_first_portion_only_moves_the_cursor() {
    let lines = [said("l1", "hi"), said("l2", "there")];
    let (mut after, mut started) = (None, false);
    assert!(portion(true, &mut after, &mut started, Some("c9"), &lines).is_empty());
    assert_eq!((after.as_deref(), started), (Some("c9"), true));
    let (mut after, mut started) = (None, false);
    assert!(portion(true, &mut after, &mut started, None, &lines).is_empty());
    assert_eq!(
        (after.as_deref(), started),
        (Some("l2"), true),
        "the last line when no cursor"
    );
}

#[test]
fn a_later_portion_gives_its_lines_and_moves_the_cursor() {
    let lines = [said("l1", "hi"), said("l2", "there")];
    let (mut after, mut started) = (Some("c1".to_owned()), true);
    let taken = portion(true, &mut after, &mut started, Some("c2"), &lines);
    assert_eq!(ids(&taken), ["l1", "l2"]);
    assert_eq!(after.as_deref(), Some("c2"));
}

#[test]
fn a_body_is_read_before_a_text() {
    let mut line = said("l1", "the text");
    line.body = Some("the body");
    let lines = [line];
    let (mut after, mut started) = (None, true);
    let taken = portion(true, &mut after, &mut started, None, &lines);
    assert_eq!(taken[0].text, "the body");
}

#[test]
fn a_line_without_an_id_or_without_a_text_is_skipped() {
    let mut no_id = said("x", "hi");
    no_id.id = None;
    let mut no_text = said("l2", "x");
    no_text.text = None;
    let lines = [no_id, no_text, said("l3", "ok")];
    let (mut after, mut started) = (None, true);
    let taken = portion(true, &mut after, &mut started, None, &lines);
    assert_eq!(ids(&taken), ["l3"]);
}

#[test]
fn what_came_from_the_service_what_it_wrote_and_what_is_empty_is_skipped() {
    let mut from_slack = said("l1", "from us");
    from_slack.via = Some("slack");
    let mut from_other = said("l2", "from another");
    from_other.via = Some("telegram");
    let lines = [
        from_slack,
        from_other,
        said("own", "ours"),
        said("l4", "   "),
        said("l5", "real"),
    ];
    let (mut after, mut started) = (None, true);
    let taken = portion(true, &mut after, &mut started, None, &lines);
    assert_eq!(ids(&taken), ["l2", "l5"]);
}

#[test]
fn the_author_and_the_agent_are_handed_on() {
    let mut line = said("l1", "hi");
    line.name = Some("Anna");
    line.agent = Some("mira");
    let lines = [line, said("l2", "no author")];
    let (mut after, mut started) = (None, true);
    let taken = portion(true, &mut after, &mut started, None, &lines);
    assert_eq!(
        (taken[0].author, taken[0].agent),
        (Some("Anna"), Some("mira"))
    );
    assert_eq!((taken[1].author, taken[1].agent), (None, None));
}
