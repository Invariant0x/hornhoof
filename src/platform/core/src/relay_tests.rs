use super::feed::feed_advance;
use super::*;
use std::{
    cell::RefCell,
    pin::pin,
    sync::Arc,
    task::{Context, Poll, Wake, Waker},
};

fn block_on<F: Future>(future: F) -> F::Output {
    struct Nothing;
    impl Wake for Nothing {
        fn wake(self: Arc<Self>) {}
    }
    let waker = Waker::from(Arc::new(Nothing));
    let mut cx = Context::from_waker(&waker);
    let mut future = pin!(future);
    loop {
        if let Poll::Ready(out) = future.as_mut().poll(&mut cx) {
            return out;
        }
    }
}

fn chars(_: char) -> usize {
    1
}

fn utf16(c: char) -> usize {
    c.len_utf16()
}

// ----- split -----

#[test]
fn a_text_of_whitespace_gives_no_pieces() {
    assert!(split("", 10, chars).is_empty());
    assert!(split(" \n\t ", 10, chars).is_empty());
}

#[test]
fn a_text_of_exactly_the_limit_is_one_piece_and_one_more_is_two() {
    assert_eq!(split("abcde", 5, chars), ["abcde"]);
    assert_eq!(split("abcdef", 5, chars), ["abcde", "f"]);
}

#[test]
fn an_emoji_is_never_cut_and_counts_as_two_units_of_utf16() {
    let pieces = split("ab😀cd", 4, utf16);
    assert_eq!(pieces, ["ab😀", "cd"]);
    assert!(
        pieces
            .iter()
            .all(|p| p.chars().map(utf16).sum::<usize>() <= 4)
    );
}

#[test]
fn an_emoji_that_begins_at_the_4096th_unit_of_utf16_goes_whole_into_the_second_piece() {
    let text = format!("{}😀tail", "a".repeat(4095));
    let pieces = split(&text, 4096, char::len_utf16);
    assert_eq!(pieces.len(), 2);
    assert!(pieces[0].chars().map(char::len_utf16).sum::<usize>() <= 4096);
    assert_eq!(pieces[0], "a".repeat(4095));
    assert!(pieces[1].starts_with('😀'));
    assert_eq!(pieces.concat(), text);
}

#[test]
fn a_line_end_in_the_second_half_is_where_the_piece_ends() {
    assert_eq!(split("abcdef\nghijk", 10, chars), ["abcdef\n", "ghijk"]);
    // In the first half it is not worth a short piece.
    assert_eq!(split("ab\ncdefghijkl", 10, chars), ["ab\ncdefghi", "jkl"]);
}

#[test]
fn the_pieces_joined_are_the_text() {
    let text = "one two\nthree four five\n\nsix seven eight nine ten 😀😀😀 eleven";
    for max in [1, 2, 3, 7, 10, 64] {
        assert_eq!(split(text, max, utf16).concat(), text, "max {max}");
    }
}

#[test]
fn a_character_wider_than_the_limit_goes_alone_and_the_text_still_ends() {
    assert_eq!(split("😀😀", 1, utf16), ["😀", "😀"]);
}

// ----- retry -----

#[test]
fn the_wait_doubles_from_a_second_up_to_a_minute() {
    let waits: Vec<u64> = (0..9).map(backoff).collect();
    assert_eq!(
        waits,
        [1000, 2000, 4000, 8000, 16000, 32000, 60000, 60000, 60000]
    );
    assert_eq!(backoff(u32::MAX), 60_000);
}

#[test]
fn what_the_service_asked_wins_over_the_doubling() {
    assert_eq!(retry_at(10_000, 2, None), 14_000);
    assert_eq!(retry_at(10_000, 2, Some(3)), 13_000);
    assert_eq!(retry_at(10_000, 0, Some(120)), 130_000);
    assert_eq!(retry_at(u64::MAX, 0, Some(u64::MAX)), u64::MAX);
}

// ----- the queue -----

#[test]
fn the_first_entry_of_each_key_is_taken_when_it_is_due_and_the_rest_wait_behind_it() {
    let items = [("a", 1, 0), ("a", 2, 0), ("b", 3, 0), ("b", 4, 0)];
    let heads = due_heads(&items, |i| i.0, |i| i.2, 10);
    assert_eq!(heads.iter().map(|i| i.1).collect::<Vec<_>>(), [1, 3]);
}

#[test]
fn an_entry_of_the_future_is_not_taken_and_holds_those_behind_it() {
    let items = [("a", 1, 50), ("a", 2, 0), ("b", 3, 5)];
    let heads = due_heads(&items, |i| i.0, |i| i.2, 10);
    assert_eq!(heads.iter().map(|i| i.1).collect::<Vec<_>>(), [3]);
    assert!(
        due_heads(&items, |i| i.0, |i| i.2, 60)
            .iter()
            .any(|i| i.1 == 1)
    );
}

// ----- the journal -----

#[test]
fn a_change_is_kept_only_after_it_was_saved() {
    let journal = Journal::new(vec![1]);
    let saved = RefCell::new(Vec::new());
    let out = journal.change(
        |s| {
            saved.borrow_mut().push(s.clone());
            true
        },
        |s| {
            s.push(2);
            "done"
        },
    );
    assert_eq!(out, Ok("done"));
    assert_eq!(saved.into_inner(), [vec![1, 2]]);
    assert_eq!(journal.read(Clone::clone), Ok(vec![1, 2]));
}

#[test]
fn a_failed_save_leaves_the_state_as_it_was() {
    let journal = Journal::new(vec![1]);
    assert_eq!(journal.change(|_| false, |s| s.push(2)), Err(Unavailable));
    assert_eq!(journal.read(Clone::clone), Ok(vec![1]));
}

#[test]
fn a_change_that_changes_nothing_writes_nothing() {
    let journal = Journal::new(vec![1]);
    let writes = RefCell::new(0);
    let out = journal.change(
        |_| {
            *writes.borrow_mut() += 1;
            true
        },
        |s| s.len(),
    );
    assert_eq!(out, Ok(1));
    assert_eq!(*writes.borrow(), 0);
}

// ----- the gate and the answer -----

const ACTIVE: Person = Person {
    active: true,
    owner: false,
};

#[test]
fn no_answer_of_the_company_is_a_wait_and_an_inactive_person_is_revoked() {
    assert_eq!(gate(false, Some(ACTIVE)), Gate::NotLinked);
    assert_eq!(gate(true, None), Gate::Wait);
    let gone = Person {
        active: false,
        owner: true,
    };
    assert_eq!(gate(true, Some(gone)), Gate::Revoked);
    assert_eq!(gate(true, Some(ACTIVE)), Gate::Pass(ACTIVE));
}

#[test]
fn a_completed_letter_is_sent_bare() {
    assert_eq!(
        letter_reply("completed", Some("Done.")),
        Reply::Send("Done.".into())
    );
}

#[test]
fn a_letter_without_text_is_done_and_an_unfinished_one_waits() {
    assert_eq!(letter_reply("completed", None), Reply::Done);
    assert_eq!(letter_reply("completed", Some("  ")), Reply::Done);
    assert_eq!(letter_reply("abandoned", Some("x")), Reply::Done);
    assert_eq!(letter_reply("queued", Some("x")), Reply::Wait);
    assert_eq!(letter_reply("", None), Reply::Wait);
}

// ----- the feed -----

#[test]
fn the_first_portion_only_sets_the_cursor() {
    let (mut after, mut started) = (None, false);
    assert!(!feed_advance(
        &mut after,
        &mut started,
        Some("c1".into()),
        Some("l1".into())
    ));
    assert_eq!((after.as_deref(), started), (Some("c1"), true));
    assert!(feed_advance(
        &mut after,
        &mut started,
        None,
        Some("l2".into())
    ));
    assert_eq!(after.as_deref(), Some("l2"));
    assert!(feed_advance(&mut after, &mut started, None, None));
    assert_eq!(
        after.as_deref(),
        Some("l2"),
        "an empty portion keeps the cursor"
    );
}

#[test]
fn a_restart_begins_at_the_end_again() {
    let (mut after, mut started) = (Some("c".to_owned()), true);
    feed_restart(&mut after, &mut started);
    assert_eq!((after, started), (None, false));
}

#[test]
fn a_line_of_this_service_or_its_own_or_an_empty_one_is_not_carried() {
    assert!(carry(None, "slack", false, "hello"));
    assert!(carry(Some("telegram"), "slack", false, "hello"));
    assert!(!carry(Some("slack"), "slack", false, "hello"));
    assert!(!carry(None, "slack", true, "hello"));
    assert!(!carry(None, "slack", false, " \n"));
    assert_eq!(line_out_id("C1", "g-7"), "g-C1-g-7");
}

// ----- the round -----

#[derive(Default)]
struct Steps {
    paused: RefCell<bool>,
    pause_after: RefCell<Option<usize>>,
    incoming: RefCell<usize>,
    log: RefCell<Vec<&'static str>>,
}

impl Round for Steps {
    fn paused(&self) -> bool {
        *self.paused.borrow()
    }

    fn incoming_once(&self) -> impl Future<Output = bool> + Send {
        let mut left = self.incoming.borrow_mut();
        let ready = *left > 0;
        *left = left.saturating_sub(1);
        self.log.borrow_mut().push("incoming");
        if self
            .pause_after
            .borrow()
            .is_some_and(|n| self.log.borrow().len() >= n)
        {
            *self.paused.borrow_mut() = true;
        }
        async move { ready }
    }

    fn answers_once(&self) -> impl Future<Output = ()> + Send {
        self.log.borrow_mut().push("answers");
        async {}
    }

    fn feed_once(&self) -> impl Future<Output = ()> + Send {
        self.log.borrow_mut().push("feed");
        async {}
    }

    fn send_ready(&self) -> impl Future<Output = ()> + Send {
        self.log.borrow_mut().push("send");
        async {}
    }
}

#[test]
fn a_pause_holds_every_step_of_the_round() {
    let steps = Steps::default();
    *steps.paused.borrow_mut() = true;
    *steps.incoming.borrow_mut() = 3;
    block_on(round(&steps));
    assert!(steps.log.borrow().is_empty());
}

#[test]
fn the_round_runs_the_steps_in_order_and_takes_what_is_ready() {
    let steps = Steps::default();
    *steps.incoming.borrow_mut() = 2;
    block_on(round(&steps));
    assert_eq!(
        *steps.log.borrow(),
        [
            "incoming", "incoming", "incoming", "answers", "feed", "send"
        ]
    );
}

#[test]
fn not_more_than_fifty_incoming_messages_are_taken_in_a_round() {
    let steps = Steps::default();
    *steps.incoming.borrow_mut() = 500;
    block_on(round(&steps));
    let taken = steps
        .log
        .borrow()
        .iter()
        .filter(|s| **s == "incoming")
        .count();
    assert_eq!(taken, 50);
}

#[test]
fn a_pause_in_the_middle_stops_the_taking_of_messages() {
    let steps = Steps::default();
    *steps.incoming.borrow_mut() = 10;
    *steps.pause_after.borrow_mut() = Some(2);
    block_on(round(&steps));
    let taken = steps
        .log
        .borrow()
        .iter()
        .filter(|s| **s == "incoming")
        .count();
    assert_eq!(taken, 2);
}

#[path = "relay_walk_tests.rs"]
mod walk;

#[test]
fn a_paused_company_keeps_a_carried_message_and_a_lasting_refusal_closes_it() {
    use super::{Taken, taken};
    let of = |status, missing| taken::<(), ()>(&Ok((status, ())), missing);
    assert_eq!(of(201, false), Taken::Kept);
    for status in [408, 423, 429, 500, 503] {
        assert_eq!(of(status, false), Taken::Later, "{status}");
    }
    assert_eq!(of(403, false), Taken::Refused);
    assert_eq!(of(404, false), Taken::Refused);
    assert_eq!(of(404, true), Taken::Later);
    assert_eq!(taken::<(), ()>(&Err(()), false), Taken::Later);
}

#[test]
fn the_former_token_comes_back_when_the_state_is_not_saved() {
    let kept = RefCell::new(Some("old".to_owned()));
    let set = |t: Option<&str>| {
        *kept.borrow_mut() = t.map(str::to_owned);
        Ok(())
    };
    let lost = super::with_token(Some("old".to_owned()), Some("new"), set, "no", || {
        Err::<(), _>("storage")
    });
    assert_eq!(
        (lost, kept.borrow().as_deref()),
        (Err("storage"), Some("old"))
    );
    let refused = super::with_token(
        None,
        Some("new"),
        |_| Err(()),
        "no",
        || -> Result<(), _> { unreachable!("nothing changes without the token") },
    );
    assert_eq!(refused, Err("no"));
}
