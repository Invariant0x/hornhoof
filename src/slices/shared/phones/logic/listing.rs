//! The word `list` of an agent: `{"phone":{"do":"list"}}` and nothing more in it asks which phones of the project there
//! are, what they are called and how they stand (free, busy, stopped, not there), as the panel's view says it. No serial,
//! no key, no address, no machine of a phone is in the answer.
use super::{Result, agent::Status, session::Bridge, view};
use serde::{Deserialize, Serialize};

/// A phone as an agent is told of it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(super) struct Listed {
    pub id: String,
    pub name: String,
    pub state: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Listing {
    phone: Word,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Word {
    #[serde(rename = "do")]
    action: String,
}

/// Whether the reply, trimmed, is exactly the word and no id or arguments with it.
pub(super) fn asked(reply: &str) -> bool {
    let word = serde_json::from_str::<Listing>(reply);
    matches!(word, Ok(Listing { phone: Word { action } }) if action == "list")
}
/// The phones of the project, looked at now.
pub(super) async fn of(bridge: &Bridge) -> Result<Status> {
    let seen = view::all(bridge).await?;
    let said = |v: &serde_json::Value, key: &str| v[key].as_str().unwrap_or_default().to_owned();
    let phones = seen.iter().map(|v| Listed {
        id: said(v, "id"),
        name: said(v, "name"),
        state: said(v, "state"),
    });
    Ok(Status::Listed(phones.collect()))
}
