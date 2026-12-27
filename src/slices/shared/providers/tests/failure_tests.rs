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
    let busy = super::super::lane::BUSY;
    assert!(nothing_done(busy, true) && nothing_done(busy, false));
    // A Codex that did not start was given nothing.
    let away = "Could not start the Codex session";
    assert!(nothing_done(away, true) && nothing_done(away, false));
    assert!(!nothing_done("Codex did not return a reply", false));
    // A menu that ignored the paste got no Enter.
    let held = super::super::consent::refusal("other");
    assert!(nothing_done(&held, true) && nothing_done(&held, false));
}

/// A login screen and a refused sign-in close the profile; nothing else does.
#[test]
fn a_lost_sign_in_is_told_by_the_screen_or_by_the_turn() {
    let screen = super::super::consent::refusal("login");
    assert!(signed_out(&screen));
    assert!(signed_out(&marked(Some(Reason::SignIn), "said".into())));
    assert!(!signed_out(&super::super::consent::refusal("trust")));
    assert!(!signed_out(&marked(Some(Reason::Limit), "said".into())));
    assert!(!signed_out("Provider error"));
}
