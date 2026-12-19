//! What a slice declares to the platform about itself, in its `logic/facts.rs`: whether its record is private,
//! who may reach its routes, which of its addresses the platform calls, what it adds to the views of the
//! project, and what other slices may call in its API. The platform reads these through the catalog and
//! names no slice itself.

use crate::documents::CrewSnapshot;
use axum::http::{Method, StatusCode};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// Read-only view of the records of the project, handed to the functions a slice declares in its facts.
/// It has no way to write.
pub struct View<'a> {
    values: BTreeMap<&'a str, &'a Value>,
}

impl<'a> View<'a> {
    pub fn new(values: impl IntoIterator<Item = (&'a str, &'a Value)>) -> Self {
        Self {
            values: values.into_iter().collect(),
        }
    }

    /// The value of a record, if the project holds it.
    pub fn get(&self, id: &str) -> Option<&'a Value> {
        self.values.get(id).copied()
    }
}

/// Which part of a slice's API a route rule covers, relative to `/api/<id>`.
#[derive(Clone, Copy, Debug)]
pub enum Sub {
    /// Exactly this tail (`""` is the slice's own path).
    Exact(&'static str),
    /// Any path that starts with this tail, with no boundary after it (`Prefix("")` is everything).
    Prefix(&'static str),
    /// The slice's own path and everything below it (`<id>` or `<id>/...`).
    Slice,
    /// A tail of segments where `*` stands for exactly one non-empty segment, for example `/*/providers/chat`.
    Pattern(&'static str),
}

#[derive(Clone, Copy, Debug)]
pub enum Methods {
    Any,
    Only(&'static [Method]),
    NotGet,
}

/// Who may call a route.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    /// A signed-in person (the default of every route without a rule).
    Member,
    /// A signed-in owner.
    Owner,
    /// Anybody, even before sign-in.
    Public,
    /// Anybody, but only on the local address.
    PublicLocal,
    /// A paired installation with a signed server-to-server request, never a browser.
    Machine,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Remote {
    Open,
    /// Not served on the published address.
    Closed,
}

/// What a company pause does to a write to the route.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pause {
    Allow,
    /// Refused while paused, and cancelled if the pause begins while it runs.
    Hold,
    /// Like `Hold`, except calls that tear something down (cancel, stop, disconnect, ...).
    HoldUnlessTeardown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Policy {
    pub who: Who,
    pub remote: Remote,
    pub pause: Pause,
    /// A successful write here changes the pause state, so the platform re-reads it afterwards.
    pub sets_pause: bool,
}

impl Policy {
    /// What every route without a rule gets.
    pub const DEFAULT: Policy = Policy {
        who: Who::Member,
        remote: Remote::Open,
        pause: Pause::Allow,
        sets_pause: false,
    };
}

#[derive(Clone, Copy, Debug)]
pub struct Route {
    pub sub: Sub,
    pub methods: Methods,
    pub policy: Policy,
}

impl Route {
    pub const fn new(sub: Sub, methods: Methods) -> Self {
        Self {
            sub,
            methods,
            policy: Policy::DEFAULT,
        }
    }
    pub const fn who(mut self, who: Who) -> Self {
        self.policy.who = who;
        self
    }
    pub const fn closed(mut self) -> Self {
        self.policy.remote = Remote::Closed;
        self
    }
    pub const fn pause(mut self, pause: Pause) -> Self {
        self.policy.pause = pause;
        self
    }
    pub const fn sets_pause(mut self) -> Self {
        self.policy.sets_pause = true;
        self
    }

    pub(crate) fn covers(&self, tail: &str, method: &Method) -> bool {
        let method_ok = match self.methods {
            Methods::Any => true,
            Methods::Only(list) => list.contains(method),
            Methods::NotGet => *method != Method::GET,
        };
        method_ok
            && match self.sub {
                Sub::Exact(exact) => tail == exact,
                Sub::Prefix(prefix) => tail.starts_with(prefix),
                Sub::Slice => tail.is_empty() || tail.starts_with('/'),
                Sub::Pattern(pattern) => pattern_matches(pattern, tail),
            }
    }
}

pub(crate) fn pattern_matches(pattern: &str, tail: &str) -> bool {
    let (mut want, mut have) = (pattern.split('/'), tail.split('/'));
    loop {
        match (want.next(), have.next()) {
            (None, None) => return true,
            (Some("*"), Some(segment)) if !segment.is_empty() => {}
            (Some(a), Some(b)) if a == b => {}
            _ => return false,
        }
    }
}

/// How a call through the port names the part of an API under `/api/<id>/`.
#[derive(Clone, Copy, Debug)]
pub enum PortSub {
    Exact(&'static str),
    /// One caller-chosen token followed by a fixed tail; the token is checked by `valid`.
    Token {
        tail: &'static str,
        valid: fn(&str) -> bool,
    },
}

/// What a call through the port carries as its body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortBody {
    /// No body at all.
    Absent,
    /// A JSON body, sent as it is.
    Json,
    /// A JSON body that is only read, to build headers; nothing is sent as a body.
    HeadersOnly,
}

/// Who the call acts as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Acting {
    /// As the person whose access the caller holds.
    Caller,
    /// As the installation itself, on behalf of a paired machine.
    Delegated,
}

/// One call another slice may make to this slice's API through the in-process port.
#[derive(Clone, Debug)]
pub struct PortRoute {
    pub method: Method,
    pub sub: PortSub,
    pub body: PortBody,
    pub acting: Acting,
    pub max_body: usize,
    pub max_response: usize,
    /// Refuses a call whose body fails it.
    pub allow: Option<fn(&Value) -> bool>,
    /// Headers built from the body (an error is the status to answer with).
    pub headers: Option<Headers>,
}

/// Builds the headers of a port call from its body; an error is the status to answer with.
pub type Headers = fn(&Value) -> Result<Vec<(&'static str, String)>, StatusCode>;

/// What a slice declares to the platform about itself. Everything is optional; `Facts::NONE` says nothing.
pub struct Facts {
    /// The record this slice owns is never shown in the shared snapshot or to other slices.
    pub private: bool,
    /// Rules for routes under `/api/<id>`, in order: the first rule that covers a call decides.
    pub access: &'static [Route],
    /// Addresses of this slice's API that the platform calls itself, by name.
    pub routes: &'static [(&'static str, &'static str)],
    /// This slice's part of the operational view of the project: an object whose keys are merged, or `None`
    /// when the project has nothing to show yet (then there is no view at all).
    pub working_set: Option<fn(&View) -> Option<Value>>,
    /// The crew bindings workers run on.
    pub crew_view: Option<fn(&View) -> Option<CrewSnapshot>>,
    /// The ship modules that are built.
    pub ship_modules: Option<fn(&View) -> BTreeSet<u8>>,
    /// What other slices may call in this slice's API through the in-process port.
    pub ports: &'static [PortRoute],
    /// This slice's instruction compiler is the primary one (the agent's own), the others are added to it.
    pub primary_instructions: bool,
}

impl Facts {
    pub const NONE: Facts = Facts {
        private: false,
        access: &[],
        routes: &[],
        working_set: None,
        crew_view: None,
        ship_modules: None,
        ports: &[],
        primary_instructions: false,
    };
}
