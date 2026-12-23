//! Input limits, identifier checks and secret handling for the providers slice.
//! Self-contained safe Rust: zero unsafe code.
use ring::hmac;
use serde::{Deserialize, Serialize};
use std::{
    fmt,
    hint::black_box,
    sync::atomic::{Ordering, compiler_fence},
};

pub(in super::super) const PROMPT_BYTES: usize = 65536;
pub(in super::super) const INSTRUCTION_CHARS: usize = 24000;
pub(in super::super) const REPLY_CHARS: usize = 20_000;
pub(in super::super) const REPLY_BYTES: usize = 65_536;
pub(super) const CAPTURE_MAX: usize = 128 << 10;
pub(super) const FRAME: usize = 16384;
pub(super) const BODY: usize = 2 << 20;
pub(super) const ARCHIVE: usize = 34 << 20;

const MASK: &str = "[private]";
/// Secrets shorter than this are not redacted: replacing them would mangle ordinary text.
const MIN_SECRET: usize = 4;

/// Overwrites sensitive owned bytes without unsafe code.
pub(super) fn wipe(bytes: &mut [u8]) {
    bytes.fill(0);
    black_box(&*bytes);
    compiler_fence(Ordering::SeqCst);
}

/// Overwrites an owned String's backing buffer and leaves it empty.
pub(super) fn wipe_string(value: &mut String) {
    let mut bytes = std::mem::take(value).into_bytes();
    wipe(&mut bytes);
}

/// Constant-time equality via HMAC-SHA256 verification (does not leak length).
pub(super) fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    let key = hmac::Key::new(hmac::HMAC_SHA256, b"hornhoof-ct-eq-v1");
    let tag = hmac::sign(&key, a);
    hmac::verify(&key, b, tag.as_ref()).is_ok()
}

/// Profile id: the literal `main`, or `^p[0-9a-f]{1,39}$`.
pub(in super::super) fn profile_id(s: &str) -> bool {
    s == "main" || runtime_profile_id(s)
}

/// OpenCode runtime profile id: `^p[0-9a-f]{1,39}$` (`main` is Codex-only).
pub(super) fn runtime_profile_id(s: &str) -> bool {
    s.strip_prefix('p').is_some_and(|h| {
        (1..=39).contains(&h.len()) && h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

/// Agent (employee) id: 1..=100 chars of `[A-Za-z0-9_-]`.
/// Matches the public client contract, console hub, and activity signal rules.
pub(in super::super) fn agent_id(s: &str) -> bool {
    (1..=100).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// A prompt must be non-blank, at most PROMPT_BYTES, and free of control
/// characters other than newline, carriage return and tab.
pub(super) fn prompt(s: &str) -> bool {
    !s.trim().is_empty()
        && s.len() <= PROMPT_BYTES
        && !s
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
}

/// One explicit character and UTF-8 byte upper bound shared by CLI and API replies.
pub(in super::super) fn reply_within_bounds(s: &str) -> bool {
    s.len() <= REPLY_BYTES && s.chars().count() <= REPLY_CHARS
}

/// Secret value. Zeroed safely on drop, constant-time compared, never printed.
#[derive(Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub(in super::super) struct Secret(String);

impl Secret {
    pub(in super::super) fn new(value: String) -> Self {
        Self(value)
    }

    pub(super) fn as_str(&self) -> &str {
        &self.0
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl PartialEq for Secret {
    fn eq(&self, other: &Self) -> bool {
        ct_eq(self.0.as_bytes(), other.0.as_bytes())
    }
}

impl Eq for Secret {}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(MASK)
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        wipe_string(&mut self.0);
    }
}

/// Removes known secret values from text before it is logged, stored or shown.
#[derive(Clone)]
pub(in super::super) struct Redactor {
    exact: Vec<String>,
    scrub_tokens: bool,
}

impl Drop for Redactor {
    fn drop(&mut self) {
        for item in &mut self.exact {
            wipe_string(item);
        }
    }
}

impl fmt::Debug for Redactor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(MASK)
    }
}

fn is_token_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'+' | b'/' | b'=' | b':' | b'~')
}

fn token_span_len(s: &str) -> usize {
    s.bytes().take_while(|&b| is_token_byte(b)).count()
}

fn scrub_inline_tokens(input: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < bytes.len() {
        let rest_lower = &lower[i..];
        let mut matched: Option<(usize, usize)> = None;
        for prefix in [
            "authorization: bearer ",
            "bearer ",
            "access_token=",
            "refresh_token=",
            "api_key=",
            "api-key: ",
            "api-key:",
            "authorization: ",
            "authorization:",
            "user_code=",
        ] {
            if rest_lower.starts_with(prefix) {
                let val_start = i + prefix.len();
                let val_len = token_span_len(&input[val_start..]);
                if val_len >= MIN_SECRET {
                    matched = Some((prefix.len(), val_len));
                    break;
                }
            }
        }
        if let Some((prefix_len, val_len)) = matched {
            out.push_str(&input[i..i + prefix_len]);
            out.push_str(MASK);
            i += prefix_len + val_len;
            continue;
        }
        if rest_lower.starts_with("sk-") && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric()) {
            let tail_len = token_span_len(&input[i + 3..]);
            if tail_len >= 8 {
                out.push_str(MASK);
                i += 3 + tail_len;
                continue;
            }
        }
        if let Some(c) = input[i..].chars().next() {
            out.push(c);
            i += c.len_utf8();
        }
    }
    out
}

impl Redactor {
    pub(in super::super) fn new(inputs: &[&str]) -> Self {
        let mut v: Vec<String> = inputs
            .iter()
            .map(|s| s.trim())
            .filter(|s| s.len() >= MIN_SECRET)
            .map(str::to_string)
            .collect();
        // Longest first, so a secret that contains another one is masked whole.
        v.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        v.dedup();
        Redactor {
            exact: v,
            scrub_tokens: false,
        }
    }

    pub(in super::super) fn with_token_scrub(inputs: &[&str]) -> Self {
        let mut r = Self::new(inputs);
        r.scrub_tokens = true;
        r
    }

    /// Single pass, so the mask itself is never re-scanned by a later pattern.
    pub(in super::super) fn scrub(&self, t: &str) -> String {
        self.scrub_with(t, false)
    }

    /// F91 R3 (F65 (5)): [`Self::scrub`], and how many places it cut (masks it added).
    pub(in super::super) fn scrub_counting(&self, t: &str) -> (String, usize) {
        let out = self.scrub(t);
        let cut = out
            .matches(MASK)
            .count()
            .saturating_sub(t.matches(MASK).count());
        (out, cut)
    }

    /// For a screen: a private path that is longer than the mask is replaced by the mask plus
    /// spaces of the same width, so the CLI's own column layout (status lines, borders) holds.
    pub(in super::super) fn scrub_screen(&self, t: &str) -> String {
        self.scrub_with(t, true)
    }

    fn scrub_with(&self, t: &str, keep_width: bool) -> String {
        let mut out = String::with_capacity(t.len());
        let mut i = 0;
        while i < t.len() {
            let rest = &t[i..];
            if let Some(p) = self.exact.iter().find(|p| rest.starts_with(p.as_str())) {
                out.push_str(MASK);
                if keep_width {
                    let (was, now) = (p.chars().count(), MASK.chars().count());
                    out.extend(std::iter::repeat_n(' ', was.saturating_sub(now)));
                }
                i += p.len();
            } else if let Some(c) = rest.chars().next() {
                out.push(c);
                i += c.len_utf8();
            }
        }
        if self.scrub_tokens {
            scrub_inline_tokens(&out)
        } else {
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids() {
        assert!(
            profile_id("main") && profile_id("p0") && profile_id(&format!("p{}", "a".repeat(39)))
        );
        assert!(!runtime_profile_id("main") && runtime_profile_id("p0"));
        assert!(
            !profile_id("p")
                && !profile_id("P1")
                && !profile_id("pg")
                && !profile_id(&format!("p{}", "1".repeat(40)))
        );
        assert!(
            agent_id("dev-1_a")
                && agent_id(&"a".repeat(100))
                && !agent_id("")
                && !agent_id(".x")
                && !agent_id("a/b")
                && !agent_id(&"a".repeat(101))
        );
    }

    #[test]
    fn scrub_and_debug() {
        let r = Redactor::new(&["sk-abc123", "sk-abc123456", " "]);
        assert_eq!(
            r.scrub("k=sk-abc123456 z sk-abc123 ü"),
            "k=[private] z [private] ü"
        );
        assert_eq!(format!("{:?}", Secret::new("x".into())), "[private]");
        assert_eq!(Secret::new("same".into()), Secret::new("same".into()));
        assert_ne!(Secret::new("same".into()), Secret::new("diff".into()));
        assert!(
            prompt("hi\n")
                && !prompt("  ")
                && !prompt("a\0")
                && !prompt(&"a".repeat(PROMPT_BYTES + 1))
        );
    }

    #[test]
    fn reply_bounds_enforce_chars_and_utf8_bytes() {
        assert!(reply_within_bounds(&"я".repeat(REPLY_CHARS)));
        assert!(!reply_within_bounds(&"я".repeat(REPLY_CHARS + 1)));
        assert!(reply_within_bounds(&"🚀".repeat(REPLY_BYTES / 4)));
        assert!(!reply_within_bounds(&"🚀".repeat(REPLY_BYTES / 4 + 1)));
    }
}
