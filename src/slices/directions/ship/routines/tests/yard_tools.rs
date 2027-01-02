use super::*;
use std::sync::Arc;

#[test]
fn only_an_identified_agent_still_on_board_can_use_the_yard() {
    let mut member = documents::crew_principal("ada", "Ada");
    let input = json!({"agent":"ada"});
    let mut crew = json!({"members":[{"id":"ada","name":"Ada","kind":"agent"}]});
    assert!(eligible(&member, &input, &crew));
    crew["gameMode"] = json!(false);
    assert!(!eligible(&member, &input, &crew));
    crew["gameMode"] = json!(true);
    assert!(eligible(&member, &input, &crew));
    assert!(!eligible(&member, &json!({"agent":"other"}), &crew));
    assert!(!eligible(&member, &input, &json!({"members":[]})));
    crew["members"][0]["kind"] = json!("human");
    assert!(!eligible(&member, &input, &crew));
    crew["members"][0]["kind"] = json!("agent");
    crew["members"][0]["excluded"] = json!({"at":123});
    assert!(!eligible(&member, &input, &crew));
    crew["members"][0]["excluded"] = Value::Null;
    member.owner = true;
    assert!(!eligible(&member, &input, &crew));
    member.owner = false;
    member.id = "ada".to_owned();
    assert!(!eligible(&member, &input, &crew));
}

#[test]
fn a_disconnected_ship_hides_the_tool_and_refuses_direct_calls() {
    super::super::ensure_catalog();
    let actor = "no-such-agent";
    assert!(
        app_platform::operations::tools(actor)
            .iter()
            .all(|t| t["name"] != "shipyard" && t["name"] != "go_aboard")
    );
    assert_eq!(
        app_platform::operations::use_tool(actor, "go_aboard", json!({"to":"captain"})),
        Err(OperationError::Forbidden)
    );
    assert_eq!(
        app_platform::operations::use_tool(actor, "shipyard", json!({"operation":"offers"})),
        Err(OperationError::Forbidden)
    );
}

#[test]
fn all_advertised_requests_reach_the_same_yard_as_the_same_non_owner() {
    let contract: Value =
        serde_json::from_str(include_str!("../contract/operations.json")).unwrap();
    let tool = &contract["shipyard"]["tool"];
    assert_eq!(tool["shown"], "has_shipyard");
    assert_eq!(contract["act_aboard"]["tool"]["shown"], "has_orders");
    let names = &tool["input"]["properties"]["operation"]["enum"];
    let who = documents::crew_principal("alice", "Alice");
    let requests = [
        ("offers", json!({})),
        ("build", json!({"compartment":10,"joint":"0.p"})),
        ("item_offers", json!({})),
        (
            "place_item",
            json!({"id":1,"room":10,"kind":"seat","x":-43.2,"y":1.5,"turn":2}),
        ),
    ];
    assert_eq!(names.as_array().unwrap().len(), requests.len());
    for (name, expected) in requests {
        assert!(names.as_array().unwrap().iter().any(|n| n == name));
        let mut input = expected.clone();
        input["operation"] = json!(name);
        input["agent"] = json!("alice");
        let calls: ship::Calls = Arc::new(move |owner, principal, op, args| {
            assert_eq!(owner, "directions/ship/shipyard");
            assert_eq!(principal.id, "crew:alice");
            assert!(!principal.owner);
            assert_eq!(op, name);
            assert_eq!(args, expected);
            Ok(json!({"materials":5}))
        });
        let answer = order(&calls, &who, input).unwrap();
        assert_eq!(answer["done"], r#"{"materials":5}"#);
    }
}

#[test]
fn quoting_a_specialisation_keeps_the_offered_key_and_price() {
    let catalog = super::super::api::model::Catalog::load();
    let mut offers = [json!({"compartment":10,"price":3,"joints":[{"joint":"0.s"}]})];
    ship::name_offers(&mut offers, &catalog);
    assert_eq!(offers[0]["name"], "Living Quarters");
    assert_eq!(offers[0]["joints"][0]["joint"], "0.s");
    assert_eq!(offers[0]["price"], 3);
}

#[test]
fn the_agent_cannot_choose_a_service_operation_or_override_identity_and_price() {
    let who = documents::crew_principal("ada", "Ada");
    let reject: ship::Calls = Arc::new(|_, _, _, _| panic!("a rejected order reached the yard"));
    for input in [
        json!({"operation":"installed_plan"}),
        json!({"operation":"build","price":0}),
        json!({"operation":"build","compartment":10,"joint":42}),
        json!({"operation":"place_item","owner":true}),
        json!({"operation":"offers","from":"world"}),
        json!({"operation":"item_offers","id":1}),
        json!({}),
    ] {
        assert!(matches!(
            order(&reject, &who, input),
            Err(OperationError::Invalid(_))
        ));
    }
    let occupied: ship::Calls =
        Arc::new(|_, _, _, _| Ok(json!({"outcome":"refused","message":"Busy"})));
    assert_eq!(
        order(
            &occupied,
            &who,
            json!({"operation":"build","compartment":10})
        ),
        Ok(json!({"refused":"Busy"}))
    );
}

#[test]
fn a_room_keeps_the_exact_placement_the_member_chose() {
    let who = documents::crew_principal("alice", "Alice");
    let joint = json!({"id":3,"w":30,"d":9,"station":48,"gap":0,"parent":"0.p","entry":"3.3"});
    let input = json!({"operation":"build","compartment":3,"joint":joint});
    let calls: ship::Calls = Arc::new(move |owner, _, op, args| {
        assert_eq!(owner, "directions/ship/shipyard");
        assert_eq!(op, "build");
        assert_eq!(args["joint"], joint);
        Ok(json!({"outcome":"written"}))
    });
    assert!(order(&calls, &who, input).is_ok());
}
