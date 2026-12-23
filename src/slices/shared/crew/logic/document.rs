use app_core::access::Principal;
use app_platform::documents::Change;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

pub(super) const PROVIDERS: [&str; 7] = [
    "Claude",
    "Codex",
    "Kimi",
    "GLM",
    "Antigravity",
    "API",
    "Local model",
];
const LEGACY_PROVIDERS: [&str; 2] = ["ChatGPT", "OpenAI API"];

fn identifier(value: &Value) -> Option<&str> {
    value.as_str().filter(|s| {
        !s.is_empty() && s.trim() == *s && s.len() <= 96 && !s.chars().any(char::is_control)
    })
}

const MAX_CUSTOM: usize = 24;

// F06: the agent's broad profiles, checked against the catalog; instructions.rs reads their short instructions here.
#[path = "officer.rs"]
pub(super) mod officer;

#[path = "profiles.rs"]
pub(super) mod profiles;

// F45: the threshold and reserve of a subscription, and the server's moves between them.
#[path = "reserve.rs"]
pub(super) mod reserve;

#[path = "group.rs"]
mod group;

fn text(value: &Value, limit: usize) -> Option<&str> {
    value.as_str().filter(|s| {
        s.encode_utf16().count() <= limit
            && !s
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t'))
    })
}

fn validate_instructions(member: &Value) -> Result<(), &'static str> {
    if member
        .get("prompt")
        .is_some_and(|v| text(v, 8000).is_none())
    {
        return Err("Общая инструкция должна быть текстом до 8000 символов");
    }
    let mut ids = HashSet::new();
    let mut labels = HashSet::new();
    if let Some(custom) = member.get("customSkills") {
        let entries = custom
            .as_array()
            .filter(|v| v.len() <= MAX_CUSTOM)
            .ok_or("Допустимо до 24 своих навыков на агента")?;
        for entry in entries {
            let id = identifier(&entry["id"])
                .filter(|s| s.starts_with("custom-") && s.len() > 7)
                .ok_or("Неверный идентификатор своего навыка")?;
            let label = text(&entry["label"], 80)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or("Укажите название навыка до 80 символов")?;
            if !ids.insert(id.to_lowercase()) || !labels.insert(label.to_lowercase()) {
                return Err("Названия и идентификаторы своих навыков должны быть уникальны");
            }
            if text(&entry["instruction"], 2400).is_none_or(|s| s.trim().is_empty()) {
                return Err("Укажите инструкцию навыка до 2400 символов");
            }
        }
    }
    if let Some(selected) = member.get("skills") {
        let rows = selected
            .as_array()
            .filter(|v| v.len() <= 128)
            .ok_or("Допустимо до 128 навыков")?;
        let mut active = HashSet::new();
        let mut length = member["prompt"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .encode_utf16()
            .count();
        for skill in rows {
            // Old saved entries may contain a skill name instead of its ID.
            let name = text(skill, 160)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or("Укажите идентификатор навыка")?;
            if !active.insert(name.to_lowercase()) {
                return Err("Навык выбран несколько раз");
            }
            if name.starts_with("custom-") {
                let item = member["customSkills"]
                    .as_array()
                    .and_then(|list| list.iter().find(|v| v["id"] == name))
                    .ok_or("Определение своего навыка не найдено")?;
                if length > 0 {
                    length += 2;
                }
                length += item["label"]
                    .as_str()
                    .unwrap_or_default()
                    .encode_utf16()
                    .count()
                    + 1
                    + item["instruction"]
                        .as_str()
                        .unwrap_or_default()
                        .trim()
                        .encode_utf16()
                        .count();
            }
        }
        // Catalog instructions depend on the chosen UI language. The editor
        // checks the complete localized text, here we bound user-supplied text.
        if length > 12000 {
            return Err("Сократите инструкции агента до 12000 символов");
        }
    }
    Ok(())
}

fn check_member(member: &Value, before: Option<&Value>) -> Result<(), &'static str> {
    // An agent with a blank role is not bound (`seat.rs`), so no write makes one. One that was blank already may
    // stay so: else an old record would block every edit of the crew.
    let blank = |m: &Value| m["role"].as_str().unwrap_or_default().trim().is_empty();
    if !matches!(member["kind"].as_str(), Some("human" | "agent"))
        || text(&member["role"], 160).is_none()
        || (member["kind"] == "agent" && blank(member) && !before.is_some_and(blank))
    {
        return Err("Укажите роль сотрудника");
    }
    if member
        .get("avatar")
        .is_some_and(|v| v.as_u64().is_none_or(|n| n >= 100))
    {
        return Err("Номер портрета должен быть от 0 до 99");
    }
    if let Some(image) = member.get("photo") {
        let ok = image.as_str().is_some_and(|s| {
            s.len() <= 65536
                && [
                    "data:image/jpeg;base64,",
                    "data:image/png;base64,",
                    "data:image/webp;base64,",
                ]
                .iter()
                .any(|prefix| s.starts_with(prefix))
        });
        if !ok {
            return Err("Неверное изображение профиля");
        }
    }
    profiles::check(member)?;
    validate_instructions(member)
}

fn check_limits(limits: &Value) -> Result<(), &'static str> {
    if !limits.is_object()
        || ["window", "week"].iter().any(|k| {
            limits
                .get(k)
                .is_some_and(|v| !v.as_f64().is_some_and(|x| (0.0..=100.0).contains(&x)))
        })
        || limits.get("reset").is_some_and(|v| text(v, 160).is_none())
    {
        return Err("Неверные данные о расходе подписки");
    }
    Ok(())
}

thread_local! {
    static EXCLUDING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
/// Only the exclusion route may set `excluded`: it runs its write inside this guard (the rule runs
/// synchronously on the same thread). A normal write can neither set, change nor clear it.
pub(super) fn allow_exclusion<T>(write: impl FnOnce() -> T) -> T {
    struct Reset(bool);
    impl Drop for Reset {
        fn drop(&mut self) {
            EXCLUDING.with(|f| f.set(self.0));
        }
    }
    let _reset = Reset(EXCLUDING.with(|f| f.replace(true)));
    write()
}

thread_local! {
    static HIRING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
/// The server's own hire (`hire.rs`) is written by a service account, not by the owner's page.
pub(super) fn allow_hiring<T>(write: impl FnOnce() -> T) -> T {
    struct Reset(bool);
    impl Drop for Reset {
        fn drop(&mut self) {
            HIRING.with(|f| f.set(self.0));
        }
    }
    let _reset = Reset(HIRING.with(|f| f.replace(true)));
    write()
}

/// A stale tab saves the whole directory without `excluded`: the server keeps what it has (merge).
/// Setting it anywhere but the exclusion route, changing it, or dropping an excluded member is refused.
fn keep_exclusions(user: &Principal, old: &Value, value: &mut Value) -> Result<(), &'static str> {
    let allowed = EXCLUDING.with(std::cell::Cell::get);
    let before: HashMap<&str, &Value> = old["members"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            Some((
                m["id"].as_str()?,
                m.get("excluded").filter(|e| e.is_object())?,
            ))
        })
        .collect();
    let mut seen = HashSet::new();
    for member in value
        .get_mut("members")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        let id = member["id"].as_str().unwrap_or_default().to_owned();
        match (before.get(id.as_str()), member.get("excluded").cloned()) {
            (Some(was), None) => {
                seen.insert(id);
                member["excluded"] = (*was).clone();
            }
            (Some(was), Some(now)) if now == **was => {
                seen.insert(id);
            }
            (Some(_), Some(_)) => {
                return Err("Исключение нельзя снять или изменить обычной записью");
            }
            (None, None) => {}
            (None, Some(now)) => {
                let shape = now.is_object()
                    && now.as_object().is_some_and(|o| o.len() == 2)
                    && now["at"].as_u64().is_some_and(|n| n > 0)
                    && identifier(&now["by"]).is_some();
                if !allowed || !shape || member["kind"] != "agent" || id == user.id {
                    return Err("Исключить из команды можно только отдельной командой владельца");
                }
            }
        }
    }
    if before.keys().any(|id| !seen.contains(*id)) {
        return Err("Исключённого участника нельзя удалить из записи");
    }
    Ok(())
}

/// What the machines slice tells of a machine of the fleet (`fleet_machine`): whose it is, its name, and whether it was ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Found {
    pub owner: String,
    pub name: String,
    pub revoked: bool,
}
/// A machine of the fleet as the owner of the project is offered it for an agent (`fleet_machines`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Listed {
    pub id: String,
    pub name: String,
    pub owner: String,
    pub revoked: bool,
}
/// The fleet as the rule asks it: none for an id that is not a machine of the fleet.
pub(super) type Fleet<'a> = &'a dyn Fn(&str) -> Option<Found>;

/// The fleet as the machines slice tells it (`fleet_machine`), asked on behalf of `user`: none for an id that is not a machine of the
/// fleet, and for any answer that cannot be read.
///
/// The order of the locks: this runs inside the rule of the record, under the lock of the documents (documents/mod.rs:510), and takes the
/// book of the machines slice. There is no other way round: the machines slice reads the crew through `crew_snapshot`, which does not take
/// the lock of the documents. Never call it from the machines slice, and never take the lock of the documents under the book of machines.
pub(super) fn ask_fleet(user: &Principal, id: &str) -> Option<Found> {
    let answer = app_platform::operations::call(
        "shared/machines",
        user,
        "fleet_machine",
        serde_json::json!({ "id": id }),
        super::resources(),
    )
    .ok()?;
    Some(Found {
        owner: answer["owner"].as_str()?.to_owned(),
        name: answer["name"].as_str()?.to_owned(),
        revoked: answer["revoked"].as_bool()?,
    })
}

/// What the assignment route has checked and now writes: the agent, the machine (none: back on `local`) and what the fleet said of that
/// machine, once, to the route.
#[derive(Clone, Debug)]
pub(super) struct Expected {
    pub member: String,
    pub machine: Option<String>,
    pub found: Option<Found>,
}
/// Every machine of the fleet (`fleet_machines`), asked on behalf of `user`: none when the machines slice cannot be asked or its answer
/// cannot be read whole (an empty fleet is an answer: `Some` of nothing). The same order of the locks as `ask_fleet`; this one writes no
/// document and takes no lock of the documents.
pub(super) fn list_fleet(user: &Principal) -> Option<Vec<Listed>> {
    let answer = app_platform::operations::call(
        "shared/machines",
        user,
        "fleet_machines",
        serde_json::json!({}),
        super::resources(),
    )
    .ok()?;
    parse_listing(&answer)
}

/// The list the machines slice answered (`fleet_machines`) read as the owner is offered it: every row whole, or none at all (a row that lacks
/// a field is a bad answer, not a machine less).
pub(super) fn parse_listing(answer: &Value) -> Option<Vec<Listed>> {
    answer
        .as_array()?
        .iter()
        .map(|row| {
            Some(Listed {
                id: row["id"].as_str()?.to_owned(),
                name: row["name"].as_str()?.to_owned(),
                owner: row["owner"].as_str()?.to_owned(),
                revoked: row["revoked"].as_bool()?,
            })
        })
        .collect()
}

thread_local! {
    static ASSIGNING: std::cell::RefCell<Option<Expected>> = const { std::cell::RefCell::new(None) };
}
/// Only the assignment route may add, change or take off the `machineId` of an agent on a machine of the fleet: it runs its write inside
/// this guard (the rule runs synchronously on the same thread), which says what it has checked. The editor's save keeps what the old record has.
pub(super) fn allow_assignment<T>(expected: Expected, write: impl FnOnce() -> T) -> T {
    struct Reset(Option<Expected>);
    impl Drop for Reset {
        fn drop(&mut self) {
            ASSIGNING.with(|guard| *guard.borrow_mut() = self.0.take());
        }
    }
    let _reset = Reset(ASSIGNING.with(|guard| guard.borrow_mut().replace(expected)));
    write()
}
fn assigning() -> Option<Expected> {
    ASSIGNING.with(|guard| guard.borrow().clone())
}

/// The machine of this installation, as a subscription names it.
const LOCAL: &str = "local";

/// A machine of the fleet is named by 64 characters of lower case hex (what `work` reads as a machine).
pub(super) fn is_machine_id(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The ids of the subscriptions of a record that are on `local`.
fn local_subscriptions(doc: &Value) -> HashSet<&str> {
    doc["subscriptions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|s| s["machineId"] == LOCAL)
        .filter_map(|s| s["id"].as_str())
        .collect()
}

fn agent_of<'a>(doc: &'a Value, id: &str) -> Option<&'a Value> {
    doc["members"]
        .as_array()?
        .iter()
        .find(|m| m["kind"] == "agent" && m["id"] == id)
}

/// The one rule of the machine of an agent that is on a machine of the fleet, for `save_with` and for the assignment route: the agent's
/// subscription is on `local`, the machine has a row with an owner in `machines`, and the fleet knows it. `changed`: the machine is new
/// for this agent, so the fleet is asked and a machine that was ended is refused; when it is the one the agent had, the fleet is not
/// asked again (an assignment that was made stays valid after the revoke, and the editor does not wait for the fleet).
pub(super) fn fleet_case(
    doc: &Value,
    member: &str,
    fleet: Fleet<'_>,
    changed: bool,
) -> Result<(), &'static str> {
    let agent = agent_of(doc, member).ok_or("Агент не найден")?;
    let machine = agent["machineId"]
        .as_str()
        .filter(|id| is_machine_id(id))
        .ok_or("Машина участника не найдена")?;
    if !agent["subscriptionId"]
        .as_str()
        .is_some_and(|id| local_subscriptions(doc).contains(id))
    {
        return Err("У агента и подписки разные машины");
    }
    let row = doc["machines"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|row| row["id"] == machine)
        .ok_or("Машина участника не найдена")?;
    if identifier(&row["ownerId"]).is_none() {
        return Err("У машины парка нет владельца");
    }
    if changed {
        let found = fleet(machine).ok_or("Это не машина парка")?;
        if found.revoked {
            return Err("Машина отозвана");
        }
    }
    Ok(())
}

/// The record with the agent `member` on `machine` of the fleet (none: back on `local`), the row of the machine added from what the fleet
/// says when the record has none, and the rule above applied to the result. Only the assignment route calls it.
pub(super) fn assign_in(
    old: &Value,
    member: &str,
    machine: Option<&str>,
    fleet: Fleet<'_>,
) -> Result<Value, &'static str> {
    let mut next = old.clone();
    let agent = next["members"]
        .as_array_mut()
        .and_then(|rows| {
            rows.iter_mut()
                .find(|m| m["kind"] == "agent" && m["id"] == member)
        })
        .ok_or("Агент не найден")?;
    let Some(machine) = machine else {
        if let Some(row) = agent.as_object_mut() {
            row.remove("machineId");
        }
        return Ok(next);
    };
    if !is_machine_id(machine) {
        return Err("Машина участника не найдена");
    }
    let found = fleet(machine).ok_or("Это не машина парка")?;
    let changed = agent["machineId"] != machine
        || !agent["subscriptionId"]
            .as_str()
            .is_some_and(|id| local_subscriptions(old).contains(id));
    agent["machineId"] = Value::String(machine.to_owned());
    let rows = next["machines"]
        .as_array_mut()
        .ok_or("Неизвестный формат экипажа")?;
    if !rows.iter().any(|row| row["id"] == machine) {
        rows.push(serde_json::json!({"id": machine, "name": found.name, "ownerId": found.owner}));
    }
    fleet_case(&next, member, fleet, changed)?;
    Ok(next)
}

/// A machine of the fleet is changed by the assignment alone. The editor's value of the `machineId` of an agent that is on one is the old
/// record's (or none, as the old record has it), and so is the name of a machine of the fleet that it adds; its row stays while an agent
/// names it. A tab that is out of date can neither move an agent nor put it back where its owner took it from. The fleet is asked only
/// of the machine a tab adds: the old record's value is known to be one of the fleet (it was written under the rule, on a `local`
/// subscription).
///
/// The decision is by the OLD record: an agent that is on a machine of the fleet there stays on a `local` subscription in the new one
/// (another local subscription is fine), or the save is refused: a tab must not take her off the fleet by her subscription, or by the
/// machine of that subscription, past the assignment.
fn keep_assignments(old: &Value, value: &mut Value, fleet: Fleet<'_>) -> Result<(), &'static str> {
    if assigning().is_some() {
        return Ok(());
    }
    let was_local: HashSet<String> = local_subscriptions(old)
        .into_iter()
        .map(str::to_owned)
        .collect();
    let now_local: HashSet<String> = local_subscriptions(value)
        .into_iter()
        .map(str::to_owned)
        .collect();
    let mut kept = vec![];
    for member in value
        .get_mut("members")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        if member["kind"] != "agent" {
            continue;
        }
        let sub = member["subscriptionId"].as_str().unwrap_or_default();
        let before = agent_of(old, member["id"].as_str().unwrap_or_default());
        let had = before
            .and_then(|m| m["machineId"].as_str())
            .map(str::to_owned);
        let on_fleet = before
            .and_then(|m| m["subscriptionId"].as_str())
            .is_some_and(|id| was_local.contains(id))
            && had.as_deref().is_some_and(is_machine_id);
        if !now_local.contains(sub) {
            if on_fleet {
                return Err("Агент работает на машине парка: сначала снимите его с машины");
            }
            continue;
        }
        let now = member["machineId"].as_str().map(str::to_owned);
        let adds = now
            .as_deref()
            .is_some_and(|id| is_machine_id(id) && fleet(id).is_some());
        if had != now && (on_fleet || adds) {
            match &had {
                Some(machine) => member["machineId"] = Value::String(machine.clone()),
                None => {
                    if let Some(row) = member.as_object_mut() {
                        row.remove("machineId");
                    }
                }
            }
        }
        if on_fleet && let Some(machine) = had {
            kept.push(machine);
        }
    }
    for machine in kept {
        let rows = value["machines"].as_array().cloned().unwrap_or_default();
        if rows.iter().any(|row| row["id"] == machine) {
            continue;
        }
        let Some(row) = old["machines"]
            .as_array()
            .and_then(|rows| rows.iter().find(|row| row["id"] == machine))
        else {
            continue;
        };
        if let Some(list) = value["machines"].as_array_mut() {
            list.push(row.clone());
        }
    }
    Ok(())
}

/// The rule of the record as the platform runs it: the fleet is asked of the machines slice's `fleet_machine` operation, for the person who writes.
pub(super) fn save(user: &Principal, old: &Value, value: Value) -> Result<Change, &'static str> {
    save_with(user, old, value, &|id| ask_fleet(user, id))
}

pub(super) fn save_with(
    user: &Principal,
    old: &Value,
    mut value: Value,
    fleet: Fleet<'_>,
) -> Result<Change, &'static str> {
    // HTTP cannot act as a crew principal. Only a counted vote can use the personnel guard.
    let deciding = EXCLUDING.with(std::cell::Cell::get);
    let serving = deciding || HIRING.with(std::cell::Cell::get);
    if !(user.owner || serving && app_platform::documents::crew_actor(user).is_some()) {
        return Err("Изменить экипаж может владелец");
    }
    // Read with the record and derived anew at every read: what a screen sends back is not kept.
    if let Some(record) = value.as_object_mut() {
        record.remove("firstOfficer");
    }
    // Inside the guard the fleet is not asked: the route asked it once, and the rule sees what the route saw. And the guard is a narrowing:
    // the record is the old one with that one assignment and nothing else.
    let guard = assigning();
    let granted = |id: &str| {
        guard
            .as_ref()
            .filter(|expected| expected.machine.as_deref() == Some(id))
            .and_then(|expected| expected.found.clone())
    };
    let fleet: Fleet<'_> = if guard.is_some() { &granted } else { fleet };
    if let Some(expected) = &guard {
        let only = assign_in(old, &expected.member, expected.machine.as_deref(), fleet)?;
        if value != only {
            return Err("Запись отличается от назначения, которое проверено");
        }
    }
    if !deciding {
        for m in value["members"].as_array_mut().into_iter().flatten() {
            let before = agent_of(old, m["id"].as_str().unwrap_or_default());
            if let Some(row) = m.as_object_mut() {
                for key in ["memoryResetAt", "memoryVotes"] {
                    row.remove(key);
                    if let Some(saved) = before.and_then(|m| m.get(key)) {
                        row.insert(key.to_owned(), saved.clone());
                    }
                }
            }
        }
    }
    keep_exclusions(user, old, &mut value)?;
    keep_assignments(old, &mut value, fleet)?;
    group::spread(old, &mut value);
    // A person's identity comes from the signed-in profile. Clean a historical
    // human assignment only if it was already present in that old record.
    let prior = old["members"].as_array();
    for member in value
        .get_mut("members")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        let previous = prior.and_then(|rows| rows.iter().find(|m| m["id"] == member["id"]));
        if previous.is_some_and(|m| {
            matches!(m["kind"].as_str(), Some("human" | "agent")) && m["kind"] != member["kind"]
        }) {
            return Err("Нельзя менять тип участника");
        }
        if member["id"] == user.id {
            if member["kind"] != "human" {
                return Err("Владелец должен быть человеком");
            }
            if !user.name.trim().is_empty() {
                member["name"] = Value::String(user.name.clone());
            }
        }
        if member["kind"] == "human" && member.get("subscriptionId").is_some() {
            if !previous.is_some_and(|m| m.get("subscriptionId") == member.get("subscriptionId")) {
                return Err("Подписку можно назначить только агенту");
            }
            if let Some(row) = member.as_object_mut() {
                row.remove("subscriptionId");
            }
        }
    }
    let mut owners = HashSet::new();
    let mut machines = HashMap::new();
    let mut subscriptions = HashMap::new();
    let mut profiles = HashSet::new();
    for list in ["members", "machines", "subscriptions"] {
        let rows = value[list].as_array().ok_or("Неизвестный формат экипажа")?;
        if rows.len() > 150 {
            return Err("Превышен размер команды");
        }
        let mut keys = HashSet::new();
        for row in rows {
            let id = identifier(&row["id"]).ok_or("Нужен идентификатор")?;
            if !keys.insert(id) || text(&row["name"], 160).is_none_or(|v| v.trim().is_empty()) {
                return Err("У каждого участника должно быть имя и уникальный номер");
            }
            if ["key", "password", "token"]
                .iter()
                .any(|k| row.get(k).is_some())
            {
                return Err("Секреты не входят в состав команды");
            }
            if list == "members" {
                let before = prior.and_then(|rows| rows.iter().find(|m| m["id"] == row["id"]));
                check_member(row, before)?;
                if row["kind"] == "human" {
                    owners.insert(id);
                }
            } else if list == "machines" {
                let owner = match row.get("ownerId") {
                    Some(v) => Some(
                        identifier(v)
                            .filter(|s| owners.contains(s))
                            .ok_or("Неизвестный владелец машины")?,
                    ),
                    None => None, // Older installations may not yet specify an owner.
                };
                machines.insert(id, owner);
            } else {
                if !row["provider"].as_str().is_some_and(|name| {
                    PROVIDERS.contains(&name) || LEGACY_PROVIDERS.contains(&name)
                }) {
                    return Err("Провайдер недоступен в этой установке");
                }
                let owner = identifier(&row["ownerId"])
                    .filter(|s| owners.contains(s))
                    .ok_or("Владельцем подписки должен быть человек из состава экипажа")?;
                let machine = identifier(&row["machineId"])
                    .filter(|s| machines.contains_key(s))
                    .ok_or("Машина подписки отсутствует в этой установке")?;
                // The captain's own subscription may stand on anybody's computer; another person's only on their own.
                if owner != "captain" && machines[machine].is_some_and(|id| id != owner) {
                    return Err("Машина и подписка принадлежат разным людям");
                }
                let profile = identifier(&row["profileId"])
                    .ok_or("Для подписки нужен идентификатор подтверждённого профиля")?;
                if !profiles.insert((machine, profile)) {
                    return Err("Профиль уже подключён на этой машине");
                }
                if let Some(limits) = row.get("limits") {
                    check_limits(limits)?;
                }
                if row.get("group").is_some_and(|v| identifier(v).is_none()) {
                    return Err("Неверная связка подписок");
                }
                subscriptions.insert(id, machine);
            }
        }
    }
    let members_rows = value["members"].as_array().into_iter().flatten();
    let member_names: Vec<(&str, String)> = members_rows
        .filter_map(|m| Some((m["id"].as_str()?, m["name"].as_str()?.trim().to_lowercase())))
        .collect();
    for member in value["members"].as_array().into_iter().flatten() {
        if member["kind"] != "agent" {
            continue;
        }
        let id = member["id"].as_str().unwrap_or_default();
        let name = member["name"].as_str().unwrap_or_default().trim();
        let previous = prior.and_then(|rows| rows.iter().find(|m| m["id"] == member["id"]));
        let unchanged = previous
            .and_then(|m| m["name"].as_str())
            .is_some_and(|old_name| old_name.trim() == name);
        if !unchanged {
            let folded = name.to_lowercase();
            if member_names
                .iter()
                .any(|(other_id, other_name)| *other_id != id && *other_name == folded)
            {
                return Err("Имя агента уже используется");
            }
        }
    }
    let agents: HashMap<_, _> = value["members"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["kind"] == "agent")
        .map(|m| (m["id"].as_str().unwrap_or_default(), m))
        .collect();
    for member in value["members"].as_array().into_iter().flatten() {
        if member.get("managerId").is_none() {
            continue;
        }
        if member["kind"] != "agent" || member["id"] == "mira" {
            return Err("Invalid reporting line");
        }
        let mut seen = HashSet::new();
        if let Some(self_id) = member["id"].as_str() {
            seen.insert(self_id);
        }
        let mut person = member;
        while let Some(target) = person.get("managerId") {
            let id = identifier(target).ok_or("Missing supervisor")?;
            if !seen.insert(id) {
                return Err("Circular reporting line");
            }
            person = agents.get(id).ok_or("Unknown supervisor")?;
        }
    }
    // Moving an agent to another subscription: the target must be switched on, and the model settings of
    // the old provider are never carried over silently (the caller clears or re-chooses them).
    let providers = |doc: &Value| -> HashMap<String, (String, bool)> {
        doc["subscriptions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| {
                Some((
                    s["id"].as_str()?.to_owned(),
                    (s["provider"].as_str()?.to_owned(), s["enabled"] == true),
                ))
            })
            .collect()
    };
    let (now_subs, old_subs) = (providers(&value), providers(old));
    for member in value["members"].as_array().into_iter().flatten() {
        let Some(target) = member.get("subscriptionId").and_then(Value::as_str) else {
            continue;
        };
        let previous = prior.and_then(|rows| rows.iter().find(|m| m["id"] == member["id"]));
        let before = previous.and_then(|m| m["subscriptionId"].as_str());
        if before == Some(target) {
            continue;
        }
        let Some((provider, enabled)) = now_subs.get(target) else {
            continue;
        };
        if !enabled {
            return Err("Подписка отключена: назначьте включённую подписку");
        }
        let was = before.and_then(|id| old_subs.get(id)).map(|(p, _)| p);
        // A return from a reserve restores the owner's own choice, which may read the same as the reserve's.
        if let (Some(was), Some(previous)) = (was.filter(|_| !reserve::moving()), previous) {
            let carried = |field: &str, neutral: Option<&str>| {
                member.get(field).is_some_and(|v| {
                    previous.get(field) == Some(v) && neutral.is_none_or(|n| v.as_str() != Some(n))
                })
            };
            if was != provider && (carried("model", None) || carried("effort", Some("auto"))) {
                return Err(
                    "У другого провайдера свои модели: выберите модель и уровень заново или оставьте автоматический выбор",
                );
            }
        }
    }
    // Validate forward references against the complete new snapshot. A missing
    // machine override means the agent inherits the subscription's machine.
    for member in value["members"].as_array().into_iter().flatten() {
        let assigned = match member.get("subscriptionId") {
            Some(v) => Some(
                identifier(v)
                    .and_then(|id| subscriptions.get(id))
                    .copied()
                    .ok_or("Подписка агента не найдена")?,
            ),
            None => None,
        };
        if let Some(v) = member.get("machineId") {
            let machine = identifier(v)
                .filter(|s| machines.contains_key(s))
                .ok_or("Машина участника не найдена")?;
            if assigned.is_some_and(|target| target != machine) {
                // The one case of two machines: an agent on a `local` subscription that is on a machine of the fleet.
                if assigned != Some(LOCAL) || !is_machine_id(machine) {
                    return Err("У агента и подписки разные машины");
                }
                let id = member["id"].as_str().unwrap_or_default();
                let before = agent_of(old, id);
                let unchanged = before.is_some_and(|m| {
                    m["machineId"] == machine
                        && m["subscriptionId"]
                            .as_str()
                            .is_some_and(|sub| local_subscriptions(old).contains(sub))
                });
                fleet_case(&value, id, fleet, !unchanged)?;
            }
            if member["kind"] == "human"
                && machines[machine].is_some_and(|owner| member["id"] != owner)
            {
                return Err("Участнику назначена чужая машина");
            }
        }
    }
    reserve::check(old, &mut value)?;
    Ok(Change::set(value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn owner() -> Principal {
        Principal {
            id: "captain".into(),
            name: "Captain".into(),
            email: "".into(),
            owner: true,
        }
    }
    fn directory() -> Value {
        json!({
            "members":[
                {"id":"captain","name":"Captain","role":"Owner","kind":"human"},
                {"id":"mira","name":"Mira","role":"Officer","kind":"agent","subscriptionId":"primary"}
            ],
            "machines":[{"id":"installation","name":"Home","platform":"Linux","online":true}],
            "subscriptions":[{"id":"primary","name":"Primary","provider":"Claude","ownerId":"captain",
            "machineId":"installation","profileId":"p123","enabled":true}]
        })
    }

    #[test]
    fn contract_member_with_every_stored_field_is_accepted() {
        // The same fields as `crew/contract.test.ts` (typed by `Member` in shared/contract.ts).
        let mut crew = directory();
        crew["members"].as_array_mut().unwrap().push(json!({
            "id":"ada","name":"Ada","role":"Analyst","kind":"agent","subscriptionId":"primary",
            "machineId":"installation","department":"Ops","managerId":"mira","skillsetVersion":3,
            "model":"gpt","effort":"high","prompt":"Check facts.",
            "customSkills":[{"id":"custom-1","label":"Review","instruction":"Read the brief."}],
            "skills":["custom-1","Планирование"],"profiles":["software"],"photo":"data:image/png;base64,AAAA","avatar":2
        }));
        let saved = save(&owner(), &Value::Null, crew.clone()).unwrap().value;
        assert_eq!(
            saved["members"][2], crew["members"][2],
            "nothing is dropped or rewritten"
        );
    }

    #[test]
    fn the_first_officer_a_screen_sends_back_is_not_stored() {
        let mut sent = directory();
        sent["firstOfficer"] = json!("mira");
        let saved = save(&owner(), &Value::Null, sent).unwrap().value;
        assert!(saved.get("firstOfficer").is_none(), "{saved}");
    }

    #[test]
    fn reporting_lines_must_end_at_an_existing_supervisor() {
        let mut crew = directory();
        let rows = crew["members"].as_array_mut().unwrap();
        rows.push(
            json!({"id":"lead","kind":"agent","role":"Reviewer","name":"Sol","managerId":"mira"}),
        );
        rows.push(
            json!({"id":"specialist","kind":"agent","role":"Data","name":"Uma","managerId":"lead"}),
        );
        assert!(save(&owner(), &Value::Null, crew.clone()).is_ok());
        for (index, target) in [
            (1, "specialist"),
            (2, "specialist"),
            (3, "specialist"),
            (2, "captain"),
            (3, "missing"),
        ] {
            let mut invalid = crew.clone();
            invalid["members"][index]["managerId"] = json!(target);
            assert!(save(&owner(), &Value::Null, invalid).is_err());
        }
        // Three-node cycle: lead -> specialist -> helper -> lead.
        let mut triple = crew.clone();
        triple["members"].as_array_mut().unwrap().push(
            json!({"id":"helper","kind":"agent","role":"Ops","name":"Noa","managerId":"specialist"}),
        );
        triple["members"][2]["managerId"] = json!("helper");
        assert!(save(&owner(), &Value::Null, triple).is_err());

        // Optional absence of supervisor works both with and without the first officer.
        let mut no_supervisor = crew.clone();
        no_supervisor["members"][2]
            .as_object_mut()
            .unwrap()
            .remove("managerId");
        assert!(save(&owner(), &Value::Null, no_supervisor.clone()).is_ok());
        no_supervisor["members"].as_array_mut().unwrap().remove(1);
        assert!(save(&owner(), &Value::Null, no_supervisor).is_ok());
    }

    #[test]
    fn prevent_duplicate_agent_names_and_reuse_existing_account_id() {
        let valid = directory();
        // Updating an existing subscription id keeps the same (machineId, profileId) valid.
        let mut renamed_account = valid.clone();
        renamed_account["subscriptions"][0]["name"] = json!("Renamed primary");
        assert!(save(&owner(), &valid, renamed_account).is_ok());
        // Adding a second subscription with the same (machineId, profileId) is rejected.
        let mut dup_profile = valid.clone();
        dup_profile["subscriptions"]
            .as_array_mut()
            .unwrap()
            .push(json!({
                "id": "second",
                "name": "Duplicate",
                "provider": "Claude",
                "ownerId": "captain",
                "machineId": "installation",
                "profileId": "p123",
                "enabled": true
            }));
        assert!(save(&owner(), &valid, dup_profile).is_err());

        // Duplicate agent name (case-insensitive) is rejected on add or rename.
        for bad_name in ["mira", " MIRA ", "captain"] {
            let mut dup_agent = valid.clone();
            dup_agent["members"].as_array_mut().unwrap().push(json!({
                "id": "extra",
                "name": bad_name,
                "role": "Analyst",
                "kind": "agent",
                "subscriptionId": "primary"
            }));
            assert!(save(&owner(), &valid, dup_agent).is_err(), "{bad_name}");
        }
        // Renaming an agent's own capitalization stays valid.
        let mut recase = valid.clone();
        recase["members"][1]["name"] = json!("mira");
        assert!(save(&owner(), &valid, recase).is_ok());
    }

    #[test]
    fn only_persist_accounts_with_real_directory_references() {
        let valid = directory();
        for provider in PROVIDERS.into_iter().chain(LEGACY_PROVIDERS) {
            let mut snapshot = valid.clone();
            snapshot["subscriptions"][0]["provider"] = json!(provider);
            assert!(save(&owner(), &Value::Null, snapshot).is_ok(), "{provider}");
        }
        for (field, bad) in [
            ("machineId", json!("unknown")),
            ("machineId", Value::Null),
            ("ownerId", json!("mira")),
            ("ownerId", json!("missing")),
            ("profileId", json!(" ")),
            ("profileId", Value::Null),
            ("provider", json!("unknown")),
        ] {
            let mut value = valid.clone();
            value["subscriptions"][0][field] = bad;
            assert!(save(&owner(), &valid, value).is_err(), "{field}");
        }
        let mut empty = valid.clone();
        empty["subscriptions"] = json!([]);
        empty["members"][1]
            .as_object_mut()
            .unwrap()
            .remove("subscriptionId");
        assert!(save(&owner(), &valid, empty).is_ok());
    }

    #[test]
    fn reject_dangling_and_cross_owner_assignments_and_keep_profile_name() {
        let mut good = directory();
        good["machines"][0]["ownerId"] = json!("captain");
        good["machines"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"remote","name":"Remote","ownerId":"other"}));
        good["members"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"other","name":"User","kind":"human","role":"Member"}));
        good["members"][0]["name"] = json!("Someone else");
        good["subscriptions"][0]["limits"] = json!({"week":0});
        let saved = save(&owner(), &Value::Null, good.clone()).unwrap();
        assert_eq!(saved.value["members"][0]["name"], "Captain");
        for (list, index, field, bad) in [
            ("members", 0, "kind", "agent"),
            ("members", 0, "subscriptionId", "primary"),
            ("members", 1, "subscriptionId", "wrong"),
            ("members", 1, "machineId", "remote"),
            ("members", 1, "machineId", "unknown"),
            ("members", 2, "kind", "agent"),
            ("machines", 1, "ownerId", "mira"),
            ("subscriptions", 0, "ownerId", "other"),
        ] {
            let mut value = good.clone();
            value[list][index][field] = json!(bad);
            assert!(
                save(&owner(), &good, value).is_err(),
                "{list} {index} {field}"
            );
        }
        // The captain's own subscription may stand on anybody's computer; another person's only on their own.
        let mut abroad = good.clone();
        abroad["subscriptions"][0]["machineId"] = json!("remote");
        assert!(save(&owner(), &good, abroad).is_ok());
        let mut legacy = good.clone();
        legacy["members"][0]["subscriptionId"] = json!("primary");
        let saved = save(&owner(), &legacy, legacy.clone()).unwrap();
        assert!(saved.value["members"][0].get("subscriptionId").is_none());
    }

    #[test]
    fn validate_personal_instructions_and_unique_skill_ids() {
        let mut valid = directory();
        let entry = json!({"id":"custom-3","label":"Review","instruction":"Read the brief."});
        valid["members"][1]["customSkills"] = json!([entry]);
        valid["members"][1]["skills"] = json!(["custom-3", "Планирование"]);
        valid["members"][1]["prompt"] = json!("Check facts.\nKeep answers short.");
        assert!(save(&owner(), &Value::Null, valid.clone()).is_ok());
        for (field, bad) in [
            ("prompt", json!({"role":"system"})),
            ("prompt", json!("a".repeat(8001))),
            ("skills", json!(["custom-3", "custom-3"])),
            ("skills", json!(["custom-missing"])),
            ("customSkills", json!([entry, entry])),
            (
                "customSkills",
                json!([{"id":"custom-3","label":"Review","instruction":" "} ]),
            ),
            (
                "customSkills",
                json!([{"id":"custom-3","label":"Review","instruction":"a".repeat(2401)}]),
            ),
            ("customSkills", json!(vec![entry.clone(); 25])),
        ] {
            let mut value = valid.clone();
            value["members"][1][field] = bad;
            assert!(save(&owner(), &valid, value).is_err(), "{field}");
        }
    }

    fn moving() -> Value {
        let mut d = directory();
        d["machines"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"deck","name":"Deck","platform":"Linux","online":true}));
        d["subscriptions"].as_array_mut().unwrap().extend([
            json!({"id":"codex","name":"Codex","provider":"Codex","ownerId":"captain","machineId":"deck","profileId":"p2","enabled":true}),
            json!({"id":"claude2","name":"Claude 2","provider":"Claude","ownerId":"captain","machineId":"deck","profileId":"p3","enabled":true}),
            json!({"id":"off","name":"Off","provider":"Claude","ownerId":"captain","machineId":"deck","profileId":"p4","enabled":false}),
        ]);
        d["members"].as_array_mut().unwrap().push(json!({
            "id":"ann","name":"Ann","role":"Analyst","kind":"agent","subscriptionId":"primary",
            "model":"claude-opus","effort":"high","skills":["Data"],"prompt":"Be brief","photo":"data:image/png;base64,AAAA",
            "avatar":7,"department":"Research","managerId":"mira","skillsetVersion":2,
            "customSkills":[{"id":"custom-mine","label":"Mine","instruction":"Do it"}]
        }));
        d
    }
    fn assigned(base: &Value, subscription: &str, patch: Value) -> Value {
        let mut next = base.clone();
        let member = next["members"][2].as_object_mut().unwrap();
        member.insert("subscriptionId".into(), json!(subscription));
        for (key, value) in patch.as_object().unwrap() {
            if value.is_null() {
                member.remove(key);
            } else {
                member.insert(key.clone(), value.clone());
            }
        }
        next
    }

    #[test]
    fn an_agent_moves_only_to_a_switched_on_subscription() {
        let base = moving();
        assert_eq!(
            save(&owner(), &base, assigned(&base, "off", json!({}))).err(),
            Some("Подписка отключена: назначьте включённую подписку")
        );
        assert!(save(&owner(), &base, assigned(&base, "claude2", json!({}))).is_ok());
        // A subscription switched off later does not make the saved crew unsavable.
        let mut off = base.clone();
        off["subscriptions"][0]["enabled"] = json!(false);
        let mut rename = off.clone();
        rename["members"][2]["role"] = json!("Lead analyst");
        assert!(save(&owner(), &off, rename).is_ok());
    }

    #[test]
    fn model_settings_are_never_carried_to_another_provider_silently() {
        let base = moving();
        for kept in [json!({}), json!({"effort":"auto"}), json!({"model":null})] {
            assert!(
                save(&owner(), &base, assigned(&base, "codex", kept.clone())).is_err(),
                "{kept}"
            );
        }
        // Cleared, or chosen anew for the new provider: accepted.
        assert!(
            save(
                &owner(),
                &base,
                assigned(&base, "codex", json!({"model":null,"effort":null}))
            )
            .is_ok()
        );
        assert!(
            save(
                &owner(),
                &base,
                assigned(&base, "codex", json!({"model":null,"effort":"auto"}))
            )
            .is_ok()
        );
        assert!(
            save(
                &owner(),
                &base,
                assigned(&base, "codex", json!({"model":"gpt-5","effort":"medium"}))
            )
            .is_ok()
        );
        // The same provider keeps its settings.
        assert!(save(&owner(), &base, assigned(&base, "claude2", json!({}))).is_ok());
    }

    #[test]
    fn a_move_keeps_the_person_name_role_skills_prompt_portrait_department_and_supervisor() {
        let base = moving();
        let next = assigned(&base, "codex", json!({"model":null,"effort":null}));
        let stored = save(&owner(), &base, next).unwrap().value;
        let (before, after) = (&base["members"][2], &stored["members"][2]);
        for field in [
            "id",
            "name",
            "role",
            "kind",
            "skills",
            "customSkills",
            "prompt",
            "photo",
            "avatar",
            "department",
            "managerId",
            "skillsetVersion",
        ] {
            assert_eq!(before[field], after[field], "{field}");
        }
        assert_eq!(after["subscriptionId"], "codex");
    }
}

#[cfg(test)]
#[path = "../tests/profiles_tests.rs"]
mod profiles_tests;

#[cfg(test)]
#[path = "../tests/assign_document_tests.rs"]
mod assign_document_tests;

#[cfg(test)]
#[path = "../tests/role_tests.rs"]
mod role_tests;
