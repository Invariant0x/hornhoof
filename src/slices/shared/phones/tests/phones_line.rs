//! Support of the queue tests: one phone of the owner and the agents that work on a task and want it, and what an
//! action does to the phone so that the stand-in adb notes it. Every serial and name here is made up.
use super::phones_rig::*;
use super::queue::{Agent, Queue, Reason, Receipt, Status};
use super::registry;
use super::work::{Machine, Turn};
use super::*;

pub(super) struct Line {
    pub(super) rig: Rig,
    pub(super) queue: Queue,
    pub(super) phone: String,
}
/// One phone of the owner, on this computer, lent; a task `task-1` that belongs to nobody in particular.
pub(super) fn line() -> Line {
    let rig = rig();
    rig.facts.task("task-1", &[]);
    let queue = rig.queue(registry::LOCAL);
    let phone = queue
        .registry
        .register(
            &principal("captain", true),
            found_first("USBPHONE01"),
            "Kitchen phone",
        )
        .unwrap()
        .id;
    Line { rig, queue, phone }
}
impl Line {
    /// An agent of this project whose turn runs on `task-1`.
    pub(super) fn works(&self, id: &str) -> Agent {
        self.rig
            .facts
            .run(id, &format!("turn-{id}"), Some("task-1"));
        agent(id, registry::LOCAL, true)
    }
    pub(super) fn take(&self, me: &Agent) -> Receipt {
        self.queue.acquire(me, &self.phone, None).unwrap()
    }
    pub(super) fn seen(&self, me: &Agent, held: &Receipt) -> Receipt {
        self.queue.session(me, &held.id).unwrap()
    }
    pub(super) fn turn_ends(&self, id: &str, how: Turn) {
        self.rig.facts.end(id, &format!("turn-{id}"), how);
    }
    pub(super) fn waiting(&self) -> usize {
        self.queue.registry.holds.waiting(&self.phone)
    }
    pub(super) fn held(&self) -> bool {
        self.queue.registry.holds.held(&self.phone)
    }
}
/// What an action does to the phone, so that adb notes it: it asks adb for a picture, a tap or a text.
pub(super) async fn reach(line: &Line, me: &Agent, id: &str, what: &str) -> Result<String> {
    let adb = line.rig.stand.adb();
    let what = what.to_owned();
    line.queue
        .act(me, id, move |_| async move {
            match what.as_str() {
                "capture" => adb.image(7).await.map(|_| String::new()),
                "tap" => adb.shell(7, "input tap 1 1", &[]).await,
                _ => adb.shell(7, "input text hello", &[]).await,
            }
        })
        .await
}
pub(super) fn state(r: &Receipt) -> (Status, usize, Option<Reason>) {
    (r.status, r.position, r.reason)
}

/// Two phones of the project, each on a machine of its own; `a1` holds the first, `a2` waits for it.
pub(super) fn on_machines() -> (Line, String) {
    let rig = rig();
    rig.facts.task("task-1", &[]);
    rig.facts.machine("m1", Machine::Online);
    rig.facts.machine("m2", Machine::Online);
    let queue = rig.queue(registry::LOCAL);
    let owner = principal("captain", true);
    let first = queue
        .registry
        .register(&owner, found_on("m1", "USBPHONE01"), "First")
        .unwrap()
        .id;
    let second = queue
        .registry
        .register(&owner, found_second("m2", "192.0.2.7:5555"), "Second")
        .unwrap()
        .id;
    (
        Line {
            rig,
            queue,
            phone: first,
        },
        second,
    )
}
