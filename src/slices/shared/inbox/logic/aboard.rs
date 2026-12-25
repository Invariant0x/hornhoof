//! What a person aboard decided (`app_core::living`), taken out of their answer before anybody reads it.

use serde_json::Value;

/// The answer without its `{"action":"aboard",…}` blocks, and the blocks as written. A block begins a line, bare
/// or fenced. A broken one goes too, up to the next empty line, and decides nothing.
pub(super) fn take(answer: &str) -> (String, Vec<String>) {
    let mut words = answer.to_owned();
    let mut acts = Vec::new();
    let mut from = 0;
    while let Some(at) = words[from..].find('{').map(|at| from + at) {
        from = at + 1;
        let line = &words[words[..at].rfind('\n').map_or(0, |n| n + 1)..at];
        if !line.trim().is_empty() {
            continue;
        }
        let rest = &words[at..];
        let mut values = serde_json::Deserializer::from_str(rest).into_iter::<Value>();
        let end = match values.next() {
            Some(Ok(value)) if value["action"] == "aboard" => {
                let end = values.byte_offset();
                acts.push(rest[..end].to_owned());
                end
            }
            Some(Err(_)) if begins_aboard(rest) => ["\n\n", "\n```"]
                .iter()
                .filter_map(|stop| rest.find(stop))
                .min()
                .unwrap_or(rest.len()),
            _ => continue,
        };
        let (before, after) = (words[..at].trim_end(), words[at + end..].trim_start());
        // The fence around the block goes with it.
        let fenced = ["```json", "```"]
            .iter()
            .find_map(|fence| before.strip_suffix(fence))
            .zip(after.strip_prefix("```"));
        let (before, after) = fenced.unwrap_or((before, after));
        let (before, after) = (before.trim_end(), after.trim_start());
        let gap = if before.is_empty() || after.is_empty() {
            ""
        } else {
            "\n\n"
        };
        from = before.len();
        words = format!("{before}{gap}{after}");
    }
    (words, acts)
}

fn begins_aboard(block: &str) -> bool {
    let start: String = block
        .chars()
        .filter(|c| !c.is_whitespace())
        .take(18)
        .collect();
    start == r#"{"action":"aboard""#
}

#[cfg(test)]
mod tests {
    use super::take;

    const ACT: &str = r#"{"action":"aboard","steps":[{"go":"window-1"}],"doing":"tea {hot}"}"#;

    #[test]
    fn a_decision_leaves_the_words_and_other_commands_in_place() {
        let direct = r#"{"action":"direct","to":"Mira","text":"ready?"}"#;
        for (answer, words) in [
            (ACT.to_owned(), String::new()),
            (format!("Done.\n{ACT}"), "Done.".to_owned()),
            (format!("Done.\n\n```json\n{ACT}\n```"), "Done.".to_owned()),
            (format!("{ACT}\n{direct}"), direct.to_owned()),
            (format!("Done.\n{ACT}\nBye."), "Done.\n\nBye.".to_owned()),
        ] {
            assert_eq!(take(&answer), (words, vec![ACT.to_owned()]), "{answer}");
        }
    }

    #[test]
    fn a_broken_block_goes_quietly_and_everything_else_stays() {
        let broken = "Done.\n{\"action\": \"aboard\", \"steps\": [}";
        assert_eq!(take(broken), ("Done.".to_owned(), Vec::new()));
        for kept in [
            "Write {\"action\":\"aboard\"} to move.",
            "Done.\n{\"action\":\"captain\",\"text\":\"hi\"}",
            "A set:\n{a, b}",
        ] {
            assert_eq!(take(kept), (kept.to_owned(), Vec::new()));
        }
    }
}
