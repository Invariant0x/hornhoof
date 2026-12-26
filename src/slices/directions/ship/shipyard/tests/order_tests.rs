use super::super::api::{RULES, cost};
use super::super::boot::advance;
use super::*;
use serde_json::json;
use std::time::Duration;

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
fn an_order_is_charged_once_by_the_captain_or_a_crew_member() {
    assert!(save(&member(), &Value::Null, order()).is_err());
    for who in [captain(), documents::crew_principal("mira", "Mira")] {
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
