//! The JSON blocks of a model's answer, cut out so that nobody is ever shown a brace of one, wherever in a line
//! it begins. The caller says which values are its own and which marks make a broken one its own.

use serde_json::Value;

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

/// The caller's blocks of an answer and the words around them; `None` when it has none.
pub fn cut(
    answer: &str,
    ours: impl Fn(&Value) -> bool,
    marks: &[&str],
) -> Option<(String, Vec<Block>)> {
    let (mut words, mut blocks, mut fenced) = (Vec::new(), Vec::new(), Vec::new());
    let (mut taken, mut at) = (0, 0);
    while let Some(start) = answer[at..].find('{').map(|i| at + i) {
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
        words.push(&answer[taken..start]);
        blocks.push(block);
        // Inside an open fence; another block's fence beside a bare one stays.
        fenced.push(answer[..start].matches("```").count() % 2 == 1);
        (taken, at) = (end, end);
    }
    if blocks.is_empty() {
        return None;
    }
    words.push(&answer[taken..]);
    // The fences around a block go with it.
    let words = words.iter().enumerate().map(|(i, part)| {
        let mut part = part.trim();
        if i > 0 && fenced[i - 1] {
            part = part.strip_prefix("```").unwrap_or(part);
        }
        if fenced.get(i) == Some(&true) {
            let open = part.strip_suffix("```json");
            part = open.or_else(|| part.strip_suffix("```")).unwrap_or(part);
        }
        part.trim()
    });
    let words: Vec<&str> = words.filter(|part| !part.is_empty()).collect();
    Some((words.join("\n"), blocks))
}
