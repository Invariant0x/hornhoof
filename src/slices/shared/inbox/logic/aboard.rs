//! What a person aboard decided (`app_core::living`), taken out of their answer before anybody reads it.

use app_platform::blocks::cut;

/// The answer without its `{"action":"aboard",…}` blocks, and the blocks. A broken one goes too and decides
/// nothing.
pub(super) fn take(answer: &str) -> (String, Vec<String>) {
    let marks = [r#""action":"aboard""#, r#""action": "aboard""#];
    let Some((words, blocks)) = cut(answer, |v| v["action"] == "aboard", &marks) else {
        return (answer.to_owned(), Vec::new());
    };
    let acts = blocks.into_iter().flatten().map(|v| v.to_string());
    (words, acts.collect())
}

#[cfg(test)]
mod tests {
    use super::take;

    const ACT: &str = r#"{"action":"aboard","doing":"tea {hot}","steps":[{"go":"window-1"}]}"#;

    #[test]
    fn a_decision_leaves_the_words_and_other_commands_in_place() {
        let direct = r#"{"action":"direct","text":"ready?","to":"Mira"}"#;
        let fenced = format!("```json\n{direct}\n```");
        for (answer, words) in [
            (ACT.to_owned(), String::new()),
            (format!("Done. {ACT}"), "Done.".to_owned()),
            (format!("Done.\n\n```json\n{ACT}\n```"), "Done.".to_owned()),
            (format!("{ACT}\n{direct}"), direct.to_owned()),
            (format!("{fenced}\n{ACT}"), fenced.clone()),
            (format!("{ACT}\n{fenced}"), fenced.clone()),
            (format!("Done.\n{ACT}\nBye."), "Done.\nBye.".to_owned()),
        ] {
            assert_eq!(take(&answer), (words, vec![ACT.to_owned()]), "{answer}");
        }
    }

    #[test]
    fn a_broken_block_goes_quietly_and_everything_else_stays() {
        let broken = "Done.\n{\"action\": \"aboard\", \"steps\": [}";
        assert_eq!(take(broken), ("Done.".to_owned(), Vec::new()));
        let direct = r#"{"action":"direct","text":"ready?","to":"Mira"}"#;
        let before = format!("{broken}\n{direct}");
        assert_eq!(take(&before), (format!("Done.\n{direct}"), Vec::new()));
        for kept in [
            "Done.\n{\"action\":\"captain\",\"text\":\"hi\"}",
            "A set: {a, b}",
        ] {
            assert_eq!(take(kept), (kept.to_owned(), Vec::new()));
        }
    }
}
