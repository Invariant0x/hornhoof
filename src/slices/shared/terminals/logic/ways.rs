//! What this slice asks of others and of the core. A test puts its own in place of each.
use app_core::access::Principal;
use app_platform::{
    aicore::{self, Refused, Standing},
    documents::{self, CrewSnapshot},
    operations::{self, OperationError, call},
    storage::Store,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex},
};

use super::{super::resources, environment, view::Lookers};

/// An operation of another slice, asked in the name of the agent it is about.
type Ask = Box<dyn Fn(&str, Value) -> Result<Value, OperationError> + Send + Sync>;

/// The crew and its first officer. `None`: the record cannot be read.
type Crew = Box<dyn Fn() -> Option<(CrewSnapshot, Option<String>)> + Send + Sync>;

/// The tools an agent sees.
type Tools = Box<dyn Fn(&str) -> Vec<Value> + Send + Sync>;

/// How a watched agent stands.
type Stands = Box<dyn Fn(&str) -> Option<Standing> + Send + Sync>;

/// The name and the bytes of a file of the talk with an agent, by its id, as the person who asks may have it.
type Carry = Box<dyn Fn(&Principal, &str, &str) -> Option<(String, Vec<u8>)> + Send + Sync>;

/// One request to the core. Blocks.
type Core = Box<dyn Fn(&str, Value) -> Result<Value, Refused> + Send + Sync>;

/// The computer an agent sits at and the functions published to the core there.
type Published = (Option<String>, Vec<Value>);

pub(crate) struct Ways {
    pub crew: Crew,
    /// The time zone of the crew record.
    pub time_zone: Box<dyn Fn() -> Option<String> + Send + Sync>,
    pub place: Ask,
    /// The variables of an agent's terminal.
    pub env: Box<dyn Fn(&str) -> Value + Send + Sync>,
    pub core: Core,
    /// Watches how an agent stands.
    pub follow: Box<dyn Fn(&str) + Send + Sync>,
    pub tools: Tools,
    pub standing: Stands,
    pub lookers: Lookers,
    pub carry: Carry,
    /// What was published last for each agent, since a core came up.
    pub published: Mutex<HashMap<String, Published>>,
    /// Held while an agent is declared: what is read later is sent later.
    pub declaring: Mutex<HashMap<String, Arc<Mutex<()>>>>,
}

/// The most the core takes of a file at once.
const MOST: u64 = 20 * 1024 * 1024;

/// The ship's own. Its `core` and `follow` are called on a blocking thread of the server's runtime.
pub(crate) fn ours() -> &'static Ways {
    static OURS: LazyLock<Ways> = LazyLock::new(|| {
        let named = |agent: &str| documents::crew_principal(agent, agent);
        Ways {
            crew: Box::new(|| {
                let crew = documents::crew_snapshot(&Store::configured()).ok()?;
                Some((crew?, documents::first_officer("shared/crew")))
            }),
            time_zone: Box::new(|| {
                let mut records = documents::read_records(&["shared/crew"])?;
                let crew = records.values.remove("shared/crew")?;
                crew["timeZone"].as_str().map(str::to_owned)
            }),
            place: Box::new(move |agent, input| {
                call("shared/providers", &named(agent), "place", input, resources())
            }),
            env: Box::new(environment::ours),
            core: Box::new(aicore::ask_and_wait),
            follow: Box::new(|agent| {
                if let Some(Err(refused)) = aicore::wait(aicore::follow(agent)) {
                    eprintln!("terminals: an agent is not watched: {}", refused.code);
                }
            }),
            tools: Box::new(operations::tools),
            standing: Box::new(aicore::standing),
            lookers: Lookers::default(),
            carry: Box::new(|person, agent, id| {
                let input = json!({ "thread": format!("direct:{agent}"), "id": id, "most": MOST });
                let said = call("shared/message-media", person, "carry", input, resources());
                let said = said.ok()?;
                let bytes = STANDARD.decode(said["data"].as_str()?).ok()?;
                Some((said["name"].as_str()?.to_owned(), bytes))
            }),
            published: Mutex::default(),
            declaring: Mutex::default(),
        }
    });
    &OURS
}
