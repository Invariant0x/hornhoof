//! What the other slices and the agents get: the shapes of the operations and the words of the two tools.

use super::super::api::stand_in::{FILE, agent, person, rig};
use super::{OperationError, answer, read};
use app_platform::documents::crew_principal;
use serde_json::{Value, json};

#[test]
fn an_agent_writes_and_looks_up_what_was_written_before() {
    let rig = rig("tools");
    let anna = agent("anna");
    let tool = |op: &str, input: Value| answer(&rig.chat, &anna, op, input).unwrap();
    let line = format!("Look\n[[hh-file:{FILE}:7:application/pdf:plan.pdf]]");
    rig.send(&person("captain"), "anna", &line).unwrap();
    // The server puts the name of the agent beside what the agent said.
    let sent = tool(
        "mail.write",
        json!({"outgoing_id": "o1", "address_ref": "ivan", "text": "Read it", "agent": "anna"}),
    );
    assert_eq!(sent, json!({"done": "Sent."}));
    let read = tool("read_letters", json!({"with": "Ivan", "agent": "anna"}));
    let read: Value = serde_json::from_str(read["done"].as_str().unwrap()).unwrap();
    let words = |n: usize| (&read["letters"][n]["from"], &read["letters"][n]["text"]);
    assert_eq!(words(0), (&json!("Ivan"), &json!("Look\nplan.pdf")));
    assert_eq!(words(1), (&json!("Anna"), &json!("Read it")));
    assert_eq!(read["more"], false);
    let before = json!({"with": "Ivan", "before": read["letters"][1]["at"]});
    let read = tool("read_letters", before)["done"].clone();
    assert!(!read.as_str().unwrap().contains("Read it"));
    let refused = tool(
        "mail.write",
        json!({"outgoing_id": "o2", "address_ref": "Nobody", "text": "Hello?"}),
    );
    assert_eq!(
        refused,
        json!({"refused": "nobody aboard and no group is called Nobody; the groups: Lounge"})
    );
}

#[test]
fn the_operations_keep_their_shapes() {
    let rig = rig("operations");
    let ask = |who: &str, op: &str, input: Value| {
        let who = match who {
            "schedules" => crew_principal("schedules", "Schedules"),
            "anna" => agent("anna"),
            person_id => person(person_id),
        };
        answer(&rig.chat, &who, op, input)
    };
    let sent = ask(
        "schedules",
        "send",
        json!({"to": "anna", "id": "s1", "text": "It is nine"}),
    )
    .unwrap();
    assert_eq!(
        (&sent["letter"]["id"], &sent["letter"]["to"]),
        (&json!("s1"), &json!(["anna"]))
    );
    let unread =
        |from: &str| ask("schedules", "unread", json!({"from": from, "to": "anna"})).unwrap();
    assert_eq!(
        (unread("schedules"), unread("world")),
        (
            json!({"unread": true, "busy": false}),
            json!({"unread": false, "busy": false})
        )
    );
    let one = |id: &str| {
        let asked = json!({"from": "schedules", "to": "anna", "id": id});
        ask("schedules", "unread", asked).unwrap()["unread"].clone()
    };
    assert_eq!((one("s1"), one("s2")), (json!(true), json!(false)));
    ask("boris", "send", json!({"to": ["bob"], "text": "Hello"})).unwrap();
    let page = ask("boris", "letters", json!({"after": 0})).unwrap();
    assert_eq!(
        (&page["letters"][0]["text"], &page["more"]),
        (&json!("Hello"), &json!(false))
    );
    let groups = ask("vera", "groups", json!({})).unwrap();
    assert_eq!(groups["groups"][1]["name"], "Sales");
    let reach = ask("boris", "reach", json!({})).unwrap();
    assert_eq!(
        reach,
        json!({"agents": [{"id": "bob", "name": "Bob"}], "orchestrator": null})
    );
    let reach = ask("captain", "reach", json!({"agent": "anna"})).unwrap();
    assert_eq!(
        reach,
        json!({"agents": [{"id": "anna", "name": "Anna"}], "orchestrator": "anna"})
    );
    assert_eq!(
        ask("anna", "askers", json!({"agent": "anna"})).unwrap(),
        json!({"people": []})
    );
    assert_eq!(
        ask("schedules", "waiting", json!({})).unwrap(),
        json!({"agents": []})
    );
    let refused = ask("boris", "send", json!({"to": "anna", "text": "Hi"}));
    assert_eq!(refused, Err(OperationError::Forbidden));
    let refused = ask("captain", "send", json!({"to": "nobody", "text": "Hi"}));
    assert_eq!(refused, Err(OperationError::Invalid("letter")));
}

#[test]
fn an_agent_answers_a_letter_once_and_its_files_become_files_of_the_project() {
    let rig = rig("write");
    let anna = agent("anna");
    let write = |input: Value| answer(&rig.chat, &anna, "mail.write", input).unwrap();
    rig.send(&person("vera"), "group:dept-1", "How is it?")
        .unwrap();
    let answered = json!({
        "outgoing_id": "out-1", "reply_ref": "group:crew", "reply_to": ["x"], "text": "@Vera done",
        "files": [{"name": "report.pdf", "data_b64": "JVBERg=="}],
    });
    for _ in 0..2 {
        assert_eq!(write(answered.clone()), json!({"done": "Sent."}));
    }
    let talk = rig.words(&person("vera"), Some("group:crew"));
    let line = format!("@Vera done\n[[hh-file:{FILE}:7:application/pdf:{FILE}]]");
    assert_eq!(talk, [line]);
    let ops: Vec<_> = rig
        .ship
        .media
        .lock()
        .unwrap()
        .iter()
        .map(|(op, _)| op.clone())
        .collect();
    assert_eq!(&ops[..2], ["keep", "hand"]);
    for input in [
        json!({"outgoing_id": "out-2", "text": "To whom?"}),
        json!({"outgoing_id": "out-3", "text": "Both", "reply_ref": "vera", "address_ref": "vera"}),
    ] {
        assert_eq!(
            write(input),
            json!({"refused": "say either reply_ref or address_ref"})
        );
    }
}

#[test]
fn an_agent_puts_a_reaction_on_one_letter_and_its_answer_names_what_it_answers() {
    let rig = rig("reaction");
    let anna = agent("anna");
    let write = |input: Value| answer(&rig.chat, &anna, "mail.write", input).unwrap();
    rig.send(&person("captain"), "anna", "Ready?").unwrap();
    let base = json!({"outgoing_id": "r1", "reply_ref": "captain", "reply_to": ["a", "b"]});
    let mut two = base.clone();
    two["reaction"] = json!({"emoji": "👍"});
    assert!(write(two)["refused"].is_string());
    let mut one = base.clone();
    one["reply_to"] = json!(["a"]);
    one["reaction"] = json!({"emoji": "👍"});
    assert_eq!(write(one), json!({"done": "Sent."}));
    let mut words = base.clone();
    words["outgoing_id"] = json!("r2");
    words["text"] = json!("yes");
    assert_eq!(write(words), json!({"done": "Sent."}));
    let letters = rig.page(&person("captain"), Default::default()).0;
    let kept: Vec<_> = letters
        .iter()
        .map(|l| (l.text.as_str(), l.on.as_deref(), l.reaction))
        .collect();
    assert_eq!(
        kept,
        [
            ("Ready?", None, false),
            ("👍", Some("a"), true),
            ("yes", Some("b"), false)
        ]
    );
}

#[tokio::test]
async fn an_agent_makes_a_group_and_says_anew_who_is_in_it() {
    let rig = rig("agents-group");
    let set = |group: Value| answer(&rig.chat, &agent("anna"), "set_group", group).unwrap();
    let groups = || {
        let said = rig.chat.groups(&person("captain")).unwrap();
        said["groups"].as_array().unwrap().clone()
    };
    set(json!({ "name": "Launch", "members": ["Bob"] }));
    let made = groups().pop().unwrap();
    assert_eq!(made["members"], json!(["anna", "bob"]));
    set(json!({ "name": "launch", "members": ["Sales"] }));
    let anew = groups().pop().unwrap();
    assert_eq!(
        (&anew["id"], &anew["members"]),
        (&made["id"], &json!(["anna", "bob", "carl"]))
    );
    assert_eq!(groups().len(), 3);
    // A group made without the captain is not found: the agent makes a new one and that one stays.
    // Anna writes to Vera first: a member writes to who wrote to them.
    rig.send(&agent("anna"), "vera", "Hello").unwrap();
    let own = json!({ "name": "Own", "members": ["anna"] });
    let own = read(own).unwrap();
    rig.chat.make_group(&person("vera"), own).unwrap();
    set(json!({ "name": "Own", "members": ["Bob"] }));
    let theirs = || rig.chat.groups(&person("vera")).unwrap();
    assert!(theirs().to_string().contains("\"Own\""), "{}", theirs());
    assert_eq!(groups().len(), 4);
    let said = set(json!({ "name": "Sales", "members": [] }));
    assert_eq!(
        said,
        json!({ "refused": "that group follows the crew and its departments" })
    );
    rig.send_as(&person("vera"), "anna", "Regroup", Some("l1"))
        .unwrap();
    rig.chat.deliver("anna").await;
    rig.chat.written("anna", "l1");
    set(json!({ "name": "Launch", "members": ["Anna"] }));
    assert_eq!(groups()[2]["members"], json!(["anna", "bob", "carl"]));
    assert!(theirs().to_string().contains("\"Launch\""), "{}", theirs());
}

#[tokio::test]
async fn the_lounge_is_one_by_its_name_in_every_language() {
    let rig = rig("one-lounge");
    let anna = agent("anna");
    let set = |group: Value| answer(&rig.chat, &anna, "set_group", group).unwrap();
    let look = |name: &str| answer(&rig.chat, &anna, "read_letters", json!({ "with": name })).unwrap();
    for name in ["Lounge", "курилка", "Sala de descanso"] {
        assert!(look(name)["done"].is_string(), "{name}");
        assert!(set(json!({ "name": name }))["refused"].is_string(), "{name}");
    }
    // Nor does a person make a second one.
    let second = read(json!({ "name": "Lounge", "members": ["anna"] })).unwrap();
    assert!(rig.chat.make_group(&person("captain"), second).is_err());
    // One made before is the one that gets another name; on a Russian ship too the letters go to the common room.
    let second = json!({ "id": "room-1", "name": "Lounge", "members": ["anna"], "people": ["captain"] });
    let second = read(second).unwrap();
    let kept = rig.chat.with(|log, _| {
        log.state.groups.push(second);
        Ok(())
    });
    kept.unwrap();
    for locale in ["en", "ru"] {
        rig.ship.crew.lock().unwrap()["locale"] = locale.into();
        let said = rig.send(&anna, "Lounge", "Hello").unwrap();
        assert_eq!(said.to, ["group:crew"], "{locale}");
    }
    let renamed = set(json!({ "name": "Lounge", "to": "Plan" }));
    assert!(renamed["done"].as_str().unwrap().starts_with("Group Plan:"), "{renamed}");
    assert!(set(json!({ "name": "Plan", "to": "Курилка" }))["refused"].is_string());
}

#[tokio::test]
async fn an_agent_renames_a_group_and_its_members_stay() {
    let rig = rig("agents-group-name");
    let set = |group: Value| answer(&rig.chat, &agent("anna"), "set_group", group).unwrap();
    let groups = || {
        let said = rig.chat.groups(&person("captain")).unwrap();
        said["groups"].as_array().unwrap().clone()
    };
    set(json!({ "name": "Launch", "members": ["Bob"] }));
    set(json!({ "name": "Own", "members": ["Bob"] }));
    let made = groups()[2].clone();
    let said = set(json!({ "name": "launch", "to": "Release" }));
    assert!(
        said["done"].as_str().unwrap().starts_with("Group Release:"),
        "{said}"
    );
    let renamed = groups()[2].clone();
    assert_eq!(renamed["id"], made["id"]);
    assert_eq!(
        (&renamed["name"], &renamed["members"]),
        (&json!("Release"), &made["members"])
    );
    // Said anew with nobody named, its members stay too.
    set(json!({ "name": "Release" }));
    assert_eq!(groups()[2]["members"], made["members"]);
    for bad in [
        json!({ "name": "Nothing", "to": "X" }),
        json!({ "name": "Release", "to": "own" }),
        json!({ "name": "Release", "to": " " }),
        json!({ "name": "Sales", "to": "Shop" }),
    ] {
        assert!(set(bad.clone())["refused"].is_string(), "{bad}");
    }
    assert_eq!(groups().len(), 4);
}
