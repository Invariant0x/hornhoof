//! The one reader of the JSON blocks of a model's answer: they are cut out so that nobody is ever shown a brace of
//! one, wherever it stands. Code inside a line of words is words; code with no words beside it and a fence, of
//! whatever language, hide nothing. The caller says which values are its own and which marks make a broken one its own.

use serde_json::Value;
use std::ops::Range;

/// A block of an answer that is not for people: read, or the first words of one that cannot be.
pub type Block = Result<Value, String>;

/// The JSON value `text` begins with, and the bytes it takes.
fn leading(text: &str) -> Option<(Value, usize)> {
    let mut stream = serde_json::Deserializer::from_str(text).into_iter::<Value>();
    let value = stream.next()?.ok()?;
    Some((value, stream.byte_offset()))
}

/// Where a block that does not parse ends: its closing fence, the next block, or the answer's end.
fn broken_end(answer: &str, start: usize, ours: &impl Fn(&Value) -> bool) -> usize {
    let fence = answer[start..].find("\n```");
    let fence = fence.map_or(answer.len(), |i| start + i);
    answer[start + 1..fence]
        .match_indices('{')
        .map(|(i, _)| start + 1 + i)
        .find(|&i| leading(&answer[i..]).is_some_and(|(v, _)| ours(&v) || v["action"].is_string()))
        .unwrap_or(fence)
}

/// How much from the backticks `rest` begins with holds no blocks: inline code of a line. Of a fence it is the
/// backticks alone.
fn words(rest: &str) -> usize {
    let run = rest.len() - rest.trim_start_matches('`').len();
    let line = rest[run..].split('\n').next().unwrap_or_default();
    if run < 3 || line.contains(['`', '{']) {
        return line.find(&rest[..run]).map_or(run, |i| run + i + run);
    }
    run
}

/// An object in backticks with no words beside it is a block: its value, and the bytes it takes with them.
fn alone(answer: &str, at: usize) -> Option<(Value, usize)> {
    let rest = &answer[at..];
    let ticks = &rest[..rest.len() - rest.trim_start_matches('`').len()];
    let body = Some(rest[ticks.len()..].trim_start_matches(' ')).filter(|b| b.starts_with('{'))?;
    let (value, len) = leading(body)?;
    let after = body[len..].trim_start().strip_prefix(ticks)?;
    let beside = [answer[..at].rsplit('\n').next()?, after.split('\n').next()?];
    let words = beside.concat().contains(char::is_alphabetic);
    (!words).then_some((value, rest.len() - after.len()))
}

/// The caller's blocks of an answer and the words around them; `None` when it has none.
pub fn cut(
    answer: &str,
    ours: impl Fn(&Value) -> bool,
    marks: &[&str],
) -> Option<(String, Vec<Block>)> {
    // Where the blocks stand; blocks side by side are one place.
    let (mut gone, mut blocks) = (Vec::<Range<usize>>::new(), Vec::new());
    let mut at = 0;
    while let Some(start) = answer[at..].find(['{', '`']).map(|i| at + i) {
        let code = answer[start..].starts_with('`');
        let found = if code {
            alone(answer, start)
        } else {
            leading(&answer[start..])
        };
        let (block, end) = match found {
            Some((v, len)) if ours(&v) => (Ok(v), start + len),
            _ if code => {
                at = start + words(&answer[start..]);
                continue;
            }
            Some((_, len)) => {
                at = start + len;
                continue;
            }
            None => {
                let end = broken_end(answer, start, &ours);
                let text = &answer[start..end];
                if !marks.iter().any(|mark| text.contains(mark)) {
                    at = start + 1;
                    continue;
                }
                (Err(text.chars().take(60).collect()), end)
            }
        };
        match gone.last_mut() {
            Some(last) if answer[last.end..start].trim().is_empty() => last.end = end,
            _ => gone.push(start..end),
        }
        blocks.push(block);
        at = end;
    }
    if blocks.is_empty() {
        return None;
    }
    let (mut said, mut from) = (Vec::new(), 0);
    for place in gone {
        let (mut before, mut after) = (&answer[from..place.start], &answer[place.end..]);
        from = place.end;
        // A fence that held nothing but them goes with them.
        let open = before.trim_end();
        // Without the word of its language, whichever it is.
        let open = open.trim_end_matches(|c: char| c != '`' && !c.is_whitespace());
        let open = open.ends_with("```").then(|| open.trim_end_matches('`'));
        after = after.trim_start();
        if let Some(open) = open
            && answer[..place.start].matches("```").count() % 2 == 1
            && (after.is_empty() || after.starts_with("```"))
        {
            before = open;
            from = answer.len() - after.trim_start_matches('`').len();
        }
        said.push(before.trim());
    }
    said.push(answer[from..].trim());
    said.retain(|part| !part.is_empty());
    Some((said.join("\n\n"), blocks))
}

#[cfg(test)]
mod tests {
    use super::cut;

    const ACT: &str = r#"{"action":"a","text":"``` ` }"}"#;

    fn read(answer: &str) -> Option<(String, usize)> {
        let ours = |v: &serde_json::Value| v["action"] == "a";
        cut(answer, ours, &[r#""action":"a""#]).map(|(words, blocks)| (words, blocks.len()))
    }

    // The same answers as `commandOf` reads in the page's tests.
    #[test]
    fn a_command_is_cut_wherever_it_stands() {
        for (answer, words, n) in [
            (ACT.to_owned(), "", 1),
            (format!("Done. {ACT} Bye."), "Done.\n\nBye.", 1),
            (
                format!("Run:\n```json\n{ACT}\n```\nBye."),
                "Run:\n\nBye.",
                1,
            ),
            (format!("Run: ```json\n{ACT}\n```"), "Run:", 1),
            (format!("Run:\n```JSON\n{ACT}\n```"), "Run:", 1),
            (format!("```text\n{ACT}\n```"), "", 1),
            (format!("`{ACT}`"), "", 1),
            (format!("Run:\n  ``{ACT}`` \nBye."), "Run:\n\nBye.", 1),
            (format!("- ``{ACT}``"), "-", 1),
            (format!("1. ``{ACT}``."), "1.\n\n.", 1),
            (
                format!("```sh\nls\n```\n{ACT}\n```\nend\n```"),
                "```sh\nls\n```\n\n```\nend\n```",
                1,
            ),
            (
                format!("Run:\n````c++\n{ACT}\n````\nBye."),
                "Run:\n\nBye.",
                1,
            ),
            (
                format!("```text\nrun this:\n{ACT}\n```"),
                "```text\nrun this:\n\n```",
                1,
            ),
            (format!("```json\n{ACT}```\nBye."), "Bye.", 1),
            (format!("```\n{ACT}\n{ACT}\n```"), "", 2),
            (format!("Run:\n```json\n{ACT}"), "Run:", 1),
            (format!("Use `x`. {ACT}"), "Use `x`.", 1),
            (format!("```sh\nls\n```\n{ACT}"), "```sh\nls\n```", 1),
            (
                format!("```json\nrun:\n{ACT}\n```"),
                "```json\nrun:\n\n```",
                1,
            ),
            (
                "```json\n{\"action\":\"a\",\n```\nBye.".to_owned(),
                "Bye.",
                1,
            ),
        ] {
            assert_eq!(read(&answer), Some((words.to_owned(), n)), "{answer}");
        }
    }

    #[test]
    fn an_example_among_the_words_stays() {
        let plain = ACT.replace('`', "");
        for answer in [
            format!("Like `{plain}` this."),
            format!("Like ``{ACT}`` this."),
            format!("`{plain}` is how."),
            format!("`{plain}` `{plain}`"),
            format!("{{\"note\":{ACT}}}"),
        ] {
            assert_eq!(read(&answer), None, "{answer}");
        }
    }
}
