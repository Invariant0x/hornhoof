//! The slow looks at a subscription, its limits and its models: the core is asked at most once an hour, and what it
//! said last is answered at once, after a restart too.
use super::{
    core::{self, Core},
    figures,
};
use app_platform::aicore;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, LazyLock, Mutex, PoisonError},
};

const AGE: u64 = 60 * 60;
/// How long an asking that brought nothing stands.
const FAILED_AGE: u64 = 5 * 60;
const FILE: &str = "looks.json";

#[derive(Clone, Copy)]
enum Of {
    Limits,
    Models,
}

impl Of {
    fn op(self) -> &'static str {
        match self {
            Self::Limits => "subscription.limits",
            Self::Models => "subscription.models",
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Look {
    /// When it was asked, in unix seconds.
    at: u64,
    /// The last figures or rows that came; null: none yet.
    said: Value,
    /// Why the last asking brought nothing.
    failed: Option<Value>,
}

impl Look {
    fn fresh(&self) -> bool {
        let now = app_core::clock::now_secs();
        // After the reset of a refusal the figures tell of the period before.
        let reset = figures::refused_until(&self.said);
        let age = if self.failed.is_some() { FAILED_AGE } else { AGE };
        now < self.at + age && reset.is_none_or(|reset| reset > now || reset <= self.at)
    }
}

type Flight = Arc<tokio::sync::Mutex<()>>;

pub(super) struct Looks {
    pub core: Core,
    /// `None` until the file is read. Its lock also guards the writing.
    kept: Mutex<Option<BTreeMap<String, Look>>>,
    /// One asking of each at a time.
    flights: Mutex<HashMap<String, Flight>>,
}

static SHIP: LazyLock<Arc<Looks>> = LazyLock::new(|| Looks::new(core::live()));

/// The server's one: the screen, `place` and the crew's question read the same figures.
pub(super) fn ship() -> Arc<Looks> {
    SHIP.clone()
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn key(of: Of, id: &str) -> String {
    format!("{}:{id}", of.op())
}

impl Looks {
    pub(super) fn new(core: Core) -> Arc<Self> {
        Arc::new(Self {
            core,
            kept: Mutex::default(),
            flights: Mutex::default(),
        })
    }

    fn kept<T>(&self, with: impl FnOnce(&mut BTreeMap<String, Look>) -> (T, bool)) -> T {
        let dir = super::super::resources().dir("data").ok();
        let mut kept = lock(&self.kept);
        let all = kept.get_or_insert_with(|| {
            let bytes = dir.as_ref().and_then(|dir| dir.read(FILE).ok());
            bytes
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                .unwrap_or_default()
        });
        let (out, changed) = with(all);
        if changed
            && let Some(dir) = dir
            && let Ok(bytes) = serde_json::to_vec(all)
            && dir.write(FILE, &bytes, 0o600).is_err()
        {
            eprintln!("providers: the last figures were not written");
        }
        out
    }

    fn read(&self, of: Of, id: &str) -> Option<Look> {
        self.kept(|all| (all.get(&key(of, id)).cloned(), false))
    }

    fn flight(&self, of: Of, id: &str) -> Flight {
        lock(&self.flights).entry(key(of, id)).or_default().clone()
    }

    /// Asks the core, unless another asking did while this one waited for it. `since`: what was asked before it
    /// does not do.
    async fn ask(&self, of: Of, id: &str, since: u64) -> Option<Look> {
        let flight = self.flight(of, id);
        let _held = flight.lock().await;
        let before = self.read(of, id);
        if before.as_ref().is_some_and(|l| l.fresh() && l.at >= since) {
            return before;
        }
        let answer = (self.core)(of.op(), json!({ "subscription_ref": id })).await;
        let said = match (of, answer) {
            (Of::Limits, Ok(told)) => figures::limits(&told),
            (Of::Models, Ok(told)) => figures::models(&told).ok_or_else(figures::unknown),
            // Another look at this profile is on: nothing was asked.
            (_, Err(refused)) if refused.code == "busy" => return before,
            (_, Err(refused)) if refused.code == "not_found" => Err(figures::signed_out()),
            (_, Err(_)) => Err(figures::unknown()),
        };
        let at = app_core::clock::now_secs();
        let look = match said {
            Ok(said) => Look {
                at,
                said,
                failed: None,
            },
            // The figures of an ended sign-in are not shown again, and it is asked anew next time.
            Err(why) if why["status"] == "signed_out" => {
                self.forget(id);
                return Some(Look {
                    at: 0,
                    said: Value::Null,
                    failed: Some(why),
                });
            }
            Err(why) => Look {
                at,
                said: before.map_or(Value::Null, |before| before.said),
                failed: Some(why),
            },
        };
        self.kept(|all| (all.insert(key(of, id), look.clone()), true));
        Some(look)
    }

    /// Asks behind the caller when what is kept is old. It has a thread of its own: the caller's may end first.
    pub(super) fn renew_limits(self: &Arc<Self>, id: &str) {
        self.renew(Of::Limits, id);
    }

    fn renew(self: &Arc<Self>, of: Of, id: &str) {
        let asking = self.flight(of, id).try_lock_owned().is_err();
        if asking || self.read(of, id).is_some_and(|look| look.fresh()) {
            return;
        }
        let (this, id) = (self.clone(), id.to_owned());
        std::thread::spawn(move || {
            aicore::wait(async move {
                this.ask(of, &id, 0).await;
            })
        });
    }

    /// Has the limits of `since` (unix seconds) or later, for what a refusal of that moment is held against.
    pub(super) async fn limits_since(&self, id: &str, since: u64) {
        self.ask(Of::Limits, id, since).await;
    }

    /// The limits of a subscription as `/rates` answers them.
    pub(super) async fn limits(self: &Arc<Self>, id: &str) -> Value {
        let look = match self.read(Of::Limits, id) {
            Some(look) if look.fresh() => Some(look),
            // Figures of an earlier asking are shown at once, and the core is asked behind them.
            Some(look) if !look.said.is_null() => {
                self.renew(Of::Limits, id);
                let mut said = told(&look);
                said["status"] = json!("refreshing");
                return said;
            }
            _ => self.ask(Of::Limits, id, 0).await,
        };
        look.map_or_else(figures::unknown, |look| told(&look))
    }

    /// The last limits without asking: what the threshold is held against. Null: nothing is known.
    pub(super) fn last_limits(&self, id: &str) -> Value {
        self.read(Of::Limits, id)
            .filter(|look| !look.said.is_null())
            .map_or(Value::Null, |look| told(&look))
    }

    /// The models of a subscription as `/models` answers them.
    pub(super) async fn models(self: &Arc<Self>, id: &str) -> Value {
        let look = match self.read(Of::Models, id) {
            Some(look) if look.fresh() => Some(look),
            Some(look) if !look.said.is_null() => {
                self.renew(Of::Models, id);
                Some(look)
            }
            _ => self.ask(Of::Models, id, 0).await,
        };
        match look {
            Some(look) if !look.said.is_null() => look.said,
            _ => json!({ "models": [], "available": false }),
        }
    }

    /// A subscription whose sign-in changed or went keeps nothing of the old one.
    pub(super) fn forget(&self, id: &str) {
        self.kept(|all| {
            let before = all.len();
            all.remove(&key(Of::Limits, id));
            all.remove(&key(Of::Models, id));
            ((), all.len() != before)
        });
    }
}

/// The kept figures with what the last asking says of them.
fn told(look: &Look) -> Value {
    let mut said = look.said.clone();
    if said.is_null() {
        return look.failed.clone().unwrap_or_else(figures::unknown);
    }
    let reset = figures::refused_until(&said);
    if reset.is_some_and(|reset| reset <= app_core::clock::now_secs())
        && let Some(said) = said.as_object_mut()
    {
        said.remove("spent");
    }
    if look.failed.is_some() {
        said["status"] = json!("kept");
    }
    said
}

#[cfg(test)]
#[path = "../tests/looks_tests.rs"]
mod tests;
