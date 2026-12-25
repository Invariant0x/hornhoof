use super::*;

fn built() -> BTreeSet<u8> {
    BTreeSet::from([1, 2])
}

#[test]
fn a_compartment_is_told_with_its_pieces_and_free_floor() {
    let told = pieces(&Value::Null, &built(), 1).unwrap();
    let names: Vec<&str> = told["pieces"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["pilot's seat", "pilot's table"]);
    assert!(!told["free"].as_array().unwrap().is_empty());
    assert!(pieces(&Value::Null, &built(), 10).is_none());
    let alone = pieces(&Value::Null, &BTreeSet::from([1]), 1).unwrap();
    assert_eq!(alone["pieces"], serde_json::json!([]));
}

#[test]
fn the_piece_in_the_way_is_named_and_a_captain_piece_is_marked() {
    let layout =
        serde_json::json!({"rooms":[1,2],"items":[{"code":1,"room":1,"x":1.0,"y":-2.2,"turn":0}]});
    let way = in_the_way(&layout, &built(), 2, 1, (1.2, -2.2, 0));
    assert_eq!(way.as_deref(), Some("pilot's seat"));
    assert_eq!(
        in_the_way(&layout, &built(), 2, 1, (4.747, -2.505, 0)),
        None
    );
    assert_eq!(
        pieces(&layout, &built(), 1).unwrap()["pieces"][0]["captain"],
        true
    );
    assert_eq!(name("desk-02-1"), "desk 1 of compartment 2");
}
