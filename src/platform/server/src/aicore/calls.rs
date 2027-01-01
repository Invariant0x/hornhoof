//! What the core asks of the ship: a function call of an agent. The core waits 30 s and the agent then asks again
//! under the same `call_id`, so a call is done once, also over a restart of the ship.

use super::{conn::Conn, inbound, lock};
use crate::storage::Store;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::sync::watch;

/// The platform's own record of the calls: no slice has access to it.
const RECORD: &str = "state/core-calls.json";
const KEPT_SECONDS: u64 = 24 * 60 * 60;
const KEPT_OF_AN_AGENT: usize = 200;

type Said = Pin<Box<dyn Future<Output = Result<String, String>> + Send>>;
/// `(agent, name, args)`: the way into `tools::call`.
pub(super) type Tool = Arc<dyn Fn(String, String, Value) -> Said + Send + Sync>;

type Words = watch::Receiver<Option<Value>>;
type Speaker = watch::Sender<Option<Value>>;

/// On the disk: which call it was and whether it ended.
#[derive(Serialize, Deserialize)]
struct Record {
    agent: String,
    call: String,
    /// The digest of the name and the arguments, which are not kept.
    what: String,
    at: u64,
    #[serde(default)]
    done: bool,
    /// The answer, for as long as the program runs: it may hold a key, so it never reaches the disk.
    #[serde(skip)]
    said: Option<Words>,
}

type Key = (String, String);

pub(super) struct Calls {
    store: Store,
    tool: Tool,
    /// Read from the disk at the first call. Its lock also guards the file.
    records: Mutex<Option<Vec<Record>>>,
}

impl Calls {
    pub(super) fn new(store: Store, tool: Tool) -> Self {
        Self {
            store,
            tool,
            records: Mutex::default(),
        }
    }

    pub(super) fn of_the_ship(store: Store) -> Self {
        let tool: Tool = Arc::new(|agent, name, args| {
            Box::pin(async move { crate::tools::call(&agent, &name, args).await })
        });
        Self::new(store, tool)
    }

    /// One request of the program, answered when it can be without holding up the reading.
    pub(super) fn asked(self: &Arc<Self>, conn: &Arc<Conn>, op: String, mut frame: Value) {
        let (calls, conn) = (self.clone(), conn.clone());
        tokio::spawn(async move {
            let mut answer = match op.as_str() {
                "function.call" => calls.call(&conn, frame["body"].take()).await,
                "channel.inbound" => inbound::take(frame["body"].take()).await,
                _ => json!({ "error": { "code": "unknown_operation", "retryable": false } }),
            };
            answer["v"] = json!(1);
            answer["id"] = frame["id"].take();
            conn.send(&answer);
        });
    }

    pub(super) async fn call(self: &Arc<Self>, conn: &Arc<Conn>, mut body: Value) -> Value {
        let text = |key: &str| body[key].as_str().map(str::to_owned);
        let (Some(agent), Some(call), Some(name)) =
            (text("agent_id"), text("call_id"), text("name"))
        else {
            return no(
                "invalid_request",
                "A call names its agent, itself and a function.",
            );
        };
        let args = body["args"].take();
        let digest = Sha256::digest(json!([name, args]).to_string());
        let what = crate::ports::linking::hex(&digest);
        let key = (agent, call);
        let (mut said, answer) = match self.begin(&key, &what) {
            Ok(begun) => begun,
            Err(answer) => return answer,
        };
        if let Some(answer) = answer {
            let (calls, conn) = (self.clone(), conn.clone());
            tokio::spawn(async move {
                calls.run(&conn, key, name, args, answer).await;
            });
        }
        match said.wait_for(Option::is_some).await {
            Ok(answer) => answer.clone().unwrap_or_else(broken_off),
            Err(_) => broken_off(),
        }
    }

    /// The end of the program breaks a call off; the end of the core's patience does not.
    async fn run(&self, conn: &Conn, key: Key, name: String, args: Value, answer: Speaker) {
        tokio::select! {
            said = (self.tool)(key.0.clone(), name, args) => {
                let said = match said {
                    Ok(done) => json!({ "result": { "done": done } }),
                    Err(why) => no("refused", &why),
                };
                self.end(&key);
                answer.send_replace(Some(said));
            }
            () = conn.closed() => {}
        }
    }

    /// Where the answer of a call comes, and the way to say it where the call is new and has to be done. A new one is
    /// written down first. `Err`: what to answer instead.
    fn begin(&self, key: &Key, what: &str) -> Result<(Words, Option<Speaker>), Value> {
        let unwritten = || no("refused", "The ship could not write the call down.");
        let mut held = lock(&self.records);
        let records = match &mut *held {
            Some(records) => records,
            none => {
                let read = self.store.read_json(RECORD).map_err(|_| unwritten())?;
                none.insert(read.unwrap_or_default())
            }
        };
        let oldest = now().saturating_sub(KEPT_SECONDS);
        records.retain(|record| record.at >= oldest);
        if let Some(record) = records.iter().find(|record| record.is(key)) {
            return match &record.said {
                _ if record.what != what => Err(conflict()),
                Some(said) => Ok((said.clone(), None)),
                None if record.done => Err(not_kept()),
                None => Err(broken_off()),
            };
        }
        let (answer, said) = watch::channel(None);
        records.push(Record {
            agent: key.0.clone(),
            call: key.1.clone(),
            what: what.to_owned(),
            at: now(),
            done: false,
            said: Some(said.clone()),
        });
        if self.store.write_json(RECORD, records).is_err() {
            records.pop();
            return Err(unwritten());
        }
        let of_agent = records.iter().filter(|record| record.agent == key.0);
        if of_agent.count() > KEPT_OF_AN_AGENT
            && let Some(oldest) = records
                .iter()
                .position(|record| record.agent == key.0 && !record.runs())
        {
            records.remove(oldest);
        }
        Ok((said, Some(answer)))
    }

    fn end(&self, key: &Key) {
        let mut held = lock(&self.records);
        let Some(records) = held.as_mut() else {
            return;
        };
        if let Some(record) = records.iter_mut().find(|record| record.is(key)) {
            record.done = true;
        }
        if let Err(error) = self.store.write_json(RECORD, records) {
            eprintln!("aicore: the end of a call was not written down: {error}");
        }
    }
}

impl Record {
    fn runs(&self) -> bool {
        self.said.is_some() && !self.done
    }

    fn is(&self, key: &Key) -> bool {
        self.agent == key.0 && self.call == key.1
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

fn no(code: &str, message: &str) -> Value {
    json!({ "error": { "code": code, "message": message, "retryable": false } })
}

fn conflict() -> Value {
    no("conflict", "This call_id was another call.")
}

fn not_kept() -> Value {
    no(
        "answer_not_kept",
        "This was done before and its answer is not kept. Look before you do it again.",
    )
}

// Not `unknown`: the core keeps no outcome for it and would hold the call as pending for ever.
fn broken_off() -> Value {
    no(
        "broken_off",
        "It is not known whether this was done. Look before you do it again.",
    )
}
