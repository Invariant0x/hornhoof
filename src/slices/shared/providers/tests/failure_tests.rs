use super::*;

#[test]
fn only_a_turn_with_nothing_done_is_given_again() {
    let waits = waits(1_796_540_400, "You've hit your weekly limit · resets Dec 6");
    assert_eq!(waiting(&waits).unwrap().0, 1_796_540_400);
    assert!(nothing_done(&waits, true) && nothing_done(&waits, false));
    let chat = marked(Some(Reason::Limit), "limit".into());
    assert!(nothing_done(&chat, false) && !nothing_done(&chat, true));
    let worked = left(true, None, Some(Reason::Limit), "limit".into());
    assert!(!nothing_done(&worked, false) && !nothing_done(&worked, true));
    assert_eq!(of(&worked), None);
    // Its mark comes off, or the letter that waits for room would never be given again.
    let busy = super::super::places::BUSY;
    assert!(nothing_done(busy, true) && nothing_done(busy, false));
    assert!(!nothing_done("Codex did not return a reply", false));
    // A console that waits for its owner was given nothing.
    let held = super::super::consent::waits_for_owner();
    assert!(nothing_done(&held, true) && nothing_done(&held, false));
}
