use super::{Found, antigravity, claude, codex, hashed, kimi};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};

fn token(claims: Value) -> String {
    format!("head.{}.sign", URL_SAFE_NO_PAD.encode(claims.to_string()))
}

#[test]
fn the_digest_tells_accounts_apart_and_never_holds_the_id() {
    let one = hashed("plan", "user-1/space");
    assert_eq!(one, hashed("plan", "user-1/space"));
    assert_ne!(one, hashed("plan", "user-2/space"));
    assert_ne!(one, hashed("kimi", "user-1/space"));
    assert_eq!(one.len(), 32);
    assert!(!one.contains("user-1"));
}

#[test]
fn each_sign_in_is_read_for_what_it_tells() {
    let auth = json!({"tokens": {"account_id": "space", "id_token": token(json!({"email": "a@b.c",
        "https://api.openai.com/auth": {"chatgpt_user_id": "u1", "chatgpt_plan_type": "pro"}}))}});
    let found = |id: &str, mail: Option<&str>, plan: Option<&str>| {
        Some(Found {
            id: id.into(),
            mail: mail.map(str::to_owned),
            plan: plan.map(str::to_owned),
        })
    };
    assert_eq!(codex(&auth), found("u1/space", Some("a@b.c"), Some("pro")));
    let config = json!({"oauthAccount": {"accountUuid": "u", "organizationUuid": "o", "emailAddress": "a@b.c"}});
    let credentials = json!({"claudeAiOauth": {"subscriptionType": "max"}});
    assert_eq!(
        claude(&credentials, &config),
        found("u/o", Some("a@b.c"), Some("max"))
    );
    let access = json!({"access_token": token(json!({"sub": "k1"}))});
    assert_eq!(kimi(&access), found("k1", None, None));
    assert_eq!(codex(&json!({"OPENAI_API_KEY": "x"})), None);
    let kept = json!({"token": {}, "auth_method": "consumer", "id_token_email": " A@B.c "});
    assert_eq!(antigravity(&kept), found("a@b.c", Some("A@B.c"), None));
    assert_eq!(antigravity(&json!({"token": {}})), None);
    assert_eq!(antigravity(&json!({"id_token_email": " "})), None);
}
