//! What `/profiles` does: the list, and the actions on one subscription.
use super::{
    super::{core, keys, profiles},
    Added, No, SignIns, State,
};
use app_platform::aicore::Refused;
use axum::http::StatusCode;
use profiles::Profile;
use serde_json::{Value, json};

impl SignIns {
    pub(in super::super) async fn list(&self) -> Result<Value, No> {
        let known = core::profiles(&self.core).await?;
        Ok(profiles::view(&profiles::load()?, &known, None))
    }

    /// One action of `/profiles`; the fields are checked already.
    pub(in super::super) async fn change(&self, body: &Value, delegated: bool) -> Result<Value, No> {
        let mut state = self.state.lock().await;
        let id = body["id"].as_str().unwrap_or_default();
        let m = profiles::load()?;
        let there = m.profiles.iter().any(|p| p.id == id);
        let gone = || No::new(StatusCode::NOT_FOUND, profiles::GONE);
        match body["action"].as_str().unwrap_or_default() {
            "add" => return self.add(&mut state, m, body, delegated).await,
            "take" => return self.take(&m, id, body["last"] == true).await,
            "put" => return self.put(&m, body).await,
            "select" => {
                if !there {
                    return Err(gone());
                }
                let chosen = id.to_owned();
                // A remote member's choice is shown to them and keeps the owner's.
                if delegated {
                    let known = core::profiles(&self.core).await?;
                    let seen = profiles::Meta { active: chosen, ..m };
                    return Ok(profiles::view(&seen, &known, None));
                }
                profiles::update(|m| m.active = chosen)?;
            }
            "delete" => {
                state.discard(&self.core, id).await?;
                state.attempts.remove(id);
                self.looks.forget(id);
                // One already gone is deleted.
                if there {
                    core::release(&self.core, "profiles.remove", id).await?;
                    profiles::update(|m| {
                        // The main one stays in the list for another sign-in.
                        m.profiles.retain(|p| p.id != id || id == "main");
                        if m.active == id {
                            m.active = "main".into();
                        }
                    })?;
                }
            }
            "sign-out" => {
                if !there {
                    return Err(gone());
                }
                state.attempts.remove(id);
                core::release(&self.core, "subscription.logout", id).await?;
                self.looks.forget(id);
            }
            _ => return Err("Unknown action".to_owned().into()),
        }
        let known = core::profiles(&self.core).await?;
        Ok(profiles::view(&profiles::load()?, &known, None))
    }

    /// A new subscription is shown to the form that adds it and takes its place once its sign-in is saved.
    async fn add(
        &self,
        state: &mut State,
        m: profiles::Meta,
        body: &Value,
        delegated: bool,
    ) -> Result<Value, No> {
        let kind = body["kind"].as_str().unwrap_or_default();
        let program = profiles::program(kind).ok_or_else(|| "Unknown provider".to_owned())?;
        let name = profiles::name_of(body).map_err(str::to_owned)?;
        let known = core::profiles(&self.core).await?;
        profiles::room(&m, &known).map_err(str::to_owned)?;
        if let Some(before) = state.added.as_ref().map(|a| a.profile.id.clone()) {
            state.attempts.remove(&before);
            state.discard(&self.core, &before).await?;
        }
        let profile = Profile {
            id: profiles::new_id(&m),
            name,
            kind: kind.into(),
        };
        let mut reply = profiles::view(&m, &known, Some(&profile));
        if profiles::by_form(kind) {
            // An Ollama model that got no window of its own: the page says the one it has.
            if let Some(window) = self.connect(&profile, program, body, delegated).await? {
                reply["window"] = json!(window);
            }
            return Ok(reply);
        }
        state.added = Some(Added {
            profile,
            keep_active: delegated,
        });
        Ok(reply)
    }

    /// A key or a local model: the core tries it, and only one it took has a place in the file. It is asked once.
    async fn connect(
        &self,
        profile: &Profile,
        program: &str,
        body: &Value,
        delegated: bool,
    ) -> Result<Option<u64>, No> {
        let id = profile.id.as_str();
        let mut sent = keys::request(&profile.kind, body)
            .await
            .map_err(|(status, why)| No::new(status, why))?;
        if app_core::pause::is_paused() {
            let why = "Work is paused";
            return Err(No::coded(StatusCode::SERVICE_UNAVAILABLE, why, "paused"));
        }
        sent["subscription_ref"] = json!(id);
        (self.core)("profiles.add", core::registration(id, program)).await?;
        let told = match (self.core)("subscription.api", sent).await {
            Ok(told) => told,
            Err(refused) => {
                core::release(&self.core, "profiles.remove", id).await?;
                return Err(not_taken(refused));
            }
        };
        profiles::update(|m| {
            if !delegated {
                m.active = id.to_owned();
            }
            m.profiles.push(profile.clone());
        })?;
        app_platform::ports::crew::saved("shared/providers");
        Ok(told["window"].as_u64())
    }
}

/// What the model form is told of a connection the core did not take, by the status it reads.
fn not_taken(refused: Refused) -> No {
    let status = match refused.code.as_str() {
        "invalid_request" => StatusCode::BAD_REQUEST,
        "authentication_failed" => StatusCode::UNAUTHORIZED,
        "account_blocked" => StatusCode::PAYMENT_REQUIRED,
        "model_unavailable" => StatusCode::NOT_FOUND,
        "rate_limited" => StatusCode::TOO_MANY_REQUESTS,
        "busy" => StatusCode::CONFLICT,
        _ => StatusCode::BAD_GATEWAY,
    };
    eprintln!("providers: the core did not take a model: {}", refused.code);
    No::new(status, "Model configuration failed")
}
