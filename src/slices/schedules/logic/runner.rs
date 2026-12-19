//! Deterministic scheduler engine for workspace/schedules.
//!
//! Coordinates write-ahead `in_progress` persistence, pause gating, profile
//! binding verification before and after async dispatch, per-agent no-overlap
//! locking, and bounded concurrency without ever spawning loops in unit tests.

use std::{
    collections::HashSet,
    future::Future,
    pin::Pin,
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use app_core::activity::{Source, State};
use axum::http::StatusCode;
use chrono::Utc;
use serde_json::Value;

use app_platform::storage::{SliceStore, Store, StoreError};

use super::model::{
    ActiveRun, DueCheck, HoldReason, JournalEntry, PlanKind, RunOutcome, SchedulesStore,
    WorkerInfo, evaluate_due, hold_excluded, next_due_after, recover_interrupted, sanitize_summary,
    skip_overdue_after_pause, sync_ops_watch,
};

const SLICE_ID: &str = "workspace/schedules";
pub const STORE_PATH: &str = "state/schedules.json";
const TICK_INTERVAL_SECS: u64 = 15;
const MAX_CONCURRENT_RUNS: usize = 3;
const MAX_PENDING_FINISHES: usize = super::model::MAX_TOTAL_PLANS;

pub type ClockSource = Arc<dyn Fn() -> i64 + Send + Sync>;
pub type StoreSource = Arc<dyn Fn() -> SliceStore + Send + Sync>;
/// Who has left the crew (F76); the production source is the published exclusion set.
pub type ExcludedSource = Arc<dyn Fn(&str) -> bool + Send + Sync>;
pub type ActivitySink = Arc<dyn Fn(Source, &str, State) + Send + Sync>;

pub trait WorkerDispatch: Send + Sync + 'static {
    fn staff(&self) -> Result<Vec<WorkerInfo>, StatusCode>;
    fn ask<'a>(
        &'a self,
        agent: &'a str,
        binding: &'a str,
        order: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<String, StatusCode>> + Send + 'a>>;
    fn inspect<'a>(
        &'a self,
        agent: &'a str,
        binding: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<Value, StatusCode>> + Send + 'a>>;
}

pub trait PauseGate: Send + Sync + 'static {
    fn is_paused(&self) -> bool;
    fn epoch(&self) -> u64;
    fn paused_since(&self, generation: u64) -> bool;
    fn last_resumed_at_ms(&self) -> Option<i64> {
        None
    }
}

pub struct CorePauseGate;

impl PauseGate for CorePauseGate {
    fn is_paused(&self) -> bool {
        app_core::pause::is_paused()
    }

    fn epoch(&self) -> u64 {
        app_core::pause::epoch()
    }

    fn paused_since(&self, generation: u64) -> bool {
        app_core::pause::paused_since(generation)
    }

    fn last_resumed_at_ms(&self) -> Option<i64> {
        app_core::pause::last_resumed_at_ms().and_then(|ms| i64::try_from(ms).ok())
    }
}

pub fn system_now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

fn record_pause_epoch(data: &mut SchedulesStore, epoch: u64) -> bool {
    let changed = data.last_pause_epoch != Some(epoch);
    data.last_pause_epoch = Some(epoch);
    changed
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TickSummary {
    pub started: usize,
    pub skipped_paused: bool,
    pub skipped_late: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PostBindingCheck {
    Ok,
    Changed,
    Missing,
    SkillRemoved,
}

struct InFlightState {
    agents: HashSet<String>,
    plans: HashSet<String>,
}

struct InFlightGuard {
    state: Arc<Mutex<InFlightState>>,
    agent_id: String,
    plan_id: String,
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.state.lock() {
            guard.agents.remove(&self.agent_id);
            guard.plans.remove(&self.plan_id);
        }
    }
}

struct ClaimedRun {
    run_id: String,
    plan_id: String,
    agent_id: String,
    kind: PlanKind,
    binding: String,
    order: String,
    started_at_ms: i64,
    pause_epoch: u64,
    _guard: InFlightGuard,
}

/// Finished paid run whose write hit the quota. Kept in memory only and holds no order text.
/// If the buffer is full the plan keeps its persisted `in_progress`, so recover_on_start
/// marks it ambiguous and a Task stays blocked: the paid run is never repeated.
struct PendingFinish {
    run_id: String,
    plan_id: String,
    agent_id: String,
    kind: PlanKind,
    binding: String,
    started_at_ms: i64,
    finished_at_ms: i64,
    outcome: RunOutcome,
    hold: Option<HoldReason>,
    summary: Option<String>,
    disable_plan: bool,
}

pub struct Runtime {
    store_lock: Mutex<()>,
    /// Never held while calling `with_store` (lock order is store_lock -> in_flight).
    pending: Mutex<Vec<PendingFinish>>,
    in_flight: Arc<Mutex<InFlightState>>,
    dispatcher: RwLock<Option<Arc<dyn WorkerDispatch>>>,
    store: StoreSource,
    clock: ClockSource,
    pause: Arc<dyn PauseGate>,
    activity: ActivitySink,
    excluded: ExcludedSource,
    last_pause_epoch: AtomicU64,
    loop_started: AtomicBool,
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
            Arc::new(app_core::activity::report),
            None,
        )
    }

    pub fn new(
        store: StoreSource,
        clock: ClockSource,
        pause: Arc<dyn PauseGate>,
        activity: ActivitySink,
        dispatcher: Option<Arc<dyn WorkerDispatch>>,
    ) -> Self {
        let initial_pause_epoch = pause.epoch();
        Self {
            store_lock: Mutex::new(()),
            pending: Mutex::new(Vec::new()),
            in_flight: Arc::new(Mutex::new(InFlightState {
                agents: HashSet::new(),
                plans: HashSet::new(),
            })),
            dispatcher: RwLock::new(dispatcher),
            store,
            clock,
            pause,
            activity,
            excluded: Arc::new(app_core::exclusion::is_excluded),
            last_pause_epoch: AtomicU64::new(initial_pause_epoch),
            loop_started: AtomicBool::new(false),
        }
    }

    #[cfg(test)]
    pub fn with_excluded(mut self, excluded: ExcludedSource) -> Self {
        self.excluded = excluded;
        self
    }

    pub fn attach_dispatcher(&self, dispatcher: Arc<dyn WorkerDispatch>) {
        if let Ok(mut slot) = self.dispatcher.write() {
            *slot = Some(dispatcher);
        }
    }

    pub fn dispatcher(&self) -> Option<Arc<dyn WorkerDispatch>> {
        self.dispatcher.read().ok().and_then(|slot| slot.clone())
    }

    pub fn now_ms(&self) -> i64 {
        (self.clock)()
    }

    pub fn is_paused(&self) -> bool {
        self.pause.is_paused()
    }

    pub fn running_plans(&self) -> HashSet<String> {
        self.in_flight
            .lock()
            .map(|guard| guard.plans.clone())
            .unwrap_or_default()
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

    /// Recovers any persisted `in_progress` runs left behind by a prior restart.
    /// Marks their completion as unknown and blocks automatic paid retries.
    pub fn recover_on_start(&self) -> usize {
        let now_ms = self.now_ms();
        let recovered = self.with_store(|data| {
            let items = recover_interrupted(data, now_ms);
            let dirty = !items.is_empty();
            Ok::<_, ()>((items, dirty))
        });
        match recovered {
            Ok(items) => {
                for (_, agent_id) in &items {
                    (self.activity)(Source::Agent, agent_id, State::Failure);
                }
                items.len()
            }
            Err(_) => 0,
        }
    }

    /// Runs one deterministic scheduler tick at `self.now_ms()`.
    pub async fn tick_once(&self) -> TickSummary {
        let now_ms = self.now_ms();
        let drained = self.flush_pending();
        let pause_epoch = self.pause.epoch();
        if self.pause.is_paused() {
            let updated = self.with_store(|data| {
                let mut dirty = record_pause_epoch(data, pause_epoch);
                if skip_overdue_after_pause(data, now_ms) {
                    dirty = true;
                }
                Ok::<_, ()>(((), dirty))
            });
            if updated.is_ok() {
                self.last_pause_epoch.store(pause_epoch, Ordering::Release);
            }
            return TickSummary {
                started: 0,
                skipped_paused: true,
                skipped_late: 0,
            };
        }

        if !drained {
            return TickSummary::default();
        }

        let Some(dispatcher) = self.dispatcher() else {
            return TickSummary::default();
        };
        let Ok(staff) = dispatcher.staff() else {
            return TickSummary::default();
        };

        let mut skipped_late = 0usize;
        let mut offline_reports: Vec<String> = Vec::new();
        let claimed = match self.with_store(|data| {
            let mut dirty = false;
            let prev_pause_epoch = self.last_pause_epoch.load(Ordering::Acquire);
            // A stamp from the future (clock moved back) is not trustworthy.
            let resume_ms = self
                .pause
                .last_resumed_at_ms()
                .filter(|&ms| ms > 0 && ms <= now_ms);
            if let Some(ms) = resume_ms {
                dirty |= skip_overdue_after_pause(data, ms);
            } else if prev_pause_epoch != pause_epoch {
                dirty |= skip_overdue_after_pause(data, now_ms);
            }
            dirty |= record_pause_epoch(data, pause_epoch);

            if sync_ops_watch(data, &staff, now_ms) {
                dirty = true;
            }
            dirty |= hold_excluded(data, now_ms, &*self.excluded);

            let mut claims: Vec<ClaimedRun> = Vec::new();
            let mut new_journal: Vec<JournalEntry> = Vec::new();
            let mut seq = data.next_seq;

            let mut in_flight = match self.in_flight.lock() {
                Ok(g) => g,
                Err(_) => return Ok::<_, ()>((claims, dirty)),
            };

            for plan in &mut data.plans {
                if !plan.enabled || plan.hold_reason.is_some() || plan.in_progress.is_some() {
                    continue;
                }

                match evaluate_due(plan, now_ms) {
                    DueCheck::NotDue => continue,
                    DueCheck::Late => {
                        if let Ok(next) = next_due_after(&plan.schedule, now_ms) {
                            plan.next_due_at_ms = next;
                        }
                        plan.last_run_at_ms = Some(now_ms);
                        plan.last_outcome = Some(RunOutcome::SkippedLate);
                        plan.updated_at_ms = now_ms;
                        seq = seq.saturating_add(1);
                        new_journal.push(JournalEntry {
                            id: format!("run-{seq}"),
                            plan_id: plan.id.clone(),
                            agent_id: plan.agent_id.clone(),
                            kind: plan.kind,
                            started_at_ms: now_ms,
                            finished_at_ms: now_ms,
                            outcome: RunOutcome::SkippedLate,
                            ambiguous: false,
                            paid_retry_blocked: false,
                            summary: None,
                        });
                        skipped_late += 1;
                        dirty = true;
                        continue;
                    }
                    DueCheck::Due => {}
                }

                if in_flight.agents.contains(&plan.agent_id) {
                    continue;
                }

                let Some(worker) = staff.iter().find(|w| w.id == plan.agent_id) else {
                    if let Ok(next) = next_due_after(&plan.schedule, now_ms) {
                        plan.next_due_at_ms = next;
                    }
                    plan.last_run_at_ms = Some(now_ms);
                    plan.last_outcome = Some(RunOutcome::Offline);
                    plan.updated_at_ms = now_ms;
                    seq = seq.saturating_add(1);
                    new_journal.push(JournalEntry {
                        id: format!("run-{seq}"),
                        plan_id: plan.id.clone(),
                        agent_id: plan.agent_id.clone(),
                        kind: plan.kind,
                        started_at_ms: now_ms,
                        finished_at_ms: now_ms,
                        outcome: RunOutcome::Offline,
                        ambiguous: false,
                        paid_retry_blocked: false,
                        summary: None,
                    });
                    offline_reports.push(plan.agent_id.clone());
                    dirty = true;
                    continue;
                };

                if worker.binding != plan.binding {
                    plan.hold_reason = Some(HoldReason::ProfileChanged);
                    plan.last_run_at_ms = Some(now_ms);
                    plan.last_outcome = Some(RunOutcome::ProfileChanged);
                    plan.updated_at_ms = now_ms;
                    seq = seq.saturating_add(1);
                    new_journal.push(JournalEntry {
                        id: format!("run-{seq}"),
                        plan_id: plan.id.clone(),
                        agent_id: plan.agent_id.clone(),
                        kind: plan.kind,
                        started_at_ms: now_ms,
                        finished_at_ms: now_ms,
                        outcome: RunOutcome::ProfileChanged,
                        ambiguous: false,
                        paid_retry_blocked: false,
                        summary: None,
                    });
                    dirty = true;
                    continue;
                }

                if plan.kind == PlanKind::OpsWatch && !worker.has_ops_watch_skill() {
                    plan.enabled = false;
                    plan.hold_reason = Some(HoldReason::SkillRemoved);
                    plan.last_outcome = Some(RunOutcome::SkillRemoved);
                    plan.updated_at_ms = now_ms;
                    dirty = true;
                    continue;
                }

                let slot_due_at_ms = plan.next_due_at_ms;
                let next_due = match next_due_after(&plan.schedule, now_ms) {
                    Ok(ts) => ts,
                    Err(_) => continue,
                };

                seq = seq.saturating_add(1);
                let run_id = format!("run-{seq}");
                plan.next_due_at_ms = next_due;
                plan.updated_at_ms = now_ms;
                plan.in_progress = Some(ActiveRun {
                    run_id: run_id.clone(),
                    started_at_ms: now_ms,
                    slot_due_at_ms,
                    pause_epoch,
                });
                dirty = true;

                in_flight.agents.insert(plan.agent_id.clone());
                in_flight.plans.insert(plan.id.clone());
                claims.push(ClaimedRun {
                    run_id,
                    plan_id: plan.id.clone(),
                    agent_id: plan.agent_id.clone(),
                    kind: plan.kind,
                    binding: plan.binding.clone(),
                    order: plan.order.clone(),
                    started_at_ms: now_ms,
                    pause_epoch,
                    _guard: InFlightGuard {
                        state: Arc::clone(&self.in_flight),
                        agent_id: plan.agent_id.clone(),
                        plan_id: plan.id.clone(),
                    },
                });
            }

            drop(in_flight);
            data.next_seq = seq;
            for entry in new_journal {
                data.push_journal(entry);
            }
            Ok((claims, dirty))
        }) {
            Ok(claims) => {
                self.last_pause_epoch.store(pause_epoch, Ordering::Release);
                claims
            }
            Err(_) => {
                return TickSummary {
                    started: 0,
                    skipped_paused: false,
                    skipped_late,
                };
            }
        };

        for agent_id in offline_reports {
            (self.activity)(Source::Agent, &agent_id, State::Offline);
        }

        let started = claimed.len();
        if started == 0 {
            return TickSummary {
                started: 0,
                skipped_paused: false,
                skipped_late,
            };
        }

        // Execute claimed runs with bounded concurrency across distinct agents.
        let mut iter = claimed.into_iter();
        loop {
            let mut batch = Vec::with_capacity(MAX_CONCURRENT_RUNS);
            for _ in 0..MAX_CONCURRENT_RUNS {
                if let Some(item) = iter.next() {
                    batch.push(item);
                } else {
                    break;
                }
            }
            if batch.is_empty() {
                break;
            }
            let futs: Vec<_> = batch
                .into_iter()
                .map(|claim| self.execute_claim(&dispatcher, claim))
                .collect();
            join_batch(futs).await;
        }

        TickSummary {
            started,
            skipped_paused: false,
            skipped_late,
        }
    }

    async fn execute_claim(&self, dispatcher: &Arc<dyn WorkerDispatch>, claim: ClaimedRun) {
        match check_post_binding(dispatcher.as_ref(), &claim) {
            PostBindingCheck::Changed => {
                (self.activity)(Source::Agent, &claim.agent_id, State::Cancelled);
                self.finish_claim(
                    &claim,
                    RunOutcome::ProfileChanged,
                    Some(HoldReason::ProfileChanged),
                    None,
                    false,
                );
                return;
            }
            PostBindingCheck::Missing => {
                (self.activity)(Source::Agent, &claim.agent_id, State::Offline);
                self.finish_claim(&claim, RunOutcome::Offline, None, None, false);
                return;
            }
            PostBindingCheck::SkillRemoved => {
                (self.activity)(Source::Agent, &claim.agent_id, State::Cancelled);
                self.finish_claim(
                    &claim,
                    RunOutcome::SkillRemoved,
                    Some(HoldReason::SkillRemoved),
                    None,
                    true,
                );
                return;
            }
            PostBindingCheck::Ok => {}
        }

        let still_runnable = self
            .with_store(|data| {
                let Some(plan) = data.plans.iter_mut().find(|p| p.id == claim.plan_id) else {
                    return Ok::<_, ()>((false, false));
                };
                let valid = plan.enabled
                    && plan.hold_reason.is_none()
                    && plan.binding == claim.binding
                    && plan
                        .in_progress
                        .as_ref()
                        .is_some_and(|active| active.run_id == claim.run_id);
                if valid {
                    return Ok((true, false));
                }
                let mut dirty = false;
                if plan
                    .in_progress
                    .as_ref()
                    .is_some_and(|active| active.run_id == claim.run_id)
                {
                    plan.in_progress = None;
                    dirty = true;
                }
                Ok((false, dirty))
            })
            .unwrap_or(false);
        if !still_runnable {
            return;
        }

        // Final pause gate immediately before the paid dispatch.
        if self.pause.paused_since(claim.pause_epoch) {
            (self.activity)(Source::Agent, &claim.agent_id, State::Cancelled);
            self.finish_claim(&claim, RunOutcome::Paused, None, None, false);
            return;
        }

        (self.activity)(Source::Agent, &claim.agent_id, State::Working);

        let raw_result: Result<Option<String>, StatusCode> = match claim.kind {
            PlanKind::OpsWatch => dispatcher
                .inspect(&claim.agent_id, &claim.binding)
                .await
                .map(|val| summarize_inspect(&val)),
            PlanKind::Task => dispatcher
                .ask(&claim.agent_id, &claim.binding, &claim.order)
                .await
                .map(|reply| sanitize_summary(&reply)),
        };

        let (outcome, hold, summary, activity_state) = match raw_result {
            Ok(summary) => (RunOutcome::Succeeded, None, summary, State::Finished),
            Err(StatusCode::SERVICE_UNAVAILABLE | StatusCode::NOT_FOUND) => {
                (RunOutcome::Offline, None, None, State::Offline)
            }
            Err(StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) => {
                (RunOutcome::BlockedAuth, None, None, State::SignIn)
            }
            Err(StatusCode::TOO_MANY_REQUESTS) => {
                (RunOutcome::BlockedLimit, None, None, State::Limit)
            }
            Err(StatusCode::LOCKED) => (RunOutcome::Busy, None, None, State::Waiting),
            Err(StatusCode::PRECONDITION_FAILED) => (
                RunOutcome::ProfileChanged,
                Some(HoldReason::ProfileChanged),
                None,
                State::Cancelled,
            ),
            Err(StatusCode::CONFLICT) => {
                if check_post_binding(dispatcher.as_ref(), &claim) == PostBindingCheck::Changed {
                    (
                        RunOutcome::ProfileChanged,
                        Some(HoldReason::ProfileChanged),
                        None,
                        State::Cancelled,
                    )
                } else {
                    (RunOutcome::Busy, None, None, State::Waiting)
                }
            }
            Err(StatusCode::REQUEST_TIMEOUT | StatusCode::GATEWAY_TIMEOUT) => {
                let hold = (claim.kind == PlanKind::Task).then_some(HoldReason::AmbiguousFailure);
                (RunOutcome::UnknownCompletion, hold, None, State::Timeout)
            }
            Err(_) => {
                let hold = (claim.kind == PlanKind::Task).then_some(HoldReason::AmbiguousFailure);
                (RunOutcome::UnknownCompletion, hold, None, State::Failure)
            }
        };

        // Pause or binding drift after dispatch never erases an ambiguous paid Task
        // outcome; an explicit success under a new epoch becomes Paused with no summary.
        let mut disable = false;
        let (outcome, hold, summary, activity_state) =
            if matches!(hold, Some(HoldReason::AmbiguousFailure)) {
                (outcome, hold, summary, activity_state)
            } else if self.pause.paused_since(claim.pause_epoch) {
                (RunOutcome::Paused, None, None, State::Cancelled)
            } else {
                match check_post_binding(dispatcher.as_ref(), &claim) {
                    PostBindingCheck::Changed => (
                        RunOutcome::ProfileChanged,
                        Some(HoldReason::ProfileChanged),
                        None,
                        State::Cancelled,
                    ),
                    PostBindingCheck::Missing if matches!(outcome, RunOutcome::Succeeded) => {
                        (RunOutcome::Offline, None, None, State::Cancelled)
                    }
                    PostBindingCheck::SkillRemoved => {
                        disable = true;
                        (
                            RunOutcome::SkillRemoved,
                            Some(HoldReason::SkillRemoved),
                            None,
                            State::Cancelled,
                        )
                    }
                    _ => (outcome, hold, summary, activity_state),
                }
            };

        (self.activity)(Source::Agent, &claim.agent_id, activity_state);
        self.finish_claim(&claim, outcome, hold, summary, disable);
    }

    fn finish_claim(
        &self,
        claim: &ClaimedRun,
        outcome: RunOutcome,
        hold: Option<HoldReason>,
        summary: Option<String>,
        disable_plan: bool,
    ) {
        let pending = PendingFinish {
            run_id: claim.run_id.clone(),
            plan_id: claim.plan_id.clone(),
            agent_id: claim.agent_id.clone(),
            kind: claim.kind,
            binding: claim.binding.clone(),
            started_at_ms: claim.started_at_ms,
            finished_at_ms: self.now_ms(),
            outcome,
            hold,
            summary,
            disable_plan,
        };
        let stored = self.with_store(|data| Ok::<_, ()>(((), Self::apply_finish(data, &pending))));
        if matches!(stored, Err(StoreAccessError::Quota)) {
            self.stash_finish(pending);
        }
    }

    fn stash_finish(&self, item: PendingFinish) {
        if let Ok(mut queue) = self.pending.lock()
            && queue.len() < MAX_PENDING_FINISHES
            && !queue
                .iter()
                .any(|q| q.plan_id == item.plan_id && q.run_id == item.run_id)
        {
            queue.push(item);
        }
    }

    /// Retries buffered results at the start of a tick. Returns false while any remain,
    /// so the tick takes no new work. Never re-dispatches the model.
    fn flush_pending(&self) -> bool {
        let batch = {
            let Ok(mut queue) = self.pending.lock() else {
                return false;
            };
            if queue.is_empty() {
                return true;
            }
            std::mem::take(&mut *queue)
        };
        let stored = self.with_store(|data| {
            let mut dirty = false;
            for item in &batch {
                dirty |= Self::apply_finish(data, item);
            }
            Ok::<_, ()>(((), dirty))
        });
        if stored.is_ok() {
            return true;
        }
        if let Ok(mut queue) = self.pending.lock() {
            let newer = std::mem::replace(&mut *queue, batch);
            for item in newer {
                if queue.len() < MAX_PENDING_FINISHES
                    && !queue
                        .iter()
                        .any(|q| q.plan_id == item.plan_id && q.run_id == item.run_id)
                {
                    queue.push(item);
                }
            }
        }
        false
    }

    /// Idempotent per run_id: a run already journaled is not applied twice. The plan is
    /// touched only while it still owns this run (rebind and removal are respected); a
    /// missing plan still journals the outcome; an ambiguous outcome keeps its hold.
    fn apply_finish(data: &mut SchedulesStore, claim: &PendingFinish) -> bool {
        if data.journal.iter().any(|e| e.id == claim.run_id) {
            return false;
        }
        let (outcome, hold, finished_at_ms, disable_plan) = (
            claim.outcome,
            claim.hold,
            claim.finished_at_ms,
            claim.disable_plan,
        );
        let summary = claim.summary.clone();
        if let Some(plan) = data.plans.iter_mut().find(|p| p.id == claim.plan_id) {
            // The plan is touched only while it still belongs to this run and binding;
            // a rebind, edit or removal made after issuance is never rolled back.
            let owned = plan
                .in_progress
                .as_ref()
                .is_some_and(|active| active.run_id == claim.run_id);
            let current = owned && plan.binding == claim.binding;
            let unknown = owned && matches!(hold, Some(HoldReason::AmbiguousFailure));
            if owned {
                plan.in_progress = None;
                plan.updated_at_ms = finished_at_ms;
            }
            if current {
                plan.last_run_at_ms = Some(finished_at_ms);
                plan.last_outcome = Some(outcome);
                plan.last_summary = summary.clone();
                if disable_plan {
                    plan.enabled = false;
                }
                if finished_at_ms >= plan.next_due_at_ms
                    && let Ok(next) = next_due_after(&plan.schedule, finished_at_ms)
                {
                    plan.next_due_at_ms = next;
                }
            }
            if (current || unknown)
                && let Some(reason) = hold
            {
                plan.hold_reason = Some(reason);
            }
        }

        data.push_journal(JournalEntry {
            id: claim.run_id.clone(),
            plan_id: claim.plan_id.clone(),
            agent_id: claim.agent_id.clone(),
            kind: claim.kind,
            started_at_ms: claim.started_at_ms,
            finished_at_ms,
            outcome,
            ambiguous: outcome.is_ambiguous(),
            paid_retry_blocked: outcome.is_ambiguous() && claim.kind == PlanKind::Task,
            summary,
        });
        true
    }

    /// Spawns the single background schedule loop ONCE during real server startup.
    /// Never called in unit tests.
    pub fn start_once(self: &Arc<Self>, dispatcher: Arc<dyn WorkerDispatch>) {
        self.attach_dispatcher(dispatcher);
        if self.loop_started.swap(true, Ordering::AcqRel) {
            return;
        }
        self.recover_on_start();
        let runtime = Arc::clone(self);
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_secs(TICK_INTERVAL_SECS));
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                ticker.tick().await;
                runtime.tick_once().await;
            }
        });
    }
}

#[derive(Debug)]
pub enum StoreAccessError<E> {
    Domain(E),
    Quota,
    Io,
}

fn check_post_binding(dispatcher: &dyn WorkerDispatch, claim: &ClaimedRun) -> PostBindingCheck {
    let Ok(staff) = dispatcher.staff() else {
        return PostBindingCheck::Ok;
    };
    let Some(worker) = staff.iter().find(|w| w.id == claim.agent_id) else {
        return PostBindingCheck::Missing;
    };
    if worker.binding != claim.binding {
        return PostBindingCheck::Changed;
    }
    if claim.kind == PlanKind::OpsWatch && !worker.has_ops_watch_skill() {
        return PostBindingCheck::SkillRemoved;
    }
    PostBindingCheck::Ok
}

fn summarize_inspect(value: &Value) -> Option<String> {
    let status = value.get("status").and_then(Value::as_str);
    let issues = value.get("issues").and_then(Value::as_array).map(Vec::len);
    match (status, issues) {
        (Some(s), Some(n)) => sanitize_summary(&format!("{s} ({n})")),
        (Some(s), None) => sanitize_summary(s),
        (None, Some(n)) => sanitize_summary(&format!("issues:{n}")),
        (None, None) => None,
    }
}

async fn join_batch<F: Future<Output = ()>>(futs: Vec<F>) {
    let mut iter = futs.into_iter();
    match (iter.next(), iter.next(), iter.next()) {
        (Some(a), Some(b), Some(c)) => {
            let _ = tokio::join!(a, b, c);
        }
        (Some(a), Some(b), None) => {
            let _ = tokio::join!(a, b);
        }
        (Some(a), None, None) => {
            a.await;
        }
        _ => {}
    }
}
