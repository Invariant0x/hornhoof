//! F07 10: the first line `app-server check-project start` prints (see the contract of task-copies,
//! `check-project.json`): `{ run, commit, image, argv, timeout }`, then the tar of the merge commit. The launcher
//! reads it strictly: any other shape, key or value is no run, and nothing is started for it.

use serde_json::Value;

/// What a start issued: the run, the merge commit, the image of the project's checks by its ID, the command (no
/// shell: a program and its arguments) and the seconds it may take.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Head {
    pub run: String,
    pub commit: String,
    pub image: String,
    pub argv: Vec<String>,
    pub timeout: u32,
}

const REFUSED: &str = "The check's header is not as the server gives it.";

/// Lowercase hex of one of the lengths.
fn lower_hex(text: &str, lengths: &[usize]) -> bool {
    lengths.contains(&text.len()) && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// One word of the command: 1 to 256 characters, none of them a control character.
fn word(value: &Value) -> Option<String> {
    let word = value.as_str()?;
    let length = word.chars().count();
    ((1..=256).contains(&length) && !word.chars().any(char::is_control)).then(|| word.to_owned())
}

/// The line as a run, or why it is none. Nothing of the line is put into the refusal.
pub fn parse(line: &str) -> crate::Result<Head> {
    read(line).ok_or_else(|| REFUSED.to_owned())
}

fn read(line: &str) -> Option<Head> {
    let Value::Object(fields) = serde_json::from_str::<Value>(line).ok()? else {
        return None;
    };
    if fields.len() != 5 {
        return None;
    }
    let text = |key: &str| fields.get(key)?.as_str();
    let run = text("run").filter(|run| lower_hex(run, &[32]))?;
    let commit = text("commit").filter(|commit| lower_hex(commit, &[40, 64]))?;
    let image = text("image").filter(|image| {
        image
            .strip_prefix("sha256:")
            .is_some_and(|hex| lower_hex(hex, &[64]))
    })?;
    let words = fields.get("argv")?.as_array()?;
    let argv: Vec<String> = words.iter().map(word).collect::<Option<_>>()?;
    let timeout = fields
        .get("timeout")?
        .as_u64()
        .filter(|seconds| (1..=900).contains(seconds))?;
    ((1..=32).contains(&argv.len())).then_some(())?;
    Some(Head {
        run: run.to_owned(),
        commit: commit.to_owned(),
        image: image.to_owned(),
        argv,
        timeout: u32::try_from(timeout).ok()?,
    })
}

#[cfg(test)]
#[path = "check_head_tests.rs"]
mod tests;
