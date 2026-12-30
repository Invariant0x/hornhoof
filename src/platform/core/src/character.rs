//! Process-wide compact shipboard character of each crew member.
//!
//! Only `directions/ship/routines` publishes it, from its persisted crew-life state
//! (server-side, so it never depends on a browser window being open). Work
//! slices such as `shared/crew` may add it to an agent's instructions as a
//! block about tone, or decision style when the project opted in. The text must never contain
//! orders: professional instructions always win over character.

use std::collections::BTreeMap;
use std::sync::RwLock;

/// Upper bound for one published line, in characters.
pub const MAX_LINE: usize = 600;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Character {
    pub id: String,
    /// One compact line per language, `[en, ru, pt-BR]`, at most [`MAX_LINE`] characters.
    pub lines: [String; 3],
}

impl Character {
    /// The line for a language tag (`"ru"`, `"pt-BR"`, `"pt"` …), English otherwise.
    pub fn line(&self, lang: &str) -> &str {
        let tag = lang.to_ascii_lowercase();
        let index = if tag.starts_with("ru") {
            1
        } else if tag.starts_with("pt") {
            2
        } else {
            0
        };
        &self.lines[index]
    }
}

static DECISIONS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn set_decisions(enabled: bool) {
    DECISIONS.store(enabled, std::sync::atomic::Ordering::Release);
}
pub fn decisions() -> bool {
    DECISIONS.load(std::sync::atomic::Ordering::Acquire)
}

static GAME: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
/// The game mode of the crew record; only `shared/crew`, its owner, publishes it.
pub fn set_game(on: bool) {
    GAME.store(on, std::sync::atomic::Ordering::Release);
}
pub fn game() -> bool {
    GAME.load(std::sync::atomic::Ordering::Acquire)
}
/// Whether the crew's own life stands: at the ship's pause and with the game mode off.
pub fn still(paused: bool) -> bool {
    paused || !game()
}

static CREW: RwLock<BTreeMap<String, Character>> = RwLock::new(BTreeMap::new());

/// Replaces the published set. Over-long lines are cut at a character boundary.
pub fn publish(people: Vec<Character>) {
    let next = people
        .into_iter()
        .map(|mut c| {
            for line in &mut c.lines {
                if line.chars().count() > MAX_LINE {
                    *line = line.chars().take(MAX_LINE).collect();
                }
            }
            (c.id.clone(), c)
        })
        .collect();
    if let Ok(mut slot) = CREW.write() {
        *slot = next;
    }
}

/// The published character of one member.
pub fn of(id: &str) -> Option<Character> {
    CREW.read().ok().and_then(|m| m.get(id).cloned())
}

/// Whether the portrait is a woman's (`female` of the page).
pub fn portrait_is_female(avatar: u64) -> bool {
    ((avatar / 5) % 5).is_multiple_of(2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publish_replaces_cuts_and_picks_the_language() {
        let long = "x".repeat(MAX_LINE + 5);
        publish(vec![Character {
            id: "mira".into(),
            lines: ["calm".into(), "спокойна".into(), long],
        }]);
        let c = of("mira").unwrap();
        assert_eq!(c.line("ru-RU"), "спокойна");
        assert_eq!(c.line("de"), "calm");
        assert_eq!(c.line("pt-BR").chars().count(), MAX_LINE);
        publish(Vec::new());
        assert_eq!(of("mira"), None);
    }
}
