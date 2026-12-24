//! The production side of the worker: files on disk, the server's records of the company and the in-process
//! port to other slices. Nothing here is used by tests of the rules.

use super::super::{Dir, resources};
use super::engine::Keep;
use super::model::{Agent, Directory, Link, Person, Reach, State};
use app_core::access::Principal;
pub(crate) use app_platform::ports::secret::{read_secret, write_secret};
use app_platform::{
    documents::crew_snapshot,
    operations::OperationError,
    storage::{SliceStore, Store},
};
use serde_json::{Value, json};

pub(crate) const SLICE_ID: &str = "shared/telegram";
const STATE: &str = "state/telegram.json";
const MEMBERSHIP: &str = "shared/membership";
/// The folder `resources.json` grants for the token: `own-private`, that is `<private folder>/telegram`, 0700.
const SECRET_DIR: &str = "secret";

pub(crate) struct Files {
    pub state: SliceStore,
    /// The private folder of the slice (0700), absent when the installation has none.
    pub secret: Option<Dir>,
}

impl Files {
    pub fn configured() -> Result<Self, ()> {
        let state = Store::configured().for_slice(SLICE_ID).map_err(|_| ())?;
        // The platform reads where the private folder is (A1, resources.json); the slice never sees the variable.
        // Not configured or not granted means no private storage, as before: the token simply cannot be stored.
        // It is the folder `Store::open_private_slice` used, so a token saved before is read as it was.
        let secret = resources().dir(SECRET_DIR).ok();
        Ok(Self { state, secret })
    }
}

impl Keep for Files {
    fn load(&self) -> Result<State, ()> {
        self.state
            .read_json::<State>(STATE)
            .map(Option::unwrap_or_default)
            .map_err(|_| ())
    }

    fn save(&self, state: &State) -> Result<(), ()> {
        self.state.write_json(STATE, state).map_err(|_| ())
    }

    fn token(&self) -> Option<String> {
        read_secret(self.secret.as_ref()?)
    }

    fn set_token(&self, token: Option<&str>) -> Result<(), ()> {
        write_secret(self.secret.as_ref().ok_or(())?, token).map_err(|_| ())
    }
}

/// The agents of the crew with the binding their letters carry. One whose subscription is switched off is
/// there too: the letter waits in the queue, as one written in the app does.
pub(crate) fn agents_from(members: &[Value], subscriptions: &[Value]) -> Vec<Agent> {
    active_agents(members)
        .filter_map(|m| {
            let id = m["id"].as_str()?;
            let subscription = m["subscriptionId"].as_str()?;
            let sub = subscriptions.iter().find(|s| s["id"] == subscription)?;
            Some(Agent {
                id: id.to_owned(),
                name: m["name"].as_str().unwrap_or(id).to_owned(),
                role: m["role"].as_str().unwrap_or_default().to_owned(),
                binding: json!({
                    "subscriptionId": subscription,
                    "profileId": sub["profileId"],
                    "machineId": sub["machineId"],
                }),
            })
        })
        .collect()
}

/// The company by the server's records: crew, departments (D1) and membership (M1), which alone answers
/// who may write to whom.
pub(crate) struct Records;

fn crew() -> Option<(Vec<Value>, Vec<Value>)> {
    let snapshot = crew_snapshot(&Store::configured()).ok()??;
    Some((snapshot.members, snapshot.subscriptions))
}

fn active_agents(members: &[Value]) -> impl Iterator<Item = &Value> {
    members
        .iter()
        .filter(|m| m["kind"] == "agent" && m.get("excluded").is_none_or(Value::is_null))
}

impl Directory for Records {
    fn agents(&self) -> Option<Vec<Agent>> {
        let (members, subscriptions) = crew()?;
        Some(agents_from(&members, &subscriptions))
    }

    /// Rights come from membership `person` alone; without its answer nobody is let through (fail closed).
    fn person(&self, member_id: &str, link: &Link) -> Option<Person> {
        person_from(membership(
            member_id,
            link,
            "person",
            json!({"id": member_id}),
        ))
    }

    fn account(&self, member_id: &str) -> Option<Option<(String, bool)>> {
        let principal = Principal {
            id: member_id.to_owned(),
            name: String::new(),
            email: String::new(),
            owner: false,
        };
        let input = json!({"id": member_id});
        let answer =
            app_platform::operations::call(MEMBERSHIP, &principal, "person", input, resources())
                .ok()?;
        Some(
            answer["name"]
                .as_str()
                .map(|name| (name.to_owned(), answer["owner"].as_bool().unwrap_or(false))),
        )
    }

    fn may_reach(&self, member_id: &str, link: &Link, agent_id: &str) -> Option<bool> {
        let input = json!({"person": member_id, "agent": agent_id});
        allowed_from(membership(member_id, link, "may_reach", input))
    }

    fn reachable(&self, member_id: &str, link: &Link) -> Option<Reach> {
        reach_from(membership(
            member_id,
            link,
            "reachable",
            json!({"person": member_id}),
        ))
    }
}

/// One question to membership, asked as the linked person.
fn membership(
    member_id: &str,
    link: &Link,
    op: &str,
    input: Value,
) -> Result<Value, OperationError> {
    let principal = Principal {
        id: member_id.to_owned(),
        name: link.name.clone(),
        email: String::new(),
        owner: false,
    };
    app_platform::operations::call(MEMBERSHIP, &principal, op, input, super::super::resources())
}

/// What the answer of membership `person` makes of the person. No answer, including a build whose
/// membership has no `person`, is no person: the step waits or is refused, and the owner mark kept in
/// the link grants nothing.
pub(crate) fn person_from(answer: Result<Value, OperationError>) -> Option<Person> {
    let answer = answer.ok()?;
    Some(Person {
        active: answer["active"].as_bool().unwrap_or(false),
        owner: answer["owner"].as_bool().unwrap_or(false),
    })
}

/// What membership `may_reach` answers. No answer (no such slice or operation, a record it
/// could not read) is `None` and the step waits; a question it refuses (`Invalid`, `Forbidden`) is a no.
pub(crate) fn allowed_from(answer: Result<Value, OperationError>) -> Option<bool> {
    match answer {
        Ok(answer) => Some(answer["allowed"] == true),
        Err(OperationError::Invalid(_) | OperationError::Forbidden) => Some(false),
        Err(_) => None,
    }
}

/// What membership `reachable` answers: the agent ids in its order and the orchestrator. No answer is
/// `None`; a question it refuses reaches nobody.
pub(crate) fn reach_from(answer: Result<Value, OperationError>) -> Option<Reach> {
    match answer {
        Ok(answer) => Some(Reach {
            agents: answer["agents"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|a| a["id"].as_str().map(str::to_owned))
                .collect(),
            orchestrator: answer["orchestrator"].as_str().map(str::to_owned),
        }),
        Err(OperationError::Invalid(_) | OperationError::Forbidden) => Some(Reach::default()),
        Err(_) => None,
    }
}
