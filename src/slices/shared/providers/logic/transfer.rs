//! F98: a sign-in leaves this computer or arrives on it. What the core hands out goes on as it is and is kept
//! nowhere: not in a file, not in a line of the log.
use super::{
    super::{core, profiles},
    No, SignIns,
};
use axum::http::StatusCode;
use profiles::Profile;
use serde_json::{Value, json};

impl SignIns {
    /// `last`: nobody stays here to work by it. A turn under way is finished first.
    pub(super) async fn take(&self, m: &profiles::Meta, id: &str, last: bool) -> Result<Value, No> {
        let Some(profile) = m.profiles.iter().find(|p| p.id == id) else {
            return Err(No::new(StatusCode::NOT_FOUND, profiles::GONE));
        };
        if last {
            if core::at_work(&self.core, id).await? {
                return Err(not_carried("busy"));
            }
            core::stop_agents(&self.core, id).await?;
        }
        let body = json!({ "subscription_ref": id, "last": last });
        let told = (self.core)("profiles.export", body)
            .await
            .map_err(|refused| not_carried(&refused.code))?;
        Ok(json!({ "name": profile.name, "kind": profile.kind, "package": told["package"] }))
    }

    /// The profile `id` is what the other computer handed out; a repeat writes the same one again.
    pub(super) async fn put(&self, m: &profiles::Meta, body: &Value) -> Result<Value, No> {
        let id = body["id"].as_str().filter(|id| profiles::safe_id(id));
        let kind = body["kind"].as_str().unwrap_or_default();
        let (Some(id), Some(program)) = (id, profiles::program(kind)) else {
            return Err("Unknown profile".to_owned().into());
        };
        let profile = Profile {
            id: id.into(),
            name: profiles::name_of(body).map_err(str::to_owned)?,
            kind: kind.into(),
        };
        let known = core::profiles(&self.core).await?;
        if !m.profiles.iter().any(|p| p.id == id) {
            profiles::room(m, &known).map_err(str::to_owned)?;
        }
        // The core refuses to add one it has.
        let new = !known.contains_key(id);
        if new {
            (self.core)("profiles.add", core::registration(id, program)).await?;
        }
        let sent = json!({ "subscription_ref": id, "package": body["package"] });
        if let Err(refused) = (self.core)("profiles.import", sent).await {
            if new {
                core::release(&self.core, "profiles.remove", id).await?;
            }
            return Err(not_carried(&refused.code));
        }
        profiles::update(|m| match m.profiles.iter_mut().find(|p| p.id == profile.id) {
            Some(there) => *there = profile.clone(),
            None => m.profiles.push(profile.clone()),
        })?;
        self.looks.forget(id);
        app_platform::ports::crew::saved("shared/providers");
        Ok(json!({}))
    }
}

/// `sign-in-stays`: this one is not carried, and the person signs in on the other computer.
fn not_carried(refused: &str) -> No {
    eprintln!("providers: the sign-in was not carried: {refused}");
    let (status, code) = match refused {
        "busy" => (StatusCode::CONFLICT, "busy"),
        "login_stays" | "invalid_request" | "local_address" | "conflict" => {
            (StatusCode::CONFLICT, "sign-in-stays")
        }
        _ => (StatusCode::BAD_GATEWAY, "not-carried"),
    };
    No::coded(status, "The sign-in was not carried", code)
}

#[cfg(test)]
#[path = "../tests/transfer_tests.rs"]
mod tests;
