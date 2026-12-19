//! Правила среза `workspace/notes`: добавить заметку и показать список.

pub fn run(args: &[String]) -> String {
    match args.first().map(String::as_str) {
        Some("add") if args.len() > 1 => format!("добавлено: {}", args[1..].join(" ")),
        Some("add") => "укажите текст заметки".to_string(),
        Some("list") | None => "заметок пока нет".to_string(),
        Some(other) => format!("неизвестная команда: {other}"),
    }
}
