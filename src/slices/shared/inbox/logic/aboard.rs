//! What a person aboard decided (`app_core::living`), taken out of their answer before anybody reads it. So is the
//! block that says nothing: an answer of it alone is empty, and an empty answer is no message.

use app_platform::blocks::cut;

/// The answer without its `{"action":"aboard",…}` and `{"action":"silent"}` blocks, and the decisions. A broken
/// one goes too and decides nothing.
pub(super) fn take(answer: &str) -> (String, Vec<String>) {
    let marks = [
        r#""action":"aboard""#,
        r#""action": "aboard""#,
        r#""action":"silent""#,
        r#""action": "silent""#,
    ];
    let ours = |v: &serde_json::Value| v["action"] == "aboard" || v["action"] == "silent";
    let Some((words, blocks)) = cut(answer, ours, &marks) else {
        return (answer.to_owned(), Vec::new());
    };
    let acts = blocks.into_iter().flatten();
    let acts = acts
        .filter(|v| v["action"] == "aboard")
        .map(|v| v.to_string());
    (words, acts.collect())
}

/// The answer without its `{"action":"dismiss","member":…}` blocks, and whom they name; `Err` for a block that
/// names nobody or cannot be read, with its first words.
pub(super) fn dismissals(answer: &str) -> (String, Vec<Result<String, String>>) {
    let marks = [r#""action":"dismiss""#, r#""action": "dismiss""#];
    let Some((words, blocks)) = cut(answer, |v| v["action"] == "dismiss", &marks) else {
        return (answer.to_owned(), Vec::new());
    };
    let named = blocks.into_iter().map(|block| {
        let block = block?;
        let member = block["member"].as_str().map(str::to_owned);
        member.ok_or_else(|| block.to_string().chars().take(60).collect())
    });
    (words, named.collect())
}

#[cfg(test)]
mod tests {
    use super::{dismissals, take};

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
            (format!("Done.\n{ACT}\nBye."), "Done.\n\nBye.".to_owned()),
        ] {
            assert_eq!(take(&answer), (words, vec![ACT.to_owned()]), "{answer}");
        }
    }

    #[test]
    fn saying_nothing_leaves_an_empty_answer_and_decides_nothing() {
        let silent = r#"{"action":"silent"}"#;
        assert_eq!(take(silent), (String::new(), Vec::new()));
        let fenced = format!("```json\n{silent}\n```");
        assert_eq!(take(&fenced), (String::new(), Vec::new()));
    }

    #[test]
    fn a_broken_block_goes_quietly_and_everything_else_stays() {
        let broken = "Done.\n{\"action\": \"aboard\", \"steps\": [}";
        assert_eq!(take(broken), ("Done.".to_owned(), Vec::new()));
        let direct = r#"{"action":"direct","text":"ready?","to":"Mira"}"#;
        let before = format!("{broken}\n{direct}");
        assert_eq!(take(&before), (format!("Done.\n\n{direct}"), Vec::new()));
        for kept in [
            "Done.\n{\"action\":\"captain\",\"text\":\"hi\"}",
            "A set: {a, b}",
        ] {
            assert_eq!(take(kept), (kept.to_owned(), Vec::new()));
        }
    }

    #[test]
    fn a_dismissal_that_cannot_be_read_is_told() {
        let good = r#"{"action":"dismiss","member":"Ada"}"#;
        let broken = r#"{"action":"dismiss","member":}"#;
        let (words, named) = dismissals(&format!("Done.\n{good}\n{broken}"));
        assert_eq!(words, "Done.");
        assert_eq!(named, [Ok("Ada".to_owned()), Err(broken.to_owned())]);
        let nobody = r#"{"action":"dismiss"}"#;
        assert_eq!(dismissals(nobody).1, [Err(nobody.to_owned())]);
    }
}
