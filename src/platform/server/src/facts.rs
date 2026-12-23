//! What a slice declares to the platform about itself, in its `logic/facts.rs`: whether its record is private,
//! who may reach its routes, which of its addresses the platform calls, what it adds to the views of the
//! project, and what other slices may call in its API. The platform reads these through the catalog and
//! names no slice itself.

use crate::documents::CrewSnapshot;
use crate::storage::{SliceStore, Store};
use axum::http::{Method, StatusCode};
use serde_json::{Map, Value};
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

/// The listed keys of every row of an array, for a slice's part of a view: each row keeps only those of `keys`
/// it has, in a new object. Anything but an array is no rows; a row that is not an object is an empty object.
/// Which keys a view shows, and what they mean, stays with the slice.
pub fn rows(rows: &Value, keys: &[&str]) -> Vec<Value> {
    rows.as_array()
        .into_iter()
        .flatten()
        .map(|row| {
            let mut result = Map::new();
            for key in keys {
                if let Some(v) = row.get(*key) {
                    result.insert((*key).to_owned(), v.clone());
                }
            }
            Value::Object(result)
        })
        .collect()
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

/// A projection of the project clock at the supplied instant, accounting for a pause.
pub type Elapsed = fn(&crate::storage::SliceStore, u64, bool) -> Option<u64>;

/// F91: which model ran one turn of a member for a task, the question of an independent review.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RanQuery {
    pub agent_id: String,
    /// The member's subscription now: a turn under another one is not this member's model now.
    pub subscription_id: String,
    pub task_id: String,
    /// Ms since the epoch: a fact from before is not about this turn.
    pub since: u64,
}

/// The answer: what the member's line reported for that turn, where it came from and when (ms since the epoch).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RanModel {
    pub provider: String,
    pub model: String,
    pub source: String,
    pub at: u64,
}

/// The model that ran a member's turn for a task, from the slice that declares it, read through that slice's
/// own store. `None`: nobody declares it, its store cannot be had, or nothing confirms that very turn.
pub fn ran_model(query: &RanQuery) -> Option<RanModel> {
    crate::catalog::get().ran_model(&Store::current(), query)
}

/// F91 (R1): which packet an independent reviewer's turn was given for a task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PacketQuery {
    pub agent_id: String,
    /// The member's subscription now: a turn under another one is not this member's review now.
    pub subscription_id: String,
    pub task_id: String,
    /// Ms since the epoch: a fact from before is not about this turn.
    pub since: u64,
}

/// The answer: the packet that the reviewer's turn of that member for that task received.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewedPacket {
    /// The commit under review.
    pub commit: String,
    /// The merge base the packet's diff was taken against.
    pub merge_base: String,
    /// The SHA-256 of the packet as built, before the redactor cut anything out of it.
    pub packet_sha256: String,
    /// How many places the redactor cut out of the packet.
    pub redacted: u32,
    /// When the packet was given to the turn (ms since the epoch).
    pub at: u64,
}

/// The packet a member's reviewer turn received for a task, from the slice that declares it, read through that
/// slice's own store. `None`: nobody declares it, its store cannot be had, or nothing confirms that very turn.
///
/// The answer is the packet of the member's **latest** reviewer turn for the task under this subscription,
/// which began no earlier than `since`. `None` when there is no such turn, or when that latest turn did not
/// receive a packet (no consent, too large, a failure to build it, and the like): the packet of an earlier
/// turn does not answer for a later one. The reader learns of a turn when it starts, before the CLI runs,
/// not after the reply.
///
/// The platform does no logic here: it hands over the query and the first declared reader's answer, and
/// compares no commit, no SHA and no time. The reader is a pure read of its own slice's data (its store or
/// file): it calls no operation and takes no lock that is held somewhere while another slice is called. For
/// example task-copies holds `STEP_LOCK` and calls assignments (`review_state`), which asks this fact, whose
/// reader is providers': if the reader took the lane's lock while the lane waits for `open_copy` under
/// `STEP_LOCK`, the two would wait for each other for good.
pub fn reviewed_packet(query: &PacketQuery) -> Option<ReviewedPacket> {
    crate::catalog::get().reviewed_packet(&Store::current(), query)
}

/// A fresh read of the binding, supplied only to the command that is running locally.
pub type ReadOwner = fn() -> std::io::Result<Option<app_core::access::Principal>>;

/// The subcommand, arguments, streams and binding reader for a local invocation.
pub type OwnerRun =
    fn(&str, &[String], &mut dyn std::io::Read, &mut dyn std::io::Write, ReadOwner) -> i32;

/// A command of the installation's own, run as `app-server <name> <subcommand> …` in a process of its own
/// next to the server (for example through `docker exec`). The host parses nothing of it: the platform finds
/// the slice that declares the name and checks the subcommand is one it lists, and the slice does the rest.
#[derive(Clone, Copy)]
pub struct OwnerCommand {
    pub name: &'static str,
    /// The subcommands there are: anything else is a usage error before the slice is asked.
    pub subcommands: &'static [&'static str],
    pub run: OwnerRun,
}

/// Reads the accounts of a project; an error is not an empty list.
pub type SessionUsers =
    fn(&SliceStore) -> Result<Vec<app_core::access::Principal>, crate::storage::StoreError>;

/// A subscription of the crew, as far as a binding needs it.
pub struct SeatSubscription {
    pub id: String,
    pub profile_id: String,
    pub provider: String,
    pub owner_id: String,
}

/// What binds an agent of the crew, by the rule of the slice that keeps the crew.
pub struct Seat {
    pub name: String,
    pub role: String,
    /// The paired installation the agent works on; `None`: this one.
    pub machine_id: Option<String>,
    /// The subscription a turn runs on.
    pub subscription: SeatSubscription,
    /// Another one the agent's permissions are bound to, when the crew names one that is there.
    pub bound: Option<SeatSubscription>,
}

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
    /// The project clock returns elapsed time, never its underlying state or storage handle.
    pub elapsed_ms: Option<Elapsed>,
    /// Existing accounts: remembered browser sessions are checked against them at startup, and the system's
    /// owner is bound only to one of them.
    pub session_users: Option<SessionUsers>,
    /// What this slice's record is read with and never stored: added to what the other slices and the screen
    /// are given, so the file stays as the person's writes made it.
    pub derived: Option<fn(&mut Value)>,
    /// The crew bindings workers run on.
    pub crew_view: Option<fn(&View) -> Option<CrewSnapshot>>,
    /// What binds this member of the crew; `None`: the member is not bound.
    pub seat: Option<fn(&CrewSnapshot, &Value) -> Option<Seat>>,
    /// The ship modules that are built.
    pub ship_modules: Option<fn(&View) -> BTreeSet<u8>>,
    /// The model that ran one turn of a member for a task (F91), read from this slice's own store.
    pub ran_model: Option<fn(&SliceStore, &RanQuery) -> Option<RanModel>>,
    /// The packet a member's reviewer turn received for a task (F91), read from this slice's own store: that
    /// of the member's latest reviewer turn for the task under this subscription, begun no earlier than
    /// `since`; `None` if there is no such turn or that latest turn received no packet (no consent, too
    /// large, a failure to build it): an earlier turn's packet does not answer for a later one. The reader
    /// learns of a turn when it starts, before the CLI runs, not after the reply. The reader is a pure read of its own slice's data (its store or file): it calls no operation and takes no
    /// lock that is held somewhere while another slice is called (task-copies holds `STEP_LOCK`, calls
    /// assignments' `review_state`, which asks this fact: a reader that took the lane's lock while the lane
    /// waits for `open_copy` under `STEP_LOCK` would deadlock).
    pub reviewed_packet: Option<fn(&SliceStore, &PacketQuery) -> Option<ReviewedPacket>>,
    /// A command of the installation that this slice runs in a process of its own (`app-server <name> …`).
    pub owner_command: Option<OwnerCommand>,
    /// What other slices may call in this slice's API through the in-process port.
    pub ports: &'static [PortRoute],
    /// This slice's instruction compiler is the primary one (the agent's own), the others are added to it.
    pub primary_instructions: bool,
    /// This slice's instruction block also goes with a turn taken from the tab: the tab composes the other
    /// instructions itself, and a server turn gets every block.
    pub tab_instructions: bool,
}

impl Facts {
    pub const NONE: Facts = Facts {
        private: false,
        access: &[],
        routes: &[],
        working_set: None,
        elapsed_ms: None,
        session_users: None,
        derived: None,
        crew_view: None,
        seat: None,
        ship_modules: None,
        ran_model: None,
        reviewed_packet: None,
        owner_command: None,
        ports: &[],
        primary_instructions: false,
        tab_instructions: false,
    };
}

#[cfg(test)]
mod tests {
    use super::rows;
    use serde_json::json;

    #[test]
    fn rows_keep_only_the_listed_keys_a_row_has() {
        let list = json!([
            { "id": "a", "status": "open", "secret": "x" },
            { "id": "b" },
            "not an object",
            { "status": null, "id": "c" },
        ]);
        assert_eq!(
            rows(&list, &["id", "status"]),
            vec![
                json!({ "id": "a", "status": "open" }),
                json!({ "id": "b" }),
                json!({}),
                json!({ "id": "c", "status": null }),
            ]
        );
    }

    #[test]
    fn anything_but_an_array_is_no_rows() {
        for value in [json!(null), json!({ "id": "a" }), json!("a"), json!(1)] {
            assert!(rows(&value, &["id"]).is_empty(), "{value}");
        }
        assert_eq!(rows(&json!([{ "id": "a" }]), &[]), vec![json!({})]);
    }
}
