use super::*;
use serde_json::json;

fn crew() -> Value {
    json!({
        "machines": [{"id":"local","name":"Office","platform":"Docker","online":true}],
        "members": [
            {"id":"owner","kind":"human","name":"Owner","role":"Captain"},
            {"id":"mira","kind":"agent","role":"Coordinator","name":"Lara","subscriptionId":"main"}
        ],
        "subscriptions": [{"id":"main","provider":"Antigravity","name":"Plan","profileId":"p",
            "machineId":"local","ownerId":"owner","enabled":true}]
    })
}

fn operator() -> Value {
    json!({"role":"Operator","subscriptionId":"main","duty":"ops-task-watch"})
}

fn order(crew: &Value, order: &Value, asker: Option<&str>) -> Value {
    ordered(crew, order, "hire-r1", asker).expect("staged")
}

#[test]
fn the_newcomers_of_a_plan_wait_once_and_a_duty_is_not_doubled() {
    let input = json!({ "software": true, "seed": "x", "roles": [
        { "id": "x-r1", "role": "Developer", "skills": ["web"], "department": "Build" },
        { "id": "x-r2", "role": "Architecture reviewer", "skills": [] },
    ] });
    let next = joined(&crew(), &input, "en")
        .ok()
        .flatten()
        .expect("staged");
    let ids: Vec<&Value> = list(&next, "hiring").iter().map(|q| &q["id"]).collect();
    assert_eq!(
        ids,
        [
            &json!("x-r1"),
            &json!("x-r2"),
            &json!("x-watch"),
            &json!("x-tracker")
        ]
    );
    assert_eq!(next["members"], crew()["members"]);
    assert_eq!(next["hiring"][0]["person"]["department"], "Build");
    assert_eq!(
        next["hiring"][1]["person"]["skills"],
        json!(["eng-architecture-check"])
    );
    assert_eq!(joined(&next, &input, "en"), Ok(None));
    // Nobody is left to hire: a repeat needs no connection to hire on.
    let mut unconnected = next.clone();
    unconnected["subscriptions"] = json!([]);
    assert_eq!(joined(&unconnected, &input, "en"), Ok(None));
    let mut declined = crew();
    declined["declinedDuties"] = json!([
        "ops-task-watch",
        "eng-architecture-check",
        "ops-task-manager"
    ]);
    let none = json!({ "software": true, "seed": "x", "roles": [] });
    assert_eq!(joined(&declined, &none, "en"), Ok(None));
}

/// Who is aboard joins the department the plan has work for them in, unless they have one already.
#[test]
fn a_plan_places_who_is_aboard_without_a_department() {
    let mut aboard = crew();
    aboard["declinedDuties"] = json!(["ops-task-watch", "ops-task-manager"]);
    for (id, department) in [("anna", json!(null)), ("oleg", json!("Lab"))] {
        let agent = json!({ "id": id, "kind": "agent", "name": id, "role": "Writer", "department": department });
        aboard["members"].as_array_mut().unwrap().push(agent);
    }
    let input = json!({ "software": false, "seed": "x", "roles": [], "members": [
        { "id": "anna", "department": "Sales" },
        { "id": "oleg", "department": "Sales" },
    ] });
    let next = joined(&aboard, &input, "en").unwrap().expect("placed");
    assert_eq!(next["members"][2]["department"], "Sales");
    assert_eq!(next["members"][3]["department"], "Lab");
    assert_eq!(joined(&next, &input, "en"), Ok(None));
}

/// A hire no model was chosen for never comes: the duty it was for is hired again.
#[test]
fn a_failed_hire_does_not_hold_a_duty() {
    let mut failed = order(&crew(), &operator(), None);
    let input = json!({ "software": false, "seed": "x", "roles": [] });
    let watch = |crew: &Value| {
        let next = joined(crew, &input, "en").unwrap().expect("the duties");
        list(&next, "hiring").iter().any(|q| q["id"] == "x-watch")
    };
    assert!(!watch(&failed));
    failed["hiring"][0]["unfit"] = json!(true);
    assert!(watch(&failed));
}

#[test]
fn a_newcomers_skills_go_into_the_profile_and_no_connection_is_told() {
    let mut person = json!({});
    let words = [
        json!("Programming"),
        json!("eng-programming"),
        json!("Invoices"),
        json!("Release notes"),
        json!("web"),
        json!("ops-schedule"),
    ];
    let own = json!({ "id": "custom-inv", "label": "Invoices", "instruction": "Count" });
    let colleague = json!({ "customSkills": [own.clone()] });
    learn(&mut person, &words, &[&colleague]);
    assert_eq!(
        person["skills"],
        json!(["eng-programming", "custom-inv", "Release notes"])
    );
    assert_eq!(person["customSkills"], json!([own]));
    let mut alone = crew();
    alone["subscriptions"] = json!([]);
    let none = json!({ "software": false, "seed": "x", "roles": [] });
    assert!(joined(&alone, &none, "en").is_err());
}

fn staged() -> Value {
    order(&crew(), &operator(), None)
}

/// A computer that is off, or a subscription that changed, holds its own hire only. The crew's `online` of
/// another computer is what some tab saved last: the server asks the computer instead.
#[test]
fn every_hire_that_can_be_configured_is_in_turn() {
    let mut crew = staged();
    crew["machines"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "id": "air", "name": "Air", "online": false }));
    let mut air = crew["subscriptions"][0].clone();
    air["id"] = json!("air-sub");
    air["machineId"] = json!("air");
    let mut gone = air.clone();
    gone["id"] = json!("gone-sub");
    gone["profileId"] = json!("another");
    crew["subscriptions"]
        .as_array_mut()
        .unwrap()
        .extend([air, gone]);
    let hire = |id: &str, sub: &str, machine: &str| {
        json!({ "id": id, "profileId": crew["hiring"][0]["profileId"],
            "person": { "id": id, "name": id, "subscriptionId": sub, "machineId": machine } })
    };
    let queue = json!([
        hire("changed", "gone-sub", "air"),
        hire("away", "air-sub", "air"),
        crew["hiring"][0],
    ]);
    crew["hiring"] = queue;
    let ids: Vec<&Value> = waiting(&crew).iter().map(|(p, _)| &p["id"]).collect();
    assert_eq!(ids, [&json!("away"), &json!("hire-r1")]);
}

fn two() -> Value {
    let mut crew = crew();
    crew["subscriptions"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"other","provider":"Claude","name":"Claude",
        "profileId":"q","machineId":"local","ownerId":"owner","enabled":true}));
    crew
}

#[test]
fn a_role_that_names_a_subscription_is_hired_on_it() {
    let input = json!({ "software": false, "seed": "x", "roles": [
        { "id": "x-r1", "role": "Developer", "skills": [] },
        { "id": "x-r2", "role": "Checker", "skills": [], "subscriptionId": "other" },
    ] });
    let next = joined(&two(), &input, "en").ok().flatten().expect("staged");
    assert_eq!(next["hiring"][0]["person"]["subscriptionId"], "main");
    assert_eq!(next["hiring"][1]["person"]["subscriptionId"], "other");
}

#[test]
fn an_order_waits_in_the_queue_and_is_no_member_yet() {
    let next = staged();
    assert_eq!(next["members"], crew()["members"]);
    let person = &next["hiring"][0]["person"];
    assert_eq!(next["hiring"][0]["id"], "hire-r1");
    assert_eq!(next["hiring"][0]["profileId"], "p");
    assert_eq!(person["id"], "hire-r1");
    assert_eq!(person["role"], "Operator");
    assert_eq!(person["subscriptionId"], "main");
    assert_eq!(person["machineId"], "local");
    assert_eq!(person["managerId"], "mira");
    assert_eq!(person["skills"], json!(["ops-task-watch"]));
    assert!(person["name"].as_str().is_some_and(|n| !n.is_empty()));
}

#[test]
fn a_hire_that_names_no_working_subscription_takes_the_default() {
    for hire in [
        json!({"role":"Operator"}),
        json!({"role":"Operator","subscriptionId":"gone"}),
    ] {
        let next = order(&crew(), &hire, None);
        assert_eq!(next["hiring"][0]["person"]["subscriptionId"], "main");
    }
}

#[test]
fn what_cannot_be_hired_is_told_why() {
    let why = |hire: Value, asker| ordered(&crew(), &hire, "hire-r1", asker).unwrap_err();
    assert_eq!(why(json!({"role":" "}), None), "a hire needs a role");
    for role in ["Coordinator", " Старпом "] {
        assert!(
            why(json!({"role": role}), None).contains("aboard already"),
            "{role}"
        );
    }
    assert!(why(operator(), Some("anna")).contains("subscription of their own"));
    let next = order(&crew(), &json!({"role": "a".repeat(120)}), None);
    assert_eq!(next["hiring"][0]["person"]["role"], "a".repeat(100));
}

#[test]
fn a_subscription_at_its_limit_still_takes_the_hire_into_the_queue() {
    let mut full = crew();
    full["subscriptions"][0]["limitPercent"] = json!(1);
    assert_eq!(
        order(&full, &operator(), None)["hiring"][0]["id"],
        "hire-r1"
    );
}

/// A post hired by its title and named by the plan or the standing duties is one newcomer.
#[test]
fn a_post_hired_by_its_title_comes_aboard_once() {
    let hire = json!({"role":"Architecture reviewer","subscriptionId":"main"});
    let hired = order(&crew(), &hire, None);
    let plan = json!({ "software": true, "seed": "x", "roles": [] });
    let next = joined(&hired, &plan, "en").unwrap().expect("the watch");
    let reviewers = list(&next, "hiring")
        .iter()
        .filter(|q| q["person"]["skills"] == json!(["eng-architecture-check"]));
    assert_eq!(reviewers.count(), 1, "{next}");
}

#[test]
fn the_name_of_the_order_is_the_name_of_the_hire() {
    let named = |name: &str| {
        let hire = json!({"role":"Tester","subscriptionId":"main","name":name});
        order(&crew(), &hire, None)["hiring"][0]["person"].clone()
    };
    let female = |person: &Value| super::female(person["avatar"].as_u64().unwrap());
    // The portrait is picked at random: a listed name must fit it every time.
    for _ in 0..20 {
        let mark = named(" marco ");
        assert_eq!(mark["name"], "marco");
        assert!(!female(&mark));
        assert!(female(&named("Ada")));
    }
    assert_eq!(named("Марк")["name"], "Марк");
    for _ in 0..20 {
        for (portrait, she) in [("she", true), ("he", false)] {
            let hire = json!({"role":"Tester","name":"Нина","portrait":portrait});
            let next = order(&crew(), &hire, None);
            assert_eq!(female(&next["hiring"][0]["person"]), she);
        }
    }
    assert!(!named("  ")["name"].as_str().unwrap().is_empty());
}

#[test]
fn a_choice_from_the_list_makes_the_member_once() {
    let crew = staged();
    let pending = &crew["hiring"][0];
    let models = [json!({ "id": "actual", "efforts": ["medium", "high"] })];
    let choice = json!({"model":"actual","effort":"high","instructions":"Verify progress."});
    let person = chosen(pending, &models, &choice).expect("chosen");
    let next = approve(&crew, pending, &person).expect("hired");
    assert_eq!(next["hiring"], Value::Null);
    let hired = next["members"].as_array().unwrap().last().unwrap();
    assert_eq!(hired["model"], "actual");
    assert_eq!(hired["effort"], "high");
    assert_eq!(hired["prompt"], "Verify progress.");
    assert_eq!(approve(&next, pending, &person), None);
}

/// A long brief is cut to what a member takes, never a reason to leave the newcomer out.
#[test]
fn a_long_brief_still_makes_the_member() {
    let long = json!({"role":"Tester","subscriptionId":"main","instructions":"a".repeat(9000)});
    let crew = order(&crew(), &long, None);
    let models = [json!({ "id": "actual", "efforts": [] })];
    let choice = json!({"model":"actual","instructions":"Verify."});
    let person = chosen(&crew["hiring"][0], &models, &choice).expect("chosen");
    assert_eq!(person["prompt"], "a".repeat(8000));
}

#[test]
fn nothing_is_substituted_for_a_choice_outside_the_list() {
    let crew = staged();
    let models = [json!({ "id": "actual", "efforts": ["medium", "high"] })];
    for choice in [
        json!({}),
        json!({"model":"obsolete","effort":"high"}),
        json!({"model":"actual","effort":"xhigh"}),
        json!({"model":"actual"}),
    ] {
        assert_eq!(
            chosen(&crew["hiring"][0], &models, &choice),
            None,
            "{choice}"
        );
    }
}

#[test]
fn the_officers_file_names_the_tools_and_the_duties() {
    let told = instruction();
    assert!(told.starts_with("You are the first officer of the ship"));
    for tool in [
        "show_plan",
        "start_plan",
        "fail_goal",
        "configure_hire",
        "move_agent",
    ] {
        assert!(told.contains(tool), "{tool}");
    }
    let rule: Value = serde_json::from_str(told.lines().last().unwrap()).unwrap();
    assert!(!rule["duties"].as_array().unwrap().is_empty());
}

/// Nobody writes to the officer about a hire that waits: the answer says how to take it up again, and the tool takes
/// that call without a model.
#[test]
fn a_hire_that_cannot_be_configured_now_is_taken_up_by_the_officer() {
    super::super::super::ensure_catalog();
    let who = documents::crew_principal("mira", "Lara");
    let mut off = staged();
    off["subscriptions"][0]["enabled"] = json!(false);
    let left = next_step(&who, &off, "hire-r1").unwrap().unwrap();
    let next = "configure_hire with hire hire-r1";
    assert!(left.contains(next), "{left}");
    // Its models cannot be asked in a test either.
    let asked = configure(&who, &staged(), &json!({ "hire": "hire-r1" })).unwrap();
    assert!(asked["done"].as_str().unwrap().contains(next), "{asked}");
    let contract: Value =
        serde_json::from_str(include_str!("../contract/operations.json")).unwrap();
    let input = &contract["configure_hire"]["tool"]["input"];
    assert_eq!(input["required"], json!(["hire"]));
}

/// The captain's word reaches everything, a member's only what is theirs, an agent's and the ship's nothing;
/// with two people in the turn each must have the right.
#[test]
fn a_right_comes_from_the_people_in_the_turn() {
    let mut crew = crew();
    let members = crew["members"].as_array_mut().unwrap();
    for id in ["anna", "oleg"] {
        members.push(json!({"id":id,"kind":"human","name":id}));
    }
    let of = |askers: Value, act| {
        let person = |id: &Value| json!({ "id": id, "letter": "l1" });
        let people: Vec<_> = askers.as_array().unwrap().iter().map(person).collect();
        judge(&crew, &people, act)
    };
    let anna = Some(Some("anna".to_owned()));
    for act in ["dismiss", "entry", "goals"] {
        assert_eq!(of(json!(["captain"]), act), Some(None));
        assert_eq!(of(json!(["anna"]), act), None);
        assert_eq!(of(json!(["captain", "anna"]), act), None);
    }
    assert_eq!(of(json!(["captain", "mira"]), "plan"), Some(None));
    assert_eq!(of(json!(["anna"]), "hire"), anna);
    assert_eq!(of(json!(["captain", "anna"]), "hire"), anna);
    assert_eq!(of(json!(["anna", "oleg"]), "hire"), None);
    for nobody in [json!([]), json!(["mira"]), json!(["guest"])] {
        assert_eq!(of(nobody.clone(), "plan"), None, "{nobody}");
        assert_eq!(of(nobody, "entry"), None);
    }
    assert_eq!(of(json!([]), "goals"), Some(None));
    // The terminals of others: the dispatcher's own right and the captain's, not a member's.
    assert_eq!(of(json!([]), "terminal"), Some(None));
    assert_eq!(of(json!(["captain"]), "terminal"), Some(None));
    assert_eq!(of(json!(["anna"]), "terminal"), None);
    assert_eq!(of(json!(["captain", "anna"]), "terminal"), None);
}

/// The same hire told twice is one newcomer.
#[test]
fn a_second_hire_of_the_same_name_is_refused() {
    let hire = json!({"role":"Tester","name":"Vera"});
    let once = order(&crew(), &hire, None);
    assert!(
        ordered(&once, &hire, "hire-r2", None)
            .unwrap_err()
            .contains("already")
    );
    assert!(
        ordered(
            &crew(),
            &json!({"role":"Tester","name":" lara "}),
            "hire-r2",
            None
        )
        .is_err()
    );
}

#[test]
fn the_word_of_a_member_hires_on_their_own_subscription_or_not_at_all() {
    let mut crew = crew();
    crew["members"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"anna","kind":"human","name":"Anna"}));
    crew["subscriptions"].as_array_mut().unwrap().push(
        json!({"id":"hers","provider":"Claude","name":"Hers","profileId":"q",
        "machineId":"local","ownerId":"anna","enabled":true}),
    );
    // The officer named the captain's: the hire goes on hers.
    let regular = json!({"role":"Operator","subscriptionId":"main"});
    let next = order(&crew, &regular, Some("anna"));
    assert_eq!(next["hiring"][0]["person"]["subscriptionId"], "hers");
    let next = order(&crew, &operator(), None);
    assert_eq!(next["hiring"][0]["person"]["subscriptionId"], "main");
}

#[test]
fn a_member_hires_no_duty_over_the_whole_ship() {
    let mut crew = crew();
    crew["members"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"anna","kind":"human","name":"Anna"}));
    crew["subscriptions"].as_array_mut().unwrap().push(
        json!({"id":"hers","provider":"Claude","name":"Hers","profileId":"q",
        "machineId":"local","ownerId":"anna","enabled":true}),
    );
    let duties = [
        operator(),
        json!({"role":"Task manager","subscriptionId":"hers"}),
    ];
    for hire in &duties {
        let err = ordered(&crew, hire, "hire-r1", Some("anna")).unwrap_err();
        assert!(err.contains("only the captain"), "{hire}: {err}");
        assert!(ordered(&crew, hire, "hire-r1", None).is_ok(), "{hire}");
    }
    let reviewer = json!({"role":"Architecture reviewer","subscriptionId":"hers"});
    assert!(ordered(&crew, &reviewer, "hire-r1", Some("anna")).is_ok());
}

#[test]
fn a_hire_that_names_a_department_makes_it_with_its_head() {
    let press = json!({"role":"Editor","department":"Press","head":true});
    assert_eq!(
        drafts(&press, "h1"),
        [json!({ "name": "Press", "leadId": "h1" })]
    );
    assert!(drafts(&json!({"role":"Cook"}), "h1").is_empty());
    // A duty has its department.
    assert_eq!(drafts(&operator(), "h1"), [json!({ "name": "Operations" })]);
}

#[test]
fn the_officer_moves_an_agent_aboard_and_a_member_only_their_own() {
    let order = json!({"member":"lara","subscriptionId":"other"});
    let mut crew = two();
    crew["members"][1]["model"] = json!("gemini");
    let next = seated(&crew, &order, None).expect("moved");
    assert_eq!(next["members"][1]["subscriptionId"], "other");
    assert_eq!(next["members"][1]["machineId"], "local");
    // Another provider has its own models.
    assert!(next["members"][1]["model"].is_null());
    // Told again, nothing is left to do.
    assert_eq!(seated(&next, &order, None), None);
    assert_eq!(seated(&two(), &order, Some("guest")), None);
}

/// `crew()` with no agent aboard, then whoever `ordered` takes on, one by one.
fn team_of(person: &str, orders: &[Value]) -> Vec<Value> {
    let mut team = crew();
    team["members"] = json!([{"id":"owner","kind":"human","name":person,"role":"Captain"}]);
    for (at, hire) in orders.iter().enumerate() {
        team = ordered(&team, hire, &format!("hire-{at}"), None).expect("staged");
    }
    list(&team, "hiring").iter().map(|q| q["person"].clone()).collect()
}

fn ivans(people: &[Value]) -> Vec<usize> {
    let all = people.iter().enumerate();
    all.filter(|(_, p)| p["name"].as_str().is_some_and(|n| n.starts_with("Ivan")))
        .map(|(at, _)| at)
        .collect()
}

#[test]
fn ivan_is_one_of_the_first_five_in_any_place() {
    let hire = json!({"role":"Tester","subscriptionId":"main"});
    let mut places = [0; 5];
    for _ in 0..1000 {
        let team = team_of("Owner", &vec![hire.clone(); 8]);
        let at = ivans(&team);
        assert_eq!(at.len(), 1);
        assert_eq!(team[at[0]]["name"], "Ivan");
        assert!(!super::female(team[at[0]]["avatar"].as_u64().unwrap()));
        places[at[0]] += 1;
    }
    assert!(places.iter().all(|n| *n > 100), "{places:?}");
}

#[test]
fn a_name_or_a_portrait_of_the_order_stays_and_a_person_named_ivan_is_the_only_one() {
    let named: Vec<Value> = ["Anna", "Boris", "Vera", "Gleb", "Dina"]
        .map(|name| json!({"role":"Tester","subscriptionId":"main","name":name}))
        .to_vec();
    let women = vec![json!({"role":"Tester","subscriptionId":"main","portrait":"she"}); 5];
    let any = vec![json!({"role":"Tester","subscriptionId":"main"}); 5];
    for _ in 0..100 {
        let team = team_of("Owner", &named);
        let names: Vec<&Value> = team.iter().map(|p| &p["name"]).collect();
        assert_eq!(names, ["Anna", "Boris", "Vera", "Gleb", "Dina"]);
        assert!(ivans(&team_of("Owner", &women)).is_empty());
        assert!(ivans(&team_of("Ivan", &any)).is_empty());
    }
}

/// The same plan started again: a hire that can never come gives way to a new order of that person.
#[test]
fn a_plan_started_again_orders_anew_who_can_never_come() {
    let mut aboard = crew();
    aboard["declinedDuties"] = json!(["ops-task-watch", "ops-task-manager"]);
    let input = json!({ "software": false, "seed": "x", "roles": [{ "id": "x-r1", "role": "Developer" }] });
    let mut cut = joined(&aboard, &input, "en").unwrap().expect("staged");
    cut["hiring"][0]["unfit"] = json!(true);
    let again = joined(&cut, &input, "en").unwrap().expect("ordered anew");
    assert_eq!(list(&again, "hiring").len(), 1, "{again}");
    assert_eq!(again["hiring"][0]["id"], "x-r1");
    assert!(again["hiring"][0].get("unfit").is_none(), "{again}");
}

/// Who was excluded from the crew says nothing about what the project is.
#[test]
fn an_excluded_member_does_not_make_the_project_software() {
    let mut aboard = crew();
    let gone = json!({ "id": "gone", "kind": "agent", "profiles": ["software"], "excluded": { "at": 1 } });
    aboard["members"].as_array_mut().unwrap().push(gone);
    let input = json!({ "software": false, "seed": "x", "roles": [] });
    let next = joined(&aboard, &input, "en").unwrap().expect("the duties");
    let ids: Vec<&Value> = list(&next, "hiring").iter().map(|q| &q["id"]).collect();
    assert_eq!(ids, [&json!("x-watch"), &json!("x-tracker")]);
}
