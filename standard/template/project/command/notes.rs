#[path = "../logic/api.rs"]
mod notes;

#[test]
fn list_is_empty_at_start() {
    assert_eq!(notes::run(&[]), "no notes yet");
}

#[test]
fn add_echoes_the_text() {
    assert_eq!(notes::run(&["add".into(), "milk".into()]), "added: milk");
}

#[test]
fn add_without_text_asks_for_it() {
    assert_eq!(notes::run(&["add".into()]), "give the note text");
}

#[test]
fn unknown_command_is_named() {
    assert!(notes::run(&["x".into()]).contains("unknown command"));
}
