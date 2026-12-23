//! The orders for the phones of other machines, as this server takes them from phones (the contract without a ring): `take_order` at every look
//! of a poll of the machine, and the end of each told once by `finish_order`, again until phones takes it or the limit of the order is out.
use super::{
    directory::Directory,
    fleet::{self, Fleet, WireOrder},
    neighbour::Neighbour,
    protocol::valid_id,
};
use app_platform::work::Liveness;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// How soon an end that phones did not take is told again.
const TELL_AGAIN: Duration = Duration::from_millis(200);

/// What phones is to be told of an order that is over.
#[derive(Clone)]
pub struct Finished {
    order: String,
    status: Value,
    frame: Option<Vec<u8>>,
    /// What a command printed.
    output: Option<Value>,
    /// The end of the limit of the order: nothing of it is told after.
    until: Instant,
}

fn refused(code: &str) -> Value {
    json!({"refused": {"code": code}})
}

impl Fleet {
    /// What phones gave on `take_order`, made an order that is out to the machine from now; none when there is nothing to give. An order that
    /// cannot be given is over at once, with its word. The limit is counted from the moment phones was asked.
    pub fn hold_taken(
        &mut self,
        machine: &str,
        offer: &Value,
        asked_at: Instant,
    ) -> Option<WireOrder> {
        self.expire_taken(Instant::now());
        let id = offer["order"].as_str().filter(|id| !id.is_empty())?;
        // An id that is out already is left alone: its own end is still to be told.
        if self.taken.contains_key(id) || self.given.contains_key(id) {
            return None;
        }
        let limit = offer["limitMs"]
            .as_u64()
            .filter(|limit| (1..=fleet::PHONE_MOST_MS).contains(limit));
        let until = asked_at + Duration::from_millis(limit.unwrap_or(fleet::PHONE_MOST_MS));
        match self.order_of(machine, id, offer, limit) {
            Ok(order) => {
                if matches!(&order, WireOrder::Phone { verb, .. } if verb == "capture") {
                    self.frames.insert(id.to_owned(), Vec::new());
                }
                self.given.insert(id.to_owned(), order.clone());
                self.taken.insert(id.to_owned(), until);
                Some(order)
            }
            Err(code) => {
                self.finished.push(Finished {
                    order: id.to_owned(),
                    status: refused(code),
                    frame: None,
                    output: None,
                    until,
                });
                None
            }
        }
    }
    /// The order for the machine, or the word it is refused with.
    fn order_of(
        &self,
        machine: &str,
        id: &str,
        offer: &Value,
        limit: Option<u64>,
    ) -> std::result::Result<WireOrder, &'static str> {
        // phones has given it, so it is not known to be undone: a machine that was ended meanwhile is not given it.
        if self.liveness_of(machine) != Some(Liveness::Online) {
            return Err("timeout_delivered");
        }
        let limit_ms = limit.ok_or("invalid")?;
        let hardware_key = offer["hardwareKey"]
            .as_str()
            .filter(|key| valid_id(key))
            .ok_or("invalid")?;
        let verb = offer["verb"].as_str().ok_or("invalid")?;
        let (verb, args) =
            fleet::check_phone_order(&json!({ verb: offer["args"] })).ok_or("invalid")?;
        // A capture needs room for its picture, the most it may be.
        if verb == "capture" && (self.frames.len() + 1) * fleet::FRAME_MOST > fleet::FRAME_TOTAL {
            return Err("timeout");
        }
        let order = WireOrder::Phone {
            order: id.to_owned(),
            machine_id: machine.to_owned(),
            hardware_key: hardware_key.to_owned(),
            verb: verb.to_owned(),
            args,
            limit_ms,
        };
        // One that no answer could carry is told to phones at once: the machine would never get it.
        if fleet::go_together([&order]) == 0 {
            return Err("invalid");
        }
        Ok(order)
    }
    /// Nothing of a taken order is left; the end of its limit, when it was out.
    fn forget_taken(&mut self, order: &str) -> Option<Instant> {
        let until = self.taken.remove(order)?;
        self.given.remove(order);
        self.frames.remove(order);
        Some(until)
    }
    /// The orders whose time is out are forgotten with their pictures: phones counts the same limit and is told nothing.
    pub fn expire_taken(&mut self, now: Instant) {
        let over: Vec<String> = self
            .taken
            .iter()
            .filter(|(_, until)| **until <= now)
            .map(|(id, _)| id.clone())
            .collect();
        for id in over {
            self.forget_taken(&id);
        }
    }
    /// The answer of the machine ends an order that was taken: `done` (a capture with its whole picture), or refused with a word.
    pub fn finish_taken(&mut self, order: &str, status: &str, data: &Value) {
        let done = status == "done";
        let frame = self
            .frames
            .remove(order)
            .filter(|_| done && data.get("frame").is_some());
        let output = data.get("output").filter(|_| done).cloned();
        let Some(until) = self.forget_taken(order) else {
            return;
        };
        let status = if done {
            json!("done")
        } else {
            refused(data["code"].as_str().unwrap_or("timeout_delivered"))
        };
        self.finished.push(Finished {
            order: order.to_owned(),
            status,
            frame,
            output,
            until,
        });
    }
    /// The machine is ended: what was out on it may have been done.
    pub fn end_taken(&mut self, machine: &str) {
        let out: Vec<String> = self
            .taken
            .keys()
            .filter(|id| {
                self.given
                    .get(*id)
                    .is_some_and(|order| order.machine_id() == machine)
            })
            .cloned()
            .collect();
        for id in out {
            if let Some(until) = self.forget_taken(&id) {
                self.finished.push(Finished {
                    order: id,
                    status: refused("timeout_delivered"),
                    frame: None,
                    output: None,
                    until,
                });
            }
        }
    }
}

impl Directory {
    /// The next order phones has for this machine, out to it from now. phones is asked outside the lock of the book and off the threads of the
    /// runtime, and only for a machine that is online and not ended.
    pub(super) async fn take_phone_order(&self, machine: &str) -> Option<WireOrder> {
        if !matches!(self.fleet_liveness(machine), Ok(Some(Liveness::Online))) {
            return None;
        }
        let (neighbour, input) = (self.neighbour(), json!({"machine": machine}));
        let asked_at = Instant::now();
        let offer = tokio::task::spawn_blocking(move || neighbour("take_order", input))
            .await
            .ok()??;
        if offer.is_null() {
            return None;
        }
        let order = self
            .forget(|book| book.fleet.hold_taken(machine, &offer, asked_at))
            .flatten();
        self.report_finished();
        order
    }
    /// The order for a phone, when phones gave one, at the end of an answer to a poll; the queue gets back what it leaves no room for.
    pub(super) fn with_phone_order(&self, orders: &mut Vec<WireOrder>, phone: Option<WireOrder>) {
        if let Some(phone) = phone {
            self.forget(|book| book.fleet.make_room(orders, &phone));
            orders.push(phone);
        }
    }
    /// Tells phones every end that waits to be told, each on its own.
    pub(super) fn report_finished(&self) {
        let ends = self
            .forget(|book| std::mem::take(&mut book.fleet.finished))
            .unwrap_or_default();
        for end in ends {
            tokio::spawn(tell_end(self.neighbour(), end));
        }
    }
}

/// `finish_order`, again until phones answers exactly `{}` or the limit of the order is out.
async fn tell_end(neighbour: Neighbour, end: Finished) {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let mut input = json!({"order": end.order, "status": end.status});
    if let Some(output) = end.output {
        input["output"] = output;
    }
    if let Some(picture) = end.frame {
        input["frame"] = json!({"mime": "image/png", "base64": STANDARD.encode(picture)});
    }
    loop {
        let (asked, told) = (neighbour.clone(), input.clone());
        let answer = tokio::task::spawn_blocking(move || asked("finish_order", told)).await;
        if matches!(answer, Ok(Some(taken)) if taken == json!({}))
            || Instant::now() + TELL_AGAIN >= end.until
        {
            return;
        }
        tokio::time::sleep(TELL_AGAIN).await;
    }
}
