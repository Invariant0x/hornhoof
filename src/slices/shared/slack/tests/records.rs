//! What the state of the slice keeps by itself.

use super::super::model::{App, State, under};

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

#[test]
fn a_line_is_signed_and_a_file_stays_a_line_of_its_own() {
    assert_eq!(under("Mira", "from Mira"), "Mira: from Mira");
    assert_eq!(under("", "from Mira"), "from Mira");
    let file = format!("{}report.pdf", app_platform::ports::incoming::LINE);
    assert_eq!(under("Mira", &file), format!("Mira:\n{file}"));
    assert_eq!(under("Mira", "## Plan"), "Mira:\n## Plan");
}
