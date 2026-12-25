//! The one-time codes that link a Slack account: how long one lives, and the limit on wrong ones.

use super::model::State;
use app_platform::ports::linking::hex;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const CODE_TTL_MS: u64 = 10 * 60 * 1000;
/// How long an account that sent its code waits for the person to confirm it in the app.
pub(super) const PENDING_TTL_MS: u64 = 10 * 60 * 1000;
const HOUR_MS: u64 = 60 * 60 * 1000;
/// Wrong codes one account may send in an hour.
const WRONG_PER_SENDER: usize = 5;
/// Wrong codes from all accounts in an hour after which refusals stop being answered; nobody is locked out.
const WRONG_BEFORE_QUIET: usize = 50;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Code {
    pub digest: String,
    pub member_id: String,
    pub name: String,
    pub owner: bool,
    pub expires_at: u64,
}

impl State {
    pub fn prune_codes(&mut self, now: u64) {
        self.codes.retain(|c| c.expires_at > now);
        self.pending.retain(|_, p| p.expires_at > now);
        for times in self.bad_tries.values_mut() {
            times.retain(|t| t + HOUR_MS > now);
        }
        self.bad_tries.retain(|_, times| !times.is_empty());
    }

    /// A new code (16 random bytes in base64url) for this person and when it expires: any older one of theirs
    /// stops working.
    pub fn issue_code(
        &mut self,
        member: &str,
        name: &str,
        owner: bool,
        now: u64,
        random: [u8; 16],
    ) -> (String, u64) {
        self.prune_codes(now);
        self.codes.retain(|c| c.member_id != member);
        let code = URL_SAFE_NO_PAD.encode(random);
        let expires_at = now + CODE_TTL_MS;
        self.codes.push(Code {
            digest: digest(&code),
            member_id: member.to_owned(),
            name: name.to_owned(),
            owner,
            expires_at,
        });
        (code, expires_at)
    }

    /// Takes the code out (it works once) and returns whose it was.
    fn take_code(&mut self, code: &str, now: u64) -> Option<Code> {
        self.prune_codes(now);
        let wanted = digest(code.trim());
        let at = self.codes.iter().position(|c| same(&c.digest, &wanted))?;
        Some(self.codes.remove(at))
    }

    /// A code seen anywhere but in a direct channel is spent and links nobody.
    pub fn burn_code(&mut self, code: &str, now: u64) {
        let _ = self.take_code(code, now);
    }

    /// Whose code an account sent, or the machine code of the refusal. A wrong code is counted.
    pub fn redeem_code(
        &mut self,
        sender: &str,
        code: &str,
        now: u64,
    ) -> Result<Code, &'static str> {
        self.prune_codes(now);
        if self.bad_tries.get(sender).map_or(0, Vec::len) >= WRONG_PER_SENDER {
            return Err("too_many_attempts");
        }
        self.take_code(code, now).ok_or_else(|| {
            for key in [sender, "*"] {
                self.bad_tries.entry(key.to_owned()).or_default().push(now);
            }
            "code_invalid"
        })
    }

    /// Many wrong codes from many accounts: refusals stop being answered.
    pub fn quiet(&self) -> bool {
        self.bad_tries.get("*").map_or(0, Vec::len) >= WRONG_BEFORE_QUIET
    }
}

fn digest(code: &str) -> String {
    hex(&Sha256::digest(code.as_bytes()))
}

fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}
