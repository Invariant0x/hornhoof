use super::*;

/// A laptop slept, or its network was gone: both programs live on, and what ran there with them.
#[test]
fn a_command_on_a_silent_computer_is_said_to_go_on_there_and_is_not_stopped() {
    let ship = Hub::new(Book::default(), None, |_| true);
    ship.switch("m1", true, "en");
    assert_eq!(ship.next("m1").unwrap()["t"], "ask");
    ship.heard(
        "m1",
        &json!({ "t": "hello", "name": "studio", "os": "linux" }),
    );
    let ask = Ask::Run {
        computer: "studio".into(),
        command: "make".into(),
        stdin: false,
        raw: false,
    };
    let (_, started) = ship.ask("mira", ask, "make".into());
    let id = started["id"].as_str().unwrap();
    assert_eq!(ship.next("m1").unwrap()["t"], "run");

    ship.state().computers.get_mut("m1").unwrap().heard = None;
    ship.sweep();
    let (_, said) = ship.ask("mira", Ask::Read { id: id.into() }, String::new());
    assert_eq!(
        said["error"],
        "the connection was lost, the command may still run"
    );
    ship.heard("m1", &json!({ "t": "alive" }));
    assert!(ship.next("m1").is_none());

    // Back again, it tells how the command ended: the record has that, though the agent has read its end.
    let end = json!({ "t": "done", "id": id, "code": 0 });
    let ended = || ship.state().book.log[0].ended.clone().unwrap();
    ship.heard("m2", &end);
    assert!(ended().starts_with("the connection was lost"));
    ship.heard("m1", &end);
    assert_eq!(ended(), "exit 0");
}

fn said(t: &str) -> Value {
    json!({ "t": t, "name": "studio", "os": "linux" })
}

/// On a joined computer: the ship's switch is on and the helper's hello went up.
fn joined_and_connected() -> Hub {
    let computer = Hub::new(Book::default(), None, |_| true);
    computer.told_to_ask(Some("en"));
    computer.came();
    computer.up(said("hello"));
    computer
}

fn wanted_here(computer: &Hub) -> Value {
    Hub::wanted(computer.state().book.computers.get(HERE))["ask"].clone()
}

/// A launcher that starts again, after a restart of the container too, comes by itself.
#[test]
fn a_computer_is_wanted_for_as_long_as_its_switch_is_on() {
    let ship = Hub::new(Book::default(), None, |_| true);
    ship.switch(HERE, true, "ru");
    assert_eq!(wanted_here(&ship), "ru");
    ship.heard(HERE, &said("hello"));
    assert_eq!(wanted_here(&ship), "ru");
    ship.switch(HERE, false, "ru");
    assert_eq!(wanted_here(&ship), Value::Null);
}

#[test]
fn a_joined_computer_stays_wanted_after_its_hello_until_the_switch_goes_off() {
    let computer = joined_and_connected();
    assert_eq!(wanted_here(&computer), "en");
    assert_eq!(computer.list()[0]["state"], "on");
    // Asked again by a ship that saw it start anew.
    computer.told_to_ask(Some("en"));
    assert_eq!(computer.list()[0]["state"], "on");
    computer.told_to_ask(None);
    assert_eq!(wanted_here(&computer), Value::Null);
}

/// The ship put the computer out: the helper is told `off`, which ends what runs, and one that stays on the line
/// says hello to its own installation next, where no switch is on.
#[test]
fn a_ship_that_ended_this_computer_ends_the_helper_and_leaves_it_unwanted() {
    let computer = joined_and_connected();
    computer.down(json!({ "t": "run", "id": "1", "command": "make", "stdin": false }));
    computer.ended();
    assert_eq!(computer.next(HERE).unwrap()["t"], "alive");
    assert_eq!(computer.next(HERE), Some(json!({ "t": "off" })));
    assert_eq!(wanted_here(&computer), Value::Null);

    computer.lost(HERE);
    computer.heard(HERE, &said("hello"));
    assert_eq!(computer.list()[0]["state"], "off");
    assert_eq!(computer.next(HERE), Some(json!({ "t": "off" })));
}

/// What the ship had to say to the computer went with it when it started anew.
#[test]
fn a_ship_that_started_anew_tells_a_joined_computer_that_its_switch_is_on() {
    let before = Hub::new(Book::default(), None, |_| true);
    before.switch("m1", true, "ru");
    let book = serde_json::to_value(&before.state().book).unwrap();
    let ship = Hub::new(serde_json::from_value(book).unwrap(), None, |_| true);
    // The poll of a computer does not say who it is: with nothing to say here no exchange would begin.
    let said = ship.carry("m1", &json!({ "got": 0, "lines": [] }), |_| {}).0;
    assert_eq!(
        said["lines"],
        json!([{ "n": 1, "line": { "t": "ask", "lang": "ru" } }])
    );
}

/// The computer that kept running still counts the lines of the ship before this one.
#[test]
fn a_ship_that_started_anew_goes_on_with_a_computer_that_did_not() {
    let before = Hub::new(Book::default(), None, |_| true);
    before.switch("m1", true, "ru");
    let computer = Hub::new(Book::default(), None, |_| true);
    let mut heard = Vec::new();
    let mut said = json!({ "got": 0, "lines": [] });
    // Three exchanges as shared/machines makes them: what the ship said last is taken, the answer goes up.
    let mut exchange = |ship: &Hub| {
        for _ in 0..3 {
            let take = |line: &Value| heard.push(line["t"].clone());
            let ours = computer.carry(SHIP, &said, take).0;
            said = ship.carry("m1", &ours, |_| {}).0;
        }
    };
    exchange(&before);
    let book = serde_json::to_value(&before.state().book).unwrap();
    let ship = Hub::new(serde_json::from_value(book).unwrap(), None, |_| true);
    exchange(&ship);
    ship.switch("m1", false, "ru");
    exchange(&ship);
    assert_eq!(heard, ["ask", "ask", "off", "ask"]);
}
