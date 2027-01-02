use super::*;

fn crew() -> Value {
    json!({
        "members": [
            { "id": "captain", "kind": "human", "name": "Ivan" },
            { "id": "anna", "kind": "human", "name": "Anna" },
            { "id": "mira", "kind": "agent", "name": "Mira", "role": "First officer" },
            { "id": "vera", "kind": "agent", "name": "Vera", "role": "Tester", "prompt": "Be brief",
              "skills": ["custom-mine"], "managerId": "mira", "photo": "p",
              "customSkills": [{ "id": "custom-mine", "label": "Mine", "instruction": "Do it" }] },
        ],
        "subscriptions": [
            { "id": "main", "provider": "Claude", "ownerId": "captain", "enabled": true,
              "profileId": "p", "machineId": "local" },
        ],
        "hiring": [{ "id": "hire-1", "profileId": "p", "person": {
            "id": "hire-1", "kind": "agent", "name": "Oleg", "role": "Cook",
            "subscriptionId": "main", "machineId": "local" } }],
    })
}

#[test]
fn the_card_keeps_what_is_not_named() {
    let crew = crew();
    let vera = &crew["members"][3];
    assert_eq!(carded(&crew, vera, &json!({})).unwrap(), *vera);
    let input = json!({ "name": "Nika", "skills": ["Mine", "eng-programming"], "lead": "" });
    let next = carded(&crew, vera, &input).unwrap();
    let mut expected = vera.clone();
    expected["name"] = json!("Nika");
    expected["skills"] = json!(["custom-mine", "eng-programming"]);
    expected.as_object_mut().unwrap().remove("managerId");
    assert_eq!(next, expected);
    // Of the record as it stands now only what differs is written.
    let mut since = crew.clone();
    since["members"][3]["role"] = json!("Writer");
    let written = changed(&since, vera, &next).unwrap();
    assert_eq!(written["members"][3]["role"], "Writer");
    assert_eq!(written["members"][3]["name"], "Nika");
    assert!(written["members"][3].get("managerId").is_none());
    for (bad, person) in [
        (json!({ "name": "oleg" }), 3),
        (json!({ "name": " " }), 3),
        (json!({ "lead": "Anna" }), 3),
        (json!({ "lead": "Vera" }), 2),
    ] {
        assert!(
            carded(&crew, &crew["members"][person], &bad).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn instructions_replace_those_aboard_and_an_empty_one_is_none() {
    let mut vera = crew()["members"][3].clone();
    instructed(&mut vera, "Write plainly");
    assert_eq!(vera["prompt"], "Write plainly");
    instructed(&mut vera, "");
    assert!(vera.get("prompt").is_none());
}

#[test]
fn the_post_keeps_its_officer_and_its_skills() {
    let mut crew = crew();
    // Not the default agent, who holds the post whatever their role.
    crew["members"][2]["id"] = json!("sol");
    crew["members"][2]["skills"] = json!(["mission-dialogue"]);
    let mira = crew["members"][2].clone();
    let next = carded(&crew, &mira, &json!({ "skills": ["eng-programming"] })).unwrap();
    assert_eq!(
        next["skills"],
        json!(["eng-programming", "mission-dialogue"])
    );
    let cook = carded(&crew, &mira, &json!({ "role": "Cook" })).unwrap();
    assert!(unposted(&crew, &mira, &cook));
    let vera = &crew["members"][3];
    let writer = carded(&crew, vera, &json!({ "role": "Writer" })).unwrap();
    assert!(!unposted(&crew, vera, &writer));
    // Somebody whose id comes first is given the role: the post would pass to them.
    crew["members"][3]["id"] = json!("abe");
    let abe = crew["members"][3].clone();
    let second = carded(&crew, &abe, &json!({ "role": "First officer" })).unwrap();
    assert!(unposted(&crew, &abe, &second));
    // With a second officer role aboard, dropping one's own hands the post over.
    crew["members"][3]["role"] = json!("First officer");
    let abe = crew["members"][3].clone();
    let dropped = carded(&crew, &abe, &json!({ "role": "Cook" })).unwrap();
    assert!(unposted(&crew, &abe, &dropped));
}

#[test]
fn a_model_and_a_level_are_taken_as_the_card_takes_them() {
    let models = [
        json!({ "id": "big", "efforts": ["low", "high"], "default": true }),
        json!({ "id": "small", "efforts": [], "default": false }),
    ];
    let set = |person: Value, input: Value| {
        let mut next = person;
        remodelled(&mut next, &models, &input).map(|()| next)
    };
    let held = json!({ "model": "big", "effort": "high", "name": "Vera" });
    let small = set(held.clone(), json!({ "model": "small" })).unwrap();
    assert_eq!(
        small,
        json!({ "model": "small", "effort": "auto", "name": "Vera" })
    );
    let low = set(held.clone(), json!({ "effort": "low" })).unwrap();
    assert_eq!(low["effort"], "low");
    assert_eq!(
        set(json!({}), json!({ "effort": "high" })).unwrap(),
        json!({ "effort": "high" })
    );
    assert!(
        set(held.clone(), json!({ "model": "gone" }))
            .unwrap_err()
            .contains("big, small")
    );
    assert!(
        set(held, json!({ "effort": "max" }))
            .unwrap_err()
            .contains("auto, low, high")
    );
}

#[test]
fn a_member_changes_nobody_aboard_and_no_card_of_a_newcomer() {
    super::super::super::super::ensure_catalog();
    let who = documents::crew_principal("mira", "Mira");
    for input in [
        json!({ "member": "Vera", "role": "Writer" }),
        json!({ "member": "Oleg", "model": "big" }),
        json!({ "member": "hire-1", "name": "Nika" }),
    ] {
        let said = configure(&who, &crew(), Some("anna"), &input).unwrap();
        assert_eq!(said, json!({ "refused": NOT_A_MEMBERS }), "{input}");
    }
}

/// The captain has no button on a newcomer's card before they are aboard, and neither has an agent.
#[test]
fn the_card_of_a_newcomer_is_not_changed() {
    super::super::super::super::ensure_catalog();
    let who = documents::crew_principal("mira", "Mira");
    let said = configure(
        &who,
        &crew(),
        None,
        &json!({ "member": "Oleg", "name": "Nika" }),
    )
    .unwrap();
    assert!(
        said["refused"]
            .as_str()
            .unwrap()
            .contains("once they are aboard"),
        "{said}"
    );
}

#[test]
fn a_portrait_of_the_asked_kind_is_given_that_nobody_wears() {
    let crew = crew();
    let vera = &crew["members"][3];
    for (word, she) in [("she", true), ("he", false)] {
        let next = carded(&crew, vera, &json!({ "portrait": word })).unwrap();
        let avatar = next["avatar"].as_u64().unwrap();
        assert_eq!(app_core::character::portrait_is_female(avatar), she);
    }
}

#[test]
fn a_new_portrait_is_written_and_covers_no_photo() {
    let crew = crew();
    let vera = &crew["members"][3];
    let next = carded(&crew, vera, &json!({ "portrait": "he" })).unwrap();
    let written = changed(&crew, vera, &next).unwrap();
    assert_eq!(written["members"][3]["avatar"], next["avatar"]);
    assert!(written["members"][3].get("photo").is_none());
}
