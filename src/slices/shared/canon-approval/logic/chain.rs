//! `canon/history.jsonl`: every line is a link of one chain. `prev` is the sha256 of the previous line as written
//! (`null` for the first), `seq` counts from 1. A line outside the chain, a gap or a half line is an integrity error,
//! and while it stands no decision is recorded.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{io, path::Path};

use super::super::Dir;

/// The history inside `canon/` (grant `canon`).
pub const HISTORY: &str = "history.jsonl";

pub const KINDS: [&str; 3] = ["approve", "decline", "refuse"];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Line {
    pub seq: u64,
    pub at: u64,
    pub kind: String,
    pub release_id: Option<String>,
    pub sha256: Option<String>,
    pub principal_id: Option<String>,
    pub expected_active: Option<String>,
    pub code: Option<String>,
    pub count: Option<u64>,
    pub prev: Option<String>,
}

/// What a caller says about a new line; the chain adds `seq` and `prev`.
#[derive(Clone, Debug, Default)]
pub struct Entry {
    pub kind: &'static str,
    pub release_id: Option<String>,
    pub sha256: Option<String>,
    pub principal_id: Option<String>,
    pub expected_active: Option<String>,
    pub code: Option<String>,
    pub count: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Broken {
    pub line: usize,
    pub reason: String,
    /// `history_broken` for a gap, an edit or a half line; `history_truncated` for a record whose link is no longer there.
    pub code: &'static str,
}

/// Where a record of the system keeps its own link of the chain: the number of the line and the hash of its text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Anchor {
    pub seq: u64,
    pub line_sha256: String,
}

pub struct Chain {
    pub lines: Vec<Line>,
    /// The hash of every line as written, in order: `hashes[seq - 1]`.
    hashes: Vec<String>,
    /// The file as read: the next link is written after it.
    text: String,
}

impl Chain {
    /// The anchor of the line with this number.
    pub fn anchor(&self, seq: u64) -> Option<Anchor> {
        let hash = self.hashes.get(seq.checked_sub(1)? as usize)?;
        Some(Anchor {
            seq,
            line_sha256: hash.clone(),
        })
    }

    /// Whether the line the anchor names is still in the chain at its number, unchanged.
    pub fn holds(&self, anchor: &Anchor) -> bool {
        anchor
            .seq
            .checked_sub(1)
            .and_then(|i| self.hashes.get(i as usize))
            .is_some_and(|hash| *hash == anchor.line_sha256)
    }
}

pub fn digest(raw: &str) -> String {
    Sha256::digest(raw.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn broken(line: usize, reason: impl Into<String>) -> Broken {
    Broken {
        line,
        reason: reason.into(),
        code: "history_broken",
    }
}

/// The verified chain; a missing file is an empty history.
pub fn read(canon: &Dir) -> Result<Chain, Broken> {
    let text = match canon.read_to_string(HISTORY) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Ok(Chain {
                lines: vec![],
                hashes: vec![],
                text: String::new(),
            });
        }
        Err(e) => return Err(broken(0, format!("the history cannot be read: {e}"))),
    };
    if !text.is_empty() && !text.ends_with('\n') {
        return Err(broken(
            text.lines().count(),
            "the last line is not finished",
        ));
    }
    let rows: Vec<&str> = text.split('\n').filter(|row| !row.is_empty()).collect();
    let mut lines = Vec::with_capacity(rows.len());
    for (index, row) in rows.iter().enumerate() {
        let number = index + 1;
        let line: Line = serde_json::from_str(row)
            .map_err(|_| broken(number, "the line is not JSON of the needed shape"))?;
        if line.seq != number as u64 {
            return Err(broken(
                number,
                format!("seq {}, expected {number}: the chain has a gap", line.seq),
            ));
        }
        let expected = (index > 0).then(|| digest(rows[index - 1]));
        if line.prev != expected {
            return Err(broken(
                number,
                "prev does not match the hash of the line before: the line is outside the chain",
            ));
        }
        if !KINDS.contains(&line.kind.as_str()) {
            return Err(broken(number, format!("unknown kind '{}'", line.kind)));
        }
        lines.push(line);
    }
    let hashes = rows.iter().map(|row| digest(row)).collect();
    Ok(Chain {
        lines,
        hashes,
        text,
    })
}

/// Appends one link to the verified chain and returns it with its anchor.
pub fn append(canon: &Dir, at: u64, entry: Entry) -> Result<(Line, Anchor), Broken> {
    let chain = read(canon)?;
    let line = Line {
        seq: chain.lines.len() as u64 + 1,
        at,
        kind: entry.kind.to_owned(),
        release_id: entry.release_id,
        sha256: entry.sha256,
        principal_id: entry.principal_id,
        expected_active: entry.expected_active,
        code: entry.code,
        count: entry.count,
        prev: chain.hashes.last().cloned(),
    };
    let raw = serde_json::to_string(&line).map_err(|e| broken(0, e.to_string()))?;
    // Written whole: half a line left by a full disk would close the history to every later decision.
    let text = format!("{}{raw}\n", chain.text);
    canon
        .write(HISTORY, text.as_bytes(), 0o644)
        .map_err(|e| broken(0, format!("the history cannot be written: {e}")))?;
    let anchor = Anchor {
        seq: line.seq,
        line_sha256: digest(&raw),
    };
    Ok((line, anchor))
}

/// A record of the system (an approval, a decline, the active edition) and the link of the chain it points to.
pub fn anchor_of(record: &serde_json::Value) -> Option<Anchor> {
    serde_json::from_value(record["history_line"].clone()).ok()
}

/// The chain and every record that points into it: a record whose link is gone (the tail of the history cut off, a
/// line replaced) stops the decisions just as a gap does.
pub fn verified(canon: &Dir) -> Result<Chain, Broken> {
    let chain = read(canon)?;
    let mut records = vec!["active.json".to_owned()];
    for dir in ["approvals", "declines"] {
        // A folder of records that cannot be listed (a link, not a folder) is not "no records": they could not
        // be checked against the chain, so the history counts as broken.
        let entries = match canon.list(dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(broken(0, format!("folder {dir} cannot be read: {e}"))),
        };
        let mut files: Vec<String> = entries
            .into_iter()
            .map(|e| format!("{dir}/{}", e.name.to_string_lossy()))
            .collect();
        files.sort();
        records.extend(
            files
                .into_iter()
                .filter(|f| Path::new(f).extension().is_some_and(|e| e == "json")),
        );
    }
    for file in records {
        let bytes = match canon.read(&file) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => {
                return Err(broken(
                    0,
                    format!("record {} cannot be read: {e}", name(&file)),
                ));
            }
        };
        let value: serde_json::Value = serde_json::from_slice(&bytes)
            .map_err(|_| broken(0, format!("record {} cannot be read", name(&file))))?;
        let Some(anchor) = anchor_of(&value) else {
            return Err(Broken {
                line: 0,
                reason: format!(
                    "record {} has no link to a line of the history",
                    name(&file)
                ),
                code: "history_truncated",
            });
        };
        if !chain.holds(&anchor) {
            return Err(Broken {
                line: anchor.seq as usize,
                reason: format!(
                    "line {} of record {} is not in the history: the tail of the history is cut off or the line is replaced",
                    anchor.seq,
                    name(&file)
                ),
                code: "history_truncated",
            });
        }
    }
    Ok(chain)
}

fn name(path: &str) -> String {
    let path = Path::new(path);
    path.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}
