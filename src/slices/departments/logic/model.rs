//! Domain model and invariants for workspace/departments (F55).
//! Pure deterministic state transitions: shared resource execution, lead handoff
//! preserving history, workstation loss putting queue into waiting_reassignment,
//! and strict mutual exclusion for incompatible concurrent tasks per member.

use serde::{Deserialize, Serialize};

pub(super) const MAX_DEPARTMENTS: usize = 32;
pub(super) const MAX_ORDERS_PER_DEPT: usize = 64;
pub(super) const MAX_HISTORY_PER_DEPT: usize = 128;
pub(super) const MAX_NAME: usize = 80;
pub(super) const MAX_PURPOSE: usize = 400;
pub(super) const MAX_TITLE: usize = 120;
pub(super) const MAX_DETAIL: usize = 600;
pub(super) const MAX_SCOPES: usize = 16;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum ResourceMode {
    #[default]
    Shared,
    Dedicated,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum WorkstationState {
    #[default]
    Active,
    Lost,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Permissions {
    #[serde(default = "yes")]
    pub(super) can_execute: bool,
    #[serde(default = "yes")]
    pub(super) can_assign: bool,
    #[serde(default)]
    pub(super) allow_external: bool,
    #[serde(default)]
    pub(super) scopes: Vec<String>,
}

fn yes() -> bool {
    true
}

impl Default for Permissions {
    fn default() -> Self {
        Self {
            can_execute: true,
            can_assign: true,
            allow_external: false,
            scopes: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum OrderStatus {
    Queued,
    Running,
    WaitingReassignment,
    Done,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DepartmentOrder {
    pub(super) id: String,
    pub(super) title: String,
    pub(super) detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) assignee_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) conflict_group: Option<String>,
    #[serde(default)]
    pub(super) incompatible_with: Vec<String>,
    pub(super) status: OrderStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) result: Option<String>,
    pub(super) created_at: u64,
    pub(super) updated_at: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DepartmentEvent {
    pub(super) id: String,
    pub(super) kind: String,
    pub(super) actor: String,
    pub(super) at: u64,
    pub(super) detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Department {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) purpose: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) lead_id: Option<String>,
    #[serde(default)]
    pub(super) resource_mode: ResourceMode,
    #[serde(default)]
    pub(super) workstation_state: WorkstationState,
    #[serde(default)]
    pub(super) permissions: Permissions,
    #[serde(default)]
    pub(super) queue: Vec<DepartmentOrder>,
    #[serde(default)]
    pub(super) history: Vec<DepartmentEvent>,
    pub(super) created_at: u64,
    pub(super) updated_at: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DepartmentsStore {
    pub(super) revision: u64,
    #[serde(default)]
    pub(super) next_seq: u64,
    #[serde(default)]
    pub(super) departments: Vec<Department>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct OrderDraft {
    pub(super) title: String,
    #[serde(default)]
    pub(super) detail: String,
    #[serde(default)]
    pub(super) assignee_id: Option<String>,
    #[serde(default)]
    pub(super) conflict_group: Option<String>,
    #[serde(default)]
    pub(super) incompatible_with: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DepartmentDraft {
    pub(super) name: String,
    #[serde(default)]
    pub(super) purpose: String,
    #[serde(default)]
    pub(super) lead_id: Option<String>,
    #[serde(default)]
    pub(super) resource_mode: ResourceMode,
    #[serde(default)]
    pub(super) permissions: Permissions,
    #[serde(default)]
    pub(super) first_order: Option<OrderDraft>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DepartmentPatch {
    pub(super) name: Option<String>,
    pub(super) purpose: Option<String>,
    pub(super) lead_id: Option<Option<String>>,
    pub(super) resource_mode: Option<ResourceMode>,
    pub(super) permissions: Option<Permissions>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum ModelError {
    BadRequest(&'static str),
    Forbidden(&'static str),
    NotFound(&'static str),
    Conflict(&'static str, String),
}

fn clean_line(raw: &str, max: usize) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.chars().count() > max || trimmed.chars().any(char::is_control) {
        return None;
    }
    Some(trimmed.to_owned())
}

fn clean_text(raw: &str, max: usize) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.chars().count() > max
        || trimmed
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return None;
    }
    Some(trimmed.to_owned())
}

fn clean_opt_id(raw: Option<&str>) -> Result<Option<String>, ModelError> {
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if s.len() > 96
        || !s
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err(ModelError::BadRequest("invalid identifier"));
    }
    Ok(Some(s.to_owned()))
}

fn clean_permissions(mut p: Permissions) -> Result<Permissions, ModelError> {
    if p.scopes.len() > MAX_SCOPES {
        return Err(ModelError::BadRequest("too many permission scopes"));
    }
    let mut out = Vec::with_capacity(p.scopes.len());
    for scope in p.scopes.drain(..) {
        let s = clean_line(&scope, 48).ok_or(ModelError::BadRequest("invalid permission scope"))?;
        if !s.is_empty() && !out.iter().any(|x: &String| x.eq_ignore_ascii_case(&s)) {
            out.push(s);
        }
    }
    p.scopes = out;
    Ok(p)
}

fn fold_name(s: &str) -> String {
    s.trim().to_lowercase().replace('ё', "е")
}

fn push_event(
    next_seq: &mut u64,
    dept: &mut Department,
    kind: &str,
    actor: &str,
    at: u64,
    detail: impl Into<String>,
) {
    *next_seq += 1;
    let seq = *next_seq;
    dept.history.push(DepartmentEvent {
        id: format!("ev-{at}-{seq}"),
        kind: kind.to_owned(),
        actor: actor.to_owned(),
        at,
        detail: detail.into(),
    });
    if dept.history.len() > MAX_HISTORY_PER_DEPT {
        let drop_n = dept.history.len() - MAX_HISTORY_PER_DEPT;
        dept.history.drain(..drop_n);
    }
}

fn orders_incompatible(a: &DepartmentOrder, b: &DepartmentOrder) -> bool {
    if let (Some(ga), Some(gb)) = (&a.conflict_group, &b.conflict_group)
        && !ga.is_empty()
        && ga.eq_ignore_ascii_case(gb)
    {
        return true;
    }
    let matches_ref = |list: &[String], target: &DepartmentOrder| {
        list.iter().any(|item| {
            item.eq_ignore_ascii_case(&target.id)
                || target
                    .conflict_group
                    .as_deref()
                    .is_some_and(|g| item.eq_ignore_ascii_case(g))
        })
    };
    matches_ref(&a.incompatible_with, b) || matches_ref(&b.incompatible_with, a)
}

fn check_member_compatibility(
    store: &DepartmentsStore,
    assignee: &str,
    candidate: &DepartmentOrder,
) -> Result<(), ModelError> {
    for dept in &store.departments {
        for other in &dept.queue {
            if other.id == candidate.id || other.status != OrderStatus::Running {
                continue;
            }
            if other.assignee_id.as_deref() == Some(assignee)
                && orders_incompatible(candidate, other)
            {
                return Err(ModelError::Conflict(
                    "incompatible_task",
                    format!(
                        "Сотрудник уже исполняет несовместимую задачу «{}»",
                        other.title
                    ),
                ));
            }
        }
    }
    Ok(())
}

fn build_order(draft: OrderDraft, seq: u64, now: u64) -> Result<DepartmentOrder, ModelError> {
    let title = clean_line(&draft.title, MAX_TITLE)
        .filter(|s| !s.is_empty())
        .ok_or(ModelError::BadRequest("order title is required"))?;
    let detail = clean_text(&draft.detail, MAX_DETAIL)
        .ok_or(ModelError::BadRequest("invalid order detail"))?;
    let assignee_id = clean_opt_id(draft.assignee_id.as_deref())?;
    let conflict_group = clean_opt_id(draft.conflict_group.as_deref())?;
    if draft.incompatible_with.len() > 16 {
        return Err(ModelError::BadRequest("too many incompatible references"));
    }
    let mut incompatible_with = Vec::with_capacity(draft.incompatible_with.len());
    for raw in draft.incompatible_with {
        if let Some(id) = clean_opt_id(Some(&raw))?
            && !incompatible_with
                .iter()
                .any(|x: &String| x.eq_ignore_ascii_case(&id))
        {
            incompatible_with.push(id);
        }
    }
    Ok(DepartmentOrder {
        id: format!("ord-{now}-{seq}"),
        title,
        detail,
        assignee_id,
        conflict_group,
        incompatible_with,
        status: OrderStatus::Queued,
        result: None,
        created_at: now,
        updated_at: now,
    })
}

pub(super) fn create_department(
    store: &mut DepartmentsStore,
    draft: DepartmentDraft,
    actor: &str,
    now: u64,
) -> Result<Department, ModelError> {
    if store.departments.len() >= MAX_DEPARTMENTS {
        return Err(ModelError::Conflict(
            "limit_reached",
            "Достигнут предел числа отделов".into(),
        ));
    }
    let name = clean_line(&draft.name, MAX_NAME)
        .filter(|s| !s.is_empty())
        .ok_or(ModelError::BadRequest("department name is required"))?;
    let key = fold_name(&name);
    if store.departments.iter().any(|d| fold_name(&d.name) == key) {
        return Err(ModelError::Conflict(
            "duplicate_name",
            "Отдел с таким названием уже существует".into(),
        ));
    }
    let purpose = clean_text(&draft.purpose, MAX_PURPOSE)
        .ok_or(ModelError::BadRequest("invalid department purpose"))?;
    let lead_id = clean_opt_id(draft.lead_id.as_deref())?;
    let permissions = clean_permissions(draft.permissions)?;
    let mut seq = store.next_seq;
    seq += 1;
    let id = format!("dept-{now}-{seq}");
    let mut dept = Department {
        id,
        name: name.clone(),
        purpose,
        lead_id: lead_id.clone(),
        resource_mode: draft.resource_mode,
        workstation_state: WorkstationState::Active,
        permissions,
        queue: Vec::new(),
        history: Vec::new(),
        created_at: now,
        updated_at: now,
    };
    push_event(
        &mut seq,
        &mut dept,
        "created",
        actor,
        now,
        format!(
            "Создан отдел «{}» (ответственный: {})",
            name,
            lead_id.as_deref().unwrap_or("не назначен")
        ),
    );
    if let Some(first) = draft.first_order {
        seq += 1;
        let mut order = build_order(first, seq, now)?;
        if order.assignee_id.is_none() {
            order.assignee_id = dept.lead_id.clone();
        }
        push_event(
            &mut seq,
            &mut dept,
            "order_added",
            actor,
            now,
            format!("Поручение в очереди: «{}»", order.title),
        );
        dept.queue.push(order);
    }
    store.next_seq = seq;
    store.revision += 1;
    store.departments.push(dept.clone());
    Ok(dept)
}

fn find_dept_idx(store: &DepartmentsStore, id: &str) -> Result<usize, ModelError> {
    store
        .departments
        .iter()
        .position(|d| d.id == id)
        .ok_or(ModelError::NotFound("department not found"))
}

fn find_order_idx(dept: &Department, order_id: &str) -> Result<usize, ModelError> {
    dept.queue
        .iter()
        .position(|o| o.id == order_id)
        .ok_or(ModelError::NotFound("order not found"))
}

fn commit_dept(store: &mut DepartmentsStore, idx: usize, now: u64) -> Department {
    store.departments[idx].updated_at = now;
    let out = store.departments[idx].clone();
    store.revision += 1;
    out
}

pub(super) fn update_department(
    store: &mut DepartmentsStore,
    id: &str,
    patch: DepartmentPatch,
    actor: &str,
    now: u64,
) -> Result<Department, ModelError> {
    if let Some(ref raw_name) = patch.name {
        let name = clean_line(raw_name, MAX_NAME)
            .filter(|s| !s.is_empty())
            .ok_or(ModelError::BadRequest("department name is required"))?;
        let key = fold_name(&name);
        if store
            .departments
            .iter()
            .any(|d| d.id != id && fold_name(&d.name) == key)
        {
            return Err(ModelError::Conflict(
                "duplicate_name",
                "Отдел с таким названием уже существует".into(),
            ));
        }
    }
    let idx = find_dept_idx(store, id)?;
    let dept = &mut store.departments[idx];
    if let Some(raw_name) = patch.name {
        dept.name = clean_line(&raw_name, MAX_NAME)
            .filter(|s| !s.is_empty())
            .ok_or(ModelError::BadRequest("department name is required"))?;
    }
    if let Some(raw_purpose) = patch.purpose {
        dept.purpose = clean_text(&raw_purpose, MAX_PURPOSE)
            .ok_or(ModelError::BadRequest("invalid department purpose"))?;
    }
    if let Some(mode) = patch.resource_mode {
        dept.resource_mode = mode;
    }
    if let Some(perms) = patch.permissions {
        dept.permissions = clean_permissions(perms)?;
    }
    if let Some(next_lead_raw) = patch.lead_id {
        let next_lead = clean_opt_id(next_lead_raw.as_deref())?;
        if next_lead != dept.lead_id {
            let prev = dept
                .lead_id
                .clone()
                .unwrap_or_else(|| "не назначен".to_owned());
            let next_label = next_lead
                .clone()
                .unwrap_or_else(|| "не назначен".to_owned());
            dept.lead_id = next_lead;
            push_event(
                &mut store.next_seq,
                dept,
                "lead_changed",
                actor,
                now,
                format!("Смена ответственного: {prev} → {next_label}"),
            );
        }
    }
    Ok(commit_dept(store, idx, now))
}

pub(super) fn add_order(
    store: &mut DepartmentsStore,
    dept_id: &str,
    draft: OrderDraft,
    actor: &str,
    now: u64,
) -> Result<(Department, DepartmentOrder), ModelError> {
    let idx = find_dept_idx(store, dept_id)?;
    let dept = &mut store.departments[idx];
    if dept.queue.len() >= MAX_ORDERS_PER_DEPT {
        return Err(ModelError::Conflict(
            "queue_full",
            "Очередь поручений отдела заполнена".into(),
        ));
    }
    let next_order_seq = store.next_seq + 1;
    let mut order = build_order(draft, next_order_seq, now)?;
    store.next_seq = next_order_seq;
    if order.assignee_id.is_none() {
        order.assignee_id = dept.lead_id.clone();
    }
    if dept.workstation_state == WorkstationState::Lost {
        order.status = OrderStatus::WaitingReassignment;
    }
    push_event(
        &mut store.next_seq,
        dept,
        "order_added",
        actor,
        now,
        format!("Добавлено поручение «{}»", order.title),
    );
    dept.queue.push(order.clone());
    Ok((commit_dept(store, idx, now), order))
}

pub(super) fn start_order(
    store: &mut DepartmentsStore,
    dept_id: &str,
    order_id: &str,
    assignee_override: Option<&str>,
    actor: &str,
    now: u64,
) -> Result<(Department, DepartmentOrder), ModelError> {
    let dept_idx = find_dept_idx(store, dept_id)?;
    let dept_snap = &store.departments[dept_idx];
    if !dept_snap.permissions.can_execute {
        return Err(ModelError::Forbidden(
            "У отдела нет права на исполнение поручений",
        ));
    }
    if dept_snap.workstation_state == WorkstationState::Lost {
        return Err(ModelError::Conflict(
            "workstation_lost",
            "Рабочее место потеряно: очередь ждёт переназначения".into(),
        ));
    }
    let order_idx = find_order_idx(dept_snap, order_id)?;
    let mut candidate = dept_snap.queue[order_idx].clone();
    if candidate.status == OrderStatus::Running {
        return Err(ModelError::Conflict(
            "already_running",
            "Поручение уже выполняется".into(),
        ));
    }
    if matches!(candidate.status, OrderStatus::Done | OrderStatus::Cancelled) {
        return Err(ModelError::Conflict(
            "order_closed",
            "Завершённое или отменённое поручение нельзя запустить повторно".into(),
        ));
    }
    if let Some(override_id) = clean_opt_id(assignee_override)? {
        if !dept_snap.permissions.can_assign
            && candidate.assignee_id.as_deref() != Some(override_id.as_str())
        {
            return Err(ModelError::Forbidden(
                "У отдела нет права переназначать поручения",
            ));
        }
        candidate.assignee_id = Some(override_id);
    } else if candidate.assignee_id.is_none() {
        candidate.assignee_id = dept_snap.lead_id.clone();
    }
    let Some(assignee) = candidate.assignee_id.clone() else {
        return Err(ModelError::Conflict(
            "no_assignee",
            "Для запуска поручения назначьте ответственного или исполнителя".into(),
        ));
    };
    check_member_compatibility(store, &assignee, &candidate)?;
    candidate.status = OrderStatus::Running;
    candidate.updated_at = now;

    let dept = &mut store.departments[dept_idx];
    dept.queue[order_idx] = candidate.clone();
    let mode_label = match dept.resource_mode {
        ResourceMode::Shared => "общем ресурсе",
        ResourceMode::Dedicated => "выделенном посту",
    };
    push_event(
        &mut store.next_seq,
        dept,
        "order_started",
        actor,
        now,
        format!(
            "Поручение «{}» запущено ({assignee}) на {mode_label}",
            candidate.title
        ),
    );
    Ok((commit_dept(store, dept_idx, now), candidate))
}

pub(super) fn complete_order(
    store: &mut DepartmentsStore,
    dept_id: &str,
    order_id: &str,
    result_text: &str,
    actor: &str,
    now: u64,
) -> Result<(Department, DepartmentOrder), ModelError> {
    let result = clean_text(result_text, MAX_DETAIL)
        .ok_or(ModelError::BadRequest("invalid order result"))?;
    let idx = find_dept_idx(store, dept_id)?;
    let dept = &mut store.departments[idx];
    let order_idx = find_order_idx(dept, order_id)?;
    let order = &mut dept.queue[order_idx];
    if order.status != OrderStatus::Running {
        return Err(ModelError::Conflict(
            "not_running",
            "Завершить можно только запущенное поручение".into(),
        ));
    }
    order.status = OrderStatus::Done;
    order.result = Some(result);
    order.updated_at = now;
    let done = order.clone();
    push_event(
        &mut store.next_seq,
        dept,
        "order_completed",
        actor,
        now,
        format!("Завершено поручение «{}»", done.title),
    );
    Ok((commit_dept(store, idx, now), done))
}

pub(super) fn set_workstation_state(
    store: &mut DepartmentsStore,
    dept_id: &str,
    state: WorkstationState,
    actor: &str,
    now: u64,
) -> Result<Department, ModelError> {
    let idx = find_dept_idx(store, dept_id)?;
    let dept = &mut store.departments[idx];
    if dept.workstation_state == state {
        return Ok(dept.clone());
    }
    dept.workstation_state = state;
    match state {
        WorkstationState::Lost => {
            let mut held = 0usize;
            for order in &mut dept.queue {
                if matches!(order.status, OrderStatus::Running | OrderStatus::Queued) {
                    order.status = OrderStatus::WaitingReassignment;
                    order.updated_at = now;
                    held += 1;
                }
            }
            push_event(
                &mut store.next_seq,
                dept,
                "workstation_lost",
                actor,
                now,
                format!("Рабочее место потеряно: в ожидании переназначения {held}"),
            );
        }
        WorkstationState::Active => {
            for order in &mut dept.queue {
                if order.status == OrderStatus::WaitingReassignment {
                    order.status = OrderStatus::Queued;
                    order.updated_at = now;
                }
            }
            push_event(
                &mut store.next_seq,
                dept,
                "workstation_restored",
                actor,
                now,
                "Рабочее место восстановлено; очередь готова к продолжению",
            );
        }
    }
    Ok(commit_dept(store, idx, now))
}

pub(super) fn reassign_order(
    store: &mut DepartmentsStore,
    dept_id: &str,
    order_id: &str,
    assignee_id: &str,
    resume_immediately: bool,
    actor: &str,
    now: u64,
) -> Result<(Department, DepartmentOrder), ModelError> {
    let next_assignee =
        clean_opt_id(Some(assignee_id))?.ok_or(ModelError::BadRequest("assigneeId is required"))?;
    let dept_idx = find_dept_idx(store, dept_id)?;
    let dept_snap = &store.departments[dept_idx];
    if !dept_snap.permissions.can_assign {
        return Err(ModelError::Forbidden(
            "У отдела нет права переназначать поручения",
        ));
    }
    let order_idx = find_order_idx(dept_snap, order_id)?;
    let mut candidate = dept_snap.queue[order_idx].clone();
    if matches!(candidate.status, OrderStatus::Done | OrderStatus::Cancelled) {
        return Err(ModelError::Conflict(
            "order_closed",
            "Закрытое поручение нельзя переназначить".into(),
        ));
    }
    if resume_immediately {
        if !dept_snap.permissions.can_execute {
            return Err(ModelError::Forbidden(
                "У отдела нет права на исполнение поручений",
            ));
        }
        if dept_snap.workstation_state == WorkstationState::Lost {
            return Err(ModelError::Conflict(
                "workstation_lost",
                "Рабочее место потеряно: сначала восстановите рабочее место".into(),
            ));
        }
        check_member_compatibility(store, &next_assignee, &candidate)?;
        candidate.status = OrderStatus::Running;
    } else if candidate.status == OrderStatus::Running {
        check_member_compatibility(store, &next_assignee, &candidate)?;
    } else if dept_snap.workstation_state == WorkstationState::Active {
        candidate.status = OrderStatus::Queued;
    }
    let prev = candidate
        .assignee_id
        .clone()
        .unwrap_or_else(|| "не назначен".to_owned());
    candidate.assignee_id = Some(next_assignee.clone());
    candidate.updated_at = now;

    let dept = &mut store.departments[dept_idx];
    dept.queue[order_idx] = candidate.clone();
    push_event(
        &mut store.next_seq,
        dept,
        "order_reassigned",
        actor,
        now,
        format!(
            "Переназначено поручение «{}»: {prev} → {next_assignee}",
            candidate.title
        ),
    );
    Ok((commit_dept(store, dept_idx, now), candidate))
}

pub(super) fn delete_department(
    store: &mut DepartmentsStore,
    dept_id: &str,
) -> Result<(), ModelError> {
    let idx = find_dept_idx(store, dept_id)?;
    if store.departments[idx]
        .queue
        .iter()
        .any(|o| o.status == OrderStatus::Running)
    {
        return Err(ModelError::Conflict(
            "active_orders",
            "Нельзя удалить отдел, пока в нём есть запущенные поручения".into(),
        ));
    }
    store.departments.remove(idx);
    store.revision += 1;
    Ok(())
}
