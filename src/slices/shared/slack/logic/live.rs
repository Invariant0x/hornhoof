//! The production side of the worker: files on disk, the server's records of the company and the in-process
//! port to other slices. Nothing here is used by tests of the rules.

use super::super::Dir;
use super::engine::{Agent, Directory, Keep, Reach, Verdict};
use super::model::{Link, Person, State};
use app_core::access::Principal;
pub(crate) use app_platform::ports::secret::{read_secret, write_secret};
use app_platform::{
    documents::crew_snapshot,
    operations::OperationError,
    storage::{SliceStore, Store},
};
use serde_json::{Value, json};

pub(crate) const SLICE_ID: &str = "shared/slack";
const STATE: &str = "state/slack.json";
const MEMBERSHIP: &str = "shared/membership";

pub(crate) struct Files {
    pub state: SliceStore,
    /// The private folder of the slice (0700), absent when the installation has none.
    pub secret: Option<Dir>,
}

impl Files {
    pub fn configured() -> Result<Self, ()> {
        let state = Store::configured().for_slice(SLICE_ID).map_err(|_| ())?;
        // The platform decides where the private folder is; the slice never sees the key or the path. Not
        // configured or not granted means no private storage: the token simply cannot be stored.
        let secret = super::super::resources().dir("secret").ok();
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

    fn can_hold_secret(&self) -> bool {
        self.secret.is_some()
    }

    fn token(&self) -> Option<String> {
        read_secret(self.secret.as_ref()?)
    }

    fn set_token(&self, token: Option<&str>) -> Result<(), ()> {
        write_secret(self.secret.as_ref().ok_or(())?, token).map_err(|_| ())
    }
}

/// The company by the server's records: crew (for the binding of a letter) and membership.
pub(crate) struct Records;

fn asked(member: &str, name: &str, op: &str, body: Value) -> Result<Value, OperationError> {
    let principal = Principal {
        id: member.to_owned(),
        name: name.to_owned(),
        email: String::new(),
        owner: false,
    };
    app_platform::operations::call(MEMBERSHIP, &principal, op, body, super::super::resources())
}

/// What membership says about a right. A refusal of the question or of the asker is a no; no answer (no such
/// owner, no such operation, a failure inside) is a wait, neither a yes nor a no.
pub(super) fn verdict(answer: Result<Value, OperationError>) -> Verdict {
    match answer {
        Ok(a) if a["allowed"].as_bool() == Some(true) => Verdict::Allowed,
        Ok(a) => Verdict::Denied(a["reason"].as_str().unwrap_or("not_allowed").to_owned()),
        Err(error) if refused(&error) => Verdict::Denied("not_allowed".to_owned()),
        Err(_) => Verdict::Unavailable,
    }
}

/// The question was answered with a no (`Invalid`, `Forbidden`), as against not being answered at all.
fn refused(error: &OperationError) -> bool {
    matches!(
        error,
        OperationError::Invalid(_) | OperationError::Forbidden
    )
}

/// What membership says a person may reach. A refusal is nothing to reach; no answer is `None`: wait.
pub(super) fn reach_of(answer: Result<Value, OperationError>) -> Option<Reach> {
    let a = match answer {
        Ok(a) => a,
        Err(error) if refused(&error) => return Some(Reach::default()),
        Err(_) => return None,
    };
    let pairs = |key: &str, id: &str| -> Vec<(String, String)> {
        a[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|x| {
                Some((
                    x[id].as_str()?.to_owned(),
                    x["name"].as_str().unwrap_or_default().to_owned(),
                ))
            })
            .collect()
    };
    Some(Reach {
        agents: pairs("agents", "id"),
        groups: pairs("groups", "conversation"),
        orchestrator: a["orchestrator"].as_str().map(str::to_owned),
    })
}

/// The agent of the crew with the binding its letters carry. One whose subscription is switched off is there
/// too: the letter waits in the queue, as one written in the app does.
pub(super) fn agent_from(members: &[Value], subscriptions: &[Value], id: &str) -> Option<Agent> {
    let m = members.iter().find(|m| {
        m["kind"] == "agent" && m["id"] == id && m.get("excluded").is_none_or(Value::is_null)
    })?;
    let subscription = m["subscriptionId"].as_str()?;
    let sub = subscriptions.iter().find(|s| s["id"] == subscription)?;
    Some(Agent {
        id: id.to_owned(),
        name: m["name"].as_str().unwrap_or(id).to_owned(),
        binding: json!({ "subscriptionId": subscription, "profileId": sub["profileId"], "machineId": sub["machineId"] }),
    })
}

impl Directory for Records {
    /// Until membership answers `person`, nobody is let through (fail closed): the message waits.
    fn person(&self, member_id: &str, link: &Link) -> Option<Person> {
        match asked(member_id, &link.name, "person", json!({ "id": member_id })) {
            Ok(a) => Some(Person {
                active: a["active"].as_bool().unwrap_or(false),
                owner: a["owner"].as_bool().unwrap_or(false),
            }),
            Err(_) => None,
        }
    }

    fn may_reach(&self, member: &str, agent: &str) -> Verdict {
        verdict(asked(
            member,
            "",
            "may_reach",
            json!({ "person": member, "agent": agent }),
        ))
    }

    fn reachable(&self, member: &str) -> Option<Reach> {
        reach_of(asked(member, "", "reachable", json!({ "person": member })))
    }

    fn agent(&self, id: &str) -> Result<Option<Agent>, ()> {
        let snapshot = crew_snapshot(&Store::configured())
            .ok()
            .flatten()
            .ok_or(())?;
        Ok(agent_from(&snapshot.members, &snapshot.subscriptions, id))
    }
}
