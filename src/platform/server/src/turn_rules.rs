//! The host of the compiled AICore rules of a turn (ABI 1): one JSON request in, one JSON answer out. The
//! rules are only in the module; here are the types of the seam. Whatever goes wrong with the module is an
//! error and never a proof that nothing was sent.

use std::sync::{Mutex, PoisonError};

use serde::de::{DeserializeOwned, Error as _};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Value, json};
use wasmi::{Engine, Linker, Memory, Module, Store, TypedFunc};

const WASM: &[u8] = include_bytes!("../../../external/inbox/aicore.wasm");
const ABI: u32 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fact {
    Claimed {
        claim: String,
    },
    Sent {
        claim: String,
        route: String,
        #[serde(default)]
        authority: Option<Value>,
    },
    Dropped {
        claim: String,
    },
    Reported {
        attempt: u32,
        report: Report,
    },
    Stopped,
    GivenUp,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Report {
    NotSent,
    Refused,
    Failed,
    Interrupted,
    Running,
    Unknown,
    Answered,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Next {
    Ready,
    Held,
    Ask(u32),
    Stuck(u32),
    Answered(u32),
    Over(End),
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum End {
    Stopped,
    GivenUp,
    Spent,
}

/// Why a fact is not taken.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    Taken,
    NotYours,
    Unsettled(u32),
    Over,
    NoSuchAttempt,
}

#[derive(Debug, PartialEq)]
pub enum Error {
    Refused(Refusal),
    /// The module could not be run or gave no usable answer.
    Broken(String),
}

fn broken(why: impl std::fmt::Display) -> Error {
    Error::Broken(why.to_string())
}

/// A record with what the module says of it. It is written as the record alone, and reading one asks the
/// module, so a record the module does not take is an error to read.
#[derive(Clone, Debug)]
pub struct Record(Answer);

#[derive(Clone, Debug, Deserialize)]
struct Answer {
    record: Value,
    next: Next,
    #[serde(default)]
    surplus: Option<u32>,
    may_go: bool,
    may_have_begun: bool,
}

impl Record {
    pub fn new(id: &str, content: &str, tries: u32) -> Result<Self, Error> {
        state(json!({ "op": "new", "id": id, "content": content, "tries": tries }))
    }

    pub fn after(&self, fact: &Fact) -> Result<Self, Error> {
        state(json!({ "op": "after", "record": self.0.record, "fact": fact }))
    }

    pub fn matches(&self, content: &str) -> Result<bool, Error> {
        let answer = ask(&json!({ "op": "matches", "record": self.0.record, "content": content }))?;
        field(&answer, "matches")
    }

    /// The attempt whose answer is told, or the module's word for why none is.
    pub fn tell(&self, floors: Option<Value>) -> Result<Result<u32, Value>, Error> {
        let answer = ask(&json!({ "op": "tell", "record": self.0.record, "floors": floors }))?;
        match answer.get("untold") {
            Some(why) => Ok(Err(why.clone())),
            None => field(&answer, "told").map(Ok),
        }
    }

    pub fn next(&self) -> Next {
        self.0.next
    }

    pub fn surplus(&self) -> Option<u32> {
        self.0.surplus
    }

    pub fn may_go(&self) -> bool {
        self.0.may_go
    }

    pub fn may_have_begun(&self) -> bool {
        self.0.may_have_begun
    }

    /// What is reported of each attempt, in their order.
    pub fn attempts(&self) -> Vec<Option<Report>> {
        let attempts = self.0.record["attempts"].as_array();
        let report = |attempt: &Value| Report::deserialize(&attempt["report"]).ok();
        attempts.into_iter().flatten().map(report).collect()
    }
}

impl Serialize for Record {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        self.0.record.serialize(to)
    }
}

impl<'de> Deserialize<'de> for Record {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let record = Value::deserialize(from)?;
        state(json!({ "op": "read", "record": record }))
            .map_err(|e| D::Error::custom(format!("{e:?}")))
    }
}

fn field<T: DeserializeOwned>(answer: &Value, name: &str) -> Result<T, Error> {
    T::deserialize(&answer[name]).map_err(broken)
}

fn state(request: Value) -> Result<Record, Error> {
    taken(ask(&request)?)
}

fn taken(answer: Value) -> Result<Record, Error> {
    if answer.get("refused").is_some() {
        return Err(Error::Refused(field(&answer, "refused")?));
    }
    Answer::deserialize(answer).map(Record).map_err(broken)
}

fn ask(request: &Value) -> Result<Value, Error> {
    static GUEST: Mutex<Option<Guest>> = Mutex::new(None);
    let mut kept = GUEST.lock().unwrap_or_else(PoisonError::into_inner);
    // An instance that failed is not used again.
    let mut guest = match kept.take() {
        Some(guest) => guest,
        None => Guest::start(WASM)?,
    };
    let answer = guest.call(request)?;
    *kept = Some(guest);
    match answer.get("error") {
        Some(why) => Err(broken(why)),
        None => Ok(answer),
    }
}

struct Guest {
    store: Store<()>,
    memory: Memory,
    input: TypedFunc<u32, u32>,
    eval: TypedFunc<(), u32>,
    output: TypedFunc<(), u32>,
}

impl Guest {
    fn start(wasm: &[u8]) -> Result<Self, Error> {
        let engine = Engine::default();
        let module = Module::new(&engine, wasm).map_err(broken)?;
        let mut store = Store::new(&engine, ());
        // No imports: a module that asks for one does not start.
        let linker = Linker::new(&engine);
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .map_err(broken)?;
        let version = instance
            .get_typed_func::<(), u32>(&store, "aicore_version")
            .and_then(|version| version.call(&mut store, ()))
            .map_err(broken)?;
        if version != ABI {
            return Err(broken(format!("ABI {version}, not {ABI}")));
        }
        Ok(Self {
            memory: instance
                .get_memory(&store, "memory")
                .ok_or_else(|| broken("no memory"))?,
            input: instance
                .get_typed_func(&store, "aicore_input")
                .map_err(broken)?,
            eval: instance
                .get_typed_func(&store, "aicore_eval")
                .map_err(broken)?,
            output: instance
                .get_typed_func(&store, "aicore_output")
                .map_err(broken)?,
            store,
        })
    }

    fn call(&mut self, request: &Value) -> Result<Value, Error> {
        let request = serde_json::to_vec(request).map_err(broken)?;
        let size = u32::try_from(request.len()).map_err(broken)?;
        let at = self.input.call(&mut self.store, size).map_err(broken)?;
        if at == 0 {
            return Err(broken("the request has a size the module does not take"));
        }
        self.memory
            .write(&mut self.store, at as usize, &request)
            .map_err(broken)?;
        let size = self.eval.call(&mut self.store, ()).map_err(broken)? as usize;
        let at = self.output.call(&mut self.store, ()).map_err(broken)? as usize;
        let bytes = at
            .checked_add(size)
            .and_then(|end| self.memory.data(&self.store).get(at..end))
            .ok_or_else(|| broken("the answer is outside the memory"))?;
        serde_json::from_slice(bytes).map_err(broken)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    #[test]
    fn the_module_is_the_one_of_the_manifest() {
        let manifest: Value =
            serde_json::from_str(include_str!("../../../external/inbox/manifest.json")).unwrap();
        let hex = |bytes: &[u8]| crate::ports::linking::hex(&Sha256::digest(bytes));
        assert_eq!(manifest["abi"], ABI);
        assert_eq!(manifest["wasm_sha256"], hex(WASM));
    }

    #[test]
    fn a_damaged_file_or_another_abi_does_not_start() {
        assert!(Guest::start(&WASM[..WASM.len() / 2]).is_err());
        assert!(Guest::start(b"not a module").is_err());
        // (module (func (export "aicore_version") (result i32) i32.const 2))
        let other = b"\0asm\x01\0\0\0\x01\x05\x01\x60\0\x01\x7f\x03\x02\x01\0\
            \x07\x12\x01\x0eaicore_version\0\0\x0a\x06\x01\x04\0\x41\x02\x0b";
        assert_eq!(Guest::start(other).err(), Some(broken("ABI 2, not 1")));
    }

    #[test]
    fn an_answer_that_cannot_be_used_is_an_error() {
        for answer in [
            json!({}),
            json!({ "record": {}, "next": "later", "may_go": true, "may_have_begun": false }),
            json!({ "refused": "because" }),
        ] {
            assert!(matches!(taken(answer), Err(Error::Broken(_))));
        }
        let unknown = ask(&json!({ "op": "not_an_op" }));
        assert!(matches!(unknown, Err(Error::Broken(_))));
    }
}
