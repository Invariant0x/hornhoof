//! `configure_member` (`contract/operations.json`): what the card of an agent saves, for whoever is aboard, and
//! the model a waiting newcomer comes aboard with.

use super::*;
use app_platform::tools::NOT_A_MEMBERS;
use serde_json::Map;

/// The fields of the card beside the model, its level and the instructions.
const CARD: [&str; 6] = ["name", "role", "skills", "department", "lead", "portrait"];
/// What `changed` may write of a member's record.
const FIELDS: [&str; 11] = [
    "avatar",
    "photo",
    "name",
    "role",
    "prompt",
    "skills",
    "customSkills",
    "department",
    "managerId",
    "model",
    "effort",
];

/// A member's word (`asker`) only chooses the model of a newcomer on their own subscription.
pub(super) fn configure(
    who: &Principal,
    crew: &Value,
    asker: Option<&str>,
    input: &Value,
) -> Result<Value, OperationError> {
    let word = input["member"].as_str().unwrap_or_default().trim();
    let aboard = documents::member_named(crew, word).filter(|m| m["kind"] == "agent");
    if let Some(row) = aboard {
        return match asker {
            Some(_) => Ok(refused(NOT_A_MEMBERS)),
            None => change(who, crew, row, input),
        };
    }
    let named = |p: &Value| p["name"].as_str().is_some_and(|n| fold(n) == fold(word));
    let found = waiting(crew)
        .into_iter()
        .find(|(p, _)| p["id"] == word || named(&p["person"]));
    let Some((pending, account)) = found else {
        return Ok(refused(
            "no agent aboard and no newcomer on a working subscription is called so",
        ));
    };
    if asker.is_some_and(|a| account["ownerId"] != a) {
        return Ok(refused(NOT_A_MEMBERS));
    }
    if CARD.iter().any(|key| !input[*key].is_null()) {
        return Ok(refused(
            "a waiting newcomer takes a model and instructions: their card is changed once they are aboard",
        ));
    }
    open_departments(who, drafts_of(&pending["person"]))?;
    let id = pending["id"].as_str().unwrap_or_default();
    if input["model"].is_null() || !listed(account) {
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

fn drafts_of(input: &Value) -> Vec<Value> {
    department(input).map_or_else(Vec::new, |name| vec![json!({ "name": name })])
}

/// `person` with those of [`CARD`] that `input` gives; the rest stays. The record's rule checks the write.
fn carded(crew: &Value, person: &Value, input: &Value) -> Result<Value, &'static str> {
    let mut next = person.clone();
    let fields = next.as_object_mut().ok_or("the record cannot be read")?;
    let given = |key: &str| input[key].as_str().map(str::trim);
    let people: Vec<&Value> = list(crew, "members")
        .iter()
        .chain(list(crew, "hiring").iter().map(|q| &q["person"]))
        .collect();
    if let Some(name) = given("name") {
        let taken = people.iter().any(|p| {
            p["id"] != person["id"]
                && p["excluded"].is_null()
                && p["name"].as_str().is_some_and(|n| fold(n) == fold(name))
        });
        if name.is_empty() || taken {
            return Err("a name of their own is needed: somebody aboard or waiting has it");
        }
        fields.insert("name".into(), json!(name));
    }
    if let Some(role) = given("role") {
        fields.insert("role".into(), json!(role));
    }
    if let Some(word) = given("portrait") {
        let she = match word {
            "she" => true,
            "he" => false,
            _ => return Err("portrait is she or he"),
        };
        let name = fields
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let picked = super::candidate(&people, name.as_deref(), Some(she));
        let (avatar, _) = picked.ok_or("there is no portrait to give")?;
        fields.insert("avatar".into(), json!(avatar));
        fields.remove("photo");
    }
    if let Some(name) = given("department") {
        if name.chars().count() > 80 {
            return Err("a department's name has up to 80 characters");
        }
        fields.insert("department".into(), json!(name));
    }
    if let Some(lead) = given("lead") {
        if lead.is_empty() {
            fields.remove("managerId");
        } else if first_officer(crew).is_some_and(|id| person["id"] == id) {
            return Err("the first officer reports to nobody");
        } else {
            let found = documents::member_named(crew, lead).filter(|m| m["kind"] == "agent");
            let lead = found.ok_or("no agent aboard has the name given as lead")?;
            fields.insert("managerId".into(), lead["id"].clone());
        }
    }
    if let Some(words) = input["skills"].as_array() {
        skilled(fields, words, &people);
    }
    Ok(next)
}

/// The skills named, found as a plan's are; the definitions of the agent's own skills stay.
fn skilled(fields: &mut Map<String, Value>, words: &[Value], people: &[&Value]) {
    let mut learnt = json!({});
    learn(&mut learnt, words, people, |_| true);
    // The skills of the post itself go with the post, not with this list.
    let held = fields
        .get("skills")
        .and_then(Value::as_array)
        .into_iter()
        .flatten();
    let post: Vec<Value> = held
        .filter(|s| s.as_str().is_some_and(officers_skill))
        .cloned()
        .collect();
    let mut skills = list(&learnt, "skills").to_vec();
    let missing: Vec<Value> = post.into_iter().filter(|s| !skills.contains(s)).collect();
    skills.extend(missing);
    let mut own = fields
        .get("customSkills")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for entry in list(&learnt, "customSkills") {
        if !own.iter().any(|have| have["id"] == entry["id"]) {
            own.push(entry.clone());
        }
    }
    if !own.is_empty() {
        fields.insert("customSkills".into(), Value::Array(own));
    }
    fields.insert("skills".into(), Value::Array(skills));
}

/// The model and its level as the card takes them: one of the subscription's models, a level that model has. A
/// level the new model has not becomes the automatic one.
fn remodelled(person: &mut Value, models: &[Value], input: &Value) -> Result<(), String> {
    let wanted = input["model"].as_str();
    let named = |id: Option<&str>| models.iter().find(|m| m["id"].as_str() == id);
    let model = named(wanted.or(person["model"].as_str())).or_else(|| {
        let default = models.iter().find(|m| m["default"] == true);
        default.or(models.first()).filter(|_| wanted.is_none())
    });
    let Some(model) = model else {
        let ids: Vec<&str> = models.iter().filter_map(|m| m["id"].as_str()).collect();
        return Err(format!("the models are: {}", ids.join(", ")));
    };
    let mut levels = vec!["auto"];
    levels.extend(list(model, "efforts").iter().filter_map(Value::as_str));
    let fields = person.as_object_mut().ok_or("the record cannot be read")?;
    if let Some(wanted) = wanted {
        fields.insert("model".into(), json!(wanted));
    }
    match input["effort"].as_str() {
        Some(effort) if levels.contains(&effort) => {
            fields.insert("effort".into(), json!(effort));
        }
        Some(_) => return Err(format!("the efforts are: {}", levels.join(", "))),
        None => {
            if let Some(held) = fields.get_mut("effort")
                && !held.as_str().is_some_and(|e| levels.contains(&e))
            {
                *held = json!("auto");
            }
        }
    }
    Ok(())
}

/// The card's whole instruction; an empty one is none, as the page saves it.
fn instructed(person: &mut Value, text: &str) {
    if !text.is_empty() {
        person["prompt"] = json!(text);
    } else if let Some(fields) = person.as_object_mut() {
        fields.remove("prompt");
    }
}

/// Whether this change would leave the first officer's post to another, or to nobody.
fn unposted(crew: &Value, was: &Value, is: &Value) -> bool {
    let after = changed(crew, was, is);
    after.is_some_and(|next| first_officer(&next) != first_officer(crew))
}

/// Saves what differs between `was` and `is` on the row of the record as it stands now.
fn changed(crew: &Value, was: &Value, is: &Value) -> Option<Value> {
    let mut next = crew.clone();
    let rows = next["members"].as_array_mut()?;
    let row = rows
        .iter_mut()
        .find(|m| m["id"] == was["id"])?
        .as_object_mut()?;
    for key in FIELDS.into_iter().filter(|key| was.get(key) != is.get(key)) {
        match is.get(key) {
            Some(value) => row.insert(key.to_owned(), value.clone()),
            None => row.remove(key),
        };
    }
    Some(next)
}

fn change(
    who: &Principal,
    crew: &Value,
    row: &Value,
    input: &Value,
) -> Result<Value, OperationError> {
    let mut person = match carded(crew, row, input) {
        Ok(person) => person,
        Err(why) => return Ok(refused(why)),
    };
    if let Some(text) = input["instructions"].as_str().map(str::trim) {
        instructed(&mut person, text);
    }
    if !input["model"].is_null() || !input["effort"].is_null() {
        let Some(account) = available(crew, &row["subscriptionId"]) else {
            return Ok(refused("their subscription does not work now"));
        };
        if !listed(account) {
            return Ok(refused(
                "the model of this subscription is set where it is connected",
            ));
        }
        let models = models(account);
        if models.is_empty() {
            return Ok(refused("the models cannot be asked now: try again later"));
        }
        if let Err(why) = remodelled(&mut person, &models, input) {
            return Ok(refused(why));
        }
    }
    if let Err(why) = super::super::super::instructions::compile(&person) {
        return Ok(refused(why));
    }
    let saved: Vec<String> = FIELDS
        .into_iter()
        .filter(|key| row.get(key) != person.get(key))
        .map(|key| match key {
            "prompt" => "instructions".to_owned(),
            "managerId" => "lead".to_owned(),
            "avatar" | "photo" => "portrait".to_owned(),
            "skills" => format!("skills {}", person["skills"]),
            key => key.to_owned(),
        })
        .collect();
    if saved.is_empty() {
        return Ok(done("It is so already."));
    }
    if unposted(crew, row, &person) {
        return Ok(refused(
            "the first officer's post would be lost or pass to another",
        ));
    }
    open_departments(who, drafts_of(input))?;
    if let Some(why) = write(who, &|old| changed(old, row, &person))? {
        return Ok(refused(why));
    }
    Ok(done(format!("Saved: {}.", saved.join(", "))))
}

#[cfg(test)]
#[path = "../tests/member_tests.rs"]
mod tests;
