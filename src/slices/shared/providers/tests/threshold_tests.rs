//! F45: the project's threshold of a subscription, over figures given to it.
use super::*;
use serde_json::{Value, json};

fn window(percent: f64, reset: Value) -> Value {
    json!({"minutes": 300, "percent": percent, "reset": reset})
}

/// What `reached` says of a subscription with these windows.
fn told_of(cap: u64, windows: Value) -> Option<Option<i64>> {
    reached(&json!({"windows": windows}), false, cap)
}

#[test]
fn work_is_held_at_the_cap_and_by_default_at_the_whole_subscription() {
    let reset = now() + 3600;
    let at = |percent| json!([window(percent, json!(reset))]);
    assert_eq!(told_of(50, at(49.0)), None);
    assert_eq!(told_of(50, at(50.0)), Some(Some(reset)));
    assert_eq!(told_of(50, at(51.0)), Some(Some(reset)));
    assert_eq!(told_of(100, at(99.0)), None);
    assert_eq!(told_of(100, at(100.0)), Some(Some(reset)));
    // A window that has begun anew holds nothing, and one that does not tell its end holds without a time.
    assert_eq!(told_of(50, json!([window(60.0, json!(1))])), None);
    assert_eq!(
        told_of(50, json!([window(60.0, Value::Null)])),
        Some(None)
    );
}

#[test]
fn it_is_free_again_when_the_last_full_window_ends() {
    let (soon, later) = (now() + 60, now() + 3600);
    let windows =
        |short: f64, long: f64| json!([window(short, json!(soon)), window(long, json!(later))]);
    assert_eq!(told_of(80, windows(90.0, 10.0)), Some(Some(soon)));
    assert_eq!(told_of(80, windows(90.0, 80.0)), Some(Some(later)));
}

#[test]
fn unknown_usage_holds_nothing() {
    assert_eq!(reached(&json!({}), false, 1), None);
}

// The web reads the same file for its own copy of the rule.
#[test]
fn every_shared_case_tells_the_percent_used() {
    let file: Value = serde_json::from_str(include_str!("threshold_cases.json")).unwrap();
    let now = file["now"].as_i64().unwrap();
    for case in file["cases"].as_array().unwrap() {
        let antigravity = case["antigravity"] == true;
        assert_eq!(
            used(&case["figures"], antigravity, now),
            case["used"].as_f64(),
            "{}",
            case["name"]
        );
    }
}

#[test]
fn another_computers_figures_come_to_a_percent_by_the_same_rule_and_unknown_to_none() {
    let told = judged(
        &json!({"windows": [{"percent": 81}, {"percent": 44}]}),
        "Claude",
    );
    assert_eq!(told["percent"], 81.0);
    assert_eq!(told["figures"], true);
    assert_eq!(
        (&told["error"], &told["code"]),
        (&json!(REACHED), &json!(REACHED_CODE))
    );
    assert_eq!(judged(&json!({}), "Grok")["figures"], true);
    assert_eq!(judged(&json!({}), "GLM")["figures"], true);
    assert!(tells_usage("grok") && tells_usage("glm") && !tells_usage("kimi"));
    let unknown = judged(&json!({"available": false}), "OpenRouter");
    assert_eq!(unknown["percent"], Value::Null);
    assert_eq!(unknown["figures"], false);
}
