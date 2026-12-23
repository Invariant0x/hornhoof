//! F07: how a repository's project is checked, as its department gave it: a container image by digest, the
//! command (argv, no shell) and the timeout. The server only carries these; nothing here runs. What integrate
//! saw is copied into the task's record, and every later step compares that copy with what the department says
//! now (a rule that changed between start and finish refuses the receipt).
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The longest the project's checks may run, in seconds.
pub(super) const TIMEOUT_MAX_SEC: u64 = 900;

/// The rules of one repository's checks. All three exist or the repository has none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CheckRule {
    /// `sha256:` and 64 lowercase hex: an image by digest, pulled by nobody.
    pub(super) image: String,
    /// The command: 1–32 strings of 1–256 characters, no NUL or control character; never run by a shell.
    pub(super) argv: Vec<String>,
    /// Seconds, 1 to 900.
    pub(super) timeout: u32,
}

/// The rules from the repository the department answered with (`repository_of`); `None` when the department
/// gave none, and for anything that is not wholly valid (never half of a rule).
pub(super) fn rule_of(repository: &Value) -> Option<CheckRule> {
    let image = repository["checkImage"].as_str()?;
    let digest = image.strip_prefix("sha256:")?;
    if digest.len() != 64
        || !digest
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        return None;
    }
    let argv = repository["checkCommand"]
        .as_array()?
        .iter()
        .map(|part| part.as_str().map(str::to_owned))
        .collect::<Option<Vec<String>>>()?;
    let plain = |part: &String| {
        (1..=256).contains(&part.chars().count()) && !part.chars().any(char::is_control)
    };
    if !(1..=32).contains(&argv.len()) || !argv.iter().all(plain) {
        return None;
    }
    let timeout = repository["checkTimeoutSec"].as_u64()?;
    if !(1..=TIMEOUT_MAX_SEC).contains(&timeout) {
        return None;
    }
    Some(CheckRule {
        image: image.to_owned(),
        argv,
        timeout: u32::try_from(timeout).ok()?,
    })
}
