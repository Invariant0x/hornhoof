//! F104: the channel between the ship and a joined computer that has full access. Both ends are `carry` of
//! computer-access; this slice only takes what one end gives to the other: after a poll whose answer says
//! `access`, or when this computer has something to carry, and for as long as there is.
use super::{
    Result,
    client::{Client, taken},
    directory::{Directory, Shared},
    protocol::Command,
};
use serde_json::{Value, json};
use std::{
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

/// `carry` asked with its input: what it answered, `None` when it could not be asked.
pub(super) type Carry = Arc<dyn Fn(Value) -> Option<Value> + Send + Sync>;

pub(super) fn access_slice() -> Carry {
    Arc::new(|input| {
        let who = super::copies::service_account();
        app_platform::operations::call(
            "shared/computer-access",
            &who,
            "carry",
            input,
            super::super::resources(),
        )
        .ok()
    })
}

/// Between two exchanges: with lines at once; a side that only waits for some (`busy`) is asked now and then.
fn pause(ours: &Value, theirs: &Value) -> Option<Duration> {
    let either = |is: fn(&Value) -> bool| is(ours) || is(theirs);
    if either(|side| side["lines"].as_array().is_some_and(|l| !l.is_empty())) {
        Some(Duration::from_millis(100))
    } else {
        either(|side| side["busy"] == true).then_some(Duration::from_secs(1))
    }
}

impl Directory {
    /// On the ship, for the answer to a poll: is there something for this computer? Such a `carry` confirms
    /// nothing; it also tells what the computer is called and who added it.
    pub(super) async fn access_waits(&self, machine: &str) -> bool {
        let told = self.read(|book| {
            let machine = book.fleet.machines.get(machine);
            machine.map(|m| (m.name.clone(), m.owner_id.clone()))
        });
        let (name, owner) = told.ok().flatten().unzip();
        let ask =
            json!({"machine": machine, "name": name, "owner": owner, "got": 0, "lines": []});
        let waits = self.carry_here(ask).await;
        waits.is_some_and(|ours| pause(&ours, &Value::Null).is_some())
    }
    /// The ship, when it starts: computer-access is told of the computers that are not heard yet too.
    pub(super) async fn access_known(&self) {
        let all = self.read(|book| {
            let all = book.fleet.machines.values().filter(|m| !m.revoked);
            all.map(|m| m.id.clone()).collect::<Vec<_>>()
        });
        for machine in all.unwrap_or_default() {
            self.access_waits(&machine).await;
        }
    }
    /// The ship, when a computer is disconnected: computer-access forgets its switch and what ran there.
    pub(super) async fn access_ended(&self, machine: &str) {
        self.carry_here(json!({"machine": machine, "ended": true}))
            .await;
    }
    /// The computer, when the ship has ended it: computer-access ends what runs here for the ship.
    pub(super) async fn access_ended_here(&self) {
        self.carry_here(json!({"ended": true})).await;
    }
    /// `carry` of this installation, off the threads of the server.
    pub(super) async fn carry_here(&self, input: Value) -> Option<Value> {
        let carry = self.carry();
        tokio::task::spawn_blocking(move || carry(input))
            .await
            .ok()
            .flatten()
    }
    /// On a joined computer: carried until both sides are quiet, one such run at a time.
    pub(super) fn carry_access(self: &Arc<Self>, client: &Client, mut waits: bool) {
        if self.carrying.swap(true, Ordering::SeqCst) {
            return;
        }
        let (dir, client): (Shared, _) = (self.clone(), client.clone());
        tokio::spawn(async move {
            while let Ok(Some(pause)) = dir.carry_once(&client, waits).await {
                waits = false;
                tokio::time::sleep(pause).await;
            }
            dir.carrying.store(false, Ordering::SeqCst);
        });
    }
    /// One exchange both ways: what the ship said last is handed in here, what this computer has is sent. A
    /// line that is lost on the way is given again by the side that holds it.
    async fn carry_once(&self, client: &Client, waits: bool) -> Result<Option<Duration>> {
        let said = self.carried.lock().ok().and_then(|mut said| said.take());
        let theirs = said.unwrap_or_else(|| json!({"got": 0, "lines": []}));
        let Some(ours) = self.carry_here(theirs.clone()).await else {
            return Ok(None);
        };
        if !waits && pause(&ours, &theirs).is_none() {
            return Ok(None);
        }
        let command = Command::Access {
            channel: ours.clone(),
        };
        let remote = client.server_remote();
        let receipt = self.exchange(&client.server, &remote, command).await?;
        taken(receipt.status)?;
        let next = pause(&ours, &receipt.data).or_else(|| pause(&ours, &theirs));
        if let Ok(mut said) = self.carried.lock() {
            *said = Some(receipt.data);
        }
        Ok(next)
    }
}
