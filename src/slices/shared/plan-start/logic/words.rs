//! The letter with a plan. The page draws the plan as a card under it; a messenger has no card, so under the words
//! it gets the plan in short (`below`), and nobody says yes to what they have not seen.

use super::{CAPTAIN, rows};
use app_platform::words::said_from;
use serde_json::{Value, json};

const SAID: &str = include_str!("../contract/said.json");

/// What `send` of the chat is given: the officer's words, and the plan for who sees no card.
pub(super) fn letter(id: &str, text: &str, plan: &Value, locale: &str) -> Value {
    json!({ "to": CAPTAIN, "id": id, "text": text, "below": in_short(text, plan, locale) })
}

/// The goal, its sub-goals with their number of tasks, the roles and the departments; the whole stands on the card.
fn in_short(text: &str, plan: &Value, locale: &str) -> String {
    let word = |english: &str, value: &str| said_from(SAID, english, locale, &[value]);
    let of = |v: &Value, key: &str| v[key].as_str().unwrap_or_default().trim().to_owned();
    let mut parts = Vec::new();
    // A plan shown without words is told by its title already.
    let title = of(plan, "title");
    if text.trim() != title {
        parts.push(title);
    }
    parts.push(of(plan, "result"));
    let mut roles: Vec<String> = Vec::new();
    for (at, branch) in rows(plan, "branches").enumerate() {
        let count = word("tasks: {}", &rows(branch, "tasks").count().to_string());
        let gap = if at == 0 { "\n" } else { "" };
        parts.push(format!(
            "{gap}{:02} {} · {count}",
            at + 1,
            of(branch, "title")
        ));
        for role in rows(branch, "tasks").map(|task| of(task, "role")) {
            if !role.is_empty() && !roles.contains(&role) {
                roles.push(role);
            }
        }
    }
    let departments: Vec<String> = rows(plan, "departments").map(|d| of(d, "name")).collect();
    for (line, named) in [("Roles: {}", roles), ("Departments: {}", departments)] {
        if !named.is_empty() {
            parts.push(word(line, &named.join(", ")));
        }
    }
    parts.push(said_from(SAID, "To start, answer yes.", locale, &[]));
    parts.retain(|part| !part.is_empty());
    parts.join("\n")
}
