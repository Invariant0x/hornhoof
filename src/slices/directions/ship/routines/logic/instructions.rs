//! Agent instruction block with the crew-life character and project-selected decision style, compiled for work
//! dispatches through the `instructions.rs` build convention. It reads what `boot.rs` publishes in
//! `app_core::character`; with no character there is no block, and nothing here can fail a dispatch.

use serde_json::Value;

const HEADER: &str = "Character aboard (manners and tone only; the work instructions above and the task order below always take priority, and it never changes what work is done or how)";

const DECISIONS: &str = "Character aboard. Let your temperament, experience and relationships shape your assessment of risks, priorities, trade-offs and actions. Use evidence, respect the assignment and explain important decisions.";

fn header() -> &'static str {
    if app_core::character::decisions() {
        DECISIONS
    } else {
        HEADER
    }
}

/// The block for one agent: header, a newline and the character line, in English; empty otherwise.
pub(super) fn block(id: &str, kind: &str) -> String {
    if kind != "agent" {
        return String::new();
    }
    match app_core::character::of(id) {
        Some(c) => headed(c.line("en")),
        None => String::new(),
    }
}

pub(super) fn headed(line: &str) -> String {
    match line.trim() {
        "" => String::new(),
        line => format!("{}\n{line}", header()),
    }
}

pub(super) fn compile(member: &Value, _lang: &str) -> Result<String, &'static str> {
    let id = member["id"].as_str().map(str::trim).unwrap_or("");
    let kind = member["kind"].as_str().unwrap_or("");
    Ok(if id.is_empty() {
        String::new()
    } else {
        block(id, kind)
    })
}

/// The character registry is process-wide: tests that publish take turns.
#[cfg(test)]
pub(super) static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::TURN;
    use super::*;
    use app_core::character::{Character, publish};
    use serde_json::json;

    fn lines() -> [String; 3] {
        [
            "Patience 2/5, tidiness 4/5, sociability 5/5; early riser; drinks tea; close to Chen".into(),
            "Терпение 2/5, аккуратность 4/5, общительность 5/5; жаворонок; пьёт чай; дружит с Chen".into(),
            "Paciência 2/5, organização 4/5, sociabilidade 5/5; madrugador; bebe chá; próximo de Chen".into(),
        ]
    }

    #[test]
    fn only_agents_get_a_block_in_english_and_without_a_character_nothing() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        publish(vec![
            Character {
                id: "agent-a".into(),
                lines: lines(),
            },
            Character {
                id: "human-h".into(),
                lines: lines(),
            },
        ]);
        let agent = json!({"id": "agent-a", "kind": "agent"});
        let en = compile(&agent, "en").unwrap();
        let (head, line) = en.split_once('\n').expect("header, newline, line");
        assert!(head.starts_with("Character aboard (manners and tone only;"));
        assert!(line.starts_with("Patience 2/5") && !line.contains('\n'));
        for lang in ["ru-RU", "pt-BR", "de"] {
            assert_eq!(compile(&agent, lang).unwrap(), en, "one text for agents");
        }
        // Humans, strangers and missing ids get nothing, and never an error.
        assert_eq!(
            compile(&json!({"id": "human-h", "kind": "human"}), "en"),
            Ok(String::new())
        );
        assert_eq!(
            compile(&json!({"id": "agent-nobody", "kind": "agent"}), "en"),
            Ok(String::new())
        );
        assert_eq!(compile(&json!({"kind": "agent"}), "en"), Ok(String::new()));
        assert_eq!(compile(&Value::Null, "en"), Ok(String::new()));
        publish(Vec::new());
        assert_eq!(
            compile(&agent, "en"),
            Ok(String::new()),
            "no character, no block"
        );
    }

    #[test]
    fn the_character_line_gives_no_orders_and_the_header_keeps_work_first() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        publish(vec![Character {
            id: "agent-a".into(),
            lines: lines(),
        }]);
        let text = compile(&json!({"id": "agent-a", "kind": "agent"}), "en").unwrap();
        for line in lines() {
            let line = line.to_lowercase();
            for banned in [
                "always",
                "must",
                "never",
                "should",
                "всегда",
                "должен",
                "никогда",
                "нужно",
                "sempre",
                "deve",
                "nunca",
                "you ",
                "ты ",
                "você",
            ] {
                assert!(!line.contains(banned), "{banned:?} in {line}");
            }
        }
        assert!(text.split_once('\n').unwrap().0.contains("(") && text.chars().count() < 800);
        publish(Vec::new());
    }
}

#[test]
fn decision_mode_is_an_explicit_project_choice() {
    let _guard = TURN.lock().unwrap();
    app_core::character::set_decisions(true);
    assert_eq!(header(), DECISIONS);
    app_core::character::set_decisions(false);
    assert_eq!(header(), HEADER);
}
