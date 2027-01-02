use super::*;
fn crew() -> Value {
    let mut crew = json!({"members":[],"subscriptions":[],"machines":[]});
    for id in ["subject", "a", "b", "c", "d", "gone", "person"] {
        crew["members"].as_array_mut().unwrap().push(
            json!({"id":id,"name":id,"kind":if id=="person" {"human"}else{"agent"},"role":"dev"}),
        );
    }
    crew["members"][5]["excluded"] = json!({"by":"captain","at":1});
    crew
}
fn ballot(decision: Decision, event: u64) -> Ballot {
    Ballot {
        decision,
        target: "subject".into(),
        round: 0,
        event,
    }
}

#[test]
fn only_a_strict_majority_of_other_agents_and_only_for_one_action() {
    let initial = crew();
    let reset = ballot(Decision::Reset, 100);
    for id in ["person", "gone", "subject", "unknown"] {
        assert!(cast(&initial, id, &reset, 101).is_none());
    }
    let (first, _) = cast(&initial, "a", &reset, 101).unwrap();
    assert!(cast(&first, "a", &reset, 101).is_none());
    let (tie, _) = cast(&first, "b", &reset, 101).unwrap();
    let (split, _) = cast(&tie, "c", &ballot(Decision::Exclude, 101), 102).unwrap();
    assert!(split["members"][0]["excluded"].is_null());
    assert_eq!(round(&split["members"][0]), 0);
    let (changed, outcome) = cast(&split, "c", &ballot(Decision::Reset, 103), 104).unwrap();
    assert_eq!(outcome, "reset");
    assert_eq!(round(&changed["members"][0]), 104);
    assert!(changed["members"][0]["memoryVotes"].is_null());
    assert!(cast(&changed, "d", &reset, 105).is_none());
    assert_eq!(changed["members"][1], initial["members"][1]);
    assert_eq!(round(&crew()["members"][0]), 0);
}
#[test]
fn a_vote_does_not_take_the_first_officer_out() {
    let mut record = crew();
    record["members"][0]["role"] = json!("First officer");
    let record = std::sync::Arc::new(std::sync::Mutex::new(record));
    let (read, commit) = (record.clone(), record.clone());
    let ports = Ports {
        read: std::sync::Arc::new(move || Some(read.lock().unwrap().clone())),
        commit: std::sync::Arc::new(move |_, edit| {
            let mut value = commit.lock().unwrap();
            Ok(edit(&value).map(|next| {
                *value = next;
                2
            }))
        }),
        publish: std::sync::Arc::new(|_| {}),
        now: std::sync::Arc::new(|| 200),
    };
    let who = app_platform::documents::crew_principal("a", "a");
    let said = count(&ports, &who, "a", &ballot(Decision::Exclude, 100));
    assert_eq!(said["outcome"], "refused");
    assert_eq!(said["reason"], officer::NO_SUCCESSOR);
    assert!(record.lock().unwrap()["members"][0]["memoryVotes"].is_null());
    let said = count(&ports, &who, "a", &ballot(Decision::Reset, 101));
    assert_eq!(said["outcome"], "recorded");
}

#[test]
fn the_captains_word_takes_an_agent_off_at_once() {
    let mut record = crew();
    record["members"][0]["role"] = json!("First officer");
    let record = std::sync::Arc::new(std::sync::Mutex::new(record));
    let (read, commit) = (record.clone(), record.clone());
    let ports = Ports {
        read: std::sync::Arc::new(move || Some(read.lock().unwrap().clone())),
        commit: std::sync::Arc::new(move |_, edit| {
            let mut value = commit.lock().unwrap();
            Ok(edit(&value).map(|next| {
                *value = next;
                2
            }))
        }),
        publish: std::sync::Arc::new(|_| {}),
        now: std::sync::Arc::new(|| 200),
    };
    let who = app_platform::documents::crew_principal("a", "a");
    assert_eq!(dismissed(&ports, &who, "@B"), Ok("b".into()));
    assert_eq!(
        record.lock().unwrap()["members"][2]["excluded"]["by"],
        "captain"
    );
    assert_eq!(dismissed(&ports, &who, "b"), Ok("b".into()));
    assert_eq!(
        dismissed(&ports, &who, "person"),
        Err("no agent of the crew has that name")
    );
    // Taken off already, on the card or by the same word: they are off, whichever way they are called.
    record.lock().unwrap()["members"][2]["name"] = json!("Bee");
    assert_eq!(dismissed(&ports, &who, "bee"), Ok("Bee".into()));
    // A newcomer has the name that is the id of another: the name is who was meant, aboard or not.
    record.lock().unwrap()["members"][3]["name"] = json!("Gone");
    record.lock().unwrap()["members"][4]["name"] = json!("A");
    record.lock().unwrap()["members"][1]["name"] = json!("Kate");
    assert_eq!(dismissed(&ports, &who, "Gone"), Ok("Gone".into()));
    assert_eq!(dismissed(&ports, &who, "a"), Ok("A".into()));
    let after = record.lock().unwrap()["members"].clone();
    assert!(after[3]["excluded"].is_object() && after[4]["excluded"].is_object());
    assert!(after[1]["excluded"].is_null());
    assert_eq!(
        dismissed(&ports, &who, "subject"),
        Err(officer::NO_SUCCESSOR)
    );
}

#[test]
fn withdrawal_and_exclusion_survive_round_trips() {
    let v = ballot(Decision::Exclude, 10);
    let (doc, _) = cast(&crew(), "a", &v, 11).unwrap();
    let (doc, _) = cast(&doc, "a", &ballot(Decision::Keep, 12), 13).unwrap();
    assert!(cast(&doc, "a", &v, 14).is_none());
    let (doc, _) = cast(&doc, "b", &v, 15).unwrap();
    let (doc, _) = cast(&doc, "c", &v, 16).unwrap();
    let doc = serde_json::from_str(&doc.to_string()).unwrap();
    let (after, outcome) = cast(&doc, "d", &v, 17).unwrap();
    assert_eq!(outcome, "exclude");
    assert_eq!(after["members"][0]["excluded"]["by"], "crew");
    assert!(cast(&after, "b", &v, 20).is_none());
}
