//! How a service that carries the company's talk outside calls the other slices: each call on behalf of one
//! person, checked again by the slice that serves it. And who may write to whom, which membership alone decides.

use super::{Caller, Port};
use crate::{
    documents::crew_snapshot,
    operations::{OperationError, call},
    resources::Resources,
    storage::Store,
};
use app_core::{
    access::{Access, Principal},
    relay::Person,
};
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use std::{future::Future, pin::Pin, sync::Arc};

pub type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Calls to the API of other slices: the in-process [`Port`] in production.
/// `Err(())` means the call did not reach the owner (not declared yet, or the port is down).
pub trait Company: Send + Sync {
    fn ask<'a>(
        &'a self,
        person: Principal,
        owner: &'static str,
        method: Method,
        sub: String,
        body: Option<Value>,
    ) -> Fut<'a, Result<(u16, Value), ()>>;
}

impl Company for Port {
    fn ask<'a>(
        &'a self,
        person: Principal,
        owner: &'static str,
        method: Method,
        sub: String,
        body: Option<Value>,
    ) -> Fut<'a, Result<(u16, Value), ()>> {
        Box::pin(async move {
            let access = Access {
                user: Some(person),
                external: false,
                begin: Arc::new(|_| None),
                end: Arc::new(String::new),
            };
            of_port(
                self.call(owner, method, &sub, Caller::Access(access), body)
                    .await,
            )
        })
    }
}

/// What the port gave as a service takes it.
fn of_port(answer: Result<(StatusCode, Value), StatusCode>) -> Result<(u16, Value), ()> {
    match answer {
        Ok((status, value)) => Ok((status.as_u16(), value)),
        // Too long for the owner's way: the same words never pass, so it is a refusal and nothing to wait for.
        Err(StatusCode::PAYLOAD_TOO_LARGE) => Ok((413, Value::Null)),
        Err(_) => Err(()),
    }
}

/// The chat as a service that carries it outside reads it: for one person at a time, by their rights.
pub struct Chat {
    pub company: Option<Arc<dyn Company>>,
    pub directory: Arc<dyn Directory>,
    /// The slice that keeps the chat.
    pub inbox: &'static str,
}

impl Chat {
    /// Status and body of what the chat answers under `sub` to one who is in the project now; `None`: no answer.
    pub async fn answer(&self, member: &str, name: &str, sub: String) -> Option<(u16, Value)> {
        let person = self.directory.person(member).filter(|p| p.active)?;
        let asked_by = principal(member, name, person.owner);
        let company = self.company.as_ref()?;
        let answer = company.ask(asked_by, self.inbox, Method::GET, sub, None);
        answer.await.ok()
    }

    /// What the chat shows under `sub`, when it does.
    pub async fn asked(&self, member: &str, name: &str, sub: String) -> Option<Value> {
        let (200, page) = self.answer(member, name, sub).await? else {
            return None;
        };
        Some(page)
    }

    /// Holds until the chat has something new since `seen`, asked as the first of `people` (id and name) it
    /// answers. With nobody to ask as, it holds for good.
    pub async fn news(self, people: Vec<(String, String)>, seen: &mut Option<u64>) {
        let sub = seen.map_or("summary".into(), |n| format!("summary?after={n}"));
        for (member, name) in people {
            let told = self.asked(&member, &name, sub.clone()).await;
            if let Some(revision) = told.and_then(|told| told["revision"].as_u64()) {
                *seen = Some(revision);
                return;
            }
        }
        std::future::pending().await
    }
}

/// Who a call made for a linked person is made as.
pub fn principal(id: &str, name: &str, owner: bool) -> Principal {
    Principal {
        id: id.to_owned(),
        name: name.to_owned(),
        email: String::new(),
        owner,
    }
}

/// An agent of the crew.
#[derive(Clone, Debug, PartialEq)]
pub struct Agent {
    pub id: String,
    pub name: String,
    pub role: String,
}

/// What one person may reach: the agents (id and name) in crew order, and the orchestrator, the one who takes
/// a message addressed to nobody.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reach {
    pub agents: Vec<(String, String)>,
    pub orchestrator: Option<String>,
}

/// The company as the server has it right now. The service that carries the talk keeps no copy of the rule.
/// `None` is no answer, neither a yes nor a no: the step waits.
pub trait Directory: Send + Sync {
    fn agents(&self) -> Option<Vec<Agent>>;
    /// The name of an account of the project and whether it is the owner's; `Some(None)`: there is none.
    fn account(&self, member: &str) -> Option<Option<(String, bool)>>;
    fn may_reach(&self, member: &str, agent: &str) -> Option<bool>;
    fn reachable(&self, member: &str) -> Option<Reach>;

    /// The language of the captain, when the ship has one written.
    fn locale(&self) -> Option<String> {
        None
    }

    fn person(&self, member: &str) -> Option<Person> {
        let account = self.account(member)?;
        Some(Person {
            active: account.is_some(),
            owner: account.is_some_and(|(_, owner)| owner),
        })
    }

    /// The agent a letter of the person goes to: the `chosen` one, else the orchestrator. `Err(None)` when there is
    /// no answer yet and the letter waits, `Err(Some(code))` when it is refused.
    fn addressee(
        &self,
        member: &str,
        chosen: Option<String>,
    ) -> Result<Agent, Option<&'static str>> {
        let wanted = match chosen {
            Some(id) => id,
            None => {
                let reach = self.reachable(member).ok_or(None)?;
                let none = if reach.agents.is_empty() {
                    "no_own_agent"
                } else {
                    "pick_agent"
                };
                reach.orchestrator.ok_or(Some(none))?
            }
        };
        let agents = self.agents().ok_or(None)?;
        let agent = agents.into_iter().find(|a| a.id == wanted);
        let agent = agent.ok_or(Some("no_agent"))?;
        match self.may_reach(member, &agent.id) {
            None => Err(None),
            Some(false) => Err(Some("not_allowed")),
            Some(true) => Ok(agent),
        }
    }
}

/// The records of the server: the crew, and `membership`, the slice that serves the questions of access.
pub struct Records {
    pub membership: &'static str,
    /// The slice that keeps the rule of who may write to whom.
    pub inbox: &'static str,
    pub resources: &'static Resources,
}

impl Records {
    /// What the mailbox answers as this person; nothing for one who has no account.
    fn reach(&self, member: &str, input: Value) -> Option<Reach> {
        let Some((_, owner)) = self.account(member)? else {
            return Some(Reach::default());
        };
        let who = principal(member, "", owner);
        reach_of(call(self.inbox, &who, "reach", input, self.resources))
    }

    fn ask(&self, member: &str, op: &str, input: Value) -> Result<Value, OperationError> {
        let who = principal(member, "", false);
        call(self.membership, &who, op, input, self.resources)
    }
}

impl Directory for Records {
    fn agents(&self) -> Option<Vec<Agent>> {
        let crew = crew_snapshot(&Store::configured()).ok()??;
        Some(agents_of(&crew.members))
    }

    fn locale(&self) -> Option<String> {
        crew_snapshot(&Store::configured()).ok()??.locale
    }

    fn account(&self, member: &str) -> Option<Option<(String, bool)>> {
        account_of(self.ask(member, "person", json!({ "id": member })))
    }

    fn may_reach(&self, member: &str, agent: &str) -> Option<bool> {
        let reach = self.reach(member, json!({ "agent": agent }))?;
        Some(reach.agents.iter().any(|(id, _)| id == agent))
    }

    fn reachable(&self, member: &str) -> Option<Reach> {
        self.reach(member, json!({}))
    }
}

/// One whose subscription is switched off or missing is there too: the letter waits in the queue, as one
/// written in the app does.
fn agents_of(members: &[Value]) -> Vec<Agent> {
    members
        .iter()
        .filter(|m| m["kind"] == "agent" && m.get("excluded").is_none_or(Value::is_null))
        .filter_map(|m| {
            let id = m["id"].as_str()?;
            Some(Agent {
                id: id.to_owned(),
                name: m["name"].as_str().unwrap_or(id).to_owned(),
                role: m["role"].as_str().unwrap_or_default().to_owned(),
            })
        })
        .collect()
}

fn account_of(answer: Result<Value, OperationError>) -> Option<Option<(String, bool)>> {
    let answer = answer.ok()?;
    Some((answer["active"] == true).then(|| {
        (
            answer["name"].as_str().unwrap_or_default().to_owned(),
            answer["owner"] == true,
        )
    }))
}

/// A refused question (`Invalid`, `Forbidden`) is a no; no such slice or operation, or a record it could not
/// read, is no answer.
fn answered(answer: Result<Value, OperationError>) -> Option<Value> {
    match answer {
        Ok(answer) => Some(answer),
        Err(OperationError::Invalid(_) | OperationError::Forbidden) => Some(Value::Null),
        Err(_) => None,
    }
}

fn reach_of(answer: Result<Value, OperationError>) -> Option<Reach> {
    let answer = answered(answer)?;
    let agents = answer["agents"].as_array().into_iter().flatten();
    Some(Reach {
        agents: agents
            .filter_map(|a| {
                let id = a["id"].as_str()?;
                Some((id.to_owned(), a["name"].as_str().unwrap_or(id).to_owned()))
            })
            .collect(),
        orchestrator: answer["orchestrator"].as_str().map(str::to_owned),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SILENT: [OperationError; 3] = [
        OperationError::UnknownOwner,
        OperationError::UnknownOperation,
        OperationError::Internal,
    ];
    const REFUSED: [OperationError; 2] =
        [OperationError::Invalid("agent"), OperationError::Forbidden];

    #[test]
    fn a_body_too_large_is_a_refusal_and_any_other_failure_of_the_port_is_waited_out() {
        let large = of_port(Err(StatusCode::PAYLOAD_TOO_LARGE));
        assert_eq!(large, Ok((413, Value::Null)));
        for down in [
            StatusCode::BAD_REQUEST,
            StatusCode::FORBIDDEN,
            StatusCode::BAD_GATEWAY,
        ] {
            assert_eq!(of_port(Err(down)), Err(()));
        }
        assert_eq!(
            of_port(Ok((StatusCode::OK, json!({})))),
            Ok((200, json!({})))
        );
    }

    #[test]
    fn what_a_person_may_reach_follows_the_answer_and_a_refusal_is_nothing() {
        let answer =
            json!({ "agents": [{ "id": "mira", "name": "Mira" }], "orchestrator": "mira" });
        let reach = Reach {
            agents: vec![("mira".into(), "Mira".into())],
            orchestrator: Some("mira".into()),
        };
        assert_eq!(reach_of(Ok(answer)), Some(reach));
        for refused in REFUSED {
            assert_eq!(reach_of(Err(refused)), Some(Reach::default()));
        }
        for silent in SILENT {
            assert_eq!(reach_of(Err(silent)), None);
        }
    }

    #[test]
    fn an_account_is_named_only_while_it_is_active_and_no_answer_is_no_account() {
        let owner = json!({ "active": true, "owner": true, "name": "Ana" });
        assert_eq!(account_of(Ok(owner)), Some(Some(("Ana".into(), true))));
        assert_eq!(account_of(Ok(json!({ "active": false }))), Some(None));
        for silent in SILENT {
            assert_eq!(account_of(Err(silent)), None);
        }
    }

    #[test]
    fn an_agent_takes_letters_with_its_subscription_off_gone_or_never_given() {
        let members = [
            json!({ "id": "ada", "kind": "agent", "name": "Ada", "subscriptionId": "gone" }),
            json!({ "id": "bo", "kind": "agent", "name": "Bo" }),
            json!({ "id": "cy", "kind": "agent", "name": "Cy", "excluded": { "at": 1 } }),
            json!({ "id": "ann", "kind": "human", "name": "Ann" }),
        ];
        let agents = agents_of(&members);
        let ids: Vec<&str> = agents.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["ada", "bo"]);
    }
}
