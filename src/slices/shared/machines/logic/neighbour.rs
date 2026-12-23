//! What machines tells phones of, so that phones calls nobody (the contract without a ring): the key that phones are fingerprinted with and the
//! state of every machine of the fleet. phones keeps both in memory only; what it did not take is told again.
use super::{
    Result,
    directory::{Directory, Shared},
    fleet::Fleet,
};
use app_platform::work::Liveness;
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

/// How often phones is told again, and the most a person or a machine waits for the state to be taken.
const TELL_EVERY: Duration = Duration::from_secs(5);

/// An operation of `shared/phones` asked with its input: what it answered, `None` when it could not be asked.
pub(super) type Neighbour = Arc<dyn Fn(&str, Value) -> Option<Value> + Send + Sync>;
/// The phones slice of the application, asked as this slice's service account.
pub(super) fn phones_slice() -> Neighbour {
    Arc::new(|operation, input| {
        let (who, resources) = (super::copies::service_account(), super::super::resources());
        // Each operation by its own name, so that the canon checks each against the contract of phones.
        match operation {
            "project_key" => app_platform::operations::call(
                "shared/phones",
                &who,
                "project_key",
                input,
                resources,
            ),
            "fleet_state" => app_platform::operations::call(
                "shared/phones",
                &who,
                "fleet_state",
                input,
                resources,
            ),
            "take_order" => app_platform::operations::call(
                "shared/phones",
                &who,
                "take_order",
                input,
                resources,
            ),
            "finish_order" => app_platform::operations::call(
                "shared/phones",
                &who,
                "finish_order",
                input,
                resources,
            ),
            _ => return None,
        }
        .ok()
    })
}

/// Tells phones the key and the state at once and every `TELL_EVERY`, for as long as the directory is there.
pub fn keep_telling(service: &Shared) {
    let weak = Arc::downgrade(service);
    tokio::spawn(async move {
        while let Some(dir) = weak.upgrade() {
            dir.push().await;
            drop(dir);
            tokio::time::sleep(TELL_EVERY).await;
        }
    });
}

impl Directory {
    /// Was it taken: only an answer of exactly `{}` is. phones is asked on a thread of its own, with no lock of the book held.
    async fn tell(&self, operation: &'static str, input: Value) -> bool {
        let neighbour = self.neighbour();
        let asking = tokio::task::spawn_blocking(move || neighbour(operation, input));
        matches!(asking.await, Ok(Some(answer)) if answer == json!({}))
    }
    /// The key of the project as it is known for certain: `None` for a computer of a fleet that was given none. A computer of no fleet is its own
    /// project and makes its key, under the lock of the book, so that calls at the same time make one.
    pub(super) fn phone_key(&self) -> Result<Option<String>> {
        let (kept, in_a_fleet) =
            self.read(|book| (book.fleet.project_key.clone(), book.client.is_some()))?;
        if !kept.is_empty() {
            Ok(Some(kept))
        } else if in_a_fleet {
            Ok(None)
        } else {
            Ok(Some(self.update(|book| book.fleet.ensure_project_key())?))
        }
    }
    /// The key, when phones has not taken this one. Nothing is told of a key that could not be read: phones would forget its phones for a `null`.
    pub async fn push_key(&self) {
        // One at a time: a later key is not overtaken by an earlier one.
        let mut taken = self.key_taken.lock().await;
        let Ok(key) = self.phone_key() else { return };
        if taken.as_ref() != Some(&key) && self.tell("project_key", json!({"key": key})).await {
            *taken = Some(key);
        }
    }
    /// The picture of the fleet as it is now, waited for. The next step tells a newer one, so what was not taken is not kept.
    pub async fn push_state(&self) {
        if let Some(state) = self.forget(|book| book.fleet.snapshot()) {
            // A picture that is overtaken is passed over by its number, so it may be left to arrive late. The key has no number:
            // it is waited for to the end, so that an older one never follows a newer one.
            tokio::time::timeout(TELL_EVERY, self.tell("fleet_state", state))
                .await
                .ok();
        }
    }
    /// The same, not waited for: the poll of a machine and a machine that joins do not wait for phones.
    pub fn push_state_behind(&self) {
        if let Some(state) = self.forget(|book| book.fleet.snapshot()) {
            let neighbour = self.neighbour();
            drop(tokio::task::spawn_blocking(move || {
                neighbour("fleet_state", state)
            }));
        }
    }
    /// One step: the key when phones has not taken it, and the state; the orders whose time is out are forgotten.
    pub async fn push(&self) {
        self.forget(|book| book.fleet.expire_taken(std::time::Instant::now()));
        self.report_finished();
        self.push_key().await;
        self.push_state().await;
    }
}

impl Fleet {
    /// Every machine of the fleet, whole, as phones is told. The number grows with every picture and is taken with it under the lock of the book,
    /// so that a picture that comes late is not taken for the newest.
    pub fn snapshot(&mut self) -> Value {
        self.seq += 1;
        let machines: Vec<Value> = self
            .machines
            .iter()
            .map(|(id, machine)| {
                let state = match self.liveness_of(id) {
                    Some(Liveness::Online) => "online",
                    Some(Liveness::Offline) => "offline",
                    Some(Liveness::Revoked) | None => "revoked",
                };
                json!({"id": id, "owner": machine.owner_id, "state": state, "phones": machine.phones})
            })
            .collect();
        json!({"seq": self.seq, "machines": machines})
    }
}
