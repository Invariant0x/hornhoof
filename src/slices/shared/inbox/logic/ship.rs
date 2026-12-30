//! The rest of the ship as the chat asks it, each neighbour by its contract. A test stands in for it.

use app_core::access::Principal;
use app_platform::{
    aicore::{self, Refused, Standing},
    documents::{CrewSnapshot, crew_principal, crew_snapshot, first_officer},
    operations::{OperationError, call},
    storage::{SliceStore, Store, StoreError},
};
use serde_json::{Value, json};
use std::{future::Future, pin::Pin};

/// What the core answers a request.
pub type Said = Pin<Box<dyn Future<Output = Result<Value, Refused>> + Send>>;

pub trait Ship: Send + Sync {
    fn store(&self) -> Result<SliceStore, StoreError>;
    /// The crew record, the first officer and `roster` of shared/departments. `None`: something of it cannot be read.
    fn crew(&self) -> Option<(CrewSnapshot, Option<String>, Value)>;
    /// An operation of shared/message-media, as the one whose files they are.
    fn media(&self, who: &Principal, op: &str, input: Value) -> Result<Value, OperationError>;
    /// `declare` of shared/terminals: the agent is declared to its core, or why not. Blocks.
    fn declare(&self, agent: &str) -> Value;
    /// One request to the core the agent of the request sits at.
    fn core(&self, op: &'static str, body: Value) -> Said;
    /// The computers whose cores can be asked besides the one here.
    fn computers(&self) -> Vec<String>;
    /// One request to the core of one computer, wherever the agent sits; `None`: of this one.
    fn core_at(&self, computer: Option<String>, op: &'static str, body: Value) -> Said;
    /// How an agent stands is asked anew of the core it sits at.
    fn follow(&self, agent: &str) -> Pin<Box<dyn Future<Output = ()> + Send>>;
    /// How an agent stands, when the core has said.
    fn standing(&self, agent: &str) -> Option<Standing>;
}

/// The chat itself, where it asks for nobody else.
pub fn me() -> Principal {
    crew_principal("inbox", "Ship")
}

pub struct Live;

impl Ship for Live {
    fn store(&self) -> Result<SliceStore, StoreError> {
        Store::configured().for_slice("shared/inbox")
    }

    fn crew(&self) -> Option<(CrewSnapshot, Option<String>, Value)> {
        let crew = crew_snapshot(&Store::configured()).ok()?;
        // A ship on which nobody has saved anything yet.
        let crew = crew.unwrap_or(CrewSnapshot {
            members: Vec::new(),
            subscriptions: Vec::new(),
            locale: None,
        });
        let from = super::super::resources();
        let departments = call("shared/departments", &me(), "roster", json!({}), from).ok()?;
        Some((crew, first_officer("shared/crew"), departments))
    }

    fn media(&self, who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
        let from = super::super::resources();
        call("shared/message-media", who, op, input, from)
    }

    fn declare(&self, agent: &str) -> Value {
        let asked = json!({ "agent": agent });
        let from = super::super::resources();
        let said = call("shared/terminals", &me(), "declare", asked, from);
        said.unwrap_or_else(|error| {
            eprintln!("inbox: {agent} could not be declared: {error:?}");
            json!({ "refused": { "code": "failed" } })
        })
    }

    fn core(&self, op: &'static str, body: Value) -> Said {
        Box::pin(aicore::ask(op, body))
    }

    fn computers(&self) -> Vec<String> {
        aicore::computers()
    }

    fn core_at(&self, computer: Option<String>, op: &'static str, body: Value) -> Said {
        Box::pin(async move { aicore::ask_at(computer.as_deref(), op, body).await })
    }

    fn follow(&self, agent: &str) -> Pin<Box<dyn Future<Output = ()> + Send>> {
        let agent = agent.to_owned();
        // One that does not answer is followed when a letter is next given to it.
        Box::pin(async move { drop(aicore::follow(&agent).await) })
    }

    fn standing(&self, agent: &str) -> Option<Standing> {
        aicore::standing(agent)
    }
}
