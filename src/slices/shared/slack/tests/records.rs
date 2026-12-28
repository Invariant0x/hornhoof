//! What the state of the slice keeps by itself.

use super::super::model::{App, State};

#[test]
fn another_workspace_needs_the_owners_consent_anew() {
    let mut state = State::default();
    state.set_app(
        App {
            team_id: "T1".into(),
            ..Default::default()
        },
        1,
    );
    state.consent.send = true;
    state.set_app(
        App {
            team_id: "T2".into(),
            ..Default::default()
        },
        2,
    );
    assert!(!state.consent.send);
}
