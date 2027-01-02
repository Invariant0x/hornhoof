//! A ship of three agents for the tests: one here, one at another computer, one without a subscription. The core, the
//! subscription and the other computer are stand-ins that keep what they were asked.
use super::super::ensure_catalog;
use super::ways::Ways;
use app_platform::{aicore::Refused, documents::CrewSnapshot};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

pub(super) const FAR: &str = "far";

pub(super) fn computer() -> String {
    "a".repeat(64)
}

pub(super) fn crew() -> CrewSnapshot {
    let agent = |id: &str, subscription: &str| {
        json!({ "id": id, "name": "Mira", "role": "Pilot", "kind": "agent", "subscriptionId": subscription,
            "model": "opus", "effort": "high" })
    };
    let subscription = |id: &str, machine: Value| {
        json!({ "id": id, "profileId": format!("profile-{id}"), "provider": "Claude", "ownerId": "owner",
            "enabled": true, "machineId": machine, "cap": 80 })
    };
    CrewSnapshot {
        members: vec![
            agent("mira", "own"),
            agent(FAR, "there"),
            agent("idle", "none"),
            json!({ "id": "owner", "name": "Captain", "role": "Captain", "kind": "human" }),
        ],
        subscriptions: vec![
            subscription("own", json!("local")),
            subscription("there", json!(computer())),
        ],
        locale: None,
    }
}

/// `place` of a computer: what it was asked comes back, so a test sees what decided it.
pub(super) fn place(asked: &Value) -> Value {
    json!({
        "program": "claude", "subscription": asked["profile"], "model": asked["model"], "effort": asked["effort"],
    })
}

/// The core: what it has of its agents and terminals, and what it was asked.
#[derive(Default)]
pub(super) struct Core {
    pub agents: HashMap<String, Value>,
    pub frames: HashMap<String, Value>,
    pub asked: Vec<(String, Value)>,
    /// What the named operation is refused with.
    pub refusing: HashMap<&'static str, &'static str>,
    /// The first screen of a mirror, in base64.
    pub screen: String,
}

fn asleep() -> Value {
    json!({ "session_id": null, "state": "sleeping", "program": null, "reason": null })
}

impl Core {
    pub(super) fn ask(&mut self, op: &str, body: Value) -> Result<Value, Refused> {
        self.asked.push((op.to_owned(), body.clone()));
        if let Some(code) = self.refusing.get(op) {
            return Err(Refused {
                code: (*code).to_owned(),
                why: "no".to_owned(),
                retryable: *code == "busy",
            });
        }
        let agent = body["agent_id"].as_str().unwrap_or_default().to_owned();
        let frame = self.frames.entry(agent.clone()).or_insert_with(asleep);
        Ok(match op {
            "agent.get" => match self.agents.get(&agent) {
                Some(have) => have.clone(),
                None => {
                    return Err(Refused {
                        code: "not_found".into(),
                        why: "no".into(),
                        retryable: false,
                    });
                }
            },
            "agent.ensure" => {
                self.agents.insert(agent, body);
                json!({ "status": "ensured" })
            }
            "agent.declare" => json!({ "program": "claude" }),
            "terminal.inspect" => frame.clone(),
            "terminal.sleep" | "terminal.stop" => {
                // The core puts only a ready client to sleep.
                if op == "terminal.sleep" && frame["state"] != "ready" {
                    return Err(Refused {
                        code: "not_ready".into(),
                        why: "no".into(),
                        retryable: false,
                    });
                }
                frame["session_id"] = Value::Null;
                frame["state"] = json!("sleeping");
                frame.clone()
            }
            "workspace.write" => {
                json!({ "path": format!("imports/x/{}", body["name"].as_str().unwrap()) })
            }
            "workspace.read" => json!({ "path": body["path"], "data_base64": "aGk=" }),
            "terminal.open" => {
                let program = self.agents.get(&agent).map(|a| a["program"].clone());
                *frame = json!({ "session_id": "p1", "state": "starting", "program": program, "reason": null });
                frame.clone()
            }
            "terminal.watch" => {
                let mut said = frame.clone();
                said["watch_id"] = json!("w1");
                said["seq"] = json!(0);
                said["reset"] = json!(true);
                said["data_base64"] = json!(self.screen);
                said
            }
            _ => json!({}),
        })
    }

    /// The bodies of the requests of one operation.
    pub(super) fn of(&self, op: &str) -> Vec<Value> {
        let of = self.asked.iter().filter(|(asked, _)| asked == op);
        of.map(|(_, body)| body.clone()).collect()
    }
}

/// The ship with `crew` and its core.
pub(super) struct Ship {
    pub ways: Ways,
    pub core: Arc<Mutex<Core>>,
    pub followed: Arc<Mutex<Vec<String>>>,
}

fn ways(core: &Arc<Mutex<Core>>, followed: &Arc<Mutex<Vec<String>>>) -> Ways {
    let (core, followed) = (core.clone(), followed.clone());
    Ways {
        crew: Box::new(|| None),
        time_zone: Box::new(|| Some("America/Sao_Paulo".into())),
        place: Box::new(|_, asked| Ok(place(&asked))),
        env: Box::new(|_| json!({})),
        core: Box::new(move |op, body| core.lock().unwrap().ask(op, body)),
        follow: Box::new(move |agent| followed.lock().unwrap().push(agent.to_owned())),
        tools: Box::new(|_| {
            vec![json!({ "name": "say", "description": "Says.", "inputSchema": { "type": "object" } })]
        }),
        published: Mutex::default(),
        declaring: Mutex::default(),
        standing: Box::new(|_| None),
        lookers: Default::default(),
        carry: Box::new(|_, _, _| None),
    }
}

pub(super) fn ship(crew: CrewSnapshot) -> Ship {
    ensure_catalog();
    let core = Arc::new(Mutex::new(Core::default()));
    let followed = Arc::new(Mutex::new(Vec::new()));
    let snapshot = move || {
        let locale = crew.locale.clone();
        CrewSnapshot {
            members: crew.members.clone(),
            subscriptions: crew.subscriptions.clone(),
            locale,
        }
    };
    let mut ways = ways(&core, &followed);
    ways.crew = Box::new(move || Some((snapshot(), Some("mira".into()))));
    Ship {
        ways,
        core,
        followed,
    }
}
