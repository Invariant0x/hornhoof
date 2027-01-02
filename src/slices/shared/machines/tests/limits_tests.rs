use super::told;
use serde_json::{Value, json};

#[test]
fn every_subscription_is_told_from_its_own_computer() {
    let crew = json!({ "subscriptions": [
        { "id": "a", "name": "Work", "provider": "claude", "profileId": "main" },
        { "id": "b", "name": "Far", "provider": "codex", "profileId": "p2", "machineId": "m1" },
        { "id": "c", "name": "Off", "provider": "codex", "profileId": "p3", "machineId": "m2" },
    ] });
    let said = told(&crew, |machine, profile| match (machine, profile) {
        ("local", "main") => Some(json!({ "available": true,
            "windows": [{ "percent": 30, "minutes": 300, "reset": 1_798_804_800 }] })),
        ("m1", "p2") => Some(json!({ "windows": [], "status": "no_usage", "spent": true })),
        _ => None,
    });
    let rows: Value = serde_json::from_str(said["done"].as_str().unwrap()).unwrap();
    assert_eq!(
        rows,
        json!([
            { "name": "Work", "provider": "claude", "limits": { "available": true,
              "windows": [{ "percent": 30, "minutes": 300, "reset": 1_798_804_800 }] } },
            { "name": "Far", "provider": "codex",
              "limits": { "windows": [], "status": "no_usage", "spent": true } },
            { "name": "Off", "provider": "codex", "status": "its computer does not answer" },
        ])
    );
}
