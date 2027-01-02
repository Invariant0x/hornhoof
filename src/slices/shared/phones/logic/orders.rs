//! The orders to phones of other machines (contract v2, part 3). An order is put up in memory; the machine takes it
//! (`take_order`, which never waits) and says what became of it (`finish_order`). Who asked waits for that word. Taking
//! and running out of time go under one lock, so it is known whether anything went: not taken is `timeout`, taken and
//! no word is `outcome_unknown`, and nothing is tried again.
use super::{
    Error, Result,
    driver::DEADLINE,
    fleet::{Guard, Order, Sight, Standing},
    machines::{FRAME_MOST, ORDER_MAX_MS},
    pairing,
    presence::Problem,
    session::Bridge,
};
use app_platform::operations::OperationError;
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use rand_core::{OsRng, RngCore};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};
use tokio::sync::oneshot;

struct Waiting {
    id: String,
    machine: String,
    key: String,
    order: Order,
    until: Instant,
    /// What must still hold when it is given out.
    guard: Guard,
    taken: bool,
    reply: oneshot::Sender<Result<Vec<u8>>>,
}
#[derive(Clone, Default)]
pub(super) struct Orders(Arc<Mutex<Vec<Waiting>>>);
/// Takes the order away when nobody waits for it any more, however the waiting ended.
struct Withdraw<'a>(&'a Orders, &'a str);
impl Drop for Withdraw<'_> {
    fn drop(&mut self) {
        self.0.remove(self.1);
    }
}

impl Orders {
    fn list(&self) -> MutexGuard<'_, Vec<Waiting>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn remove(&self, id: &str) -> Option<Waiting> {
        let mut list = self.list();
        let at = list.iter().position(|w| w.id == id)?;
        Some(list.remove(at))
    }
    /// Puts the order up for its machine and waits for what becomes of it, at most as long as the caller still waits.
    pub async fn ask(
        &self,
        machine: &str,
        key: &str,
        order: Order,
        guard: Guard,
    ) -> Result<Vec<u8>> {
        // The caller has no patience left: nothing is put up.
        let limit = limit_ms().ok_or(Error::Timeout)?;
        let until = Instant::now() + Duration::from_millis(limit);
        let mut random = [0_u8; 16];
        OsRng.fill_bytes(&mut random);
        let id = URL_SAFE_NO_PAD.encode(random);
        let (reply, mut answer) = oneshot::channel();
        self.list().push(Waiting {
            id: id.clone(),
            machine: machine.to_owned(),
            key: key.to_owned(),
            order,
            until,
            guard,
            taken: false,
            reply,
        });
        app_platform::bells::PHONE_ORDER.send_replace(());
        let _withdraw = Withdraw(self, &id);
        if let Ok(said) = tokio::time::timeout_at(until.into(), &mut answer).await {
            return said.unwrap_or(Err(Error::Unavailable));
        }
        match self.remove(&id) {
            Some(w) if w.taken => Err(Error::Delivered),
            Some(_) => Err(Error::Timeout),
            // Answered at this very moment: the word was sent under the lock that took the order out.
            None => answer.try_recv().unwrap_or(Err(Error::Delivered)),
        }
    }
    /// The oldest order of this machine that may still be given, once. One that no longer may go (`may`, its guard) is
    /// answered to who asked and not given.
    fn take(&self, machine: &str, may: impl Fn(&str) -> Result<()>) -> Value {
        let mut list = self.list();
        while let Some(at) = list.iter().position(|w| !w.taken && w.machine == machine) {
            let w = &list[at];
            let left = w.until.saturating_duration_since(Instant::now());
            let left = u64::try_from(left.as_millis()).unwrap_or(ORDER_MAX_MS);
            let held = may(&w.key).and_then(|()| (w.guard)());
            let held = held.and_then(|()| (left > 0).then_some(()).ok_or(Error::Timeout));
            if let Err(why) = held {
                let _ = list.remove(at).reply.send(Err(why));
                continue;
            }
            let (verb, args) = wire(&w.order);
            let limit = left.min(ORDER_MAX_MS);
            let given = json!({"order": w.id, "hardwareKey": w.key, "verb": verb, "args": args, "limitMs": limit});
            list[at].taken = true;
            return given;
        }
        Value::Null
    }
    /// What became of an order that was taken; a late, repeated or unknown word changes nothing.
    fn finish(&self, id: &str, said: Result<Vec<u8>>) {
        let mut list = self.list();
        if let Some(at) = list.iter().position(|w| w.taken && w.id == id) {
            let _ = list.remove(at).reply.send(said);
        }
    }
    /// How many orders are put up and not yet taken (for a test).
    #[cfg(test)]
    pub fn waiting(&self) -> usize {
        self.list().iter().filter(|w| !w.taken).count()
    }
}
/// The order as the machines take it: the verb and its arguments.
fn wire(order: &Order) -> (String, Value) {
    let said = order.as_object().and_then(|o| o.iter().next());
    said.map_or_else(Default::default, |(verb, args)| {
        (verb.clone(), args.clone())
    })
}

/// `take_order {machine}` and `finish_order {order, status, frame?, output?}`: memory only, at once.
pub(super) fn told(
    bridge: &Bridge,
    op: &str,
    input: Value,
) -> std::result::Result<Value, OperationError> {
    let bad = |_: serde_json::Error| OperationError::Invalid("the input of the operation");
    let linked = bridge.linked.as_ref().ok_or(OperationError::Internal)?;
    if op == "take_order" {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Take {
            machine: String,
        }
        let Take { machine } = serde_json::from_value(input).map_err(bad)?;
        // The machine is online, it alone reports the phone and the phone is ready there, as the last snapshot says.
        let may = |key: &str| {
            let work = bridge.lending.work();
            // An order to pair is for the computer itself.
            if key == pairing::NO_PHONE {
                return (work.machine(&machine) == super::lending::Machine::Online)
                    .then_some(())
                    .ok_or(Error::Unavailable);
            }
            match Sight::new(&*bridge.fleet, &*work).reporting(key).as_slice() {
                [(one, phone)] if *one == machine && phone.standing == Standing::Device => Ok(()),
                [] | [_] => Err(Error::NotThere(Problem::NotListed)),
                _ => Err(Error::NotThere(Problem::Conflict)),
            }
        };
        return Ok(linked.orders.take(&machine, may));
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Finish {
        order: String,
        status: Value,
        #[serde(default)]
        frame: Value,
        /// What a command of the shell printed.
        #[serde(default)]
        output: Option<String>,
    }
    let Finish {
        order,
        status,
        frame,
        output,
    } = serde_json::from_value(input).map_err(bad)?;
    linked
        .orders
        .finish(&order, outcome(&status, &frame, output));
    Ok(json!({}))
}
/// What the machine said of an order: done (with what was printed or the picture of the screen), or why not. The order is in the
/// machine's hands, so a word nobody knows does not say that nothing was done: `outcome_unknown`.
fn outcome(status: &Value, frame: &Value, output: Option<String>) -> Result<Vec<u8>> {
    if status == "done" {
        return output.map_or_else(|| picture_of(frame), |said| Ok(said.into_bytes()));
    }
    Err(match status["refused"]["code"].as_str() {
        Some("timeout") => Error::Timeout,
        Some("timeout_delivered") => Error::Delivered,
        Some("not_connected") => Error::NotThere(Problem::NotListed),
        Some("invalid" | "not_supported") => Error::Invalid,
        _ => Error::Delivered,
    })
}
/// The bytes of a frame `{mime: "image/png", base64}` of at most `FRAME_MOST`; no frame is no bytes.
fn picture_of(frame: &Value) -> Result<Vec<u8>> {
    if frame.is_null() {
        return Ok(Vec::new());
    }
    let text = frame["base64"].as_str().ok_or(Error::Screen)?;
    // Not decoded when it cannot be a picture of the most: base64 is 4 characters for 3 bytes.
    if frame["mime"] != "image/png" || text.len() > FRAME_MOST / 3 * 4 + 4 {
        return Err(Error::Screen);
    }
    let bytes = STANDARD.decode(text).map_err(|_| Error::Screen)?;
    match bytes.len() > FRAME_MOST {
        true => Err(Error::Screen),
        false => Ok(bytes),
    }
}
/// How long the machine may wait for the phone: what is left of the caller's patience, and never more than the most.
fn limit_ms() -> Option<u64> {
    let left = DEADLINE.try_with(|deadline| deadline.saturating_duration_since(Instant::now()));
    let left = left.map_or(ORDER_MAX_MS, |left| {
        u64::try_from(left.as_millis())
            .unwrap_or(u64::MAX)
            .min(ORDER_MAX_MS)
    });
    (left > 0).then_some(left)
}
