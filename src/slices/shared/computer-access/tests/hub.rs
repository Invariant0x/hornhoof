use super::*;

/// A laptop slept, or its network was gone: both programs live on, and what ran there with them.
#[test]
fn a_command_on_a_silent_computer_is_said_to_go_on_there_and_is_not_stopped() {
    let ship = Hub::new(Book::default(), |_| true);
    ship.heard(
        "m1",
        &json!({ "t": "hello", "name": "studio", "os": "linux" }),
    );
    let who = Holder {
        agent: "mira".into(),
    };
    let ask = Ask::Run {
        computer: "studio".into(),
        command: "make".into(),
        stdin: false,
        raw: false,
    };
    let (_, started) = ship.ask(&who, ask, "make".into());
    let id = started["id"].as_str().unwrap();
    assert_eq!(ship.next("m1").unwrap()["t"], "run");

    ship.state().computers.get_mut("m1").unwrap().heard = None;
    ship.sweep();
    let (_, said) = ship.ask(&who, Ask::Read { id: id.into() }, String::new());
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

/// On a joined computer: the ship asked, the person said yes, the helper's hello went up.
fn joined_with_a_yes() -> Hub {
    let computer = Hub::new(Book::default(), |_| true);
    computer.told_to_ask(Some("en"));
    computer.told_to_ask(None);
    computer.up(said("hello"));
    computer
}

/// The computer lets go of the ship, the helper stays on the line: at its next connection it says hello to its
/// own installation. That yes was given to the other ship.
#[test]
fn a_yes_given_to_another_ship_never_switches_on_this_installation() {
    let computer = joined_with_a_yes();
    computer.lost(HERE);
    computer.heard(HERE, &said("hello"));
    assert_eq!(computer.list()[0]["state"], "off");
    assert_eq!(computer.next(HERE), Some(json!({ "t": "off" })));
}

/// The ship put the computer out: the helper is told `off`, which ends what runs and takes the yes away, and a
/// window the ship asked for is not shown.
#[test]
fn a_ship_that_ended_this_computer_ends_the_helper_and_the_question() {
    let computer = joined_with_a_yes();
    computer.down(json!({ "t": "run", "id": "1", "command": "make", "stdin": false }));
    computer.ended();
    assert_eq!(computer.next(HERE).unwrap()["t"], "alive");
    assert_eq!(computer.next(HERE), Some(json!({ "t": "off" })));

    // Asked and not yet answered: the answer comes after the computer was put out.
    computer.told_to_ask(Some("en"));
    computer.ended();
    let state = computer.state();
    assert_eq!(Hub::wanted(state.book.computers.get(HERE))["ask"], Value::Null);
    drop(state);
    computer.lost(HERE);
    computer.heard(HERE, &said("hello"));
    assert_eq!(computer.list()[0]["state"], "off");
}
