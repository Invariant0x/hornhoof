#[path = "../logic/api.rs"]
mod notes;

#[test]
fn list_is_empty_at_start() {
    assert_eq!(notes::run(&[]), "заметок пока нет");
}

#[test]
fn add_echoes_the_text() {
    assert_eq!(notes::run(&["add".into(), "молоко".into()]), "добавлено: молоко");
}

#[test]
fn add_without_text_asks_for_it() {
    assert_eq!(notes::run(&["add".into()]), "укажите текст заметки");
}

#[test]
fn unknown_command_is_named() {
    assert!(notes::run(&["x".into()]).contains("неизвестная команда"));
}
