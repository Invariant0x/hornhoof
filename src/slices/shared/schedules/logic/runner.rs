//! The timer of shared/schedules. A schedule that falls due puts one letter into the agent's mailbox
//! and nothing more: the mailbox delivers it, repeats and records what became of it. A slot that
//! fell into a pause, a restart or a busy mailbox is skipped, never made up.

use std::{
    collections::HashSet,
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};

use axum::http::StatusCode;
use chrono::Utc;
use serde_json::Value;

use app_platform::aicore::Said;
use app_platform::storage::{SliceStore, Store, StoreError};

use super::model::{
    DueCheck, HoldReason, Plan, PlanView, SchedulesStore, WorkerInfo, evaluate_due, hold_excluded,
    plan_to_view, skip_overdue_after_pause,
};
use super::slots::{next_slot_after, next_slot_from};

pub const SLICE_ID: &str = "shared/schedules";
pub const STORE_PATH: &str = "state/schedules.json";
const TICK_INTERVAL_SECS: u64 = 15;

pub type ClockSource = Arc<dyn Fn() -> i64 + Send + Sync>;
pub type StoreSource = Arc<dyn Fn() -> SliceStore + Send + Sync>;
/// Who has left the crew (F76); the production source is the published exclusion set.
pub type ExcludedSource = Arc<dyn Fn(&str) -> bool + Send + Sync>;

pub trait WorkerDispatch: Send + Sync + 'static {
    fn staff(&self) -> Result<Vec<WorkerInfo>, StatusCode>;
    /// One request to the core the agent of the request sits at.
    fn core(&self, op: &'static str, body: Value) -> Said;
}

/// The operations `send` and `unread` of shared/inbox.
pub trait Mailbox: Send + Sync + 'static {
    /// Puts one letter; a repeat of `id` makes no second one. `false`: no letter was made.
    fn send(&self, agent: &str, id: &str, text: &str) -> bool;
    /// Whether the schedules' letter `id` lies unread by `agent`; `None` when the mailbox cannot be asked.
    fn unread(&self, agent: &str, id: &str) -> Option<bool>;
}

pub trait PauseGate: Send + Sync + 'static {
    fn is_paused(&self) -> bool;
    fn last_resumed_at_ms(&self) -> Option<i64>;
}

pub struct CorePauseGate;

impl PauseGate for CorePauseGate {
    fn is_paused(&self) -> bool {
        app_core::pause::is_paused()
    }

    fn last_resumed_at_ms(&self) -> Option<i64> {
        app_core::pause::last_resumed_at_ms().and_then(|ms| i64::try_from(ms).ok())
    }
}

fn system_now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

#[derive(Debug)]
pub enum StoreAccessError<E> {
    Domain(E),
    Quota,
    Io,
}

pub struct Runtime {
    store_lock: Mutex<()>,
    /// The staff and the mailbox, there from the start of the server on.
    hands: OnceLock<(Arc<dyn WorkerDispatch>, Arc<dyn Mailbox>)>,
    store: StoreSource,
    clock: ClockSource,
    pause: Arc<dyn PauseGate>,
    excluded: ExcludedSource,
}

impl Runtime {
    pub fn production() -> Self {
        Self::new(
            Arc::new(|| {
                Store::configured()
                    .for_slice(SLICE_ID)
                    .unwrap_or_else(|e| panic!("{e}"))
            }),
            Arc::new(system_now_ms),
            Arc::new(CorePauseGate),
            Arc::new(app_core::exclusion::is_excluded),
        )
    }

    pub fn new(
        store: StoreSource,
        clock: ClockSource,
        pause: Arc<dyn PauseGate>,
        excluded: ExcludedSource,
    ) -> Self {
        Self {
            store_lock: Mutex::new(()),
            hands: OnceLock::new(),
            store,
            clock,
            pause,
            excluded,
        }
    }

    pub fn attach(&self, dispatcher: Arc<dyn WorkerDispatch>, mailbox: Arc<dyn Mailbox>) {
        let _ = self.hands.set((dispatcher, mailbox));
    }

    pub fn dispatcher(&self) -> Option<Arc<dyn WorkerDispatch>> {
        self.hands.get().map(|(dispatcher, _)| dispatcher.clone())
    }

    fn mailbox(&self) -> Option<Arc<dyn Mailbox>> {
        self.hands.get().map(|(_, mailbox)| mailbox.clone())
    }

    pub fn now_ms(&self) -> i64 {
        (self.clock)()
    }

    /// The plan as the page shows it: with where the letter of its last run stands.
    pub fn view(&self, plan: &Plan, staff: &[WorkerInfo]) -> PlanView {
        let letter = match &plan.last_letter {
            Some(id) => self
                .mailbox()
                .and_then(|mailbox| mailbox.unread(&plan.agent_id, id))
                .map(|unread| match unread {
                    true => "pending".to_owned(),
                    false => "completed".to_owned(),
                }),
            None => plan.last_run_at_ms.map(|_| "not_sent".to_owned()),
        };
        plan_to_view(plan, staff, letter)
    }

    pub fn with_store<T, E>(
        &self,
        f: impl FnOnce(&mut SchedulesStore) -> Result<(T, bool), E>,
    ) -> Result<T, StoreAccessError<E>> {
        let _guard = self.store_lock.lock().map_err(|_| StoreAccessError::Io)?;
        let store = (self.store)();
        let mut data: SchedulesStore = store
            .read_json(STORE_PATH)
            .map(Option::unwrap_or_default)
            .map_err(|_| StoreAccessError::Io)?;
        let (result, dirty) = f(&mut data).map_err(StoreAccessError::Domain)?;
        if dirty {
            store
                .write_json(STORE_PATH, &data)
                .map_err(|err| match err {
                    StoreError::Quota => StoreAccessError::Quota,
                    StoreError::OwnershipDenied(_) | StoreError::Io(_) => StoreAccessError::Io,
                })?;
        }
        Ok(result)
    }

    /// One step of the server loop.
    pub async fn tick(&self) {
        let now_ms = self.now_ms();
        if self.pause.is_paused() {
            let _ =
                self.with_store(|data| Ok::<_, ()>(((), skip_overdue_after_pause(data, now_ms))));
            return;
        }
        let (Some(dispatcher), Some(mailbox)) = (self.dispatcher(), self.mailbox()) else {
            return;
        };
        let Ok(staff) = dispatcher.staff() else {
            return;
        };
        // The mailbox is asked before the store is taken: a turn that holds an agent's box may be waiting for the
        // store, to set a timer of its answer.
        let Ok(last) = self.with_store(|data| {
            let last = data
                .plans
                .iter()
                .filter(|p| p.enabled && !p.once && p.next_due_at_ms <= now_ms)
                .filter_map(|p| Some((p.agent_id.clone(), p.last_letter.clone()?)))
                .collect::<Vec<_>>();
            Ok::<_, ()>((last, false))
        }) else {
            return;
        };
        let busy: HashSet<String> = last
            .into_iter()
            .filter(|(agent, id)| mailbox.unread(agent, id) == Some(true))
            .map(|(_, id)| id)
            .collect();
        // A plan that cannot be written sends nothing: the slot is written down first. `due` holds
        // the agent, request id and text of each letter.
        let Ok(due) = self.with_store(|data| {
            let mut dirty = hold_excluded(data, now_ms, &*self.excluded);
            // The slots that fell into a pause are skipped, not run.
            if let Some(resumed) = self
                .pause
                .last_resumed_at_ms()
                .filter(|&ms| ms > 0 && ms <= now_ms)
            {
                dirty |= skip_overdue_after_pause(data, resumed);
            }
            let mut due = Vec::new();
            for plan in &mut data.plans {
                dirty |= take(plan, &staff, &busy, now_ms, &mut due);
            }
            Ok::<_, ()>((due, dirty))
        }) else {
            return;
        };
        for (agent, id, text) in due {
            // A pause that came after the slot was written sends nothing either.
            if self.pause.is_paused() || !mailbox.send(&agent, &id, &text) {
                self.forget_letter(&id);
            } else {
                self.drop_once(&id);
            }
        }
    }

    /// A one-time plan goes with its letter.
    fn drop_once(&self, id: &str) {
        let _ = self.with_store(|data| {
            let before = data.plans.len();
            data.plans
                .retain(|p| !p.once || format!("{}-{}", p.id, p.next_due_at_ms) != id);
            Ok::<_, ()>(((), data.plans.len() != before))
        });
    }

    fn forget_letter(&self, id: &str) {
        let _ = self.with_store(|data| {
            let plan = data
                .plans
                .iter_mut()
                .find(|p| p.last_letter.as_deref() == Some(id));
            let dirty = plan.map(|p| p.last_letter = None).is_some();
            Ok::<_, ()>(((), dirty))
        });
    }

    /// Spawns the background schedule loop: called once, at the start of the server.
    pub fn start(self: &Arc<Self>, dispatcher: Arc<dyn WorkerDispatch>, mailbox: Arc<dyn Mailbox>) {
        self.attach(dispatcher, mailbox);
        let runtime = Arc::clone(self);
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_secs(TICK_INTERVAL_SECS));
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                ticker.tick().await;
                runtime.tick().await;
            }
        });
    }
}

/// Takes the slot of one plan, if it is due. `true` if the plan changed.
fn take(
    plan: &mut Plan,
    staff: &[WorkerInfo],
    busy: &HashSet<String>,
    now_ms: i64,
    due: &mut Vec<(String, String, String)>,
) -> bool {
    if !plan.enabled || plan.hold_reason.is_some() {
        return false;
    }
    let slot = plan.next_due_at_ms;
    let (late, next) = match evaluate_due(plan, now_ms) {
        DueCheck::NotDue => return false,
        // A one-time plan that is late still runs: nothing of it is made up.
        DueCheck::Late => (!plan.once, next_slot_from(&plan.schedule, slot, now_ms)),
        DueCheck::Due => (false, next_slot_after(&plan.schedule, slot, now_ms)),
    };
    let Ok(next) = next else {
        return false;
    };
    let worker = staff.iter().find(|w| w.id == plan.agent_id);
    // Never another subscription: the schedule waits for the owner to bind it anew.
    if !late && worker.is_some_and(|w| w.binding != plan.binding) {
        plan.hold_reason = Some(HoldReason::ProfileChanged);
        plan.updated_at_ms = now_ms;
        return true;
    }
    // A one-time plan stands as it is until its letter is made. A repeat, a restart between included, has
    // the same number, so it makes no second letter.
    if plan.once {
        if worker.is_some() {
            let id = format!("{}-{slot}", plan.id);
            due.push((plan.agent_id.clone(), id, plan.order.clone()));
        }
        return false;
    }
    plan.next_due_at_ms = next;
    plan.updated_at_ms = now_ms;
    if late
        || plan
            .last_letter
            .as_ref()
            .is_some_and(|id| busy.contains(id))
    {
        return true;
    }
    plan.last_run_at_ms = Some(now_ms);
    if worker.is_none() {
        // Nobody to write to: the run is shown as not sent.
        plan.last_letter = None;
        return true;
    }
    let id = format!("{}-{slot}", plan.id);
    plan.last_letter = Some(id.clone());
    due.push((plan.agent_id.clone(), id, plan.order.clone()));
    true
}
