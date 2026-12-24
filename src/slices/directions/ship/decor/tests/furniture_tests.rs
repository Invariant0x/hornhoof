use super::*;

fn group(by: Option<&str>) -> Value {
    let mut v = json!({"code": 2, "room": 1, "x": 5.2, "y": -3.0, "turn": 0});
    if let Some(by) = by {
        v["by"] = by.into();
    }
    v
}

fn rooms(ids: &[u8]) -> BTreeSet<u8> {
    ids.iter().copied().collect()
}

#[test]
fn crew_edits_never_touch_a_captain_group() {
    let to = group(Some("m0"));
    let captain =
        json!({"rooms": [1], "items": [{"code": 2, "room": 1, "x": 4.0, "y": -2.0, "turn": 0}]});
    assert!(crew_move(&captain, &rooms(&[1]), 2, &to).is_none());
    let empty = json!({"rooms": [1], "items": []});
    let added = crew_move(&empty, &rooms(&[1]), 2, &to).unwrap();
    assert_eq!(added["items"][0]["by"], "m0");
    let own = json!({"rooms": [1], "items": [group(Some("m1"))]});
    assert_eq!(
        crew_move(&own, &rooms(&[1]), 2, &to).unwrap()["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert!(crew_move(&json!("junk"), &rooms(&[1]), 2, &to).is_none());
}

#[test]
fn a_clean_installation_gets_a_decor_record_and_a_stale_rooms_list_is_refreshed() {
    let to = group(Some("m0"));
    let modules = rooms(&[1, 10, 12]);
    let fresh = crew_move(&Value::Null, &modules, 2, &to)
        .expect("no decor record yet must not block the crew");
    assert_eq!(fresh["rooms"], json!([1, 10, 12]));
    assert_eq!(fresh["items"].as_array().unwrap().len(), 1);
    assert_eq!(fresh["items"][0]["by"], "m0");
    let stale = json!({"rooms": [1], "items": [group(Some("m0"))]});
    let edited = crew_move(&stale, &modules, 2, &to).unwrap();
    assert_eq!(
        edited["rooms"],
        json!([1, 10, 12]),
        "rooms must follow the built modules"
    );
    // A record without an items list is repaired rather than refused.
    assert_eq!(
        crew_move(&json!({"rooms": [1]}), &modules, 2, &to).unwrap()["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn a_revert_without_a_previous_pose_removes_the_crew_group_and_keeps_the_rest() {
    let to = group(Some("m0"));
    let old = json!({"rooms": [1], "items": [to.clone(), {"code": 7, "room": 2, "x": 1.0, "y": 1.0, "turn": 0}]});
    let mismatch = Cell::new(false);
    let next = revert(&old, &rooms(&[1]), 2, None, &to, &mismatch).unwrap();
    assert!(!mismatch.get());
    assert_eq!(next["items"].as_array().unwrap().len(), 1);
    assert_eq!(next["items"][0]["code"], 7);
}

#[test]
fn a_revert_to_a_previous_pose_drops_the_crew_mark() {
    let to = group(Some("m0"));
    let from =
        json!({"code": 2, "room": 1, "x": 4.0, "y": -2.0, "turn": 1, "by": "m9", "hidden": false});
    let old = json!({"rooms": [1], "items": [to.clone()]});
    let mismatch = Cell::new(false);
    let next = revert(&old, &rooms(&[1]), 2, Some(&from), &to, &mismatch).unwrap();
    assert_eq!(
        next["items"][0],
        json!({"code": 2, "room": 1, "x": 4.0, "y": -2.0, "turn": 1})
    );
}

#[test]
fn a_revert_refuses_when_the_group_moved_since() {
    let to = group(Some("m0"));
    let moved = json!({"code": 2, "room": 1, "x": 6.0, "y": -2.0, "turn": 1});
    let old = json!({"rooms": [1], "items": [moved]});
    let mismatch = Cell::new(false);
    assert!(revert(&old, &rooms(&[1]), 2, None, &to, &mismatch).is_none());
    assert!(mismatch.get(), "a moved group is a mismatch, not a no-op");
    // Gone from the record while a previous pose was expected: also a mismatch.
    let mismatch = Cell::new(false);
    let gone = json!({"rooms": [1], "items": []});
    assert!(revert(&gone, &rooms(&[1]), 2, Some(&group(None)), &to, &mismatch).is_none());
    assert!(mismatch.get());
}

#[test]
fn a_revert_of_a_group_already_at_home_writes_nothing() {
    let to = group(Some("m0"));
    let gone = json!({"rooms": [1], "items": []});
    let mismatch = Cell::new(false);
    assert!(revert(&gone, &rooms(&[1]), 2, None, &to, &mismatch).is_none());
    assert!(!mismatch.get(), "nothing to write, the revert still counts");
}
