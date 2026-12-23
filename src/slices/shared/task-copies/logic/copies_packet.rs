//! R1 (F65, F91-OWNER-REVIEW): the review packet of a task's head, built by the server on the mirror alone
//! (Git through `guarded`, never in a copy or the agent's clone): the log and the diff from the merge base
//! with the base to exactly the commit, with fixed options so the same commit on the same merge base gives
//! the same text (and sha-256) again. The base moving on gives another merge base, so another packet: a
//! review of the earlier one no longer stands (F65 P2), which is safe.
//!
//! Nothing may reach the reviewer as less than its text (F65 P1): a path Git would show as one "Binary
//! files … differ" line (one NUL is enough, also in a script) builds no packet (`binary_files`), nor does
//! a gitlink, shown as one "Subproject commit" line (`submodule_changes`), nor a log or diff that is not
//! UTF-8, whose other bytes would reach the reviewer as "�", or that holds a bidi control making code read
//! otherwise than it runs (`non_text`, P5, N2); the owner decides. Paths that
//! look like secrets build none (R6 minimum, `sensitive_files`), nor does one past [`MAX_PACKET`]. Every
//! Git run here is read within [`TIMEOUT`] (F65 P3).
//!
//! F65 P4: the commit messages and the diff are the author's text, and may speak to the reviewer as if
//! they were instructions. Here they are only data; framing them for the reviewer's model is R7's.

use super::super::git::git_mirror_capped;
use super::*;
use sha2::{Digest, Sha256};
use std::path::Path;
use std::time::Duration;

/// How long one Git run for a packet may take, its output read whole (F65 P3).
const TIMEOUT: Duration = Duration::from_secs(30);

/// The packet of one commit for its reviewer: the commit, the merge base it is from, the text, and its
/// sha-256 (hex).
pub(in super::super) struct Packet {
    pub(in super::super) commit: String,
    pub(in super::super) merge_base: String,
    pub(in super::super) text: String,
    pub(in super::super) sha256: String,
}

impl Place {
    /// The review packet of `commit`, or of the head of the task's branch on the mirror when none is
    /// named (Liza, A). The commit must be that head and share history with the base: `no_packet`
    /// otherwise (or when Git cannot build it in time), then `sensitive_files`, `submodule_changes`,
    /// `binary_files`, `non_text`, `too_large`.
    pub(in super::super) fn review_packet(
        &self,
        target: &Target,
        commit: Option<&str>,
    ) -> Result<Packet, &'static str> {
        let none = |_: Refusal| "no_packet";
        if commit.is_some_and(|c| !full_id(c)) {
            return Err("no_packet");
        }
        self.check_target(target).map_err(none)?;
        self.take_mirror(target).map_err(none)?;
        let mirror_rel = self.mirror_rel(target).map_err(none)?;
        let mirror = self.abs(&mirror_rel).map_err(none)?;
        let head = self
            .commit_of(&mirror, &format!("refs/heads/{}", target.branch()))
            .map_err(none)?
            .ok_or("no_packet")?;
        if commit.is_some_and(|c| c != head) {
            return Err("no_packet");
        }
        let commit = head;
        let base = self
            .commit_of(&mirror, &format!("refs/heads/{}", target.base))
            .map_err(none)?
            .ok_or("no_packet")?;
        let merge_base = self
            .must(&mirror, &["merge-base", &base, &commit])
            .map_err(none)?;
        if !full_id(&merge_base) {
            return Err("no_packet");
        }
        // Every changed path with its modes (`:old new old-id new-id status\0path\0`, renames off).
        let raw = self.part(
            &mirror_rel,
            &[
                "diff",
                "--no-color",
                "--no-ext-diff",
                "--no-renames",
                "--raw",
                "--no-abbrev",
                "-z",
                &merge_base,
                &commit,
            ],
        )?;
        let changes = changes(&raw).ok_or("no_packet")?;
        if changes.iter().any(|(_, path)| sensitive(path)) {
            return Err("sensitive_files");
        }
        if changes.iter().any(|(gitlink, _)| *gitlink) {
            return Err("submodule_changes");
        }
        // A path Git would not show as text counts `-` lines added and removed.
        let counts = self.part(
            &mirror_rel,
            &[
                "diff",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
                "--no-renames",
                "--numstat",
                "-z",
                &merge_base,
                &commit,
            ],
        )?;
        if counts
            .split(|&b| b == 0)
            .any(|line| line.starts_with(b"-\t-\t"))
        {
            return Err("binary_files");
        }
        let range = format!("{merge_base}..{commit}");
        let log = self.part(
            &mirror_rel,
            &[
                "log",
                "--no-color",
                "--no-decorate",
                "--no-show-signature",
                "--format=commit %H%nAuthor: %an%nDate:   %aI%n%n%B",
                &range,
            ],
        )?;
        let diff = self.part(
            &mirror_rel,
            &[
                "diff",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
                "--find-renames",
                "--full-index",
                "--unified=3",
                "--diff-algorithm=myers",
                "--src-prefix=a/",
                "--dst-prefix=b/",
                &merge_base,
                &commit,
            ],
        )?;
        let mut text = format!(
            "Review packet\ntask: {}\ncommit: {commit}\nmerge base: {merge_base}\n\n",
            target.task_id
        );
        // F65 P5: bytes that are not UTF-8 would reach the reviewer as "�", unseen: no packet. N2 (Trojan
        // Source): nor may a bidi control make the code read otherwise than it runs.
        let text_of = |bytes: Vec<u8>| {
            String::from_utf8(bytes)
                .ok()
                .filter(|text| !text.chars().any(bidi))
                .ok_or("non_text")
        };
        text.push_str(&text_of(log)?);
        text.push('\n');
        text.push_str(&text_of(diff)?);
        if text.len() > MAX_PACKET {
            return Err("too_large");
        }
        let sha256 = format!("{:x}", Sha256::digest(text.as_bytes()));
        Ok(Packet {
            commit,
            merge_base,
            text,
            sha256,
        })
    }

    /// What Git on the mirror writes (guarded) within [`TIMEOUT`], at most [`MAX_PACKET`] bytes: past it
    /// `too_large`, Git failing or late `no_packet`.
    fn part(&self, mirror_rel: &Path, args: &[&str]) -> Result<Vec<u8>, &'static str> {
        let mirror = self.abs(mirror_rel).map_err(|_| "no_packet")?;
        let cap = u64::try_from(MAX_PACKET)
            .unwrap_or(u64::MAX)
            .saturating_add(1);
        let (bytes, ok) = self
            .guarded(mirror_rel, || {
                git_mirror_capped(&mirror, self.transports, args, cap, TIMEOUT)
                    .map_err(|m| refuse("git", m))
            })
            .map_err(|_| "no_packet")?;
        if bytes.len() > MAX_PACKET {
            Err("too_large")
        } else if ok {
            Ok(bytes)
        } else {
            Err("no_packet")
        }
    }
}

/// The changes of `diff --raw -z --no-renames`: whether each is a gitlink on either side (mode 160000),
/// and its path. `None` when the output is not of that form.
fn changes(raw: &[u8]) -> Option<Vec<(bool, &[u8])>> {
    let mut parts = raw.split(|&b| b == 0).filter(|p| !p.is_empty());
    let mut found = Vec::new();
    while let Some(meta) = parts.next() {
        let meta = meta.strip_prefix(b":")?;
        let mut modes = meta.split(|&b| b == b' ');
        let old = modes.next()?;
        let new = modes.next()?;
        let path = parts.next()?;
        found.push((old == b"160000" || new == b"160000", path));
    }
    Some(found)
}

/// F65 N2: a bidi control that reorders what is shown (U+202A–202E embeddings and overrides, U+2066–2069
/// isolates, and the marks LRM U+200E, RLM U+200F, ALM U+061C).
fn bidi(c: char) -> bool {
    matches!(
        c,
        '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}' | '\u{061c}'
    )
}

/// A commit named in full: 40 lowercase hex digits.
fn full_id(text: &str) -> bool {
    text.len() == 40
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// R6 minimum: a path whose last part looks like a secret, in any case: `.env`, `.env.*`, `.netrc`,
/// `.npmrc`, `.pypirc`, `.pgpass`, `.git-credentials`, `credentials*`, `id_*`, and `*.pem`, `*.key`,
/// `*.p12`, `*.pfx`, `*.jks`, `*.keystore`, `*.kdbx`.
fn sensitive(path: &[u8]) -> bool {
    const NAMES: [&str; 6] = [
        ".env",
        ".netrc",
        ".npmrc",
        ".pypirc",
        ".pgpass",
        ".git-credentials",
    ];
    const ENDS: [&str; 7] = [".pem", ".key", ".p12", ".pfx", ".jks", ".keystore", ".kdbx"];
    let name = path.rsplit(|&b| b == b'/').next().unwrap_or_default();
    let name = String::from_utf8_lossy(name).to_lowercase();
    !name.is_empty()
        && (NAMES.contains(&name.as_str())
            || name.starts_with(".env.")
            || name.starts_with("id_")
            || name.starts_with("credentials")
            || ENDS.iter().any(|end| name.ends_with(end)))
}
