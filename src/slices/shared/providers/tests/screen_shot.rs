use super::{Redactor, shot};

#[test]
fn the_whole_screen_is_answered_with_its_secrets_masked() {
    let talk = "  ┃  my words, key-of-this-line\n  ┃  the answer\n";
    let box_at_the_bottom = "  ┃  Ask anything\n";
    let screen = format!("{talk}{}{box_at_the_bottom}\n\n", "\n".repeat(30));
    let told = shot(None, &screen, &Redactor::new(&["key-of-this-line"]));
    let shown = told["screen"].as_str().unwrap();
    assert!(shown.contains("the answer") && shown.contains("Ask anything"));
    assert!(!shown.contains("key-of-this-line"));
    assert!(shown.ends_with("Ask anything"));
}
