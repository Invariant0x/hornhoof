use std::collections::{HashMap, HashSet};

use serde_json::{Value, json};

const EFFORTS: [&str; 4] = ["low", "medium", "high", "xhigh"];
const MAX: usize = 60;

pub(super) fn native_slug(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 80
        && s.starts_with(|c: char| c.is_ascii_alphanumeric())
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ':'))
}

fn ok_name(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 80 && !s.chars().any(char::is_control)
}

fn level(s: &str) -> Option<&'static str> {
    let l = s.trim().to_ascii_lowercase();
    EFFORTS.into_iter().find(|e| *e == l)
}

fn ordered(ls: &[&str]) -> Vec<&'static str> {
    EFFORTS.iter().copied().filter(|e| ls.contains(e)).collect()
}

fn add(
    out: &mut Vec<Value>,
    seen: &mut HashSet<String>,
    id: &str,
    name: &str,
    efforts: Vec<&str>,
    default: bool,
) {
    if out.len() >= MAX || !seen.insert(id.to_string()) {
        return;
    }
    let default = default && !out.iter().any(|o| o["default"] == true);
    out.push(json!({"id": id, "name": name, "efforts": efforts, "default": default}));
}

pub(super) fn codex(result: &Value) -> Vec<Value> {
    let (mut out, mut seen) = (Vec::new(), HashSet::new());
    for m in result["data"].as_array().into_iter().flatten() {
        if !matches!(m["hidden"], Value::Bool(false) | Value::Null) {
            continue;
        }
        let (Some(id), Some(name)) = (m["model"].as_str(), m["displayName"].as_str()) else {
            continue;
        };
        if !native_slug(id) || !ok_name(name) {
            continue;
        }
        let ls: Vec<&str> = m["supportedReasoningEfforts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|e| level(e["reasoningEffort"].as_str()?))
            .collect();
        add(
            &mut out,
            &mut seen,
            id,
            name,
            ordered(&ls),
            m["isDefault"] == true,
        );
    }
    out
}

fn row(line: &str) -> Option<(&str, &str)> {
    let line = line.trim_end();
    let end = line.find(char::is_whitespace)?;
    let (id, rest) = line.split_at(end);
    if !(rest.starts_with('\t') || rest.starts_with("  ")) {
        return None;
    }
    let name = rest.trim();
    (native_slug(id) && ok_name(name)).then_some((id, name))
}

fn split_level(name: &str) -> Option<(&str, &'static str)> {
    let body = name.strip_suffix(')')?;
    let i = body.rfind(" (")?;
    let model = &body[..i];
    if model.is_empty() || model.ends_with(char::is_whitespace) {
        return None;
    }
    Some((model, level(&body[i + 2..])?))
}

pub(super) fn antigravity(raw: &str) -> Vec<Value> {
    let mut seen_rows = HashSet::new();
    let rows: Vec<(&str, &str)> = raw
        .lines()
        .filter_map(row)
        .filter(|r| seen_rows.insert(*r))
        .collect();
    let mut groups: HashMap<&str, (String, Vec<&'static str>)> = HashMap::new();
    for (id, name) in &rows {
        if let Some((m, lv)) = split_level(name) {
            let base = id.strip_suffix(&format!("-{lv}")).unwrap_or("").to_string();
            let e = groups
                .entry(m)
                .or_insert_with(|| (base.clone(), Vec::new()));
            if e.0 != base {
                e.0.clear();
            }
            e.1.push(lv);
        }
    }
    let (mut out, mut seen) = (Vec::new(), HashSet::new());
    for (id, name) in rows {
        let g = split_level(name).and_then(|(m, _)| groups.get(m).map(|g| (m, g)));
        match g {
            Some((m, (gid, ls))) if native_slug(gid) && ordered(ls).len() > 1 => {
                add(&mut out, &mut seen, gid, m, ordered(ls), false)
            }
            _ => add(&mut out, &mut seen, id, name, vec![], false),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_rejects_hidden_unsafe_unsupported_and_duplicates() {
        let r = json!({"data": [
            {"model": "m1", "displayName": "M1", "isDefault": true,
             "supportedReasoningEfforts": [
                {"reasoningEffort": "xhigh"}, {"reasoningEffort": "none"},
                {"reasoningEffort": "low"}, {"reasoningEffort": "low"},
                {"reasoningEffort": "max"}]},
            {"model": "h", "displayName": "H", "hidden": true},
            {"model": "--x", "displayName": "X"},
            {"model": "a/b", "displayName": "AB"},
            {"model": "m1", "displayName": "Dup", "isDefault": true},
            {"model": "m2", "displayName": "M2\u{7}"}
        ]});
        assert_eq!(
            codex(&r),
            vec![json!({"id": "m1", "name": "M1", "efforts": ["low", "xhigh"], "default": true})]
        );
        assert!(codex(&json!({})).is_empty());
    }

    #[test]
    fn antigravity_groups_only_compatible_contract_levels() {
        let raw = "a-high  A (High)\na-low\tA (Low)\na-ultra  A (Ultra)\na-low\tA (Low)\n\
                   x-base  X (High)\ny-low  X (Low)\n../p  P\nbad name\n";
        assert_eq!(
            antigravity(raw),
            vec![
                json!({"id": "a", "name": "A", "efforts": ["low", "high"], "default": false}),
                json!({"id": "a-ultra", "name": "A (Ultra)", "efforts": [], "default": false}),
                json!({"id": "x-base", "name": "X (High)", "efforts": [], "default": false}),
                json!({"id": "y-low", "name": "X (Low)", "efforts": [], "default": false}),
            ]
        );
    }
}
