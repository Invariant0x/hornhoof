use super::*;

#[test]
fn only_what_there_are_materials_for_is_offered() {
    let poor = offers(&Value::Null, 0, false).unwrap();
    assert_eq!(poor["offers"], json!([]));
    let some = offers(&Value::Null, 3, false).unwrap();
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
    let ordered = order(&Value::Null, 10, &Value::Null, false).unwrap();
    assert_eq!(ordered["job"]["id"], 10);
    assert_eq!(ordered["ids"], json!([1]));
    let joint = ordered["job"]["joint"]["parent"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        order(&Value::Null, 10, &json!(joint), false).unwrap(),
        ordered
    );
    assert_eq!(
        order(&Value::Null, 10, &json!("9.9"), false),
        Err("That compartment does not fit there.")
    );
    assert_eq!(
        order(&Value::Null, 1, &Value::Null, false),
        Err("That compartment is already aboard.")
    );
    assert_eq!(
        order(&Value::Null, 99, &Value::Null, false),
        Err("There is no such compartment.")
    );
    assert_eq!(
        order(&ordered, 2, &Value::Null, false),
        Err("A compartment is already being built.")
    );
    let running = offers(&ordered, 100, false).unwrap();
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

fn room(plan: &Value, id: u8) -> &Value {
    plan["rooms"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == id)
        .unwrap()
}

fn link(plan: &Value, a: u8, b: u8) -> &Value {
    plan["links"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["a"] == a && l["b"] == b)
        .unwrap()
}

#[path = "exits_tests.rs"]
mod exits;
#[path = "lanes_tests.rs"]
mod lanes;

fn sample_deck() -> Value {
    json!({"ids":[1,10,17,20],"joints":[
        {"id":10,"parent":"0.p","entry":"10.3","station":42.25,"w":6,"d":4.5,"gap":0},
        {"id":17,"parent":"10.2","entry":"17.3","w":4,"d":6.5,"gap":0.35},
        {"id":20,"parent":"0.s","entry":"20.1","w":5,"d":5,"gap":0,"station":42.25}
    ], "items":[{"id":1,"kind":"seat","room":10,"x":-38,"y":2,"turn":0}]})
}

fn near(value: &Value, expected: f64) {
    assert!(
        (value.as_f64().unwrap() - expected).abs() < 1e-9,
        "{value} vs {expected}"
    );
}

#[test]
fn the_installed_deck_projects_turns_hatches_and_paid_objects_in_plan_coordinates() {
    let ship = Ship::stored(&sample_deck()).unwrap();
    ship.validate().unwrap();
    let scene = installed_plan(&ship, false).unwrap();
    let first = room(&scene, 10);
    assert_eq!(first["items"][0]["kind"], "seat");
    near(&first["x"], -38.0455);
    near(&first["y"], 1.97);
    let rotated = room(&scene, 17);
    assert!(rotated.get("items").is_none());
    assert_eq!(rotated["turn"], 1);
    near(&rotated["w"], 6.5);
    near(&rotated["d"], 4.);
    near(&rotated["x"], -45.3655);
    let passage = link(&scene, 10, 17);
    assert_eq!(passage["outlet"], "10.2");
    assert_eq!(passage["inlet"], "17.3");
    near(&passage["start"][0], -41.0455);
    near(&passage["end"][0], -42.1155);
    near(&passage["normal"][0], -1.);
    near(&passage["gap"], 0.35);
    near(&link(&scene, 0, 20)["normal"][1], -1.);
    near(&room(&scene, 20)["x"], -38.0455);
    let mut more = sample_deck();
    more["ids"].as_array_mut().unwrap().push(json!(2));
    more["joints"].as_array_mut().unwrap().push(json!(
        {"id":2,"parent":"17.1","entry":"2.0","w":4,"d":4,"gap":0}
    ));
    let after = Ship::stored(&more).unwrap();
    after.validate().unwrap();
    let full = installed_plan(&after, true).unwrap();
    assert!(
        full["rooms"]
            .as_array()
            .unwrap()
            .starts_with(scene["rooms"].as_array().unwrap())
    );
    near(&link(&full, 17, 2)["normal"][0], -1.);
}

#[test]
fn repeated_stations_require_clear_hatches_but_opposite_sides_can_align() {
    let pair = |s| {
        json!({"ids":[1,10,11],"joints":[
            {"id":10,"parent":"0.p","entry":"10.3","w":4,"d":4,"gap":0,"station":40},
            {"id":11,"parent":"0.p","entry":"11.3","w":4,"d":4,"gap":0,"station":s}
        ]})
    };
    for (station, ok) in [(40., false), (44.35, false), (44.36, true), (45.5, true)] {
        assert_eq!(Ship::stored(&pair(station)).unwrap().validate().is_ok(), ok);
    }
    let mut blocked = pair(40.);
    blocked["joints"][0]["gap"] = json!(5);
    // The first room is beyond the second, but its five-metre passage runs through it.
    assert!(Ship::stored(&blocked).unwrap().validate().is_err());
    blocked["joints"][1]["parent"] = json!("0.s");
    assert!(Ship::stored(&blocked).unwrap().validate().is_ok());
    for parent in ["1.0", "10.2", "10.3", "17.3", "17.5", "0.2", "28.1", "2.0"] {
        let mut bad = sample_deck();
        bad["joints"][2] = json!({"id":20,"parent":parent,"entry":"20.1","w":4,"d":4,"gap":0});
        assert!(Ship::stored(&bad).unwrap().validate().is_err(), "{parent}");
    }
}

#[test]
fn item_operations_use_the_installed_deck_and_the_same_paid_record() {
    let ship = Ship::stored(&sample_deck()).unwrap();
    let stock = item_offers(&ship, 2).unwrap();
    assert_eq!(stock["nextId"], 2);
    assert_eq!(stock["materials"], 2);
    assert_eq!(stock["rooms"].as_array().unwrap().len(), 3);
    assert_eq!(stock["catalog"]["table"]["price"], 2);
    let item: Item =
        serde_json::from_value(json!({"id":2,"kind":"table","room":17,"x":-45.36,"y":2,"turn":0}))
            .unwrap();
    let proposed = ship.with_item(&item, false).unwrap().unwrap();
    let placed = Ship::stored(&proposed).unwrap();
    placed.validate().unwrap();
    assert_eq!(
        placed
            .item_charge(&Ship::stored(&sample_deck()).unwrap())
            .unwrap(),
        2
    );
    let moved: Item =
        serde_json::from_value(json!({"id":2,"kind":"table","room":17,"x":-45.46,"y":2,"turn":0}))
            .unwrap();
    assert!(
        Ship::stored(&sample_deck())
            .unwrap()
            .with_item(&item, true)
            .is_err()
    );
    assert!(
        Ship::stored(&proposed)
            .unwrap()
            .with_item(&moved, false)
            .is_err()
    );
    assert!(
        Ship::stored(&proposed)
            .unwrap()
            .with_item(&moved, true)
            .unwrap()
            .is_some()
    );
    assert!(placed.with_item(&item, false).unwrap().is_none());
    let person = Principal {
        id: "reader".into(),
        name: "Reader".into(),
        email: String::new(),
        owner: false,
    };
    assert_eq!(
        handle(&person, "item_offers", json!({})),
        Err(OperationError::Forbidden)
    );
    assert_eq!(
        handle(&person, "place_item", json!(item)),
        Err(OperationError::Forbidden)
    );
}

#[test]
fn a_crew_hall_uses_the_exact_position_and_the_captains_price() {
    let hall =
        json!({"id":3,"parent":"0.p","entry":"3.3","w":30.0,"d":9.0,"station":48.25,"gap":0.125});
    let request = order(&Value::Null, 3, &hall, true).unwrap();
    assert_eq!(request["job"]["joint"], hall);
    let paid = Ship::stored(&request).unwrap();
    assert_eq!(paid.job.unwrap().joint.price().unwrap(), 74);
    assert!(order(&Value::Null, 3, &hall, false).is_err());
    assert!(order(&Value::Null, 4, &hall, true).is_err());
    assert!(order(&request, 10, &Value::Null, true).is_err());

    let aboard = json!({"ids":[1,3],"joints":[hall]});
    let mut occupied =
        json!({"id":10,"parent":"0.p","entry":"10.3","w":6,"d":4.5,"station":48.25,"gap":0});
    assert!(order(&aboard, 10, &occupied, true).is_err());
    occupied["parent"] = json!("0.s");
    assert!(order(&aboard, 10, &occupied, true).is_ok());
    occupied["station"] = json!(12);
    assert!(order(&aboard, 10, &occupied, true).is_err());
}

#[test]
fn rooms_attach_to_exact_walls_without_an_implicit_station_or_silent_fallback() {
    let parent = json!({"ids":[1,10],"joints":[sample_deck()["joints"][0]]});
    let joint = json!({"id":17,"parent":"10.2","entry":"17.3","w":4.0,"d":6.5,"gap":0.35});
    let accepted = order(&parent, 17, &joint, true).unwrap();
    assert_eq!(accepted["job"]["joint"], joint);
    for (key, value) in [
        ("entry", json!("10.3")),
        ("parent", json!("0.s")),
        ("parent", json!("10.3")),
        ("station", json!(50)),
        ("d", json!(null)),
        ("gap", json!(5.01)),
        ("x", json!(1)),
    ] {
        let mut bad = joint.clone();
        bad[key] = value;
        assert!(order(&parent, 17, &bad, true).is_err(), "{key}");
    }
    assert!(
        order(
            &Value::Null,
            17,
            &json!({"id":17,"parent":"1.2","entry":"17.3","gap":0}),
            true
        )
        .is_err()
    );
}
