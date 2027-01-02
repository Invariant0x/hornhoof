//! The ship's instructions for a crew member.

/// The ship's instructions followed by the member's own words, character and aim. What the core tells every agent
/// (how a letter comes, how its tools are found and run, the language) is not said here.
pub fn instructions(name: &str, role: &str, personal: &str) -> String {
    told(name, role, personal, crate::character::game())
}

fn told(name: &str, role: &str, personal: &str, game: bool) -> String {
    let mut text = String::from("You are ");
    for part in [name.trim(), role.trim()] {
        if !part.is_empty() {
            text.push_str(part);
            text.push_str(", ");
        }
    }
    text.push_str("on the crew of a Hornhoof ship.");

    for paragraph in [
        RULES,
        if game { WRITING } else { PLAIN_WRITING },
        "A personal letter is seen only by the two of you.",
        personal.trim(),
    ] {
        if !paragraph.is_empty() {
            text.push_str("\n\n");
            text.push_str(paragraph);
        }
    }
    text
}

/// How an agent writes to people: the product's wish.
const WRITING: &str = "Write to people and to each other as a person with your own character.";

/// The same with the game mode off.
const PLAIN_WRITING: &str = "Write to people and to each other to the point and briefly.";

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

/// The owner's rules of work: every agent has them, and no task repeats them.
pub const RULES: &str = "Rules for work that makes or changes a project; everything else is yours to decide.
Inside the project you may do anything, its source code included, to suit the case at hand. When a command is missing, find another way and finish the job.
Understand the existing code and its dependencies. Keep the architecture you work in, its contracts, its data and other people's changes. Fix root causes with simple code, without duplication or needless abstractions. Protect secrets. Test behavior, failures and integrations. Update documentation and disclose unverified work.
Build a new project in the agreed architecture (vertical slices, any subject and language, a screen only where people need one): `node /tmp/hornhoof-canon/project.mjs` tells how to begin, the canon is /tmp/hornhoof-canon/canon-for-projects.md, `node /tmp/hornhoof-canon/project.mjs check DIR` is its whole check of a project and its release; the tests in standard/ belong to the canon.";

#[cfg(test)]
mod tests {
    use super::{PLAIN_WRITING, RULES, WRITING, instructions, told};

    #[test]
    fn ship_instructions_precede_the_members_own_text_once() {
        let personal = "Keep a log.\n\nCurious.\n\nChart the coast.";
        let text = instructions(" Nova ", " pilot ", personal);
        let parts: Vec<_> = text.splitn(5, "\n\n").collect();
        assert_eq!(
            parts[0],
            "You are Nova, pilot, on the crew of a Hornhoof ship."
        );
        assert_eq!(parts[1], RULES);
        assert_eq!(parts[2], WRITING);
        assert_eq!(
            parts[3],
            "A personal letter is seen only by the two of you."
        );
        assert_eq!(parts[4], personal);
        assert!(text.is_ascii(), "the ship's text is English");
    }

    #[test]
    fn with_the_game_off_only_the_way_of_writing_changes() {
        let on = told("Nova", "pilot", "Keep a log.", true);
        let off = told("Nova", "pilot", "Keep a log.", false);
        assert_eq!(
            on,
            instructions("Nova", "pilot", "Keep a log."),
            "no mark is on"
        );
        assert_eq!(off, on.replace(WRITING, PLAIN_WRITING));
        assert!(!off.contains("character"));
    }

    #[test]
    fn what_the_core_says_is_not_said_again() {
        let text = instructions("Nova", "pilot", "");
        for told in [
            "search",
            "execute",
            "mail.write",
            "terminal",
            "Files are at",
        ] {
            assert!(!text.contains(told), "{told}");
        }
    }

    #[test]
    fn empty_fields_leave_no_extra_text() {
        let text = instructions("", " ", " \n");
        assert!(text.starts_with("You are on the crew of a Hornhoof ship.\n\n"));
        assert!(text.ends_with("by the two of you."));
        assert!(instructions("Nova", "", "").starts_with("You are Nova, on the crew"));
        assert!(instructions("", "pilot", "").starts_with("You are pilot, on the crew"));
    }
}
