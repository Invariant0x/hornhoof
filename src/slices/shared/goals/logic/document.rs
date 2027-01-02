use app_core::access::Principal;
use app_platform::documents::Change;
use serde_json::Value;

/// The ship's name as the guide asks for it (F02): 2..32 characters with no outer spaces, letters,
/// digits, space and hyphen, at least one letter or digit.
fn ship_name(v: &Value) -> bool {
    v.as_str().is_some_and(|s| {
        s == s.trim()
            && (2..=32).contains(&s.chars().count())
            && s.chars()
                .all(|c| c.is_alphanumeric() || c == ' ' || c == '-')
            && s.chars().any(char::is_alphanumeric)
    })
}

pub(super) fn save(user: &Principal, old: &Value, value: Value) -> Result<Change, &'static str> {
    if !user.owner {
        return Err("Only the owner can change the goal");
    }
    // Only a new or changed name is checked, so a goal saved under an older rule stays editable.
    if value["name"] != old["name"] && !ship_name(&value["name"]) {
        return Err("Check the name and the goal");
    }
    for (key, limit) in [("title", 140), ("name", 32)] {
        if value[key].as_str().is_none_or(|s| {
            (s.trim().is_empty()
                && (key != "title" || !s.is_empty() || !value["onboarded"].is_boolean()))
                || s.chars().count() > limit
        }) {
            return Err("Check the name and the goal");
        }
    }
    // A record of an earlier version also carries `board`, a summary scheme nothing reads any more.
    if value.to_string().len() > 16_000 {
        return Err("Check the name and the goal");
    }
    // The failure is the mark of operation `failed` alone: a page's save does not add it, and keeps it
    // only while the goal it belongs to stands.
    let mut value = value;
    if user.id != "goals"
        && let Some(record) = value.as_object_mut()
    {
        record.remove("failed");
        if let Some(failure) = old.get("failed")
            && record.get("title") == Some(&failure["title"])
        {
            record.insert("failed".into(), failure.clone());
        }
    }
    Ok(Change::set(value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn owner() -> Principal {
        Principal {
            id: "owner".into(),
            name: "Team".into(),
            email: String::new(),
            owner: true,
        }
    }
    fn record() -> Value {
        json!({"name":"Team","title":"Launch"})
    }
    #[test]
    fn the_owner_alone_writes_the_goal_and_an_old_record_is_still_taken() {
        let actor = owner();
        let first = json!({"name":"Team","title":"","onboarded":false});
        let change = save(&actor, &Value::Null, first.clone()).unwrap();
        assert!(change.grants.is_empty());
        assert_eq!(change.cost, 0);
        let mut old = record();
        old["board"] = json!({"v":2,"glyph":"flag","label":"Work","blocks":[{"id":"team"}]});
        assert!(save(&actor, &first, old).is_ok());
        let member = Principal {
            owner: false,
            ..actor
        };
        assert!(save(&member, &first, record()).is_err());
    }
    #[test]
    fn a_new_ship_name_follows_the_rule_of_the_guide_and_an_old_one_stays_savable() {
        // F02: 2..32 characters after trim, letters, digits, space and hyphen, at least one letter or digit.
        let actor = owner();
        let ok = record();
        let long = "a".repeat(32);
        for good in [
            "Ki",
            "Киль",
            "Морской волк-2",
            "42",
            "Modelo 7",
            long.as_str(),
        ] {
            let mut next = ok.clone();
            next["name"] = json!(good);
            assert!(save(&actor, &ok, next).is_ok(), "{good}");
        }
        for bad in [
            "K",
            "Кит!",
            "--",
            "- -",
            " Kiel",
            "Kiel ",
            "Ки_ль",
            "<b>Keel</b>",
            "a\u{202e}b",
        ] {
            let mut next = ok.clone();
            next["name"] = json!(bad);
            assert!(save(&actor, &ok, next.clone()).is_err(), "{bad}");
            // The first save of a project is checked the same way.
            assert!(save(&actor, &Value::Null, next).is_err(), "first {bad}");
        }
        // A name saved before the rule is not changed by the save, so the goal stays editable.
        let mut legacy = ok.clone();
        legacy["name"] = json!("Old_ship!");
        let mut next = legacy.clone();
        next["title"] = json!("Next launch");
        assert!(save(&actor, &legacy, next).is_ok());
    }
}
