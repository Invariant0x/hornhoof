//! Hiring, carried by the server so that no tab need be open: the first officer's `hire` puts the newcomer in
//! the queue (`hiring`), and `configure_hire` with a model makes the member. `move_agent` stands here too.

use super::super::document::is_own_hire;
use super::super::document::officer::{first_officer, officers_role, officers_skill};
use app_core::EFFORTS;
use app_core::access::Principal;
use app_core::character::portrait_is_female as female;
use app_core::crew_words::{DOCS_DIR, lay};
use app_core::fold::fold;
use app_platform::{documents, operations, operations::OperationError};
use rand_core::{OsRng, RngCore};
use serde_json::{Value, json};

const KEY: &str = "shared/crew";
/// The names and the standing duties the page hires with too (`ui/web/avatars.ts`, `duties.ts`).
const NAMES: &str = include_str!("../contract/names.json");
const DUTIES: &str = include_str!("../contract/duties.json");
/// The skills an agent may be given by name (`ui/web/skills.ts` resolves a plan's words the same way).
const CATALOG: &str = include_str!("../contract/skill-catalog.json");
/// The officer's order of work with the captain.
const PLAN_ORDER: &str = include_str!("../contract/plan-order.txt");
/// How the officer talks about a goal and breaks it down.
const INTERVIEW: &str = include_str!("../contract/interview.md");

/// The agent `move_agent` moves and the subscription they go to; `None` when it cannot be done. A member's word
/// reaches only their own agents and their own subscriptions.
fn seating<'a>(
    crew: &'a Value,
    block: &Value,
    asker: Option<&str>,
) -> Option<(&'a Value, &'a Value)> {
    let word = fold(block["member"].as_str()?.trim_start_matches('@'));
    let agent = list(crew, "members").iter().find(|m| {
        m["kind"] == "agent"
            && m["excluded"].is_null()
            && ["name", "id"]
                .iter()
                .any(|key| m[*key].as_str().is_some_and(|v| fold(v) == word))
    })?;
    let to = available(crew, &block["subscriptionId"])?;
    let theirs = |id: &Value| {
        asker.is_none_or(|a| {
            list(crew, "subscriptions")
                .iter()
                .any(|c| c["id"] == *id && c["ownerId"] == a)
        })
    };
    (theirs(&agent["subscriptionId"]) && theirs(&to["id"])).then_some((agent, to))
}

/// The crew with the agent on the new subscription, written as the choice on the agent's card writes it
/// (`bindMember` under the page's `MemberProfile` assign); `None` when nobody moves.
fn seated(crew: &Value, order: &Value, asker: Option<&str>) -> Option<Value> {
    let (agent, to) = seating(crew, order, asker)?;
    if agent["subscriptionId"] == to["id"] {
        return None;
    }
    let mut moved = crew.clone();
    let row = moved["members"]
        .as_array_mut()?
        .iter_mut()
        .find(|m| m["id"] == agent["id"])?
        .as_object_mut()?;
    super::super::document::reserve::chosen(crew, row, to["id"].clone());
    row.insert("machineId".into(), to["machineId"].clone());
    Some(moved)
}

/// The crew with the newcomer of one hire order waiting, `None` when it cannot be taken.
fn stage(crew: &Value, order: &Value, id: &str, asker: Option<&str>) -> Option<Value> {
    let role = order["role"].as_str()?.trim();
    // A newcomer with the officer's role would take the post from whoever holds it.
    if role.is_empty() || officers_role(&order["role"]) {
        return None;
    }
    let members = list(crew, "members");
    let pending = list(crew, "hiring");
    let sub = place(crew, &order["subscriptionId"], asker)?;
    let taken: Vec<&Value> = members
        .iter()
        .chain(pending.iter().map(|q| &q["person"]))
        .collect();
    if members.iter().any(|m| m["id"] == id) || pending.iter().any(|q| q["person"]["id"] == id) {
        return None;
    }
    // The name the officer's sentence promised, if the order carries one.
    let wanted = order["name"].as_str().map(str::trim);
    let wanted = wanted.filter(|n| !n.is_empty() && utf16(&order["name"]) <= 100);
    let she = match order["portrait"].as_str() {
        Some("she") => Some(true),
        Some("he") => Some(false),
        _ => None,
    };
    let (avatar, name) = candidate(&taken, wanted, she)?;
    let mut person = newcomer(crew, &json!(id), order, (avatar, name), sub);
    if let Some(prompt) = order["instructions"].as_str() {
        person["prompt"] = json!(brief(prompt.trim(), 8000));
    }
    let mut next = crew.as_object()?.clone();
    let mut queue = pending.to_vec();
    queue.push(json!({ "id": id, "person": person, "profileId": sub["profileId"] }));
    next.insert("hiring".into(), Value::Array(queue));
    Some(Value::Object(next))
}

/// The department a hire or a plan names, as its record takes it.
fn department(order: &Value) -> Option<&str> {
    let name = order["department"].as_str()?.trim();
    (!name.is_empty() && name.chars().count() <= 80).then_some(name)
}

/// Who waits to come aboard: the role as ordered, or the post of the standing duty it names.
fn newcomer(
    crew: &Value,
    id: &Value,
    ordered: &Value,
    (avatar, name): (u64, String),
    sub: &Value,
) -> Value {
    let mut person = json!({
        "id": id, "kind": "agent", "name": name, "avatar": avatar,
        "role": ordered["role"].as_str().map(|role| brief(role.trim(), 100)),
        "subscriptionId": sub["id"], "machineId": sub["machineId"],
    });
    if let Some(duty) = duty(ordered) {
        person["skills"] = json!([duty["skill"]]);
        if let Some(department) = duty["department"].as_str() {
            person["department"] = json!(department);
        }
        if duty["reportsToOfficer"] == true
            && let Some(officer) = first_officer(crew)
        {
            person["managerId"] = json!(officer);
        }
    }
    if let Some(department) = department(ordered) {
        person["department"] = json!(department);
    }
    person
}

/// `join_plan`: the newcomers of an approved plan wait in `hiring` as ordered hires do, on the captain's
/// connection, and the standing duties nobody holds with them. Whoever is there by their id stays as they are, but
/// takes the department the plan gives them when they have none.
pub(in super::super) fn join(who: &Principal, input: &Value) -> Result<Value, OperationError> {
    let stuck = std::cell::Cell::new(None);
    let written = super::super::document::allow_hiring(|| {
        documents::commit_as(KEY, who, |old| {
            joined(old, input, locale(old)).unwrap_or_else(|why| {
                stuck.set(Some(why));
                None
            })
        })
    });
    let refused = |status: u16, why: &str| {
        Ok(json!({ "outcome": "refused", "status": status, "message": why }))
    };
    match (written, stuck.get()) {
        (Err((status, why)), _) => refused(status.as_u16(), &why),
        (Ok(_), Some(why)) => refused(400, why),
        (Ok(_), None) => {
            let crew = read().ok_or(OperationError::Internal)?;
            let departments = waiting(&crew)
                .into_iter()
                .filter_map(|(pending, _)| pending["person"]["department"].as_str())
                .map(|name| json!({ "name": name }));
            open_departments(who, departments.collect())?;
            // What is left to do for each who waits: nobody else tells the officer.
            let mut left = Vec::new();
            for (pending, _) in waiting(&crew) {
                let id = pending["id"].as_str().unwrap_or_default();
                let (Ok(words) | Err(words)) = next_step(who, &crew, id)?;
                left.push(words);
            }
            Ok(json!({ "next": left.join("\n") }))
        }
    }
}

/// Ok(None): everybody is there already. Err: why nobody can be hired.
fn joined(crew: &Value, input: &Value, locale: &str) -> Result<Option<Value>, &'static str> {
    const UNREAD: &str = "the order of the newcomers could not be read";
    let seed = input["seed"].as_str().ok_or(UNREAD)?;
    let software = input["software"] == true
        || list(crew, "members")
            .iter()
            .filter(|m| m["excluded"].is_null())
            .flat_map(|m| list(m, "profiles"))
            .any(|p| p == "software");
    let duties: Vec<Value> = serde_json::from_str(DUTIES).map_err(|_| UNREAD)?;
    let mut roles = input["roles"].as_array().ok_or(UNREAD)?.clone();
    // A role the plan calls by a duty's own title is that duty: its newcomer is not doubled below.
    for role in &mut roles {
        if let Some(duty) = duty(role) {
            role["duty"] = duty["skill"].clone();
        }
    }
    for duty in &duties {
        let declined = list(crew, "declinedDuties")
            .iter()
            .any(|d| *d == duty["skill"]);
        if !declined && (software || duty["softwareOnly"] != true) {
            roles.push(json!({
                "id": format!("{seed}-{}", duty["key"].as_str().unwrap_or_default()),
                "duty": duty["skill"],
            }));
        }
    }
    let mut queue = list(crew, "hiring").to_vec();
    for role in &roles {
        // A hire of this id that can never come gives way to the order told again.
        queue.retain(|q| q["unfit"] != true || q["person"]["id"] != role["id"]);
        // Only a duty's own row gives way to whoever holds it: a role of the plan has tasks on its id.
        let own = role["role"].is_null();
        let people: Vec<&Value> = list(crew, "members")
            .iter()
            .chain(queue.iter().map(|q| &q["person"]))
            .collect();
        // One no model was chosen for never comes: the duty is still nobody's.
        let failed = |m: &Value| {
            let hire = queue.iter().find(|q| q["person"]["id"] == m["id"]);
            hire.is_some_and(|q| q["unfit"] == true)
        };
        let holds = |m: &&Value| {
            m["excluded"].is_null()
                && !failed(m)
                && list(m, "skills").iter().any(|s| *s == role["duty"])
        };
        if people.iter().any(|m| m["id"] == role["id"])
            || (own && role["duty"].is_string() && people.iter().any(holds))
        {
            continue;
        }
        // Asked for only here: a plan whose people are all aboard starts without one. A role names a subscription
        // only when the captain asked for one.
        let sub = place(crew, &role["subscriptionId"], None)
            .ok_or("there is no connected subscription on an online computer to hire on")?;
        let picked =
            candidate(&people, None, None).ok_or("there is no free name or portrait left")?;
        let mut ordered = role.clone();
        // A duty nobody ordered by words is called by its own title.
        if let Some(duty) = duty(role).filter(|_| own) {
            let titles = &duty["title"];
            ordered["role"] = titles.get(locale).unwrap_or(&titles["en"]).clone();
        }
        let mut person = newcomer(crew, &role["id"], &ordered, picked, sub);
        if duty(role).is_none() {
            learn(&mut person, list(role, "skills"), &people);
        }
        queue.push(json!({ "id": role["id"], "person": person, "profileId": sub["profileId"] }));
    }
    let mut members = list(crew, "members").to_vec();
    let waiting = queue.iter_mut().map(|q| &mut q["person"]);
    let mut placed = false;
    for person in members.iter_mut().chain(waiting) {
        let named = list(input, "members")
            .iter()
            .find(|m| m["id"] == person["id"]);
        // The captain's own choice of a department stays.
        if let Some(name) = named.and_then(department)
            && department(person).is_none()
        {
            person["department"] = json!(name);
            placed = true;
        }
    }
    if queue == list(crew, "hiring") && !placed {
        return Ok(None);
    }
    let mut next = crew.as_object().ok_or(UNREAD)?.clone();
    next.insert("members".into(), Value::Array(members));
    next.insert("hiring".into(), Value::Array(queue));
    Ok(Some(Value::Object(next)))
}

/// The plan's words for a newcomer's skills as the profile keeps them: the catalog's skill of that id or name,
/// else a skill of the project that somebody aboard has, else the words themselves; a bare unknown id and what
/// only a duty or the officer may hold are left out.
fn learn(person: &mut Value, words: &[Value], people: &[&Value]) {
    let catalog: Vec<Value> = serde_json::from_str(CATALOG).unwrap_or_default();
    let privileged =
        |id: &str| matches!(id, "ops-task-watch" | "ops-task-manager") || officers_skill(id);
    let (mut skills, mut own): (Vec<String>, Vec<Value>) = (Vec::new(), Vec::new());
    for word in words.iter().filter_map(Value::as_str).map(str::trim) {
        let key = fold(word);
        let listed = catalog.iter().find(|row| {
            row["id"] == key.as_str()
                || ["en", "ru", "pt-BR"]
                    .iter()
                    .any(|at| row[at][0].as_str().is_some_and(|name| fold(name) == key))
        });
        let custom = people
            .iter()
            .flat_map(|m| list(m, "customSkills"))
            .find(|c| {
                ["id", "label"]
                    .iter()
                    .any(|at| c[at].as_str().is_some_and(|name| fold(name) == key))
            });
        let bare = word.is_ascii()
            && word
                .split(['-', '_', ':', '.'])
                .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric()));
        let skill = if let Some(row) = listed {
            row["id"].as_str().map(str::to_owned)
        } else if let Some(custom) = custom {
            custom["id"].as_str().map(str::to_owned)
        } else {
            (!word.is_empty() && !bare && word.chars().count() <= 160).then(|| word.to_owned())
        };
        let Some(skill) = skill.filter(|s| !privileged(&fold(s))) else {
            continue;
        };
        if skills.iter().any(|have| fold(have) == fold(&skill)) {
            continue;
        }
        if let Some(custom) = custom.filter(|_| listed.is_none()) {
            own.push(custom.clone());
        }
        skills.push(skill);
    }
    person["skills"] = json!(skills);
    if !own.is_empty() {
        person["customSkills"] = json!(own);
    }
}

/// The standing duty the order names: by its skill, or by calling the role by the duty's own title.
fn duty(order: &Value) -> Option<Value> {
    let duties: Vec<Value> = serde_json::from_str(DUTIES).ok()?;
    let role = fold(order["role"].as_str().unwrap_or_default());
    duties.into_iter().find(|d| {
        let titles = d["title"].as_object().into_iter().flat_map(|t| t.values());
        d["skill"] == order["duty"] || titles.filter_map(Value::as_str).any(|t| fold(t) == role)
    })
}

fn refused(why: impl Into<Value>) -> Value {
    json!({ "refused": why.into() })
}

fn done(words: impl Into<Value>) -> Value {
    json!({ "done": words.into() })
}

/// Whose word the act takes, given `askers`, who wrote the letters of the turns now at work: `Some(None)` the
/// captain's, `Some(Some)` a member's, `None` nobody's. Each of the people must have the right. The captain has
/// every right; a member only `hire` and `move`, on what is their own, so two members have none together.
fn judge(crew: &Value, askers: &[Value], act: &str) -> Option<Option<String>> {
    let mut members: Vec<&str> = Vec::new();
    let mut captain = false;
    for id in askers.iter().filter_map(|p| p["id"].as_str()) {
        if id == "captain" {
            captain = true;
            continue;
        }
        let row = list(crew, "members").iter().find(|m| m["id"] == id);
        match row {
            Some(m) if m["kind"] == "agent" => {}
            Some(m) if m["kind"] == "human" && m["excluded"].is_null() => members.push(id),
            _ => return None,
        }
    }
    members.dedup();
    match members.as_slice() {
        [] if captain || matches!(act, "goals" | "terminal") => Some(None),
        [one] if matches!(act, "hire" | "move") => Some(Some((*one).to_owned())),
        _ => None,
    }
}

/// [`judge`] with the askers the mailbox tells: the one check of every tool that takes a person's right.
pub(in super::super) fn right(
    who: &Principal,
    crew: &Value,
    act: &str,
) -> Result<Option<Option<String>>, OperationError> {
    let ask = json!({ "agent": documents::crew_actor(who) });
    let said = operations::call(
        "shared/inbox",
        who,
        "askers",
        ask,
        super::super::resources(),
    )?;
    Ok(judge(crew, list(&said, "people"), act))
}

/// The operation `may`, for the tools of other slices.
pub(in super::super) fn may(who: &Principal, input: &Value) -> Result<Value, OperationError> {
    let crew = read().ok_or(OperationError::Internal)?;
    let act = input["act"]
        .as_str()
        .ok_or(OperationError::Invalid("act"))?;
    Ok(match right(who, &crew, act)? {
        Some(member) => json!({ "allowed": true, "member": member }),
        None => json!({ "allowed": false }),
    })
}

/// The crew with the newcomer of `order` waiting under `id`, or why they cannot be taken.
fn ordered(
    crew: &Value,
    order: &Value,
    id: &str,
    asker: Option<&str>,
) -> Result<Value, &'static str> {
    if officers_role(&order["role"]) {
        return Err("the first officer is aboard already");
    }
    if order["role"].as_str().is_none_or(|r| r.trim().is_empty()) {
        return Err("a hire needs a role");
    }
    let name = fold(order["name"].as_str().unwrap_or_default().trim());
    let waiting = list(crew, "hiring").iter().map(|q| &q["person"]);
    let mut people = list(crew, "members").iter().chain(waiting);
    // A call told twice hires once.
    if !name.is_empty()
        && people
            .any(|p| p["excluded"].is_null() && p["name"].as_str().is_some_and(|n| fold(n) == name))
    {
        return Err("somebody of that name is aboard or waiting already");
    }
    if asker.is_some() && place(crew, &Value::Null, asker).is_none() {
        return Err(
            "the person has no subscription of their own to hire on (Settings, Subscriptions)",
        );
    }
    stage(crew, order, id, asker)
        .ok_or("there is no working subscription or free name for a newcomer")
}

/// The department of a hire, the one it names or its duty's, as `shared/departments` takes it.
fn drafts(order: &Value, id: &str) -> Vec<Value> {
    let duty = duty(order);
    let of_duty = || duty.as_ref().and_then(|d| d["department"].as_str());
    let Some(name) = department(order).or_else(of_duty) else {
        return Vec::new();
    };
    let mut draft = json!({ "name": name });
    if order["head"] == true {
        draft["leadId"] = json!(id);
    }
    vec![draft]
}

/// The departments `drafts` names are there: one of the same name is used as it is.
fn open_departments(who: &Principal, drafts: Vec<Value>) -> Result<(), OperationError> {
    if drafts.is_empty() {
        return Ok(());
    }
    let input = json!({ "departments": drafts });
    let resources = super::super::resources();
    operations::call("shared/departments", who, "plan", input, resources)?;
    Ok(())
}

/// The operations `hire`, `configure_hire` and `move_agent` (`contract/operations.json`): the first officer's.
pub(in super::super) fn tool(
    who: &Principal,
    op: &str,
    input: Value,
) -> Result<Value, OperationError> {
    let crew = read().ok_or(OperationError::Internal)?;
    if first_officer(&crew).is_none() || first_officer(&crew) != documents::crew_actor(who) {
        return Ok(refused("hiring and moving are the first officer's"));
    }
    if op == "configure_hire" {
        return configure(who, &crew, &input);
    }
    let act = if op == "hire" { "hire" } else { "move" };
    let Some(asker) = right(who, &crew, act)? else {
        return Ok(refused(
            "it takes a person's word in this turn: the captain's, or a member's for what is theirs",
        ));
    };
    let asker = asker.as_deref();
    if op == "move_agent" {
        if seating(&crew, &input, asker).is_none() {
            return Ok(refused(
                "no such agent aboard or listed subscription, or they are not the person's own",
            ));
        }
        if let Some(why) = write(who, &|old| seated(old, &input, asker))? {
            return Ok(refused(why));
        }
        return Ok(done("Moved."));
    }
    take_on(who, &crew, &input, asker)
}

/// Puts the newcomer of `order` in the queue. The department comes first: once the newcomer is written the call
/// does not fail, so one told again after a failure hires once.
pub(super) fn take_on(
    who: &Principal,
    crew: &Value,
    order: &Value,
    asker: Option<&str>,
) -> Result<Value, OperationError> {
    let id = format!("hire-{}", app_core::clock::now_ms());
    if let Err(why) = ordered(crew, order, &id, asker) {
        return Ok(refused(why));
    }
    open_departments(who, drafts(order, &id))?;
    if let Some(why) = write(who, &|old| ordered(old, order, &id, asker).ok())? {
        return Ok(refused(why));
    }
    let crew = read().ok_or(OperationError::Internal)?;
    Ok(next_step(who, &crew, &id)?.map_or_else(refused, done))
}

/// What is left to do for the newcomer waiting under `id`. Nobody tells it later: the officer asks `configure_hire`.
/// The inner `Err`: the record's rule does not take them, and why.
fn next_step(
    who: &Principal,
    crew: &Value,
    id: &str,
) -> Result<Result<String, String>, OperationError> {
    let mut queued = list(crew, "hiring").iter();
    let name = queued
        .find(|q| q["id"] == id)
        .and_then(|q| q["person"]["name"].as_str())
        .unwrap_or("The newcomer");
    let later = |why| format!("{name} waits: {why}. configure_hire with hire {id} asks again.");
    let Some((pending, account)) = waiting(crew).into_iter().find(|(p, _)| p["id"] == id) else {
        return Ok(Ok(later("the subscription does not work now")));
    };
    // A connection that names its own model leaves nothing to choose.
    if !listed(account) {
        return Ok(match write(who, &|old| approve(old, pending, &pending["person"])) {
            Ok(None) => Ok(format!("{name} is aboard.")),
            Ok(Some(why)) => Err(format!("{name} is not aboard: {why}")),
            Err(_) => Ok(later("the crew cannot be written now")),
        });
    }
    let models = models(account);
    Ok(Ok(match models.is_empty() {
        true => later("the models cannot be asked now"),
        false => instructions(pending, account, &models),
    }))
}

fn configure(who: &Principal, crew: &Value, input: &Value) -> Result<Value, OperationError> {
    let Some((pending, account)) = waiting(crew)
        .into_iter()
        .find(|(p, _)| p["id"] == input["hire"])
    else {
        return Ok(refused(
            "no hire of that id waits on a working subscription",
        ));
    };
    if input["model"].is_null() || !listed(account) {
        let id = pending["id"].as_str().unwrap_or_default();
        return Ok(next_step(who, crew, id)?.map_or_else(refused, done));
    }
    let models = models(account);
    if models.is_empty() {
        return Ok(refused("the models cannot be asked now: try again later"));
    }
    if chosen(pending, &models, input).is_none() {
        return Ok(refused(instructions(pending, account, &models)));
    }
    let why = write(who, &|old| {
        let queued = list(old, "hiring")
            .iter()
            .find(|q| q["id"] == pending["id"])?;
        approve(old, pending, &chosen(queued, &models, input)?)
    })?;
    Ok(why.map_or_else(|| done("The newcomer is aboard."), refused))
}

fn list<'a>(crew: &'a Value, key: &str) -> &'a [Value] {
    crew[key].as_array().map_or(&[], Vec::as_slice)
}

/// As much of a text as a member's field takes, `most` UTF-16 units (crew/logic/document.rs): the rest is left
/// out, nobody is refused for it.
fn brief(text: &str, most: usize) -> String {
    let mut units = 0;
    text.chars()
        .take_while(|c| {
            units += c.len_utf16();
            units <= most
        })
        .collect()
}

fn utf16(text: &Value) -> usize {
    text.as_str().map_or(0, |t| t.encode_utf16().count())
}

fn tag(name: &Value) -> String {
    name.as_str().unwrap_or_default().trim().to_lowercase()
}

/// The subscription of this id while it is on: its provider, person, computer and profile are the rule of the
/// record's (`document::save`). Whether its computer answers is asked of the computer itself, since what the crew
/// keeps of another one is what some tab saved last.
fn available<'a>(crew: &'a Value, id: &Value) -> Option<&'a Value> {
    let mut all = list(crew, "subscriptions").iter();
    all.find(|c| c["id"] == *id && c["enabled"] == true)
}

/// The connection a hire goes to. A member's word takes only their own: the one named, else theirs, and with
/// none of theirs no hire. The captain's takes the one named, else the captain's, else the officer's.
fn place<'a>(crew: &'a Value, named: &Value, asker: Option<&str>) -> Option<&'a Value> {
    let person = asker.unwrap_or("captain");
    let theirs = |c: &&Value| c["ownerId"] == person;
    let officers = first_officer(crew)
        .and_then(|id| list(crew, "members").iter().find(|m| m["id"] == id))
        .and_then(|officer| available(crew, &officer["subscriptionId"]));
    available(crew, named)
        .filter(|c| asker.is_none() || theirs(c))
        .or_else(|| officers.filter(theirs))
        .or_else(|| {
            let mut own = list(crew, "subscriptions").iter().filter(theirs);
            own.find_map(|c| available(crew, &c["id"]))
        })
        .or_else(|| officers.filter(|_| asker.is_none()))
}

/// A portrait nobody wears and a name nobody has (`candidate` of the page). A `wanted` name is kept, with a
/// number when somebody has it. The portrait is a woman's or a man's as `she` says, and else a listed name takes
/// one of its half of the list: the list knows Latin names only.
fn candidate(taken: &[&Value], wanted: Option<&str>, she: Option<bool>) -> Option<(u64, String)> {
    let names: Vec<String> = serde_json::from_str(NAMES).ok()?;
    let used: Vec<u64> = taken.iter().filter_map(|m| m["avatar"].as_u64()).collect();
    let labels: Vec<String> = taken.iter().map(|m| tag(&m["name"])).collect();
    let pick = |len: usize| OsRng.next_u32() as usize % len;
    // Ivan is among the first five agents, every place as likely: the next one hired is he with 1/(5 - n).
    let agents = taken.iter().filter(|m| m["kind"] == "agent").count();
    let ivan = wanted.is_none()
        && she != Some(true)
        && agents < 5
        && !labels.iter().any(|label| label == "ivan")
        && pick(5 - agents) == 0;
    let wanted = wanted.or(ivan.then_some("Ivan"));
    let she = if ivan { Some(false) } else { she };
    // The first 60 names of the list are women's.
    let listed = wanted.and_then(|w| {
        let w = w.to_lowercase();
        names.iter().position(|n| n.to_lowercase() == w)
    });
    let she = she.or_else(|| listed.map(|i| i < 60));
    let fits = |a: &u64| she.is_none_or(|she| female(*a) == she);
    let mut free: Vec<u64> = (0..100).filter(|a| fits(a) && !used.contains(a)).collect();
    if free.is_empty() {
        free = (0..100).filter(fits).collect();
    }
    let avatar = free[pick(free.len())];
    let pool = if female(avatar) {
        names.get(..60)?
    } else {
        names.get(60..)?
    };
    let open: Vec<&String> = pool
        .iter()
        .filter(|n| !labels.contains(&n.to_lowercase()))
        .collect();
    let base = match (wanted, open.is_empty()) {
        (Some(wanted), _) => wanted,
        (None, true) => &pool[pick(pool.len())],
        (None, false) => open[pick(open.len())],
    };
    let mut name = base.to_owned();
    let mut i = 2;
    while labels.contains(&name.to_lowercase()) {
        name = format!("{base} {i}");
        i += 1;
    }
    Some((avatar, name))
}

/// The letters a save brings to the first officer: one for each hire the captain made on the page. A hire of the
/// server's own is not told, the officer has its answer.
pub(in super::super) fn page_hires(was: &Value, is: &Value) -> Vec<Value> {
    let Some(officer) = first_officer(is).filter(|_| !is_own_hire()) else {
        return Vec::new();
    };
    let new = |q: &&Value| !list(was, "hiring").iter().any(|old| old["id"] == q["id"]);
    let text = |v: &Value| v.as_str().unwrap_or_default().trim().to_owned();
    let letter = |q: &Value| {
        let (id, name, role) = (text(&q["id"]), text(&q["person"]["name"]), text(&q["person"]["role"]));
        json!({
            "to": officer,
            "id": format!("page-hire-{id}"),
            "text": format!("The captain has added {name} ({role}) to the crew: hire {id}. No model is chosen yet."),
        })
    };
    list(is, "hiring").iter().filter(new).map(letter).collect()
}

/// What the first officer is told of the post; the rest is in the files.
pub(in super::super) fn officer_line() -> String {
    lay_files();
    format!(
        "You are the first officer of the ship: you talk with the captain about their goal, show them the plan, start it and hire. {DOCS_DIR}/officer.md has your commands. {DOCS_DIR}/interview.md is for the talk about a goal: how to draw out what a person wants and break it down."
    )
}

/// The files [`officer_line`] names.
pub(in super::super) fn lay_files() {
    lay("officer.md", &instruction());
    lay("interview.md", INTERVIEW);
}

/// The file `officer.md`: the plan's order and how to order a hire.
fn instruction() -> String {
    let order = PLAN_ORDER.trim().to_owned();
    let duties: Vec<Value> = serde_json::from_str::<Vec<Value>>(DUTIES)
        .unwrap_or_default()
        .iter()
        .map(|d| d["skill"].clone())
        .collect();
    [
        &order,
        "To hire, call hire for each, then configure_hire with the model; only the role is required. move_agent moves somebody aboard to another subscription.",
        &json!({ "duties": duties }).to_string(),
    ]
    .join("\n")
}

fn read() -> Option<Value> {
    documents::read_records(&[KEY])?.values.remove(KEY)
}

/// Writes the record as `who`. `Some`: the record's rule refused the write, and why. A write that failed for how
/// things stand now, not for what it says, is an error: it is tried again.
fn write(
    who: &Principal,
    edit: &dyn Fn(&Value) -> Option<Value>,
) -> Result<Option<String>, OperationError> {
    let written = super::super::document::allow_hiring(|| documents::commit_as(KEY, who, edit));
    match written {
        Err((status, _)) if matches!(status.as_u16(), 409 | 423 | 429 | 500..) => {
            Err(OperationError::Internal)
        }
        Err((_, why)) => Ok(Some(why)),
        Ok(_) => Ok(None),
    }
}

fn locale(crew: &Value) -> &str {
    crew["locale"].as_str().unwrap_or("en")
}

/// The hires of the queue that can be configured, in their order: not answered unfit, and on the subscription
/// they were ordered on.
fn waiting(crew: &Value) -> Vec<(&Value, &Value)> {
    list(crew, "hiring")
        .iter()
        .filter(|pending| pending["unfit"] != true)
        .filter_map(|pending| {
            let account = available(crew, &pending["person"]["subscriptionId"])?;
            (account["profileId"] == pending["profileId"]
                && account["machineId"] == pending["person"]["machineId"])
                .then_some((pending, account))
        })
        .collect()
}

/// The providers that list their models (`listedModels` of the page).
fn listed(account: &Value) -> bool {
    matches!(
        account["provider"].as_str(),
        Some("Claude" | "Codex" | "ChatGPT" | "Antigravity")
    )
}

/// The models of the subscription (`normalizeModels` of the page), asked where its profile lives: of the
/// providers slice for this server, of the machines slice for another computer.
fn models(account: &Value) -> Vec<Value> {
    let crew = documents::crew_principal("crew", "crew");
    let resources = super::super::resources();
    let answer = if account["machineId"] == "local" {
        let input = json!({ "profileId": account["profileId"] });
        operations::call("shared/providers", &crew, "models", input, resources)
    } else {
        let input = json!({ "machine": account["machineId"], "profileId": account["profileId"] });
        operations::call("shared/machines", &crew, "models", input, resources)
    }
    .unwrap_or_default();
    let mut seen = Vec::new();
    list(&answer, "models")
        .iter()
        .filter_map(|model| {
            let id = model["id"].as_str()?.trim();
            if id.is_empty() || seen.contains(&id) {
                return None;
            }
            seen.push(id);
            let name = model["name"]
                .as_str()
                .map(str::trim)
                .filter(|n| !n.is_empty());
            let efforts: Vec<&str> = list(model, "efforts")
                .iter()
                .filter_map(Value::as_str)
                .filter(|e| EFFORTS.contains(e))
                .collect();
            Some(
                json!({ "id": id, "name": name.unwrap_or(id), "efforts": efforts,
                "default": model["default"] == true }),
            )
        })
        .collect()
}

fn instructions(pending: &Value, account: &Value, models: &[Value]) -> String {
    let person = &pending["person"];
    let mut data = json!({
        "hire": pending["id"], "name": person["name"],
        "role": person["role"], "skills": person["skills"], "requirements": person["prompt"],
        "provider": account["provider"], "models": models,
    });
    if let Some(data) = data.as_object_mut() {
        data.retain(|_, v| !v.is_null());
    }
    [
        "Choose a model for this hire and call configure_hire with hire, model (an id from models), effort (one of that model's efforts, none if it lists none) and instructions (extra role instructions in English, may be empty).",
        &data.to_string(),
    ]
    .join("\n")
}

/// The member the officer's choice makes, or None: nothing is substituted for a choice outside the list.
fn chosen(pending: &Value, models: &[Value], choice: &Value) -> Option<Value> {
    let extra = choice["instructions"].as_str().unwrap_or_default().trim();
    let model = models.iter().find(|m| m["id"] == choice["model"])?;
    let efforts = list(model, "efforts");
    let effort = efforts.iter().find(|e| **e == choice["effort"]);
    if efforts.is_empty() && !choice["effort"].is_null() || !efforts.is_empty() && effort.is_none()
    {
        return None;
    }
    let mut person = pending["person"].as_object()?.clone();
    person.insert("model".into(), model["id"].clone());
    if let Some(effort) = effort {
        person.insert("effort".into(), effort.clone());
    }
    let prompt = [
        person.get("prompt").and_then(Value::as_str).map(str::trim),
        Some(extra),
    ]
    .into_iter()
    .flatten()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join("\n\n");
    let prompt = brief(&prompt, 8000);
    if !prompt.is_empty() {
        person.insert("prompt".into(), json!(prompt));
    }
    let person = Value::Object(person);
    // What the instructions of an agent cannot take is refused by whoever compiles them.
    super::super::instructions::compile(&person).ok()?;
    Some(person)
}

/// The crew with the hire at `pending` made a member and out of the queue.
fn approve(crew: &Value, pending: &Value, person: &Value) -> Option<Value> {
    let queue = list(crew, "hiring");
    queue.iter().find(|q| {
        q["id"] == pending["id"]
            && q["profileId"] == pending["profileId"]
            && q["person"]["id"] == person["id"]
    })?;
    let mut members = list(crew, "members").to_vec();
    members.push(person.clone());
    let rest: Vec<Value> = queue
        .iter()
        .filter(|q| q["id"] != pending["id"])
        .cloned()
        .collect();
    let mut next = crew.as_object()?.clone();
    next.insert("members".into(), Value::Array(members));
    if rest.is_empty() {
        next.remove("hiring");
    } else {
        next.insert("hiring".into(), Value::Array(rest));
    }
    Some(Value::Object(next))
}

#[cfg(test)]
#[path = "../tests/hire_tests.rs"]
mod tests;
