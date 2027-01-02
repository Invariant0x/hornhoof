use super::*;

#[test]
fn a_project_member_has_a_stable_body_and_no_automatic_mind() {
    let a = resident("a", "Before", &[]);
    let b = resident("a", "After", &[]);
    assert_eq!(a["body"], b["body"]);
    assert!(b.get("mind").is_none());
    assert_ne!(a["body"], "ivan");
    assert_eq!(a["at"], 1);
}

#[test]
fn a_portrait_and_its_body_use_the_same_family() {
    for avatar in 0_u64..100 {
        let body = resident("mira", "N", &[json!({"id":"mira","avatar":avatar})]);
        let code = body["body"].as_str().unwrap();
        assert_eq!(
            code.starts_with('f'),
            app_core::character::portrait_is_female(avatar)
        );
    }
}

#[test]
fn nine_women_and_three_men_have_bodies_of_their_own() {
    use std::collections::BTreeSet;
    let crew: Vec<Value> = (0..12)
        .map(|i| {
            let gender = if i < 9 { "female" } else { "male" };
            json!({"id":format!("a{i}"),"kind":"agent","name":"N","gender":gender})
        })
        .collect();
    let bodies: BTreeSet<String> = crew
        .iter()
        .map(|m| resident(m["id"].as_str().unwrap(), "N", &crew)["body"].to_string())
        .collect();
    assert_eq!(bodies.len(), 12);
}

#[test]
fn names_that_the_host_cannot_read_have_stable_distinct_ids() {
    use std::collections::BTreeSet;
    let long = "l".repeat(96);
    let names = ["one two", "船", "captain", "helm", "hh.abc", &long];
    let mut used = BTreeSet::new();
    for name in names {
        let id = physical_id(name);
        assert_eq!(id, physical_id(name));
        assert!(id.len() <= 64 && id.is_ascii());
        assert_ne!(id, name);
        assert!(used.insert(id));
    }
    assert_eq!(physical_id("agent-7"), "agent-7");
}

#[test]
fn an_upgraded_view_cannot_build_move_people_or_control_time() {
    for owner in [false, true] {
        for op in [
            "build", "abandon", "order", "wish", "ask", "depart", "pause", "dock", "alarm",
        ] {
            let raw = json!({"kind":"command","id":9,"command":{"do":op,"room":8}}).to_string();
            assert!(port::approved(&raw, owner, false).is_none());
        }
        assert!(port::approved(r#"{"kind":"tell","id":1,"what":"doing"}"#, owner, true).is_some());
    }
    let lid = r#"{"kind":"command","id":4,"command":{"do":"part","name":"DoorAft","to":1,"for":"nobody"}}"#;
    assert!(port::approved(lid, false, false).is_none());
    assert!(port::approved(lid, true, true).is_none());
    let forwarded = port::approved(lid, true, false).unwrap();
    assert!(!forwarded.to_text().unwrap().contains("nobody"));
}

#[test]
fn only_viewer_assets_are_served() {
    for file in [
        "host.mjs",
        "app/private",
        "assets/../host.mjs",
        "assets//x",
        "assets/%2e",
        "assets/.env",
        "../people.json",
        "state/ship.json",
        "tests/load.js",
    ] {
        assert!(!port::permitted(file), "{file}");
    }
    for file in ["view.js", "link.js", "assets/hulls/far.bin.gz"] {
        assert!(port::permitted(file));
    }
}

#[test]
fn a_save_may_lag_behind_construction_but_never_belong_to_another_plan() {
    let plan = json!({"rooms":[{"id":10},{"id":12}]});
    let partial = json!({"rooms":[1],"modules":{"rooms":[{"id":10}]}});
    assert!(process::check_rooms(&partial, &plan, false).is_ok());
    assert!(process::check_rooms(&partial, &plan, true).is_err());
    let complete = json!({"rooms":[1,12],"modules":{"rooms":[{"id":10}]}});
    assert!(process::check_rooms(&complete, &plan, true).is_ok());
    let other = json!({"rooms":[1,3,12]});
    assert!(process::check_rooms(&other, &plan, false).is_err());
}

#[test]
fn flight_never_restarts_on_a_new_view() {
    assert_eq!(process::change_phase(true, "docked"), Some("depart"));
    assert_eq!(process::change_phase(false, "under-way"), Some("dock"));
    for phase in ["leaving", "under-way", "arriving"] {
        assert_eq!(process::change_phase(true, phase), None);
    }
}

#[test]
fn ivan_has_his_own_body_and_no_other_part() {
    let ivan = resident("agent-ivan", "Ivan", &[]);
    assert_eq!(ivan["body"], "ivan");
    assert!(ivan.get("role").is_none());
    assert_ne!(resident("a", "Ivana", &[])["body"], "ivan");
}

#[test]
fn the_first_officer_alone_takes_the_helm_in_their_own_body() {
    let seated = |crew: Value| {
        ["mira", "tom"].map(|id| {
            let mut record = resident(id, "N", &[]);
            let body = record["body"].clone();
            take_the_helm(&mut record, id, &crew);
            assert_eq!(record["body"], body);
            record["role"].clone()
        })
    };
    assert_eq!(
        seated(json!({"firstOfficer":"tom"})),
        [Value::Null, json!("captain")]
    );
    assert_eq!(seated(json!({"firstOfficer":null})), [Value::Null, Value::Null]);
}

#[test]
fn bodies_repeat_as_late_as_the_package_allows_and_nobody_changes_when_somebody_leaves() {
    let agent = |id: &str, gender: &str| json!({"id":id,"kind":"agent","name":id,"gender":gender});
    let mut members = vec![
        json!({"id":"captain","kind":"human","name":"C","gender":"male"}),
        agent("a", "male"),
        agent("b", "female"),
        json!({"id":"i","kind":"agent","name":"Ivan","gender":"male"}),
        agent("c", "male"),
        agent("d", "female"),
        agent("e", "male"),
        agent("g", "male"),
    ];
    let bodies = |members: &[Value]| {
        ["a", "b", "c", "d", "e", "g"].map(|id| resident(id, id, members)["body"].clone())
    };
    let before = bodies(&members);
    assert_eq!(
        before,
        ["m01", "f02", "m03", "f04", "m06", "m01"].map(|b| json!(b))
    );
    members[1]["excluded"] = json!({"at":1});
    members.push(agent("f", "female"));
    assert_eq!(bodies(&members), before);
}

#[test]
fn a_face_is_named_only_when_the_package_has_its_picture() {
    let world = std::env::temp_dir().join(format!("faces-{}", std::process::id()));
    let people = world.join("app/assets/people");
    std::fs::create_dir_all(&people).unwrap();
    std::fs::write(people.join("f02.webp"), b"x").unwrap();
    let found = (face(&world, "f02"), face(&world, "m01"));
    std::fs::remove_dir_all(&world).unwrap();
    assert_eq!(found, (Some("people/f02.webp".to_owned()), None));
}

#[tokio::test]
async fn the_crew_is_read_while_the_world_is_awaited() {
    static READ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let world = std::env::temp_dir().join(format!("hornhoof-awaited-{}", std::process::id()));
    let (_stop, mut stop) = watch::channel(false);
    let came = world.clone();
    let coming = tokio::spawn(async move {
        sleep(Duration::from_millis(200)).await;
        std::fs::create_dir(came).unwrap();
    });
    awaited(&world, &mut stop, || {
        READ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    })
    .await;
    coming.await.unwrap();
    std::fs::remove_dir(world).unwrap();
    assert!(READ.load(std::sync::atomic::Ordering::SeqCst) > 0);
}

#[test]
fn the_page_is_told_the_percentage_only_while_the_world_is_on_its_way() {
    let coming = waiting("starting", Some(41));
    assert_eq!(coming["percent"], 41);
    assert_eq!(coming["reason"], "starting");
    assert!(waiting("starting", None).get("percent").is_none());
}
