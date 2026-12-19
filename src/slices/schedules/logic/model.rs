//! Pure domain rules for per-employee schedules (workspace/schedules).
//!
//! No wall-clock calls, no I/O, no sibling slice dependencies: every time
//! decision receives an explicit UTC millisecond timestamp `now_ms`.

use chrono::{DateTime, LocalResult, NaiveDate, TimeZone, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const OPS_WATCH_SKILL: &str = "ops-task-watch";
pub const OPS_WATCH_DEFAULT_MINUTES: u32 = 10;
pub const MIN_INTERVAL_MINUTES: u32 = 1;
pub const MAX_INTERVAL_MINUTES: u32 = 43_200;
pub const MAX_ORDER_CHARS: usize = 2_000;
pub const MAX_INSTRUCTION_CHARS: usize = 2_000;
pub const MAX_ID_LEN: usize = 128;
pub const MAX_PLANS_PER_AGENT: usize = 16;
pub const MAX_TOTAL_PLANS: usize = 256;
pub const MAX_JOURNAL_ENTRIES: usize = 100;
pub const MAX_DEDUPE_ENTRIES: usize = 256;
pub const MAX_SUMMARY_CHARS: usize = 240;
/// Grace window for normal tick jitter; older missed slots are skipped without catchup.
pub const LATE_GRACE_MS: i64 = 120_000;

const AUTHORIZED_DELEGATE_SKILLS: &[&str] = &[
    "delegate-schedules",
    "manage-crew",
    "first-officer",
    "captain",
    "coordinator",
    "ops-lead",
    "ops-head",
];

const AUTHORIZED_DELEGATE_ROLES: &[&str] = &[
    "captain",
    "first officer",
    "first-officer",
    "chief of staff",
    "orchestrator",
    "coordinator",
    "ops-head",
    "head of operations",
    "капитан",
    "старпом",
    "руководитель",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkerInfo {
    pub id: String,
    pub name: String,
    pub role: String,
    pub binding: String,
    pub skills: Vec<String>,
}

impl WorkerInfo {
    pub fn has_ops_watch_skill(&self) -> bool {
        self.skills.iter().any(|s| s == OPS_WATCH_SKILL)
    }

    pub fn can_delegate(&self) -> bool {
        if self.skills.iter().any(|skill| {
            let norm = skill.trim().to_ascii_lowercase();
            AUTHORIZED_DELEGATE_SKILLS
                .iter()
                .any(|allowed| *allowed == norm)
        }) {
            return true;
        }
        let role = self.role.trim().to_lowercase();
        AUTHORIZED_DELEGATE_ROLES
            .iter()
            .any(|allowed| *allowed == role)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanKind {
    Task,
    OpsWatch,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum ScheduleSpec {
    Interval {
        minutes: u32,
    },
    Daily {
        at: String,
        #[serde(rename = "timeZone")]
        time_zone: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HoldReason {
    ProfileChanged,
    AmbiguousFailure,
    SkillRemoved,
    AgentExcluded,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunOutcome {
    Succeeded,
    Offline,
    BlockedAuth,
    BlockedLimit,
    Busy,
    ProfileChanged,
    Paused,
    UnknownCompletion,
    InterruptedRestart,
    SkippedLate,
    SkillRemoved,
    AgentExcluded,
}

impl RunOutcome {
    pub fn is_ambiguous(self) -> bool {
        matches!(self, Self::UnknownCompletion | Self::InterruptedRestart)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveRun {
    pub run_id: String,
    pub started_at_ms: i64,
    pub slot_due_at_ms: i64,
    pub pause_epoch: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub id: String,
    pub agent_id: String,
    pub kind: PlanKind,
    pub binding: String,
    pub order: String,
    pub schedule: ScheduleSpec,
    pub enabled: bool,
    pub auto_managed: bool,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    pub next_due_at_ms: i64,
    pub last_run_at_ms: Option<i64>,
    pub last_outcome: Option<RunOutcome>,
    pub last_summary: Option<String>,
    pub hold_reason: Option<HoldReason>,
    pub in_progress: Option<ActiveRun>,
    pub created_by_actor: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JournalEntry {
    pub id: String,
    pub plan_id: String,
    pub agent_id: String,
    pub kind: PlanKind,
    pub started_at_ms: i64,
    pub finished_at_ms: i64,
    pub outcome: RunOutcome,
    pub ambiguous: bool,
    pub paid_retry_blocked: bool,
    pub summary: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DedupeRecord {
    pub request_id: String,
    pub plan_id: String,
    pub fingerprint: String,
    pub created_at_ms: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SchedulesStore {
    #[serde(default = "store_version")]
    pub version: u32,
    #[serde(default)]
    pub next_seq: u64,
    #[serde(default)]
    pub last_pause_epoch: Option<u64>,
    #[serde(default)]
    pub plans: Vec<Plan>,
    #[serde(default)]
    pub ops_watch_overrides: Vec<String>,
    #[serde(default)]
    pub journal: Vec<JournalEntry>,
    #[serde(default)]
    pub dedupe: Vec<DedupeRecord>,
}

fn store_version() -> u32 {
    1
}

/// Public view of a schedule plan; never exposes raw profile binding signatures.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanView {
    pub id: String,
    pub agent_id: String,
    pub kind: PlanKind,
    pub order: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minutes: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<String>,
    pub enabled: bool,
    pub auto_managed: bool,
    pub running: bool,
    pub worker_connected: bool,
    pub profile_changed: bool,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    pub next_due_at_ms: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_run_at_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_outcome: Option<RunOutcome>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_summary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hold_reason: Option<HoldReason>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_by_actor: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StaffSummary {
    pub id: String,
    pub name: String,
    pub role: String,
    pub has_ops_watch: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelError {
    Invalid(&'static str),
    Forbidden(&'static str),
    NotFound(&'static str),
    Conflict(&'static str),
}

#[derive(Clone, Debug)]
pub struct CreatePlanInput {
    pub agent_id: String,
    pub order: String,
    pub request_id: Option<String>,
    pub minutes: Option<u32>,
    pub at: Option<String>,
    pub time_zone: Option<String>,
    pub created_by_actor: Option<String>,
}

#[derive(Clone, Debug)]
pub struct IntentInput {
    pub request_id: String,
    pub actor_id: String,
    pub target_agent_id: Option<String>,
    pub user_instruction: String,
    pub order: String,
    pub minutes: Option<u32>,
    pub at: Option<String>,
    pub time_zone: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct UpdatePlanInput {
    pub enabled: Option<bool>,
    pub order: Option<String>,
    pub minutes: Option<u32>,
    pub at: Option<String>,
    pub time_zone: Option<String>,
    pub rebind: bool,
    pub clear_hold: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DueCheck {
    NotDue,
    Due,
    Late,
}

impl SchedulesStore {
    pub fn next_id(&mut self, prefix: &str) -> String {
        self.next_seq = self.next_seq.saturating_add(1);
        format!("{prefix}-{}", self.next_seq)
    }

    pub fn push_journal(&mut self, entry: JournalEntry) {
        self.journal.push(entry);
        if self.journal.len() > MAX_JOURNAL_ENTRIES {
            let excess = self.journal.len() - MAX_JOURNAL_ENTRIES;
            self.journal.drain(0..excess);
        }
    }

    pub fn record_dedupe(&mut self, record: DedupeRecord) {
        if let Some(pos) = self
            .dedupe
            .iter()
            .position(|existing| existing.request_id == record.request_id)
        {
            self.dedupe.remove(pos);
        }
        self.dedupe.push(record);
        if self.dedupe.len() > MAX_DEDUPE_ENTRIES {
            let excess = self.dedupe.len() - MAX_DEDUPE_ENTRIES;
            self.dedupe.drain(0..excess);
        }
    }

    pub fn mark_ops_watch_override(&mut self, agent_id: &str) {
        if !self.ops_watch_overrides.iter().any(|id| id == agent_id) {
            self.ops_watch_overrides.push(agent_id.to_owned());
        }
    }
}

pub fn validate_id<'a>(raw: &'a str, message: &'static str) -> Result<&'a str, ModelError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_ID_LEN
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.:".contains(&b))
    {
        return Err(ModelError::Invalid(message));
    }
    Ok(trimmed)
}

pub fn validate_order(raw: &str) -> Result<String, ModelError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().count() > MAX_ORDER_CHARS {
        return Err(ModelError::Invalid(
            "Укажите текст поручения (до 2000 символов)",
        ));
    }
    Ok(trimmed.to_owned())
}

pub fn parse_hh_mm(raw: &str) -> Result<(u32, u32), ModelError> {
    let trimmed = raw.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() != 5
        || bytes[2] != b':'
        || !bytes[0].is_ascii_digit()
        || !bytes[1].is_ascii_digit()
        || !bytes[3].is_ascii_digit()
        || !bytes[4].is_ascii_digit()
    {
        return Err(ModelError::Invalid(
            "Укажите время дня в формате ЧЧ:ММ (00:00–23:59)",
        ));
    }
    let hour = ((bytes[0] - b'0') as u32) * 10 + (bytes[1] - b'0') as u32;
    let minute = ((bytes[3] - b'0') as u32) * 10 + (bytes[4] - b'0') as u32;
    if hour > 23 || minute > 59 {
        return Err(ModelError::Invalid(
            "Укажите время дня в формате ЧЧ:ММ (00:00–23:59)",
        ));
    }
    Ok((hour, minute))
}

pub fn parse_timezone(raw: &str) -> Result<Tz, ModelError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return Err(ModelError::Invalid("Укажите корректный часовой пояс IANA"));
    }
    trimmed
        .parse::<Tz>()
        .map_err(|_| ModelError::Invalid("Укажите корректный часовой пояс IANA"))
}

pub fn build_schedule_spec(
    minutes: Option<u32>,
    at: Option<String>,
    time_zone: Option<String>,
) -> Result<ScheduleSpec, ModelError> {
    match (minutes, at) {
        (Some(_), Some(_)) => Err(ModelError::Invalid(
            "Выберите либо интервал в минутах, либо ежедневное время дня",
        )),
        (None, None) => Err(ModelError::Invalid(
            "Задайте интервал (от 1 минуты) или ежедневное время ЧЧ:ММ",
        )),
        (Some(m), None) => {
            if !(MIN_INTERVAL_MINUTES..=MAX_INTERVAL_MINUTES).contains(&m) {
                return Err(ModelError::Invalid(
                    "Интервал должен быть от 1 до 43200 минут",
                ));
            }
            Ok(ScheduleSpec::Interval { minutes: m })
        }
        (None, Some(at_raw)) => {
            let (hour, minute) = parse_hh_mm(&at_raw)?;
            let tz_raw = time_zone.as_deref().ok_or(ModelError::Invalid(
                "Для времени дня требуется часовой пояс IANA",
            ))?;
            let tz = parse_timezone(tz_raw)?;
            Ok(ScheduleSpec::Daily {
                at: format!("{hour:02}:{minute:02}"),
                time_zone: tz.name().to_owned(),
            })
        }
    }
}

fn resolve_local_datetime(tz: Tz, date: NaiveDate, hour: u32, minute: u32) -> Option<DateTime<Tz>> {
    let naive = date.and_hms_opt(hour, minute, 0)?;
    match tz.from_local_datetime(&naive) {
        LocalResult::Single(dt) => Some(dt),
        // Fall-back DST: pick earliest occurrence so a daily task runs once.
        LocalResult::Ambiguous(earliest, _) => Some(earliest),
        // Spring-forward DST gap: advance minute-by-minute to the first valid local instant.
        LocalResult::None => {
            for offset_min in 1..=180i64 {
                let shifted = naive + chrono::Duration::minutes(offset_min);
                match tz.from_local_datetime(&shifted) {
                    LocalResult::Single(dt) => return Some(dt),
                    LocalResult::Ambiguous(earliest, _) => return Some(earliest),
                    LocalResult::None => continue,
                }
            }
            None
        }
    }
}

/// Computes the next strictly-future UTC timestamp (ms) after `now_ms`.
pub fn next_due_after(spec: &ScheduleSpec, now_ms: i64) -> Result<i64, ModelError> {
    match spec {
        ScheduleSpec::Interval { minutes } => {
            let delta = i64::from(*minutes).saturating_mul(60_000);
            Ok(now_ms.saturating_add(delta))
        }
        ScheduleSpec::Daily { at, time_zone } => {
            let (hour, minute) = parse_hh_mm(at)?;
            let tz = parse_timezone(time_zone)?;
            let now_utc = DateTime::<Utc>::from_timestamp_millis(now_ms)
                .ok_or(ModelError::Invalid("Некорректная метка времени"))?;
            let local_today = now_utc.with_timezone(&tz).date_naive();
            for day_offset in 0..=3 {
                let Some(date) = local_today.checked_add_days(chrono::Days::new(day_offset)) else {
                    break;
                };
                if let Some(candidate) = resolve_local_datetime(tz, date, hour, minute) {
                    let ts = candidate.timestamp_millis();
                    if ts > now_ms {
                        return Ok(ts);
                    }
                }
            }
            Err(ModelError::Invalid(
                "Не удалось вычислить следующее время запуска",
            ))
        }
    }
}

pub fn grace_window_ms(spec: &ScheduleSpec) -> i64 {
    match spec {
        ScheduleSpec::Interval { minutes } if *minutes <= 1 => 59_000,
        _ => LATE_GRACE_MS,
    }
}

pub fn evaluate_due(plan: &Plan, now_ms: i64) -> DueCheck {
    if now_ms < plan.next_due_at_ms {
        return DueCheck::NotDue;
    }
    let lag = now_ms.saturating_sub(plan.next_due_at_ms);
    if lag <= grace_window_ms(&plan.schedule) {
        DueCheck::Due
    } else {
        DueCheck::Late
    }
}

/// An excluded crew member keeps the plans (the history stays) but they no longer run: each is
/// turned off once with its own reason, instead of the provider's refusal showing up as a sign-in
/// problem on every slot. Returns `true` if `store` was modified.
pub fn hold_excluded(
    store: &mut SchedulesStore,
    now_ms: i64,
    is_excluded: &dyn Fn(&str) -> bool,
) -> bool {
    let mut changed = false;
    for plan in &mut store.plans {
        let held = plan.hold_reason == Some(HoldReason::AgentExcluded);
        if plan.in_progress.is_some() || (held && !plan.enabled) {
            continue;
        }
        if is_excluded(&plan.agent_id) {
            plan.enabled = false;
            plan.hold_reason = Some(HoldReason::AgentExcluded);
            plan.last_outcome = Some(RunOutcome::AgentExcluded);
            plan.updated_at_ms = now_ms;
            changed = true;
        }
    }
    changed
}

/// Synchronizes automatic 10-minute ops-watch schedules for workers with `ops-task-watch`.
/// Never overwrites an explicitly overridden plan and stops ops-watch if the skill is removed.
/// Returns `true` if `store` was modified.
pub fn sync_ops_watch(store: &mut SchedulesStore, staff: &[WorkerInfo], now_ms: i64) -> bool {
    let mut changed = false;

    for worker in staff {
        if !worker.has_ops_watch_skill() {
            continue;
        }
        let has_plan = store
            .plans
            .iter()
            .any(|p| p.agent_id == worker.id && p.kind == PlanKind::OpsWatch);
        let overridden = store.ops_watch_overrides.iter().any(|id| id == &worker.id);
        if !has_plan && !overridden && store.plans.len() < MAX_TOTAL_PLANS {
            let schedule = ScheduleSpec::Interval {
                minutes: OPS_WATCH_DEFAULT_MINUTES,
            };
            let next_due_at_ms = next_due_after(&schedule, now_ms)
                .unwrap_or_else(|_| now_ms + i64::from(OPS_WATCH_DEFAULT_MINUTES) * 60_000);
            store.plans.push(Plan {
                id: format!("ops-watch:{}", worker.id),
                agent_id: worker.id.clone(),
                kind: PlanKind::OpsWatch,
                binding: worker.binding.clone(),
                order: String::new(),
                schedule,
                enabled: true,
                auto_managed: true,
                created_at_ms: now_ms,
                updated_at_ms: now_ms,
                next_due_at_ms,
                last_run_at_ms: None,
                last_outcome: None,
                last_summary: None,
                hold_reason: None,
                in_progress: None,
                created_by_actor: None,
            });
            changed = true;
        }
    }

    for plan in &mut store.plans {
        if plan.kind != PlanKind::OpsWatch {
            continue;
        }
        if let Some(worker) = staff.iter().find(|w| w.id == plan.agent_id)
            && !worker.has_ops_watch_skill()
            && (plan.enabled || plan.hold_reason != Some(HoldReason::SkillRemoved))
        {
            plan.enabled = false;
            plan.hold_reason = Some(HoldReason::SkillRemoved);
            plan.last_outcome = Some(RunOutcome::SkillRemoved);
            plan.updated_at_ms = now_ms;
            changed = true;
        }
    }

    changed
}

/// Rolls forward all overdue enabled plans strictly into the future without running them.
/// Used across pause/resume boundaries to guarantee zero catchup.
pub fn skip_overdue_after_pause(store: &mut SchedulesStore, now_ms: i64) -> bool {
    let mut changed = false;
    for plan in &mut store.plans {
        if !plan.enabled || plan.hold_reason.is_some() || plan.in_progress.is_some() {
            continue;
        }
        if plan.next_due_at_ms <= now_ms
            && let Ok(next) = next_due_after(&plan.schedule, now_ms)
        {
            plan.next_due_at_ms = next;
            plan.updated_at_ms = now_ms;
            changed = true;
        }
    }
    changed
}

/// Recovers any `in_progress` runs persisted before a server crash/restart.
/// Marks completion as unknown (never auto-retrying or auto-charging) and places
/// paid generic task plans on `HoldReason::AmbiguousFailure` until reviewed.
pub fn recover_interrupted(store: &mut SchedulesStore, now_ms: i64) -> Vec<(String, String)> {
    let mut recovered = Vec::new();
    let mut entries = Vec::new();
    let mut seq = store.next_seq;

    for plan in &mut store.plans {
        let Some(active) = plan.in_progress.take() else {
            continue;
        };
        let anchor_ms = now_ms.max(active.slot_due_at_ms);
        let next = next_due_after(&plan.schedule, anchor_ms).unwrap_or(anchor_ms + 60_000);
        plan.next_due_at_ms = next;
        plan.last_run_at_ms = Some(now_ms);
        plan.last_outcome = Some(RunOutcome::InterruptedRestart);
        plan.last_summary = None;
        plan.updated_at_ms = now_ms;
        if plan.kind == PlanKind::Task {
            plan.hold_reason = Some(HoldReason::AmbiguousFailure);
        }
        seq = seq.saturating_add(1);
        entries.push(JournalEntry {
            id: format!("run-{seq}"),
            plan_id: plan.id.clone(),
            agent_id: plan.agent_id.clone(),
            kind: plan.kind,
            started_at_ms: active.started_at_ms,
            finished_at_ms: now_ms,
            outcome: RunOutcome::InterruptedRestart,
            ambiguous: true,
            paid_retry_blocked: plan.kind == PlanKind::Task,
            summary: None,
        });
        recovered.push((plan.id.clone(), plan.agent_id.clone()));
    }

    store.next_seq = seq;
    for entry in entries {
        store.push_journal(entry);
    }
    recovered
}

fn request_fingerprint(
    agent_id: &str,
    order: &str,
    schedule: &ScheduleSpec,
    created_by_actor: Option<&str>,
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(agent_id.as_bytes());
    hasher.update(b"\0");
    hasher.update(order.as_bytes());
    hasher.update(b"\0");
    match schedule {
        ScheduleSpec::Interval { minutes } => {
            hasher.update(b"interval:");
            hasher.update(minutes.to_le_bytes());
        }
        ScheduleSpec::Daily { at, time_zone } => {
            hasher.update(b"daily:");
            hasher.update(at.as_bytes());
            hasher.update(b"@");
            hasher.update(time_zone.as_bytes());
        }
    }
    hasher.update(b"\0");
    if let Some(actor) = created_by_actor {
        hasher.update(actor.as_bytes());
    }
    format!("{:x}", hasher.finalize())
}

/// Creates a custom `Task` plan bound to the worker's current profile binding.
/// Deduplicates by `request_id` when supplied. Returns `(Plan, deduplicated)`.
pub fn create_task_plan(
    store: &mut SchedulesStore,
    staff: &[WorkerInfo],
    input: CreatePlanInput,
    now_ms: i64,
) -> Result<(Plan, bool), ModelError> {
    let agent_id = validate_id(&input.agent_id, "Некорректный идентификатор сотрудника")?;
    let order = validate_order(&input.order)?;
    let schedule = build_schedule_spec(input.minutes, input.at, input.time_zone)?;
    let request_id = match input.request_id.as_deref() {
        Some(raw) => Some(validate_id(raw, "Некорректный идентификатор запроса")?.to_owned()),
        None => None,
    };

    let fingerprint = request_fingerprint(
        agent_id,
        &order,
        &schedule,
        input.created_by_actor.as_deref(),
    );

    if let Some(req_id) = request_id.as_deref()
        && let Some(existing) = store.dedupe.iter().find(|d| d.request_id == req_id)
    {
        if existing.fingerprint != fingerprint {
            return Err(ModelError::Conflict(
                "Идентификатор запроса уже использован для другого поручения",
            ));
        }
        if let Some(plan) = store.plans.iter().find(|p| p.id == existing.plan_id) {
            return Ok((plan.clone(), true));
        }
        return Err(ModelError::Conflict(
            "Запрос с этим идентификатором уже был обработан",
        ));
    }

    let worker = staff
        .iter()
        .find(|w| w.id == agent_id)
        .ok_or(ModelError::NotFound(
            "Сотрудник не найден или не привязан к активному профилю",
        ))?;

    if store.plans.len() >= MAX_TOTAL_PLANS {
        return Err(ModelError::Conflict("Достигнут предел числа расписаний"));
    }
    let agent_plans = store
        .plans
        .iter()
        .filter(|p| p.agent_id == agent_id && p.kind == PlanKind::Task)
        .count();
    if agent_plans >= MAX_PLANS_PER_AGENT {
        return Err(ModelError::Conflict(
            "Достигнут предел числа расписаний для сотрудника",
        ));
    }

    let next_due_at_ms = next_due_after(&schedule, now_ms)?;
    let id = store.next_id("sched");
    let plan = Plan {
        id: id.clone(),
        agent_id: worker.id.clone(),
        kind: PlanKind::Task,
        binding: worker.binding.clone(),
        order,
        schedule,
        enabled: true,
        auto_managed: false,
        created_at_ms: now_ms,
        updated_at_ms: now_ms,
        next_due_at_ms,
        last_run_at_ms: None,
        last_outcome: None,
        last_summary: None,
        hold_reason: None,
        in_progress: None,
        created_by_actor: input.created_by_actor,
    };
    store.plans.push(plan.clone());
    if let Some(req_id) = request_id {
        store.record_dedupe(DedupeRecord {
            request_id: req_id,
            plan_id: id,
            fingerprint,
            created_at_ms: now_ms,
        });
    }
    Ok((plan, false))
}

/// Validates and applies a model-initiated typed schedule intention.
/// Requires an explicit non-empty `user_instruction` and enforces actor scope:
/// an actor may always schedule for itself, or for an explicitly selected target
/// only when the actor holds a captain/authorized leadership role or skill.
pub fn apply_schedule_intent(
    store: &mut SchedulesStore,
    staff: &[WorkerInfo],
    intent: IntentInput,
    now_ms: i64,
) -> Result<(Plan, bool), ModelError> {
    let request_id = validate_id(&intent.request_id, "Требуется корректный requestId")?;
    let actor_id = validate_id(&intent.actor_id, "Некорректный идентификатор инициатора")?;
    let instruction = intent.user_instruction.trim();
    if instruction.is_empty() || instruction.chars().count() > MAX_INSTRUCTION_CHARS {
        return Err(ModelError::Invalid(
            "Автосоздание таймера возможно только после явной инструкции пользователя",
        ));
    }

    let actor = staff
        .iter()
        .find(|w| w.id == actor_id)
        .ok_or(ModelError::NotFound(
            "Инициатор не найден среди активных сотрудников",
        ))?;

    let target_id = match intent.target_agent_id.as_deref() {
        Some(raw) => validate_id(raw, "Некорректный идентификатор целевого сотрудника")?,
        None => actor_id,
    };

    if target_id != actor_id && !actor.can_delegate() {
        return Err(ModelError::Forbidden(
            "Сотрудник может планировать работу только в рамках собственной роли",
        ));
    }

    create_task_plan(
        store,
        staff,
        CreatePlanInput {
            agent_id: target_id.to_owned(),
            order: intent.order,
            request_id: Some(request_id.to_owned()),
            minutes: intent.minutes,
            at: intent.at,
            time_zone: intent.time_zone,
            created_by_actor: Some(actor.id.clone()),
        },
        now_ms,
    )
}

pub fn update_plan(
    store: &mut SchedulesStore,
    staff: &[WorkerInfo],
    plan_id: &str,
    patch: UpdatePlanInput,
    now_ms: i64,
) -> Result<Plan, ModelError> {
    let id = validate_id(plan_id, "Некорректный идентификатор расписания")?;
    let idx = store
        .plans
        .iter()
        .position(|p| p.id == id)
        .ok_or(ModelError::NotFound("Расписание не найдено"))?;

    let (kind, agent_id) = {
        let p = &store.plans[idx];
        (p.kind, p.agent_id.clone())
    };

    if patch.minutes.is_some() || patch.at.is_some() {
        let new_schedule = build_schedule_spec(patch.minutes, patch.at, patch.time_zone)?;
        let next_due = next_due_after(&new_schedule, now_ms)?;
        let plan = &mut store.plans[idx];
        plan.schedule = new_schedule;
        plan.next_due_at_ms = next_due;
    }

    if let Some(order_raw) = patch.order {
        if kind == PlanKind::OpsWatch {
            return Err(ModelError::Invalid(
                "Дежурная проверка использует встроенный осмотр без произвольного текста",
            ));
        }
        let validated = validate_order(&order_raw)?;
        store.plans[idx].order = validated;
    }

    if patch.rebind {
        let worker = staff
            .iter()
            .find(|w| w.id == agent_id)
            .ok_or(ModelError::NotFound(
                "Сотрудник не привязан к активному профилю",
            ))?;
        if kind == PlanKind::OpsWatch && !worker.has_ops_watch_skill() {
            return Err(ModelError::Forbidden(
                "У сотрудника отсутствует навык ops-task-watch",
            ));
        }
        let plan = &mut store.plans[idx];
        plan.binding = worker.binding.clone();
        if plan.hold_reason == Some(HoldReason::ProfileChanged) {
            plan.hold_reason = None;
        }
        plan.next_due_at_ms = next_due_after(&plan.schedule, now_ms)?;
    }

    if patch.clear_hold {
        let worker = staff.iter().find(|w| w.id == agent_id);
        let plan = &mut store.plans[idx];
        if plan.hold_reason == Some(HoldReason::ProfileChanged)
            && worker.is_none_or(|w| w.binding != plan.binding)
        {
            return Err(ModelError::Conflict(
                "Сначала подтвердите привязку к новому профилю сотрудника",
            ));
        }
        if plan.hold_reason == Some(HoldReason::SkillRemoved)
            && !worker.is_some_and(WorkerInfo::has_ops_watch_skill)
        {
            return Err(ModelError::Forbidden(
                "У сотрудника отсутствует навык ops-task-watch",
            ));
        }
        plan.hold_reason = None;
        plan.next_due_at_ms = next_due_after(&plan.schedule, now_ms)?;
    }

    if let Some(enabled) = patch.enabled {
        let worker = staff.iter().find(|w| w.id == agent_id);
        if enabled
            && kind == PlanKind::OpsWatch
            && !worker.is_some_and(WorkerInfo::has_ops_watch_skill)
        {
            return Err(ModelError::Forbidden(
                "У сотрудника отсутствует навык ops-task-watch",
            ));
        }
        let plan = &mut store.plans[idx];
        if enabled && !plan.enabled {
            plan.next_due_at_ms = next_due_after(&plan.schedule, now_ms)?;
        }
        plan.enabled = enabled;
    }

    if kind == PlanKind::OpsWatch {
        store.plans[idx].auto_managed = false;
        store.mark_ops_watch_override(&agent_id);
    }

    store.plans[idx].updated_at_ms = now_ms;
    Ok(store.plans[idx].clone())
}

pub fn delete_plan(store: &mut SchedulesStore, plan_id: &str) -> Result<(), ModelError> {
    let id = validate_id(plan_id, "Некорректный идентификатор расписания")?;
    let idx = store
        .plans
        .iter()
        .position(|p| p.id == id)
        .ok_or(ModelError::NotFound("Расписание не найдено"))?;
    let removed = store.plans.remove(idx);
    if removed.kind == PlanKind::OpsWatch {
        store.mark_ops_watch_override(&removed.agent_id);
    }
    Ok(())
}

pub fn plan_to_view(plan: &Plan, staff: &[WorkerInfo], running_in_memory: bool) -> PlanView {
    let worker = staff.iter().find(|w| w.id == plan.agent_id);
    let worker_connected = worker.is_some();
    let profile_changed = plan.hold_reason == Some(HoldReason::ProfileChanged)
        || worker.is_some_and(|w| w.binding != plan.binding);
    let (minutes, at, time_zone) = match &plan.schedule {
        ScheduleSpec::Interval { minutes } => (Some(*minutes), None, None),
        ScheduleSpec::Daily { at, time_zone } => (None, Some(at.clone()), Some(time_zone.clone())),
    };
    PlanView {
        id: plan.id.clone(),
        agent_id: plan.agent_id.clone(),
        kind: plan.kind,
        order: plan.order.clone(),
        minutes,
        at,
        time_zone,
        enabled: plan.enabled,
        auto_managed: plan.auto_managed,
        running: running_in_memory || plan.in_progress.is_some(),
        worker_connected,
        profile_changed,
        created_at_ms: plan.created_at_ms,
        updated_at_ms: plan.updated_at_ms,
        next_due_at_ms: plan.next_due_at_ms,
        last_run_at_ms: plan.last_run_at_ms,
        last_outcome: plan.last_outcome,
        last_summary: plan.last_summary.clone(),
        hold_reason: plan.hold_reason,
        created_by_actor: plan.created_by_actor.clone(),
    }
}

/// Sanitizes a short result summary for the bounded journal, stripping control
/// characters and redacting token-like fragments so secrets are never persisted.
pub fn sanitize_summary(raw: &str) -> Option<String> {
    let mut out = String::new();
    let mut count = 0usize;
    let mut prev_bearer = false;

    for token in raw.split_whitespace() {
        let lower = token.to_ascii_lowercase();
        let redact = prev_bearer
            || lower.starts_with("sk-")
            || lower.starts_with("ghp_")
            || lower.starts_with("gho_")
            || lower.starts_with("xox")
            || lower.starts_with("eyj")
            || lower.contains("token=")
            || lower.contains("apikey=")
            || lower.contains("api_key=")
            || lower.contains("secret=")
            || lower.contains("password=")
            || lower.contains("authorization:");
        prev_bearer = lower == "bearer";

        let clean: String = if redact {
            "[redacted]".to_owned()
        } else {
            token.chars().filter(|c| !c.is_control()).collect()
        };
        if clean.is_empty() {
            continue;
        }
        if !out.is_empty() {
            if count + 1 > MAX_SUMMARY_CHARS {
                break;
            }
            out.push(' ');
            count += 1;
        }
        for ch in clean.chars() {
            if count >= MAX_SUMMARY_CHARS {
                break;
            }
            out.push(ch);
            count += 1;
        }
        if count >= MAX_SUMMARY_CHARS {
            break;
        }
    }

    if out.is_empty() { None } else { Some(out) }
}
