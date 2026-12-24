//! A bounded JSON grammar for a single local model request. No refs, regexes, or URLs.
use serde_json::{Map, Value};
const MAX_DEPTH: usize = 8;
const MAX_NODES: usize = 64;
const MAX_PROPS: usize = 12;
const MAX_ITEMS: u64 = 4;
const MAX_STR: u64 = 360;
const MAX_OUTPUT_CHARS: u64 = 4096;
const MAX_SCHEMA_BYTES: usize = 8192;
pub(super) fn valid_schema(v: &Value) -> bool {
    fn only(m: &Map<String, Value>, allowed: &[&str], needed: &[&str]) -> bool {
        m.keys().all(|k| allowed.contains(&k.as_str())) && needed.iter().all(|k| m.contains_key(*k))
    }
    fn bounded(m: &Map<String, Value>, key: &str, max: u64) -> Option<u64> {
        m.get(key)?.as_u64().filter(|n| *n <= max)
    }
    fn name_ok(k: &str) -> bool {
        (1..=64).contains(&k.len()) && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    }
    fn walk(v: &Value, depth: usize, nodes: &mut usize) -> Option<u64> {
        *nodes += 1;
        if depth > MAX_DEPTH || *nodes > MAX_NODES {
            return None;
        }
        let m = v.as_object()?;
        let size = match m.get("type")?.as_str()? {
            "string" => {
                if !only(
                    m,
                    &["type", "minLength", "maxLength"],
                    &["type", "maxLength"],
                ) {
                    return None;
                }
                let max = bounded(m, "maxLength", MAX_STR)?;
                if m.contains_key("minLength") {
                    bounded(m, "minLength", max)?;
                }
                max + 2
            }
            "array" => {
                if !only(
                    m,
                    &["type", "items", "minItems", "maxItems"],
                    &["type", "items", "maxItems"],
                ) {
                    return None;
                }
                let max = bounded(m, "maxItems", MAX_ITEMS)?;
                if m.contains_key("minItems") {
                    bounded(m, "minItems", max)?;
                }
                let item = walk(m.get("items")?, depth + 1, nodes)?;
                2 + max * (item + 1)
            }
            "object" => {
                let all = ["type", "properties", "required", "additionalProperties"];
                if !only(m, &all, &all) || m.get("additionalProperties")? != &Value::Bool(false) {
                    return None;
                }
                let props = m.get("properties")?.as_object()?;
                let req = m.get("required")?.as_array()?;
                if props.is_empty() || props.len() > MAX_PROPS || req.len() != props.len() {
                    return None;
                }
                let mut total = 2u64;
                for (k, child) in props {
                    if !name_ok(k) || !req.iter().any(|r| r.as_str() == Some(k.as_str())) {
                        return None;
                    }
                    total += k.len() as u64 + 4 + walk(child, depth + 1, nodes)?;
                }
                total
            }
            _ => return None,
        };
        (size <= MAX_OUTPUT_CHARS).then_some(size)
    }
    v.get("type").and_then(Value::as_str) == Some("object")
        && walk(v, 1, &mut 0).is_some()
        && serde_json::to_vec(v).is_ok_and(|b| b.len() <= MAX_SCHEMA_BYTES)
}
