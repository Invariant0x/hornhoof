use super::*;

/// A crew of agents as the records have it: id, name, gender.
fn team(all: &[(&str, &str, &str)]) -> Vec<Value> {
    let agent = |(id, name, gender): &(&str, &str, &str)| json!({"id":id,"kind":"agent","name":name,"gender":gender});
    all.iter().map(agent).collect()
}

/// Who wears what in `members` after `before`, in their order.
fn dressed<'a>(members: &[Value], bodies: &'a Bodies) -> Vec<&'a str> {
    let id = |m: &Value| physical_id(m["id"].as_str().unwrap());
    members.iter().map(|m| bodies[&id(m)].as_str()).collect()
}

fn dress(members: &[Value], before: &Bodies) -> Bodies {
    bodies(&json!({ "members": members }), before)
}

#[test]
fn a_portrait_and_its_body_use_the_same_family() {
    for avatar in 0_u64..100 {
        let crew = [json!({"id":"mira","kind":"agent","name":"N","avatar":avatar})];
        let bodies = dress(&crew, &Bodies::new());
        assert_eq!(
            bodies["mira"].starts_with('f'),
            app_core::character::portrait_is_female(avatar)
        );
        let mira = Member { id: "mira".into(), name: "N".into() };
        let aboard = resident(&mira, &bodies);
        assert!(aboard.get("mind").is_none() && aboard.get("role").is_none());
        assert_eq!((&aboard["at"], &aboard["body"]), (&json!(1), &json!(bodies["mira"])));
    }
}

#[test]
fn nobody_changes_bodies_when_somebody_is_renamed_leaves_or_comes() {
    let all = [("i", "Ivan", "male"), ("a", "A", "male"), ("b", "B", "female"), ("c", "C", "male"), ("船", "D", "male")];
    let first = dress(&team(&all), &Bodies::new());
    assert_eq!(dressed(&team(&all), &first), ["ivan", "m01", "f02", "m03", "m06"]);
    let mut renamed = all;
    renamed[0].1 = "Invariant";
    renamed[1].1 = "Ivan";
    assert_eq!(dress(&team(&renamed), &first), first);
    // One left, and the new one takes the body that nobody wears now.
    let mut left = team(&renamed);
    left[1]["excluded"] = json!({"at": 1});
    let second = dress(&left, &first);
    assert!(!second.contains_key("a"));
    let now = team(&[renamed[0], renamed[2], renamed[3], renamed[4], ("e", "E", "male")]);
    let third = dress(&now, &second);
    assert_eq!(dressed(&now, &third), ["ivan", "f02", "m03", "m06", "m01"]);
}

#[test]
fn a_body_repeats_only_when_all_of_the_family_are_worn() {
    let ids: Vec<String> = (0..13).map(|i| format!("a{i:02}")).collect();
    let all: Vec<_> = ids
        .iter()
        .enumerate()
        .map(|(i, id)| (id.as_str(), "N", if i < 9 { "female" } else { "male" }))
        .collect();
    let bodies = dress(&team(&all), &Bodies::new());
    let worn = dressed(&team(&all), &bodies);
    let first: BTreeSet<_> = worn[..12].iter().collect();
    assert_eq!((first.len(), worn[12]), (12, "m01"));
}

#[test]
fn the_persons_own_body_goes_to_their_name_while_nobody_wears_it() {
    let before = [("a", "m01"), ("b", "gone")].map(|(id, body)| (id.to_owned(), body.to_owned()));
    let crew = team(&[("a", "Ivan", "male"), ("b", "Ivana", "female")]);
    let bodies = dress(&crew, &before.into());
    assert_eq!(dressed(&crew, &bodies), ["ivan", "f02"]);
}

#[test]
fn the_bodies_of_an_earlier_version_are_those_its_world_was_given() {
    let crew = json!({"people": [{"id": "a", "body": "m03"}, {"id": "b"}]});
    let old = |file: &str| (file == "people.json").then(|| crew.clone());
    assert_eq!(process::given(old), Bodies::from([("a".into(), "m03".into())]));
    // Everybody is lost with the ship: nobody is aboard, and their bodies are kept.
    let now = |file: &str| Some(if file == "people.json" { json!({"people": []}) } else { json!({"a": "m06"}) });
    assert_eq!(process::given(now), Bodies::from([("a".into(), "m06".into())]));
    assert!(process::given(|_| None).is_empty());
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
fn the_first_officer_alone_takes_the_helm_in_their_own_body() {
    let seated = |crew: Value| {
        ["mira", "tom"].map(|id| {
            let member = Member { id: id.into(), name: "N".into() };
            let bodies = dress(&team(&[(id, "N", "male")]), &Bodies::new());
            let mut record = resident(&member, &bodies);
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
