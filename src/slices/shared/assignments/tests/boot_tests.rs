use super::*;
use axum::http::StatusCode;

fn refused(message: &str) -> Committed {
    Err((StatusCode::FORBIDDEN, message.to_string()))
}

#[test]
fn a_failed_handoff_commit_is_logged_once_per_kind() {
    let mut reported = Reported::new();
    let first = reported
        .note(&refused("rights"))
        .expect("the first failure of a kind is logged");
    assert!(first.contains("403") && first.contains("rights"), "{first}");
    assert_eq!(
        reported.note(&refused("rights")),
        None,
        "the same kind is not logged again"
    );
    assert_eq!(reported.note(&refused("rights")), None);
    let other = reported
        .note(&refused("revision"))
        .expect("a different kind is logged");
    assert!(other.contains("revision"), "{other}");
    let status = reported.note(&Err((StatusCode::CONFLICT, "rights".to_string())));
    assert!(
        status.is_some_and(|line| line.contains("409")),
        "the same text with another status is another kind"
    );
}

#[test]
fn a_success_clears_the_list_so_a_returning_fault_is_logged_again() {
    let mut reported = Reported::new();
    assert!(reported.note(&refused("rights")).is_some());
    assert_eq!(reported.note(&Ok(Some(7))), None);
    assert_eq!(reported.note(&Ok(None)), None);
    assert!(
        reported.note(&refused("rights")).is_some(),
        "the fault came back after a success"
    );
}

#[test]
fn a_commit_that_changed_nothing_is_not_a_failure() {
    let mut reported = Reported::new();
    assert_eq!(reported.note(&Ok(None)), None);
    assert_eq!(reported.note(&Ok(Some(1))), None);
}
