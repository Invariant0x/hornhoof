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
        task: None,
        line: "one".into(),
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
