//! A stand-in for the rest of the ship: its crew, its departments, the files of its talks and the core.

use super::{
    chat::{Ask, Chat, Draft},
    log::Letter,
    ship::{Said, Ship},
};
use app_core::{access::Principal, exclusion::is_excluded};
use base64::{Engine, engine::general_purpose::STANDARD};
use app_platform::{
    aicore::{Refused, Standing},
    documents::{CrewSnapshot, crew_principal},
    errors::Refusal,
    operations::OperationError,
    storage::{DEFAULT_QUOTA_BYTES, SliceStore, Store, StoreError},
};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    future::Future,
    path::PathBuf,
    sync::{Arc, Mutex},
};

pub const FILE: &str = "0123456789abcdef0123456789abcdef";

pub struct Stand {
    pub dir: PathBuf,
    pub crew: Mutex<Value>,
    pub media: Mutex<Vec<(String, Value)>>,
    /// The bytes of every file that the ship still has; `GONE` is one it does not.
    pub bytes: Mutex<Vec<u8>>,
    pub file_name: Mutex<Option<&'static str>>,
    /// The computers that are heard, and the agents each core lists; this one is "".
    pub computers: Mutex<Vec<String>>,
    pub lists: Mutex<HashMap<String, Vec<&'static str>>>,
    /// How the agent stands at the core of a computer that is asked by name.
    pub frames: Mutex<HashMap<String, &'static str>>,
    /// What the core was asked.
    pub asked: Mutex<Vec<(&'static str, Value)>>,
    /// The code with which the core refuses an operation, or all about one letter.
    pub refuses: Mutex<HashMap<&'static str, &'static str>>,
    /// What the core knows of a letter it has, by its id.
    pub statuses: Mutex<HashMap<String, &'static str>>,
    /// The refusals that come once.
    pub once: Mutex<HashMap<&'static str, &'static str>>,
    /// The agents whose terminal was stopped, the alarms the core keeps and the bytes it has of each upload.
    pub stopped: Mutex<HashSet<String>>,
    pub alarms: Mutex<Vec<&'static str>>,
    pub uploads: Mutex<HashMap<String, u64>>,
    /// What shared/message-media says of the words of a file.
    pub heard: Mutex<Value>,
    /// The code with which shared/message-media fails to carry a file.
    pub carries: Mutex<bool>,
    pub standing: Mutex<HashMap<String, Standing>>,
    /// What `declare` answers.
    pub declared: Mutex<Value>,
}

pub const GONE: &str = "ffffffffffffffffffffffffffffffff";

impl Ship for Arc<Stand> {
    fn store(&self) -> Result<SliceStore, StoreError> {
        Store::new(self.dir.clone(), DEFAULT_QUOTA_BYTES).for_slice("shared/inbox")
    }

    fn crew(&self) -> Option<(CrewSnapshot, Option<String>, Value)> {
        let crew = self.crew.lock().unwrap();
        let list = |key: &str| crew[key].as_array().unwrap().clone();
        let record = CrewSnapshot {
            members: list("members"),
            subscriptions: list("subscriptions"),
            locale: crew["locale"].as_str().map(str::to_owned),
        };
        Some((record, Some("anna".into()), crew["departments"].clone()))
    }

    /// Takes every file but one that the ship does not have, for everybody but one who is off the crew.
    fn media(&self, who: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
        let mut asked = input.clone();
        asked["who"] = who.id.clone().into();
        self.media.lock().unwrap().push((op.to_owned(), asked));
        if op == "carry" && !*self.carries.lock().unwrap() {
            return Err(OperationError::Internal);
        }
        let lost = input["files"][0]["size"] == 404 || input["file"] == "lost.pdf";
        Ok(match op {
            "carry" if input["id"] == GONE => {
                json!({ "outcome": "refused", "reason": "media_not_found" })
            }
            "carry" => {
                let data = STANDARD.encode(&*self.bytes.lock().unwrap());
                let mut carried = json!({ "outcome": "carried", "type": "application/pdf", "data": data });
                if let Some(name) = *self.file_name.lock().unwrap() {
                    carried["name"] = name.into();
                }
                carried
            }
            "words" => self.heard.lock().unwrap().clone(),
            "keep" => json!({ "id": FILE }),
            _ if lost => json!({ "outcome": "refused", "reason": "media_not_found" }),
            "attach" if input["recipient"].as_str().is_some_and(is_excluded) => {
                json!({ "outcome": "refused", "reason": "invalid_thread" })
            }
            "attach" => json!({ "outcome": "attached", "taken": [input["files"][0]["id"]] }),
            "hand" => {
                json!({ "outcome": "handed", "id": FILE, "size": 7, "type": "application/pdf", "name": input["file"] })
            }
            _ => json!({ "outcome": "done" }),
        })
    }

    fn declare(&self, _: &str) -> Value {
        self.declared.lock().unwrap().clone()
    }

    fn core(&self, op: &'static str, body: Value) -> Said {
        let answer = self.core_answers(op, &body);
        self.asked.lock().unwrap().push((op, body));
        let answer = answer.map_err(|code| Refused {
            code: code.into(),
            why: String::new(),
            retryable: code == "away" || code == "busy",
        });
        Box::pin(std::future::ready(answer))
    }

    fn computers(&self) -> Vec<String> {
        self.computers.lock().unwrap().clone()
    }

    /// Asked as the core is, with the computer noted beside what was asked.
    fn core_at(&self, computer: Option<String>, op: &'static str, mut body: Value) -> Said {
        let at = computer.unwrap_or_default();
        if op == "agent.list" {
            let listed = self.lists.lock().unwrap().get(&at).cloned().unwrap_or_default();
            return Box::pin(std::future::ready(Ok(json!({ "agents": listed }))));
        }
        if op == "terminal.inspect" {
            let state = self.frames.lock().unwrap().get(&at).copied();
            return Box::pin(std::future::ready(Ok(json!({ "state": state }))));
        }
        body["at"] = at.into();
        self.core(op, body)
    }

    fn follow(&self, agent: &str) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send>> {
        self.asked.lock().unwrap().push(("follow", json!({ "agent_id": agent })));
        Box::pin(std::future::ready(()))
    }

    fn standing(&self, agent: &str) -> Option<Standing> {
        self.standing.lock().unwrap().get(agent).cloned()
    }
}

impl Stand {
    /// What the core would say: it refuses what the real one refuses.
    fn core_answers(&self, op: &'static str, body: &Value) -> Result<Value, &'static str> {
        let id = body["delivery_id"].as_str().unwrap_or_default().to_owned();
        let agent = body["agent_id"].as_str().unwrap_or_default().to_owned();
        if let Some(code) = self.once.lock().unwrap().remove(op) {
            return Err(code);
        }
        let refuses = self.refuses.lock().unwrap();
        let refused = refuses.get(op).or_else(|| refuses.get(id.as_str())).copied();
        drop(refuses);
        // A letter the core takes, or has already, it knows from then on.
        if op == "delivery.submit" && refused.is_none_or(|code| code == "conflict") {
            self.statuses.lock().unwrap().entry(id.clone()).or_insert("queued");
        }
        if let Some(code) = refused {
            return Err(code);
        }
        let status = self.statuses.lock().unwrap().get(&id).copied();
        Ok(match op {
            "delivery.status" => json!({ "status": status.ok_or("not_found")? }),
            // What the core has begun to type stays.
            "delivery.cancel" if matches!(status, Some("uncertain" | "written")) => {
                return Err("conflict");
            }
            "delivery.upload" => {
                let id = body["upload_id"].as_str().unwrap_or_default().to_owned();
                let size = body["size"].as_u64().unwrap_or_default();
                let part = STANDARD.decode(body["data_b64"].as_str().unwrap_or_default());
                let part = part.map_err(|_| "invalid_request")?.len() as u64;
                let offset = body["offset"].as_u64().unwrap_or_default();
                let mut uploads = self.uploads.lock().unwrap();
                let got = uploads.get(&id).copied().unwrap_or(0);
                if offset > got {
                    return Err("conflict");
                }
                uploads.insert(id, got.max(offset + part));
                json!({ "status": if offset + part == size { "complete" } else { "uploading" } })
            }
            "terminal.stop" => {
                self.stopped.lock().unwrap().insert(agent);
                json!({})
            }
            "agent.get" => json!({ "revision": 3 }),
            "memory.reset" if !self.stopped.lock().unwrap().contains(&agent) => return Err("busy"),
            "memory.reset" if body["revision"] != 3 => return Err("conflict"),
            "intent.list" => {
                let alarms = self.alarms.lock().unwrap();
                let items: Vec<Value> = alarms.iter().map(|id| json!({ "intent_id": id })).collect();
                json!({ "items": items })
            }
            "intent.cancel" => {
                self.alarms.lock().unwrap().retain(|id| body["intent_id"] != *id);
                json!({})
            }
            _ => json!({ "status": status }),
        })
    }
}

pub struct Rig {
    pub ship: Arc<Stand>,
    pub chat: Arc<Chat>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        app_platform::storage::disk_takes(&self.ship.dir, true);
        let _ = std::fs::remove_dir_all(&self.ship.dir);
    }
}

/// Anna and Carl work on a subscription of the captain, Bob on one of Boris. Vera is in the department of Bob.
pub fn rig(name: &str) -> Rig {
    super::super::ensure_catalog();
    let dir = format!("hornhoof-chat-{name}-{}", std::process::id());
    let dir = std::env::temp_dir().join(dir);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let agent = |id: &str, name: &str, on: &str| json!({ "id": id, "name": name, "role": "Pilot", "kind": "agent", "subscriptionId": on });
    let human = |id: &str, name: &str| json!({ "id": id, "name": name, "kind": "human" });
    let crew = json!({
        "members": [
            human("captain", "Ivan"), human("boris", "Boris"), human("vera", "Vera"),
            agent("anna", "Anna", "s1"), agent("carl", "Carl", "s1"), agent("bob", "Bob", "s2"),
        ],
        "subscriptions": [
            { "id": "s1", "profileId": "p1", "provider": "Claude", "ownerId": "captain", "enabled": true },
            { "id": "s2", "profileId": "p2", "provider": "Claude", "ownerId": "boris", "enabled": true },
        ],
        "departments": [
            { "id": "dept-1", "name": "Sales", "agentIds": ["bob", "carl"], "personIds": ["vera"] },
        ],
    });
    let ship = Arc::new(Stand {
        dir,
        crew: Mutex::new(crew),
        media: Mutex::default(),
        computers: Mutex::default(),
        lists: Mutex::default(),
        frames: Mutex::default(),
        bytes: Mutex::new(b"%PDF".to_vec()),
        file_name: Mutex::default(),
        asked: Mutex::default(),
        refuses: Mutex::default(),
        statuses: Mutex::default(),
        once: Mutex::default(),
        stopped: Mutex::default(),
        alarms: Mutex::default(),
        uploads: Mutex::default(),
        heard: Mutex::new(json!({ "text": null, "hearing": false })),
        carries: Mutex::new(true),
        standing: Mutex::default(),
        declared: Mutex::new(json!({})),
    });
    Rig {
        chat: Arc::new(Chat::new(Box::new(ship.clone()))),
        ship,
    }
}

pub fn person(id: &str) -> Principal {
    Principal {
        id: id.into(),
        name: format!("{id} by sign-in"),
        email: String::new(),
        owner: id == "captain",
    }
}

/// The set of those off the crew is one for every test side by side: a test that sets it holds this.
pub static OFF_THE_CREW: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub fn agent(id: &str) -> Principal {
    crew_principal(id, id)
}

/// The code of a refusal.
pub fn code<T>(answer: Result<T, Refusal>) -> String {
    let Err((_, said)) = answer else {
        panic!("it was not refused");
    };
    said["code"].as_str().unwrap().to_owned()
}

impl Rig {
    /// What the core was asked since the last look.
    pub fn asked(&self) -> Vec<(&'static str, Value)> {
        std::mem::take(&mut *self.ship.asked.lock().unwrap())
    }

    /// The ids of the letters handed to the core since the last look.
    pub fn submitted(&self) -> Vec<String> {
        let asked = self.asked().into_iter();
        let letters = asked.filter(|(op, _)| *op == "delivery.submit");
        letters
            .map(|(_, body)| body["delivery_id"].as_str().unwrap().to_owned())
            .collect()
    }

    pub fn stands(&self, agent: &str, state: &str, reason: Option<&str>, since: u64) {
        let standing = Standing {
            state: state.into(),
            reason: reason.map(str::to_owned),
            since,
            session: None,
        };
        self.ship.standing.lock().unwrap().insert(agent.into(), standing);
    }

    /// The same ship after its server was started anew.
    pub fn restart(&mut self) {
        self.chat = Arc::new(Chat::new(Box::new(self.ship.clone())));
    }

    pub fn send(&self, who: &Principal, to: &str, text: &str) -> Result<Letter, Refusal> {
        self.send_as(who, to, text, None)
    }

    pub fn send_as(
        &self,
        who: &Principal,
        to: &str,
        text: &str,
        id: Option<&str>,
    ) -> Result<Letter, Refusal> {
        let draft = Draft {
            id: id.map(str::to_owned),
            to: to.split(' ').map(str::to_owned).collect(),
            text: text.into(),
            ..Draft::default()
        };
        self.chat.send(who, draft)
    }

    pub fn page(&self, who: &Principal, ask: Ask) -> (Vec<Letter>, bool) {
        self.chat.letters(who, &ask, 1_000_000).unwrap()
    }

    /// The words of a talk, or of all somebody may see.
    pub fn words(&self, who: &Principal, with: Option<&str>) -> Vec<String> {
        let ask = Ask {
            with: with.map(str::to_owned),
            ..Ask::default()
        };
        self.page(who, ask)
            .0
            .into_iter()
            .map(|letter| letter.text)
            .collect()
    }
}
