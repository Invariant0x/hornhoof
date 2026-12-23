//! Domain model and invariants for shared/departments (F55).
//! Pure deterministic state transitions: shared resource execution, lead handoff
//! preserving history, workstation loss putting queue into waiting_reassignment,
//! and strict mutual exclusion for incompatible concurrent tasks per member.

use app_core::git_ref::valid_branch;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

pub(super) const MAX_DEPARTMENTS: usize = 32;
pub(super) const MAX_ORDERS_PER_DEPT: usize = 64;
pub(super) const MAX_HISTORY_PER_DEPT: usize = 128;
pub(super) const MAX_NAME: usize = 80;
pub(super) const MAX_PURPOSE: usize = 400;
pub(super) const MAX_TITLE: usize = 120;
pub(super) const MAX_DETAIL: usize = 600;
pub(super) const MAX_SCOPES: usize = 16;
pub(super) const MAX_REPOSITORIES: usize = 16;
/// Agents and people of a department's group (D1 `roster`), each.
pub(super) const MAX_MEMBERS: usize = 150;
const MAX_REPO_NAME: usize = 60;
const MAX_REPO_URL: usize = 300;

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

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DepartmentEventMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) department_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) order_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) member_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) from_member_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) to_member_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) resource_mode: Option<ResourceMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) repository_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) branch: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DepartmentEvent {
    pub(super) id: String,
    pub(super) kind: String,
    pub(super) actor: String,
    pub(super) at: u64,
    pub(super) detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) meta: Option<DepartmentEventMeta>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Department {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) purpose: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) lead_id: Option<String>,
    /// D1: the agents of the department's group (crew ids), without repeats.
    #[serde(default)]
    pub(super) agent_ids: Vec<String>,
    /// D1: the people of the department's group (membership ids), without repeats.
    #[serde(default)]
    pub(super) person_ids: Vec<String>,
    #[serde(default)]
    pub(super) resource_mode: ResourceMode,
    #[serde(default)]
    pub(super) workstation_state: WorkstationState,
    #[serde(default)]
    pub(super) permissions: Permissions,
    #[serde(default)]
    pub(super) queue: Vec<DepartmentOrder>,
    /// F55→F07: the Git repositories a task of this department may be given. Addresses only, no secrets.
    #[serde(default)]
    pub(super) repositories: Vec<Repository>,
    #[serde(default)]
    pub(super) history: Vec<DepartmentEvent>,
    pub(super) created_at: u64,
    pub(super) updated_at: u64,
}

/// A repository of a department: the address agents work against and the base branch features start from.
/// `folder` is where it is cloned for the department (the end of its address); two of one department never share it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Repository {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) url: String,
    pub(super) branch: String,
    pub(super) folder: String,
    /// F07: how the project of this repository is checked: an image by digest, an argv, a timeout in seconds
    /// (all three or none; read only through `check_of`). Nothing here is a secret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) check_image: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) check_command: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) check_timeout_sec: Option<u32>,
    pub(super) created_at: u64,
    pub(super) updated_at: u64,
}

/// A repository as the owner adds it. A token or any other field is refused, so no secret is ever kept.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct RepositoryDraft {
    #[serde(default)]
    pub(super) name: Option<String>,
    pub(super) url: String,
    #[serde(default)]
    pub(super) branch: Option<String>,
    /// F07: the three fields of the check, whole or none (see [`clean_check`]).
    #[serde(default)]
    pub(super) check_image: Option<Value>,
    #[serde(default)]
    pub(super) check_command: Option<Value>,
    #[serde(default)]
    pub(super) check_timeout_sec: Option<Value>,
}

/// What may change on a repository: its name and base branch. Another address is another repository.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct RepositoryPatch {
    #[serde(default)]
    pub(super) name: Option<String>,
    #[serde(default)]
    pub(super) branch: Option<String>,
    /// F07: the check, all three or none; absent leaves it, three nulls clear it, three values replace it.
    #[serde(default, deserialize_with = "present")]
    pub(super) check_image: Option<Option<Value>>,
    #[serde(default, deserialize_with = "present")]
    pub(super) check_command: Option<Option<Value>>,
    #[serde(default, deserialize_with = "present")]
    pub(super) check_timeout_sec: Option<Option<Value>>,
}

/// A field that is there at all, even as null: absent is `None`, null is `Some(None)`.
fn present<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

/// How a repository's project is checked, whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CheckSpec {
    pub(super) image: String,
    pub(super) command: Vec<String>,
    pub(super) timeout_sec: u32,
}

const CHECK_INVALID: ModelError = ModelError::BadRequest(
    "repo_check_invalid: the check is an image by digest (sha256: and 64 lowercase hex), a command of 1-32 arguments of 1-256 characters and a timeout of 1-900 seconds, all three or none",
);

/// The one definition of the limits of a repository's check, for the add and the change: all three absent is
/// no check; all three given and valid is one; anything else (a part, a tag instead of a digest, upper case,
/// an empty or too long or control-character argument, a timeout outside 1-900 or not a whole number) is
/// refused whole.
pub(super) fn clean_check(
    image: Option<&Value>,
    command: Option<&Value>,
    timeout: Option<&Value>,
) -> Result<Option<CheckSpec>, ModelError> {
    let (image, command, timeout) = match (image, command, timeout) {
        (None, None, None) => return Ok(None),
        (Some(image), Some(command), Some(timeout)) => (image, command, timeout),
        _ => return Err(CHECK_INVALID),
    };
    let image = image.as_str().ok_or(CHECK_INVALID)?;
    let digest = image.strip_prefix("sha256:").ok_or(CHECK_INVALID)?;
    if digest.len() != 64
        || !digest
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err(CHECK_INVALID);
    }
    let command = command
        .as_array()
        .ok_or(CHECK_INVALID)?
        .iter()
        .map(|part| part.as_str().map(str::to_owned))
        .collect::<Option<Vec<String>>>()
        .ok_or(CHECK_INVALID)?;
    let argument = |part: &String| {
        (1..=256).contains(&part.chars().count()) && !part.chars().any(char::is_control)
    };
    if !(1..=32).contains(&command.len()) || !command.iter().all(argument) {
        return Err(CHECK_INVALID);
    }
    let timeout_sec = timeout
        .as_u64()
        .filter(|n| (1..=900).contains(n))
        .and_then(|n| u32::try_from(n).ok())
        .ok_or(CHECK_INVALID)?;
    Ok(Some(CheckSpec {
        image: image.to_owned(),
        command,
        timeout_sec,
    }))
}

/// The check of a repository when it has all three.
pub(super) fn check_of(repo: &Repository) -> Option<CheckSpec> {
    Some(CheckSpec {
        image: repo.check_image.clone()?,
        command: repo.check_command.clone()?,
        timeout_sec: repo.check_timeout_sec?,
    })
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
    #[serde(default)]
    pub(super) agent_ids: Vec<String>,
    #[serde(default)]
    pub(super) person_ids: Vec<String>,
    /// A repeated creation (the first officer asks again): when a department of this name exists, use it
    /// instead of refusing (see `ensure_department`).
    #[serde(default)]
    pub(super) reuse: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DepartmentPatch {
    pub(super) name: Option<String>,
    pub(super) purpose: Option<String>,
    /// Absent leaves the lead; null takes it away.
    #[serde(default, deserialize_with = "present")]
    pub(super) lead_id: Option<Option<String>>,
    pub(super) resource_mode: Option<ResourceMode>,
    pub(super) permissions: Option<Permissions>,
    #[serde(default)]
    pub(super) agent_ids: Option<Vec<String>>,
    #[serde(default)]
    pub(super) person_ids: Option<Vec<String>>,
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

/// Valid ids in their first order, without repeats; at most [`MAX_MEMBERS`] of them.
fn clean_members(raw: &[String]) -> Result<Vec<String>, ModelError> {
    let mut ids: Vec<String> = Vec::new();
    for item in raw {
        let id = clean_opt_id(Some(item.as_str()))?
            .ok_or(ModelError::BadRequest("invalid identifier"))?;
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    if ids.len() > MAX_MEMBERS {
        return Err(ModelError::BadRequest("too many members in the department"));
    }
    Ok(ids)
}

fn members_changed(seq: &mut u64, dept: &mut Department, actor: &str, now: u64) {
    let count = dept.agent_ids.len() + dept.person_ids.len();
    push_event(
        seq,
        dept,
        "members_changed",
        actor,
        now,
        format!(
            "Состав отдела: агентов {}, людей {}",
            dept.agent_ids.len(),
            dept.person_ids.len()
        ),
        Some(DepartmentEventMeta {
            count: Some(count),
            ..DepartmentEventMeta::default()
        }),
    );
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
    meta: Option<DepartmentEventMeta>,
) {
    *next_seq += 1;
    let seq = *next_seq;
    dept.history.push(DepartmentEvent {
        id: format!("ev-{at}-{seq}"),
        kind: kind.to_owned(),
        actor: actor.to_owned(),
        at,
        detail: detail.into(),
        meta,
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
    let agent_ids = clean_members(&draft.agent_ids)?;
    let person_ids = clean_members(&draft.person_ids)?;
    let mut seq = store.next_seq;
    seq += 1;
    let id = format!("dept-{now}-{seq}");
    let mut dept = Department {
        id,
        name: name.clone(),
        purpose,
        lead_id: lead_id.clone(),
        agent_ids,
        person_ids,
        resource_mode: draft.resource_mode,
        workstation_state: WorkstationState::Active,
        permissions,
        queue: Vec::new(),
        repositories: Vec::new(),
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
        Some(DepartmentEventMeta {
            department_name: Some(name.clone()),
            member_id: lead_id.clone(),
            ..DepartmentEventMeta::default()
        }),
    );
    if !dept.agent_ids.is_empty() || !dept.person_ids.is_empty() {
        members_changed(&mut seq, &mut dept, actor, now);
    }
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
            Some(DepartmentEventMeta {
                order_title: Some(order.title.clone()),
                ..DepartmentEventMeta::default()
            }),
        );
        dept.queue.push(order);
    }
    store.next_seq = seq;
    store.revision += 1;
    store.departments.push(dept.clone());
    Ok(dept)
}

/// The department of this name when `draft.reuse` and it exists, untouched: nothing of the repeat is applied
/// (not the lead, group, permissions, mode, repositories or queue), so the revision stays and a repository the
/// owner took away stays taken away. Otherwise the department is created, and an existing name without `reuse`
/// is refused (`duplicate_name`) as the manual form always did. The flag says whether it was created now.
pub(super) fn ensure_department(
    store: &mut DepartmentsStore,
    draft: DepartmentDraft,
    actor: &str,
    now: u64,
) -> Result<(Department, bool), ModelError> {
    if draft.reuse {
        let key = clean_line(&draft.name, MAX_NAME).map(|name| fold_name(&name));
        if let Some(found) = store
            .departments
            .iter()
            .find(|d| Some(fold_name(&d.name)) == key)
        {
            return Ok((found.clone(), false));
        }
    }
    create_department(store, draft, actor, now).map(|department| (department, true))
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
    let agents = patch.agent_ids.as_deref().map(clean_members).transpose()?;
    let people = patch.person_ids.as_deref().map(clean_members).transpose()?;
    let dept = &mut store.departments[idx];
    let mut roster_changed = false;
    if let Some(agents) = agents.filter(|a| *a != dept.agent_ids) {
        dept.agent_ids = agents;
        roster_changed = true;
    }
    if let Some(people) = people.filter(|p| *p != dept.person_ids) {
        dept.person_ids = people;
        roster_changed = true;
    }
    if roster_changed {
        members_changed(&mut store.next_seq, dept, actor, now);
    }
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
            let prev_id = dept.lead_id.clone();
            let prev = prev_id.clone().unwrap_or_else(|| "не назначен".to_owned());
            let next_label = next_lead
                .clone()
                .unwrap_or_else(|| "не назначен".to_owned());
            let next_id = next_lead.clone();
            dept.lead_id = next_lead;
            push_event(
                &mut store.next_seq,
                dept,
                "lead_changed",
                actor,
                now,
                format!("Смена ответственного: {prev} → {next_label}"),
                Some(DepartmentEventMeta {
                    from_member_id: prev_id,
                    to_member_id: next_id,
                    ..DepartmentEventMeta::default()
                }),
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
        // The oldest order that is over makes room; the history keeps what happened to it.
        let over =
            |o: &DepartmentOrder| matches!(o.status, OrderStatus::Done | OrderStatus::Cancelled);
        if let Some(oldest) = dept.queue.iter().position(over) {
            dept.queue.remove(oldest);
        }
    }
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
        Some(DepartmentEventMeta {
            order_title: Some(order.title.clone()),
            ..DepartmentEventMeta::default()
        }),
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
            "Доступ к рабочему ресурсу потерян: очередь ждёт переназначения".into(),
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
    let resource_mode = dept.resource_mode;
    let mode_label = match resource_mode {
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
        Some(DepartmentEventMeta {
            order_title: Some(candidate.title.clone()),
            member_id: Some(assignee),
            resource_mode: Some(resource_mode),
            ..DepartmentEventMeta::default()
        }),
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
        Some(DepartmentEventMeta {
            order_title: Some(done.title.clone()),
            ..DepartmentEventMeta::default()
        }),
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
                format!("Доступ к рабочему ресурсу потерян: в ожидании переназначения {held}"),
                Some(DepartmentEventMeta {
                    count: Some(held),
                    ..DepartmentEventMeta::default()
                }),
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
                "Доступ к рабочему ресурсу восстановлен; очередь готова к продолжению",
                None,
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
                "Доступ к рабочему ресурсу потерян: сначала восстановите доступ".into(),
            ));
        }
        check_member_compatibility(store, &next_assignee, &candidate)?;
        candidate.status = OrderStatus::Running;
    } else if candidate.status == OrderStatus::Running {
        check_member_compatibility(store, &next_assignee, &candidate)?;
    } else if dept_snap.workstation_state == WorkstationState::Active {
        candidate.status = OrderStatus::Queued;
    }
    let prev_id = candidate.assignee_id.clone();
    let prev = prev_id.clone().unwrap_or_else(|| "не назначен".to_owned());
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
        Some(DepartmentEventMeta {
            order_title: Some(candidate.title.clone()),
            from_member_id: prev_id,
            to_member_id: Some(next_assignee),
            ..DepartmentEventMeta::default()
        }),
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

// ── Repositories (F55→F07) ───────────────────────────────────────────────────────────────────

/// The address without the ending `/` or `.git`, lower-cased: one repository under any spelling, as hosts read it.
fn bare_url(url: &str) -> String {
    let trimmed = url.trim_end_matches('/');
    let trimmed = trimmed
        .strip_suffix(".git")
        .or_else(|| trimmed.strip_suffix(".GIT"))
        .unwrap_or(trimmed);
    trimmed.to_lowercase()
}

/// The folder a repository is cloned into: the last segment of its address without `.git`.
fn folder_of(url: &str) -> Option<String> {
    let last = url.trim_end_matches('/').rsplit('/').next()?;
    let name = last
        .strip_suffix(".git")
        .or_else(|| last.strip_suffix(".GIT"))
        .unwrap_or(last);
    let safe = !name.is_empty()
        && name != "."
        && name != ".."
        && name.len() <= 100
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    safe.then(|| name.to_owned())
}

/// An `https` address of a repository with a host and a path, and no credentials, query or fragment.
/// The message never repeats the address, so a pasted token cannot come back in a response.
pub(super) fn clean_repo_url(raw: &str) -> Result<(String, String), ModelError> {
    let url = raw.trim();
    let invalid = ModelError::BadRequest(
        "repo_invalid: use an https address of a repository without credentials",
    );
    let rest = url.strip_prefix("https://").ok_or(invalid)?;
    if url.len() > MAX_REPO_URL
        || url.chars().any(|c| c.is_whitespace() || c.is_control())
        || rest.contains(['@', '?', '#', '\\'])
    {
        return Err(ModelError::BadRequest(
            "repo_invalid: use an https address of a repository without credentials",
        ));
    }
    let (host, path) = rest.split_once('/').ok_or(ModelError::BadRequest(
        "repo_invalid: use an https address of a repository without credentials",
    ))?;
    let host_ok = !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'));
    let segments_ok = path
        .trim_end_matches('/')
        .split('/')
        .all(|seg| !seg.is_empty() && seg != "." && seg != "..");
    let folder =
        folder_of(url)
            .filter(|_| host_ok && segments_ok)
            .ok_or(ModelError::BadRequest(
                "repo_invalid: use an https address of a repository without credentials",
            ))?;
    Ok((url.to_owned(), folder))
}

/// The base branch of a repository: empty is `main`, anything else must be a plain branch name
/// (`app_core::git_ref::valid_branch`).
pub(super) fn clean_branch(raw: Option<&str>) -> Result<String, ModelError> {
    let branch = raw
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("main");
    if !valid_branch(branch) {
        return Err(ModelError::BadRequest(
            "repo_invalid: use a plain branch name",
        ));
    }
    Ok(branch.to_owned())
}

fn clean_repo_name(raw: Option<&str>, fallback: &str) -> Result<String, ModelError> {
    let given = raw.map(str::trim).filter(|s| !s.is_empty());
    let name = given.unwrap_or(fallback);
    clean_line(name, MAX_REPO_NAME)
        .filter(|s| !s.is_empty())
        .ok_or(ModelError::BadRequest(
            "repo_invalid: invalid repository name",
        ))
}

fn find_repo_idx(dept: &Department, repo_id: &str) -> Result<usize, ModelError> {
    dept.repositories
        .iter()
        .position(|r| r.id == repo_id)
        .ok_or(ModelError::NotFound("repository not found"))
}

pub(super) fn add_repository(
    store: &mut DepartmentsStore,
    dept_id: &str,
    draft: RepositoryDraft,
    actor: &str,
    now: u64,
) -> Result<(Department, Repository), ModelError> {
    let idx = find_dept_idx(store, dept_id)?;
    let (url, folder) = clean_repo_url(&draft.url)?;
    let branch = clean_branch(draft.branch.as_deref())?;
    let check = clean_check(
        draft.check_image.as_ref(),
        draft.check_command.as_ref(),
        draft.check_timeout_sec.as_ref(),
    )?;
    let name = clean_repo_name(draft.name.as_deref(), &folder)?;
    let dept = &store.departments[idx];
    if dept.repositories.len() >= MAX_REPOSITORIES {
        return Err(ModelError::Conflict(
            "limit_reached",
            "Достигнут предел числа репозиториев отдела".into(),
        ));
    }
    if dept
        .repositories
        .iter()
        .any(|r| bare_url(&r.url) == bare_url(&url))
    {
        return Err(ModelError::Conflict(
            "repo_duplicate",
            "Этот репозиторий уже есть в отделе".into(),
        ));
    }
    if let Some(other) = dept
        .repositories
        .iter()
        .find(|r| r.folder.eq_ignore_ascii_case(&folder))
    {
        return Err(ModelError::Conflict(
            "repo_folder_taken",
            format!(
                "Репозиторий «{}» отдела уже занимает папку ./{}: у двух репозиториев одного отдела не может быть одной папки",
                other.name, other.folder
            ),
        ));
    }
    store.next_seq += 1;
    let repo = Repository {
        id: format!("repo-{now}-{}", store.next_seq),
        name,
        url,
        branch,
        folder,
        check_image: check.as_ref().map(|c| c.image.clone()),
        check_command: check.as_ref().map(|c| c.command.clone()),
        check_timeout_sec: check.as_ref().map(|c| c.timeout_sec),
        created_at: now,
        updated_at: now,
    };
    let dept = &mut store.departments[idx];
    dept.repositories.push(repo.clone());
    push_event(
        &mut store.next_seq,
        dept,
        "repository_added",
        actor,
        now,
        format!("Добавлен репозиторий «{}» ({})", repo.name, repo.url),
        Some(DepartmentEventMeta {
            repository_name: Some(repo.name.clone()),
            branch: Some(repo.branch.clone()),
            ..DepartmentEventMeta::default()
        }),
    );
    Ok((commit_dept(store, idx, now), repo))
}

pub(super) fn update_repository(
    store: &mut DepartmentsStore,
    dept_id: &str,
    repo_id: &str,
    patch: RepositoryPatch,
    actor: &str,
    now: u64,
) -> Result<(Department, Repository), ModelError> {
    let idx = find_dept_idx(store, dept_id)?;
    let repo_idx = find_repo_idx(&store.departments[idx], repo_id)?;
    let current = store.departments[idx].repositories[repo_idx].clone();
    let name = match patch.name.as_deref() {
        Some(raw) => clean_repo_name(Some(raw), "")?,
        None => current.name.clone(),
    };
    let branch = match patch.branch.as_deref() {
        Some(raw) => clean_branch(Some(raw))?,
        None => current.branch.clone(),
    };
    // The check: nothing named leaves it; any of the three named is the whole of it (three nulls clear it).
    let named = [
        patch.check_image.as_ref(),
        patch.check_command.as_ref(),
        patch.check_timeout_sec.as_ref(),
    ];
    let check_changed = named.iter().any(Option::is_some);
    let check = if check_changed {
        if named.iter().any(Option::is_none) {
            return Err(CHECK_INVALID);
        }
        let value = |at: usize| named[at].and_then(Option::as_ref);
        clean_check(value(0), value(1), value(2))?
    } else {
        check_of(&current)
    };
    let dept = &mut store.departments[idx];
    let repo = &mut dept.repositories[repo_idx];
    repo.name = name;
    repo.branch = branch;
    repo.check_image = check.as_ref().map(|c| c.image.clone());
    repo.check_command = check.as_ref().map(|c| c.command.clone());
    repo.check_timeout_sec = check.as_ref().map(|c| c.timeout_sec);
    repo.updated_at = now;
    let repo = repo.clone();
    push_event(
        &mut store.next_seq,
        dept,
        "repository_changed",
        actor,
        now,
        format!(
            "Изменён репозиторий «{}»: базовая ветка {}{}",
            repo.name,
            repo.branch,
            match (check_changed, check_of(&repo).is_some()) {
                (false, _) => "",
                (true, true) => "; проверка проекта задана",
                (true, false) => "; проверка проекта снята",
            }
        ),
        Some(DepartmentEventMeta {
            repository_name: Some(repo.name.clone()),
            branch: Some(repo.branch.clone()),
            ..DepartmentEventMeta::default()
        }),
    );
    Ok((commit_dept(store, idx, now), repo))
}

pub(super) fn remove_repository(
    store: &mut DepartmentsStore,
    dept_id: &str,
    repo_id: &str,
    actor: &str,
    now: u64,
) -> Result<Department, ModelError> {
    let idx = find_dept_idx(store, dept_id)?;
    let repo_idx = find_repo_idx(&store.departments[idx], repo_id)?;
    let dept = &mut store.departments[idx];
    let removed = dept.repositories.remove(repo_idx);
    push_event(
        &mut store.next_seq,
        dept,
        "repository_removed",
        actor,
        now,
        format!("Убран репозиторий «{}» ({})", removed.name, removed.url),
        Some(DepartmentEventMeta {
            repository_name: Some(removed.name.clone()),
            ..DepartmentEventMeta::default()
        }),
    );
    Ok(commit_dept(store, idx, now))
}

/// The repository a task of this department may be given, or why not (operation `repository_of`).
pub(super) fn repository_of<'a>(
    store: &'a DepartmentsStore,
    dept_id: &str,
    repo_id: &str,
) -> Result<(&'a Department, &'a Repository), &'static str> {
    let dept = store
        .departments
        .iter()
        .find(|d| d.id == dept_id)
        .ok_or("unknown_department")?;
    let repo = dept
        .repositories
        .iter()
        .find(|r| r.id == repo_id)
        .ok_or("not_allowed")?;
    Ok((dept, repo))
}
