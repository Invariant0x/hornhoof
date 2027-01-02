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
use base64::{Engine, engine::general_purpose::STANDARD};

fn a_hub() -> Hub {
    Hub::new(Book::default(), None, |_| true)
}

fn hello(hub: &Hub) {
    hub.heard(
        HERE,
        &json!({ "t": "hello", "name": "studio", "os": "linux" }),
    );
}

fn run(hub: &Hub, agent: &str) -> Said {
    let ask = Ask::Run {
        computer: "studio".into(),
        command: "echo hi".into(),
        stdin: false,
        raw: false,
    };
    hub.ask(agent, ask, "echo hi".into())
}

fn signed_in(id: &str) -> Extension<Access> {
    let user = app_core::access::Principal {
        id: id.into(),
        name: id.into(),
        email: format!("{id}@example.test"),
        owner: id == "captain",
    };
    Extension(Access {
        user: Some(user),
        external: false,
        begin: Arc::new(|_| None),
        end: Arc::new(String::new),
    })
}

/// The page takes an empty answer only by its code: with 200 the card said "did not change" beside a switch that did.
#[tokio::test]
async fn a_flip_that_worked_says_that_nothing_follows() {
    let said = Switch {
        machine: HERE.into(),
        on: true,
        lang: "en".into(),
    };
    let status = flip(State(Arc::new(a_hub())), signed_in("captain"), Json(said)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[test]
fn a_switch_works_once_the_helper_has_come_and_ends_from_either_side() {
    let hub = a_hub();
    assert!(hub.switch(HERE, true, "en"));
    assert_eq!(hub.list()[0]["state"], "asked");
    assert_eq!(hub.list()[0]["late"], false);
    assert_eq!(run(&hub, "mira").0, 409);

    hello(&hub);
    assert_eq!(hub.list()[0]["state"], "on");
    let (status, started) = run(&hub, "mira");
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
    let (_, said) = hub.ask("mira", read, String::new());
    assert_eq!(said, json!({ "data": "aGkK", "done": true, "code": 0 }));

    let id = run(&hub, "mira").1["id"].as_str().unwrap().to_owned();
    hub.next(HERE);
    hub.switch(HERE, false, "en");
    assert_eq!(hub.next(HERE).unwrap(), json!({ "t": "off" }));
    let (_, said) = hub.ask("mira", Ask::Read { id }, String::new());
    assert_eq!(said["error"], "access was turned off");
    assert_eq!(run(&hub, "mira").0, 409);
    // A helper that comes while the switch is off is told so, and stays off.
    hub.lost(HERE);
    hello(&hub);
    assert_eq!(hub.next(HERE).unwrap(), json!({ "t": "off" }));
    assert_eq!(hub.list()[0]["state"], "off");
}

#[test]
fn another_agent_reads_nothing() {
    let hub = a_hub();
    hub.switch(HERE, true, "en");
    hello(&hub);
    let id = run(&hub, "mira").1["id"].as_str().unwrap().to_owned();
    hub.next(HERE);
    let read = Ask::Read { id: id.clone() };
    assert_eq!(hub.ask("ivo", read, String::new()).0, 409);
}

#[test]
fn a_command_for_a_computer_that_went_away_is_never_sent_later() {
    let ship = a_hub();
    let hello = json!({ "t": "hello", "name": "studio", "os": "linux" });
    ship.switch("m1", true, "en");
    assert_eq!(ship.next("m1").unwrap()["t"], "ask");
    ship.heard("m1", &hello);
    let id = run(&ship, "mira").1["id"]
        .as_str()
        .unwrap()
        .to_owned();
    ship.heard("m1", &hello);
    let (said, _) = ship.carry("m1", &json!({ "got": 0, "lines": [] }), |_| {});
    assert_eq!(said["lines"], json!([{ "n": 2, "line": { "t": "alive" } }]));
    let (_, said) = ship.ask("mira", Ask::Read { id }, String::new());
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
    let node = json!({ "boot": node.boot });
    ship.carry("m1", &said(&node, 0), |_| {});
    let confirmed = ship.carry("m1", &said(&node, 1), |_| {});
    assert_eq!(confirmed.0["lines"], json!([]));
}

#[test]
fn a_refusal_says_whether_the_switch_is_off_or_the_computer_has_not_answered() {
    let hub = a_hub();
    let refusal = || run(&hub, "mira").1["error"].as_str().unwrap().to_owned();
    assert_eq!(refusal(), "No computer is named studio.");
    hello(&hub);
    assert_eq!(
        refusal(),
        "Full access to studio is off: a person turns it on with the switch on its card."
    );
    hub.switch(HERE, true, "en");
    assert_eq!(
        refusal(),
        "Full access to studio is on, but the computer has not answered yet."
    );
}

#[test]
fn a_hello_with_the_switch_off_is_told_off_also_on_a_joined_computer() {
    let ship = a_hub();
    ship.heard("m1", &json!({ "t": "hello", "name": "studio", "os": "linux" }));
    assert_eq!(ship.next("m1"), Some(json!({ "t": "off" })));
    assert_eq!(ship.list()[1]["state"], "off");
}

#[test]
fn a_joined_computer_without_a_helper_is_listed_by_the_name_the_ship_has() {
    let ship = a_hub();
    hello(&ship);
    let named = |machine: &str| {
        let ask = json!({ "machine": machine, "name": "studio", "got": 0, "lines": [] });
        helper::carry(&ship, &ask);
    };
    named("m1");
    // Another of the same name is told apart; the card's own name is not shadowed.
    assert_eq!(
        run::computers(&ship.list())["done"],
        r#"[{"access":"off","name":"studio","os":"linux"},{"access":"off","name":"studio 2","os":""}]"#
    );
    ship.switch("m1", true, "en");
    assert_eq!(ship.list()[1]["state"], "asked");
    ship.forget("m1");
    assert_eq!(ship.list().len(), 1);
}

#[test]
fn a_joined_computer_that_started_anew_is_asked_again_while_the_switch_is_on() {
    let ship = a_hub();
    ship.switch("m1", true, "en");
    ship.heard("m1", &json!({ "t": "hello", "name": "studio", "os": "linux" }));
    let heard = |boot: &str, got: u64| json!({ "boot": boot, "got": got, "lines": [] });
    ship.carry("m1", &heard("first", 0), |_| {});
    ship.carry("m1", &heard("first", 1), |_| {});
    ship.carry("m1", &heard("second", 0), |_| {});
    let said = ship.carry("m1", &heard("second", 0), |_| {}).0;
    assert_eq!(said["lines"][0]["line"], json!({ "t": "ask", "lang": "en" }));
}

/// What the ship says reaches the switch of the joined computer, also when no helper is there to hear it.
#[test]
fn an_off_of_the_ship_turns_the_switch_of_the_joined_computer_off() {
    let node = a_hub();
    let lines = |n: u64, line: Value| json!({ "got": 0, "lines": [{ "n": n, "line": line }] });
    helper::carry(&node, &lines(1, json!({ "t": "ask", "lang": "ru" })));
    assert_eq!(node.list()[0]["state"], "asked");
    helper::carry(&node, &lines(2, json!({ "t": "off" })));
    assert_eq!(node.list()[0]["state"], "off");
}

#[test]
fn a_book_of_an_older_version_is_read() {
    let old = br#"{"computers":{"":{"on":false,"allowed":false,"owed":true,"name":"studio","os":"linux"}}}"#;
    let book: Book = serde_json::from_slice(old).unwrap();
    assert_eq!(book.computers[HERE].name, "studio");
}

/// A stand-in for the computer `studio`: it ends each command with what it was given as input, or `hi`.
fn answers(hub: &Arc<Hub>) -> std::thread::JoinHandle<()> {
    let hub = hub.clone();
    std::thread::spawn(move || {
        let mut given = Vec::new();
        let (id, stdin) = loop {
            let Some(line) = hub.next(HERE) else {
                std::thread::sleep(std::time::Duration::from_millis(5));
                continue;
            };
            if line["t"] == "run" {
                let id = line["id"].as_str().unwrap().to_owned();
                if line["stdin"] != true {
                    break (id, false);
                }
                given.clear();
                continue;
            }
            if line["t"] == "in" {
                given.extend(STANDARD.decode(line["data"].as_str().unwrap()).unwrap());
                if line["more"] == false {
                    break (line["id"].as_str().unwrap().to_owned(), true);
                }
            }
        };
        let out = if stdin { given } else { b"hi".to_vec() };
        hub.heard(HERE, &json!({ "t": "out", "id": id, "data": STANDARD.encode(out) }));
        hub.heard(HERE, &json!({ "t": "done", "id": id, "code": 0 }));
    })
}

fn tool(hub: &Arc<Hub>, input: Value) -> (Value, Vec<u8>) {
    let laid = std::sync::Mutex::new(Vec::new());
    let said = run::run(
        &input,
        |who, ask| hub.ask(who, ask, "logged".into()),
        |_, name, bytes| {
            laid.lock().unwrap().extend_from_slice(bytes);
            Ok(format!("/work/{name}"))
        },
        |_, _| Ok(("in.txt".into(), vec![7u8; hub::PIECE + 1])),
        || false,
    );
    let laid = laid.into_inner().unwrap();
    (said, laid)
}

#[test]
fn a_tool_runs_a_command_and_files_go_in_and_out_of_it() {
    let hub = Arc::new(a_hub());
    let command = |more: Value| {
        let mut input = json!({ "agent": "mira", "computer": "studio", "command": "cat" });
        for (key, value) in more.as_object().unwrap() {
            input[key] = value.clone();
        }
        input
    };
    // No such computer yet: nothing is run.
    assert!(tool(&hub, command(json!({}))).0["refused"].is_string());
    assert_eq!(run::computers(&hub.list())["done"], "[]");

    hub.switch(HERE, true, "en");
    hello(&hub);
    assert_eq!(
        run::computers(&hub.list())["done"],
        r#"[{"access":"on","name":"studio","os":"linux"}]"#
    );
    while hub.next(HERE).is_some() {}
    let helper = answers(&hub);
    assert_eq!(tool(&hub, command(json!({}))).0["done"], "hi\nexit 0");
    helper.join().unwrap();

    let helper = answers(&hub);
    let (said, laid) = tool(&hub, command(json!({ "input": "/work/in.txt", "output": "copy" })));
    helper.join().unwrap();
    assert_eq!(said["done"], "/work/copy");
    assert_eq!(laid, vec![7u8; hub::PIECE + 1]);
    assert_eq!(hub.record(HERE)[0]["agent"], "mira");
}

#[test]
fn a_long_output_says_it_is_cut_and_a_broken_call_stops_the_command() {
    let hub = Arc::new(a_hub());
    hub.switch(HERE, true, "en");
    hello(&hub);
    while hub.next(HERE).is_some() {}
    let input = json!({ "agent": "mira", "computer": "studio", "command": "cat" });
    let run = |broken: bool| {
        run::run(
            &input,
            |who, ask| hub.ask(who, ask, "logged".into()),
            |_, _, _| Err("not laid"),
            |_, _| Err("not taken"),
            move || broken,
        )
    };
    let broke = run(true);
    assert!(broke["refused"].as_str().unwrap().contains("stopped"), "{broke}");
    assert_eq!(hub.record(HERE)[0]["ended"], "stopped");
    while hub.next(HERE).is_some() {}

    let helper = {
        let hub = hub.clone();
        std::thread::spawn(move || {
            let id = loop {
                match hub.next(HERE) {
                    Some(line) if line["t"] == "run" => break line["id"].clone(),
                    _ => std::thread::sleep(std::time::Duration::from_millis(5)),
                }
            };
            let out = STANDARD.encode(vec![b'x'; 9 * 1024]);
            hub.heard(HERE, &json!({ "t": "out", "id": id, "data": out }));
            hub.heard(HERE, &json!({ "t": "done", "id": id, "code": 0 }));
        })
    };
    let said = run(false);
    helper.join().unwrap();
    let said = said["done"].as_str().unwrap();
    assert!(said.starts_with("[The beginning is cut off"), "{said}");
    let kept = format!("\n{}\nexit 0", "x".repeat(8 * 1024));
    assert!(said.ends_with(&kept), "the last 8 KB are told");
}

/// An output that could never be laid is not held whole first: the command is stopped where it passes the limit.
#[test]
fn an_output_past_the_limit_of_a_file_stops_the_command() {
    let asked = std::cell::Cell::new(0usize);
    let stopped = std::cell::Cell::new(false);
    let input = json!({ "agent": "mira", "computer": "studio", "command": "cat", "output": "copy" });
    let said = run::run(
        &input,
        |_, ask| match ask {
            Ask::Run { .. } => (200, json!({ "id": "1" })),
            Ask::Read { .. } => {
                asked.set(asked.get() + 1);
                assert!(asked.get() <= 100, "the output is read without end");
                let data = STANDARD.encode(vec![0u8; 1 << 20]);
                (200, json!({ "data": data, "done": false }))
            }
            Ask::Stop { .. } => {
                stopped.set(true);
                (200, json!({}))
            }
            Ask::In { .. } => (200, json!({})),
        },
        |_, _, _| panic!("nothing is laid"),
        |_, _| panic!("there is no input"),
        || false,
    );
    assert!(said["refused"].as_str().unwrap().contains("20 MB"));
    assert!(stopped.get());
    assert_eq!(asked.get(), 21);
}

#[test]
fn a_large_streaming_input_does_not_overflow_unread_output() {
    let hub = Arc::new(a_hub());
    hub.switch(HERE, true, "en");
    hello(&hub);
    while hub.next(HERE).is_some() {}

    let payload: Vec<u8> = (0..15 * 1024 * 1024).map(|i| (i % 251) as u8).collect();
    let helper = {
        let hub = hub.clone();
        std::thread::spawn(move || {
            loop {
                let Some(line) = hub.next(HERE) else {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                    continue;
                };
                match line["t"].as_str() {
                    Some("in") => {
                        let id = line["id"].clone();
                        hub.heard(HERE, &json!({ "t": "out", "id": id, "data": line["data"] }));
                        if line["more"] == false {
                            hub.heard(HERE, &json!({ "t": "done", "id": id, "code": 0 }));
                            break;
                        }
                    }
                    Some("stop") => break,
                    _ => {}
                }
            }
        })
    };

    let laid = std::sync::Mutex::new(Vec::new());
    let input = json!({
        "agent": "mira",
        "computer": "studio",
        "command": "cat",
        "input": "/work/big",
        "output": "copy",
    });
    let given = payload.clone();
    let said = run::run(
        &input,
        |who, ask| hub.ask(who, ask, "logged".into()),
        |_, name, bytes| {
            laid.lock().unwrap().extend_from_slice(bytes);
            Ok(format!("/work/{name}"))
        },
        |_, _| Ok(("big".into(), given.clone())),
        || false,
    );
    helper.join().unwrap();

    let laid = laid.into_inner().unwrap();
    assert_eq!(said["done"], "/work/copy", "{said}");
    assert_eq!(laid.len(), payload.len());
    assert_eq!(laid, payload);
}

/// Nothing is confirmed on the computer: a switch anybody could flip would open the captain's own.
#[tokio::test]
async fn the_captain_turns_any_switch_and_a_member_that_of_the_computer_they_added() {
    let hub = Arc::new(a_hub());
    let (olga, captains) = ("ab".repeat(32), "cd".repeat(32));
    for (machine, owner) in [(&olga, "olga"), (&captains, "captain")] {
        let told = json!({ "name": owner, "owner": owner, "got": 0, "lines": [] });
        hub.carry(machine, &told, |_| {});
    }
    let turn = async |who: &str, machine: &str| {
        let (machine, lang) = (machine.to_owned(), "en".to_owned());
        let said = Json(Switch { machine, on: true, lang });
        flip(State(hub.clone()), signed_in(who), said).await
    };
    let seen = async |who: &str| {
        let Json(said) = screen(State(hub.clone()), signed_in(who)).await;
        said["computers"].as_array().unwrap().len()
    };
    assert_eq!(turn("olga", HERE).await, StatusCode::FORBIDDEN);
    assert_eq!(turn("olga", &captains).await, StatusCode::FORBIDDEN);
    assert_eq!(turn("pavel", &olga).await, StatusCode::FORBIDDEN);
    assert_eq!((seen("olga").await, seen("pavel").await, seen("captain").await), (1, 0, 3));
    let log = async |machine: &str| {
        let of = Query(Of { machine: machine.to_owned() });
        record(State(hub.clone()), signed_in("olga"), of).await.is_ok()
    };
    assert!(log(&olga).await && !log(&captains).await && !log(HERE).await);
    assert_eq!(turn("olga", &olga).await, StatusCode::NO_CONTENT);
    for machine in [HERE, &olga, &captains] {
        assert_eq!(turn("captain", machine).await, StatusCode::NO_CONTENT);
    }
}

/// No helper has come: the agent is told that the switch is off, not that there is no such computer.
#[test]
fn the_ships_own_computer_goes_by_its_name_before_its_helper_comes() {
    let hub = Hub::new(Book::default(), Some("studio".into()), |_| true);
    let said = run::computers(&hub.list())["done"].to_string();
    assert!(said.contains("studio") && said.contains("off"), "{said}");
    let (status, no) = run(&hub, "mira");
    assert_eq!(status, 409);
    assert!(no["error"].as_str().unwrap().starts_with("Full access to studio is off"), "{no}");
}
