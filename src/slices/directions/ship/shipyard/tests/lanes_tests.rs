//! The permanent frame and the orders around it, through the shipyard operations.
use super::*;

#[test]
fn the_fitted_starter_has_three_runs_and_two_crossings_to_each_side() {
    let ship = Ship::stored(&Value::Null).unwrap();
    assert_eq!(
        installed_plan(&ship, false).unwrap(),
        json!({"rooms":[],"links":[]})
    );
    let scene = installed_plan(&ship, true).unwrap();
    assert_eq!(scene["rooms"].as_array().unwrap().len(), 8);
    assert_eq!(scene["links"].as_array().unwrap().len(), 10);
    assert_eq!(ship.ids, [1]);
    for (id, y) in [(0, -2.37), (29, 13.63), (30, -18.37)] {
        let run = room(&scene, id);
        near(&run["x"], -45.3055);
        near(&run["y"], y);
        near(&run["w"], 85.54);
        near(&run["d"], 2.74);
        assert_eq!(run["turn"], 0);
    }
    near(&link(&scene, 1, 0)["start"][0], -1.8155);
    near(&link(&scene, 1, 0)["end"][0], -2.5355);
    near(&link(&scene, 0, 28)["start"][0], -88.0755);
    near(&link(&scene, 0, 28)["end"][0], -88.7955);
    near(&room(&scene, 28)["x"], -92.2955);
    for (id, to, x, sign) in [
        (31, 29, -4.1955, 1.),
        (32, 29, -86.4155, 1.),
        (33, 30, -4.1955, -1.),
        (34, 30, -86.4155, -1.),
    ] {
        let cross = room(&scene, id);
        near(&cross["x"], x);
        near(&cross["y"], -2.37 + 8. * sign);
        near(&cross["w"], 2.74);
        near(&cross["d"], 11.82);
        let first = link(&scene, 0, id);
        let last = link(&scene, id, to);
        let (outlet, inlet, far, side) = if sign > 0. {
            ("0.p", 3, 1, "29.s")
        } else {
            ("0.s", 1, 3, "30.p")
        };
        assert_eq!(first["outlet"], outlet);
        assert_eq!(first["inlet"], format!("{id}.{inlet}"));
        assert_eq!(last["outlet"], format!("{id}.{far}"));
        assert_eq!(last["inlet"], side);
        for connector in [first, last] {
            near(&connector["start"][0], x);
            near(&connector["end"][0], x);
            near(&connector["normal"][1], sign);
            near(&connector["gap"], 0.);
            near(
                &connector["end"][1],
                connector["start"][1].as_f64().unwrap() + sign * 0.72,
            );
        }
        near(&first["start"][1], -2.37 + sign * 1.37);
        near(&last["end"][1], -2.37 + sign * 14.63);
    }
}

#[test]
fn the_crew_can_order_an_example_from_each_side_and_then_a_free_room_wall() {
    let scene = installed_plan(&Ship::stored(&Value::Null).unwrap(), true).unwrap();
    let crew = offers(&Value::Null, 3, true).unwrap();
    let offer = &crew["offers"][0];
    assert_eq!(offer["compartment"], 10);
    assert_eq!(crew["fitting"]["sides"]["0.s"], "starboard");
    assert_eq!(crew["fitting"]["maxSide"], 70.);
    near(&crew["fitting"]["worldSpan"], 1000.);
    near(&crew["fitting"]["floorInset"], 0.30);
    near(&crew["fitting"]["pathHalf"], 0.60);
    assert_eq!(offer["joints"].as_array().unwrap().len(), 10);
    assert_eq!(crew["fitting"]["passages"].as_array().unwrap().len(), 3);
    assert_eq!(crew["fitting"]["crossings"].as_array().unwrap().len(), 4);
    near(&crew["fitting"]["station"][0], 8.19);
    near(&crew["fitting"]["station"][1], 90.83);
    for (index, side) in ["0.p", "0.s", "29.p", "29.s", "30.p", "30.s"]
        .iter()
        .enumerate()
    {
        let example = &offer["joints"][index];
        assert_eq!(example["beside"], [0, 0, 29, 29, 30, 30][index]);
        assert_eq!(
            crew["fitting"]["sides"][*side],
            if side.ends_with('p') {
                "port"
            } else {
                "starboard"
            }
        );
        let joint = &example["joint"];
        assert_eq!(joint["parent"], *side);
        assert!(joint["station"].is_number());
        let placed = order(&Value::Null, 10, joint, true).unwrap();
        assert_eq!(placed["job"]["joint"], *joint);
    }
    assert!(order(&Value::Null, 10, &json!("1.1"), true).is_err());
    let reserved = order(&Value::Null, 10, &json!("0.s"), true).unwrap();
    let pending = Ship::stored(&reserved).unwrap();
    pending.validate().unwrap();
    assert_eq!(installed_plan(&pending, false).unwrap(), scene);
    let booked = &reserved["job"]["joint"];
    assert_eq!(booked["parent"], "0.s");
    assert_eq!(booked["w"], 6.0);
    assert_eq!(booked["d"], 4.5);
    let done = json!({"ids":[1,10],"joints":[booked]});
    let next = offers(&done, 6, true).unwrap();
    let openings = next["offers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["compartment"] == 11)
        .unwrap()["joints"]
        .as_array()
        .unwrap();
    let neighbour = openings.iter().find(|j| j["beside"] == 10).unwrap();
    let extra = order(&done, 11, &neighbour["joint"], true).unwrap();
    assert!(extra["job"]["joint"].get("station").is_none());
    Ship::stored(&extra).unwrap().validate().unwrap();
}

#[test]
fn both_sides_of_every_run_accept_a_paid_compartment_at_one_station() {
    let mut ship = Ship::stored(&Value::Null).unwrap();
    for (i, parent) in ["0.p", "0.s", "29.p", "29.s", "30.p", "30.s"]
        .iter()
        .enumerate()
    {
        let id = i as u8 + 10;
        let wall = if parent.ends_with('p') { 3 } else { 1 };
        let joint = json!({"id":id,"parent":parent,"entry":format!("{id}.{wall}"),"station":42.25,"gap":0.0,"w":6.0,"d":4.5});
        let requested = order(&json!(ship), id, &joint, true).unwrap();
        assert_eq!(requested["job"]["joint"], joint);
        ship.ids.push(id);
        ship.joints.push(serde_json::from_value(joint).unwrap());
    }
    ship.validate().unwrap();
    let scene = installed_plan(&ship, true).unwrap();
    assert_eq!(scene["rooms"].as_array().unwrap().len(), 14);
    assert_eq!(scene["links"].as_array().unwrap().len(), 16);
    for (i, joint) in ship.joints.iter().enumerate() {
        let link = &scene["links"][10 + i];
        assert_eq!(link["outlet"], joint.parent);
        assert_eq!(link["inlet"], joint.entry);
        assert_eq!(link["b"], joint.id);
        assert_eq!(link["a"], [0, 0, 29, 29, 30, 30][i]);
    }
}

#[test]
fn older_aft_orders_keep_their_room_and_inventory_when_the_passages_expand() {
    let previous = json!({"ids":[1,10],"joints":[
        {"id":10,"parent":"0.p","entry":"10.3","station":78.21,"w":3.7,"d":3.7,"gap":0}
    ],"items":[{"id":1,"room":10,"kind":"seat","x":-74.0055,"y":1.57,"turn":2}]});
    let ship = Ship::stored(&previous).unwrap();
    ship.validate().unwrap();
    let old = installed_plan(&ship, true).unwrap();
    let berth = room(&old, 10);
    near(&berth["x"], -74.0055);
    near(&berth["y"], 1.57);
    near(&berth["items"][0]["x"], -74.0055);
    assert_eq!(berth["items"][0]["turn"], 2);
    let more = order(&previous, 11, &json!("30.s"), true).unwrap();
    let requested = Ship::stored(&more).unwrap();
    assert_eq!(installed_plan(&requested, true).unwrap(), old);
    assert_eq!(more["ids"], json!([1, 10]));
    assert_eq!(more["job"]["joint"]["parent"], "30.s");
}

#[test]
fn crew_offers_find_the_last_fractional_opening_at_minimum_size() {
    // A 4.54 m window between two rooms permits 3.7 m plus wall clearances. No integer station fits.
    let record = json!({"ids":[1,10,11],"joints":[
        {"id":10,"parent":"29.p","entry":"10.3","w":40.2,"d":4.5,"station":26.84,"gap":0},
        {"id":11,"parent":"29.p","entry":"11.3","w":40.8,"d":4.5,"station":71.88,"gap":0}
    ]});
    Ship::stored(&record).unwrap().validate().unwrap();
    let offer = order(&record, 20, &json!("29.p"), true).unwrap();
    let chosen = &offer["job"]["joint"];
    near(&chosen["w"], 3.7);
    near(&chosen["d"], 3.7);
    near(&chosen["station"], 49.15);
    assert_eq!(chosen["parent"], "29.p");
    assert_eq!(order(&record, 20, chosen, true).unwrap(), offer);
}

#[test]
fn a_room_link_must_not_cut_across_a_run_even_when_its_destination_is_clear() {
    let deck = json!({"ids":[1,10,11],"joints":[
        {"id":10,"parent":"0.p","entry":"10.3","w":6,"d":4.5,"station":42.25,"gap":0},
        {"id":11,"parent":"10.2","entry":"11.0","w":6,"d":4.5,"gap":0}
    ]});
    let through = json!({"id":12,"parent":"11.3","entry":"12.1","w":4,"d":4,"gap":3.46});
    assert!(order(&deck, 12, &through, true).is_err());
    let direct = json!({"id":12,"parent":"0.s","entry":"12.1","w":4,"d":4,"gap":0,"station":48.97});
    assert!(order(&deck, 12, &direct, true).is_ok());
}
