// An excluded member loses access to the meeting for good: the reply that was paused for them is
// closed with the exclusion, so neither a late answer nor a retry can reopen their history.
use super::tests::{agent, answer, members, send, update, user};
use super::*;
use model::Status;

fn without_ada() -> serde_json::Value {
    json!({"type":"members","members":[agent("mira")]})
}

/// Mira and Ada were asked and the work paused: both replies are Paused, journal at version 3.
fn paused() -> (Journal, Principal, Vec<String>) {
    let owner = user("captain");
    let mut log = Journal::default();
    log.update(&owner, update(0, members())).unwrap();
    let sent = log.update(&owner, update(1, send())).unwrap();
    log.update(&owner, update(2, json!({"type":"stop","cause":"paused"})))
        .unwrap();
    let ids = sent.lines.iter().map(|line| line.id.clone()).collect();
    (log, owner, ids)
}

#[test]
fn a_reply_paused_for_an_excluded_member_is_closed_and_takes_no_answer() {
    let (mut log, owner, ids) = paused();
    let after = log.update(&owner, update(3, without_ada())).unwrap();
    assert_eq!(after.lines[2].status, Status::Changed);
    assert_eq!(after.lines[1].status, Status::Paused);
    assert!(after.lines[2].text.is_empty());
    for event in [
        answer(&ids[2], "Late paid answer"),
        json!({"type":"fail","id":ids[2],"cause":"unavailable"}),
    ] {
        assert!(matches!(
            log.update(&owner, update(4, event)),
            Err(Error::Conflict)
        ));
    }
    let kept = &log.meetings[0];
    assert_eq!(kept.version, 4);
    assert_eq!(kept.lines[2].status, Status::Changed);
    assert!(kept.lines[2].text.is_empty());
}

#[test]
fn after_the_resume_the_excluded_member_cannot_answer_or_be_retried_and_the_rest_can() {
    let (mut log, owner, ids) = paused();
    log.update(&owner, update(3, without_ada())).unwrap();
    let resumed = log
        .update(&owner, update(4, json!({"type":"retry","id":ids[1]})))
        .unwrap();
    assert_eq!(resumed.lines[1].status, Status::Pending);
    assert!(matches!(
        log.update(&owner, update(5, answer(&ids[2], "Late"))),
        Err(Error::Conflict)
    ));
    assert!(
        log.update(&owner, update(5, json!({"type":"retry","id":ids[2]})))
            .is_err()
    );
    let done = log
        .update(&owner, update(5, answer(&ids[1], "Still here")))
        .unwrap();
    assert_eq!(done.lines[1].status, Status::Answered);
    assert_eq!(done.lines[1].text, "Still here");
    assert_eq!(done.lines[2].status, Status::Changed);
}
