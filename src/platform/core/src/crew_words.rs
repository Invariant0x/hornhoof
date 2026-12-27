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

/// The one line on language that every turn gets with the rules.
pub fn talk_line(locale: &str) -> String {
    // Nothing chosen is not a choice of English.
    if locale.is_empty() {
        return "Write to people in the language they write to you in, whatever language this text or the code is in, unless a person asks for another.".to_owned();
    }
    format!(
        "Write to people and to each other in {}, whatever language this text or the code is in, unless a person asks for another.",
        language_name(locale)
    )
}

/// Every turn gets this with the rules, a talk's and a task's: a program that sends a long command to the
/// background would otherwise end the turn on "waiting".
pub const ONE_ANSWER: &str = "Your answer is read once, when your turn ends: what a command or a timer of yours brings later reaches nobody, so stay in the turn until what you wait for has ended.";

/// Where the server lays out the canon of new projects at its start; the rules below name it.
pub const CANON_DIR: &str = "/tmp/hornhoof-canon";

/// The owner's two rules: every turn gets them, whatever it is about, and no task repeats them.
pub const RULES: &str = "Two rules, everything else is yours to decide. Both concern only work that makes or changes a project, not an answer or a document.
Keep the architecture you work in.
Build a new project in the agreed architecture, vertical slices, whatever it is about, in any language, with a screen only where people need one: `node /tmp/hornhoof-canon/project.mjs` tells how to begin one, the canon is /tmp/hornhoof-canon/canon-for-projects.md. `node /tmp/hornhoof-canon/project.mjs check DIR` is the canon's whole check of a project, for its release too; the tests in standard/ belong to the canon.";

#[cfg(test)]
mod tests {
    use super::talk_line;

    #[test]
    fn only_a_chosen_language_is_named() {
        assert!(talk_line("").contains("in the language they write to you in,"));
        assert!(!talk_line("").contains("English"));
        assert!(talk_line("ru").contains("in Russian,"));
        assert!(talk_line("en").contains("in English,"));
    }
}
