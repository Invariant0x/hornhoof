//! What the slices contribute to the platform, collected once by the build.
//! The platform never names a slice: it asks the catalog by public ID.
use crate::{
    documents::{CrewSnapshot, Rule},
    facts::{Facts, Policy, PortBody, PortRoute, PortSub, View},
    operations::Handler,
    storage::LegacyPath,
    work::InstructionCompiler,
};
use axum::http::Method;
use serde_json::Value;
use std::{collections::BTreeSet, sync::OnceLock};

/// Document rules, instruction compilers and operations of the slices in this build,
/// in discovery order (workspace/* before worlds/*).
pub struct Catalog {
    rules: Vec<(&'static str, Rule)>,
    compilers: Vec<(&'static str, InstructionCompiler)>,
    operations: Vec<(&'static str, Handler)>,
    facts: Vec<(&'static str, Facts)>,
    legacy_storage: Vec<(&'static str, &'static [LegacyPath])>,
}

impl Catalog {
    pub fn new(
        rules: Vec<(&'static str, Rule)>,
        compilers: Vec<(&'static str, InstructionCompiler)>,
        operations: Vec<(&'static str, Handler)>,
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
    pub fn with_facts(mut self, facts: Vec<(&'static str, Facts)>) -> Self {
        self.facts = facts;
        self
    }

    /// App-registered legacy on-disk paths allowed for specific existing slices.
    pub fn with_legacy_storage(
        mut self,
        legacy_storage: Vec<(&'static str, &'static [LegacyPath])>,
    ) -> Self {
        self.legacy_storage = legacy_storage;
        self
    }

    /// Legacy on-disk paths registered by the application for `owner`.
    pub fn legacy_storage(&self, owner: &str) -> &'static [LegacyPath] {
        self.legacy_storage
            .iter()
            .find(|(id, _)| *id == owner)
            .map(|(_, paths)| *paths)
            .unwrap_or(&[])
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

    pub fn crew_view(&self, view: &View) -> Option<CrewSnapshot> {
        self.facts
            .iter()
            .find_map(|(_, f)| f.crew_view.map(|f| f(view)))
            .flatten()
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

    pub fn operation_handler(&self, owner: &str) -> Option<Handler> {
        self.operations
            .iter()
            .find(|(id, _)| *id == owner)
            .map(|(_, handler)| *handler)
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

/// The catalog of this process. In the platform's own tests, which have no slices, it is empty.
pub fn get() -> &'static Catalog {
    #[cfg(test)]
    return CATALOG.get_or_init(|| {
        Catalog::new(Vec::new(), Vec::new(), Vec::new()).with_facts(test_facts::all())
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
        routes: &[("agent-chat", "/api/workspace/providers/chat")],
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
            "/api/workspace/machines/{machine}/providers/chat",
        )],
        ..Facts::NONE
    };
    const OPERATIONS: Facts = Facts {
        private: true,
        access: &[TEARDOWN, OWNER_LOCAL],
        routes: &[("operations-check", "/api/workspace/operations/check")],
        ..Facts::NONE
    };
    const PHONES: Facts = Facts {
        private: true,
        access: &[TEARDOWN, OWNER_LOCAL],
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
        let crew = view.get("workspace/crew")?;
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
            locale: locale(crew).or_else(|| view.get("workspace/settings").and_then(locale)),
        })
    }

    fn working_set(view: &View) -> Option<Value> {
        let crew = view.get("workspace/crew")?;
        Some(serde_json::json!({
            "members": rows(&crew["members"], &["id", "kind"]),
        }))
    }

    const CREW: Facts = Facts {
        crew_view: Some(crew_view),
        working_set: Some(working_set),
        ..Facts::NONE
    };

    pub fn all() -> Vec<(&'static str, Facts)> {
        vec![
            ("workspace/crew", CREW),
            ("workspace/testnet", PRIVATE),
            ("workspace/settings", PRIVATE),
            ("workspace/vault", PRIVATE),
            ("workspace/membership", PRIVATE),
            ("workspace/schedules", SCHEDULES),
            ("workspace/control", CONTROL),
            ("workspace/providers", PROVIDERS),
            ("workspace/machines", MACHINES),
            ("workspace/operations", OPERATIONS),
            ("workspace/phones", PHONES),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::access::Principal;
    use serde_json::{Value, json};

    fn rule(
        _: &Principal,
        _: &Value,
        next: Value,
    ) -> Result<crate::documents::Change, &'static str> {
        Ok(crate::documents::Change::set(next))
    }
    fn first(_: &Value, _: &str) -> Result<String, &'static str> {
        Ok("first".into())
    }
    fn second(_: &Value, _: &str) -> Result<String, &'static str> {
        Ok("second".into())
    }
    fn echo(
        _: &Principal,
        op: &str,
        input: Value,
    ) -> Result<Value, crate::operations::OperationError> {
        Ok(json!({ "op": op, "input": input }))
    }

    #[test]
    fn answers_by_public_id_and_keeps_discovery_order() {
        let catalog = Catalog::new(
            vec![("workspace/a", rule)],
            vec![("workspace/a", first), ("worlds/ship/b", second)],
            vec![("workspace/a", echo)],
        );
        assert_eq!(
            catalog.document_rule("workspace/a").unwrap().0,
            "workspace/a"
        );
        assert!(catalog.document_rule("workspace/missing").is_none());
        assert!(catalog.instruction_compiler("worlds/ship/b").is_some());
        let order: Vec<_> = catalog
            .instruction_compilers()
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        assert_eq!(order, ["workspace/a", "worlds/ship/b"]);
        assert!(catalog.operation_handler("workspace/a").is_some());
        assert!(catalog.operation_handler("workspace/b").is_none());
    }
}
