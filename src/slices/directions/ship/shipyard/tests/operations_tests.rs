use super::*;

#[test]
fn only_what_there_are_materials_for_is_offered() {
    let poor = offers(&Value::Null, 0).unwrap();
    assert_eq!(poor["offers"], json!([]));
    let some = offers(&Value::Null, 3).unwrap();
    let offered: Vec<u64> = some["offers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["compartment"].as_u64().unwrap())
        .collect();
    assert!(offered.contains(&10));
    assert!(offered.iter().all(|&id| cost(id as u8).unwrap() <= 3));
    let first = &some["offers"][0]["joints"][0];
    assert!(first["joint"].is_string() && first["beside"] == 1);
}

#[test]
fn an_order_takes_the_named_place_or_says_why_not() {
    let ordered = order(&Value::Null, 10, None).unwrap();
    assert_eq!(ordered["job"]["id"], 10);
    assert_eq!(ordered["ids"], json!([1]));
    let joint = ordered["job"]["joint"]["parent"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(order(&Value::Null, 10, Some(&joint)).unwrap(), ordered);
    assert_eq!(
        order(&Value::Null, 10, Some("9.9")),
        Err("That compartment does not fit there.")
    );
    assert_eq!(
        order(&Value::Null, 1, None),
        Err("That compartment is already aboard.")
    );
    assert_eq!(
        order(&Value::Null, 99, None),
        Err("There is no such compartment.")
    );
    assert_eq!(
        order(&ordered, 2, None),
        Err("A compartment is already being built.")
    );
    let running = offers(&ordered, 100).unwrap();
    assert_eq!(running["building"], json!({"compartment":10,"seconds":60}));
    assert_eq!(running["offers"], json!([]));
}

/// The same answers as the editor's `fits` (flight/tests/fits.test.ts writes and checks the file).
#[test]
fn the_server_docks_like_the_editor() {
    let cases: Vec<Value> = serde_json::from_str(include_str!("../contract/fits.json")).unwrap();
    assert!(cases.len() > 5);
    for case in cases {
        let joints: Vec<Joint> = serde_json::from_value(case["joints"].clone()).unwrap();
        let hull = dock::Hull::of(&joints).unwrap();
        for id in dock::order() {
            let got: Vec<Value> = hull
                .fits(id)
                .iter()
                .map(|f| json!([f.joint.parent, f.joint.entry, f.joint.gap as u64]))
                .collect();
            let want = case["fits"]
                .get(id.to_string())
                .cloned()
                .unwrap_or(json!([]));
            assert_eq!(json!(got), want, "room {id} after {}", joints.len());
        }
    }
}
