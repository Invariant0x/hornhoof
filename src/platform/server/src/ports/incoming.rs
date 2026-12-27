//! What a service that carries talk from outside writes into a letter (F89, F90): the words, the service's name
//! with whatever else the message held, and a line per file. The files go through the attachments of the chat.

use crate::{operations::OperationError, resources::Resources};
use app_core::{access::Principal, relay};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{future::Future, sync::Arc};

/// The most files one letter carries, as the inbox takes them.
pub const MAX_FILES: usize = 4;
/// The most bytes of one file, as an attachment takes them.
const MAX_BYTES: usize = 50 * 1024 * 1024;
/// The most characters of a message that a reaction to it quotes.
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

/// The file lines at the end of a message (at most four, as inbox allows) and the text before them.
/// Only lines that parse count; the first line that does not ends the block. A text with no such line comes back
/// untouched.
pub fn trailing(text: &str) -> (&str, Vec<&str>) {
    let mut lines = Vec::new();
    let mut rest = text.trim_end();
    while lines.len() < 4 {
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

/// After this many tries of a letter a file that still does not come is given up.
const TRIES: u32 = 5;
const MAX_META: usize = 4000;
const CUT: &str = "…";
/// The most bytes of a letter's text the inbox takes.
const MAX_LETTER: usize = 16 * 1024;

/// Operation `receive` of shared/message-media, as the calling slice makes it.
pub type Receive = Arc<dyn Fn(&Principal, Value) -> Result<Value, OperationError> + Send + Sync>;

/// [`Receive`] for real: the slice `media` keeps the files, and `from` is the grant of the slice that asks.
pub fn receiver(media: &'static str, from: &'static Resources) -> Receive {
    Arc::new(move |person, input| crate::operations::call(media, person, "receive", input, from))
}

/// The largest file of a conversation that a service carries outside.
pub const MOST_FILE: u64 = 50_000_000;

/// Operation `carry` of shared/message-media: the bytes of a file that was sent in a conversation.
pub type Carry = Arc<dyn Fn(Value) -> Result<Value, OperationError> + Send + Sync>;

/// [`Carry`] for real: asked as the service account `actor` of the slice whose grant `from` is.
pub fn carrier(media: &'static str, actor: &'static str, from: &'static Resources) -> Carry {
    Arc::new(move |input| {
        let service = crate::documents::crew_principal(actor, "Service");
        crate::operations::call(media, &service, "carry", input, from)
    })
}

/// The bytes of a file as they come, no more than an attachment takes. `lost`: the connection broke; `large`: why
/// the file is not taken.
pub async fn body<E>(
    mut response: reqwest::Response,
    lost: impl Fn(reqwest::Error) -> E,
    large: impl Fn(&str) -> E,
) -> Result<Vec<u8>, E> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(&lost)? {
        if bytes.len() + chunk.len() > MAX_BYTES {
            return Err(large("the file is larger than 50 MB"));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

/// One file a message brought, kept with the message until its letter is delivered.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct File {
    /// What the service fetches it by.
    pub source: String,
    /// Empty when the message gave no name.
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub mime: String,
    /// JSON pointer to its object in the metadata, where a file that did not come is marked.
    #[serde(default)]
    pub at: String,
    /// The conversation it was put into and the line that names it there.
    #[serde(default)]
    pub line: Option<(String, String)>,
    /// Why its content is not coming.
    #[serde(default)]
    pub lost: Option<String>,
}

/// Why a file did not come this time.
pub enum Miss {
    Never(String),
    Later {
        reason: String,
        retry_after: Option<u64>,
    },
}

impl Miss {
    fn later(reason: &str) -> Self {
        Self::Later {
            reason: reason.to_owned(),
            retry_after: None,
        }
    }
}

/// What one try made of a message's files, for the slice to keep with the message.
pub struct Brought {
    files: Vec<File>,
    /// Set when the letter waits: how long the service asked, if it did.
    wait: Option<Option<u64>>,
}

impl Brought {
    /// Writes it into the record of the waiting message, with the pause before the next try.
    pub fn keep(self, files: &mut Vec<File>, attempts: &mut u32, next_at: &mut u64, now: u64) {
        *files = self.files;
        if let Some(wait) = self.wait {
            relay::postpone(attempts, next_at, now, wait);
        }
    }
}

/// One message of a service, as its slice keeps it until the letter is delivered.
pub struct Message<'a> {
    service: &'a str,
    words: &'a str,
    rest: &'a Value,
    files: &'a [File],
    attempts: u32,
}

impl<'a> Message<'a> {
    /// `attempts` is how often the letter has waited.
    pub fn new(
        service: &'a str,
        words: &'a str,
        rest: &'a Value,
        files: &'a [File],
        attempts: u32,
    ) -> Self {
        Self {
            service,
            words,
            rest,
            files,
            attempts,
        }
    }

    /// The text of the letter, the files put into `thread` first, as `person`. `download` gives a file's own
    /// name and its bytes. `keep` saves what became of the files at once, so a later try fetches and stores
    /// nothing a second time. `None`: the letter waits, or nothing was saved.
    pub async fn letter<D>(
        &self,
        thread: &str,
        person: &Principal,
        receive: &Receive,
        download: impl Fn(&File) -> D,
        keep: impl FnOnce(Brought) -> bool,
    ) -> Option<String>
    where
        D: Future<Output = Result<(String, Vec<u8>), Miss>>,
    {
        let mut files = self.files.to_vec();
        if !files.is_empty() {
            let brought = bring(&mut files, thread, person, receive, self.attempts, download).await;
            let wait = brought.err();
            let kept = keep(Brought {
                files: files.clone(),
                wait,
            });
            if wait.is_some() || !kept {
                return None;
            }
        }
        Some(text(self.words, self.service, self.rest, &files))
    }
}

/// Puts every file not yet in `thread` there. `Err`: the letter waits, for as long as the service asked.
async fn bring<D>(
    files: &mut [File],
    thread: &str,
    person: &Principal,
    receive: &Receive,
    attempts: u32,
    download: impl Fn(&File) -> D,
) -> Result<(), Option<u64>>
where
    D: Future<Output = Result<(String, Vec<u8>), Miss>>,
{
    for (at, file) in files.iter_mut().enumerate() {
        if file.lost.is_some() || file.line.as_ref().is_some_and(|(t, _)| t == thread) {
            continue;
        }
        if at >= MAX_FILES {
            file.lost = Some(format!("more than {MAX_FILES} files in one message"));
            continue;
        }
        let taken = match download(file).await {
            Ok((name, bytes)) => put(file, name, bytes, thread, person, receive).await,
            Err(miss) => Err(miss),
        };
        match taken {
            Ok(line) => file.line = Some((thread.to_owned(), line)),
            Err(Miss::Never(reason)) => file.lost = Some(reason),
            Err(Miss::Later { reason, .. }) if attempts + 1 >= TRIES => file.lost = Some(reason),
            Err(Miss::Later { retry_after, .. }) => return Err(retry_after),
        }
    }
    Ok(())
}

/// Hands the bytes to the attachments; the line that names the file in a letter.
async fn put(
    file: &File,
    name: String,
    bytes: Vec<u8>,
    thread: &str,
    person: &Principal,
    receive: &Receive,
) -> Result<String, Miss> {
    let name = if file.name.is_empty() {
        name
    } else {
        file.name.clone()
    };
    let (mime, thread) = (file.mime.clone(), thread.to_owned());
    let (person, receive) = (person.clone(), receive.clone());
    // Encoding and writing a large file never run on an async worker.
    let answer = tokio::task::spawn_blocking(move || {
        let data = STANDARD.encode(bytes);
        receive(
            &person,
            json!({"thread": thread, "name": name, "type": mime, "data": data}),
        )
    })
    .await
    .map_err(|_| Miss::later("the file could not be stored"))?;
    match answer {
        Ok(a) if a["outcome"] == "received" => {
            line(&a).ok_or_else(|| Miss::later("the file could not be stored"))
        }
        Ok(a) => Err(Miss::Never(
            a["reason"].as_str().unwrap_or("refused").to_owned(),
        )),
        Err(OperationError::Internal) => Err(Miss::later("the file could not be stored")),
        Err(_) => Err(Miss::Never("attachments are not available".to_owned())),
    }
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

/// The letter of a reaction: its sign and what it was put on.
pub fn reaction(sign: &str, on: &str) -> String {
    match on.trim() {
        "" => sign.to_owned(),
        on => format!("{sign} «{on}»"),
    }
}

/// A plain file that came says nothing in the metadata that its line does not: it is left to the line.
fn drop_told(rest: &mut Value, files: &[File]) {
    let Some(Value::Array(listed)) = rest.get_mut("files") else {
        return;
    };
    let mut at = 0;
    listed.retain(|file| {
        let pointer = format!("/files/{at}");
        at += 1;
        let came = files
            .iter()
            .any(|f| f.at == pointer && f.line.is_some() && f.lost.is_none());
        // A clip, an e-mail or a title of the sender's own is more than the line holds.
        let plain = file.get("subtype").is_none()
            && file.get("subject").is_none()
            && file.get("title").is_none_or(|title| *title == file["name"]);
        !(came && plain)
    });
    if listed.is_empty()
        && let Some(object) = rest.as_object_mut()
    {
        object.remove("files");
    }
}

/// Of the object a file came in, only what says something beyond the file's line stays: sizes, flags, the name and
/// the type go, and with them what is then empty. Whether anything is left.
fn told(value: &mut Value) -> bool {
    match value {
        Value::Object(object) => {
            object.retain(|key, inner| {
                !matches!(key.as_str(), "file_name" | "mime_type") && told(inner)
            });
            !object.is_empty()
        }
        Value::Array(items) => {
            items.retain_mut(told);
            !items.is_empty()
        }
        Value::Number(_) | Value::Bool(_) => false,
        _ => true,
    }
}

/// A file of Telegram that came has its object in the metadata under its own kind (`photo`, `voice`).
fn drop_shown(rest: &mut Value, files: &[File]) {
    let Some(object) = rest.as_object_mut() else {
        return;
    };
    for file in files
        .iter()
        .filter(|f| f.line.is_some() && f.lost.is_none())
    {
        let kind = file.at.split('/').nth(1).unwrap_or_default();
        // Slack's list of files is told apart file by file (`drop_told`).
        if kind == "files" {
            continue;
        }
        if object.get_mut(kind).is_some_and(|held| !told(held)) {
            object.remove(kind);
        }
    }
}

/// Metadata in plain words, for agents and people: `location (latitude: 1, longitude: 2)`.
fn plain(value: &Value) -> String {
    match value {
        Value::Object(object) => object
            .iter()
            .map(|(key, inner)| match inner {
                Value::Object(_) | Value::Array(_) => format!("{key} ({})", plain(inner)),
                _ => format!("{key}: {}", plain(inner)),
            })
            .collect::<Vec<_>>()
            .join(", "),
        Value::Array(items) => items.iter().map(plain).collect::<Vec<_>>().join("; "),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// The words, then `[<service>] <what else the message held, as one line of plain words>`, then
/// the lines of its files. A message of words alone is its words.
fn text(words: &str, service: &str, rest: &Value, files: &[File]) -> String {
    let lines: Vec<&str> = files
        .iter()
        .filter_map(|f| f.line.as_ref().map(|(_, line)| line.as_str()))
        .collect();
    let lines = lines.join("\n");
    let mut rest = rest.clone();
    for file in files {
        if let Some(reason) = &file.lost
            && let Some(Value::Object(object)) = rest.pointer_mut(&file.at)
        {
            object.insert("content".into(), json!(format!("not received: {reason}")));
        }
    }
    drop_told(&mut rest, files);
    drop_shown(&mut rest, files);
    let mut meta = String::new();
    if rest.as_object().is_some_and(|o| !o.is_empty()) {
        meta = format!("[{service}] ");
        let room = MAX_LETTER.saturating_sub(words.len() + lines.len() + 4);
        // One line: the inbox refuses control characters.
        let line: String = plain(&rest)
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        if line.chars().count() <= MAX_META && meta.len() + line.len() <= room {
            meta.push_str(&line);
        } else {
            // What is cut ends with a mark, so the reader knows there was more.
            for c in line.chars().take(MAX_META) {
                if meta.len() + c.len_utf8() + CUT.len() > room {
                    break;
                }
                meta.push(c);
            }
            if meta.len() + CUT.len() <= room {
                meta.push_str(CUT);
            }
        }
    }
    [words, &meta, &lines]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_file_is_told_by_its_line_alone_and_what_is_more_than_that_stays() {
        let file = |at: usize, line: Option<&str>| File {
            at: format!("/files/{at}"),
            line: line.map(|l| ("direct:mira".into(), l.into())),
            lost: line.is_none().then(|| "too large".into()),
            ..Default::default()
        };
        let rest = json!({"files": [{"name": "a.png", "title": "a.png", "size": 3}]});
        assert_eq!(text("", "Slack", &rest, &[file(0, Some("LINE"))]), "LINE");
        let rest = json!({"files": [
            {"name": "a.png", "title": "a.png"},
            {"name": "b.png", "title": "The plan"},
            {"name": "c.png", "title": "c.png"},
        ]});
        let files = [file(0, Some("A")), file(1, Some("B")), file(2, None)];
        let said = text("", "Slack", &rest, &files);
        assert!(!said.contains("a.png"), "{said}");
        assert!(
            said.contains("The plan") && said.contains("not received: too large"),
            "{said}"
        );
    }

    #[test]
    fn metadata_that_is_cut_ends_with_a_mark_and_whole_metadata_does_not() {
        let whole = text("hi", "Slack", &json!({"a": "b"}), &[]);
        assert_eq!(whole, "hi\n\n[Slack] a: b");
        let long = json!({"a": "я".repeat(MAX_META)});
        let cut = text("hi", "Slack", &long, &[]);
        assert!(cut.ends_with("я…"));
        assert_eq!(
            cut.chars().count(),
            "hi\n\n[Slack] …".chars().count() + MAX_META
        );
        // Little room beside long words: the letter with its mark still fits.
        let words = "w".repeat(MAX_LETTER - 100);
        let tight = text(&words, "Slack", &long, &[]);
        assert!(tight.ends_with('…') && tight.len() <= MAX_LETTER);
    }
}
