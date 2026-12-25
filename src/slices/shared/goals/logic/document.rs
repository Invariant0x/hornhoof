use super::api::SCHEMA;
use app_core::access::Principal;
use app_platform::documents::Change;
use serde_json::Value;
use std::collections::BTreeSet;

fn only(v: &Value, allowed: &[&str]) -> bool {
    v.as_object()
        .is_some_and(|o| o.keys().all(|key| allowed.contains(&key.as_str())))
}
fn limit(key: &str) -> usize {
    SCHEMA["limits"][key].as_u64().expect("board limit") as usize
}
fn text(v: &Value, key: &str) -> bool {
    let Some(s) = v.as_str() else { return false };
    if s.is_empty() || s != s.trim() || s.chars().count() > limit(key) {
        return false;
    }
    !s.chars().any(|c| {
        c.is_control()
            || matches!(c,'<'|'>'|'\u{60}'|'\u{061c}'|
          '\u{200b}'..='\u{200f}'| '\u{2028}'..='\u{202e}'|
          '\u{2066}'..='\u{2069}'| '\u{feff}')
    })
}
fn id(v: &Value) -> Option<&str> {
    v.as_str().filter(|id| {
        id.len() <= 32
            && id.starts_with(|c: char| c.is_ascii_lowercase())
            && id
                .bytes()
                .all(|c| matches!(c,b'a'..=b'z'|b'0'..=b'9'|b'_'|b'-'))
    })
}

fn board(v: &Value, has_goal: bool) -> bool {
    let Some(blocks) = v["blocks"]
        .as_array()
        .filter(|b| b.len() <= limit("blocks"))
    else {
        return false;
    };
    let Some(icon) = v["glyph"].as_str() else {
        return false;
    };
    if SCHEMA["glyphs"].get(icon).is_none() {
        return false;
    }
    if v["v"] == 1 {
        // Legacy layouts are inert. Readers only display explicitly accepted v2 blocks.
        return only(v, &["v", "label", "glyph", "blocks"])
            && text(&v["label"], "label")
            && blocks.iter().all(|entry| id(entry).is_some());
    }
    if v["v"] != 2 || !only(v, &["v", "label", "glyph", "primary", "blocks"]) {
        return false;
    }
    if blocks.is_empty() {
        return icon == "overview" && v["label"] == "" && v.get("primary").is_none();
    }
    if !has_goal || !text(&v["label"], "label") {
        return false;
    }
    let mut ids = BTreeSet::new();
    let mut primary = v.get("primary").is_none();
    for b in blocks {
        let (Some(key), Some(source), Some(kind)) =
            (id(&b["id"]), b["source"].as_str(), b["kind"].as_str())
        else {
            return false;
        };
        if !ids.insert(key)
            || !only(
                b,
                &[
                    "id",
                    "source",
                    "kind",
                    "title",
                    "description",
                    "caption",
                    "fact",
                ],
            )
            || !text(&b["title"], "title")
            || ["description", "caption"]
                .iter()
                .any(|k| b.get(*k).is_some_and(|s| !text(s, k)))
            || !SCHEMA["sources"][source]
                .as_array()
                .is_some_and(|list| list.iter().any(|value| value == kind))
        {
            return false;
        }
        if source == "fact" {
            if id(&b["fact"]).is_none() {
                return false;
            }
        } else if b.get("fact").is_some() {
            return false;
        }
        if v["primary"] == key && matches!(kind, "metric" | "progress") {
            primary = true
        }
    }
    primary
}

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
    let has_goal = value["title"] != "" && value["confirmed"] != false;
    if value.to_string().len() > 16_000 || !board(&value["board"], has_goal) {
        return Err("Check the summary settings");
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
        json!({"name":"Team","title":"Launch","board":{"v":2,"glyph":"flag","label":"Work","primary":"review","blocks":[
        {"id":"review","kind":"metric","source":"results","title":"Responses","description":"For review","caption":"Ready"},
        {"id":"team","kind":"group","source":"owners","title":"Team"}
        ]}})
    }
    #[test]
    fn accept_legacy_and_empty_boards_without_awards() {
        let actor = owner();
        let mut first = json!({"name":"Team","title":"","onboarded":false,"board":{"v":2,"glyph":"overview","label":"","blocks":[]}});
        let change = save(&actor, &Value::Null, first.clone()).unwrap();
        assert!(change.grants.is_empty());
        assert_eq!(change.cost, 0);
        first["board"] =
            json!({"v":1,"label":"Обзор","glyph":"overview","blocks":["active","done"]});
        assert!(save(&actor, &Value::Null, first.clone()).is_ok());
        assert!(save(&actor, &first, record()).is_ok());
        let member = Principal {
            owner: false,
            ..actor
        };
        assert!(save(&member, &first, record()).is_err());
    }
    #[test]
    fn reject_untrusted_data_duplicate_identifiers_unknown_sources_and_invalid_primary() {
        let actor = owner();
        let ok = record();
        for (target, replacement) in [
            ("/board/glyph", json!("code")),
            ("/board/primary", json!("team")),
            ("/board/primary", json!("missing")),
            ("/board/label", json!("   ")),
            ("/board/label", json!("<script>")),
            ("/board/label", json!("ъ".repeat(25))),
            ("/board/blocks/1/id", json!("review")),
            ("/board/blocks/0/source", json!("custom_api")),
            ("/board/blocks/0/kind", json!("progress")),
            ("/board/blocks/0/title", json!("A\u{202e}B")),
            ("/board/blocks/1", json!(["x", "group", "status", "Title"])),
        ] {
            let mut next = ok.clone();
            *next.pointer_mut(target).unwrap() = replacement;
            assert!(save(&actor, &ok, next).is_err(), "{target}");
        }
        let mut next = ok.clone();
        next["board"]["blocks"][0]["source"] = json!("fact");
        assert!(save(&actor, &ok, next.clone()).is_err());
        next["board"]["blocks"][0]["fact"] = json!("measure");
        assert!(save(&actor, &ok, next.clone()).is_ok());
        for key in ["value", "url", "onclick", "style"] {
            let mut forged = next.clone();
            forged["board"]["blocks"][0][key] = json!(99);
            assert!(save(&actor, &ok, forged).is_err());
        }
        next["confirmed"] = json!(false);
        assert!(save(&actor, &ok, next).is_err());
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
