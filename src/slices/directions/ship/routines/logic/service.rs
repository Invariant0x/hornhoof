//! The world as a service: the saved file (`state/ship-routines.json`), the tick shared with `boot.rs` and
//! the calls to other slices that a decision or a moment asks for.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use app_core::living;
use app_platform::storage::{SliceStore, Store};
use axum::http::StatusCode;
use serde_json::{Value, json};

use super::{
    Failure, failure,
    model::{
        self, Alarm, Catalog, Context, Effect, Placement, State, Undo, character, decision,
        moments, old, scene, snapshot, steps,
    },
    ship::{self, Calls},
    visibility,
};

pub const SLICE_ID: &str = "directions/ship/routines";
const PATH: &str = "state/ship-routines.json";
/// The file as the simulation of needs left it, kept once.
const BEFORE: &str = "ship-routines/old-life.json";
const SAVE_EVERY: Duration = Duration::from_secs(1);
const ASK_EVERY: Duration = Duration::from_secs(5);
pub type Shared = Arc<Mutex<Service>>;
pub struct Service {
    store: SliceStore,
    pub state: State,
    pub watch: visibility::Watch,
    pub ctx: Context,
    pub paused: bool,
    saved: (u64, f64),
    last_save: Option<Instant>,
    asked: Option<Instant>,
    pub calls: Calls,
    /// What was last published for work agents and for the turns.
    published: Vec<(String, [String; 3])>,
    scenes: BTreeMap<String, living::Scene>,
}

/// The saved world, `None` if there is none yet. A file that cannot be used is kept under
/// `state/ship-routines.broken-<unix>.json`, never silently dropped.
fn load_or_preserve(store: &SliceStore) -> Option<State> {
    let read = match store.read_json::<Value>(PATH) {
        Ok(None) => return None,
        Ok(Some(value)) if old::is_old(&value) => old::read(value.clone())
            .and_then(|state| {
                let kept = store.write_json(BEFORE, &value);
                kept.map(|()| state).map_err(|e| e.to_string())
            })
            .map_err(|e| (e, value)),
        Ok(Some(value)) => {
            serde_json::from_value(value.clone()).map_err(|e| (e.to_string(), value))
        }
        Err(e) => Err((e.to_string(), json!({ "unreadable": e.to_string() }))),
    };
    match read {
        Ok(state) => Some(state),
        Err((reason, copy)) => {
            let unix = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            let broken = format!("state/ship-routines.broken-{unix}.json");
            eprintln!(
                "routines: {PATH} is unusable ({reason}); saved a copy as {broken} and starting anew"
            );
            let _ = store.write_json(&broken, &copy);
            None
        }
    }
}

impl Service {
    pub fn open(store: SliceStore, catalog: Arc<Catalog>, seed: u64, calls: Calls) -> Self {
        let loaded = load_or_preserve(&store);
        let fresh = loaded.is_none();
        let state = loaded.unwrap_or_else(|| State::new(seed));
        let mut service = Service {
            store,
            saved: (state.revision, state.t),
            state,
            watch: visibility::Watch::default(),
            ctx: Context::new(catalog).settle(),
            paused: false,
            last_save: None,
            asked: None,
            calls,
            published: vec![],
            scenes: BTreeMap::new(),
        };
        service.raise_saved_alarm();
        if fresh {
            service.save();
        }
        service
    }

    /// A muster in force when the state was saved is raised again (it lives in memory only).
    fn raise_saved_alarm(&mut self) {
        let Some(a) = self.state.alarm.clone() else {
            return;
        };
        if app_core::alarm::current().is_some() {
            return;
        }
        match app_core::alarm::raise(a.rooms.clone(), a.safe, &a.reason, &a.by) {
            Some(id) => self.state.alarm = Some(Alarm { id, ..a }),
            None => self.state.alarm = None,
        }
    }

    /// The people's manner of speaking when it differs from what was last published.
    pub fn characters_changed(&mut self) -> Option<Vec<app_core::character::Character>> {
        let now = character::voice_lines(&self.state);
        if now == self.published {
            return None;
        }
        self.published.clone_from(&now);
        let card = |(id, lines)| app_core::character::Character { id, lines };
        Some(now.into_iter().map(card).collect())
    }

    /// What everybody sees, when it differs from what was last published.
    pub fn scenes_changed(&mut self) -> Option<BTreeMap<String, living::Scene>> {
        let now = scene::scenes(&self.state, &self.ctx);
        if now == self.scenes {
            return None;
        }
        self.scenes.clone_from(&now);
        Some(now)
    }

    pub fn save(&mut self) {
        // A failed write is retried on the next change; the world goes on.
        if self.store.write_json(PATH, &self.state).is_ok() {
            self.saved = (self.state.revision, self.state.t);
            self.last_save = Some(Instant::now());
        }
    }

    fn pause(&mut self, paused: bool) {
        if self.paused != paused {
            self.paused = paused;
            self.state.revision += 1;
        }
    }

    /// A read of the bridge: somebody is looking.
    pub fn observe(&mut self, now: Instant, epoch: u64, paused: bool) {
        self.watch.visit(now, epoch, paused);
        self.pause(paused);
        if !paused {
            self.state.skip_unseen(self.watch.take_gap());
        }
    }

    /// One tick. Nobody looking: the clock waits, a walk takes no time and nobody is asked anything.
    pub fn poll(
        &mut self,
        ctx: Option<Context>,
        now: Instant,
        epoch: u64,
        paused: bool,
        decided: Vec<living::Decision>,
    ) -> Vec<Effect> {
        let seen = self.watch.sample(now, epoch, paused);
        self.pause(paused);
        if let Some(ctx) = ctx {
            if ctx.work != self.ctx.work || ctx.layout != self.ctx.layout {
                self.state.revision += 1;
            }
            self.ctx = ctx;
        }
        if let Some(seconds) = seen {
            self.state.skip_unseen(self.watch.take_gap());
            self.state.t += seconds;
        }
        let heard = !decided.is_empty();
        for d in decided {
            if let Some(read) = decision::read(&d.act) {
                steps::decide(&mut self.state, &d.who, read);
                self.state.revision += 1;
            }
        }
        let mut effects = vec![];
        if !paused {
            let until = seen.map_or(f64::INFINITY, |_| self.state.t);
            effects = model::run(&mut self.state, &self.ctx, until);
            if seen.is_some() {
                let ask = self
                    .asked
                    .is_none_or(|at| now.duration_since(at) >= ASK_EVERY);
                if ask {
                    self.asked = Some(now);
                }
                effects.extend(moments::moments(&mut self.state, &self.ctx, ask));
            }
        }
        let due = heard
            || self
                .last_save
                .is_none_or(|at| now.duration_since(at) >= SAVE_EVERY);
        if (self.state.revision, self.state.t) != self.saved && due {
            self.save();
        }
        effects
    }

    pub fn snapshot(&self) -> Value {
        snapshot::snapshot(&self.state, &self.ctx, self.paused)
    }

    /// A step of another slice's making did not work out: the person reads why.
    fn refused(&mut self, who: &str, why: String) {
        if let Some(p) = self.state.people.iter_mut().find(|p| p.id == who) {
            p.refuse(why);
        }
    }

    fn moved(&mut self, who: &str, from: Option<&Placement>, to: &Placement) {
        let carried: BTreeSet<&str> = self
            .ctx
            .places
            .iter()
            .filter(|p| p.furniture == Some(to.code))
            .map(|p| p.id.as_str())
            .collect();
        for p in &mut self.state.people {
            if p.id != who && p.place.as_deref().is_some_and(|id| carried.contains(id)) {
                p.nudged = true;
            }
        }
        self.state
            .event(who, "moved", &[("code", to.code.into())], None);
        let id = self.state.next_id;
        self.state.next_id += 1;
        if let Some(event) = self.state.events.last_mut() {
            event.undo = Some(Undo {
                id,
                from: from.cloned(),
                to: to.clone(),
            });
        }
    }

    fn settled(&mut self, effect: &Effect, answer: Result<Value, Failure>) {
        match effect {
            Effect::Move { who, from, to, .. } => match answer {
                Ok(a) if a["outcome"] == "written" => self.moved(who, from.as_ref(), to),
                Ok(a) if a["outcome"] == "unchanged" => {}
                Ok(a) => {
                    let why = a["message"].as_str().unwrap_or("It cannot be moved there.");
                    self.refused(who, why.to_owned());
                }
                Err((_, why)) => self.refused(who, why),
            },
            Effect::Build { who, room, .. } => match answer {
                Ok(a) if a["outcome"] == "refused" => {
                    let why = a["message"].as_str().unwrap_or("It cannot be built.");
                    self.refused(who, why.to_owned());
                }
                Ok(_) => self
                    .state
                    .event(who, "built", &[("room", (*room).into())], None),
                Err((_, why)) => self.refused(who, why),
            },
            Effect::Send { who, .. } | Effect::Check { who, .. } => {
                // A letter that could not be put is not tried again until something else happens; one that
                // could not be looked after is still out.
                let over = match &answer {
                    Ok(a) => a["state"] != "waiting",
                    Err(_) => matches!(effect, Effect::Send { .. }),
                };
                if !over {
                    return;
                }
                if let Some(p) = self.state.people.iter_mut().find(|p| p.id == *who) {
                    // Answered without a word of it, or lost: they are asked again later.
                    p.letter = None;
                    p.until.get_or_insert(self.state.t + moments::LATER);
                }
            }
        }
        self.state.revision += 1;
    }
}

/// Makes the calls of one tick; the world is not locked while another slice works.
pub fn dispatch(shared: &Shared, effects: Vec<Effect>) {
    dispatch_unless(shared, effects, app_core::pause::is_paused);
}

/// The calls of a tick take a while on a busy ship, and a pause may come between them: each letter of a
/// moment looks again, or it would wait out the pause and be a paid turn at resume.
pub fn dispatch_unless(shared: &Shared, effects: Vec<Effect>, paused: impl Fn() -> bool) {
    for effect in effects {
        let Ok(calls) = shared.lock().map(|s| Arc::clone(&s.calls)) else {
            return;
        };
        let answer = match effect {
            // Not put, as one that could not be: they are asked later.
            Effect::Send { .. } if paused() => Err(failure(StatusCode::LOCKED, "Paused")),
            _ => ship::call(&calls, &effect),
        };
        if let Ok(mut service) = shared.lock() {
            service.settled(&effect, answer);
            service.save();
        }
    }
}

fn fresh_seed() -> u64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(1, |d| d.as_nanos() as u64);
    nanos ^ ((std::process::id() as u64) << 32)
}

pub fn shared() -> Shared {
    static SHARED: OnceLock<Shared> = OnceLock::new();
    Arc::clone(SHARED.get_or_init(|| {
        Arc::new(Mutex::new(Service::open(
            Store::configured()
                .for_slice(SLICE_ID)
                .unwrap_or_else(|e| panic!("{e}")),
            Arc::new(Catalog::load()),
            fresh_seed(),
            ship::live_calls(),
        )))
    }))
}
