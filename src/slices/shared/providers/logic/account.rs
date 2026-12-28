//! F100: whose account a sign-in is, as far as what it left on this computer tells: a digest of the account's id
//! (two sign-ins of one account are one subscription; the id itself never leaves), the mail it is registered to and
//! the plan. Nothing of it is logged. Claude's `setup-token` keeps a token alone and names none of the three.
use super::profiles::Target;
use super::runtime;
use super::session::grant_of;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

/// The id is the program's own; the mail and the plan are only shown.
#[derive(Debug, PartialEq)]
struct Found {
    id: String,
    mail: Option<String>,
    plan: Option<String>,
}

fn read(t: &Target, name: &str) -> Option<Value> {
    let (dir, rel) = grant_of(&t.home)?;
    serde_json::from_str(&dir.read_to_string(rel.join(name)).ok()?).ok()
}

fn claims(token: &Value) -> Option<Value> {
    let payload = token.as_str()?.split('.').nth(1)?;
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).ok()?).ok()
}

fn text(value: &Value) -> Option<&str> {
    value.as_str().filter(|s| !s.is_empty())
}

fn codex(auth: &Value) -> Option<Found> {
    let claims = claims(&auth["tokens"]["id_token"])?;
    let openai = &claims["https://api.openai.com/auth"];
    // The workspace id alone is the same for everybody of a team.
    let user = text(&openai["chatgpt_user_id"])?;
    Some(Found {
        id: format!("{user}/{}", text(&auth["tokens"]["account_id"])?),
        mail: text(&claims["email"]).map(str::to_owned),
        plan: text(&openai["chatgpt_plan_type"]).map(str::to_owned),
    })
}

/// A full sign-in of Claude: `.claude.json` beside a `setup-token` says nothing of that token.
fn claude(credentials: &Value, config: &Value) -> Option<Found> {
    let account = &config["oauthAccount"];
    let user = text(&account["accountUuid"])?;
    Some(Found {
        id: format!("{user}/{}", text(&account["organizationUuid"])?),
        mail: text(&account["emailAddress"]).map(str::to_owned),
        plan: text(&credentials["claudeAiOauth"]["subscriptionType"]).map(str::to_owned),
    })
}

fn kimi(credentials: &Value) -> Option<Found> {
    let claims = claims(&credentials["access_token"])?;
    let id = text(&claims["sub"]).or_else(|| text(&claims["user_id"]))?;
    Some(Found {
        id: id.to_owned(),
        mail: None,
        plan: None,
    })
}

/// Antigravity keeps no id of the account beside its token, only its mail.
fn antigravity(kept: &Value) -> Option<Found> {
    let mail = text(&kept["id_token_email"]).map(str::trim)?;
    (!mail.is_empty()).then(|| Found {
        id: mail.to_lowercase(),
        mail: Some(mail.to_owned()),
        plan: None,
    })
}

fn hashed(kind: &str, id: &str) -> String {
    let mut hash = Sha256::new();
    for part in ["hornhoof-account", kind, id] {
        hash.update(part.as_bytes());
        hash.update([0]);
    }
    runtime::hex_of(&hash.finalize()[..16])
}

/// Adds `account`, `mail` and `plan` of the sign-in of `t` to its row of the profiles list, where it tells them.
pub(super) fn describe(t: &Target, row: &mut Map<String, Value>) {
    let found = match t.kind.as_str() {
        "plan" => read(t, "auth.json").and_then(|auth| codex(&auth)),
        "claude" => read(t, ".credentials.json")
            .zip(read(t, ".claude.json"))
            .and_then(|(credentials, config)| claude(&credentials, &config)),
        "kimi" => read(t, "credentials/kimi-code.json").and_then(|c| kimi(&c)),
        "antigravity" => read(t, ".gemini/antigravity-cli/antigravity-oauth-token")
            .and_then(|kept| antigravity(&kept)),
        _ => None,
    };
    let Some(found) = found else {
        return;
    };
    row.insert("account".into(), hashed(&t.kind, &found.id).into());
    for (field, value) in [("mail", found.mail), ("plan", found.plan)] {
        if let Some(value) = value {
            row.insert(field.into(), value.into());
        }
    }
}

#[cfg(test)]
#[path = "../tests/account_tests.rs"]
mod tests;
