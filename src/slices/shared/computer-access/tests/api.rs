/// The launcher and this slice are written against the same examples.
#[test]
fn the_examples_of_the_contract_are_lines_of_serve() {
    let text = include_str!("../contract/helper.json");
    let contract: serde_json::Value = serde_json::from_str(text).unwrap();
    for side in ["helper", "server"] {
        for line in contract["examples"][side].as_array().unwrap() {
            let t = line["t"].as_str().unwrap();
            assert!(
                t == "alive" || contract["serve"][side][t].is_string(),
                "{side} {t}"
            );
        }
    }
}

use super::{hub::SHIP, *};

fn a_hub() -> Hub {
    Hub::new(Book::default(), |_| true)
}

fn mira(line: &str) -> Holder {
    Holder {
        agent: "mira".into(),
        task: None,
        line: line.into(),
    }
}

fn hello(hub: &Hub) {
    hub.heard(
        HERE,
        &json!({ "t": "hello", "name": "studio", "os": "linux" }),
    );
}

fn run(hub: &Hub, who: &Holder) -> Said {
    let ask = Ask::Run {
        computer: "studio".into(),
        command: "echo hi".into(),
        stdin: false,
        raw: false,
    };
    hub.ask(who, ask, "echo hi".into())
}

/// The page takes an empty answer only by its code: with 200 the card said "did not change" beside a switch that did.
#[tokio::test]
async fn a_flip_that_worked_says_that_nothing_follows() {
    let said = Switch {
        machine: HERE.into(),
        on: true,
        lang: "en".into(),
    };
    let status = flip(State(Arc::new(a_hub())), Json(said)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[test]
fn a_switch_works_after_the_yes_of_the_computer_and_ends_from_either_side() {
    let hub = a_hub();
    assert!(hub.switch(HERE, true, "en"));
    assert_eq!(hub.list()[0]["state"], "asked");
    assert_eq!(hub.list()[0]["late"], false);
    assert_eq!(run(&hub, &mira("one")).0, 409);

    hello(&hub);
    assert_eq!(hub.list()[0]["state"], "on");
    let (status, started) = run(&hub, &mira("one"));
    assert_eq!(status, 200);
    let id = started["id"].as_str().unwrap().to_owned();
    assert_eq!(
        hub.next(HERE).unwrap(),
        json!({ "t": "run", "id": id, "command": "echo hi", "stdin": false })
    );
    hub.heard(HERE, &json!({ "t": "out", "id": id, "data": "aGkK" }));
    hub.heard(HERE, &json!({ "t": "done", "id": id, "code": 0 }));
    assert_eq!(hub.record(HERE)[0]["ended"], "exit 0");
    assert_eq!(hub.record(HERE)[0]["command"], "echo hi");
    let read = Ask::Read { id: id.clone() };
    let (_, said) = hub.ask(&mira("one"), read, String::new());
    assert_eq!(said, json!({ "data": "aGkK", "done": true, "code": 0 }));

    let id = run(&hub, &mira("one")).1["id"].as_str().unwrap().to_owned();
    hub.next(HERE);
    hub.switch(HERE, false, "en");
    assert_eq!(hub.next(HERE).unwrap(), json!({ "t": "off" }));
    let (_, said) = hub.ask(&mira("one"), Ask::Read { id }, String::new());
    assert_eq!(said["error"], "access was turned off");
    assert_eq!(run(&hub, &mira("one")).0, 409);
    // The helper did not say `off` back: it is told again when it comes, and stays off.
    hub.lost(HERE);
    hello(&hub);
    assert_eq!(hub.next(HERE).unwrap(), json!({ "t": "off" }));
    assert_eq!(hub.list()[0]["state"], "off");
}

#[test]
fn another_agent_reads_nothing_and_the_end_of_a_line_stops_what_it_ran() {
    let hub = a_hub();
    hello(&hub);
    let id = run(&hub, &mira("one")).1["id"].as_str().unwrap().to_owned();
    hub.next(HERE);
    let mut other = mira("two");
    other.agent = "ivo".into();
    let read = Ask::Read { id: id.clone() };
    assert_eq!(hub.ask(&other, read, String::new()).0, 409);
    hub.end("two");
    assert!(hub.next(HERE).is_none());
    hub.end("one");
    assert_eq!(hub.next(HERE).unwrap(), json!({ "t": "stop", "id": id }));
}

#[test]
fn a_command_for_a_computer_that_went_away_is_never_sent_later() {
    let ship = a_hub();
    let hello = json!({ "t": "hello", "name": "studio", "os": "linux" });
    ship.heard("m1", &hello);
    let id = run(&ship, &mira("one")).1["id"]
        .as_str()
        .unwrap()
        .to_owned();
    ship.heard("m1", &hello);
    let (said, _) = ship.carry("m1", &json!({ "got": 0, "lines": [] }), |_| {});
    assert_eq!(said["lines"], json!([{ "n": 1, "line": { "t": "alive" } }]));
    let (_, said) = ship.ask(&mira("one"), Ask::Read { id }, String::new());
    assert_eq!(said["error"], "the computer reconnected");
}

#[test]
fn two_computers_of_one_name_are_told_apart() {
    let hub = a_hub();
    hello(&hub);
    hub.heard(
        "m1",
        &json!({ "t": "hello", "name": "studio", "os": "macos" }),
    );
    assert_eq!(hub.list()[1]["name"], "studio 2");
    // The same computer again keeps its own.
    hub.heard(
        "m1",
        &json!({ "t": "hello", "name": "studio", "os": "macos" }),
    );
    assert_eq!(hub.list()[1]["name"], "studio 2");
}

#[test]
fn a_no_on_its_way_to_a_ship_that_started_anew_is_not_lost() {
    let node = a_hub();
    node.up(json!({ "t": "out", "id": "1", "data": "aGkK" }));
    node.up(json!({ "t": "off" }));
    let heard = |boot: &str| json!({ "boot": boot, "got": 0, "lines": [] });
    node.carry(SHIP, &heard("first"), |_| {});
    let (said, anew) = node.carry(SHIP, &heard("second"), |_| {});
    assert!(anew);
    assert_eq!(said["lines"], json!([{ "n": 1, "line": { "t": "off" } }]));
}

#[test]
fn lines_over_the_fleet_are_neither_lost_nor_done_twice() {
    let ship = a_hub();
    ship.switch("m1", true, "en");
    let said = |from: &Value, got: u64| json!({ "boot": from["boot"], "got": got, "lines": [] });
    let none = json!({ "got": 0, "lines": [] });
    let first = ship.carry("m1", &none, |_| {}).0;
    assert_eq!(first["lines"][0]["line"]["t"], "ask");
    // Not confirmed: given again.
    let again = ship.carry("m1", &none, |_| {}).0;
    assert_eq!(again["lines"], first["lines"]);

    let node = a_hub();
    let mut taken = Vec::new();
    node.carry(SHIP, &first, |line| taken.push(line.clone()));
    node.carry(SHIP, &again, |line| taken.push(line.clone()));
    assert_eq!(taken.len(), 1);
    let confirmed = ship.carry("m1", &said(&json!({ "boot": node.boot }), 1), |_| {});
    assert_eq!(confirmed.0["lines"], json!([]));
}
