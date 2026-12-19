use std::collections::{BTreeMap, BTreeSet};

use app_core::activity::{Signal, Source, State};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const WATCH_SKILL: &str = "ops-task-watch";
pub const DEFAULT_TIMEOUT_MS: u64 = 10 * 60 * 1_000;
pub const DEFAULT_INTERVAL_MS: u64 = 10 * 60 * 1_000;
pub const MIN_TIMEOUT_MS: u64 = 60_000;
pub const MAX_TIMEOUT_MS: u64 = 24 * 60 * 60 * 1_000;
const MAX_HISTORY: usize = 20;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkingSet {
    #[serde(default)]
    pub members: Vec<MemberInfo>,
    #[serde(default)]
    pub subscriptions: Vec<SubscriptionInfo>,
    #[serde(default)]
    pub machines: Vec<MachineInfo>,
    #[serde(default)]
    pub tasks: Vec<TaskInfo>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemberInfo {
    pub id: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub manager_id: Option<String>,
    #[serde(default)]
    pub subscription_id: Option<String>,
    #[serde(default)]
    pub skills: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionInfo {
    pub id: String,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub machine_id: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineInfo {
    pub id: String,
    #[serde(default)]
    pub online: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskInfo {
    pub id: String,
    #[serde(default)]
    pub owner_ids: Vec<String>,
    #[serde(default)]
    pub status: String,
}

impl WorkingSet {
    pub fn from_value(value: Value) -> Option<Self> {
        serde_json::from_value(value).ok()
    }

    fn member(&self, id: &str) -> Option<&MemberInfo> {
        self.members.iter().find(|m| m.id == id)
    }

    fn machine_for_agent(&self, agent_id: &str) -> Option<&str> {
        let sub_id = self.member(agent_id)?.subscription_id.as_deref()?;
        self.subscriptions
            .iter()
            .find(|s| s.id == sub_id)?
            .machine_id
            .as_deref()
    }

    fn active_tasks_for_agent(&self, agent_id: &str) -> Vec<String> {
        self.tasks
            .iter()
            .filter(|t| t.status == "active" && t.owner_ids.iter().any(|o| o == agent_id))
            .map(|t| t.id.clone())
            .collect()
    }

    fn task_owners(&self, task_id: &str) -> Vec<&str> {
        self.tasks
            .iter()
            .find(|t| t.id == task_id)
            .map(|t| t.owner_ids.iter().map(String::as_str).collect())
            .unwrap_or_default()
    }

    fn manager_for_agent(&self, agent_id: &str) -> Option<&str> {
        let manager = self.member(agent_id)?.manager_id.as_deref()?;
        if manager.is_empty() || manager == agent_id {
            return None;
        }
        Some(manager)
    }

    fn manager_for_task(&self, task_id: &str) -> Option<&str> {
        for owner in self.task_owners(task_id) {
            if let Some(manager) = self.manager_for_agent(owner) {
                return Some(manager);
            }
        }
        None
    }

    fn active_tasks_on_machine(&self, machine_id: &str) -> Vec<String> {
        let mut tasks = BTreeSet::new();
        for member in &self.members {
            if member.kind == "agent" && self.machine_for_agent(&member.id) == Some(machine_id) {
                for task_id in self.active_tasks_for_agent(&member.id) {
                    tasks.insert(task_id);
                }
            }
        }
        tasks.into_iter().collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignalSource {
    Agent,
    Terminal,
    Subscription,
    Machine,
    Phone,
    Queue,
    Test,
}

impl From<Source> for SignalSource {
    fn from(value: Source) -> Self {
        match value {
            Source::Agent => Self::Agent,
            Source::Terminal => Self::Terminal,
            Source::Subscription => Self::Subscription,
            Source::Machine => Self::Machine,
            Source::Phone => Self::Phone,
            Source::Queue => Self::Queue,
            Source::Test => Self::Test,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignalState {
    Waiting,
    Working,
    Progress,
    Finished,
    Cancelled,
    Offline,
    Timeout,
    SignIn,
    Limit,
    Failure,
    UpdatePrompt,
    Recovered,
}

impl From<State> for SignalState {
    fn from(value: State) -> Self {
        match value {
            State::Waiting => Self::Waiting,
            State::Working => Self::Working,
            State::Progress => Self::Progress,
            State::Finished => Self::Finished,
            State::Cancelled => Self::Cancelled,
            State::Offline => Self::Offline,
            State::Timeout => Self::Timeout,
            State::SignIn => Self::SignIn,
            State::Limit => Self::Limit,
            State::Failure => Self::Failure,
            State::UpdatePrompt => Self::UpdatePrompt,
            State::Recovered => Self::Recovered,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueKind {
    AgentSilent,
    AgentTimeout,
    AgentFailure,
    AgentOffline,
    TestStuck,
    TestFailed,
    TerminalClosed,
    TerminalError,
    MachineOffline,
    MachineError,
    PhoneOffline,
    PhoneError,
    SubscriptionUnavailable,
    SubscriptionLimit,
    SignInRequired,
    UpdatePrompt,
    QueueBlocked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueStatus {
    Active,
    Recovered,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryStatus {
    Unverified,
    ManualRequired,
    Verified,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryAction {
    InspectAndNudge,
    ReopenTerminal,
    RestoreMachine,
    CheckPhone,
    ReviewSubscription,
    ConfirmPrompt,
    SignIn,
    InspectTest,
    InspectQueue,
    EscalateToOwner,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EscalationLevel {
    Operator,
    Manager,
    Owner,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WatchStatus {
    NotHired,
    Idle,
    Ok,
    Attention,
    Escalated,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recovery {
    pub status: RecoveryStatus,
    pub action: RecoveryAction,
    pub auto_allowed: bool,
    pub paid_repeat_blocked: bool,
    pub manual_required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verified_at: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Escalation {
    pub level: EscalationLevel,
    pub step: u32,
    pub target: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Issue {
    pub id: String,
    pub kind: IssueKind,
    pub source: SignalSource,
    pub subject: String,
    pub state: SignalState,
    pub status: IssueStatus,
    pub since: u64,
    pub first_seen_at: u64,
    pub last_seen_at: u64,
    pub last_fault_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_confirmed_progress: Option<u64>,
    pub occurrences: u32,
    pub observation_lost: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub task_ids: Vec<String>,
    pub recovery: Recovery,
    pub escalation: Escalation,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatcherState {
    pub operator_id: String,
    #[serde(default)]
    pub last_check: Option<u64>,
    #[serde(default)]
    pub next_check: Option<u64>,
    #[serde(default)]
    pub last_confirmed_progress: Option<u64>,
    #[serde(default)]
    pub issues: BTreeMap<String, Issue>,
    #[serde(default)]
    pub history: Vec<Issue>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OperationsStore {
    #[serde(default)]
    pub watchers: BTreeMap<String, WatcherState>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchReport {
    pub hired: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operator_id: Option<String>,
    pub status: WatchStatus,
    pub timeout_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_check: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_check: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_confirmed_progress: Option<u64>,
    pub issues: Vec<Issue>,
    #[serde(default)]
    pub history: Vec<Issue>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InspectError {
    NotHired,
}

pub fn clamp_duration(value: Option<u64>, default_ms: u64) -> u64 {
    value
        .unwrap_or(default_ms)
        .clamp(MIN_TIMEOUT_MS, MAX_TIMEOUT_MS)
}

/// Work that was running before a pause cannot have been silent during it: a running or
/// progressing signal counts as seen at the resume, so the silence timer starts there.
pub fn after_resume(signals: &mut [Signal], resumed_at_ms: Option<u64>) {
    let Some(resumed) = resumed_at_ms else { return };
    for signal in signals {
        if matches!(signal.state, State::Working | State::Progress) {
            signal.at_ms = signal.at_ms.max(resumed);
        }
    }
}

/// An issue that was open before a pause did not grow older during it: its age, and with it the
/// escalation level, continues from the resume. Applied once, at the first check after it.
pub fn shift_issues_after_resume(store: &mut OperationsStore, resumed_at_ms: Option<u64>) {
    let Some(resumed) = resumed_at_ms else { return };
    for state in store.watchers.values_mut() {
        for issue in state.issues.values_mut() {
            if issue.last_seen_at < resumed {
                issue.since = issue.since.saturating_add(resumed - issue.last_seen_at);
                issue.last_seen_at = resumed;
            }
        }
    }
}

pub fn find_operator(working_set: &WorkingSet, requested: Option<&str>) -> Option<String> {
    let is_watcher = |member: &MemberInfo| {
        member.kind == "agent" && member.skills.iter().any(|skill| skill == WATCH_SKILL)
    };
    if let Some(target) = requested {
        return working_set
            .members
            .iter()
            .find(|m| m.id == target && is_watcher(m))
            .map(|m| m.id.clone());
    }
    working_set
        .members
        .iter()
        .find(|m| is_watcher(m))
        .map(|m| m.id.clone())
}

pub fn read_report(
    store: &OperationsStore,
    working_set: Option<&WorkingSet>,
    requested_member: Option<&str>,
    timeout_ms: u64,
) -> WatchReport {
    let Some(operator_id) = working_set.and_then(|ws| find_operator(ws, requested_member)) else {
        return WatchReport {
            hired: false,
            operator_id: None,
            status: WatchStatus::NotHired,
            timeout_ms,
            last_check: None,
            next_check: None,
            last_confirmed_progress: None,
            issues: Vec::new(),
            history: Vec::new(),
        };
    };

    match store.watchers.get(&operator_id) {
        Some(state) => report_from_state(state, timeout_ms),
        None => WatchReport {
            hired: true,
            operator_id: Some(operator_id),
            status: WatchStatus::Idle,
            timeout_ms,
            last_check: None,
            next_check: None,
            last_confirmed_progress: None,
            issues: Vec::new(),
            history: Vec::new(),
        },
    }
}

struct Observation {
    id: String,
    kind: IssueKind,
    source: SignalSource,
    subject: String,
    state: SignalState,
    since: u64,
    fault_at: u64,
    last_confirmed_progress: Option<u64>,
    task_ids: Vec<String>,
    recovery_action: RecoveryAction,
    manual_required: bool,
    paid_repeat_blocked: bool,
    manager_id: Option<String>,
}

pub fn inspect(
    store: &mut OperationsStore,
    working_set: &WorkingSet,
    signals: &[Signal],
    now_ms: u64,
    requested_member: Option<&str>,
    timeout_ms: u64,
    interval_ms: u64,
) -> Result<WatchReport, InspectError> {
    let operator_id = find_operator(working_set, requested_member).ok_or(InspectError::NotHired)?;
    let timeout_ms = clamp_duration(Some(timeout_ms), DEFAULT_TIMEOUT_MS);
    let interval_ms = clamp_duration(Some(interval_ms), DEFAULT_INTERVAL_MS);

    let mut by_key: BTreeMap<(Source, String), &Signal> = BTreeMap::new();
    for signal in signals {
        by_key
            .entry((signal.source, signal.subject.clone()))
            .and_modify(|existing| {
                if signal.at_ms >= existing.at_ms {
                    *existing = signal;
                }
            })
            .or_insert(signal);
    }

    let mut offline_machines: BTreeSet<String> = BTreeSet::new();
    for ((source, subject), signal) in &by_key {
        if *source == Source::Machine
            && matches!(
                signal.state,
                State::Offline | State::Failure | State::Timeout
            )
        {
            offline_machines.insert(subject.clone());
        }
    }
    for machine in &working_set.machines {
        if !machine.online {
            let recovered = by_key
                .get(&(Source::Machine, machine.id.clone()))
                .is_some_and(|s| s.state == State::Recovered);
            if !recovered {
                offline_machines.insert(machine.id.clone());
            }
        }
    }

    let mut observed: BTreeMap<String, Observation> = BTreeMap::new();
    let mut global_progress: Option<u64> = None;

    for signal in by_key.values() {
        if matches!(
            signal.state,
            State::Working | State::Progress | State::Finished | State::Recovered
        ) {
            global_progress = Some(global_progress.map_or(signal.at_ms, |v| v.max(signal.at_ms)));
        }
    }

    // 1. Reduce signals from app_core::activity
    for signal in by_key.values() {
        match signal.source {
            Source::Agent => {
                if let Some(obs) = reduce_agent(
                    signal,
                    &by_key,
                    working_set,
                    &offline_machines,
                    now_ms,
                    timeout_ms,
                ) {
                    observed.insert(obs.id.clone(), obs);
                }
            }
            Source::Terminal => {
                if let Some(obs) = reduce_terminal(signal, &by_key, working_set) {
                    observed.insert(obs.id.clone(), obs);
                }
            }
            Source::Subscription => {
                if let Some(obs) = reduce_subscription(signal, working_set) {
                    observed.insert(obs.id.clone(), obs);
                }
            }
            Source::Machine => {
                if let Some(obs) = reduce_machine(signal, working_set) {
                    observed.insert(obs.id.clone(), obs);
                }
            }
            Source::Phone => {
                if let Some(obs) = reduce_phone(signal) {
                    observed.insert(obs.id.clone(), obs);
                }
            }
            Source::Queue => {
                if let Some(obs) = reduce_queue(signal, working_set) {
                    observed.insert(obs.id.clone(), obs);
                }
            }
            Source::Test => {
                if let Some(obs) = reduce_test(signal, &by_key, working_set, now_ms, timeout_ms) {
                    observed.insert(obs.id.clone(), obs);
                }
            }
        }
    }

    // 2. Working-set structural blockers for active work when no explicit recovery signal overrides them
    for machine in &working_set.machines {
        if !machine.online {
            let active_tasks = working_set.active_tasks_on_machine(&machine.id);
            let id = format!("machine:{}", machine.id);
            let recovered = by_key
                .get(&(Source::Machine, machine.id.clone()))
                .is_some_and(|s| s.state == State::Recovered);
            if !active_tasks.is_empty() && !recovered && !observed.contains_key(&id) {
                observed.insert(
                    id.clone(),
                    Observation {
                        id,
                        kind: IssueKind::MachineOffline,
                        source: SignalSource::Machine,
                        subject: machine.id.clone(),
                        state: SignalState::Offline,
                        since: now_ms,
                        fault_at: now_ms,
                        last_confirmed_progress: None,
                        task_ids: active_tasks,
                        recovery_action: RecoveryAction::RestoreMachine,
                        manual_required: false,
                        paid_repeat_blocked: true,
                        manager_id: None,
                    },
                );
            }
        }
    }

    for member in &working_set.members {
        if member.kind != "agent" {
            continue;
        }
        let Some(sub_id) = member.subscription_id.as_deref() else {
            continue;
        };
        let disabled = working_set
            .subscriptions
            .iter()
            .find(|s| s.id == sub_id)
            .is_some_and(|s| !s.enabled);
        if !disabled {
            continue;
        }
        let active_tasks = working_set.active_tasks_for_agent(&member.id);
        let id = format!("subscription:{}", member.id);
        let recovered = by_key
            .get(&(Source::Subscription, member.id.clone()))
            .is_some_and(|s| s.state == State::Recovered);
        if !active_tasks.is_empty() && !recovered && !observed.contains_key(&id) {
            observed.insert(
                id.clone(),
                Observation {
                    id,
                    kind: IssueKind::SubscriptionUnavailable,
                    source: SignalSource::Subscription,
                    subject: member.id.clone(),
                    state: SignalState::Offline,
                    since: now_ms,
                    fault_at: now_ms,
                    last_confirmed_progress: agent_progress(&member.id, &by_key),
                    task_ids: active_tasks,
                    recovery_action: RecoveryAction::ReviewSubscription,
                    manual_required: true,
                    paid_repeat_blocked: true,
                    manager_id: working_set.manager_for_agent(&member.id).map(str::to_owned),
                },
            );
        }
    }

    let state = store
        .watchers
        .entry(operator_id.clone())
        .or_insert_with(|| WatcherState {
            operator_id: operator_id.clone(),
            ..WatcherState::default()
        });
    state.operator_id = operator_id.clone();
    state.last_check = Some(now_ms);
    state.next_check = Some(now_ms.saturating_add(interval_ms));
    if let Some(progress) = global_progress {
        state.last_confirmed_progress = Some(
            state
                .last_confirmed_progress
                .map_or(progress, |prev| prev.max(progress)),
        );
    }

    // 3. Reconcile previously open issues: verify explicit recovery or preserve unconfirmed issue
    let existing_ids: Vec<String> = state.issues.keys().cloned().collect();
    for id in existing_ids {
        if observed.contains_key(&id) {
            continue;
        }
        let Some(existing) = state.issues.get(&id).cloned() else {
            continue;
        };
        if let Some(verified_at) = explicit_recovery_at(&existing, &by_key, now_ms, timeout_ms) {
            let mut resolved = existing;
            resolved.status = IssueStatus::Recovered;
            resolved.last_seen_at = now_ms;
            resolved.observation_lost = false;
            resolved.last_confirmed_progress = Some(
                resolved
                    .last_confirmed_progress
                    .map_or(verified_at, |prev| prev.max(verified_at)),
            );
            resolved.recovery.status = RecoveryStatus::Verified;
            resolved.recovery.verified_at = Some(verified_at);
            state.issues.remove(&id);
            state.history.insert(0, resolved);
            state.history.truncate(MAX_HISTORY);
        } else if let Some(issue) = state.issues.get_mut(&id) {
            // No fake successes: without an explicit recovery signal the issue stays active.
            issue.last_seen_at = now_ms;
            issue.occurrences = issue.occurrences.saturating_add(1);
            issue.observation_lost = !has_current_signal(issue, &by_key);
            if let Some(progress) = current_progress_for_issue(issue, &by_key) {
                issue.last_confirmed_progress = Some(
                    issue
                        .last_confirmed_progress
                        .map_or(progress, |prev| prev.max(progress)),
                );
            }
            let manager = manager_for_issue(issue, working_set);
            issue.escalation = compute_escalation(
                issue.recovery.manual_required,
                issue.occurrences,
                now_ms.saturating_sub(issue.since),
                timeout_ms,
                &operator_id,
                manager,
                &issue.subject,
            );
        }
    }

    // 4. Insert or deduplicate currently observed issues
    for (id, obs) in observed {
        if let Some(existing) = state.issues.get_mut(&id) {
            existing.kind = obs.kind;
            existing.state = obs.state;
            existing.status = IssueStatus::Active;
            existing.since = existing.since.min(obs.since);
            existing.last_seen_at = now_ms;
            existing.last_fault_at = existing.last_fault_at.max(obs.fault_at);
            existing.occurrences = existing.occurrences.saturating_add(1);
            existing.observation_lost = false;
            existing.task_ids = obs.task_ids;
            if let Some(progress) = obs.last_confirmed_progress {
                existing.last_confirmed_progress = Some(
                    existing
                        .last_confirmed_progress
                        .map_or(progress, |prev| prev.max(progress)),
                );
            }
            existing.recovery = Recovery {
                status: if obs.manual_required {
                    RecoveryStatus::ManualRequired
                } else {
                    RecoveryStatus::Unverified
                },
                action: obs.recovery_action,
                auto_allowed: false,
                paid_repeat_blocked: obs.paid_repeat_blocked,
                manual_required: obs.manual_required,
                verified_at: None,
            };
            existing.escalation = compute_escalation(
                obs.manual_required,
                existing.occurrences,
                now_ms.saturating_sub(existing.since),
                timeout_ms,
                &operator_id,
                obs.manager_id.as_deref(),
                &existing.subject,
            );
        } else {
            let escalation = compute_escalation(
                obs.manual_required,
                1,
                now_ms.saturating_sub(obs.since),
                timeout_ms,
                &operator_id,
                obs.manager_id.as_deref(),
                &obs.subject,
            );
            state.issues.insert(
                id.clone(),
                Issue {
                    id,
                    kind: obs.kind,
                    source: obs.source,
                    subject: obs.subject,
                    state: obs.state,
                    status: IssueStatus::Active,
                    since: obs.since,
                    first_seen_at: now_ms,
                    last_seen_at: now_ms,
                    last_fault_at: obs.fault_at,
                    last_confirmed_progress: obs.last_confirmed_progress,
                    occurrences: 1,
                    observation_lost: false,
                    task_ids: obs.task_ids,
                    recovery: Recovery {
                        status: if obs.manual_required {
                            RecoveryStatus::ManualRequired
                        } else {
                            RecoveryStatus::Unverified
                        },
                        action: obs.recovery_action,
                        auto_allowed: false,
                        paid_repeat_blocked: obs.paid_repeat_blocked,
                        manual_required: obs.manual_required,
                        verified_at: None,
                    },
                    escalation,
                },
            );
        }
    }

    Ok(report_from_state(state, timeout_ms))
}

fn report_from_state(state: &WatcherState, timeout_ms: u64) -> WatchReport {
    let mut issues: Vec<Issue> = state.issues.values().cloned().collect();
    issues.sort_by(|a, b| {
        b.escalation
            .level
            .cmp(&a.escalation.level)
            .then_with(|| a.first_seen_at.cmp(&b.first_seen_at))
            .then_with(|| a.id.cmp(&b.id))
    });

    let status = if state.last_check.is_none() {
        WatchStatus::Idle
    } else if issues.is_empty() {
        WatchStatus::Ok
    } else if issues
        .iter()
        .any(|i| i.escalation.level >= EscalationLevel::Manager)
    {
        WatchStatus::Escalated
    } else {
        WatchStatus::Attention
    };

    WatchReport {
        hired: true,
        operator_id: Some(state.operator_id.clone()),
        status,
        timeout_ms,
        last_check: state.last_check,
        next_check: state.next_check,
        last_confirmed_progress: state.last_confirmed_progress,
        issues,
        history: state.history.clone(),
    }
}

fn agent_progress(agent_id: &str, by_key: &BTreeMap<(Source, String), &Signal>) -> Option<u64> {
    let agent = by_key
        .get(&(Source::Agent, agent_id.to_owned()))
        .filter(|s| {
            matches!(
                s.state,
                State::Working | State::Progress | State::Finished | State::Recovered
            )
        })
        .map(|s| s.at_ms);
    let terminal = by_key
        .get(&(Source::Terminal, agent_id.to_owned()))
        .filter(|s| matches!(s.state, State::Working | State::Progress | State::Recovered))
        .map(|s| s.at_ms);
    match (agent, terminal) {
        (Some(a), Some(t)) => Some(a.max(t)),
        (a, t) => a.or(t),
    }
}

fn queue_waiting(agent_id: &str, by_key: &BTreeMap<(Source, String), &Signal>) -> bool {
    by_key
        .get(&(Source::Queue, agent_id.to_owned()))
        .is_some_and(|s| s.state == State::Waiting)
}

fn queue_end_ms(agent_id: &str, by_key: &BTreeMap<(Source, String), &Signal>) -> Option<u64> {
    by_key
        .get(&(Source::Queue, agent_id.to_owned()))
        .filter(|s| {
            matches!(
                s.state,
                State::Finished | State::Cancelled | State::Recovered
            )
        })
        .map(|s| s.at_ms)
}

fn reduce_agent(
    signal: &Signal,
    by_key: &BTreeMap<(Source, String), &Signal>,
    working_set: &WorkingSet,
    offline_machines: &BTreeSet<String>,
    now_ms: u64,
    timeout_ms: u64,
) -> Option<Observation> {
    if working_set
        .member(&signal.subject)
        .is_some_and(|m| m.kind == "human")
    {
        return None;
    }

    let agent_id = &signal.subject;
    let progress = agent_progress(agent_id, by_key);
    let task_ids = working_set.active_tasks_for_agent(agent_id);
    let manager_id = working_set.manager_for_agent(agent_id).map(str::to_owned);

    match signal.state {
        // Waiting for user instructions or finished/cancelled/recovered is never a failure.
        State::Waiting | State::Finished | State::Cancelled | State::Recovered => None,
        State::Working | State::Progress => {
            if queue_waiting(agent_id, by_key) {
                return None;
            }
            if working_set
                .machine_for_agent(agent_id)
                .is_some_and(|machine_id| offline_machines.contains(machine_id))
            {
                return None;
            }
            let last_activity = progress.unwrap_or(signal.at_ms);
            let baseline = queue_end_ms(agent_id, by_key)
                .map_or(last_activity, |q_end| last_activity.max(q_end));
            if now_ms.saturating_sub(baseline) < timeout_ms {
                return None;
            }
            Some(Observation {
                id: format!("agent-silent:{agent_id}"),
                kind: IssueKind::AgentSilent,
                source: SignalSource::Agent,
                subject: agent_id.clone(),
                state: signal.state.into(),
                since: baseline,
                fault_at: now_ms,
                last_confirmed_progress: Some(last_activity),
                task_ids,
                recovery_action: RecoveryAction::InspectAndNudge,
                manual_required: false,
                paid_repeat_blocked: true,
                manager_id,
            })
        }
        State::Timeout => Some(Observation {
            id: format!("agent-timeout:{agent_id}"),
            kind: IssueKind::AgentTimeout,
            source: SignalSource::Agent,
            subject: agent_id.clone(),
            state: SignalState::Timeout,
            since: signal.since_ms,
            fault_at: signal.at_ms,
            last_confirmed_progress: progress,
            task_ids,
            recovery_action: RecoveryAction::InspectAndNudge,
            manual_required: false,
            paid_repeat_blocked: true,
            manager_id,
        }),
        State::Failure => Some(Observation {
            id: format!("agent-failure:{agent_id}"),
            kind: IssueKind::AgentFailure,
            source: SignalSource::Agent,
            subject: agent_id.clone(),
            state: SignalState::Failure,
            since: signal.since_ms,
            fault_at: signal.at_ms,
            last_confirmed_progress: progress,
            task_ids,
            recovery_action: RecoveryAction::EscalateToOwner,
            manual_required: false,
            paid_repeat_blocked: true,
            manager_id,
        }),
        State::Offline => Some(Observation {
            id: format!("agent-offline:{agent_id}"),
            kind: IssueKind::AgentOffline,
            source: SignalSource::Agent,
            subject: agent_id.clone(),
            state: SignalState::Offline,
            since: signal.since_ms,
            fault_at: signal.at_ms,
            last_confirmed_progress: progress,
            task_ids,
            recovery_action: RecoveryAction::InspectAndNudge,
            manual_required: false,
            paid_repeat_blocked: true,
            manager_id,
        }),
        State::SignIn => Some(Observation {
            id: format!("agent-signin:{agent_id}"),
            kind: IssueKind::SignInRequired,
            source: SignalSource::Agent,
            subject: agent_id.clone(),
            state: SignalState::SignIn,
            since: signal.since_ms,
            fault_at: signal.at_ms,
            last_confirmed_progress: progress,
            task_ids,
            recovery_action: RecoveryAction::SignIn,
            manual_required: true,
            paid_repeat_blocked: true,
            manager_id,
        }),
        State::Limit => Some(Observation {
            id: format!("agent-limit:{agent_id}"),
            kind: IssueKind::SubscriptionLimit,
            source: SignalSource::Agent,
            subject: agent_id.clone(),
            state: SignalState::Limit,
            since: signal.since_ms,
            fault_at: signal.at_ms,
            last_confirmed_progress: progress,
            task_ids,
            recovery_action: RecoveryAction::ReviewSubscription,
            manual_required: true,
            paid_repeat_blocked: true,
            manager_id,
        }),
        State::UpdatePrompt => Some(Observation {
            id: format!("agent-prompt:{agent_id}"),
            kind: IssueKind::UpdatePrompt,
            source: SignalSource::Agent,
            subject: agent_id.clone(),
            state: SignalState::UpdatePrompt,
            since: signal.since_ms,
            fault_at: signal.at_ms,
            last_confirmed_progress: progress,
            task_ids,
            recovery_action: RecoveryAction::ConfirmPrompt,
            manual_required: true,
            paid_repeat_blocked: true,
            manager_id,
        }),
    }
}

fn reduce_terminal(
    signal: &Signal,
    by_key: &BTreeMap<(Source, String), &Signal>,
    working_set: &WorkingSet,
) -> Option<Observation> {
    let agent_id = &signal.subject;
    let progress = agent_progress(agent_id, by_key);
    let task_ids = working_set.active_tasks_for_agent(agent_id);
    let manager_id = working_set.manager_for_agent(agent_id).map(str::to_owned);

    match signal.state {
        State::Waiting
        | State::Working
        | State::Progress
        | State::Finished
        | State::Cancelled
        | State::Recovered => None,
        State::Offline => Some(Observation {
            id: format!("terminal-closed:{agent_id}"),
            kind: IssueKind::TerminalClosed,
            source: SignalSource::Terminal,
            subject: agent_id.clone(),
            state: SignalState::Offline,
            since: signal.since_ms,
            fault_at: signal.at_ms,
            last_confirmed_progress: progress,
            task_ids,
            recovery_action: RecoveryAction::ReopenTerminal,
            manual_required: false,
            paid_repeat_blocked: true,
            manager_id,
        }),
        State::Failure | State::Timeout => Some(Observation {
            id: format!("terminal-error:{agent_id}"),
            kind: IssueKind::TerminalError,
            source: SignalSource::Terminal,
            subject: agent_id.clone(),
            state: signal.state.into(),
            since: signal.since_ms,
            fault_at: signal.at_ms,
            last_confirmed_progress: progress,
            task_ids,
            recovery_action: RecoveryAction::ReopenTerminal,
            manual_required: false,
            paid_repeat_blocked: true,
            manager_id,
        }),
        State::UpdatePrompt => Some(Observation {
            id: format!("terminal-prompt:{agent_id}"),
            kind: IssueKind::UpdatePrompt,
            source: SignalSource::Terminal,
            subject: agent_id.clone(),
            state: SignalState::UpdatePrompt,
            since: signal.since_ms,
            fault_at: signal.at_ms,
            last_confirmed_progress: progress,
            task_ids,
            recovery_action: RecoveryAction::ConfirmPrompt,
            manual_required: true,
            paid_repeat_blocked: true,
            manager_id,
        }),
        State::SignIn => Some(Observation {
            id: format!("terminal-signin:{agent_id}"),
            kind: IssueKind::SignInRequired,
            source: SignalSource::Terminal,
            subject: agent_id.clone(),
            state: SignalState::SignIn,
            since: signal.since_ms,
            fault_at: signal.at_ms,
            last_confirmed_progress: progress,
            task_ids,
            recovery_action: RecoveryAction::SignIn,
            manual_required: true,
            paid_repeat_blocked: true,
            manager_id,
        }),
        State::Limit => Some(Observation {
            id: format!("terminal-limit:{agent_id}"),
            kind: IssueKind::SubscriptionLimit,
            source: SignalSource::Terminal,
            subject: agent_id.clone(),
            state: SignalState::Limit,
            since: signal.since_ms,
            fault_at: signal.at_ms,
            last_confirmed_progress: progress,
            task_ids,
            recovery_action: RecoveryAction::ReviewSubscription,
            manual_required: true,
            paid_repeat_blocked: true,
            manager_id,
        }),
    }
}

fn reduce_subscription(signal: &Signal, working_set: &WorkingSet) -> Option<Observation> {
    let agent_id = &signal.subject;
    let task_ids = working_set.active_tasks_for_agent(agent_id);
    let manager_id = working_set.manager_for_agent(agent_id).map(str::to_owned);

    let (kind, action) = match signal.state {
        State::Waiting
        | State::Working
        | State::Progress
        | State::Finished
        | State::Cancelled
        | State::Recovered => return None,
        State::SignIn => (IssueKind::SignInRequired, RecoveryAction::SignIn),
        State::Limit => (
            IssueKind::SubscriptionLimit,
            RecoveryAction::ReviewSubscription,
        ),
        State::UpdatePrompt => (IssueKind::UpdatePrompt, RecoveryAction::ConfirmPrompt),
        State::Offline | State::Timeout | State::Failure => (
            IssueKind::SubscriptionUnavailable,
            RecoveryAction::ReviewSubscription,
        ),
    };

    Some(Observation {
        id: format!("subscription:{agent_id}"),
        kind,
        source: SignalSource::Subscription,
        subject: agent_id.clone(),
        state: signal.state.into(),
        since: signal.since_ms,
        fault_at: signal.at_ms,
        last_confirmed_progress: None,
        task_ids,
        recovery_action: action,
        manual_required: true,
        paid_repeat_blocked: true,
        manager_id,
    })
}

fn reduce_machine(signal: &Signal, working_set: &WorkingSet) -> Option<Observation> {
    let machine_id = &signal.subject;
    let (kind, action, manual_required) = match signal.state {
        State::Waiting
        | State::Working
        | State::Progress
        | State::Finished
        | State::Cancelled
        | State::Recovered => return None,
        State::Offline => (
            IssueKind::MachineOffline,
            RecoveryAction::RestoreMachine,
            false,
        ),
        State::Failure | State::Timeout | State::Limit => (
            IssueKind::MachineError,
            RecoveryAction::RestoreMachine,
            false,
        ),
        State::SignIn => (IssueKind::SignInRequired, RecoveryAction::SignIn, true),
        State::UpdatePrompt => (IssueKind::UpdatePrompt, RecoveryAction::ConfirmPrompt, true),
    };

    Some(Observation {
        id: format!("machine:{machine_id}"),
        kind,
        source: SignalSource::Machine,
        subject: machine_id.clone(),
        state: signal.state.into(),
        since: signal.since_ms,
        fault_at: signal.at_ms,
        last_confirmed_progress: None,
        task_ids: working_set.active_tasks_on_machine(machine_id),
        recovery_action: action,
        manual_required,
        paid_repeat_blocked: true,
        manager_id: None,
    })
}

fn reduce_phone(signal: &Signal) -> Option<Observation> {
    let phone_id = &signal.subject;
    let (kind, action) = match signal.state {
        State::Waiting
        | State::Working
        | State::Progress
        | State::Finished
        | State::Cancelled
        | State::Recovered => return None,
        State::Offline => (IssueKind::PhoneOffline, RecoveryAction::CheckPhone),
        State::SignIn => (IssueKind::SignInRequired, RecoveryAction::SignIn),
        State::UpdatePrompt => (IssueKind::UpdatePrompt, RecoveryAction::ConfirmPrompt),
        State::Failure | State::Timeout | State::Limit => {
            (IssueKind::PhoneError, RecoveryAction::CheckPhone)
        }
    };

    Some(Observation {
        id: format!("phone:{phone_id}"),
        kind,
        source: SignalSource::Phone,
        subject: phone_id.clone(),
        state: signal.state.into(),
        since: signal.since_ms,
        fault_at: signal.at_ms,
        last_confirmed_progress: None,
        task_ids: Vec::new(),
        recovery_action: action,
        manual_required: true,
        paid_repeat_blocked: true,
        manager_id: None,
    })
}

fn reduce_queue(signal: &Signal, working_set: &WorkingSet) -> Option<Observation> {
    let agent_id = &signal.subject;
    match signal.state {
        State::Waiting
        | State::Working
        | State::Progress
        | State::Finished
        | State::Cancelled
        | State::Recovered => None,
        State::Offline | State::Timeout | State::Failure | State::Limit => Some(Observation {
            id: format!("queue:{agent_id}"),
            kind: IssueKind::QueueBlocked,
            source: SignalSource::Queue,
            subject: agent_id.clone(),
            state: signal.state.into(),
            since: signal.since_ms,
            fault_at: signal.at_ms,
            last_confirmed_progress: None,
            task_ids: working_set.active_tasks_for_agent(agent_id),
            recovery_action: RecoveryAction::InspectQueue,
            manual_required: false,
            paid_repeat_blocked: true,
            manager_id: working_set.manager_for_agent(agent_id).map(str::to_owned),
        }),
        State::SignIn => Some(Observation {
            id: format!("queue:{agent_id}"),
            kind: IssueKind::SignInRequired,
            source: SignalSource::Queue,
            subject: agent_id.clone(),
            state: SignalState::SignIn,
            since: signal.since_ms,
            fault_at: signal.at_ms,
            last_confirmed_progress: None,
            task_ids: working_set.active_tasks_for_agent(agent_id),
            recovery_action: RecoveryAction::SignIn,
            manual_required: true,
            paid_repeat_blocked: true,
            manager_id: working_set.manager_for_agent(agent_id).map(str::to_owned),
        }),
        State::UpdatePrompt => Some(Observation {
            id: format!("queue:{agent_id}"),
            kind: IssueKind::UpdatePrompt,
            source: SignalSource::Queue,
            subject: agent_id.clone(),
            state: SignalState::UpdatePrompt,
            since: signal.since_ms,
            fault_at: signal.at_ms,
            last_confirmed_progress: None,
            task_ids: working_set.active_tasks_for_agent(agent_id),
            recovery_action: RecoveryAction::ConfirmPrompt,
            manual_required: true,
            paid_repeat_blocked: true,
            manager_id: working_set.manager_for_agent(agent_id).map(str::to_owned),
        }),
    }
}

fn reduce_test(
    signal: &Signal,
    by_key: &BTreeMap<(Source, String), &Signal>,
    working_set: &WorkingSet,
    now_ms: u64,
    timeout_ms: u64,
) -> Option<Observation> {
    let task_id = &signal.subject;
    let owners = working_set.task_owners(task_id);
    let manager_id = working_set.manager_for_task(task_id).map(str::to_owned);

    match signal.state {
        State::Waiting | State::Finished | State::Cancelled | State::Recovered => None,
        State::Working | State::Progress => {
            if owners.iter().any(|owner| queue_waiting(owner, by_key)) {
                return None;
            }
            let queue_end = owners
                .iter()
                .filter_map(|owner| queue_end_ms(owner, by_key))
                .max();
            let baseline = queue_end.map_or(signal.at_ms, |q| signal.at_ms.max(q));
            if now_ms.saturating_sub(baseline) < timeout_ms {
                return None;
            }
            Some(Observation {
                id: format!("test-stuck:{task_id}"),
                kind: IssueKind::TestStuck,
                source: SignalSource::Test,
                subject: task_id.clone(),
                state: signal.state.into(),
                since: baseline,
                fault_at: now_ms,
                last_confirmed_progress: Some(signal.at_ms),
                task_ids: vec![task_id.clone()],
                recovery_action: RecoveryAction::InspectTest,
                manual_required: false,
                paid_repeat_blocked: true,
                manager_id,
            })
        }
        State::Timeout => Some(Observation {
            id: format!("test-stuck:{task_id}"),
            kind: IssueKind::TestStuck,
            source: SignalSource::Test,
            subject: task_id.clone(),
            state: SignalState::Timeout,
            since: signal.since_ms,
            fault_at: signal.at_ms,
            last_confirmed_progress: None,
            task_ids: vec![task_id.clone()],
            recovery_action: RecoveryAction::InspectTest,
            manual_required: false,
            paid_repeat_blocked: true,
            manager_id,
        }),
        State::Failure | State::Offline | State::Limit => Some(Observation {
            id: format!("test-failed:{task_id}"),
            kind: IssueKind::TestFailed,
            source: SignalSource::Test,
            subject: task_id.clone(),
            state: signal.state.into(),
            since: signal.since_ms,
            fault_at: signal.at_ms,
            last_confirmed_progress: None,
            task_ids: vec![task_id.clone()],
            recovery_action: RecoveryAction::InspectTest,
            manual_required: false,
            paid_repeat_blocked: true,
            manager_id,
        }),
        State::SignIn => Some(Observation {
            id: format!("test-failed:{task_id}"),
            kind: IssueKind::SignInRequired,
            source: SignalSource::Test,
            subject: task_id.clone(),
            state: SignalState::SignIn,
            since: signal.since_ms,
            fault_at: signal.at_ms,
            last_confirmed_progress: None,
            task_ids: vec![task_id.clone()],
            recovery_action: RecoveryAction::SignIn,
            manual_required: true,
            paid_repeat_blocked: true,
            manager_id,
        }),
        State::UpdatePrompt => Some(Observation {
            id: format!("test-failed:{task_id}"),
            kind: IssueKind::UpdatePrompt,
            source: SignalSource::Test,
            subject: task_id.clone(),
            state: SignalState::UpdatePrompt,
            since: signal.since_ms,
            fault_at: signal.at_ms,
            last_confirmed_progress: None,
            task_ids: vec![task_id.clone()],
            recovery_action: RecoveryAction::ConfirmPrompt,
            manual_required: true,
            paid_repeat_blocked: true,
            manager_id,
        }),
    }
}

fn source_for(source: SignalSource) -> Source {
    match source {
        SignalSource::Agent => Source::Agent,
        SignalSource::Terminal => Source::Terminal,
        SignalSource::Subscription => Source::Subscription,
        SignalSource::Machine => Source::Machine,
        SignalSource::Phone => Source::Phone,
        SignalSource::Queue => Source::Queue,
        SignalSource::Test => Source::Test,
    }
}

fn has_current_signal(issue: &Issue, by_key: &BTreeMap<(Source, String), &Signal>) -> bool {
    by_key.contains_key(&(source_for(issue.source), issue.subject.clone()))
}

fn current_progress_for_issue(
    issue: &Issue,
    by_key: &BTreeMap<(Source, String), &Signal>,
) -> Option<u64> {
    let signal = by_key.get(&(source_for(issue.source), issue.subject.clone()))?;
    matches!(
        signal.state,
        State::Working | State::Progress | State::Finished | State::Recovered
    )
    .then_some(signal.at_ms)
}

fn manager_for_issue<'a>(issue: &Issue, working_set: &'a WorkingSet) -> Option<&'a str> {
    match issue.source {
        SignalSource::Agent
        | SignalSource::Terminal
        | SignalSource::Subscription
        | SignalSource::Queue => working_set.manager_for_agent(&issue.subject),
        SignalSource::Test => working_set.manager_for_task(&issue.subject),
        SignalSource::Machine | SignalSource::Phone => None,
    }
}

/// Only an explicit successful recovery signal closes an active issue.
/// Missing telemetry or silence never counts as recovery.
fn explicit_recovery_at(
    issue: &Issue,
    by_key: &BTreeMap<(Source, String), &Signal>,
    now_ms: u64,
    timeout_ms: u64,
) -> Option<u64> {
    let signal = by_key.get(&(source_for(issue.source), issue.subject.clone()))?;
    if signal.at_ms < issue.since {
        return None;
    }

    match issue.kind {
        IssueKind::AgentFailure | IssueKind::AgentTimeout | IssueKind::AgentOffline
            if issue.source == SignalSource::Agent =>
        {
            match signal.state {
                State::Recovered if signal.at_ms >= issue.last_fault_at => Some(signal.at_ms),
                State::Finished if signal.at_ms > issue.last_fault_at => Some(signal.at_ms),
                _ => None,
            }
        }
        IssueKind::AgentSilent => match signal.state {
            State::Recovered | State::Finished | State::Cancelled
                if signal.at_ms >= issue.first_seen_at =>
            {
                Some(signal.at_ms)
            }
            State::Progress
                if signal.at_ms > issue.since
                    && signal.at_ms >= issue.first_seen_at
                    && now_ms.saturating_sub(signal.at_ms) < timeout_ms =>
            {
                Some(signal.at_ms)
            }
            _ => None,
        },
        IssueKind::TestStuck => match signal.state {
            State::Recovered | State::Finished | State::Cancelled
                if signal.at_ms >= issue.first_seen_at =>
            {
                Some(signal.at_ms)
            }
            State::Progress
                if signal.at_ms > issue.since
                    && signal.at_ms >= issue.first_seen_at
                    && now_ms.saturating_sub(signal.at_ms) < timeout_ms =>
            {
                Some(signal.at_ms)
            }
            _ => None,
        },
        IssueKind::QueueBlocked => match signal.state {
            State::Recovered | State::Finished | State::Cancelled
                if signal.at_ms >= issue.last_fault_at =>
            {
                Some(signal.at_ms)
            }
            _ => None,
        },
        _ => match signal.state {
            State::Recovered if signal.at_ms >= issue.last_fault_at => Some(signal.at_ms),
            _ => None,
        },
    }
}

fn compute_escalation(
    manual_required: bool,
    occurrences: u32,
    elapsed_ms: u64,
    timeout_ms: u64,
    operator_id: &str,
    manager_id: Option<&str>,
    subject: &str,
) -> Escalation {
    if manual_required {
        return Escalation {
            level: EscalationLevel::Owner,
            step: occurrences.max(1),
            target: "owner".to_owned(),
        };
    }

    let timeout = timeout_ms.max(1);
    let ratio = elapsed_ms / timeout;
    let time_tier = if ratio >= 4 {
        3
    } else if ratio >= 2 {
        2
    } else {
        1
    };
    let step = occurrences.max(time_tier).max(1);

    let usable_manager = manager_id.filter(|m| !m.is_empty() && *m != subject && *m != operator_id);

    if step >= 3 {
        Escalation {
            level: EscalationLevel::Owner,
            step,
            target: "owner".to_owned(),
        }
    } else if step == 2 || subject == operator_id {
        if let Some(manager) = usable_manager {
            Escalation {
                level: EscalationLevel::Manager,
                step,
                target: manager.to_owned(),
            }
        } else {
            Escalation {
                level: EscalationLevel::Owner,
                step,
                target: "owner".to_owned(),
            }
        }
    } else {
        Escalation {
            level: EscalationLevel::Operator,
            step,
            target: operator_id.to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: u64 = 60_000;

    fn sample_crew() -> WorkingSet {
        WorkingSet {
            members: vec![
                MemberInfo {
                    id: "captain".into(),
                    kind: "human".into(),
                    manager_id: None,
                    subscription_id: None,
                    skills: vec![],
                },
                MemberInfo {
                    id: "custom-ops-42".into(),
                    kind: "agent".into(),
                    manager_id: None,
                    subscription_id: Some("sub-ops".into()),
                    skills: vec!["ops-task-watch".into()],
                },
                MemberInfo {
                    id: "lead-eng".into(),
                    kind: "agent".into(),
                    manager_id: None,
                    subscription_id: Some("sub-eng".into()),
                    skills: vec!["review".into()],
                },
                MemberInfo {
                    id: "dev-1".into(),
                    kind: "agent".into(),
                    manager_id: Some("lead-eng".into()),
                    subscription_id: Some("sub-eng".into()),
                    skills: vec!["code".into()],
                },
            ],
            subscriptions: vec![
                SubscriptionInfo {
                    id: "sub-ops".into(),
                    enabled: true,
                    machine_id: Some("m-local".into()),
                },
                SubscriptionInfo {
                    id: "sub-eng".into(),
                    enabled: true,
                    machine_id: Some("m-build".into()),
                },
            ],
            machines: vec![
                MachineInfo {
                    id: "m-local".into(),
                    online: true,
                },
                MachineInfo {
                    id: "m-build".into(),
                    online: true,
                },
            ],
            tasks: vec![TaskInfo {
                id: "task-73".into(),
                owner_ids: vec!["dev-1".into()],
                status: "active".into(),
            }],
        }
    }

    fn sig(source: Source, subject: &str, state: State, since_ms: u64, at_ms: u64) -> Signal {
        Signal {
            source,
            subject: subject.into(),
            state,
            since_ms,
            at_ms,
        }
    }

    #[test]
    fn requires_hired_agent_with_ops_skill_without_hardcoding_id() {
        let mut ws = sample_crew();
        ws.members[1].skills.clear();
        let mut store = OperationsStore::default();
        assert_eq!(
            inspect(
                &mut store,
                &ws,
                &[],
                100 * MIN,
                None,
                DEFAULT_TIMEOUT_MS,
                DEFAULT_INTERVAL_MS
            ),
            Err(InspectError::NotHired)
        );
        let report = read_report(&store, Some(&ws), None, DEFAULT_TIMEOUT_MS);
        assert!(!report.hired);
        assert_eq!(report.operator_id, None);
        assert_eq!(report.status, WatchStatus::NotHired);

        // Human with the skill does not count as an operations agent
        ws.members[0].skills.push(WATCH_SKILL.into());
        assert_eq!(find_operator(&ws, None), None);

        // Agent with arbitrary ID and skill works
        ws.members[1].skills.push(WATCH_SKILL.into());
        assert_eq!(find_operator(&ws, None).as_deref(), Some("custom-ops-42"));
    }

    #[test]
    fn distinguishes_normal_working_waiting_and_missing_observation() {
        let ws = sample_crew();
        let mut store = OperationsStore::default();
        let now = 50 * MIN;

        // No signals -> missing observation is not a failure
        let r0 = inspect(
            &mut store,
            &ws,
            &[],
            now,
            None,
            DEFAULT_TIMEOUT_MS,
            DEFAULT_INTERVAL_MS,
        )
        .unwrap();
        assert_eq!(r0.status, WatchStatus::Ok);
        assert!(r0.issues.is_empty());

        // Active working within 10m + agent waiting for user instructions -> no failures
        let signals = vec![
            sig(Source::Agent, "dev-1", State::Working, 42 * MIN, 42 * MIN),
            sig(Source::Agent, "lead-eng", State::Waiting, 5 * MIN, 5 * MIN),
            sig(Source::Test, "task-73", State::Working, 45 * MIN, 45 * MIN),
        ];
        let r1 = inspect(
            &mut store,
            &ws,
            &signals,
            now,
            None,
            DEFAULT_TIMEOUT_MS,
            DEFAULT_INTERVAL_MS,
        )
        .unwrap();
        assert_eq!(r1.status, WatchStatus::Ok);
        assert!(r1.issues.is_empty());
        assert_eq!(r1.last_confirmed_progress, Some(45 * MIN));
    }

    #[test]
    fn a_call_of_eleven_minutes_with_a_beat_every_minute_is_not_silence_but_a_stalled_beat_is() {
        let ws = sample_crew();
        let run = |signal: Signal, now: u64| {
            let mut store = OperationsStore::default();
            inspect(
                &mut store,
                &ws,
                &[signal],
                now,
                None,
                DEFAULT_TIMEOUT_MS,
                DEFAULT_INTERVAL_MS,
            )
            .unwrap()
        };
        let started = 100 * MIN;
        // Eleven minutes after the start, the last beat is one minute old.
        let beating = sig(
            Source::Agent,
            "dev-1",
            State::Progress,
            started,
            started + 10 * MIN,
        );
        assert!(run(beating, started + 11 * MIN).issues.is_empty());
        // Without a beat the same call is silent after ten minutes.
        let silent = sig(Source::Agent, "dev-1", State::Working, started, started);
        let report = run(silent, started + 11 * MIN);
        assert_eq!(report.issues[0].id, "agent-silent:dev-1");
    }

    #[test]
    fn queue_wait_excludes_silence_and_resumes_alarm_after_quiet_interval() {
        // Adapted from target/reference/check-queue-watchdog.test.ts
        let ws = sample_crew();
        let mut store = OperationsStore::default();
        let stale = 10 * MIN;
        let now = 130 * MIN;

        // Queued: even though Working signal is 120m old, queue Waiting suppresses silence
        let queued = vec![
            sig(Source::Agent, "dev-1", State::Working, stale, stale),
            sig(Source::Queue, "dev-1", State::Waiting, 20 * MIN, now),
        ];
        let r1 = inspect(
            &mut store,
            &ws,
            &queued,
            now,
            None,
            DEFAULT_TIMEOUT_MS,
            DEFAULT_INTERVAL_MS,
        )
        .unwrap();
        assert!(r1.issues.is_empty());

        // Immediately after queue release: normal quiet window starts at release time
        let released = vec![
            sig(Source::Agent, "dev-1", State::Working, stale, stale),
            sig(Source::Queue, "dev-1", State::Finished, 20 * MIN, now),
        ];
        let r2 = inspect(
            &mut store,
            &ws,
            &released,
            now + 5 * MIN,
            None,
            DEFAULT_TIMEOUT_MS,
            DEFAULT_INTERVAL_MS,
        )
        .unwrap();
        assert!(r2.issues.is_empty());

        // After 10m past queue release with no new progress -> agent_silent fires
        let r3 = inspect(
            &mut store,
            &ws,
            &released,
            now + 10 * MIN,
            None,
            DEFAULT_TIMEOUT_MS,
            DEFAULT_INTERVAL_MS,
        )
        .unwrap();
        assert_eq!(r3.issues.len(), 1);
        assert_eq!(r3.issues[0].id, "agent-silent:dev-1");
        assert_eq!(r3.issues[0].kind, IssueKind::AgentSilent);
        assert!(r3.issues[0].recovery.paid_repeat_blocked);
        assert!(!r3.issues[0].recovery.auto_allowed);
    }

    #[test]
    fn keeps_machine_offline_alarm_while_queued_and_avoids_duplicate_agent_silence() {
        // Adapted from check-queue-watchdog.test.ts & silent.ts
        let ws = sample_crew();
        let mut store = OperationsStore::default();
        let now = 60 * MIN;
        let signals = vec![
            sig(Source::Agent, "dev-1", State::Working, 10 * MIN, 10 * MIN),
            sig(Source::Queue, "dev-1", State::Waiting, 15 * MIN, 15 * MIN),
            sig(
                Source::Machine,
                "m-build",
                State::Offline,
                20 * MIN,
                20 * MIN,
            ),
        ];
        let r = inspect(
            &mut store,
            &ws,
            &signals,
            now,
            None,
            DEFAULT_TIMEOUT_MS,
            DEFAULT_INTERVAL_MS,
        )
        .unwrap();
        assert_eq!(r.issues.len(), 1);
        assert_eq!(r.issues[0].id, "machine:m-build");
        assert_eq!(r.issues[0].kind, IssueKind::MachineOffline);
        assert_eq!(r.issues[0].task_ids, vec!["task-73"]);
    }

    #[test]
    fn deduplicates_and_escalates_predictably_from_operator_to_manager_to_owner() {
        let ws = sample_crew();
        let mut store = OperationsStore::default();
        let signals = vec![sig(
            Source::Agent,
            "dev-1",
            State::Working,
            10 * MIN,
            10 * MIN,
        )];

        // Check 1 at +10m -> Operator
        let r1 = inspect(
            &mut store,
            &ws,
            &signals,
            20 * MIN,
            None,
            DEFAULT_TIMEOUT_MS,
            DEFAULT_INTERVAL_MS,
        )
        .unwrap();
        assert_eq!(r1.issues.len(), 1);
        assert_eq!(r1.issues[0].occurrences, 1);
        assert_eq!(r1.issues[0].escalation.level, EscalationLevel::Operator);
        assert_eq!(r1.issues[0].escalation.target, "custom-ops-42");
        assert_eq!(r1.status, WatchStatus::Attention);

        // Check 2 at +15m -> deduplicated, escalates to Manager (lead-eng)
        let r2 = inspect(
            &mut store,
            &ws,
            &signals,
            25 * MIN,
            None,
            DEFAULT_TIMEOUT_MS,
            DEFAULT_INTERVAL_MS,
        )
        .unwrap();
        assert_eq!(r2.issues.len(), 1);
        assert_eq!(r2.issues[0].id, "agent-silent:dev-1");
        assert_eq!(r2.issues[0].occurrences, 2);
        assert_eq!(r2.issues[0].escalation.level, EscalationLevel::Manager);
        assert_eq!(r2.issues[0].escalation.target, "lead-eng");
        assert_eq!(r2.status, WatchStatus::Escalated);

        // Check 3 at +20m -> deduplicated, escalates to Owner
        let r3 = inspect(
            &mut store,
            &ws,
            &signals,
            30 * MIN,
            None,
            DEFAULT_TIMEOUT_MS,
            DEFAULT_INTERVAL_MS,
        )
        .unwrap();
        assert_eq!(r3.issues.len(), 1);
        assert_eq!(r3.issues[0].occurrences, 3);
        assert_eq!(r3.issues[0].escalation.level, EscalationLevel::Owner);
        assert_eq!(r3.issues[0].escalation.target, "owner");
    }

    #[test]
    fn agent_failure_closes_only_on_later_finished_from_same_agent() {
        let ws = sample_crew();
        let mut store = OperationsStore::default();
        let run = |store: &mut OperationsStore, signals: &[Signal], now: u64| {
            inspect(
                store,
                &ws,
                signals,
                now,
                None,
                DEFAULT_TIMEOUT_MS,
                DEFAULT_INTERVAL_MS,
            )
            .unwrap()
        };

        let r1 = run(
            &mut store,
            &[sig(
                Source::Agent,
                "dev-1",
                State::Failure,
                10 * MIN,
                10 * MIN,
            )],
            11 * MIN,
        );
        assert_eq!(r1.issues.len(), 1);
        assert_eq!(r1.issues[0].kind, IssueKind::AgentFailure);

        for (subject, state, at) in [
            ("dev-1", State::Failure, 12),
            ("dev-1", State::Finished, 12),
            ("dev-1", State::Cancelled, 14),
            ("lead-eng", State::Finished, 16),
        ] {
            let check = run(
                &mut store,
                &[sig(Source::Agent, subject, state, at * MIN, at * MIN)],
                (at + 1) * MIN,
            );
            assert_eq!(check.issues.len(), 1);
            assert!(check.history.is_empty());
        }
        let recovered = run(
            &mut store,
            &[sig(
                Source::Agent,
                "dev-1",
                State::Finished,
                18 * MIN,
                18 * MIN,
            )],
            19 * MIN,
        );
        assert!(recovered.issues.is_empty());
        assert_eq!(recovered.history.len(), 1);
        assert_eq!(recovered.history[0].status, IssueStatus::Recovered);
        assert_eq!(
            recovered.history[0].recovery.status,
            RecoveryStatus::Verified
        );
        assert_eq!(recovered.history[0].recovery.verified_at, Some(18 * MIN));
    }

    #[test]
    fn no_fake_success_and_requires_explicit_recovery_signal() {
        let ws = sample_crew();
        let mut store = OperationsStore::default();

        // Check 1: terminal closed
        let r1 = inspect(
            &mut store,
            &ws,
            &[sig(
                Source::Terminal,
                "dev-1",
                State::Offline,
                10 * MIN,
                10 * MIN,
            )],
            12 * MIN,
            None,
            DEFAULT_TIMEOUT_MS,
            DEFAULT_INTERVAL_MS,
        )
        .unwrap();
        assert_eq!(r1.issues.len(), 1);
        assert_eq!(r1.issues[0].id, "terminal-closed:dev-1");
        assert_eq!(r1.issues[0].recovery.status, RecoveryStatus::Unverified);

        // Check 2: signal vanished (no recovery signal) -> MUST stay active with observation_lost
        let r2 = inspect(
            &mut store,
            &ws,
            &[],
            15 * MIN,
            None,
            DEFAULT_TIMEOUT_MS,
            DEFAULT_INTERVAL_MS,
        )
        .unwrap();
        assert_eq!(r2.issues.len(), 1);
        assert_eq!(r2.issues[0].id, "terminal-closed:dev-1");
        assert!(r2.issues[0].observation_lost);
        assert_eq!(r2.issues[0].recovery.status, RecoveryStatus::Unverified);
        assert!(r2.history.is_empty());

        // Check 3: explicit Recovered signal arrives -> verified recovery moves to history
        let r3 = inspect(
            &mut store,
            &ws,
            &[sig(
                Source::Terminal,
                "dev-1",
                State::Recovered,
                18 * MIN,
                18 * MIN,
            )],
            20 * MIN,
            None,
            DEFAULT_TIMEOUT_MS,
            DEFAULT_INTERVAL_MS,
        )
        .unwrap();
        assert!(r3.issues.is_empty());
        assert_eq!(r3.status, WatchStatus::Ok);
        assert_eq!(r3.history.len(), 1);
        assert_eq!(r3.history[0].id, "terminal-closed:dev-1");
        assert_eq!(r3.history[0].status, IssueStatus::Recovered);
        assert_eq!(r3.history[0].recovery.status, RecoveryStatus::Verified);
        assert_eq!(r3.history[0].recovery.verified_at, Some(18 * MIN));
    }

    #[test]
    fn covers_test_stuck_phone_opaque_id_and_manual_subscription_policies() {
        let ws = sample_crew();
        let mut store = OperationsStore::default();
        let now = 40 * MIN;
        let signals = vec![
            sig(Source::Test, "task-73", State::Working, 25 * MIN, 25 * MIN),
            sig(
                Source::Phone,
                "ph_opaque_8c21",
                State::Offline,
                30 * MIN,
                30 * MIN,
            ),
            sig(
                Source::Subscription,
                "dev-1",
                State::Limit,
                35 * MIN,
                35 * MIN,
            ),
            sig(
                Source::Terminal,
                "lead-eng",
                State::UpdatePrompt,
                36 * MIN,
                36 * MIN,
            ),
        ];

        let r = inspect(
            &mut store,
            &ws,
            &signals,
            now,
            None,
            DEFAULT_TIMEOUT_MS,
            DEFAULT_INTERVAL_MS,
        )
        .unwrap();
        assert_eq!(r.issues.len(), 4);

        let test_issue = r
            .issues
            .iter()
            .find(|i| i.id == "test-stuck:task-73")
            .unwrap();
        assert_eq!(test_issue.kind, IssueKind::TestStuck);
        assert_eq!(test_issue.escalation.level, EscalationLevel::Operator);

        let phone_issue = r
            .issues
            .iter()
            .find(|i| i.id == "phone:ph_opaque_8c21")
            .unwrap();
        assert_eq!(phone_issue.kind, IssueKind::PhoneOffline);
        assert_eq!(phone_issue.escalation.level, EscalationLevel::Owner);
        assert!(phone_issue.recovery.manual_required);

        let sub_issue = r
            .issues
            .iter()
            .find(|i| i.id == "subscription:dev-1")
            .unwrap();
        assert_eq!(sub_issue.kind, IssueKind::SubscriptionLimit);
        assert_eq!(sub_issue.escalation.level, EscalationLevel::Owner);
        assert!(sub_issue.recovery.paid_repeat_blocked);
        assert!(!sub_issue.recovery.auto_allowed);

        let prompt_issue = r
            .issues
            .iter()
            .find(|i| i.id == "terminal-prompt:lead-eng")
            .unwrap();
        assert_eq!(prompt_issue.kind, IssueKind::UpdatePrompt);
        assert_eq!(prompt_issue.escalation.level, EscalationLevel::Owner);
        assert!(prompt_issue.recovery.manual_required);
        assert!(!prompt_issue.recovery.auto_allowed);
    }

    #[test]
    fn remembers_results_separately_per_watcher() {
        let mut ws = sample_crew();
        ws.members.push(MemberInfo {
            id: "ops-backup".into(),
            kind: "agent".into(),
            manager_id: None,
            subscription_id: Some("sub-ops".into()),
            skills: vec![WATCH_SKILL.into()],
        });
        let mut store = OperationsStore::default();

        let r_a = inspect(
            &mut store,
            &ws,
            &[sig(Source::Phone, "ph_1", State::Offline, 5 * MIN, 5 * MIN)],
            10 * MIN,
            Some("custom-ops-42"),
            DEFAULT_TIMEOUT_MS,
            DEFAULT_INTERVAL_MS,
        )
        .unwrap();
        assert_eq!(r_a.operator_id.as_deref(), Some("custom-ops-42"));
        assert_eq!(r_a.issues.len(), 1);

        let r_b = read_report(&store, Some(&ws), Some("ops-backup"), DEFAULT_TIMEOUT_MS);
        assert_eq!(r_b.operator_id.as_deref(), Some("ops-backup"));
        assert_eq!(r_b.status, WatchStatus::Idle);
        assert!(r_b.issues.is_empty());

        let r_a_again = read_report(&store, Some(&ws), Some("custom-ops-42"), DEFAULT_TIMEOUT_MS);
        assert_eq!(r_a_again.issues.len(), 1);
        assert_eq!(r_a_again.last_check, Some(10 * MIN));
    }

    #[test]
    fn a_closed_terminal_stays_an_issue_until_an_explicit_recovery() {
        let ws = sample_crew();
        let mut store = OperationsStore::default();
        let run = |store: &mut OperationsStore, signal: Signal, now: u64| {
            inspect(
                store,
                &ws,
                &[signal],
                now,
                None,
                DEFAULT_TIMEOUT_MS,
                DEFAULT_INTERVAL_MS,
            )
            .unwrap()
        };
        let closed = run(
            &mut store,
            sig(
                Source::Terminal,
                "dev-1",
                State::Offline,
                10 * MIN,
                10 * MIN,
            ),
            11 * MIN,
        );
        assert_eq!(closed.issues[0].id, "terminal-closed:dev-1");
        // A view closing normally is not a recovery.
        let still = run(
            &mut store,
            sig(
                Source::Terminal,
                "dev-1",
                State::Finished,
                12 * MIN,
                12 * MIN,
            ),
            13 * MIN,
        );
        assert_eq!(still.issues.len(), 1);
        // The lane started again says so.
        let back = run(
            &mut store,
            sig(
                Source::Terminal,
                "dev-1",
                State::Recovered,
                14 * MIN,
                14 * MIN,
            ),
            15 * MIN,
        );
        assert!(back.issues.is_empty());
        assert_eq!(back.history[0].recovery.status, RecoveryStatus::Verified);
        // A failed turn is its own issue.
        let failed = run(
            &mut store,
            sig(
                Source::Terminal,
                "dev-1",
                State::Failure,
                16 * MIN,
                16 * MIN,
            ),
            17 * MIN,
        );
        assert_eq!(failed.issues[0].id, "terminal-error:dev-1");
    }
}
