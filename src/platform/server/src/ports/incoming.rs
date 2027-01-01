//! Files of a letter and what a service that carries talk from outside shares with the inbox (F89, F90): the
//! line that names a file, the way into and out of the attachments of the chat, the words of a reaction.

use crate::{operations::OperationError, resources::Resources};
use app_core::access::Principal;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::sync::Arc;

/// The most files one letter carries, as the inbox takes them.
pub const MAX_FILES: usize = 4;
/// The most characters of a message that a reaction or a reply to it quotes.
pub const MAX_EXCERPT: usize = 200;
/// What the line of a file in a letter begins with.
pub const LINE: &str = "[[hh-file:";
/// A file line taken apart: the id, size, type and name as they stand in it.
pub fn file_of(line: &str) -> Option<(&str, u64, &str, &str)> {
    let inner = line.strip_prefix(LINE)?.strip_suffix("]]")?;
    let mut parts = inner.splitn(4, ':');
    let (id, size, mime, name) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    let hex = id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    if !hex {
        return None;
    }
    Some((id, size.parse().ok()?, mime, name))
}

/// The file lines at the end of a message and the text before them. An answer may name more than a letter takes.
/// Only lines that parse count; the first line that does not ends the block. A text with no such line comes back
/// untouched.
pub fn trailing(text: &str) -> (&str, Vec<&str>) {
    let mut lines = Vec::new();
    let mut rest = text.trim_end();
    loop {
        let (before, last) = rest.rsplit_once('\n').unwrap_or(("", rest));
        if file_of(last.trim()).is_none() {
            break;
        }
        lines.push(last.trim());
        rest = before.trim_end();
        if before.is_empty() {
            break;
        }
    }
    if lines.is_empty() {
        return (text, lines);
    }
    lines.reverse();
    (rest, lines)
}

/// A message for where its files cannot go: each file line is the file's name.
pub fn named(text: &str) -> String {
    let (words, lines) = trailing(text);
    let names = lines.into_iter().filter_map(file_of);
    let names = names.map(|(.., name)| name.replace("%5D", "]").replace("%25", "%"));
    let all = std::iter::once(words.to_owned()).chain(names);
    all.filter(|p| !p.is_empty()).collect::<Vec<_>>().join("\n")
}

/// The words of a letter of the chat as a messenger shows them: with what stands on a card on the page.
pub fn outside(letter: &Value) -> String {
    let text = letter["text"].as_str().unwrap_or_default();
    match letter["below"].as_str() {
        Some(below) => format!("{text}\n\n{below}"),
        None => text.to_owned(),
    }
}

/// Operation `receive` of shared/message-media, as the calling slice makes it.
pub type Receive = Arc<dyn Fn(&Principal, Value) -> Result<Value, OperationError> + Send + Sync>;

/// [`Receive`] for real: the slice `media` keeps the files, and `from` is the grant of the slice that asks.
pub fn receiver(media: &'static str, from: &'static Resources) -> Receive {
    Arc::new(move |person, input| crate::operations::call(media, person, "receive", input, from))
}

/// Operation `carry` of shared/message-media: the bytes of a file that was sent in a conversation.
pub type Carry = Arc<dyn Fn(Value) -> Result<Value, OperationError> + Send + Sync>;

/// [`Carry`] for real: asked as the service account `actor` of the slice whose grant `from` is.
pub fn carrier(media: &'static str, actor: &'static str, from: &'static Resources) -> Carry {
    Arc::new(move |input| {
        let service = crate::documents::crew_principal(actor, "Service");
        crate::operations::call(media, &service, "carry", input, from)
    })
}

/// The line that names a file in a letter, from what message-media answered of it.
pub fn line(answer: &Value) -> Option<String> {
    let (id, size) = (answer["id"].as_str()?, answer["size"].as_u64()?);
    let mime = answer["type"].as_str()?;
    // The chat reads the name percent-decoded and takes `]` for the end of the line.
    let name = answer["name"]
        .as_str()?
        .replace('%', "%25")
        .replace(']', "%5D");
    Some(format!("{LINE}{id}:{size}:{mime}:{name}]]"))
}

/// The largest file the core's adapters of the messengers carry.
const MOST_CARRIED: usize = 10 * 1024 * 1024;

/// The files of a message from `messenger`, kept in `thread` first: a line of the letter for each, one that is not
/// kept told in words. `None`: they cannot be kept now.
pub fn kept(
    receive: &Receive,
    person: &Principal,
    thread: &str,
    files: &Value,
    messenger: &str,
) -> Option<Vec<String>> {
    let (mut notes, mut lines) = (Vec::new(), Vec::new());
    for file in files.as_array().into_iter().flatten() {
        let name = file["name"].as_str().unwrap_or("file");
        if lines.len() >= MAX_FILES {
            notes.push(format!("[{messenger}] {name}: too_many"));
            continue;
        }
        let input = json!({
            "thread": thread,
            "name": file["name"],
            "type": file["mime"],
            "data": file["data_b64"],
        });
        let kept = match receive(person, input) {
            Ok(kept) => kept,
            Err(OperationError::Internal) => return None,
            Err(_) => Value::Null,
        };
        if let Some(file_line) = line(&kept) {
            lines.push(file_line);
        } else {
            let why = kept["reason"].as_str().unwrap_or("refused");
            notes.push(format!("[{messenger}] {name}: {why}"));
        }
    }
    notes.extend(lines);
    Some(notes)
}

/// What one letter of `thread` is in `messenger`, as `(suffix of the send, message)`: a message for each file, the
/// words with the first of them. A file never goes without a word: one over the size and one that is not there are
/// told. `None`: the files cannot be read now.
pub fn parts(
    carry: &Carry,
    thread: &str,
    text: &str,
    russian: bool,
    messenger: &str,
) -> Option<Vec<(String, Value)>> {
    let (words, lines) = trailing(text);
    let mut parts = Vec::new();
    for (number, (id, ..)) in lines.into_iter().filter_map(file_of).enumerate() {
        let asked = json!({ "thread": thread, "id": id, "most": MOST_CARRIED });
        let got = match carry(asked) {
            Ok(got) => got,
            Err(OperationError::Internal) => return None,
            Err(_) => Value::Null,
        };
        parts.push((format!("-f{number}"), file_part(&got, russian, messenger)));
    }
    if !words.trim().is_empty() {
        if parts.is_empty() {
            parts.push((String::new(), json!({})));
        }
        let first = &mut parts[0].1;
        first["text"] = match first["text"].as_str() {
            Some(note) => format!("{words}\n{note}").into(),
            None => words.into(),
        };
    }
    Some(parts)
}

fn file_part(got: &Value, russian: bool, messenger: &str) -> Value {
    if got["outcome"] != "carried" {
        let lost = match russian {
            true => "⚠ Файл не отправлен: в этом разговоре его нет.",
            false => "⚠ A file was not sent: this conversation does not have it.",
        };
        return json!({ "text": lost });
    }
    let data = got["data"].as_str().filter(|d| STANDARD.decode(d).is_ok());
    let Some(data) = data else {
        let name = got["name"].as_str().unwrap_or("file");
        let large = match russian {
            true => format!("⚠ Файл не отправлен: {name} слишком большой для {messenger}."),
            false => format!("⚠ A file was not sent: {name} is too large for {messenger}."),
        };
        return json!({ "text": large });
    };
    let file = json!({ "name": got["name"], "data_b64": data, "mime": got["type"] });
    json!({ "files": [file] })
}

/// The words of another message as a letter quotes them; none where there are none.
pub fn quote(on: &str) -> Option<String> {
    let on: String = on.trim().chars().take(MAX_EXCERPT).collect();
    // Quoted words wake nobody: `@Name` in them is no call, so a sign that is not seen parts them.
    (!on.is_empty()).then(|| format!("«{}»", on.replace('@', "@\u{2060}")))
}

/// The letter of a line its writer changed.
pub fn changed_line(words: &str) -> String {
    format!("changed: {words}")
}

/// Signs taken off a line, as the letter of a reaction says them.
pub fn removed(signs: &str) -> String {
    format!("removed: {signs}")
}

/// The letter of a reaction: its sign and what it was put on.
pub fn reaction(sign: &str, on: &str) -> String {
    match quote(on) {
        None => sign.to_owned(),
        Some(on) => format!("{sign} {on}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn person() -> Principal {
        Principal {
            id: "anna".into(),
            name: "Anna".into(),
            email: String::new(),
            owner: false,
        }
    }

    fn file(name: &str) -> Value {
        json!({ "name": name, "mime": "text/plain", "data_b64": "eno=" })
    }

    #[test]
    fn kept_caps_attachments_at_max_files_and_leaves_file_lines_trailing() {
        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        let receive: Receive = Arc::new(move |_, input| {
            let n = count.fetch_add(1, Ordering::Relaxed) + 1;
            let name = input["name"].as_str().unwrap_or("file");
            if name == "big.bin" {
                return Ok(json!({ "reason": "too_large" }));
            }
            let id = format!("{n:032x}");
            Ok(json!({ "id": id, "size": 3, "type": input["type"], "name": name }))
        });
        let who = person();

        let five = json!([
            file("f1.txt"),
            file("f2.txt"),
            file("f3.txt"),
            file("f4.txt"),
            file("f5.txt"),
        ]);
        let Some(out) = kept(&receive, &who, "direct:mira", &five, "Slack") else {
            panic!("kept should return lines for five files");
        };
        assert_eq!(calls.load(Ordering::Relaxed), MAX_FILES);
        assert_eq!(out.len(), MAX_FILES + 1);
        assert_eq!(out[0], "[Slack] f5.txt: too_many");
        let joined = out.join("\n");
        let (leading, markers) = trailing(&joined);
        assert_eq!(leading, "[Slack] f5.txt: too_many");
        assert_eq!(markers.len(), MAX_FILES);
        assert_eq!(
            markers,
            out[1..].iter().map(String::as_str).collect::<Vec<_>>()
        );

        let mixed = json!([file("first.txt"), file("big.bin"), file("third.txt")]);
        let Some(out) = kept(&receive, &who, "direct:mira", &mixed, "Slack") else {
            panic!("kept should return lines for mixed files");
        };
        assert_eq!(out.len(), 3);
        assert_eq!(out[0], "[Slack] big.bin: too_large");
        let joined = out.join("\n");
        let (leading, markers) = trailing(&joined);
        assert_eq!(leading, "[Slack] big.bin: too_large");
        assert_eq!(markers.len(), 2);
        assert_eq!(
            markers,
            out[1..].iter().map(String::as_str).collect::<Vec<_>>()
        );
    }
}
