//! Extra entrances belong to one placed room. Inspect the plan and future orders through the same operations.
use super::*;

fn triple() -> Value {
    json!({"id":3,"parent":"29.s","entry":"3.1","station":14.0,"gap":0.0,"w":6.0,"d":11.82,
       "connections":[{"parent":"0.p","entry":"3.3"},{"parent":"31.2","entry":"3.0"}]})
}

#[test]
fn the_gallery_connects_both_runs_and_the_crossing_in_one_order() {
    let record = install(&Value::Null, 3, &triple());
    let ship = Ship::stored(&record).unwrap();
    ship.validate().unwrap();
    let scene = installed_plan(&ship, true).unwrap();
    assert_eq!(ship.ids, [1, 3]);
    assert_eq!(scene["rooms"].as_array().unwrap().len(), 9);
    assert_eq!(scene["links"].as_array().unwrap().len(), 13);
    near(&room(&scene, 3)["x"], -9.7955);
    near(&room(&scene, 3)["y"], 5.63);
    near(&link(&scene, 29, 3)["gap"], 0.);
    near(&link(&scene, 0, 3)["gap"], 0.);
    near(&link(&scene, 31, 3)["gap"], 0.51);
}

fn install(record: &Value, id: u8, selection: &Value) -> Value {
    let request = order(record, id, selection, true).unwrap();
    let next = super::super::super::boot::advance(
        &request,
        std::time::Duration::from_millis(RULES.duration),
    )
    .unwrap();
    Ship::stored(&next).unwrap().validate().unwrap();
    next
}

#[test]
fn all_four_outboard_ends_are_real_single_occupant_openings() {
    let keys = ["29.0", "29.2", "30.0", "30.2"];
    let options = offers(&Value::Null, 3, true).unwrap();
    assert_eq!(options["fitting"]["endPorts"], json!(keys));
    near(&options["fitting"]["extent"][0], -5.9455);
    near(&options["fitting"]["extent"][1], 100.);
    let mut record = Value::Null;
    for (i, key) in keys.into_iter().enumerate() {
        let id = 10 + i as u8;
        let choice = &options["offers"][0]["joints"][i + 6]["joint"];
        assert_eq!(choice["parent"], key);
        assert!(choice.get("station").is_none());
        record = install(&record, id, &json!(key));
        assert!(order(&record, 20, &json!(key), true).is_err());
    }
    let ship = Ship::stored(&record).unwrap();
    let scene = installed_plan(&ship, true).unwrap();
    for (i, key) in keys.into_iter().enumerate() {
        let id = 10 + i as u8;
        let (parent, y) = if i < 2 { (29, 13.63) } else { (30, -18.37) };
        let (x, sign) = if key.ends_with('0') {
            (-2.5355, 1.)
        } else {
            (-88.0755, -1.)
        };
        let door = link(&scene, parent, id);
        assert_eq!(door["outlet"], key);
        near(&door["start"][0], x);
        near(&door["start"][1], y);
        near(&door["end"][0], x + sign * 0.72);
        near(&door["normal"][0], sign);
        near(&room(&scene, id)["x"], x + sign * 3.72);
        near(&room(&scene, id)["y"], y);
    }
}

#[test]
fn only_selected_links_are_installed_and_the_room_turn_applies_to_every_entry() {
    let mut choice = triple();
    choice["w"] = json!(11.82);
    choice["d"] = json!(6);
    choice["entry"] = json!("3.0");
    choice["connections"] = json!([{"parent":"0.p","entry":"3.2"},{"parent":"31.2","entry":"3.3"}]);
    for count in [2, 1, 0] {
        choice["connections"]
            .as_array_mut()
            .unwrap()
            .truncate(count);
        let record = install(&Value::Null, 3, &choice);
        let scene = installed_plan(&Ship::stored(&record).unwrap(), true).unwrap();
        assert_eq!(room(&scene, 3)["turn"], 1);
        assert_eq!(scene["links"].as_array().unwrap().len(), 11 + count);
        let links = &scene["links"].as_array().unwrap()[10..];
        assert_eq!(links[0]["inlet"], "3.0");
        if count > 0 {
            assert_eq!(links[1]["inlet"], "3.2");
        }
        if count > 1 {
            assert_eq!(links[2]["inlet"], "3.3");
        }
    }
}

#[test]
fn disallow_invalid_closed_duplicate_or_unreachable_hatches() {
    for (key, value) in [
        ("closed", json!([0])),
        ("closed", json!([3])),
        ("connections", json!([{"parent":"0.p","entry":"3.1"}])),
        ("connections", json!([{"parent":"0.p","entry":"4.3"}])),
        ("connections", json!([{"parent":"0.p","entry":"3.4"}])),
        (
            "connections",
            json!([{"parent":"0.p","entry":"3.3"},{"parent":"31.2","entry":"3.3"}]),
        ),
        (
            "connections",
            json!([{"parent":"0.p","entry":"3.3"},{"parent":"0.p","entry":"3.2"}]),
        ),
        (
            "connections",
            json!([{"parent":"31.2","entry":"3.0","gap":0.51}]),
        ),
        (
            "connections",
            json!([{"parent":"0.p","entry":"3.3","station":14}]),
        ),
        ("connections", json!([{"parent":"31.0","entry":"3.0"}])),
        ("connections", json!([{"parent":"31.1","entry":"3.3"}])),
        ("connections", json!([{"parent":"33.2","entry":"3.0"}])),
        ("connections", json!([{"parent":"28.0","entry":"3.0"}])),
        ("connections", json!([{"parent":"29.s","entry":"3.0"}])),
        ("connections", json!([{"parent":"3.2","entry":"3.0"}])),
        ("connections", json!([{"parent":"5.2","entry":"3.0"}])),
        (
            "connections",
            json!(vec![json!({"parent":"0.p","entry":"3.3"}); 4]),
        ),
        ("station", json!(19.)),
        ("d", json!(11.83)),
        ("d", json!(6.81)),
    ] {
        let mut invalid = triple();
        invalid[key] = value;
        assert!(order(&Value::Null, 3, &invalid, true).is_err(), "{invalid}");
    }
    let mut removed = triple();
    removed["connections"].as_array_mut().unwrap().pop();
    removed["closed"] = json!([0]);
    let record = install(&Value::Null, 3, &removed);
    let scene = installed_plan(&Ship::stored(&record).unwrap(), true).unwrap();
    assert_eq!(room(&scene, 3)["closed"], json!([0]));
    assert_eq!(scene["links"].as_array().unwrap().len(), 12);
}

#[test]
fn the_fourth_door_uses_an_old_rooms_free_opposed_hatch_and_both_ends_are_taken() {
    let mut hall = triple();
    hall["connections"]
        .as_array_mut()
        .unwrap()
        .push(json!({"parent":"10.0","entry":"3.2"}));
    let mut host =
        json!({"id":10,"parent":"0.p","entry":"10.3","station":20.72,"w":6,"d":11.82,"gap":0});
    let previous = install(&Value::Null, 10, &host);
    let record = install(&previous, 3, &hall);
    let scene = installed_plan(&Ship::stored(&record).unwrap(), true).unwrap();
    let door = link(&scene, 10, 3);
    near(&door["gap"], 0.);
    near(&door["normal"][0], 1.);
    assert!(order(&record, 11, &json!("10.0"), true).is_err());
    assert!(order(&record, 11, &json!("3.2"), true).is_err());
    host["closed"] = json!([0]);
    assert!(order(&install(&Value::Null, 10, &host), 3, &hall, true).is_err());
    host["closed"] = json!([]);
    host["d"] = json!(11.80);
    assert!(order(&install(&Value::Null, 10, &host), 3, &hall, true).is_err());
}

#[test]
fn an_optional_corridor_cannot_cross_an_existing_room_or_another_corridor_in_either_order() {
    let module = |id: u8, station: f64, gap: f64| json!({"id":id,"parent":"29.s","entry":format!("{id}.1"),"w":3.7,"d":4,"station":station,"gap":gap});
    let first = install(&Value::Null, 10, &module(10, 20., 0.));
    let last = module(12, 29.42, 0.);
    let mut connected = last.clone();
    connected["connections"] = json!([{"parent":"10.2","entry":"12.0"}]);
    let both = install(&first, 12, &connected);
    let scene = installed_plan(&Ship::stored(&both).unwrap(), true).unwrap();
    near(&link(&scene, 10, 12)["gap"], 5.);
    for gap in [0., 5.] {
        let obstacle = module(11, 24.71, gap);
        let occupied = install(&first, 11, &obstacle);
        assert!(order(&occupied, 12, &last, true).is_ok());
        assert!(order(&occupied, 12, &connected, true).is_err());
        assert!(order(&both, 11, &obstacle, true).is_err());
    }
}

#[test]
fn end_rooms_stop_at_the_cabin_and_the_rear_of_the_hold() {
    let allowed = |key: &str, w: f64, d: f64, gap: f64| {
        let inlet = if key.ends_with(".0") { "10.2" } else { "10.0" };
        order(
            &Value::Null,
            10,
            &json!({"id":10,"parent":key,"entry":inlet,"w":w,"d":d,"gap":gap}),
            true,
        )
        .is_ok()
    };
    for key in ["29.0", "30.0"] {
        assert!(allowed(key, 11.9655, 4., 0.));
        assert!(!allowed(key, 11.9656, 4., 0.));
        assert!(allowed(key, 6., 26.74, 0.));
        assert!(!allowed(key, 6., 26.75, 0.));
    }
    for key in ["29.2", "30.2"] {
        assert!(allowed(key, 7., 4., 0.));
        assert!(!allowed(key, 7.0001, 4., 0.));
        assert!(allowed(key, 6., 28.28, 1.));
        assert!(!allowed(key, 6., 28.29, 1.));
        assert!(!allowed(key, 6., 4., 1.0001));
    }
    for key in [
        "0.0", "0.2", "1.0", "1.2", "28.2", "31.0", "31.2", "29.3", "29.1", "30.3",
    ] {
        assert!(!allowed(key, 4., 4., 0.), "{key}");
    }
}

#[test]
fn a_side_run_end_can_be_a_secondary_entrance() {
    let a = install(
        &Value::Null,
        10,
        &json!({"id":10,"parent":"29.p","entry":"10.3","w":4,"d":4,"station":12,"gap":1}),
    );
    let b = install(
        &a,
        11,
        &json!({"id":11,"parent":"10.0","entry":"11.2","w":4,"d":4,"gap":3.26}),
    );
    let c = json!({"id":12,"parent":"11.3","entry":"12.1","w":4,"d":4,"gap":0.37,
        "connections":[{"parent":"29.0","entry":"12.2"}]});
    let record = install(&b, 12, &c);
    let scene = installed_plan(&Ship::stored(&record).unwrap(), true).unwrap();
    assert_eq!(link(&scene, 29, 12)["outlet"], "29.0");
    assert!(order(&record, 13, &json!("29.0"), true).is_err());
}

#[test]
fn additional_doors_also_reach_the_bow_and_stern_sides_of_crossings() {
    for (key, crossing, inlet) in [("29.0", "31.0", "11.2"), ("29.2", "32.2", "11.0")] {
        let entry = if key == "29.0" { "10.2" } else { "10.0" };
        let main = install(
            &Value::Null,
            10,
            &json!({"id":10,"parent":key,"entry":entry,"w":4,"d":4,"gap":0}),
        );
        let side = json!({"id":11,"parent":"10.3","entry":"11.1","w":4,"d":4,"gap":3.28,
            "connections":[{"parent":crossing,"entry":inlet}]});
        let record = install(&main, 11, &side);
        let scene = installed_plan(&Ship::stored(&record).unwrap(), true).unwrap();
        let extra = scene["links"].as_array().unwrap().last().unwrap();
        assert_eq!(extra["outlet"], crossing);
        near(&extra["gap"], 0.29);
    }
}

#[test]
fn a_crossing_needs_the_full_walking_width_after_its_sleeve() {
    let berth = |id, parent, entry, w, gap| json!({"id":id, "parent":parent, "entry":entry, "w":w, "d":3.7, "gap":gap});
    let mut first = berth(2, "29.p", "2.3", 7.4, 0.);
    first["station"] = json!(8.4);
    let a = install(&Value::Null, 2, &first);
    let b = install(&a, 3, &berth(3, "2.0", "3.2", 3.7, 2.));
    let mut end = berth(4, "3.3", "4.1", 3.7, 2.44);
    end["connections"] = json!([{"parent":"31.0","entry":"4.2"}]);
    assert!(order(&b, 4, &end, true).is_err());
    end["gap"] = json!(2.52);
    assert!(order(&b, 4, &end, true).is_ok());
}
