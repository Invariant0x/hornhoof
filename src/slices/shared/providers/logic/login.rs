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
const EXPIRED: &str = "Sign-in expired";
/// The word the page is told for it.
const EXPIRED_REASON: &str = "expired";
#[cfg(not(test))]
const EXPIRY: Duration = Duration::from_secs(600);
// Short in tests so the real expiry path (the timer that releases a staged login) can run.
#[cfg(test)]
pub(super) const EXPIRY: Duration = Duration::from_secs(3);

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
            serde_json::from_value(body).map_err(|_| "Invalid sign-in confirmation")?;
        if ticket.expected_profile.is_empty()
            || ticket.expected_profile.len() > 64
            || !(16..=64).contains(&ticket.attempt.len())
            || !ticket
                .attempt
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        {
            return Err("Wrong sign-in id");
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
    ticket: Ticket,
    task: JoinHandle<Result<Verified, String>>,
    until: Instant,
    kind: String,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[derive(Default)]
pub(super) struct Login {
    pending: Option<Pending>,
    /// The last attempt that ended connected. After a restart none is: better a sign-in again than a false one.
    connected: Option<Ticket>,
    /// The last attempt that did not, and what the person is told of why.
    failed: Option<(Ticket, Option<&'static str>)>,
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
        .map_err(|_| "Codex is not accepting commands".to_string())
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
        let m = line(r).await.ok_or("Codex exited before giving a code")?;
        if m.get("error").is_some_and(|e| !e.is_null()) {
            return Err("Codex refused the sign-in".to_string());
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
                    return Err("Codex gave an unexpected sign-in code".to_string());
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

    pub fn connected(&self, ticket: Option<&Ticket>) -> bool {
        self.connected.as_ref().is_some_and(|c| Some(c) == ticket)
    }

    /// What is said of the attempt of `ticket` that is over without a sign-in.
    pub fn failure(&self, ticket: Option<&Ticket>) -> Value {
        let late = |p: &Pending| Some(&p.ticket) == ticket && Instant::now() >= p.until;
        let why = if self.pending.as_ref().is_some_and(late) {
            Some(EXPIRED_REASON)
        } else {
            let last = self.failed.as_ref().filter(|(t, _)| Some(t) == ticket);
            last.and_then(|(_, why)| *why)
        };
        match why {
            Some(reason) => json!({"status":"failed","reason":reason}),
            None => json!({"status":"failed"}),
        }
    }

    /// One line in the log: the kind and a fixed phrase, never a code, a token or an address.
    fn fail(&mut self, ticket: Ticket, kind: &str, why: &str) -> Value {
        eprintln!("providers: a {kind} sign-in failed: {why}");
        let reason = match why {
            EXPIRED => Some(EXPIRED_REASON),
            native::REFUSED => Some("refused"),
            _ => None,
        };
        self.failed = Some((ticket.clone(), reason));
        self.failure(Some(&ticket))
    }

    /// The attempt that ran out of its time is given up.
    pub async fn expire(&mut self) {
        let Some((ticket, kind)) = self
            .pending
            .as_ref()
            .map(|p| (p.ticket.clone(), p.kind.clone()))
        else {
            return;
        };
        self.cancel().await;
        self.fail(ticket, &kind, EXPIRED);
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.pending.as_ref().map(|p| p.until)
    }

    pub fn matches(&self, ticket: Option<&Ticket>) -> bool {
        self.pending
            .as_ref()
            .is_none_or(|p| Some(&p.ticket) == ticket)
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
        let ticket = ticket.ok_or("Open the connection form")?;
        let pending = if target.kind == "claude" {
            let (url, login) = claude::Client::installed().login(&target.home).await?;
            let (tx, rx) = mpsc::channel(1);
            let task = tokio::spawn(async move {
                timeout(EXPIRY, login.finish(rx))
                    .await
                    .map_err(|_| EXPIRED)?
                    .map(Verified::Profile)
            });
            Pending {
                url,
                step: Step::Browser("claude", Some(tx)),
                ticket,
                task,
                until: Instant::now() + EXPIRY,
                kind: target.kind.clone(),
            }
        } else if native::handles(&target.kind) {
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
                    .map_err(|_| EXPIRED)?
                    .map(Verified::Profile)
            });
            Pending {
                url,
                step,
                ticket,
                task,
                until: Instant::now() + EXPIRY,
                kind: target.kind.clone(),
            }
        } else if target.kind == "plan" {
            device(target, ticket).await?
        } else {
            return Err("Choose a new API profile".into());
        };
        self.pending = Some(pending);
        Ok(self.waiting())
    }

    pub fn confirm(&mut self, code: String) -> Result<Value, String> {
        let Some(p) = &mut self.pending else {
            return Err("The sign-in is already finished".into());
        };
        let Step::Browser(method, tx) = &mut p.step else {
            return Err("No code is expected".into());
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
            return Err("Check the sign-in code".into());
        }
        tx.take()
            .ok_or("The code is already sent")?
            .try_send(code)
            .map_err(|_| "The sign-in is already finished")?;
        Ok(self.waiting())
    }

    pub async fn poll(
        &mut self,
        target: &Target,
        runtime: &super::runtime::Runtime,
    ) -> Result<Value, String> {
        if let Some(p) = self.pending.as_ref() {
            if Instant::now() >= p.until {
                let ticket = p.ticket.clone();
                self.expire().await;
                return Ok(self.failure(Some(&ticket)));
            }
            if !p.task.is_finished() {
                return Ok(self.waiting());
            }
            let mut finished = self.pending.take().expect("pending login");
            match (&mut finished.task).await {
                Ok(Ok(Verified::Profile(home))) => home.publish()?,
                // The client itself said so.
                Ok(Ok(Verified::Codex)) => {}
                Ok(Err(why)) => {
                    return Ok(self.fail(finished.ticket.clone(), &finished.kind, &why));
                }
                Err(_) => {
                    return Ok(self.fail(
                        finished.ticket.clone(),
                        &finished.kind,
                        "its task stopped",
                    ));
                }
            }
            self.connected = Some(finished.ticket.clone());
            return Ok(json!({"status":"connected"}));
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

async fn device(target: &Target, ticket: Ticket) -> Result<Pending, String> {
    let mut cmd = session::cli(target)?;
    cmd.args(session::APP_SERVER)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = cmd.spawn().map_err(|_| "Could not start Codex CLI")?;
    let (mut w, mut r) = match (child.stdin.take(), child.stdout.take()) {
        (Some(w), Some(r)) => (w, BufReader::new(r)),
        _ => return Err("Codex CLI is unavailable".into()),
    };
    let (id, url, code) = timeout(START_WAIT, handshake(&mut w, &mut r))
        .await
        .map_err(|_| "Codex gave no code in 30 seconds")??;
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
                Err("The sign-in was not completed".into())
            }
        })
        .await
        .map_err(|_| EXPIRED)?
    });
    Ok(Pending {
        url,
        step: Step::Device(code),
        ticket,
        task,
        until: Instant::now() + EXPIRY,
        kind: target.kind.clone(),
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
                ticket: scope.clone().unwrap(),
                task: tokio::spawn(std::future::pending()),
                until: Instant::now() + EXPIRY,
                kind: "claude".into(),
            }),
            ..Login::default()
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
}

#[cfg(test)]
#[path = "../tests/login_tests.rs"]
mod races;
