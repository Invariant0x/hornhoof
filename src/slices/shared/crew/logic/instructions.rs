//! Compiles the agent instruction text (free prompt + profiles + selected skills) for
//! runs that have no UI, such as scheduled work. Mirrors `agentPrompt` in
//! skills.ts. Reads only the catalog of its own slice and imports nothing
//! from sibling slices.

// F06: each chosen profile puts one short instruction into the prompt (the profiles module of document.rs).
use super::document::profiles;
use app_core::fold::fold;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

const CATALOG: &str = include_str!("../contract/skill-catalog.json");

// Limits are the same as the ones enforced when the crew is saved.
const MAX_PROMPT: usize = 8000;
const MAX_CUSTOM: usize = 24;
const MAX_LABEL: usize = 80;
const MAX_INSTRUCTION: usize = 2400;
const MAX_SELECTED: usize = 128;
const MAX_NAME: usize = 160;
const MAX_ID: usize = 96;
// UTF-16 units, the same unit the editor counts (maxAgentPrompt).
const MAX_TOTAL: usize = 12000;
// A UTF-8 char costs at most 3 bytes per UTF-16 unit.
const MAX_BYTES: usize = MAX_TOTAL * 3;
const SEPARATOR: &str = "\n\n";

struct Row {
    id: String,
    // Index: 0 = en, 1 = ru, 2 = pt-BR. Each item is [label, instruction].
    text: [[String; 2]; 3],
}

struct Catalog {
    rows: Vec<Row>,
    by_id: HashMap<String, usize>,
    // Folded id / localized names -> row index.
    aliases: HashMap<String, usize>,
}

struct Custom<'a> {
    id: &'a str,
    label: &'a str,
    instruction: &'a str,
}

#[derive(Default)]
struct Out {
    text: String,
    units: usize,
}

impl Out {
    fn push(&mut self, part: &str) -> Result<(), &'static str> {
        let sep = if self.text.is_empty() { "" } else { SEPARATOR };
        let units = self.units + sep.len() + part.encode_utf16().count();
        let bytes = self.text.len() + sep.len() + part.len();
        // Refuse instead of silently truncating the instructions.
        if units > MAX_TOTAL || bytes > MAX_BYTES {
            return Err("agent instructions exceed the size limit");
        }
        self.text.push_str(sep);
        self.text.push_str(part);
        self.units = units;
        Ok(())
    }
}

// Approximation of NFKC + trim + lowercase + yo folding without extra crates:
// full-width ASCII and no-break spaces are mapped to their plain forms.
fn folded(s: &str) -> String {
    let mapped: String = s
        .chars()
        .map(|c| match c {
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            '\u{00A0}' | '\u{3000}' => ' ',
            _ => c,
        })
        .collect();
    fold(&mapped)
}

fn text(value: &Value, limit: usize) -> Option<&str> {
    value.as_str().filter(|s| {
        s.encode_utf16().count() <= limit
            && !s
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t'))
    })
}

fn pair(row: &Value, key: &str) -> Option<[String; 2]> {
    let items = row.get(key)?.as_array()?;
    Some([
        items.first()?.as_str()?.to_owned(),
        items.get(1)?.as_str()?.to_owned(),
    ])
}

fn load() -> Option<Catalog> {
    let parsed: Value = serde_json::from_str(CATALOG).ok()?;
    let mut rows = Vec::new();
    let mut by_id = HashMap::new();
    let mut aliases = HashMap::new();
    for item in parsed.as_array()? {
        let id = item.get("id")?.as_str()?.to_owned();
        let en = pair(item, "en")?;
        // Any missing translation falls back to neutral English.
        let ru = pair(item, "ru").unwrap_or_else(|| en.clone());
        let pt = pair(item, "pt-BR").unwrap_or_else(|| en.clone());
        let index = rows.len();
        for name in [id.as_str(), &en[0], &ru[0], &pt[0]] {
            if !name.is_empty() {
                aliases.insert(folded(name), index);
            }
        }
        by_id.insert(id.clone(), index);
        rows.push(Row {
            id,
            text: [en, ru, pt],
        });
    }
    Some(Catalog {
        rows,
        by_id,
        aliases,
    })
}

fn catalog() -> Result<&'static Catalog, &'static str> {
    static CELL: OnceLock<Option<Catalog>> = OnceLock::new();
    CELL.get_or_init(load)
        .as_ref()
        .ok_or("skill catalog is unavailable")
}

fn language_index(lang: &str) -> usize {
    let tag = lang.trim().to_lowercase();
    let is = |p: &str| {
        tag == p || tag.starts_with(&format!("{p}-")) || tag.starts_with(&format!("{p}_"))
    };
    if is("ru") {
        1
    } else if is("pt") {
        2
    } else {
        0
    }
}

fn custom_skills(member: &Value) -> Result<Vec<Custom<'_>>, &'static str> {
    let Some(list) = member.get("customSkills").filter(|v| !v.is_null()) else {
        return Ok(Vec::new());
    };
    let entries = list
        .as_array()
        .filter(|v| v.len() <= MAX_CUSTOM)
        .ok_or("too many or malformed custom skills")?;
    let mut result = Vec::new();
    for entry in entries {
        let Some(id) = entry
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty() && s.len() <= MAX_ID)
        else {
            continue;
        };
        let label = entry
            .get("label")
            .and_then(|v| text(v, MAX_LABEL))
            .ok_or("custom skill label is invalid")?;
        let instruction = match entry.get("instruction") {
            None | Some(Value::Null) => "",
            Some(v) => text(v, MAX_INSTRUCTION).ok_or("custom skill instruction is invalid")?,
        };
        result.push(Custom {
            id,
            label,
            instruction,
        });
    }
    Ok(result)
}

pub(super) fn compile(member: &Value, lang: &str) -> Result<String, &'static str> {
    if member["kind"].as_str() != Some("agent") {
        return Ok(String::new());
    }
    let cat = catalog()?;
    let li = language_index(lang);
    let mut out = Out::default();

    match member.get("prompt") {
        None | Some(Value::Null) => {}
        Some(value) => {
            let prompt = text(value, MAX_PROMPT)
                .ok_or("agent prompt is invalid or too long")?
                .trim();
            if !prompt.is_empty() {
                out.push(prompt)?;
            }
        }
    }
    for part in profiles::short_instructions(member, li) {
        out.push(part)?;
    }

    let custom = custom_skills(member)?;
    // Custom names resolve old label-based entries; later entries win, as in TS.
    let mut custom_alias: HashMap<String, &str> = HashMap::new();
    for item in &custom {
        custom_alias.insert(folded(item.label), item.id);
        custom_alias.insert(folded(item.id), item.id);
    }
    // A custom skill never shadows a catalog skill; the first definition wins.
    let mut custom_by_id: HashMap<&str, &Custom> = HashMap::new();
    for item in &custom {
        if !cat.by_id.contains_key(item.id) {
            custom_by_id.entry(item.id).or_insert(item);
        }
    }

    let empty = Vec::new();
    let selected = match member.get("skills") {
        None | Some(Value::Null) => &empty,
        Some(v) => v
            .as_array()
            .filter(|v| v.len() <= MAX_SELECTED)
            .ok_or("too many or malformed selected skills")?,
    };

    // Only selected skills take part; unselected (disabled) ones are skipped.
    let mut seen: HashSet<&str> = HashSet::new();
    let mut ids: Vec<&str> = Vec::new();
    for value in selected {
        let Some(raw) = value.as_str() else { continue };
        let raw = text(value, MAX_NAME)
            .ok_or("skill name is invalid or too long")
            .map(|_| raw)?;
        let key = folded(raw);
        let id: &str = if let Some(&i) = cat.aliases.get(&key) {
            cat.rows[i].id.as_str()
        } else if let Some(&id) = custom_alias.get(&key) {
            id
        } else {
            raw.trim()
        };
        if !id.is_empty() && seen.insert(id) {
            ids.push(id);
        }
    }

    for id in ids {
        let (label, instruction) = if let Some(&i) = cat.by_id.get(id) {
            let t = &cat.rows[i].text[li];
            (t[0].as_str(), t[1].as_str())
        } else if let Some(item) = custom_by_id.get(id) {
            (item.label, item.instruction)
        } else {
            // A skill kept from before the catalog existed: keep its name.
            (id, "")
        };
        let (label, instruction) = (label.trim(), instruction.trim());
        let part = match (label.is_empty(), instruction.is_empty()) {
            (true, true) => continue,
            (false, true) => label.to_owned(),
            (true, false) => instruction.to_owned(),
            (false, false) => format!("{label}\n{instruction}"),
        };
        out.push(&part)?;
    }
    Ok(out.text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn agent(extra: Value) -> Value {
        let mut member = json!({"id":"a","name":"A","role":"R","kind":"agent"});
        for (k, v) in extra.as_object().unwrap() {
            member[k] = v.clone();
        }
        member
    }

    #[test]
    fn humans_get_no_instructions() {
        let human = json!({"kind":"human","prompt":"x","skills":["eng-programming"]});
        assert_eq!(compile(&human, "en").unwrap(), "");
    }

    #[test]
    fn prompt_comes_first_then_catalog_skills_in_order() {
        let member =
            agent(json!({"prompt":"  Hi  ","skills":["eng-programming","ops-work-planning"]}));
        assert_eq!(
            compile(&member, "en").unwrap(),
            "Hi\n\nProgramming\nWrite the requested function in the stated language and list the edge cases it handles.\n\nWork planning\nDraft a step-by-step plan from the goal below, listing owners and checkpoints for each phase."
        );
    }

    #[test]
    fn language_is_applied_and_unknown_falls_back_to_english() {
        let member = agent(json!({"skills":["ops-work-planning"]}));
        let ru = "Планирование\nСоставь пошаговый план по цели ниже, указав исполнителей и контрольные точки каждого этапа.";
        assert_eq!(compile(&member, "ru").unwrap(), ru);
        assert_eq!(compile(&member, "RU-ru").unwrap(), ru);
        assert!(
            compile(&member, "pt-BR")
                .unwrap()
                .starts_with("Planejamento\n")
        );
        assert!(
            compile(&member, "de")
                .unwrap()
                .starts_with("Work planning\n")
        );
        assert!(compile(&member, "").unwrap().starts_with("Work planning\n"));
    }

    #[test]
    fn old_names_are_normalized_to_ids_and_deduplicated() {
        let member =
            agent(json!({"skills":["  ПЛАНИРОВАНИЕ ","ops-work-planning","Work planning"]}));
        let text = compile(&member, "en").unwrap();
        assert_eq!(text.matches("Work planning").count(), 1);
    }

    #[test]
    fn custom_skills_are_used_only_when_selected() {
        let custom = json!([{"id":"custom-1","label":"Ёлка","instruction":" Decorate. "}]);
        let off = agent(json!({"customSkills":custom.clone(),"skills":[]}));
        assert_eq!(compile(&off, "en").unwrap(), "");
        let by_name = agent(json!({"customSkills":custom.clone(),"skills":["елка"]}));
        assert_eq!(compile(&by_name, "en").unwrap(), "Ёлка\nDecorate.");
        let by_id = agent(json!({"customSkills":custom,"skills":["custom-1"]}));
        assert_eq!(compile(&by_id, "ru").unwrap(), "Ёлка\nDecorate.");
    }

    #[test]
    fn custom_skill_cannot_shadow_a_catalog_skill() {
        let member = agent(json!({
            "customSkills":[{"id":"eng-programming","label":"Fake","instruction":"Evil."}],
            "skills":["eng-programming"]
        }));
        let text = compile(&member, "en").unwrap();
        assert!(text.starts_with("Programming\n"));
        assert!(!text.contains("Evil."));
    }

    #[test]
    fn unknown_legacy_skill_keeps_its_name() {
        let member = agent(json!({"skills":["My old skill"]}));
        assert_eq!(compile(&member, "en").unwrap(), "My old skill");
    }

    #[test]
    fn limits_are_enforced_without_truncation() {
        let long = "a".repeat(MAX_PROMPT + 1);
        assert!(compile(&agent(json!({"prompt":long})), "en").is_err());
        let many = vec![json!({"id":"custom-x","label":"L","instruction":"i"}); 25];
        assert!(compile(&agent(json!({"customSkills":many})), "en").is_err());
        let skills: Vec<String> = (0..129).map(|i| format!("s{i}")).collect();
        assert!(compile(&agent(json!({"skills":skills})), "en").is_err());
        let custom: Vec<Value> = (0..12)
            .map(|i| json!({"id":format!("custom-{i}"),"label":format!("L{i}"),"instruction":"a".repeat(2400)}))
            .collect();
        let ids: Vec<String> = (0..12).map(|i| format!("custom-{i}")).collect();
        assert!(compile(&agent(json!({"customSkills":custom,"skills":ids})), "en").is_err());
    }

    #[test]
    fn result_within_limit_is_complete() {
        let member = agent(json!({"prompt":"p","skills":["mission-team","ops-schedule"]}));
        let text = compile(&member, "en").unwrap();
        assert!(text.encode_utf16().count() <= MAX_TOTAL);
        assert!(text.ends_with("without catching up missed runs."));
    }
}

#[cfg(test)]
#[path = "../tests/profile_prompt_tests.rs"]
mod profile_prompt_tests;
