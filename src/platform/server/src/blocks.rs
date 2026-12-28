//! The one reader of the JSON blocks of a model's answer: they are cut out so that nobody is ever shown a brace of
//! one, wherever it stands. Inline code of a line, and a fence of a language other than json, are words. The caller
//! says which values are its own and which marks make a broken one its own.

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

/// How much from the backticks `rest` begins with holds no blocks: inline code of a line, or a fence of another
/// language. Of a json or bare fence it is the backticks alone.
fn words(rest: &str) -> usize {
    let run = rest.len() - rest.trim_start_matches('`').len();
    let (line, below) = rest[run..].split_once('\n').unwrap_or((&rest[run..], ""));
    if run < 3 || line.contains(['`', '{']) {
        return line.find(&rest[..run]).map_or(run, |i| run + i + run);
    }
    let language = line.trim();
    if language.is_empty() || language.eq_ignore_ascii_case("json") {
        return run;
    }
    // It closes with a line of backticks alone, no fewer than opened it.
    let mut end = rest.len() - below.len();
    for line in below.split_inclusive('\n') {
        end += line.len();
        let line = line.trim();
        if line.len() >= run && line.bytes().all(|b| b == b'`') {
            return end;
        }
    }
    run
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
        if answer[start..].starts_with('`') {
            at = start + words(&answer[start..]);
            continue;
        }
        let (block, end) = match leading(&answer[start..]) {
            Some((v, len)) if ours(&v) => (Ok(v), start + len),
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
        let json = open.len().checked_sub(4).and_then(|at| open.get(at..));
        let json = json.is_some_and(|word| word.eq_ignore_ascii_case("json"));
        let open = open[..open.len() - if json { 4 } else { 0 }].strip_suffix("```");
        after = after.trim_start();
        if let Some(open) = open
            && answer[..place.start].matches("```").count() % 2 == 1
            && (after.is_empty() || after.starts_with("```"))
        {
            before = open;
            from = answer.len() - after.strip_prefix("```").unwrap_or(after).len();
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
            format!("```text\nrun this:\n{ACT}\n```"),
            format!("```text\n{ACT}\n```"),
            format!("````md\n```json\n{ACT}\n```\n````"),
            format!("```md\n```json\n{ACT}\n```"),
            format!("{{\"note\":{ACT}}}"),
        ] {
            assert_eq!(read(&answer), None, "{answer}");
        }
    }
}
