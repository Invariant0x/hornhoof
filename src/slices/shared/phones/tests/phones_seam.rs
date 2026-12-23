//! The machines of the project as a test sets them: what a scene says of them it tells the slice (`fleet_state`), and,
//! as a machine does, it takes the orders put up for them and says what became of each; every order taken is recorded.
//! Every id, key and name here is made up.
use super::fleet::{Reported, Standing};
use super::joint::at_once;
use super::machines::Linked;
use super::*;
use serde_json::Value;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

/// The one kind of thing a scene records.
pub(super) const ORDERED: &str = "ordered";
/// One order, as the machine that took it saw it.
#[derive(Clone, Debug)]
pub(super) struct Seen {
    pub op: String,
    pub input: Value,
}
struct Mach {
    id: String,
    owner: Option<String>,
    state: &'static str,
    reports: Option<Vec<Reported>>,
}
#[derive(Default)]
struct Inner {
    machines: Vec<Mach>,
    /// What becomes of the orders, `done` when nothing is said.
    answer: Option<Value>,
    calls: Vec<Seen>,
    holds: bool,
    /// Who is told of the machines, and the number of the last telling.
    told: Vec<Linked>,
    seq: u64,
}
impl Inner {
    fn tell(&mut self) {
        self.seq += 1;
        let machines: Vec<Value> = self.machines.iter().map(entry).collect();
        let snapshot = json!({"seq": self.seq, "machines": machines});
        for linked in &self.told {
            linked.told(snapshot.clone()).unwrap();
        }
    }
}
fn entry(m: &Mach) -> Value {
    let phones = m
        .reports
        .as_ref()
        .map(|p| p.iter().map(wire).collect::<Vec<_>>());
    json!({"id": m.id, "owner": m.owner, "state": m.state, "phones": phones})
}
#[derive(Default)]
pub(super) struct Scene {
    inner: Mutex<Inner>,
}
fn wire(phone: &Reported) -> Value {
    let status = match phone.standing {
        Standing::Device => "device",
        Standing::Unauthorized => "unauthorized",
        Standing::Offline => "offline",
        Standing::Unpaired => "unpaired",
    };
    json!({
        "hardwareKey": phone.hardware_key,
        "model": phone.model,
        "transport": phone.transport.name(),
        "status": status,
    })
}
impl Scene {
    pub(super) fn new() -> Arc<Self> {
        Arc::default()
    }
    /// The machines as the slice holds them; it is told of them now and at every change.
    pub(super) fn linked(&self) -> Linked {
        let linked = Linked::default();
        let mut inner = self.inner.lock().unwrap();
        inner.told.push(linked.clone());
        inner.tell();
        linked
    }
    /// From now on takes the orders of the bridge and finishes them as its machines do, until the test is over.
    pub(super) fn serve(self: &Arc<Self>, bridge: &Bridge) {
        let (scene, bridge) = (self.clone(), bridge.clone());
        tokio::spawn(async move {
            loop {
                scene.work(&bridge);
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        });
    }
    /// The machines take no order by themselves from now on: the test does.
    pub(super) fn hold(&self) {
        self.inner.lock().unwrap().holds = true;
    }
    fn work(&self, bridge: &Bridge) {
        let machines: Vec<String> = {
            let inner = self.inner.lock().unwrap();
            let serving = inner.machines.iter().filter(|_| !inner.holds);
            serving.map(|m| m.id.clone()).collect()
        };
        for machine in machines {
            let asked = json!({ "machine": machine });
            let taken = at_once(bridge, "take_order", asked).unwrap();
            if taken.is_null() {
                continue;
            }
            let verb = taken["verb"].as_str().unwrap();
            let order = json!({ verb: taken["args"] });
            let (key, limit) = (&taken["hardwareKey"], &taken["limitMs"]);
            let input =
                json!({"machine": machine, "hardwareKey": key, "order": order, "limitMs": limit});
            let mut inner = self.inner.lock().unwrap();
            let done = json!({"status": "done"});
            let mut word = inner.answer.clone().unwrap_or(done);
            word["order"] = taken["order"].clone();
            inner.calls.push(Seen {
                op: ORDERED.into(),
                input,
            });
            drop(inner);
            at_once(bridge, "finish_order", word).unwrap();
        }
    }
    fn change(&self, id: &str, how: impl FnOnce(&mut Mach)) {
        let mut inner = self.inner.lock().unwrap();
        if !inner.machines.iter().any(|m| m.id == id) {
            let (state, reports, owner) = ("online", None, None);
            inner.machines.push(Mach {
                id: id.into(),
                owner,
                state,
                reports,
            });
        }
        how(inner.machines.iter_mut().find(|m| m.id == id).unwrap());
        inner.tell();
    }
    pub(super) fn machine(&self, id: &str, state: &'static str, owner: Option<&str>) {
        self.change(id, |m| {
            m.state = state;
            m.owner = owner.map(str::to_owned);
        });
    }
    /// What the machine reports: `None` nothing at all, `Some` its phones (maybe none).
    pub(super) fn reports(&self, id: &str, phones: Option<Vec<Reported>>) {
        self.change(id, |m| m.reports = phones);
    }
    /// What becomes of the orders taken from now on.
    pub(super) fn orders_say(&self, answer: Value) {
        self.inner.lock().unwrap().answer = Some(answer);
    }
    pub(super) fn calls(&self) -> Vec<Seen> {
        self.inner.lock().unwrap().calls.clone()
    }
    pub(super) fn count(&self, op: &str) -> usize {
        self.calls().iter().filter(|c| c.op == op).count()
    }
    pub(super) fn clear(&self) {
        self.inner.lock().unwrap().calls.clear();
    }
}
