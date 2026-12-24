use std::collections::BTreeMap;

use chrono::DateTime;
use serde_json::{Value, json};

type Best = BTreeMap<i64, (f64, i64)>;

fn minutes(key: &str) -> Option<i64> {
    match key {
        "5h" | "five_hour" => Some(300),
        "1d" | "24h" | "daily" => Some(1440),
        "7d" | "weekly" | "seven_day" => Some(10080),
        "month" | "monthly" => Some(43200),
        _ => None,
    }
}

fn reset_of(b: &Value) -> i64 {
    b["reset_time"]
        .as_str()
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map_or(0, |t| t.timestamp())
        .max(0)
}

fn bucket(b: &Value) -> Option<(i64, f64, i64)> {
    let m = minutes(b["window"].as_str()?)?;
    let reset = reset_of(b);
    if b["disabled"].as_bool().unwrap_or(false) {
        return (reset > 0).then_some((m, 1.0, reset));
    }
    let rem = b["remaining_fraction"].as_f64().filter(|r| r.is_finite())?;
    Some((m, (1.0 - rem).clamp(0.0, 1.0), reset))
}

fn merge(dst: &mut Best, m: i64, used: f64, reset: i64) {
    let better = match dst.get(&m) {
        None => true,
        Some(&(u, r)) => used > u || (used == u && reset > r),
    };
    if better {
        dst.insert(m, (used, reset));
    }
}

fn render(b: &Best) -> Vec<Value> {
    b.iter()
        .map(|(m, (used, reset))| {
            let percent = (used * 100.0 * 1e4).round() / 1e4;
            let reset = (*reset > 0).then_some(*reset);
            json!({"minutes": m, "percent": percent, "reset": reset})
        })
        .collect()
}

fn group_name(v: &Value) -> String {
    v.as_str().unwrap_or("").trim().chars().take(64).collect()
}

pub(super) fn usage(raw: &[u8]) -> Option<Value> {
    let v: Value = serde_json::from_slice(raw).ok()?;
    if v["status"] != "SUCCESS" || v["command"]["name"] != "usage" {
        return None;
    }
    let groups = v["command"]["data"]["groups"].as_array()?;
    let mut best = Best::new();
    let mut all_named = !groups.is_empty();
    let mut out: Vec<Value> = Vec::new();
    for g in groups {
        let name = group_name(&g["name"]);
        if name.is_empty() {
            all_named = false;
        }
        let mut gb = Best::new();
        for b in g["buckets"].as_array().into_iter().flatten() {
            if let Some((m, used, reset)) = bucket(b) {
                merge(&mut gb, m, used, reset);
                merge(&mut best, m, used, reset);
            }
        }
        if !gb.is_empty() {
            out.push(json!({"name": name, "windows": render(&gb)}));
        }
    }
    if best.is_empty() {
        return None;
    }
    let mut res = json!({"available": true, "windows": render(&best)});
    if all_named && out.len() > 1 && out.len() <= 8 {
        res["groups"] = Value::Array(out);
    }
    Some(res)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wrap(groups: &str) -> Vec<u8> {
        format!(
            r#"{{"status":"SUCCESS","command":{{"name":"usage","data":{{"groups":[{groups}]}}}}}}"#
        )
        .into_bytes()
    }

    #[test]
    fn disabled_bucket_with_reset_is_full_and_without_reset_skipped() {
        let raw = wrap(
            r#"{"buckets":[{"window":"7d","disabled":true,"reset_time":"2028-01-01T00:00:00Z"},{"window":"5h","disabled":true}]}"#,
        );
        let v = usage(&raw).unwrap();
        let w = v["windows"].as_array().unwrap();
        assert_eq!(w.len(), 1);
        assert_eq!(w[0]["minutes"], 10080);
        assert_eq!(w[0]["percent"], 100.0);
        assert_eq!(w[0]["reset"], 1830297600);
        assert!(v.get("groups").is_none());
    }

    #[test]
    fn zero_usage_is_valid() {
        let raw = wrap(r#"{"buckets":[{"window":"5h","remaining_fraction":1.0}]}"#);
        let v = usage(&raw).unwrap();
        assert_eq!(v["available"], true);
        assert_eq!(v["windows"][0]["minutes"], 300);
        assert_eq!(v["windows"][0]["percent"], 0.0);
        assert!(v["windows"][0]["reset"].is_null());
    }

    #[test]
    fn clamps_and_maps_window_names() {
        let raw = wrap(
            r#"{"buckets":[{"window":"daily","remaining_fraction":-3},{"window":"monthly","remaining_fraction":2},{"window":"x","remaining_fraction":0.5},{"window":"1d"}]}"#,
        );
        let v = usage(&raw).unwrap();
        let w = v["windows"].as_array().unwrap();
        assert_eq!(w.len(), 2);
        assert_eq!(w[0]["minutes"], 1440);
        assert_eq!(w[0]["percent"], 100.0);
        assert_eq!(w[1]["minutes"], 43200);
        assert_eq!(w[1]["percent"], 0.0);
    }

    #[test]
    fn multiple_named_groups_merge_by_most_exhausted() {
        let raw = wrap(
            r#"{"name":" A ","buckets":[{"window":"5h","remaining_fraction":0.8}]},{"name":"B","buckets":[{"window":"5h","remaining_fraction":0.25,"reset_time":"2030-01-01T00:00:00Z"}]}"#,
        );
        let v = usage(&raw).unwrap();
        assert_eq!(v["windows"][0]["percent"], 75.0);
        let g = v["groups"].as_array().unwrap();
        assert_eq!(g.len(), 2);
        assert_eq!(g[0]["name"], "A");
        assert_eq!(g[0]["windows"][0]["percent"], 20.0);
        assert_eq!(g[1]["name"], "B");
    }

    #[test]
    fn unnamed_group_or_single_group_hides_groups() {
        let raw = wrap(
            r#"{"name":"A","buckets":[{"window":"5h","remaining_fraction":0.5}]},{"name":"","buckets":[{"window":"1d","remaining_fraction":0.5}]}"#,
        );
        assert!(usage(&raw).unwrap().get("groups").is_none());
        let one = wrap(r#"{"name":"A","buckets":[{"window":"5h","remaining_fraction":0.5}]}"#);
        assert!(usage(&one).unwrap().get("groups").is_none());
    }

    #[test]
    fn more_than_eight_groups_hidden_and_name_truncated() {
        let g: Vec<String> = (0..9)
            .map(|i| {
                format!(
                    r#"{{"name":"g{i}","buckets":[{{"window":"5h","remaining_fraction":0.5}}]}}"#
                )
            })
            .collect();
        let v = usage(&wrap(&g.join(","))).unwrap();
        assert!(v.get("groups").is_none());
        let long = "я".repeat(100);
        let raw = wrap(&format!(
            r#"{{"name":"{long}","buckets":[{{"window":"5h","remaining_fraction":0.5}}]}},{{"name":"B","buckets":[{{"window":"1d","remaining_fraction":0.5}}]}}"#
        ));
        let v = usage(&raw).unwrap();
        assert_eq!(v["groups"][0]["name"].as_str().unwrap().chars().count(), 64);
    }

    #[test]
    fn rejects_invalid_envelopes() {
        assert!(usage(b"not json").is_none());
        assert!(
            usage(br#"{"status":"ERROR","command":{"name":"usage","data":{"groups":[]}}}"#)
                .is_none()
        );
        assert!(
            usage(br#"{"status":"SUCCESS","command":{"name":"other","data":{"groups":[]}}}"#)
                .is_none()
        );
        assert!(usage(br#"{"status":"SUCCESS","command":{"name":"usage"}}"#).is_none());
        assert!(usage(&wrap("")).is_none());
        assert!(usage(&wrap(r#"{"buckets":[{"window":"5h"}]}"#)).is_none());
    }

    #[test]
    fn output_has_no_raw_or_secret_fields() {
        let raw = wrap(
            r#"{"name":"A","token":"sk-secret","buckets":[{"window":"5h","remaining_fraction":0.5,"api_key":"sk-secret"}]}"#,
        );
        let s = usage(&raw).unwrap().to_string();
        assert!(!s.contains("sk-secret"));
        assert!(!s.contains("token"));
    }
}
