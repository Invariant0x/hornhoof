use std::{sync::Arc, time::Duration};

pub(super) struct Message {
    pub to: String,
    pub subject: &'static str,
    pub text: String,
}

pub(super) type Sender = Arc<dyn Fn(Message) + Send + Sync>;

pub(super) fn message(
    to: String,
    origin: &str,
    token: &str,
    language: &str,
    change: bool,
) -> Message {
    let (subject, body) = match (language, change) {
        ("ru", true) => (
            "Подтвердите новую почту в Hornhoof",
            "Чтобы сменить почту для входа, откройте ссылку в течение 10 минут. Если вы не меняли почту, проигнорируйте это письмо.",
        ),
        ("pt-BR", true) => (
            "Confirme seu novo e-mail no Hornhoof",
            "Abra o link em até 10 minutos para alterar seu e-mail de acesso. Se não foi você, ignore esta mensagem.",
        ),
        (_, true) => (
            "Confirm your new Hornhoof email",
            "Open this link within 10 minutes to change your sign-in email. If you did not request this, ignore this email.",
        ),
        ("ru", false) => (
            "Вход в Hornhoof",
            "Откройте одноразовую ссылку в течение 10 минут. Если вы не запрашивали вход, проигнорируйте письмо.",
        ),
        ("pt-BR", false) => (
            "Entrar no Hornhoof",
            "Use este link uma única vez nos próximos 10 minutos. Se você não solicitou o acesso, ignore este e-mail.",
        ),
        _ => (
            "Sign in to Hornhoof",
            "Use this link once within 10 minutes. If you didn't request it, ignore this email.",
        ),
    };
    Message {
        to,
        subject,
        // The page says of a dead link to a new address that it is dead: opening the project would look like a change.
        text: format!(
            "{body}\n\n{origin}/#{}={token}",
            if change { "email" } else { "login" }
        ),
    }
}

// Cloudflare uses a structured sender. Resend accepts a mailbox with a display name.
fn sender(from: &str, cloudflare: bool) -> serde_json::Value {
    if cloudflare {
        serde_json::json!({ "address": from, "name": "Hornhoof" })
    } else if from.contains('<') {
        from.into()
    } else {
        format!("Hornhoof <{from}>").into()
    }
}

#[cfg(test)]
#[test]
fn branded_sender_keeps_the_configured_address_and_transport_format() {
    let from = "login@example.org";
    assert_eq!(
        sender(from, true),
        serde_json::json!({"address":from, "name":"Hornhoof"})
    );
    assert_eq!(sender(from, false), "Hornhoof <login@example.org>");
    assert_eq!(
        sender("Team <login@example.org>", false),
        "Team <login@example.org>"
    );
}

fn endpoint(account: Option<String>) -> Option<String> {
    match account {
        None => Some("https://api.resend.com/emails".to_owned()),
        Some(id) if id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()) => Some(format!(
            "https://api.cloudflare.com/client/v4/accounts/{id}/email/sending/send"
        )),
        Some(_) => None,
    }
}

#[cfg(test)]
#[test]
fn mail_token_only_goes_to_the_configured_service() {
    let id = "0123456789abcdef".repeat(2);
    assert_eq!(
        endpoint(None).as_deref(),
        Some("https://api.resend.com/emails")
    );
    assert_eq!(
        endpoint(Some(id.clone())),
        Some(format!(
            "https://api.cloudflare.com/client/v4/accounts/{id}/email/sending/send"
        ))
    );
    assert!(endpoint(Some(String::new())).is_none());
    assert!(endpoint(Some(format!("{id}/other"))).is_none());
}

/// The mail sender, when the host set its key and sender. `env` reads a setting the host granted this slice.
pub(super) fn configured(env: impl Fn(&str) -> Option<String>) -> Option<Sender> {
    // A test build can only use the injected in-memory outbox.
    if cfg!(test) {
        return None;
    }
    let setting = |key: &str| {
        env(key)
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty() && !v.chars().any(char::is_control))
    };
    let key = setting("HORNHOOF_MAIL_KEY")?;
    let account = env("HORNHOOF_MAIL_CLOUDFLARE_ACCOUNT");
    let from = sender(&setting("HORNHOOF_MAIL_FROM")?, account.is_some());
    let url = endpoint(account)?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .ok()?;
    Some(Arc::new(move |message| {
        let request = client
            .post(&url)
            .bearer_auth(&key)
            .json(&serde_json::json!({
                "from": from, "to": [message.to], "subject": message.subject, "text": message.text
            }));
        tokio::spawn(async move {
            // The one who asked hears the same either way; the refusal of the mail service is for the server's log.
            if let Err(e) = request.send().await.and_then(|r| r.error_for_status()) {
                eprintln!("[membership] mail was not sent: {}", e.without_url());
            }
        });
    }))
}
