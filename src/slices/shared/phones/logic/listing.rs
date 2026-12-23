//! The phones of the project as a line of an agent reads them: what they are called and how they stand, whose a busy
//! one is by the member's name. No serial, no key, no address, no machine of a phone is in the answer.
use super::{Result, lines, session::Bridge, view};
use serde::Serialize;

/// A phone as an agent is told of it.
#[derive(Serialize)]
pub(super) struct Listed {
    pub id: String,
    pub name: String,
    pub state: String,
}

/// The phones, looked at now, for `agent`.
pub(super) async fn of(bridge: &Bridge, agent: &str) -> Result<Vec<Listed>> {
    let seen = view::all(bridge).await?;
    let said = |v: &serde_json::Value, key: &str| v[key].as_str().unwrap_or_default().to_owned();
    let phones = seen.iter().map(|v| {
        let id = said(v, "id");
        let state = match said(v, "state").as_str() {
            "available" => "free".to_owned(),
            "owner" => "stopped by its person".to_owned(),
            "busy" => match bridge.lending.holder(&id) {
                Some(holder) if holder == agent => "yours".to_owned(),
                Some(holder) => format!("busy, {} has it", lines::name_of(&holder)),
                None => "free".to_owned(),
            },
            other => other.to_owned(),
        };
        Listed {
            name: said(v, "name"),
            id,
            state,
        }
    });
    Ok(phones.collect())
}
