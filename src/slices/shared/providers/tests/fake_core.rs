//! A stand-in for the core's answers, in their contract's shapes, and a data folder of a test's own.
use super::{core::Core, looks::Looks, signin::SignIns};
use app_platform::aicore::Refused;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, MutexGuard},
};

#[derive(Default)]
pub(super) struct Fake {
    /// What `client.status` answers of every program; without a word it is there.
    pub client: &'static str,
    /// Profile to whether its sign-in is saved.
    pub profiles: BTreeMap<String, bool>,
    /// What `profiles.list` tells besides of a profile's sign-in.
    pub whose: BTreeMap<String, Value>,
    /// What `subscription.status` answers, the attempt aside.
    pub status: Value,
    /// Agent and the profile it works on.
    pub agents: Vec<(&'static str, String)>,
    /// The window `subscription.api` says, when it says one.
    pub window: Option<u64>,
    pub models: Value,
    pub limits: Value,
    pub tokens: Value,
    /// Operation and the code it is refused with.
    pub refuse: Option<(&'static str, &'static str)>,
    pub asked: Vec<(&'static str, Value)>,
    attempts: u32,
    /// What a terminal is seen to do.
    pub frame: &'static str,
}

#[derive(Clone, Default)]
pub(super) struct Stand(Arc<Mutex<Fake>>);

impl Stand {
    pub fn set(&self) -> MutexGuard<'_, Fake> {
        self.0.lock().unwrap()
    }

    pub fn core(&self) -> Core {
        let stand = self.clone();
        Arc::new(move |op, body| {
            let answer = stand.answer(op, body);
            Box::pin(async move { answer })
        })
    }

    pub fn ops(&self) -> Vec<&'static str> {
        self.set().asked.iter().map(|(op, _)| *op).collect()
    }

    pub fn bodies(&self, op: &str) -> Vec<Value> {
        let asked = self.set();
        let of = asked.asked.iter().filter(|(o, _)| *o == op);
        of.map(|(_, body)| body.clone()).collect()
    }

    fn answer(&self, op: &'static str, body: Value) -> Result<Value, Refused> {
        let mut fake = self.set();
        fake.asked.push((op, body.clone()));
        let refused = |code: &str| Refused {
            code: code.into(),
            why: "the core's words".into(),
            retryable: false,
        };
        if let Some((_, code)) = fake.refuse.filter(|(o, _)| *o == op) {
            return Err(refused(code));
        }
        let id = body["subscription_ref"].as_str().unwrap_or_default().to_owned();
        Ok(match op {
            "profiles.list" => {
                let row = |(id, on): (&String, &bool)| {
                    let status = if *on { "connected" } else { "disconnected" };
                    let mut row = json!({"subscription_ref": id, "status": status});
                    for (field, value) in fake.whose.get(id).and_then(Value::as_object).into_iter().flatten() {
                        row[field] = value.clone();
                    }
                    row
                };
                json!({ "profiles": fake.profiles.iter().map(row).collect::<Vec<_>>() })
            }
            "profiles.add" => {
                if fake.profiles.contains_key(&id) {
                    return Err(refused("conflict"));
                }
                fake.profiles.insert(id, false);
                json!({})
            }
            "profiles.remove" => {
                fake.profiles.remove(&id).ok_or_else(|| refused("not_found"))?;
                json!({ "status": "removed" })
            }
            "subscription.logout" => {
                fake.profiles.insert(id, false);
                json!({ "status": "disconnected" })
            }
            "subscription.login" => {
                fake.attempts += 1;
                json!({ "attempt_id": format!("a{}", fake.attempts), "status": "waiting" })
            }
            "subscription.status" => {
                if fake.status["status"] == "connected" {
                    fake.profiles.insert(id, true);
                }
                fake.status.clone()
            }
            "subscription.api" => {
                fake.profiles.insert(id, true);
                let mut told = json!({ "status": "connected" });
                if let Some(window) = fake.window {
                    told["window"] = json!(window);
                }
                told
            }
            "subscription.input" => json!({ "status": "waiting", "submitted": true }),
            "subscription.cancel" => json!({ "status": "cancelled" }),
            "subscription.models" => fake.models.clone(),
            "subscription.limits" => fake.limits.clone(),
            "subscription.tokens" => fake.tokens.clone(),
            "client.status" => {
                let status = if fake.client.is_empty() { "ready" } else { fake.client };
                json!({ "program": body["program"], "version": "2.1.355", "status": status })
            }
            "client.update" => json!({ "program": body["program"], "status": "ready" }),
            "agent.list" => {
                let agents: Vec<_> = fake.agents.iter().map(|(a, _)| *a).collect();
                json!({ "agents": agents })
            }
            "agent.get" => {
                let of = fake.agents.iter().find(|(a, _)| body["agent_id"] == *a);
                json!({ "subscription_ref": of.map(|(_, p)| p) })
            }
            "terminal.stop" => json!({}),
            "terminal.inspect" => json!({ "state": fake.frame, "reason": "input_needed" }),
            "profiles.export" => json!({ "package": { "secret": "PACKAGE-SECRET" } }),
            "profiles.import" => {
                fake.profiles.insert(id, true);
                json!({ "status": "connected" })
            }
            other => return Err(refused(&format!("unknown_operation {other}"))),
        })
    }
}

pub(super) fn signins(stand: &Stand) -> SignIns {
    SignIns::new(Looks::new(stand.core()))
}

const ROOT: &str = "HORNHOOF_PROVIDERS_TEST_ROOT";

/// True in a process of this test alone, with a data folder of its own; in the first process, once that passed.
pub(super) fn alone() -> bool {
    if std::env::var_os(ROOT).is_some() {
        return true;
    }
    let temp = super::super::resources().temp("providers").unwrap();
    super::alone::clean_child(ROOT, temp.path(), &[]);
    false
}
