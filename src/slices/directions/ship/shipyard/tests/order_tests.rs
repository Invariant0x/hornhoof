use super::super::api::{RULES, cost};
use super::super::boot::advance;
use super::*;
use serde_json::json;
use std::time::Duration;

#[path = "span_tests.rs"]
mod span;

fn captain() -> Principal {
    Principal {
        id: "pilot".into(),
        name: "Test".into(),
        email: "".into(),
        owner: true,
    }
}
fn member() -> Principal {
    Principal {
        owner: false,
        ..captain()
    }
}
fn clock() -> Principal {
    documents::crew_principal(CLOCK, "Shipyard")
}
fn order() -> Value {
    json!({"ids":[1],"joints":[],"credits":999,"job":{
        "id":10,"elapsed":0.0,"duration":RULES.duration,
        "joint":{"id":10,"parent":"1.2","entry":"10.1","gap":1.0}
    }})
}
fn whole() -> Duration {
    Duration::from_millis(RULES.duration)
}

#[test]
fn the_three_entrance_hall_is_paid_once_and_cannot_be_rewired_after_payment() {
    let mut request = order();
    request["job"]["id"] = json!(3);
    request["job"]["joint"] = json!({
        "id":3,"parent":"29.s","entry":"3.1","station":14,"gap":0,"w":6,"d":11.82,
        "connections":[{"parent":"0.p","entry":"3.3"},{"parent":"31.2","entry":"3.0"}]
    });
    let submit = |old, next| save_for(&captain(), old, next, true);
    let paid = submit(&Value::Null, request).unwrap();
    assert_eq!(paid.cost, 63);
    assert_eq!(submit(&paid.value, paid.value.clone()).unwrap().cost, 0);
    let mut changed = paid.value.clone();
    changed["job"]["joint"]["connections"] = json!([]);
    assert!(submit(&paid.value, changed).is_err());
    let next = advance(&paid.value, whole()).unwrap();
    let built = save_for(&clock(), &paid.value, next, true).unwrap();
    assert_eq!(built.cost, 0);
    assert_eq!(built.value["joints"][0], paid.value["job"]["joint"]);
    assert_eq!(built.value["ids"], json!([1, 3]));
}

/// `contract/first-order.json` is what the page writes for the first compartment (app/web/firstRoom.test.ts).
#[test]
fn the_first_order_of_the_page_is_taken_by_an_empty_mounted_ship() {
    let page: Value = serde_json::from_str(include_str!("../contract/first-order.json")).unwrap();
    let paid = save_for(&captain(), &Value::Null, page, true).unwrap();
    assert_eq!(paid.cost, cost(3).unwrap());
}

#[test]
fn an_order_is_charged_once_by_the_captain_or_a_crew_member() {
    assert!(save(&member(), &Value::Null, order()).is_err());
    for who in [
        captain(),
        documents::crew_principal("mira", "Mira"),
        clock(),
    ] {
        let start = save(&who, &Value::Null, order()).unwrap();
        assert_eq!(start.cost, cost(10).unwrap());
        assert_eq!(start.value["credits"], 0);
        assert!(start.grants.is_empty());
        let again = save(&who, &start.value, start.value.clone()).unwrap();
        assert_eq!((again.cost, again.value), (0, start.value));
    }
}

#[test]
fn only_the_clock_moves_an_order_on_and_installs_it() {
    let start = save(&captain(), &Value::Null, order()).unwrap().value;
    let step = advance(&start, Duration::from_secs(2)).unwrap();
    assert_eq!(step["job"]["elapsed"], 2000.0);
    let finished = advance(&step, whole()).unwrap();
    for who in [captain(), documents::crew_principal("mira", "Mira")] {
        assert!(save(&who, &start, step.clone()).is_err());
        assert!(save(&who, &step, finished.clone()).is_err());
        assert!(save(&who, &step, json!({"ids":[1]})).is_err());
    }
    let installed = save(&clock(), &step, finished.clone()).unwrap();
    assert_eq!(installed.cost, 0);
    assert_eq!(installed.value["ids"], json!([1, 10]));
    assert!(installed.value.get("job").is_none());
    assert_eq!(advance(&installed.value, whole()), None);
}

#[test]
fn an_order_saved_by_an_earlier_version_is_finished() {
    let mut old = order();
    old["job"]["elapsed"] = json!(59_000.5);
    old["job"]["startedAt"] = json!(1_700_000_000_000_u64);
    old["job"]["joint"]["connections"] = json!([]);
    let done = advance(&old, Duration::from_secs(2)).unwrap();
    assert_eq!(done["ids"], json!([1, 10]));
    assert!(save(&clock(), &old, done).is_ok());
}

#[test]
fn no_free_rooms_or_invalid_attachments() {
    let installed = json!({"ids":[1,10],"joints":[order()["job"]["joint"]]});
    assert!(save(&captain(), &Value::Null, installed).is_err());
    assert!(save(&captain(), &Value::Null, json!({"ids":[1,10,2]})).is_err());
    assert!(save(&captain(), &Value::Null, json!({"ids":[2]})).is_err());
    for (path, value) in [
        ("/job/id", json!(27)),
        ("/job/elapsed", json!(1)),
        ("/job/duration", json!(1)),
        ("/job/joint/gap", json!(5.01)),
        ("/job/joint/gap", json!(-1)),
        ("/job/joint/gap", json!(0.00001)),
        ("/job/joint/parent", json!("02.1")),
        ("/job/joint/entry", json!("9.2")),
        ("/job/joint/parent", json!("20.0")),
        ("/job/joint/entry", json!("10.0000")),
    ] {
        let mut invalid = order();
        *invalid.pointer_mut(path).unwrap() = value;
        assert!(save(&captain(), &Value::Null, invalid).is_err(), "{path}");
    }
}

fn fitted() -> Value {
    let mut request = order();
    request["job"]["joint"] = json!({
        "id":10,"parent":"0.p","entry":"10.3","gap":0,"w":6,"d":4.5,"station":42.25
    });
    request
}

fn aboard() -> Value {
    let start = save_for(&captain(), &Value::Null, fitted(), true).unwrap();
    let done = advance(&start.value, whole()).unwrap();
    save_for(&clock(), &start.value, done, true).unwrap().value
}

#[test]
fn a_fitted_order_keeps_the_continuous_station_and_only_one_debit() {
    let start = save_for(&captain(), &Value::Null, fitted(), true).unwrap();
    assert_eq!(start.cost, cost(10).unwrap());
    assert_eq!(start.value["job"]["joint"]["station"], 42.25);
    let again = save_for(&captain(), &start.value, start.value.clone(), true).unwrap();
    assert_eq!(again.cost, 0);
    let mut changed = start.value.clone();
    changed["job"]["joint"]["station"] = json!(42.5);
    assert!(save_for(&captain(), &start.value, changed, true).is_err());
    assert!(save_for(&member(), &Value::Null, fitted(), true).is_err());
    assert!(save_for(&captain(), &Value::Null, order(), true).is_err());
    assert!(save_for(&captain(), &Value::Null, fitted(), false).is_err());
    let done = aboard();
    assert_eq!(done["ids"], json!([1, 10]));
    assert_eq!(done["joints"][0], start.value["job"]["joint"]);
    // A package update does not move an already accepted classic order.
    let old = save_for(&captain(), &Value::Null, order(), false)
        .unwrap()
        .value;
    assert!(save_for(&clock(), &old, advance(&old, whole()).unwrap(), true).is_ok());
}

#[test]
fn malformed_size_wall_side_or_station_cannot_reach_the_ledger() {
    for (key, value) in [
        ("w", json!(3.69)),
        ("d", json!(70.1)),
        ("w", json!(null)),
        ("d", json!("4")),
        ("parent", json!("1.1")),
        ("parent", json!("0.1")),
        ("parent", json!("0.P")),
        ("entry", json!("10.4")),
        ("entry", json!("10.03")),
        ("entry", json!("9.1")),
        ("station", json!(null)),
        ("station", json!(0)),
        ("station", json!(-24)),
        ("station", json!(11.5)),
        ("station", json!(87.5)),
        ("station", json!(99)),
        ("gap", json!(-0.1)),
        ("gap", json!(5.0001)),
        ("gap", json!(0.12345)),
        ("connections", json!([{"parent":"1.0","entry":"10.1"}])),
    ] {
        let mut bad = fitted();
        bad["job"]["joint"][key] = value.clone();
        assert!(
            save_for(&captain(), &Value::Null, bad, true).is_err(),
            "{key}: {value}"
        );
    }
    for key in ["w", "d", "station"] {
        let mut bad = fitted();
        bad["job"]["joint"].as_object_mut().unwrap().remove(key);
        assert!(
            save_for(&captain(), &Value::Null, bad, true).is_err(),
            "{key}"
        );
    }
    let mut large = fitted();
    large["job"]["joint"] =
        json!({"id":10,"parent":"0.p","entry":"10.3","gap":0,"w":30,"d":9,"station":48});
    assert!(save_for(&captain(), &Value::Null, large.clone(), true).is_ok());
    // The old beam curve no longer constrains the room, but the next run does.
    large["job"]["joint"]["d"] = json!(9.5);
    assert!(save_for(&captain(), &Value::Null, large.clone(), true).is_ok());
    large["job"]["joint"]["d"] = json!(12.6);
    assert!(save_for(&captain(), &Value::Null, large, true).is_err());
}

fn buy(old: &Value, item: Value) -> Value {
    let mut request = old.clone();
    let mut contents = request["items"].as_array().cloned().unwrap_or_default();
    contents.push(item);
    request["items"] = json!(contents);
    request
}

fn item(id: u32, kind: &str, x: f64, y: f64, turn: u8) -> Value {
    json!({"id":id,"kind":kind,"room":10,"x":x,"y":y,"turn":turn})
}

#[test]
fn a_turned_room_releases_only_the_sealed_hatch_approach() {
    let mut request = fitted();
    request["job"]["joint"]["entry"] = json!("10.2");
    request["job"]["joint"]["closed"] = json!([0]);
    let start = save_for(&captain(), &Value::Null, request, true).unwrap();
    let built = advance(&start.value, whole()).unwrap();
    let room = save_for(&clock(), &start.value, built, true).unwrap().value;
    // A quarter turn maps local wall 0 to +y. The opposite hatch is the inlet.
    let seat = |x, y| buy(&room, item(1, "seat", x, y, 0));
    let placed = save_for(&captain(), &room, seat(-38.0455, 5.02), true).unwrap();
    assert_eq!(placed.cost, 1);
    assert!(Ship::stored(&placed.value).unwrap().validate().is_ok());
    for (x, y) in [(-38.0455, 0.42), (-36.4455, 2.72), (-38.0455, 5.4)] {
        assert!(save_for(&captain(), &room, seat(x, y), true).is_err());
    }
}

#[test]
fn purchased_objects_are_charged_once_and_cups_ride_on_the_table() {
    let built = aboard();
    let table = buy(&built, item(1, "table", -38., 2., 0));
    assert!(save_for(&member(), &built, table.clone(), true).is_err());
    let placed = save_for(&captain(), &built, table, true).unwrap();
    assert_eq!(placed.cost, 2);
    let again = save_for(&captain(), &placed.value, placed.value.clone(), true).unwrap();
    assert_eq!(again.cost, 0);
    let cup = buy(&placed.value, item(2, "cup", -37.8, 1.9, 0));
    let crew = documents::crew_principal("mira", "Mira");
    let served = save_for(&crew, &placed.value, cup, true).unwrap();
    assert_eq!(served.cost, 1);
    let mut moved = served.value.clone();
    moved["items"][0] = item(1, "table", -39., 2., 1);
    assert!(save_for(&captain(), &served.value, moved.clone(), true).is_err());
    moved["items"][1] = item(2, "cup", -38.9, 2.2, 1);
    let moved = save_for(&captain(), &served.value, moved, true).unwrap();
    assert_eq!(moved.cost, 0);
    assert!(save_for(&captain(), &moved.value, built, true).is_err());
    let mut next = moved.value.clone();
    next["job"] = json!({"id":17, "elapsed":0, "duration":RULES.duration,
        "joint":{"id":17,"parent":"10.2","entry":"17.3","w":4,"d":6.5,"gap":0.35}});
    let accepted = save_for(&captain(), &moved.value, next, true).unwrap();
    assert_eq!(accepted.cost, cost(17).unwrap());
    let complete = advance(&accepted.value, whole()).unwrap();
    assert_eq!(complete["items"], moved.value["items"]);
}

#[test]
fn an_item_must_be_paid_for_on_a_built_floor_with_free_hatches() {
    let built = aboard();
    for invalid in [
        item(1, "cup", -38., 2., 0),
        item(1, "seat", -38., 0.3, 0),
        item(1, "seat", -42., 2., 0),
        item(1, "seat", -38., 2., 4),
        item(2, "locker", -38., 2., 0),
        item(1, "missing", -38., 2., 0),
    ] {
        assert!(
            save_for(&captain(), &built, buy(&built, invalid.clone()), true).is_err(),
            "{invalid}"
        );
    }
    for room in [0, 1, 17, 28] {
        let mut foreign = item(1, "locker", -38., 2., 0);
        foreign["room"] = json!(room);
        assert!(save_for(&captain(), &built, buy(&built, foreign), true).is_err());
    }
    let table = buy(&built, item(1, "table", -38., 2., 0));
    let seat = buy(&table, item(2, "seat", -38., 2., 0));
    assert!(save_for(&captain(), &built, seat.clone(), true).is_err());
    assert!(save_for(&captain(), &table, seat, true).is_err());
    let mut swap = table.clone();
    swap["items"][0]["kind"] = json!("cryo");
    assert!(save_for(&captain(), &table, swap, true).is_err());
    let mut both = table;
    both["job"] = json!({"id":17,"elapsed":0,"duration":RULES.duration,
        "joint":{"id":17,"parent":"10.2","entry":"17.3","w":4,"d":6.5,"gap":0.35}});
    assert!(save_for(&captain(), &built, both, true).is_err());
}

#[test]
fn a_large_hall_pays_for_its_extra_floor_only_once() {
    let mut request = fitted();
    request["job"]["id"] = json!(3);
    request["job"]["joint"] =
        json!({"id":3,"parent":"0.p","entry":"3.3","gap":0,"w":30,"d":9,"station":48});
    let paid = save_for(&captain(), &Value::Null, request, true).unwrap();
    assert_eq!(paid.cost, 74);
    assert_eq!(
        save_for(&captain(), &paid.value, paid.value.clone(), true)
            .unwrap()
            .cost,
        0
    );
}

#[test]
fn a_fitted_wall_can_be_sealed_only_if_free_and_only_before_construction() {
    for walls in [json!([3]), json!([0, 0]), json!([4]), json!([-1])] {
        let mut request = fitted();
        request["job"]["joint"]["closed"] = walls;
        assert!(save_for(&captain(), &Value::Null, request, true).is_err());
    }
    let mut request = fitted();
    request["job"]["joint"]["closed"] = json!([0, 1, 2]);
    let start = save_for(&captain(), &Value::Null, request, true).unwrap();
    let built = advance(&start.value, whole()).unwrap();
    let stored = save_for(&clock(), &start.value, built, true).unwrap().value;
    assert_eq!(stored["joints"][0]["closed"], json!([0, 1, 2]));
    let mut next = stored.clone();
    next["joints"][0]["closed"] = json!([]);
    assert!(save_for(&captain(), &stored, next, true).is_err());
    let mut attach = stored.clone();
    attach["job"] = json!({"id":17,"duration":RULES.duration,"elapsed":0,
      "joint":{"id":17,"parent":"10.0","entry":"17.2","w":5,"d":4.5,"gap":0}});
    assert!(save_for(&captain(), &stored, attach, true).is_err());
}

#[test]
fn a_paid_side_run_order_is_installed_once_and_never_adds_the_run_to_the_bill() {
    let mut request = fitted();
    request["job"]["joint"]["parent"] = json!("29.p");
    request["job"]["joint"]["station"] = json!(15.125);
    let paid = save_for(&captain(), &Value::Null, request, true).unwrap();
    assert_eq!(paid.cost, cost(10).unwrap());
    assert_eq!(paid.value["ids"], json!([1]));
    assert_eq!(
        save_for(&captain(), &paid.value, paid.value.clone(), true)
            .unwrap()
            .cost,
        0
    );
    let next = advance(&paid.value, whole()).unwrap();
    let stored = save_for(&clock(), &paid.value, next, true).unwrap();
    assert_eq!(stored.cost, 0);
    assert_eq!(stored.value["ids"], json!([1, 10]));
    assert_eq!(stored.value["joints"][0], paid.value["job"]["joint"]);
    assert!(advance(&stored.value, whole()).is_none());
}

#[test]
fn the_crossings_block_the_inner_faces_and_leave_the_outboard_ends_usable() {
    let valid = |parent: &str, station: f64, depth: f64| {
        let mut request = fitted();
        request["job"]["joint"] = json!({"id":10,"parent":parent,"entry":"10.3","station":station,"w":3.7,"d":depth,"gap":0});
        save_for(&captain(), &Value::Null, request, true).is_ok()
    };
    for key in ["0.p", "0.s", "29.s", "30.p"] {
        assert!(!valid(key, 10., 3.7));
        assert!(!valid(key, 89., 3.7));
        assert!(valid(key, 15., 3.7));
        assert!(valid(key, 79., 3.7));
        assert!(!valid(key, 48., 12.6));
    }
    for key in ["29.p", "30.s"] {
        assert!(valid(key, 8.59, 70.));
        assert!(valid(key, 90.43, 70.));
        assert!(valid(key, 8.58, 3.7));
        assert!(valid(key, 90.44, 3.7));
        assert!(!valid(key, 8.18, 3.7));
        assert!(!valid(key, 90.84, 3.7));
        assert!(!valid(key, 47., 70.01));
    }
    for key in [
        "029.p", "0.0", "29.0", "31.s", "32.p", "33.s", "34.p", "28.p", "30.P",
    ] {
        assert!(!valid(key, 47., 3.7), "{key}");
    }
}
