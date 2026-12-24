//! F45: the project's threshold of a subscription. No CLI and no waiting: the figures are stand-ins put
//! into the cache, and the profiles are not connected, so nothing is read behind a turn.
use super::*;
use serde_json::{Value, json};

fn window(percent: f64, reset: Value) -> Value {
    json!({"minutes": 300, "percent": percent, "reset": reset})
}

fn target(id: &str) -> Target {
    Target {
        id: id.to_owned(),
        kind: "claude".into(),
        home: Default::default(),
    }
}

/// Whether a turn is held for a subscription with `cap` once `percent` of it is used.
async fn held(cap: Value, percent: f64) -> bool {
    held_until(cap, percent, json!(now() + 3600)).await
}

async fn held_until(cap: Value, percent: f64, reset: Value) -> bool {
    let limits = Arc::new(LimitsCache::default());
    let figures = json!({"available": true, "windows": [window(percent, reset)]});
    limits.read("p1", || async { figures }).await;
    let mut sub = json!({"id": "s1", "machineId": "local", "profileId": "p1"});
    if !cap.is_null() {
        sub["cap"] = cap;
    }
    let crew = json!({"subscriptions": [sub]});
    holds(Some(&crew), &limits, &target("p1"))
}

#[tokio::test]
async fn a_turn_is_held_at_the_cap_and_by_default_at_the_whole_subscription() {
    assert!(!held(json!(50), 49.0).await);
    assert!(held(json!(50), 50.0).await);
    assert!(held(json!(50), 51.0).await);
    assert!(!held(Value::Null, 99.0).await);
    assert!(held(Value::Null, 100.0).await);
    assert!(held_until(json!(50), 60.0, Value::Null).await);
    assert!(!held_until(json!(50), 60.0, json!(1)).await);
}

#[tokio::test]
async fn unknown_usage_and_an_unknown_subscription_hold_nothing() {
    let limits = Arc::new(LimitsCache::default());
    let crew =
        json!({"subscriptions": [{"id": "s1", "machineId": "local", "profileId": "p1", "cap": 1}]});
    assert!(!holds(Some(&crew), &limits, &target("p1")));
    let figures = json!({"available": true, "windows": [window(90.0, json!(now() + 3600))]});
    limits.read("p2", || async { figures }).await;
    assert!(!holds(Some(&crew), &limits, &target("p2")));
    assert!(!holds(None, &limits, &target("p2")));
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

/// F45: a refusal by limit holds the profile until its reset, with no subscription and no figures at all.
#[tokio::test]
async fn a_profile_the_limit_refused_is_held_until_its_reset() {
    let limits = Arc::new(LimitsCache::default());
    let target = target("spent");
    limits.used_up(&target.id, now() + 60);
    assert!(holds(None, &limits, &target));
    assert_eq!(entry(&limits, &target)["percent"], 100.0);
    assert_eq!(told(&limits, "spent", json!({}))["spent"], true);
    limits.used_up(&target.id, now() - 1);
    assert!(!holds(None, &limits, &target));
    limits.used_up(&target.id, now() + 60);
    limits.forget(&target.id);
    assert!(!holds(None, &limits, &target));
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
    let unknown = judged(&json!({"available": false}), "OpenRouter");
    assert_eq!(unknown["percent"], Value::Null);
    assert_eq!(unknown["figures"], false);
}
