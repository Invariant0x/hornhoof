use std::process::Stdio;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{ChildStdin, ChildStdout};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::{Instant, timeout};

use super::{claude, native, profiles::Target, session, staging};

const DEVICE_URL: &str = "https://auth.openai.com/codex/device";
const INIT: &str =
    r#"{"id":1,"method":"initialize","params":{"clientInfo":{"name":"hornhoof","version":"2"}}}"#;
const START: &str =
    r#"{"id":2,"method":"account/login/start","params":{"type":"chatgptDeviceCode"}}"#;
const MAX_LINE: u64 = 1 << 20;
const START_WAIT: Duration = Duration::from_secs(30);
#[cfg(not(test))]
const EXPIRY: Duration = Duration::from_secs(600);
// Short in tests so the real expiry path (the timer that releases a staged login) can run.
#[cfg(test)]
const EXPIRY: Duration = Duration::from_secs(3);

#[derive(Clone, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Ticket {
    pub expected_profile: String,
    attempt: String,
}

impl Ticket {
    pub fn parse(body: Value) -> Result<Option<Self>, &'static str> {
        if body.as_object().is_some_and(|o| o.is_empty()) {
            return Ok(None);
        }
        let ticket: Self =
            serde_json::from_value(body).map_err(|_| "Некорректное подтверждение входа")?;
        if ticket.expected_profile.is_empty()
            || ticket.expected_profile.len() > 64
            || !(16..=64).contains(&ticket.attempt.len())
            || !ticket
                .attempt
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        {
            return Err("Неверный идентификатор входа");
        }
        Ok(Some(ticket))
    }
}

enum Step {
    Device(String),
    Browser(&'static str, Option<mpsc::Sender<String>>),
}

enum Verified {
    Codex,
    Profile(staging::Verified),
}

struct Pending {
    url: String,
    step: Step,
    ticket: Option<Ticket>,
    task: JoinHandle<Result<Verified, String>>,
    until: Instant,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[derive(Default)]
pub(super) struct Login {
    pending: Option<Pending>,
}

async fn line(r: &mut BufReader<ChildStdout>) -> Option<Value> {
    let mut s = String::new();
    match (&mut *r).take(MAX_LINE).read_line(&mut s).await {
        Ok(n) if n > 0 => serde_json::from_str(&s).ok(),
        _ => None,
    }
}

async fn send(w: &mut ChildStdin, msg: &str) -> Result<(), String> {
    w.write_all(format!("{msg}\n").as_bytes())
        .await
        .map_err(|_| "Codex не принимает команды".to_string())
}

pub(super) fn code_ok(code: &str) -> bool {
    (4..=16).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

async fn handshake(
    w: &mut ChildStdin,
    r: &mut BufReader<ChildStdout>,
) -> Result<(String, String, String), String> {
    send(w, INIT).await?;
    loop {
        let m = line(r).await.ok_or("Codex завершился до выдачи кода")?;
        if m.get("error").is_some_and(|e| !e.is_null()) {
            return Err("Codex отклонил вход".to_string());
        }
        match m["id"].as_i64() {
            Some(1) => {
                send(w, r#"{"method":"initialized"}"#).await?;
                send(w, START).await?;
            }
            Some(2) => {
                let res = &m["result"];
                let get = |k: &str| res[k].as_str().unwrap_or("").to_string();
                let (id, url, code) = (get("loginId"), get("verificationUrl"), get("userCode"));
                if id.is_empty() || url != DEVICE_URL || !code_ok(&code) {
                    return Err("Codex выдал неожиданный код входа".to_string());
                }
                return Ok((id, url, code));
            }
            _ => {}
        }
    }
}

impl Login {
    pub fn pending(&self) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|p| Instant::now() < p.until)
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.pending.as_ref().map(|p| p.until)
    }

    pub fn matches(&self, ticket: Option<&Ticket>) -> bool {
        self.pending
            .as_ref()
            // An attempt that holds no ticket belongs to nobody: no call may check, confirm or end it.
            .is_none_or(|p| p.ticket.is_some() && p.ticket.as_ref() == ticket)
    }

    fn waiting(&self) -> Value {
        let Some(p) = self.pending.as_ref() else {
            return json!({"status":"offline"});
        };
        match &p.step {
            Step::Device(code) => json!({"status":"waiting","url":p.url,"code":code}),
            Step::Browser(method, tx) => {
                json!({"status":"waiting","url":p.url,"method":method,"submitted":tx.is_none()})
            }
        }
    }

    pub async fn start(
        &mut self,
        target: &Target,
        ticket: Option<Ticket>,
    ) -> Result<Value, String> {
        self.cancel().await;
        let pending = if target.kind == "claude" {
            if ticket.is_none() {
                return Err("Откройте форму подключения Claude".into());
            }
            let (url, login) = claude::Client::installed().login(&target.home).await?;
            let (tx, rx) = mpsc::channel(1);
            let task = tokio::spawn(async move {
                timeout(EXPIRY, login.finish(rx))
                    .await
                    .map_err(|_| "Время входа истекло")?
                    .map(Verified::Profile)
            });
            Pending {
                url,
                step: Step::Browser("claude", Some(tx)),
                ticket,
                task,
                until: Instant::now() + EXPIRY,
            }
        } else if native::handles(&target.kind) {
            if ticket.is_none() {
                return Err("Open the account connection form".into());
            }
            let (url, code, login) = native::login(target).await?;
            let (step, channel) = if let Some(code) = code {
                (Step::Device(code), None)
            } else {
                let (tx, rx) = mpsc::channel(1);
                (Step::Browser("antigravity", Some(tx)), Some(rx))
            };
            let task = tokio::spawn(async move {
                timeout(EXPIRY, login.finish(channel))
                    .await
                    .map_err(|_| "Sign-in expired")?
                    .map(Verified::Profile)
            });
            Pending {
                url,
                step,
                ticket,
                task,
                until: Instant::now() + EXPIRY,
            }
        } else if target.kind == "plan" {
            if ticket.is_none() {
                return Err("Откройте форму подключения Codex".into());
            }
            device(target, ticket).await?
        } else {
            return Err("Выберите новый профиль API".into());
        };
        self.pending = Some(pending);
        Ok(self.waiting())
    }

    pub fn confirm(&mut self, code: String) -> Result<Value, String> {
        let Some(p) = &mut self.pending else {
            return Err("Вход завершён".into());
        };
        let Step::Browser(method, tx) = &mut p.step else {
            return Err("Код не ожидается".into());
        };
        let valid = if *method == "antigravity" {
            (4..=2048).contains(&code.len())
                && code
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.~/+=".contains(&b))
        } else {
            claude::confirmation(&code)
        };
        if Instant::now() >= p.until || !valid {
            return Err("Проверьте одноразовый код".into());
        }
        tx.take()
            .ok_or("Код уже отправлен")?
            .try_send(code)
            .map_err(|_| "Вход завершён")?;
        Ok(self.waiting())
    }

    pub async fn poll(
        &mut self,
        target: &Target,
        runtime: &super::runtime::Runtime,
    ) -> Result<Value, String> {
        if let Some(p) = self.pending.as_ref() {
            if Instant::now() >= p.until {
                self.cancel().await;
                return Ok(json!({"status":"failed"}));
            }
            if !p.task.is_finished() {
                return Ok(self.waiting());
            }
            let mut finished = self.pending.take().expect("pending login");
            match (&mut finished.task).await {
                Ok(Ok(Verified::Profile(home))) => {
                    home.publish()?;
                    return Ok(json!({"status":"connected"}));
                }
                Ok(Ok(Verified::Codex)) => (),
                _ => return Ok(json!({"status":"failed"})),
            }
        }
        let state = if session::signed_in(target, runtime).await? {
            "connected"
        } else {
            "offline"
        };
        Ok(json!({"status":state}))
    }

    pub async fn cancel(&mut self) {
        if let Some(mut p) = self.pending.take() {
            p.task.abort();
            let _ = (&mut p.task).await;
        }
    }
}

async fn device(target: &Target, ticket: Option<Ticket>) -> Result<Pending, String> {
    let mut cmd = session::cli(target)?;
    cmd.args(session::APP_SERVER)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = cmd.spawn().map_err(|_| "Не удалось запустить Codex")?;
    let (mut w, mut r) = match (child.stdin.take(), child.stdout.take()) {
        (Some(w), Some(r)) => (w, BufReader::new(r)),
        _ => return Err("Codex недоступен".into()),
    };
    let (id, url, code) = timeout(START_WAIT, handshake(&mut w, &mut r))
        .await
        .map_err(|_| "Codex не выдал код за 30 секунд")??;
    let task = tokio::spawn(async move {
        timeout(EXPIRY, async move {
            let mut ok = false;
            while let Some(m) = line(&mut r).await {
                if m["method"] == "account/login/completed" && m["params"]["loginId"] == id.as_str()
                {
                    ok = m["params"]["success"] == true;
                    break;
                }
            }
            drop(w);
            let _ = timeout(Duration::from_secs(5), child.wait()).await;
            if ok {
                Ok(Verified::Codex)
            } else {
                Err("Вход не завершён".into())
            }
        })
        .await
        .map_err(|_| "Время входа истекло")?
    });
    Ok(Pending {
        url,
        step: Step::Device(code),
        ticket,
        task,
        until: Instant::now() + EXPIRY,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_late_or_foreign_confirmation_cannot_join_a_new_challenge() {
        let scope =
            Ticket::parse(json!({"expectedProfile":"p11","attempt":"abcde01234567890"})).unwrap();
        let other =
            Ticket::parse(json!({"expectedProfile":"p11","attempt":"abcde01234567891"})).unwrap();
        let (tx, mut rx) = mpsc::channel(1);
        let mut state = Login {
            pending: Some(Pending {
                url: String::new(),
                step: Step::Browser("claude", Some(tx)),
                ticket: scope.clone(),
                task: tokio::spawn(std::future::pending()),
                until: Instant::now() + EXPIRY,
            }),
        };
        assert!(state.matches(scope.as_ref()));
        assert!(!state.matches(other.as_ref()));
        assert!(!state.matches(None));
        assert!(state.confirm("local-code".into()).is_ok());
        assert!(state.confirm("another-code".into()).is_err());
        assert_eq!(rx.try_recv().unwrap(), "local-code");
        state.cancel().await;
        assert!(!state.pending());
        assert!(state.confirm("too-late".into()).is_err());
    }

    #[tokio::test]
    async fn an_attempt_that_holds_no_ticket_belongs_to_nobody() {
        let some =
            Ticket::parse(json!({"expectedProfile":"p11","attempt":"abcde01234567890"})).unwrap();
        let mut state = Login {
            pending: Some(Pending {
                url: String::new(),
                step: Step::Device("ABCD-1234".into()),
                ticket: None,
                task: tokio::spawn(std::future::pending()),
                until: Instant::now() + EXPIRY,
            }),
        };
        // No call without a ticket may check, confirm or cancel it, and no call with one: it is nobody's.
        assert!(!state.matches(None));
        assert!(!state.matches(some.as_ref()));
        state.cancel().await;
        // With nothing pending every call matches (there is nothing to end).
        assert!(state.matches(None));
    }
}

#[cfg(test)]
#[path = "../tests/login_tests.rs"]
mod races;
