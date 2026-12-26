use app_core::access::Principal;
use app_platform::documents::Change;
use serde_json::Value;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::thread::LocalKey;

pub(super) const PROVIDERS: [&str; 7] = [
    "Claude",
    "Codex",
    "Kimi",
    "GLM",
    "Antigravity",
    "API",
    "Local model",
];
pub(super) const LEGACY_PROVIDERS: [&str; 2] = ["ChatGPT", "OpenAI API"];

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
        return Err("The shared instruction must be text of up to 8000 characters");
    }
    let mut ids = HashSet::new();
    let mut labels = HashSet::new();
    if let Some(custom) = member.get("customSkills") {
        let entries = custom
            .as_array()
            .filter(|v| v.len() <= MAX_CUSTOM)
            .ok_or("Up to 24 custom skills per agent")?;
        for entry in entries {
            let id = identifier(&entry["id"])
                .filter(|s| s.starts_with("custom-") && s.len() > 7)
                .ok_or("Invalid custom skill id")?;
            let label = text(&entry["label"], 80)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or("Give the skill a name of up to 80 characters")?;
            if !ids.insert(id.to_lowercase()) || !labels.insert(label.to_lowercase()) {
                return Err("Custom skill names and ids must be unique");
            }
            if text(&entry["instruction"], 2400).is_none_or(|s| s.trim().is_empty()) {
                return Err("Give the skill an instruction of up to 2400 characters");
            }
        }
    }
    if let Some(selected) = member.get("skills") {
        let rows = selected
            .as_array()
            .filter(|v| v.len() <= 128)
            .ok_or("Up to 128 skills are allowed")?;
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
                .ok_or("The skill id is required")?;
            if !active.insert(name.to_lowercase()) {
                return Err("A skill is selected more than once");
            }
            if name.starts_with("custom-") {
                let item = member["customSkills"]
                    .as_array()
                    .and_then(|list| list.iter().find(|v| v["id"] == name))
                    .ok_or("The custom skill definition is not found")?;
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
            return Err("Shorten the agent's instructions to 12000 characters");
        }
    }
    Ok(())
}

fn check_member(member: &Value, before: Option<&Value>, officer: bool) -> Result<(), &'static str> {
    // An agent with a blank role is not bound (`seat.rs`), so no write makes one. One that was blank already may
    // stay so: else an old record would block every edit of the crew.
    let blank = |m: &Value| m["role"].as_str().unwrap_or_default().trim().is_empty();
    if !matches!(member["kind"].as_str(), Some("human" | "agent"))
        || text(&member["role"], 160).is_none()
        || (member["kind"] == "agent" && blank(member) && !before.is_some_and(blank))
    {
        return Err("Give the member a role");
    }
    if member
        .get("avatar")
        .is_some_and(|v| v.as_u64().is_none_or(|n| n >= 100))
    {
        return Err("The portrait number must be from 0 to 99");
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
            return Err("Invalid profile picture");
        }
    }
    // One who held the coordination keeps it in the record: it must not block every later write.
    let held = before
        .and_then(|b| b["profiles"].as_array())
        .is_some_and(|ids| ids.iter().any(|id| id == "coordination"));
    profiles::check(member, officer || held)?;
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
        return Err("Invalid subscription usage data");
    }
    Ok(())
}

thread_local! {
    static EXCLUDING: Cell<bool> = const { Cell::new(false) };
    static HIRING: Cell<bool> = const { Cell::new(false) };
}
/// Runs a write with the flag set: the rule runs synchronously on the same thread.
fn allowing<T>(flag: &'static LocalKey<Cell<bool>>, write: impl FnOnce() -> T) -> T {
    struct Reset(&'static LocalKey<Cell<bool>>, bool);
    impl Drop for Reset {
        fn drop(&mut self) {
            self.0.set(self.1);
        }
    }
    let _reset = Reset(flag, flag.replace(true));
    write()
}
/// Only the exclusion route may set `excluded`: a normal write can neither set, change nor clear it.
pub(super) fn allow_exclusion<T>(write: impl FnOnce() -> T) -> T {
    allowing(&EXCLUDING, write)
}
/// The server's own hire (`hire.rs`) is written by a service account, not by the owner's page.
pub(super) fn allow_hiring<T>(write: impl FnOnce() -> T) -> T {
    allowing(&HIRING, write)
}

/// A stale tab saves the whole directory without `excluded`: the server keeps what it has (merge).
/// Setting it anywhere but the exclusion route, changing it, or dropping an excluded member is refused.
fn keep_exclusions(user: &Principal, old: &Value, value: &mut Value) -> Result<(), &'static str> {
    let allowed = EXCLUDING.get();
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
                return Err("An ordinary save cannot lift or change an exclusion");
            }
            (None, None) => {}
            (None, Some(now)) => {
                let shape = now.is_object()
                    && now.as_object().is_some_and(|o| o.len() == 2)
                    && now["at"].as_u64().is_some_and(|n| n > 0)
                    && identifier(&now["by"]).is_some();
                if !allowed || !shape || member["kind"] != "agent" || id == user.id {
                    return Err("Removing from the crew takes a separate command of the owner");
                }
            }
        }
    }
    if before.keys().any(|id| !seen.contains(*id)) {
        return Err("An excluded member cannot be deleted from the record");
    }
    Ok(())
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

/// An agent on a `local` subscription runs on this installation: a computer of the fleet named beside it is left of
/// an assignment of an earlier version, names no place and is not kept.
pub(super) fn unpin(crew: &mut Value) {
    let local: HashSet<String> = local_subscriptions(crew)
        .into_iter()
        .map(str::to_owned)
        .collect();
    for member in crew
        .get_mut("members")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        let here = member["kind"] == "agent"
            && member["subscriptionId"]
                .as_str()
                .is_some_and(|id| local.contains(id));
        if here
            && member["machineId"].as_str().is_some_and(is_machine_id)
            && let Some(row) = member.as_object_mut()
        {
            row.remove("machineId");
        }
    }
}

/// The rule of the record as the platform runs it.
pub(super) fn save(
    user: &Principal,
    old: &Value,
    mut value: Value,
) -> Result<Change, &'static str> {
    // HTTP cannot act as a crew principal. Only a counted vote can use the personnel guard.
    let deciding = EXCLUDING.get();
    let serving = deciding || HIRING.get();
    if !(user.owner || serving && app_platform::documents::crew_actor(user).is_some()) {
        return Err("Only the owner can change the crew");
    }
    // Read with the record and derived anew at every read: what a screen sends back is not kept.
    if let Some(record) = value.as_object_mut() {
        record.remove("firstOfficer");
    }
    unpin(&mut value);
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
            return Err("A member's kind cannot be changed");
        }
        if member["id"] == user.id {
            if member["kind"] != "human" {
                return Err("The owner must be a person");
            }
            if !user.name.trim().is_empty() {
                member["name"] = Value::String(user.name.clone());
            }
        }
        if member["kind"] == "human" && member.get("subscriptionId").is_some() {
            if !previous.is_some_and(|m| m.get("subscriptionId") == member.get("subscriptionId")) {
                return Err("Only an agent can be given a subscription");
            }
            if let Some(row) = member.as_object_mut() {
                row.remove("subscriptionId");
            }
        }
    }
    officer::hand_over(old, &mut value);
    // The first officer reports to nobody: dropped, not refused, so no stored crew becomes unsaveable.
    if let Some(id) = officer::first_officer(&value).map(str::to_owned) {
        let members = value.get_mut("members").and_then(Value::as_array_mut);
        for member in members.into_iter().flatten() {
            if member["id"] == id.as_str()
                && let Some(row) = member.as_object_mut()
            {
                row.remove("managerId");
            }
        }
    }
    let mut owners = HashSet::new();
    let mut machines = HashMap::new();
    let mut subscriptions = HashMap::new();
    let mut profiles = HashSet::new();
    for list in ["members", "machines", "subscriptions"] {
        let rows = value[list].as_array().ok_or("Unknown crew format")?;
        if rows.len() > 150 {
            return Err("The team is too large");
        }
        let mut keys = HashSet::new();
        for row in rows {
            let id = identifier(&row["id"]).ok_or("An id is required")?;
            if !keys.insert(id) || text(&row["name"], 160).is_none_or(|v| v.trim().is_empty()) {
                return Err("Every member needs a name and a unique id");
            }
            if ["key", "password", "token"]
                .iter()
                .any(|k| row.get(k).is_some())
            {
                return Err("Secrets are not part of the team record");
            }
            if list == "members" {
                let before = prior.and_then(|rows| rows.iter().find(|m| m["id"] == row["id"]));
                check_member(row, before, officer::is_first(&value, id))?;
                if row["kind"] == "human" {
                    owners.insert(id);
                }
            } else if list == "machines" {
                let owner = match row.get("ownerId") {
                    Some(v) => Some(
                        identifier(v)
                            .filter(|s| owners.contains(s))
                            .ok_or("Unknown machine owner")?,
                    ),
                    None => None, // Older installations may not yet specify an owner.
                };
                machines.insert(id, owner);
            } else {
                if !row["provider"].as_str().is_some_and(|name| {
                    PROVIDERS.contains(&name) || LEGACY_PROVIDERS.contains(&name)
                }) {
                    return Err("The provider is unavailable in this installation");
                }
                let owner = identifier(&row["ownerId"])
                    .filter(|s| owners.contains(s))
                    .ok_or("The owner of a subscription must be a person of the crew")?;
                let machine = identifier(&row["machineId"])
                    .filter(|s| machines.contains_key(s))
                    .ok_or("The subscription's computer is not in this installation")?;
                // A subscription stands only on the computers of its own person; the ship's own computer, and one that
                // names nobody, is the captain's. A record that stands elsewhere already stays as it is.
                let person = machines[machine].filter(|_| machine != LOCAL);
                let stands = old["subscriptions"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|s| {
                        ["id", "ownerId", "machineId"]
                            .iter()
                            .all(|key| s[*key] == row[*key])
                    });
                if owner != person.unwrap_or("captain") && !stands {
                    return Err("The computer and the subscription belong to different people");
                }
                let profile = identifier(&row["profileId"])
                    .ok_or("A subscription needs the id of a confirmed profile")?;
                if !profiles.insert((machine, profile)) {
                    return Err("The profile is already connected on this computer");
                }
                if let Some(limits) = row.get("limits") {
                    check_limits(limits)?;
                }
                if row.get("group").is_some_and(|v| identifier(v).is_none()) {
                    return Err("Invalid subscription link");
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
                return Err("The agent name is already in use");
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
        if member["kind"] != "agent" {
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
            return Err("The subscription is off: assign one that is on");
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
                    "Another provider has its own models: choose the model and level again or leave the automatic choice",
                );
            }
        }
    }
    // Validate forward references against the complete new snapshot. A missing
    // machine override means the agent inherits the subscription's machine.
    for member in value["members"].as_array().into_iter().flatten() {
        // Who was excluded works nowhere: what their record still names holds nobody back.
        if !member["excluded"].is_null() {
            continue;
        }
        let assigned = match member.get("subscriptionId") {
            Some(v) => Some(
                identifier(v)
                    .and_then(|id| subscriptions.get(id))
                    .copied()
                    .ok_or("The agent's subscription is not found")?,
            ),
            None => None,
        };
        if let Some(v) = member.get("machineId") {
            let machine = identifier(v)
                .filter(|s| machines.contains_key(s))
                .ok_or("The member's computer is not found")?;
            if assigned.is_some_and(|target| target != machine) {
                return Err("The agent and the subscription are on different computers");
            }
            if member["kind"] == "human"
                && machines[machine].is_some_and(|owner| member["id"] != owner)
            {
                return Err("The member is assigned someone else's computer");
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
    fn a_record_with_an_old_pin_is_saved_without_it() {
        let far = "a".repeat(64);
        let mut old = directory();
        old["machines"][0]["id"] = json!("local");
        old["subscriptions"][0]["machineId"] = json!("local");
        old["members"][1]["machineId"] = json!(far);
        // A writer of the server sends back the stored record as it is, the pin with it.
        let saved = save(&owner(), &old, old.clone()).unwrap().value;
        assert_eq!(saved["members"][1].get("machineId"), None);
    }

    #[test]
    fn an_excluded_agent_holds_back_no_move_of_its_old_subscription() {
        let mut old = directory();
        old["machines"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"deck","name":"Deck","platform":"Linux","online":true}));
        old["members"].as_array_mut().unwrap().push(json!({
            "id":"diego","name":"Diego","role":"Ops","kind":"agent","subscriptionId":"primary",
            "machineId":"installation","excluded":{"at":1,"by":"captain"}
        }));
        let mut moved = old.clone();
        moved["subscriptions"][0]["machineId"] = json!("deck");
        assert!(save(&owner(), &old, moved.clone()).is_ok());
        // The record it names may be gone too: the others moved to the one already over there.
        moved["subscriptions"][0]["id"] = json!("there");
        moved["members"][1]["subscriptionId"] = json!("there");
        assert!(save(&owner(), &old, moved).is_ok());
    }

    #[test]
    fn contract_member_with_every_stored_field_is_accepted() {
        // Every field the contract gives a `Member` (platform/web/contract.ts).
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
    fn the_manager_of_the_first_officer_by_role_is_dropped_and_mira_may_report_to_them() {
        let mut crew = directory();
        crew["members"][1]["managerId"] = json!("lead");
        crew["members"].as_array_mut().unwrap().push(
            json!({"id":"lead","kind":"agent","role":"Orchestrator","name":"Sol","managerId":"mira"}),
        );
        let saved = save(&owner(), &Value::Null, crew).unwrap().value;
        assert_eq!(saved["members"][1]["managerId"], "lead");
        assert!(saved["members"][2].get("managerId").is_none(), "{saved}");
    }

    #[test]
    fn the_coordination_and_the_officers_skills_go_with_the_post() {
        let mut crew = directory();
        crew["members"][1]["profiles"] = json!(["coordination"]);
        crew["members"][1]["skills"] = json!(["mission-dialogue", "ops-meeting", "eng-testing"]);
        let old = save(&owner(), &Value::Null, crew).unwrap().value;
        assert_eq!(old["members"][1]["profiles"], json!(["coordination"]));
        let mut passed = old.clone();
        passed["members"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"lead","kind":"agent","role":"Orchestrator","name":"Sol"}));
        let saved = save(&owner(), &old, passed).unwrap().value;
        assert_eq!(saved["members"][1]["profiles"], json!([]));
        assert_eq!(saved["members"][1]["skills"], json!(["eng-testing"]));
        assert_eq!(saved["members"][2]["profiles"], json!(["coordination"]));
        assert_eq!(saved["members"][2]["skills"], json!(["mission-dialogue"]));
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
        // The captain's subscription is not put on another person's computer, and the other's not on the captain's.
        let mut abroad = good.clone();
        abroad["subscriptions"][0]["machineId"] = json!("remote");
        assert!(save(&owner(), &good, abroad.clone()).is_err());
        // One that stands there already does not stop the next save.
        let mut renamed = abroad.clone();
        renamed["subscriptions"][0]["name"] = json!("Work");
        assert!(save(&owner(), &abroad, renamed).is_ok());
        let mut theirs = good.clone();
        theirs["subscriptions"][0]["ownerId"] = json!("other");
        theirs["subscriptions"][0]["machineId"] = json!("remote");
        assert!(save(&owner(), &good, theirs.clone()).is_ok());
        for computer in ["installation", "local"] {
            let mut value = theirs.clone();
            value["machines"]
                .as_array_mut()
                .unwrap()
                .push(json!({"id":"local","name":"Ship"}));
            value["subscriptions"][0]["machineId"] = json!(computer);
            assert!(save(&owner(), &good, value).is_err(), "{computer}");
        }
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
            Some("The subscription is off: assign one that is on")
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
#[path = "../tests/role_tests.rs"]
mod role_tests;
