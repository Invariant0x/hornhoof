//! What every turn of a crew's agent is told, whichever road it came by.

/// The chosen language by name; a code without a name here stands for itself.
fn language_name(locale: &str) -> &str {
    match locale {
        l if l.starts_with("ru") => "Russian",
        l if l.starts_with("pt") => "Brazilian Portuguese",
        l if l.starts_with("en") => "English",
        l => l,
    }
}

/// A language code such as `ru` or `zh-Hant`: it goes into a prompt, so nothing else does.
pub fn is_language(code: &str) -> bool {
    !code.is_empty()
        && code.len() <= 16
        && code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// How an agent writes to people, written once: the product's wish, every turn gets it with the rules.
const WRITING: &str = "Write to people and to each other as a person with your own character, in their language, without em or en dashes or angle quotation marks.";

/// [`WRITING`], with the captain's language when one is chosen.
pub fn talk_line(locale: &str) -> String {
    // Nothing chosen is not a choice of English.
    match locale {
        "" => WRITING.to_owned(),
        l => format!("{WRITING} The captain's language: {}.", language_name(l)),
    }
}

/// Every turn gets this with the rules, a talk's and a task's: a program that sends a long command to the
/// background would otherwise end the turn on "waiting".
pub const ONE_ANSWER: &str = "Your answer is read once, when your turn ends: what a command or a timer of yours brings later reaches nobody.";

/// Where the server lays out the canon of new projects at its start; the rules below name it.
pub const CANON_DIR: &str = "/tmp/hornhoof-canon";

/// Where an agent finds what it reads only when a turn needs it.
pub const DOCS_DIR: &str = "/tmp/hornhoof-docs";

/// Writes one of those files, the same for every agent: at the program's start and wherever a turn that names it is
/// put together, so that one gone from `/tmp` is back. A file that already says this is left alone.
pub fn lay(name: &str, text: &str) {
    let dir = std::path::Path::new(DOCS_DIR);
    if std::fs::read(dir.join(name)).is_ok_and(|held| held == text.as_bytes()) {
        return;
    }
    let laid = std::fs::create_dir_all(dir).and_then(|()| std::fs::write(dir.join(name), text));
    if laid.is_err() {
        eprintln!("app-server: {DOCS_DIR}/{name} was not written");
    }
}

/// The owner's two rules: every turn gets them, whatever it is about, and no task repeats them.
pub const RULES: &str = "Two rules for work that makes or changes a project; everything else is yours to decide.
Keep the architecture you work in.
Build a new project in the agreed architecture (vertical slices, any subject and language, a screen only where people need one): `node /tmp/hornhoof-canon/project.mjs` tells how to begin, the canon is /tmp/hornhoof-canon/canon-for-projects.md, `node /tmp/hornhoof-canon/project.mjs check DIR` is its whole check of a project and its release; the tests in standard/ belong to the canon.";

/// The owner's wish for every agent's work.
pub const TOOLS: &str = "Use professional tools that already exist: install and use them, improve one that falls short, and make your own only when none fits.";

#[cfg(test)]
mod tests {
    use super::talk_line;

    #[test]
    fn only_a_chosen_language_is_named() {
        assert!(talk_line("").contains("in their language,"));
        assert!(!talk_line("").contains("English"));
        assert!(talk_line("ru").contains("Russian"));
        assert!(talk_line("en").contains("English"));
    }
}
