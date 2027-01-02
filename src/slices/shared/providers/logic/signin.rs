//! Signing a subscription in at the core. The ship keeps in memory only which attempt of the page is which attempt of
//! the core, and the subscription that is being added until its sign-in is saved.
use super::{
    clients::Coming,
    core::{self, Core},
    link,
    looks::Looks,
    profiles::{self, Profile},
};
use app_platform::aicore::Refused;
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::sync::Mutex;

/// How often a sign-in that has no link yet is asked. The core tells no event of it.
const LOOK: Duration = Duration::from_millis(500);

const UNAVAILABLE: &str = "The provider is unavailable";

/// Why a request came to nothing: the status and the words the page gets, and a code of its own for some.
#[derive(Debug, PartialEq)]
pub(super) struct No {
    pub status: StatusCode,
    pub why: String,
    pub code: Option<&'static str>,
}

impl No {
    pub(super) fn new(status: StatusCode, why: &str) -> Self {
        let (why, code) = (why.to_owned(), None);
        Self { status, why, code }
    }

    pub(super) fn coded(status: StatusCode, why: &str, code: &'static str) -> Self {
        let code = Some(code);
        Self {
            code,
            ..Self::new(status, why)
        }
    }
}

impl From<Refused> for No {
    /// The words of the core are not passed on: only its code is logged.
    fn from(refused: Refused) -> Self {
        eprintln!("providers: the core refused: {}", refused.code);
        match refused.code.as_str() {
            "busy" => Self::new(StatusCode::CONFLICT, "The provider is busy"),
            _ => Self::new(StatusCode::SERVICE_UNAVAILABLE, UNAVAILABLE),
        }
    }
}

impl From<String> for No {
    /// The words of the profiles file.
    fn from(why: String) -> Self {
        Self::new(StatusCode::BAD_GATEWAY, &why)
    }
}

/// The page's name for one sign-in of one subscription.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Ticket {
    pub expected_profile: String,
    attempt: String,
}

impl Ticket {
    pub(super) fn parse(body: Value) -> Result<Self, No> {
        let bad = |why| No::new(StatusCode::BAD_REQUEST, why);
        let ticket: Self =
            serde_json::from_value(body).map_err(|_| bad("Invalid sign-in confirmation"))?;
        let plain = |c: u8| c.is_ascii_alphanumeric() || c == b'-';
        let fits = (16..=64).contains(&ticket.attempt.len()) && ticket.attempt.bytes().all(plain);
        if !profiles::safe_id(&ticket.expected_profile) || !fits {
            return Err(bad("Wrong sign-in id"));
        }
        Ok(ticket)
    }
}

struct Attempt {
    page: String,
    core: String,
    program: &'static str,
    /// What the attempt came to, once it is over.
    end: Option<Value>,
}

struct Added {
    profile: Profile,
    /// Added by another computer's call: the owner's chosen subscription stays.
    keep_active: bool,
}

#[derive(Default)]
struct State {
    added: Option<Added>,
    /// By subscription.
    attempts: HashMap<String, Attempt>,
    coming: Coming,
}

impl State {
    fn of(&mut self, ticket: &Ticket) -> Option<&mut Attempt> {
        let attempt = self.attempts.get_mut(&ticket.expected_profile)?;
        (attempt.page == ticket.attempt).then_some(attempt)
    }

    /// The subscription being added, when it is `id`, goes with what the core made for it.
    async fn discard(&mut self, core: &Core, id: &str) -> Result<(), No> {
        if self.added.as_ref().is_some_and(|a| a.profile.id == id) {
            core::release(core, "profiles.remove", id).await?;
            self.added = None;
        }
        Ok(())
    }

    /// The sign-in is saved: one being added gets its place in the file.
    fn saved(&mut self, id: &str) -> Result<(), No> {
        if let Some(added) = self.added.take_if(|a| a.profile.id == id) {
            profiles::update(|m| {
                if !added.keep_active {
                    m.active = added.profile.id.clone();
                }
                m.profiles.push(added.profile.clone());
            })?;
        }
        // Letters that wait for this subscription can go now.
        app_platform::ports::crew::saved("shared/providers");
        Ok(())
    }
}

#[derive(Clone)]
pub(super) struct SignIns {
    pub looks: Arc<Looks>,
    core: Core,
    state: Arc<Mutex<State>>,
}

impl SignIns {
    pub(super) fn new(looks: Arc<Looks>) -> Self {
        let (core, state) = (looks.core.clone(), Arc::default());
        Self { looks, core, state }
    }

    /// The subscription a sign-in is for: the one being added, the one another computer names, else the chosen one.
    fn target(&self, state: &State, id: &str, named: bool) -> Result<Profile, No> {
        if let Some(added) = state.added.as_ref().filter(|a| a.profile.id == id) {
            return Ok(added.profile.clone());
        }
        let mut m = profiles::load()?;
        let chosen = if named { id.to_owned() } else { m.active.clone() };
        if !m.profiles.iter().any(|p| p.id == id) {
            return Err(No::new(StatusCode::NOT_FOUND, profiles::GONE));
        }
        if chosen != id {
            let why = "The active profile has changed";
            return Err(No::coded(StatusCode::CONFLICT, why, "profile_changed"));
        }
        m.profiles.retain(|p| p.id == chosen);
        m.profiles.pop().ok_or_else(|| No::new(StatusCode::NOT_FOUND, profiles::GONE))
    }

    /// What a subscription spent in tokens, as `/tokens` answers it.
    pub(super) async fn spent(&self, id: &str, since: u64) -> Value {
        let asked = json!({ "subscription_ref": id, "since": since });
        let told = (self.core)("subscription.tokens", asked).await;
        told.unwrap_or_else(|_| json!({ "available": false, "unread": true }))
    }

    /// Begins the sign-in and answers once there is a link, or it is over.
    pub(super) async fn start(&self, ticket: Ticket, named: bool) -> Result<Value, No> {
        let (this, begun) = (self.clone(), ticket.clone());
        // On a task of its own: a page that goes away leaves no attempt the ship does not know.
        let begin = tokio::spawn(async move { this.begin(&begun, named).await });
        let failed = |_| No::new(StatusCode::INTERNAL_SERVER_ERROR, UNAVAILABLE);
        if let Some(told) = begin.await.map_err(failed)?? {
            return Ok(told);
        }
        loop {
            match self.look(&ticket).await? {
                None => return Ok(json!({ "status": "offline" })),
                Some(now) if now["status"] != "waiting" || now["url"].is_string() => return Ok(now),
                Some(_) => tokio::time::sleep(LOOK).await,
            }
        }
    }

    /// `Some`: no attempt has begun, and what the page is told.
    async fn begin(&self, ticket: &Ticket, named: bool) -> Result<Option<Value>, No> {
        let mut state = self.state.lock().await;
        if state.of(ticket).is_some() {
            return Ok(None);
        }
        let id = ticket.expected_profile.as_str();
        let profile = self.target(&state, id, named)?;
        let gone = || No::new(StatusCode::NOT_FOUND, profiles::GONE);
        let program = profiles::program(&profile.kind).ok_or_else(gone)?;
        if profiles::by_form(&profile.kind) {
            return Err("Choose a new API profile".to_owned().into());
        }
        let known = core::profiles(&self.core).await?;
        if core::signed_in(&known, id) {
            return Ok(Some(json!({ "status": "connected" })));
        }
        if app_core::pause::is_paused() {
            let why = "Work is paused";
            return Err(No::coded(StatusCode::SERVICE_UNAVAILABLE, why, "paused"));
        }
        // The core would hold the sign-in until its program is there, and every other one with it.
        if let Some(coming) = state.coming.wait(&self.core, program).await? {
            return Ok(Some(coming));
        }
        if !known.contains_key(id) {
            (self.core)("profiles.add", core::registration(id, program)).await?;
        }
        let login = (self.core)("subscription.login", json!({ "subscription_ref": id })).await?;
        let Some(core) = login["attempt_id"].as_str().map(str::to_owned) else {
            return Err(No::new(StatusCode::BAD_GATEWAY, UNAVAILABLE));
        };
        let attempt = Attempt {
            page: ticket.attempt.clone(),
            core,
            program,
            end: None,
        };
        state.attempts.insert(id.to_owned(), attempt);
        Ok(None)
    }

    /// How the attempt of `ticket` stands, in the page's shape. `None`: no such attempt.
    async fn look(&self, ticket: &Ticket) -> Result<Option<Value>, No> {
        let mut state = self.state.lock().await;
        let id = ticket.expected_profile.as_str();
        let Some(attempt) = state.of(ticket) else {
            return Ok(None);
        };
        if let Some(end) = &attempt.end {
            return Ok(Some(end.clone()));
        }
        let program = attempt.program;
        let asked = json!({ "subscription_ref": id, "attempt_id": attempt.core });
        let told = match (self.core)("subscription.status", asked.clone()).await {
            Ok(told) => told,
            // The core came up anew: its attempts went with it.
            Err(refused) if matches!(refused.code.as_str(), "stale_attempt" | "not_found") => {
                json!({ "status": "failed" })
            }
            // The old sign-in opened a terminal meanwhile: the new one is saved once it stops.
            Err(refused) if refused.code == "busy" => {
                core::stop_agents(&self.core, id).await?;
                return Ok(Some(json!({ "status": "waiting" })));
            }
            Err(refused) => return Err(refused.into()),
        };
        let end = match told["status"].as_str() {
            Some("waiting") => {
                let Some(url) = told["url"].as_str() else {
                    return Ok(Some(json!({ "status": "waiting" })));
                };
                let code = told["code"].as_str();
                if link::official(program, url, code) {
                    return Ok(Some(match code {
                        Some(code) => json!({"status":"waiting","url":url,"code":code}),
                        None => json!({"status":"waiting","url":url,"method":program,
                            "submitted":told["submitted"] == true}),
                    }));
                }
                eprintln!("providers: a {program} sign-in gave an unofficial link");
                (self.core)("subscription.cancel", asked).await?;
                json!({ "status": "failed" })
            }
            Some("connected") => json!({ "status": "connected" }),
            Some("cancelled") => json!({ "status": "offline" }),
            Some(reason @ ("expired" | "refused")) => json!({"status":"failed","reason":reason}),
            _ => json!({ "status": "failed" }),
        };
        match end["status"] == "connected" {
            true => {
                // Another account may have signed in: what was read of the old one is not kept.
                self.looks.forget(id);
                state.saved(id)?;
            }
            false => state.discard(&self.core, id).await?,
        }
        if let Some(attempt) = state.of(ticket) {
            attempt.end = Some(end.clone());
        }
        Ok(Some(end))
    }

    pub(super) async fn check(&self, ticket: Ticket) -> Result<Value, No> {
        let looked = self.look(&ticket).await?;
        Ok(looked.unwrap_or_else(|| json!({ "status": "failed" })))
    }

    /// The person's reply from the provider's page. It goes to the core and nowhere else.
    pub(super) async fn code(&self, ticket: Ticket, code: &str) -> Result<Value, No> {
        let mut state = self.state.lock().await;
        let over = || No::new(StatusCode::CONFLICT, "The sign-in is already finished");
        let attempt = state.of(&ticket).filter(|a| a.end.is_none()).ok_or_else(over)?;
        let body = json!({
            "subscription_ref": ticket.expected_profile,
            "attempt_id": attempt.core, "code": code,
        });
        match (self.core)("subscription.input", body).await {
            Ok(_) => Ok(json!({ "status": "submitted" })),
            Err(refused) if refused.code == "invalid_request" => {
                Err(No::new(StatusCode::BAD_REQUEST, "Check the sign-in code"))
            }
            Err(refused) if refused.code == "stale_attempt" => Err(over()),
            Err(refused) => Err(refused.into()),
        }
    }

    /// Ends the attempt of this ticket; another attempt's subscription is left alone.
    pub(super) async fn cancel(&self, ticket: Ticket) -> Result<Value, No> {
        let mut state = self.state.lock().await;
        let id = ticket.expected_profile.as_str();
        let offline = json!({ "status": "offline" });
        if let Some(attempt) = state.attempts.get(id) {
            if attempt.page != ticket.attempt {
                return Ok(offline);
            }
            if attempt.end.is_none() {
                let body = json!({ "subscription_ref": id, "attempt_id": attempt.core });
                match (self.core)("subscription.cancel", body).await {
                    Err(refused) if refused.code != "stale_attempt" => return Err(refused.into()),
                    _ => {}
                }
                state.attempts.remove(id);
            }
        }
        state.discard(&self.core, id).await?;
        Ok(offline)
    }
}

#[path = "changes.rs"]
mod changes;
#[path = "transfer.rs"]
mod transfer;

#[cfg(test)]
#[path = "../tests/signin_tests.rs"]
mod tests;
