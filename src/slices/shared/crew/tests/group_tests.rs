use super::*;
use serde_json::json;

fn sub(id: &str, machine: &str, group: &str, more: Value) -> Value {
    let mut row = json!({"id": id, "name": "Claude", "provider": "Claude", "ownerId": "cap",
        "machineId": machine, "enabled": true});
    if !group.is_empty() {
        row["group"] = json!(group);
    }
    for (k, v) in more.as_object().unwrap() {
        row[k] = v.clone();
    }
    row
}

fn saved(old: &[Value], new: &[Value]) -> Vec<Value> {
    let mut value = json!({ "subscriptions": new });
    spread(&json!({ "subscriptions": old }), &mut value);
    value["subscriptions"].as_array().unwrap().clone()
}

#[test]
fn what_one_record_of_a_group_was_changed_to_goes_to_all() {
    let old = [
        sub("a", "m1", "g", json!({})),
        sub("b", "m2", "g", json!({})),
    ];
    let mut new = old.clone();
    new[1]["name"] = json!("Work");
    new[1]["cap"] = json!(70);
    new[1]["enabled"] = json!(false);
    for row in saved(&old, &new) {
        assert_eq!(
            (&row["name"], &row["cap"], &row["enabled"]),
            (&json!("Work"), &json!(70), &json!(false)),
            "{row}"
        );
    }
    // Taking the threshold off takes it off all.
    let both = saved(&old, &new);
    let mut off = both.clone();
    off[0].as_object_mut().unwrap().remove("cap");
    assert!(
        saved(&both, &off)
            .iter()
            .all(|row| row.get("cap").is_none())
    );
}

#[test]
fn a_record_that_joins_takes_what_the_subscription_has() {
    let old = [sub("a", "m1", "", json!({"cap": 60}))];
    // «+» gives the record there the group and adds one with it; the new one comes first in the list here.
    let new = [
        sub("b", "m2", "g", json!({"name": "New"})),
        sub("a", "m1", "g", json!({"cap": 60})),
    ];
    for row in saved(&old, &new) {
        assert_eq!(
            (&row["name"], &row["cap"]),
            (&json!("Claude"), &json!(60)),
            "{row}"
        );
    }
}

#[test]
fn another_owner_provider_or_no_group_is_left_alone() {
    let old = [sub("a", "m1", "g", json!({}))];
    let mut theirs = sub("b", "m2", "g", json!({}));
    theirs["ownerId"] = json!("liza");
    let mut codex = sub("c", "m2", "g", json!({}));
    codex["provider"] = json!("Codex");
    let alone = sub("d", "m2", "", json!({}));
    let mut changed = old[0].clone();
    changed["cap"] = json!(50);
    let new = [changed, theirs, codex, alone];
    assert_eq!(saved(&old, &new)[1..], new[1..]);
}

#[test]
fn the_reserve_is_the_one_on_the_same_computer_or_none() {
    let old = [
        sub("a1", "m1", "a", json!({})),
        sub("a2", "m2", "a", json!({})),
        sub("a3", "m3", "a", json!({})),
        sub("r1", "m1", "r", json!({})),
        sub("r2", "m2", "r", json!({})),
    ];
    let mut new = old.clone();
    new[1]["reserveId"] = json!("r2");
    let set = saved(&old, &new);
    let of = |rows: &[Value]| {
        rows[..3]
            .iter()
            .map(|r| r["reserveId"].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(of(&set), [json!("r1"), json!("r2"), Value::Null]);
    // A save that changes nothing keeps it, though the first record it looks at has none.
    let turned = [
        set[2].clone(),
        set[0].clone(),
        set[1].clone(),
        set[3].clone(),
        set[4].clone(),
    ];
    let kept = saved(&set, &turned);
    assert_eq!(of(&kept), [Value::Null, json!("r1"), json!("r2")]);
    // The reserve's record of one computer is removed: the others keep theirs.
    let left = [
        set[0].clone(),
        set[1].clone(),
        set[2].clone(),
        set[4].clone(),
    ];
    assert_eq!(
        of(&saved(&set, &left)),
        [Value::Null, json!("r2"), Value::Null]
    );
    // And the owner takes the reserve off.
    let mut off = set.clone();
    off[0].as_object_mut().unwrap().remove("reserveId");
    assert_eq!(
        of(&saved(&set, &off)),
        [Value::Null, Value::Null, Value::Null]
    );
}
