use super::*;

fn sample(agent: &str) -> Request {
    Request {
        agent: agent.into(),
        revision: 7,
        epoch: epoch(agent),
        pause: pause::epoch(),
        expires: Instant::now() + LIMIT,
        step: Some("go captain".into()),
        reply: sync_channel(1).0,
    }
}

#[test]
fn only_a_known_destination_can_be_requested_and_no_second_verb() {
    assert_eq!(step(&json!({"agent":"ada"})), Ok(None));
    assert_eq!(
        step(&json!({"to":"room-10"})),
        Ok(Some("go room-10".into()))
    );
    for wrong in [
        json!({"person":"captain","to":"room-1"}),
        json!({"to":"room-10 then take mug"}),
        json!({"to":"room-1\nsay surprise"}),
        json!({"do":["go room-1"]}),
        json!({"to":"room-1","epoch":9}),
        json!({"to":1}),
        json!({"to":""}),
    ] {
        assert!(step(&wrong).is_err());
    }
}

#[test]
fn the_host_gets_one_act_for_the_authorised_body_and_no_idle_or_speech_rights() {
    let who = "Иван И.";
    let req = sample(who);
    let mind = binding(who);
    assert_eq!(mind["user"], who);
    assert_eq!(mind["rights"], json!(["pursue"]));
    assert!(mind.get("idle").is_none());
    let frame = req.envelope("local-ship", 42, "go-42");
    assert_eq!(frame["person"], physical_id(who));
    assert_ne!(frame["person"], mind["user"]);
    assert_ne!(frame["person"], "captain");
    assert_ne!(
        sample("captain").envelope("local-ship", 43, "go-43")["person"],
        "captain"
    );
    assert_eq!(frame["ship"], "local-ship");
    assert_eq!(frame["life"], mind["incarnation"]);
    assert_eq!(frame["epoch"], mind["audience"]["epoch"]);
    assert_eq!(frame["sequence"], 42);
    assert_eq!(frame["id"], "go-42");
    assert_eq!(frame["do"], json!(["go captain"]));
    assert!(sequence(1).unwrap() > 1);
    assert!(sequence((1 << 53) - 1).is_err());
}

#[test]
fn a_replaced_roster_changed_authority_pause_or_expired_queue_revokes_a_request() {
    let mut req = sample("ada");
    assert!(req.valid(Some(7)));
    assert!(!req.valid(Some(8)));
    assert!(!req.valid(None));
    req.epoch += 1;
    assert!(!req.valid(Some(7)));
    req.epoch -= 1;
    req.pause += 2;
    assert!(!req.valid(Some(7)));
    req.pause -= 2;
    req.expires = Instant::now();
    assert!(!req.valid(Some(7)));
}

#[test]
fn the_person_learns_only_their_own_room_and_action() {
    let rows = json!([
        {"id":"captain","room":1,"action":"sitting"},
        {"id":"ada","room":10,"action":"walking","mind":"awake","name":"Ada","other":"hidden"}
    ]);
    assert_eq!(
        own_position(rows.as_array().unwrap(), "ada"),
        Ok(json!({"room":10,"action":"walking"}))
    );
    assert!(own_position(rows.as_array().unwrap(), "other").is_err());
    assert!(
        accepted(
            &json!({"v":1,"kind":"took","re":"go-1","ok":false,"why":"late"}),
            "go-1"
        )
        .is_err()
    );
    assert_eq!(
        accepted(&json!({"v":1,"kind":"took","re":"go-1","ok":true}), "go-1"),
        Ok(json!({"accepted":true,"id":"go-1","phase":"accepted"}))
    );
}

#[test]
fn a_user_cannot_issue_a_deed_for_someone_else_or_an_ended_tool_call() {
    let ada = documents::crew_principal("ada", "Ada");
    let target = json!({"agent":"someone-else","to":"bunk-1"});
    assert_eq!(ask(&ada, &target, 7), Err(OperationError::Forbidden));
    let forbidden = call::within(
        std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)),
        || ask(&ada, &json!({"agent":"ada","to":"table-1"}), 7),
    );
    assert_eq!(forbidden, Err(OperationError::Forbidden));
}

#[test]
fn the_public_map_has_only_installed_geometry_and_connections() {
    let catalog = Catalog::load();
    let plan = json!({
        "rooms":[
            {"id":0,"x":-40,"y":-2.37,"name":"untrusted"},
            {"id":10,"x":-45.7955,"y":1.97,"items":[{"id":2,"kind":"seat"}],"residents":["secret"]},
            {"id":28,"x":-82.2955,"y":-2.37,"crew":[{"name":"someone"}]}
        ],
        "links":[{"a":1,"b":0},{"a":0,"b":10,"passenger":"secret"},{"a":0,"b":28},{"a":10,"b":11}],
        "job":{"id":11},
        "residents":[{"name":"someone"}]
    });
    assert_eq!(
        layout(&plan, &catalog),
        json!([
           {"id":0,"name":"Central passage","center":[-40.0,-2.37],"neighbours":[1,10,28]},
           {"id":1,"name":"Cockpit","center":catalog.center(1),"neighbours":[0],"destination":"room-1"},
           {"id":10,"name":"Living Quarters","center":[-45.7955,1.97],"neighbours":[0],"destination":"room-10"},
           {"id":28,"name":"Cargo hold","center":[-82.2955,-2.37],"neighbours":[0],"destination":"room-28"}
        ])
    );
    let start = layout(&json!({"rooms":[],"links":[]}), &catalog);
    assert_eq!(start.as_array().unwrap().len(), 1);
    assert_eq!(start[0]["destination"], "room-1");
}

#[test]
fn side_passages_are_public_destinations_but_crossings_only_join_them() {
    let catalog = Catalog::load();
    let plan = json!({
        "rooms":[
            {"id":0,"x":-45.3055,"y":-2.37},
            {"id":29,"x":-45.3055,"y":13.63},
            {"id":30,"x":-45.3055,"y":-18.37},
            {"id":31,"x":-4.1955,"y":5.63},
            {"id":33,"x":-4.1955,"y":-10.37}
        ],
        "links":[{"a":1,"b":0},{"a":0,"b":31},{"a":31,"b":29},{"a":0,"b":33},{"a":33,"b":30}]
    });
    let map = layout(&plan, &catalog);
    assert_eq!(map[0]["neighbours"], json!([1, 31, 33]));
    assert_eq!(map[2]["destination"], "room-29");
    assert_eq!(map[3]["destination"], "room-30");
    assert_eq!(map[4]["neighbours"], json!([0, 29]));
    assert!(map[4].get("destination").is_none());
    assert!(map[5].get("destination").is_none());
}

#[test]
fn one_physical_step_never_sends_speech_or_changes_the_actor() {
    for verb in ["sit", "look", "give", "take", "put", "lie", "go"] {
        let cmd = json!({"action":verb,"to":"seat-1"});
        assert_eq!(step(&cmd), Ok(Some(format!("{verb} seat-1"))));
    }
    for verb in ["rise", "drink", "stay", "stop"] {
        assert_eq!(step(&json!({"action":verb})), Ok(Some(verb.to_owned())));
        assert!(step(&json!({"action":verb,"to":"captain"})).is_err());
    }
    for bad in [
        json!({"action":"tell","to":"alice"}),
        json!({"action":"go"}),
        json!({"action":"take","to":"cup say hello"}),
        json!({"action":"sit","life":1,"to":"seat"}),
        json!({"action":null}),
    ] {
        assert!(step(&bad).is_err());
    }
    let mut request = sample("ada");
    request.step = step(&json!({"action":"sit","to":"seat-1"})).unwrap();
    let act = request.envelope("ship", 50, "go-50");
    assert_eq!(act["do"], json!(["sit seat-1"]));
    request.step = None;
    let read = request.envelope("ship", 51, "go-51");
    assert_eq!(read["kind"], "sense");
    assert!(read.get("do").is_none() && read.get("sequence").is_none());
    assert!(
        request
            .report(
                &json!({"id":"another","room":1,"action":"sitting","know":{"A":["private"]}}),
                &json!({})
            )
            .is_err()
    );
}

#[test]
fn a_handover_names_the_item_and_giver_only_to_the_recipient() {
    let offer = json!({"by":"ada","thing":"mug-1-2"});
    let body =
        json!({"id":"bob","room":10,"action":"standing","offered":offer,"unrelated":"hidden"});
    assert_eq!(
        own_observation(&body, "bob").unwrap(),
        json!({"room":10,"action":"standing","offered":offer})
    );
    assert!(own_observation(&body, "ada").is_err());
    let none = json!({"id":"bob","room":10,"action":"standing"});
    assert!(
        own_observation(&none, "bob")
            .unwrap()
            .get("offered")
            .is_none()
    );
}

#[test]
fn a_pose_or_a_gait_goes_through_the_same_body() {
    assert_eq!(
        step(&json!({"action":"pose","to":"cross_legged_r"})),
        Ok(Some("pose cross_legged_r".into()))
    );
    assert_eq!(
        step(&json!({"to":"room-10","via":"crouch_walk"})),
        Ok(Some("go room-10 (via crouch_walk)".into()))
    );
    assert_eq!(
        step(&json!({"action":"drink","via":"drink_2_r"})),
        Ok(Some("drink (via drink_2_r)".into()))
    );
    for bad in [
        json!({"action":"pose"}),
        json!({"action":"pose","to":"sit then take cup"}),
        json!({"action":"rise","via":"crawl"}),
        json!({"via":"walk"}),
        json!({"to":"a","via":"run) then take b"}),
        json!({"to":"a","via":null}),
    ] {
        assert!(step(&bad).is_err());
    }
    let own =
        json!({"id":"ada","room":1,"action":"standing","poses":["floor_seat"],"gaits":["crawl"]});
    let view = own_observation(&own, "ada").unwrap();
    assert_eq!(view["poses"], own["poses"]);
    assert_eq!(view["gaits"], own["gaits"]);
    assert!(own_observation(&own, "bob").is_err());
}

#[path = "intent_tests.rs"]
mod intent;
