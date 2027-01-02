use super::super::document::save;
use super::*;

const PC: &str = "pc";

fn vasya() -> Principal {
    Principal {
        id: "vasya".into(),
        name: "Vasya".into(),
        email: String::new(),
        owner: false,
    }
}

fn sub(id: &str, owner: &str, machine: &str) -> Value {
    json!({"id": id, "name": id, "provider": "Claude", "ownerId": owner,
        "machineId": machine, "profileId": id, "enabled": true})
}

/// The captain's crew, written before Vasya did anything.
fn crew() -> Value {
    json!({
        "members": [
            {"id": "captain", "kind": "human", "name": "Cap", "role": "Captain"},
            {"id": "mira", "kind": "agent", "name": "Mira", "role": "Engineer",
                "subscriptionId": "main", "machineId": "local"},
        ],
        "machines": [{"id": "local", "name": "Ship", "platform": "Docker", "online": true}],
        "subscriptions": [sub("main", "captain", "local")],
    })
}

/// What the rule of the record says of what `own` makes.
fn saved(old: &Value, sent: &Value) -> Result<Value, &'static str> {
    let computers = [(PC.to_owned(), "Tower".to_owned())];
    let writer = Principal {
        owner: true,
        ..vasya()
    };
    save(&writer, old, own(old, sent, &vasya(), &computers)).map(|change| change.value)
}

fn with(mut crew: Value, list: &str, row: Value) -> Value {
    crew[list].as_array_mut().unwrap().push(row);
    crew
}

#[test]
fn a_person_puts_their_subscription_on_their_own_computer_and_nothing_else() {
    let mut sent = with(crew(), "subscriptions", sub("v", "vasya", PC));
    // None of this is theirs to change.
    sent["subscriptions"][0]["name"] = json!("Taken");
    sent["members"][0]["name"] = json!("Other");
    sent["members"][1]["subscriptionId"] = json!("v");
    sent["machines"][0]["ownerId"] = json!("vasya");
    let next = saved(&crew(), &sent).unwrap();
    assert_eq!(
        next["subscriptions"],
        json!([sub("main", "captain", "local"), sub("v", "vasya", PC)])
    );
    assert_eq!(next["members"][0]["name"], "Cap");
    assert_eq!(next["members"][1]["subscriptionId"], "main");
    assert_eq!(next["members"][2]["id"], "vasya");
    assert!(next["machines"][0].get("ownerId").is_none());
    assert_eq!(next["machines"][1]["ownerId"], "vasya");
    // Nor on the captain's computer.
    let abroad = with(crew(), "subscriptions", sub("v", "vasya", "local"));
    assert!(saved(&crew(), &abroad).is_err());
}

#[test]
fn their_agents_follow_their_subscription_and_never_onto_anothers() {
    let mut old = saved(
        &crew(),
        &with(crew(), "subscriptions", sub("v", "vasya", PC)),
    )
    .unwrap();
    old = with(
        old,
        "members",
        json!({"id": "kai", "kind": "agent", "name": "Kai", "role": "Scout",
            "subscriptionId": "v", "machineId": PC}),
    );
    let kai = |crew: &Value| crew["members"].as_array().unwrap().last().unwrap().clone();
    let last = old["members"].as_array().unwrap().len() - 1;
    let mut onto = old.clone();
    onto["members"][last]["subscriptionId"] = json!("main");
    onto["members"][last]["machineId"] = json!("local");
    assert_eq!(kai(&saved(&old, &onto).unwrap())["subscriptionId"], "v");
    // Taking their subscription away leaves the agent with none.
    let mut gone = old.clone();
    gone["subscriptions"] = json!([sub("main", "captain", "local")]);
    let freed = &mut gone["members"][last];
    freed.as_object_mut().unwrap().remove("subscriptionId");
    let next = saved(&old, &gone).unwrap();
    assert!(kai(&next).get("subscriptionId").is_none());
    assert_eq!(
        next["subscriptions"],
        json!([sub("main", "captain", "local")])
    );
}

#[test]
fn a_hire_that_waits_on_a_subscription_taken_away_is_unfit() {
    let on = |id: &str| json!({"person": {"id": format!("new-{id}"), "subscriptionId": id}});
    let mut old = with(crew(), "subscriptions", sub("v", "vasya", PC));
    old["hiring"] = json!([on("v"), on("main")]);
    let unfit = |sent: &Value| {
        let next = own(&old, sent, &vasya(), &[(PC.to_owned(), "Tower".to_owned())]);
        [0, 1].map(|at| next["hiring"][at]["unfit"] == true)
    };
    assert_eq!(unfit(&old), [false, false]);
    assert_eq!(unfit(&crew()), [true, false]);

    // Signed in anew, the subscription takes its hire along; another's hire stays as it was.
    let mut anew = old.clone();
    for row in anew["subscriptions"].as_array_mut().unwrap() {
        row["profileId"] = json!("anew");
    }
    let next = own(
        &old,
        &anew,
        &vasya(),
        &[(PC.to_owned(), "Tower".to_owned())],
    );
    assert_eq!(next["hiring"][0]["profileId"], "anew");
    assert!(next["hiring"][1].get("profileId").is_none());
}

#[test]
fn only_the_captain_turns_the_game_mode() {
    let mut off = crew();
    off["gameMode"] = json!(false);
    assert_eq!(
        save(&vasya(), &crew(), off.clone()).err(),
        Some("Only the owner can change the crew")
    );
    // What a member saves of their own keeps the captain's choice.
    assert!(saved(&crew(), &off).unwrap().get("gameMode").is_none());
    assert_eq!(saved(&off, &crew()).unwrap()["gameMode"], false);
}
