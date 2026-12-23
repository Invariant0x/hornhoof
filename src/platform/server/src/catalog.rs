//! What the slices contribute to the platform, collected once by the build.
//! The platform never names a slice: it asks the catalog by public ID.
use crate::{
    documents::{CrewSnapshot, Rule},
    facts::{Facts, Policy, PortBody, PortRoute, PortSub, View},
    operations::Service,
    storage::SliceStore,
    work::InstructionCompiler,
};
use axum::http::Method;
use serde_json::Value;
use std::{collections::BTreeSet, sync::OnceLock};

/// Document rules, instruction compilers and operations of the slices in this build,
/// in discovery order (shared/* before directions/*).
pub struct Catalog {
    rules: Vec<(&'static str, Rule)>,
    compilers: Vec<(&'static str, InstructionCompiler)>,
    operations: Vec<(&'static str, Service)>,
    facts: Vec<(&'static str, Facts)>,
    legacy_storage: Vec<(&'static str, &'static str)>,
}

impl Catalog {
    pub fn new(
        rules: Vec<(&'static str, Rule)>,
        compilers: Vec<(&'static str, InstructionCompiler)>,
        operations: Vec<(&'static str, Service)>,
    ) -> Self {
        Self {
            rules,
            compilers,
            operations,
            facts: Vec::new(),
            legacy_storage: Vec::new(),
        }
    }

    /// The facts of the slices (and of records that outlived their slice), in discovery order.
    ///
    /// Panics when two slices declare the same owner command: which of them would answer is not a thing to
    /// leave to the order of the slices (a mistake of the build, found at the start).
    pub fn with_facts(mut self, facts: Vec<(&'static str, Facts)>) -> Self {
        let mut names = BTreeSet::new();
        for command in facts.iter().filter_map(|(_, f)| f.owner_command) {
            assert!(
                names.insert(command.name),
                "owner command `{}` is declared twice",
                command.name
            );
        }
        self.facts = facts;
        self
    }

    /// A former filename is a read fallback for its original owner, never a write grant.
    pub fn with_legacy_storage(mut self, paths: Vec<(&'static str, &'static str)>) -> Self {
        self.legacy_storage = paths;
        self
    }

    pub(crate) fn elapsed_ms(&self, caller: &SliceStore, now: u64, paused: bool) -> Option<u64> {
        let (id, read) = self
            .facts
            .iter()
            .find_map(|(id, f)| Some((*id, f.elapsed_ms?)))?;
        let clock = caller.as_store().for_slice(id).ok()?;
        read(&clock, now, paused)
    }

    /// Whether the record with this ID is private to its owner.
    pub fn is_private(&self, id: &str) -> bool {
        self.facts
            .iter()
            .any(|(owner, f)| *owner == id && f.private)
    }

    /// The rule for a call to `path` (an `/api/...` path): the first rule that covers it, else the default.
    pub fn route_policy(&self, path: &str, method: &Method) -> Policy {
        for (id, facts) in &self.facts {
            let Some(tail) = path
                .strip_prefix("/api/")
                .and_then(|rest| rest.strip_prefix(id))
            else {
                continue;
            };
            if let Some(route) = facts.access.iter().find(|r| r.covers(tail, method)) {
                return route.policy;
            }
        }
        Policy::DEFAULT
    }

    /// The address some slice declared under this name (names are unique across the build).
    pub fn any_named_route(&self, name: &str) -> Option<String> {
        self.facts
            .iter()
            .flat_map(|(_, f)| f.routes)
            .find(|(known, _)| *known == name)
            .map(|(_, address)| (*address).to_owned())
    }

    pub fn working_set(&self, view: &View) -> Option<Value> {
        let mut merged = serde_json::Map::new();
        for (_, facts) in &self.facts {
            if let Some(contribute) = facts.working_set
                && let Value::Object(part) = contribute(view)?
            {
                merged.extend(part);
            }
        }
        Some(Value::Object(merged))
    }

    pub fn session_users(
        &self,
        store: &crate::storage::Store,
    ) -> Result<Vec<app_core::access::Principal>, crate::storage::StoreError> {
        let declared = self
            .facts
            .iter()
            .find_map(|(id, facts)| Some((id, facts.session_users?)));
        match declared {
            Some((id, read)) => read(&store.for_slice(id)?),
            None => Ok(Vec::new()),
        }
    }

    /// A stored value as it is read: with what the owner of the record derives from it.
    pub(crate) fn read_as(&self, key: &str, stored: &Value) -> Value {
        let mut value = stored.clone();
        for (id, facts) in &self.facts {
            if *id == key
                && let Some(derive) = facts.derived
            {
                derive(&mut value);
            }
        }
        value
    }

    pub fn crew_view(&self, view: &View) -> Option<CrewSnapshot> {
        self.facts
            .iter()
            .find_map(|(_, f)| f.crew_view.map(|f| f(view)))
            .flatten()
    }

    /// What binds this member ([`Facts::seat`]); nobody declaring the rule binds nobody.
    pub fn seat(&self, crew: &CrewSnapshot, member: &Value) -> Option<crate::facts::Seat> {
        self.facts
            .iter()
            .find_map(|(_, f)| f.seat)
            .and_then(|seat| seat(crew, member))
    }

    /// The model that ran a turn ([`crate::facts::ran_model`]): the first slice that declares a reader answers,
    /// through its own store; nobody declaring one, or a store that cannot be had, is `None`.
    pub fn ran_model(
        &self,
        store: &crate::storage::Store,
        query: &crate::facts::RanQuery,
    ) -> Option<crate::facts::RanModel> {
        let (id, read) = self
            .facts
            .iter()
            .find_map(|(id, f)| f.ran_model.map(|read| (*id, read)))?;
        read(&store.for_slice(id).ok()?, query)
    }

    /// The packet a reviewer turn received ([`crate::facts::reviewed_packet`]): the first slice that declares a
    /// reader answers, through its own store; nobody declaring one, or a store that cannot be had, is `None`.
    pub fn reviewed_packet(
        &self,
        store: &crate::storage::Store,
        query: &crate::facts::PacketQuery,
    ) -> Option<crate::facts::ReviewedPacket> {
        let (id, read) = self
            .facts
            .iter()
            .find_map(|(id, f)| f.reviewed_packet.map(|read| (*id, read)))?;
        read(&store.for_slice(id).ok()?, query)
    }

    /// The command of the installation with this name, from the slice that declares it.
    pub fn owner_command(&self, name: &str) -> Option<crate::facts::OwnerCommand> {
        self.facts
            .iter()
            .find_map(|(_, f)| f.owner_command.filter(|c| c.name == name))
    }

    /// The built ship modules; at least the cabin when nobody declares them.
    pub fn ship_modules(&self, view: &View) -> BTreeSet<u8> {
        self.facts
            .iter()
            .find_map(|(_, f)| f.ship_modules.map(|f| f(view)))
            .unwrap_or_else(|| BTreeSet::from([1]))
    }

    /// The port route of `owner` that covers this call, with the token the caller put in the address.
    pub fn port_route(
        &self,
        owner: &str,
        method: &Method,
        sub: &str,
        has_body: bool,
    ) -> Option<Result<PortRoute, ()>> {
        let mut refused = None;
        for (id, facts) in &self.facts {
            if *id != owner {
                continue;
            }
            for route in facts.ports {
                if route.method != *method || (route.body == PortBody::Absent) == has_body {
                    continue;
                }
                match route.sub {
                    PortSub::Exact(exact) if exact == sub => return Some(Ok(route.clone())),
                    PortSub::Token { tail, valid } => {
                        if let Some(token) = sub.strip_suffix(tail) {
                            if valid(token) {
                                return Some(Ok(route.clone()));
                            }
                            refused = Some(Err(()));
                        }
                    }
                    _ => {}
                }
            }
        }
        refused
    }

    /// The compilers that are not the primary one.
    pub fn secondary_compilers(&self) -> Vec<InstructionCompiler> {
        self.compilers
            .iter()
            .filter(|(id, _)| !self.is_primary(id))
            .map(|(_, c)| *c)
            .collect()
    }

    /// What a turn taken from the tab gets from the server: the blocks of the slices that ask for it.
    pub(crate) fn tab_instructions(&self, member: &serde_json::Value, lang: &str) -> Vec<String> {
        let asked = |id| {
            self.facts
                .iter()
                .any(|(owner, f)| *owner == id && f.tab_instructions)
        };
        self.compilers
            .iter()
            .filter(|(id, _)| asked(*id))
            .filter_map(|(_, compile)| compile(member, lang).ok())
            .collect()
    }

    pub fn primary_compiler(&self) -> Option<InstructionCompiler> {
        self.compilers
            .iter()
            .find(|(id, _)| self.is_primary(id))
            .map(|(_, c)| *c)
    }

    fn is_primary(&self, id: &str) -> bool {
        self.facts
            .iter()
            .any(|(owner, f)| *owner == id && f.primary_instructions)
    }

    /// The rule that validates writes to the record with this ID, with the record's own `'static` key.
    pub fn document_rule(&self, id: &str) -> Option<(&'static str, Rule)> {
        self.rules
            .iter()
            .find(|(owner, _)| *owner == id)
            .map(|(owner, rule)| (*owner, *rule))
    }

    pub fn instruction_compiler(&self, id: &str) -> Option<InstructionCompiler> {
        self.compilers
            .iter()
            .find(|(owner, _)| *owner == id)
            .map(|(_, compiler)| *compiler)
    }

    pub fn instruction_compilers(&self) -> Vec<(&'static str, InstructionCompiler)> {
        self.compilers.clone()
    }

    pub(crate) fn operation_service(&self, owner: &str) -> Option<&Service> {
        self.operations
            .iter()
            .find(|(id, _)| *id == owner)
            .map(|(_, service)| service)
    }
}

static CATALOG: OnceLock<Catalog> = OnceLock::new();

/// The application installs its catalog exactly once, before anything asks for it.
/// A second call is a programming error and panics.
pub fn install(catalog: Catalog) {
    if CATALOG.set(catalog).is_err() {
        panic!("catalog::install was called twice");
    }
}

/// An isolated platform test without an installed application has no historical paths.
pub(crate) fn legacy_state(owner: &str) -> Option<&'static str> {
    CATALOG
        .get()?
        .legacy_storage
        .iter()
        .find(|(id, _)| *id == owner)
        .map(|(_, name)| *name)
}

/// The catalog of this process. Unit tests get isolated declarations without loading application slices.
pub fn get() -> &'static Catalog {
    #[cfg(test)]
    return CATALOG.get_or_init(|| {
        Catalog::new(Vec::new(), Vec::new(), crate::operations::open_tests::all())
            .with_facts(test_facts::all())
    });
    #[cfg(not(test))]
    CATALOG
        .get()
        .expect("catalog::install must run before the platform serves a request")
}

/// The platform's own tests have no slices. These stand-ins carry the same rules the slices declare, so the
/// guard and the documents can be tested here; the equivalence test of the application checks the real ones.
#[cfg(test)]
pub(crate) mod test_facts {
    use super::*;
    use crate::facts::*;

    const OWNER_LOCAL: Route = Route::new(Sub::Prefix(""), Methods::Any)
        .who(Who::Owner)
        .closed();
    const TEARDOWN: Route = Route::new(Sub::Slice, Methods::Any)
        .who(Who::Owner)
        .closed()
        .pause(Pause::HoldUnlessTeardown);

    const PRIVATE: Facts = Facts {
        private: true,
        ..Facts::NONE
    };

    const SCHEDULES: Facts = Facts {
        private: true,
        access: &[Route::new(Sub::Slice, Methods::Any)
            .who(Who::Owner)
            .closed()],
        ..Facts::NONE
    };
    const CONTROL: Facts = Facts {
        private: true,
        access: &[Route::new(Sub::Slice, Methods::NotGet)
            .who(Who::Owner)
            .closed()
            .sets_pause()],
        ..Facts::NONE
    };
    const PROVIDERS: Facts = Facts {
        private: true,
        access: &[
            Route::new(Sub::Exact("/chat"), Methods::Any)
                .who(Who::Owner)
                .closed()
                .pause(Pause::Hold),
            OWNER_LOCAL,
        ],
        routes: &[("agent-chat", "/api/shared/providers/chat")],
        ..Facts::NONE
    };
    const MACHINES: Facts = Facts {
        private: true,
        access: &[
            Route::new(Sub::Exact("/inbound"), Methods::Any).who(Who::Machine),
            Route::new(Sub::Pattern("/*/providers/chat"), Methods::Any)
                .who(Who::Owner)
                .closed()
                .pause(Pause::Hold),
            OWNER_LOCAL,
        ],
        routes: &[(
            "agent-chat-remote",
            "/api/shared/machines/{machine}/providers/chat",
        )],
        ..Facts::NONE
    };
    const OPERATIONS: Facts = Facts {
        private: true,
        access: &[TEARDOWN, OWNER_LOCAL],
        ..Facts::NONE
    };
    const PHONES: Facts = Facts {
        private: true,
        access: &[TEARDOWN, OWNER_LOCAL],
        ..Facts::NONE
    };

    /// The calls a stand-in slice declares for the port tests: one as the person, one for a paired machine.
    const PORT_PROBE: Facts = Facts {
        ports: &[
            PortRoute {
                method: axum::http::Method::POST,
                sub: PortSub::Exact("ping"),
                body: PortBody::Json,
                acting: Acting::Caller,
                max_body: 1024,
                max_response: 1024,
                allow: None,
                headers: None,
            },
            PortRoute {
                method: axum::http::Method::POST,
                sub: PortSub::Exact("machine"),
                body: PortBody::Json,
                acting: Acting::Delegated,
                max_body: 1024,
                max_response: 1024,
                allow: None,
                headers: None,
            },
        ],
        ..Facts::NONE
    };

    /// The routes of a stand-in slice for the tests of a request that replaces its own session: one that needs a sign-in, and one that is
    /// also held during a pause.
    const SESSION_PROBE: Facts = Facts {
        access: &[
            Route::new(Sub::Exact("/change"), Methods::Any).who(Who::Member),
            Route::new(Sub::Exact("/held"), Methods::Any)
                .who(Who::Member)
                .pause(Pause::Hold),
        ],
        ..Facts::NONE
    };

    fn rows(rows: &Value, keys: &[&str]) -> Vec<Value> {
        rows.as_array()
            .into_iter()
            .flatten()
            .map(|row| {
                let mut result = serde_json::json!({});
                for key in keys {
                    if let Some(v) = row.get(*key) {
                        result[*key] = v.clone();
                    }
                }
                result
            })
            .collect()
    }

    fn locale(value: &Value) -> Option<String> {
        value
            .get("locale")
            .or_else(|| value.get("language"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    }

    fn crew_view(view: &View) -> Option<CrewSnapshot> {
        let crew = view.get("shared/crew")?;
        Some(CrewSnapshot {
            members: rows(
                &crew["members"],
                &[
                    "id",
                    "name",
                    "role",
                    "kind",
                    "subscriptionId",
                    "machineId",
                    "model",
                    "effort",
                    "boundSubscriptionId",
                    "boundModel",
                    "boundEffort",
                    "prompt",
                    "skills",
                    "customSkills",
                    "locale",
                    "language",
                ],
            ),
            subscriptions: rows(
                &crew["subscriptions"],
                &[
                    "id",
                    "profileId",
                    "provider",
                    "ownerId",
                    "machineId",
                    "enabled",
                ],
            ),
            locale: locale(crew).or_else(|| view.get("shared/settings").and_then(locale)),
        })
    }

    fn working_set(view: &View) -> Option<Value> {
        let crew = view.get("shared/crew")?;
        Some(serde_json::json!({
            "members": rows(&crew["members"], &["id", "kind"]),
        }))
    }

    /// Ready answers about the members the platform's tests name. Whom crew binds, and where, is its own rule
    /// and is tested there.
    fn seat(crew: &CrewSnapshot, member: &Value) -> Option<Seat> {
        if let Some("agent-disabled" | "agent-no-profile") = member["id"].as_str() {
            return None;
        }
        let row = |key: &str| crew.subscriptions.iter().find(|s| s["id"] == member[key]);
        let told = |sub: &Value| {
            let text = |key: &str| sub[key].as_str().unwrap_or_default().to_owned();
            SeatSubscription {
                id: text("id"),
                profile_id: text("profileId"),
                provider: text("provider"),
                owner_id: text("ownerId"),
            }
        };
        let own = row("subscriptionId")?;
        Some(Seat {
            name: member["name"].as_str()?.to_owned(),
            role: member["role"].as_str()?.to_owned(),
            machine_id: own["machineId"].as_str().map(str::to_owned),
            subscription: told(own),
            bound: row("boundSubscriptionId").map(told),
        })
    }

    const CREW: Facts = Facts {
        seat: Some(seat),
        crew_view: Some(crew_view),
        working_set: Some(working_set),
        ..Facts::NONE
    };

    pub fn all() -> Vec<(&'static str, Facts)> {
        vec![
            ("shared/crew", CREW),
            ("shared/testnet", PRIVATE),
            ("shared/settings", PRIVATE),
            ("shared/vault", PRIVATE),
            ("shared/membership", PRIVATE),
            ("shared/schedules", SCHEDULES),
            ("shared/control", CONTROL),
            ("shared/providers", PROVIDERS),
            ("shared/machines", MACHINES),
            ("shared/operations", OPERATIONS),
            ("shared/phones", PHONES),
            ("shared/port-probe", PORT_PROBE),
            ("session-probe", SESSION_PROBE),
        ]
    }
}

#[cfg(test)]
mod tests;
