//! Pure domain rules for per-employee schedules (shared/schedules).
//!
//! No wall-clock calls, no I/O, no sibling slice dependencies: every time
//! decision receives an explicit UTC millisecond timestamp `now_ms`.

use chrono::{DateTime, LocalResult, NaiveDate, TimeZone, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::slots::{next_slot_from, patched_schedule};

pub const MIN_INTERVAL_MINUTES: u32 = 1;
pub const MAX_INTERVAL_MINUTES: u32 = 43_200;
pub const MAX_ORDER_CHARS: usize = 2_000;
pub const MAX_INSTRUCTION_CHARS: usize = 2_000;
pub const MAX_ID_LEN: usize = 128;
pub const MAX_PLANS_PER_AGENT: usize = 16;
pub const MAX_TOTAL_PLANS: usize = 256;
pub const MAX_DEDUPE_ENTRIES: usize = 256;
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
    "ops-head",
    "head of operations",
    "капитан",
    "руководитель",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkerInfo {
    pub id: String,
    pub name: String,
    pub role: String,
    pub binding: String,
    pub skills: Vec<String>,
    /// Crew names this one the first officer (`first_officer`).
    pub officer: bool,
}

impl WorkerInfo {
    pub fn can_delegate(&self) -> bool {
        if self.officer {
            return true;
        }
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
    /// Read from an old file only: the operations watch is gone.
    SkillRemoved,
    AgentExcluded,
    /// Read from a file of the delivery engine: such a plan is switched off (`retire_old_plans`).
    AmbiguousFailure,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub id: String,
    pub agent_id: String,
    /// Read from an old file: an `ops_watch` plan is dropped (`retire_old_plans`).
    #[serde(default, skip_serializing)]
    pub kind: String,
    pub binding: String,
    pub order: String,
    pub schedule: ScheduleSpec,
    pub enabled: bool,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    pub next_due_at_ms: i64,
    pub last_run_at_ms: Option<i64>,
    /// The request id of the letter of the last run; `None` when that run could not be sent.
    #[serde(default)]
    pub last_letter: Option<String>,
    pub hold_reason: Option<HoldReason>,
    pub created_by_actor: Option<String>,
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
    pub plans: Vec<Plan>,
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
    pub order: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minutes: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<String>,
    pub enabled: bool,
    pub worker_connected: bool,
    pub profile_changed: bool,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    pub next_due_at_ms: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_run_at_ms: Option<i64>,
    /// Where the letter of the last run stands, or `not_sent`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_letter: Option<String>,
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
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelError {
    Invalid(&'static str),
    Forbidden(&'static str),
    NotFound(&'static str),
    Conflict(&'static str),
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreatePlanInput {
    pub agent_id: String,
    pub order: String,
    pub request_id: Option<String>,
    pub minutes: Option<u32>,
    pub at: Option<String>,
    pub time_zone: Option<String>,
    #[serde(skip)]
    pub created_by_actor: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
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
        if plan.hold_reason == Some(HoldReason::AgentExcluded) && !plan.enabled {
            continue;
        }
        if is_excluded(&plan.agent_id) {
            plan.enabled = false;
            plan.hold_reason = Some(HoldReason::AgentExcluded);
            plan.updated_at_ms = now_ms;
            changed = true;
        }
    }
    changed
}

/// Rolls forward all overdue enabled plans strictly into the future without running them: each to the
/// first slot of its own grid after `now_ms`. Used across pause/resume boundaries to guarantee zero catchup.
pub fn skip_overdue_after_pause(store: &mut SchedulesStore, now_ms: i64) -> bool {
    let mut changed = false;
    for plan in &mut store.plans {
        if !plan.enabled || plan.hold_reason.is_some() {
            continue;
        }
        if plan.next_due_at_ms <= now_ms
            && let Ok(next) = next_slot_from(&plan.schedule, plan.next_due_at_ms, now_ms)
        {
            plan.next_due_at_ms = next;
            plan.updated_at_ms = now_ms;
            changed = true;
        }
    }
    changed
}

/// The delivery engine held a task whose outcome it did not know until the owner confirmed. There is
/// no such hold now: the plan is switched off and the owner switches it on again. The plans of the
/// operations watch are dropped: the duty works by letters like everyone.
pub fn retire_old_plans(store: &mut SchedulesStore) -> bool {
    let before = store.plans.len();
    store.plans.retain(|plan| plan.kind != "ops_watch");
    let mut changed = store.plans.len() != before;
    for plan in &mut store.plans {
        if plan.hold_reason == Some(HoldReason::AmbiguousFailure) {
            plan.hold_reason = None;
            plan.enabled = false;
            changed = true;
        }
    }
    changed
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
        .filter(|p| p.agent_id == agent_id)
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
        kind: String::new(),
        binding: worker.binding.clone(),
        order,
        schedule,
        enabled: true,
        created_at_ms: now_ms,
        updated_at_ms: now_ms,
        next_due_at_ms,
        last_run_at_ms: None,
        last_letter: None,
        hold_reason: None,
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

    let agent_id = store.plans[idx].agent_id.clone();

    if let Some(new_schedule) = patched_schedule(&store.plans[idx].schedule, &patch)? {
        let next_due = next_due_after(&new_schedule, now_ms)?;
        let plan = &mut store.plans[idx];
        plan.schedule = new_schedule;
        plan.next_due_at_ms = next_due;
    }

    if let Some(order_raw) = patch.order {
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
        let plan = &mut store.plans[idx];
        plan.binding = worker.binding.clone();
        if plan.hold_reason == Some(HoldReason::ProfileChanged) {
            plan.hold_reason = None;
        }
        plan.next_due_at_ms = next_due_after(&plan.schedule, now_ms)?;
    }

    if let Some(enabled) = patch.enabled {
        let plan = &mut store.plans[idx];
        if enabled && !plan.enabled {
            plan.hold_reason = plan
                .hold_reason
                .filter(|h| *h == HoldReason::ProfileChanged);
            plan.next_due_at_ms = next_due_after(&plan.schedule, now_ms)?;
        }
        plan.enabled = enabled;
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
    store.plans.remove(idx);
    Ok(())
}

pub fn plan_to_view(plan: &Plan, staff: &[WorkerInfo], letter: Option<String>) -> PlanView {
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
        order: plan.order.clone(),
        minutes,
        at,
        time_zone,
        enabled: plan.enabled,
        worker_connected,
        profile_changed,
        created_at_ms: plan.created_at_ms,
        updated_at_ms: plan.updated_at_ms,
        next_due_at_ms: plan.next_due_at_ms,
        last_run_at_ms: plan.last_run_at_ms,
        last_letter: letter,
        hold_reason: plan.hold_reason,
        created_by_actor: plan.created_by_actor.clone(),
    }
}
