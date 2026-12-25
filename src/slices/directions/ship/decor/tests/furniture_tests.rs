use super::*;

fn rooms(ids: &[u8]) -> BTreeSet<u8> {
    ids.iter().copied().collect()
}

#[test]
fn a_move_replaces_one_pose_and_keeps_the_rest_and_the_built_rooms() {
    let to = json!({"code": 2, "room": 1, "x": 5.2, "y": -3.0, "turn": 0, "by": "m0"});
    let modules = rooms(&[1, 10]);
    // No decor record yet must not block the crew.
    let fresh = crew_move(&Value::Null, &modules, 2, &to).unwrap();
    assert_eq!(fresh, json!({"rooms": [1, 10], "items": [to.clone()]}));
    let other = json!({"code": 7, "room": 2, "x": 1.0, "y": 1.0, "turn": 0});
    let old = json!({"rooms": [1], "items": [{"code": 2, "room": 1, "x": 0.0, "y": 0.0, "turn": 1}, other.clone()]});
    assert_eq!(
        crew_move(&old, &modules, 2, &to).unwrap(),
        json!({"rooms": [1, 10], "items": [to.clone(), other]})
    );
    assert_eq!(crew_move(&json!("junk"), &modules, 2, &to), None);
}
