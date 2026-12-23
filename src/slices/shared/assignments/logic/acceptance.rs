//! Server-authoritative validation and stamping for F07 -> F09 task difficulty,
//! readiness criteria, immutable acceptance confirmations, and retired acceptances.

use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Contribution {
    pub member_id: String,
    pub share: u8,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Acceptance {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub accepted_by: String,
    #[serde(default)]
    pub accepted_at: u64,
    #[serde(default)]
    pub result_hash: String,
    pub output_agent_id: String,
    pub output_at: u64,
    #[serde(default)]
    pub difficulty: Option<u8>,
    #[serde(default)]
    pub goal_id: Option<String>,
    #[serde(default)]
    pub contributions: Vec<Contribution>,
    /// F91: the owner accepts a development task without a valid review, by hand and with a reason.
    #[serde(default)]
    pub accepted_without_review: Option<WithoutReview>,
    /// F91: the review a stored acceptance was given on, written only by the server; a client sends it back
    /// as it stored (a saved board is saved again whole) and never has it taken.
    #[serde(default)]
    pub review: Option<Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct WithoutReview {
    pub reason: String,
    /// Why the review was no review, as the server recorded it; sent back as stored, never taken.
    #[serde(default)]
    pub review: Option<Value>,
}

pub(super) const REVIEW_REQUIRED: &str =
    "Задачу разработки принимают по действительному ревью или вручную с отметкой и причиной";
pub(super) const REASON_REQUIRED: &str = "Укажите причину приёмки без ревью (до 1000 символов)";
pub(super) const MARK_NOT_NEEDED: &str =
    "Отметка «без ревью» нужна только задаче разработки без действительного ревью";

/// F07 (97, 103): a task with a repository is accepted only on the mark of its integration, and, until
/// something confirms the project's checks, not at all; never by hand past the independent review.
pub(super) const NOT_INTEGRATED: &str =
    "Задачу с репозиторием принимают после слияния её ветки в базовую: отметки интеграции нет";
pub(super) const TESTS_UNCONFIRMED: &str =
    "Тесты проекта не запускались: приёмка результата в Git закрыта, пока проверки не подтверждены";
pub(super) const MANUAL_CLOSED: &str =
    "Задачу с репозиторием нельзя принять вручную в обход независимого ревью";

/// Normalizes deliverable text (trim, collapse whitespace to single ASCII space, lowercase)
/// and returns its lowercase 64-char SHA-256 hex digest.
pub(super) fn normalize_and_hash(text: &str) -> String {
    let mut normalized = String::new();
    for word in text.split_whitespace() {
        if !normalized.is_empty() {
            normalized.push(' ');
        }
        for ch in word.chars().flat_map(char::to_lowercase) {
            normalized.push(ch);
        }
    }
    let digest = Sha256::digest(normalized.as_bytes());
    let mut hex = String::with_capacity(64);
    for b in digest {
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

fn validate_difficulty_raw(raw: Option<&Value>) -> Result<Option<u8>, &'static str> {
    let Some(v) = raw else {
        return Ok(None);
    };
    let Some(n) = v.as_u64() else {
        return Err("Сложность должна быть целым числом от 1 до 10");
    };
    if !(1..=10).contains(&n) {
        return Err("Сложность должна быть целым числом от 1 до 10");
    }
    Ok(Some(n as u8))
}

fn validate_criteria(raw: Option<&str>, raw_val: Option<&Value>) -> Result<(), &'static str> {
    if raw_val.is_some_and(Value::is_null) {
        return Err("Критерий готовности должен быть текстом до 2000 символов");
    }
    let Some(text) = raw else {
        return Ok(());
    };
    if text.chars().count() > 2000
        || text
            .chars()
            .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        return Err("Критерий готовности должен быть текстом до 2000 символов");
    }
    Ok(())
}

fn equal_contributions(allowed: &[String]) -> Vec<Value> {
    let n = allowed.len() as u32;
    let base = 100 / n;
    let rem = 100 % n;
    allowed
        .iter()
        .enumerate()
        .map(|(i, id)| {
            let share = base + u32::from((i as u32) < rem);
            json!({ "memberId": id, "share": share })
        })
        .collect()
}

fn validate_contributions(
    req: &[Contribution],
    owner_ids: &[String],
    output_agent_id: &str,
) -> Result<Vec<Value>, &'static str> {
    let mut allowed: Vec<String> = Vec::new();
    let trimmed_author = output_agent_id.trim();
    if !trimmed_author.is_empty() {
        allowed.push(trimmed_author.to_owned());
    }
    for id in owner_ids {
        if !id.is_empty() && !allowed.contains(id) {
            allowed.push(id.clone());
        }
    }
    if allowed.is_empty() || allowed.len() > 100 {
        return Err("Проверьте участников приёмки");
    }
    if req.is_empty() {
        return Ok(equal_contributions(&allowed));
    }
    let mut seen = BTreeSet::new();
    let mut sum: u32 = 0;
    let mut out = Vec::with_capacity(req.len());
    for entry in req {
        if entry.share < 1
            || entry.share > 100
            || !allowed.contains(&entry.member_id)
            || !seen.insert(entry.member_id.as_str())
        {
            return Err("Проверьте доли вклада участников");
        }
        sum += u32::from(entry.share);
        out.push(json!({ "memberId": entry.member_id, "share": entry.share }));
    }
    if sum != 100 {
        return Err("Сумма долей вклада должна быть равна 100%");
    }
    Ok(out)
}

fn verify_stored_output<'a>(
    prev_output: Option<&'a Value>,
    new_output: Option<&'a Value>,
    req_agent: &str,
    req_at: u64,
    req_hash: &str,
) -> Result<(&'a str, u64, String), &'static str> {
    let prev_out = prev_output
        .filter(|o| o.is_object())
        .ok_or("Принять можно только заранее сохранённый результат")?;
    let new_out = new_output
        .filter(|o| o.is_object())
        .ok_or("Не указан результат работы")?;
    let (prev_text, prev_agent) = (
        prev_out["text"].as_str().unwrap_or(""),
        prev_out["agentId"].as_str().unwrap_or(""),
    );
    let prev_at = prev_out["at"].as_u64().unwrap_or(0);
    if prev_text.trim().is_empty()
        || prev_agent.trim().is_empty()
        || prev_at == 0
        || new_out["text"].as_str() != Some(prev_text)
        || new_out["agentId"].as_str() != Some(prev_agent)
        || req_agent != prev_agent
        || req_at != prev_at
    {
        return Err("Подтверждение не совпадает с сохранённым результатом");
    }
    let computed_hash = normalize_and_hash(prev_text);
    if !req_hash.is_empty() && req_hash != computed_hash {
        return Err("Хэш результата не совпадает с сохранённым текстом");
    }
    Ok((prev_agent, prev_at, computed_hash))
}

fn load_string_set(obj: Option<&Value>, key: &str) -> BTreeSet<String> {
    obj.and_then(|v| v.get(key))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Authoritative acceptance pass for one `document::save` call.
/// Owns immutable active acceptances and the server-only `retiredAcceptances` ledger.
pub(super) struct BoardPass<'a> {
    old_acceptances: BTreeMap<&'a str, &'a Value>,
    raw_items: BTreeMap<String, Value>,
    retired_task_ids: BTreeSet<String>,
    retired_hashes: BTreeSet<String>,
    seen_hashes: BTreeSet<String>,
    stamped: BTreeMap<String, Value>,
}

pub(super) struct StampInput<'a> {
    pub is_owner: bool,
    pub acting_id: &'a str,
    pub scope: &'a str,
    pub stamp: u64,
    pub task_id: &'a str,
    /// F91: since when the task's author runs its turn (`turnAt`).
    pub task_turn_at: Option<u64>,
    pub task_status: &'a str,
    pub task_owner_ids: &'a [String],
    pub task_goal_id: Option<&'a str>,
    pub task_criteria: Option<&'a str>,
    pub prev_output: Option<&'a Value>,
    pub new_output: Option<&'a Value>,
    pub req: Option<&'a Acceptance>,
    /// F91: the task works in a repository, so its acceptance needs the review below or the owner's mark.
    pub has_repository: bool,
    /// The one who decides left this approved commit as a branch.
    pub kept: bool,
    /// F07: the server mark of the task's integration stands for the head of its review ([`super::integration::stands_for`]).
    pub integration_stands: bool,
    /// F07: the mark's checks passed for its commit under a standing mark (the flag the document sets, from [`super::integration`]).
    pub checks_confirmed: bool,
    pub review: Option<&'a Value>,
    pub models: super::review::Models<'a>,
}

impl<'a> BoardPass<'a> {
    pub(super) fn begin(old: &'a Value, value: &Value) -> Self {
        let old_acceptances: BTreeMap<&str, &Value> = old["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|item| Some((item["id"].as_str()?, item.get("acceptance")?)))
            .collect();
        let raw_items: BTreeMap<String, Value> = value["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|row| Some((row["id"].as_str()?.to_owned(), row.clone())))
            .collect();
        let old_retired = old.get("retiredAcceptances");
        let mut retired_task_ids = load_string_set(old_retired, "taskIds");
        let mut retired_hashes = load_string_set(old_retired, "resultHashes");
        let mut seen_hashes = retired_hashes.clone();
        for (&id, &acc) in &old_acceptances {
            let hash = acc["resultHash"].as_str().filter(|s| !s.is_empty());
            if let Some(h) = hash {
                seen_hashes.insert(h.to_owned());
            }
            if !raw_items.contains_key(id) {
                retired_task_ids.insert(id.to_owned());
                if let Some(h) = hash {
                    retired_hashes.insert(h.to_owned());
                }
            }
        }
        Self {
            old_acceptances,
            raw_items,
            retired_task_ids,
            retired_hashes,
            seen_hashes,
            stamped: BTreeMap::new(),
        }
    }

    pub(super) fn validate_and_stamp(&mut self, input: StampInput<'_>) -> Result<(), &'static str> {
        let raw_item = self.raw_items.get(input.task_id);
        let difficulty = validate_difficulty_raw(raw_item.and_then(|r| r.get("difficulty")))?;
        validate_criteria(
            input.task_criteria,
            raw_item.and_then(|r| r.get("acceptanceCriteria")),
        )?;
        let new_raw = raw_item.and_then(|r| r.get("acceptance"));
        if let Some(old_acc) = self.old_acceptances.get(input.task_id).copied() {
            if new_raw != Some(old_acc) {
                return Err("Подтверждённую приёмку изменить или удалить нельзя");
            }
            self.stamped
                .insert(input.task_id.to_owned(), old_acc.clone());
            return Ok(());
        }
        let Some(new_raw) = new_raw else {
            return Ok(());
        };
        if !new_raw.is_object() {
            return Err("Проверьте формат подтверждения приёмки");
        }
        if self.retired_task_ids.contains(input.task_id) {
            return Err("По этой задаче результат уже был принят ранее");
        }
        let Acceptance {
            id,
            accepted_by,
            accepted_at,
            result_hash: req_hash,
            output_agent_id: req_agent,
            output_at: req_at,
            difficulty: req_diff,
            goal_id: req_goal,
            contributions: req_contributions,
            accepted_without_review: mark,
            review: stored_review,
        } = input.req.ok_or("Проверьте формат подтверждения приёмки")?;
        let _ = (
            id,
            accepted_by,
            accepted_at,
            req_diff,
            req_goal,
            stored_review,
        );
        if !input.is_owner {
            return Err("Принять результат может только владелец проекта");
        }
        if input.task_status != "done" {
            return Err("Для приёмки статус задачи должен быть «Готово»");
        }
        let (prev_agent, prev_at, computed_hash) = verify_stored_output(
            input.prev_output,
            input.new_output,
            req_agent,
            *req_at,
            req_hash,
        )?;
        if !self.seen_hashes.insert(computed_hash.clone()) {
            return Err("Этот результат уже принят в другой задаче");
        }
        let contributions =
            validate_contributions(req_contributions, input.task_owner_ids, prev_agent)?;
        let verdict = input.has_repository.then(|| {
            super::review::approves(
                input.review,
                &computed_hash,
                prev_at,
                prev_agent,
                super::review::Task {
                    id: input.task_id,
                    turn_at: input.task_turn_at,
                },
                input.models,
            )
        });
        let without_review = match (verdict, mark) {
            (None | Some(Ok(_)), None) => None,
            (None | Some(Ok(_)), Some(_)) => return Err(MARK_NOT_NEEDED),
            (Some(Err(_)), None) => return Err(REVIEW_REQUIRED),
            (Some(Err(why)), Some(WithoutReview { reason, review })) => {
                let _ = review;
                if reason.trim().is_empty() || reason.chars().count() > 1000 {
                    return Err(REASON_REQUIRED);
                }
                Some(json!({ "reason": reason, "review": why }))
            }
        };
        if input.has_repository {
            // F07 (97, 103): the integration first, then the checks of the project, which nothing confirms
            // yet; the owner's reason is no way round the review for a task with a repository. A commit left
            // as a branch has neither: it is accepted as it is, on its review.
            if !input.kept && !input.integration_stands {
                return Err(NOT_INTEGRATED);
            }
            if !input.kept && !input.checks_confirmed {
                return Err(TESTS_UNCONFIRMED);
            }
            if without_review.is_some() {
                return Err(MANUAL_CLOSED);
            }
        }
        let mut stamped = json!({
            "id": format!("acc:{}:{}:{}", input.scope.len(), input.scope, input.task_id),
            "acceptedBy": input.acting_id,
            "acceptedAt": input.stamp,
            "resultHash": computed_hash,
            "outputAgentId": prev_agent,
            "outputAt": prev_at,
            "contributions": contributions,
        });
        if let Some(d) = difficulty {
            stamped["difficulty"] = Value::from(d);
        }
        if let Some(gid) = input.task_goal_id {
            stamped["goalId"] = Value::from(gid);
        }
        match without_review {
            Some(mark) => stamped["acceptedWithoutReview"] = mark,
            None if input.has_repository => {
                let review = input.review.expect("a valid review exists");
                stamped["review"] = json!({
                    "reviewerId": review["reviewerId"],
                    "version": review["version"],
                    "models": review["models"],
                });
            }
            None => {}
        }
        self.stamped.insert(input.task_id.to_owned(), stamped);
        Ok(())
    }

    pub(super) fn apply(mut self, value: &mut Value) {
        if let Some(rows) = value["items"].as_array_mut() {
            for row in rows {
                if let Some(id) = row["id"].as_str()
                    && let Some(acc) = self.stamped.remove(id)
                {
                    row["acceptance"] = acc;
                }
            }
        }
        if let Some(obj) = value.as_object_mut() {
            if self.retired_task_ids.is_empty() && self.retired_hashes.is_empty() {
                obj.remove("retiredAcceptances");
            } else {
                obj.insert(
                    "retiredAcceptances".into(),
                    json!({
                        "taskIds": self.retired_task_ids,
                        "resultHashes": self.retired_hashes,
                    }),
                );
            }
        }
    }
}
