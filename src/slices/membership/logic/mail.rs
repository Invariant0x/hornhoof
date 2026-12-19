use std::{sync::Arc, time::Duration};

pub(super) struct Message {
    pub to: String,
    pub subject: &'static str,
    pub text: String,
}

pub(super) type Sender = Arc<dyn Fn(Message) + Send + Sync>;

pub(super) fn message(to: String, origin: &str, token: &str, language: &str) -> Message {
    let (subject, body) = match language {
        "ru" => (
            "Вход в Hornhoof",
            "Откройте одноразовую ссылку в течение 10 минут. Если вы не запрашивали вход, проигнорируйте письмо.",
        ),
        "pt-BR" => (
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
        text: format!("{body}\n\n{origin}/#login={token}"),
    }
}

pub(super) fn configured() -> Option<Sender> {
    // A test build can only use the injected in-memory outbox.
    if cfg!(test) {
        return None;
    }
    let setting = |key: &str| {
        std::env::var(key)
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty() && !v.chars().any(char::is_control))
    };
    let key = setting("HORNHOOF_MAIL_KEY")?;
    let from = setting("HORNHOOF_MAIL_FROM")?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .ok()?;
    Some(Arc::new(move |message| {
        let request=client.post("https://api.resend.com/emails").bearer_auth(&key)
            .json(&serde_json::json!({"from":from,"to":[message.to],"subject":message.subject,"text":message.text}));
        tokio::spawn(async move {
            let _ = request.send().await;
        });
    }))
}
