//! What every turn of a crew's agent is told, whichever road it came by.

/// The name of the crew's language: what a letter of the ship asks the answer in.
pub fn language_name(locale: &str) -> &'static str {
    match locale {
        l if l.starts_with("ru") => "Russian",
        l if l.starts_with("pt") => "Portuguese",
        _ => "English",
    }
}

/// Where the server lays out the canon of new projects at its start; the rules below name it.
pub const CANON_DIR: &str = "/tmp/hornhoof-canon";

/// The owner's two rules: every turn gets them, whatever it is about, and no task repeats them.
pub const RULES: &str = "Two rules, everything else is yours to decide. Both concern only work that makes or changes a project, not an answer or a document.
Keep the architecture you work in.
Build a new project in the agreed architecture, vertical slices, whatever it is about: `node /tmp/hornhoof-canon/project.mjs` tells how to begin and check one, the canon is /tmp/hornhoof-canon/canon-for-projects.md.";
