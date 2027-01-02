//! F45: the threshold's and reserve's rules in the crew record, and the server's moves. Usage is what the
//! providers slice would answer, given by hand: no CLI, no clock.
use super::super::save;
use super::*;
use serde_json::json;

fn owner() -> Principal {
    Principal {
        id: "captain".into(),
        name: "Captain".into(),
        email: String::new(),
        owner: true,
    }
}

fn crew() -> Value {
    let sub = |id: &str, profile: &str, provider: &str| {
        json!({"id": id, "name": id, "provider": provider, "ownerId": "captain",
            "machineId": "local", "profileId": profile, "enabled": true})
    };
    let mut main = sub("main", "p1", "Claude");
    main["cap"] = json!(50);
    main["reserveId"] = json!("spare");
    json!({
        "members": [
            {"id": "captain", "name": "Captain", "role": "Owner", "kind": "human"},
            {"id": "mira", "name": "Mira", "role": "Officer", "kind": "agent",
                "subscriptionId": "main", "model": "sonnet", "effort": "high"}
        ],
        "machines": [{"id": "local", "name": "Home"}],
        "subscriptions": [main, sub("spare", "p2", "Claude"), sub("third", "p3", "Codex")]
    })
}

fn usage(main: Option<f64>, spare: Option<f64>) -> Usages {
    let known = |percent| Usage {
        confirmed: true,
        figures: true,
        percent,
    };
    Usages::from([("p1".into(), known(main)), ("p2".into(), known(spare))])
}

fn mira(crew: &Value) -> &Value {
    &crew["members"][1]
}

fn write(old: &Value, value: Value) -> Result<Value, &'static str> {
    save(&owner(), old, value).map(|change| change.value)
}

#[test]
fn an_agent_moves_to_the_reserve_and_returns_only_when_its_own_is_known_to_be_below() {
    let home = crew();
    assert_eq!(moved(&home, "local", &usage(Some(49.0), Some(0.0))), None);
    assert_eq!(moved(&home, "local", &usage(None, Some(0.0))), None);
    let away = moved(&home, "local", &usage(Some(50.0), Some(99.0))).unwrap();
    assert_eq!(mira(&away)["subscriptionId"], "spare");
    assert_eq!(mira(&away)["homeSubscriptionId"], "main");
    assert_eq!(
        mira(&away)["model"],
        "sonnet",
        "the same provider keeps the choice"
    );

    // No flapping and no second hop: the reserve full, the agent waits there.
    for known in [usage(Some(50.0), Some(1.0)), usage(None, Some(100.0))] {
        assert_eq!(moved(&away, "local", &known), None);
    }
    let back = moved(&away, "local", &usage(Some(49.0), Some(100.0))).unwrap();
    assert_eq!(mira(&back)["subscriptionId"], "main");
    assert!(mira(&back).get("homeSubscriptionId").is_none());
}

#[test]
fn a_spent_unknown_or_unusable_reserve_takes_nobody() {
    let home = crew();
    assert_eq!(moved(&home, "local", &usage(Some(60.0), Some(100.0))), None);
    assert_eq!(moved(&home, "local", &usage(Some(60.0), None)), None);
    let mut off = home.clone();
    off["subscriptions"][1]["enabled"] = json!(false);
    assert_eq!(moved(&off, "local", &usage(Some(60.0), Some(0.0))), None);
    let mut unconfirmed = usage(Some(60.0), Some(0.0));
    unconfirmed.get_mut("p2").unwrap().confirmed = false;
    assert_eq!(moved(&home, "local", &unconfirmed), None);
    // An API or a local model tells no usage: nothing says it is spent.
    let mut untold = usage(Some(60.0), None);
    untold.get_mut("p2").unwrap().figures = false;
    assert!(moved(&home, "local", &untold).is_some());
}

#[test]
fn another_provider_takes_no_model_along_and_others_are_not_touched() {
    let mut home = crew();
    home["subscriptions"][0]["reserveId"] = json!("third");
    let known = Usage {
        confirmed: true,
        figures: true,
        percent: Some(0.0),
    };
    let mut full = usage(Some(60.0), None);
    full.insert("p3".into(), known);
    let away = moved(&home, "local", &full).unwrap();
    assert!(mira(&away).get("model").is_none() && mira(&away).get("effort").is_none());
    // The models of these differ from plan to plan, so even the same provider takes none along.
    for provider in ["Codex", "ChatGPT", "Antigravity", "Grok"] {
        let mut same = home.clone();
        same["subscriptions"][0]["provider"] = json!(provider);
        same["subscriptions"][2]["provider"] = json!(provider);
        let away = moved(&same, "local", &full).unwrap();
        assert!(mira(&away).get("model").is_none(), "{provider}");
    }
    for (field, value) in [("excluded", json!({"at": 1})), ("machineId", json!("deck"))] {
        let mut other = home.clone();
        other["members"][1][field] = value;
        assert_eq!(moved(&other, "local", &full), None, "{field}");
    }
}

#[test]
fn only_the_subscriptions_that_decide_a_move_are_asked_about() {
    let mut record = crew();
    assert_eq!(
        wanted(&record, "local"),
        BTreeSet::from(["p1".into(), "p2".into()])
    );
    record["subscriptions"][0]
        .as_object_mut()
        .unwrap()
        .remove("cap");
    record["subscriptions"][0]
        .as_object_mut()
        .unwrap()
        .remove("reserveId");
    assert!(wanted(&record, "local").is_empty());
    record["members"][1]["subscriptionId"] = json!("spare");
    record["members"][1]["homeSubscriptionId"] = json!("main");
    assert_eq!(wanted(&record, "local"), BTreeSet::from(["p1".into()]));
}

#[test]
fn a_beat_writes_through_the_record_rule_and_an_owners_edit_meanwhile_wins() {
    let home = crew();
    let ask = |_: &str, _: &BTreeSet<String>| usage(Some(60.0), Some(0.0));
    let mut written = None;
    step(&home, ask, |edit| {
        written = edit(&home).map(|next| write(&home, next).unwrap());
    });
    assert_eq!(mira(&written.unwrap())["homeSubscriptionId"], "main");
    // The owner moved the agent between the read and the write: the move is decided anew and is none.
    let mut edited = home.clone();
    edited["members"][1]["subscriptionId"] = json!("third");
    step(&home, ask, |edit| assert_eq!(edit(&edited), None));
}

#[test]
fn another_computer_moves_its_agents_among_its_own_subscriptions_by_what_it_tells() {
    let air = "f".repeat(64);
    let mut away = crew();
    away["machines"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id": air, "name": "Air"}));
    for list in ["members", "subscriptions"] {
        for row in away[list].as_array_mut().unwrap() {
            if row["kind"] != "human" {
                row["machineId"] = json!(air.clone());
            }
        }
    }
    let full = usage(Some(50.0), Some(0.0));
    assert_eq!(moved(&away, "local", &full), None);
    assert_eq!(
        wanted(&away, &air),
        BTreeSet::from(["p1".into(), "p2".into()])
    );
    let next = moved(&away, &air, &full).unwrap();
    assert_eq!(mira(&next)["subscriptionId"], "spare");

    let mut asked = Vec::new();
    let mut wrote = None;
    step(
        &away,
        |machine, _| {
            asked.push(machine.to_owned());
            full.clone()
        },
        |edit| wrote = edit(&away),
    );
    assert_eq!(asked, [air.as_str()]);
    assert_eq!(mira(&wrote.unwrap())["subscriptionId"], "spare");
    write(&away, away.clone()).expect("a reserve on the same computer is accepted");
}

#[test]
fn a_client_keeps_or_removes_the_way_home_and_never_sets_it() {
    let home = crew();
    let mut forged = home.clone();
    forged["members"][1]["subscriptionId"] = json!("spare");
    forged["members"][1]["homeSubscriptionId"] = json!("main");
    assert!(write(&home, forged.clone()).is_err());
    let away = forged;
    let kept = write(&away, away.clone()).unwrap();
    assert_eq!(mira(&kept)["homeSubscriptionId"], "main");
    let mut changed = away.clone();
    changed["members"][1]["homeSubscriptionId"] = json!("third");
    assert!(write(&away, changed).is_err());
    // A move by hand ends the way back, whether or not the client took the mark off.
    let mut by_hand = away.clone();
    by_hand["members"][1]["subscriptionId"] = json!("third");
    by_hand["members"][1]
        .as_object_mut()
        .unwrap()
        .remove("model");
    by_hand["members"][1]
        .as_object_mut()
        .unwrap()
        .remove("effort");
    let saved = write(&away, by_hand).unwrap();
    assert!(mira(&saved).get("homeSubscriptionId").is_none());
}

#[test]
fn cap_and_reserve_are_checked_and_a_removed_subscription_takes_its_references_along() {
    let record = crew();
    assert!(write(&record, record.clone()).is_ok());
    for cap in [json!(0), json!(101), json!(50.5), json!("50"), Value::Null] {
        let mut bad = record.clone();
        bad["subscriptions"][0]["cap"] = cap.clone();
        assert!(write(&record, bad).is_err(), "{cap}");
    }
    for reserve in [json!("main"), json!("missing"), json!(7)] {
        let mut bad = record.clone();
        bad["subscriptions"][0]["reserveId"] = reserve.clone();
        assert!(write(&record, bad).is_err(), "{reserve}");
    }
    let mut elsewhere = record.clone();
    elsewhere["machines"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id": "deck", "name": "Deck"}));
    elsewhere["subscriptions"][1]["machineId"] = json!("deck");
    assert!(write(&record, elsewhere).is_err());

    let mut removed = record.clone();
    removed["subscriptions"].as_array_mut().unwrap().remove(1);
    let saved = write(&record, removed).unwrap();
    assert!(saved["subscriptions"][0].get("reserveId").is_none());
}

#[test]
fn the_owners_model_and_effort_come_back_with_the_agent() {
    let mut home = crew();
    home["subscriptions"][0]["reserveId"] = json!("third");
    let known = |main: f64| {
        let mut known = usage(Some(main), None);
        let spare = Usage {
            confirmed: true,
            figures: true,
            percent: Some(0.0),
        };
        known.insert("p3".into(), spare);
        known
    };
    let step_on = |old: &Value, main: f64| {
        allow_moves(|| write(old, moved(old, "local", &known(main)).unwrap())).unwrap()
    };
    let away = step_on(&home, 60.0);
    assert_eq!(mira(&away)["homeModel"], "sonnet");
    assert_eq!(mira(&away)["homeEffort"], "high");
    let back = step_on(&away, 0.0);
    assert_eq!(mira(&back), mira(&home));

    // An effort chosen on the reserve that reads like the owner's own does not stop the return.
    let mut chosen = away.clone();
    chosen["members"][1]["effort"] = json!("high");
    let chosen = write(&away, chosen).unwrap();
    assert_eq!(mira(&step_on(&chosen, 0.0)), mira(&home));

    // No client sets or changes what is set aside; a move by hand leaves no mark.
    for field in ["homeModel", "homeEffort"] {
        let mut forged = away.clone();
        forged["members"][1][field] = json!("opus");
        assert!(write(&away, forged).is_err(), "{field}");
        let mut new = home.clone();
        new["members"][1][field] = json!("opus");
        assert!(write(&home, new).is_err(), "{field}");
    }
    let mut by_hand = away.clone();
    by_hand["members"][1]["subscriptionId"] = json!("spare");
    by_hand["members"][1]
        .as_object_mut()
        .unwrap()
        .remove("homeSubscriptionId");
    let saved = write(&away, by_hand).unwrap();
    assert!(mira(&saved).get("homeModel").is_none());
    assert!(mira(&saved).get("homeEffort").is_none());
}

#[test]
fn an_idle_home_without_a_reset_takes_its_agent_back() {
    let away = moved(&crew(), "local", &usage(Some(60.0), Some(0.0))).unwrap();
    let back = moved(&away, "local", &usage(Some(0.0), Some(0.0))).unwrap();
    assert_eq!(mira(&back)["subscriptionId"], "main");
}

#[test]
fn only_the_owner_chooses_a_threshold_and_a_reserve() {
    // Choosing a reserve is the consent its agents' grants travel on, so nobody else may choose.
    let record = crew();
    let member = Principal {
        owner: false,
        ..owner()
    };
    for (field, value) in [("cap", json!(90)), ("reserveId", json!("third"))] {
        let mut next = record.clone();
        next["subscriptions"][0][field] = value;
        assert!(save(&member, &record, next).is_err(), "{field}");
    }
}

#[test]
fn this_computer_is_asked_first_so_a_silent_machine_holds_back_no_move_here() {
    let mut record = crew();
    let mut remote = record["subscriptions"][0].clone();
    remote["id"] = json!("air");
    remote["machineId"] = json!("a".repeat(64));
    remote["profileId"] = json!("p9");
    remote.as_object_mut().unwrap().remove("reserveId");
    record["subscriptions"].as_array_mut().unwrap().push(remote);
    let mut away = record["members"][1].clone();
    away["id"] = json!("lev");
    away["subscriptionId"] = json!("air");
    away["machineId"] = json!("a".repeat(64));
    record["members"].as_array_mut().unwrap().push(away);
    let mut asked = Vec::new();
    step(
        &record,
        |machine, _| {
            asked.push(machine.to_owned());
            Usages::new()
        },
        |_| {},
    );
    assert_eq!(asked, ["local".to_owned(), "a".repeat(64)]);
}
