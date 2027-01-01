use super::*;
use std::cell::RefCell;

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

// ----- the gate -----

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
