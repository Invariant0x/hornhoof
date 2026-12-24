//! F06: the broad profiles of the crew (contract/profile-catalog.json, one file for the client and the server).
//! An agent holds catalog ids, each once; the team's coordination only on the first officer. Each chosen profile puts
//! one short instruction into the prompt: its name, the captain's instruction and acceptance (profiles.ts mirrors it).
//! Holding a profile grants no right: the officer's rights come from its role, not from this list.

use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

const CATALOG: &str = include_str!("../contract/profile-catalog.json");
/// The first officer: the only member that may hold the team's coordination.
const OFFICER_ID: &str = "mira";

struct Profile {
    officer_only: bool,
    /// The short instruction per language: 0 = en, 1 = ru, 2 = pt-BR.
    text: [String; 3],
}

fn catalog() -> &'static HashMap<String, Profile> {
    static CELL: OnceLock<HashMap<String, Profile>> = OnceLock::new();
    CELL.get_or_init(|| {
        let rows: Vec<Value> = serde_json::from_str(CATALOG).unwrap_or_default();
        let short = |row: &Value, lang: &str| {
            [0, 2, 3]
                .iter()
                .filter_map(|&i| {
                    row[lang][i]
                        .as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        rows.iter()
            .filter_map(|row| {
                let profile = Profile {
                    officer_only: row["officerOnly"].as_bool().unwrap_or(false),
                    text: [short(row, "en"), short(row, "ru"), short(row, "pt-BR")],
                };
                Some((row["id"].as_str()?.to_owned(), profile))
            })
            .collect()
    })
}

/// The member's profiles as saved: catalog ids, each once, the coordination only on the first officer, none on a person;
/// `skillsetFrom`, when present, is a known earlier version.
pub(crate) fn check(member: &Value) -> Result<(), &'static str> {
    // The version before the client's profiles migration (0 = none), kept only to undo it.
    if member
        .get("skillsetFrom")
        .is_some_and(|v| v.as_u64().is_none_or(|n| n > 2))
    {
        return Err("Неверная версия набора навыков до миграции");
    }
    let Some(list) = member.get("profiles").filter(|v| !v.is_null()) else {
        return Ok(());
    };
    let ids = list
        .as_array()
        .filter(|rows| rows.len() <= catalog().len())
        .ok_or("Профили агента — список из каталога")?;
    if !ids.is_empty() && member["kind"] != "agent" {
        return Err("Профиль бывает только у агента");
    }
    let mut seen = HashSet::new();
    for id in ids {
        let id = id.as_str().ok_or("Неизвестный профиль")?;
        let profile = catalog().get(id).ok_or("Неизвестный профиль")?;
        if !seen.insert(id) {
            return Err("Профиль выбран несколько раз");
        }
        if profile.officer_only && member["id"] != OFFICER_ID {
            return Err("Координация команды — только у старпома");
        }
    }
    Ok(())
}

/// The chosen profiles' short instructions in the language `li`, once each; an unknown id adds nothing.
pub(crate) fn short_instructions(member: &Value, li: usize) -> Vec<&'static str> {
    let mut seen = HashSet::new();
    member
        .get("profiles")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|id| seen.insert(*id))
        .filter_map(|id| catalog().get(id))
        .map(|profile| profile.text[li.min(2)].as_str())
        .filter(|text| !text.is_empty())
        .collect()
}
