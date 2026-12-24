//! Rules of slice `shared/notes`: add a note and show the list.

pub fn run(args: &[String]) -> String {
    match args.first().map(String::as_str) {
        Some("add") if args.len() > 1 => format!("added: {}", args[1..].join(" ")),
        Some("add") => "give the note text".to_string(),
        Some("list") | None => "no notes yet".to_string(),
        Some(other) => format!("unknown command: {other}"),
    }
}
