use super::*;

fn crew() -> Value {
    json!({
        "members": [
            { "id": "captain", "kind": "human", "name": "Ivan" },
            { "id": "mira", "kind": "agent", "name": "Mira", "department": "Build" },
        ],
        "machines": [{ "id": "local", "name": "Office" }, { "id": "deck", "name": "Deck" }],
        "subscriptions": [
            { "id": "main", "name": "Plan", "provider": "Claude", "ownerId": "captain", "group": "g", "enabled": true },
            { "id": "main-deck", "name": "Plan", "provider": "Claude", "ownerId": "captain", "group": "g", "enabled": true },
            { "id": "spare", "name": "Spare", "provider": "Codex", "ownerId": "anna", "enabled": true },
        ],
        "hiring": [{ "id": "hire-1", "person": { "id": "hire-1", "name": "Oleg", "department": "build" } }],
    })
}

#[test]
fn a_subscription_takes_what_is_given_on_the_row_found() {
    let input = json!({ "subscription": "plan", "name": " Work ", "enabled": false, "cap": 80, "reserve": "spare" });
    let next = subscribed(&crew(), &input, None).unwrap();
    let row = &next["subscriptions"][0];
    assert_eq!(
        (&row["name"], &row["enabled"]),
        (&json!("Work"), &json!(false))
    );
    assert_eq!(
        (&row["cap"], &row["reserveId"]),
        (&json!(80), &json!("spare"))
    );
    for other in [1, 2] {
        assert_eq!(next["subscriptions"][other], crew()["subscriptions"][other]);
    }
    let input = json!({ "subscription": "main", "cap": 100, "reserve": "" });
    let back = subscribed(&next, &input, None).unwrap();
    assert!(back["subscriptions"][0].get("cap").is_none(), "{back}");
    assert!(
        back["subscriptions"][0].get("reserveId").is_none(),
        "{back}"
    );
    for (bad, asker) in [
        (json!({ "subscription": "none", "name": "X" }), None),
        (json!({ "subscription": "main", "name": "spare" }), None),
        (json!({ "subscription": "main", "name": " " }), None),
        (json!({ "subscription": "main", "cap": 0 }), None),
        (json!({ "subscription": "main", "reserve": "none" }), None),
        (
            json!({ "subscription": "main", "enabled": false }),
            Some("anna"),
        ),
    ] {
        assert!(subscribed(&crew(), &bad, asker).is_err(), "{bad}");
    }
    let own = json!({ "subscription": "spare", "enabled": false });
    assert!(subscribed(&crew(), &own, Some("anna")).is_ok());
}

#[test]
fn a_computer_is_renamed() {
    let input = json!({ "computer": "deck", "name": " Bridge " });
    let next = computer_named(&crew(), &input).unwrap();
    assert_eq!(next["machines"][1]["name"], "Bridge");
    assert_eq!(next["machines"][0]["name"], "Office");
    for bad in [
        json!({ "computer": "Nothing", "name": "X" }),
        json!({ "computer": "Deck", "name": "office" }),
        json!({ "computer": "Deck", "name": "" }),
        json!({ "computer": "Deck", "name": "x".repeat(61) }),
    ] {
        assert!(computer_named(&crew(), &bad).is_err(), "{bad}");
    }
}

#[test]
fn a_renamed_department_takes_its_people_along() {
    let next = department_named(&crew(), "Build", "Works");
    assert_eq!(next["members"][1]["department"], "Works");
    assert_eq!(next["hiring"][0]["person"]["department"], "Works");
    assert_eq!(next["members"][0], crew()["members"][0]);
}
