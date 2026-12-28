use super::*;
use serde_json::json;

/// `said` of an answer that moves nobody: it asks nothing of the crew.
fn said(answer: &str, owners: bool, unpaid: bool, locale: &str) -> Value {
    super::said(answer, owners, unpaid, locale, &Value::Null, None)
}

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

const ORDER: &str =
    r#"{"action":"hire","role":"Operator","subscriptionId":"main","duty":"ops-task-watch"}"#;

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
    let mut failed = order(&crew(), ORDER, "hire-r1", None).expect("staged");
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

/// The answer a living officer gave to "Yes, we start" with a wish: hires, the changed plan and the yes.
#[test]
fn a_yes_beside_hires_and_a_changed_plan_is_still_a_yes() {
    let plan = r#"{"title":"Site","result":"r","branches":[{"title":"b","reason":"r","tasks":[
        {"title":"t","detail":"d","role":"Developer"}]}]}"#;
    let answer = format!("We start!\n{ORDER}\n{plan}\n{{\"approve\":true}}");
    let said = said(&answer, true, false, "en");
    assert_eq!(said["text"], "We start!", "{said}");
    assert_eq!(said["go"], true, "{said}");
    assert!(
        said["plan"].is_string() && said["refused"].is_null(),
        "{said}"
    );
}

#[test]
fn a_yes_beside_a_plan_that_cannot_be_read_starts_nothing() {
    for plan in [
        r#"{"title":"Site","branches":[{"title":"#,
        r#"{"title":"Site","branches":[]}"#,
    ] {
        let said = said(
            &format!("We start!\n{plan}\n{{\"approve\":true}}"),
            true,
            false,
            "en",
        );
        assert_eq!(said["go"], false, "{said}");
        let why = said["refused"].as_str().unwrap();
        assert!(why.contains("the yes beside it started nothing"), "{why}");
    }
    // A broken block that is no plan holds nothing back.
    let hire = r#"Go. {"action":"hire","role": {"approve":true}"#;
    assert_eq!(said(hire, true, false, "en")["go"], true);
}

/// A post hired by its title and named by the plan or the standing duties is one newcomer.
#[test]
fn a_post_hired_by_its_title_comes_aboard_once() {
    let hire = r#"{"action":"hire","role":"Architecture reviewer","subscriptionId":"main"}"#;
    let hired = order(&crew(), hire, "hire-r1", None).expect("staged");
    let plan = json!({ "software": true, "seed": "x", "roles": [] });
    let next = joined(&hired, &plan, "en").unwrap().expect("the watch");
    let reviewers = list(&next, "hiring")
        .iter()
        .filter(|q| q["person"]["skills"] == json!(["eng-architecture-check"]));
    assert_eq!(reviewers.count(), 1, "{next}");
}

#[test]
fn a_yes_that_is_not_one_goes_back_to_the_officer() {
    let said = said(r#"Go. {"approve":"true"}"#, true, false, "en");
    assert_eq!(said["text"], "Go.");
    assert!(said["refused"].is_string() && said["go"].is_null());
}

#[test]
fn an_order_waits_in_the_queue_once_and_is_no_member_yet() {
    let next = order(&crew(), ORDER, "hire-r1", None).expect("staged");
    assert_eq!(next["members"], crew()["members"]);
    let person = &next["hiring"][0]["person"];
    assert_eq!(next["hiring"][0]["id"], "hire-r1");
    assert_eq!(next["hiring"][0]["profileId"], "p");
    assert_eq!(person["id"], "hire-r1");
    assert_eq!(person["subscriptionId"], "main");
    assert_eq!(person["machineId"], "local");
    assert_eq!(person["managerId"], "mira");
    assert_eq!(person["skills"], json!(["ops-task-watch"]));
    assert!(person["name"].as_str().is_some_and(|n| !n.is_empty()));
    // The same answer again, also after a restart: the stored record refuses it.
    assert_eq!(order(&next, ORDER, "hire-r1", None), None);
}

#[test]
fn an_older_tab_that_staged_or_hired_first_is_not_doubled() {
    let mut hired = crew();
    hired["members"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"hire-r1","kind":"agent","name":"Sofia","role":"Operator"}));
    assert_eq!(order(&hired, ORDER, "hire-r1", None), None);
}

#[test]
fn talk_hires_nobody() {
    for answer in [
        "What if I hire an operator?",
        r#"{"action":"hire","role":"  ","subscriptionId":"main"}"#,
    ] {
        assert_eq!(order(&crew(), answer, "hire-r1", None), None, "{answer}");
    }
}

#[test]
fn a_hire_that_names_no_working_subscription_takes_the_default() {
    for answer in [
        r#"{"action":"hire","role":"Operator"}"#,
        r#"{"action":"hire","role":"Operator","subscriptionId":"gone"}"#,
    ] {
        let next = order(&crew(), answer, "hire-r1", None).expect("staged");
        assert_eq!(next["hiring"][0]["person"]["subscriptionId"], "main");
    }
}

#[test]
fn a_long_role_is_cut_and_a_missing_one_is_told() {
    let long = format!(r#"{{"action":"hire","role":"{}"}}"#, "a".repeat(120));
    let next = order(&crew(), &long, "hire-r1", None).expect("staged");
    assert_eq!(next["hiring"][0]["person"]["role"], "a".repeat(100));
    let shown = said(r#"Sure. {"action":"hire","role":" "}"#, true, false, "en");
    assert_eq!(shown["refused"], "a hire needs a role");
}

#[test]
fn a_subscription_at_its_limit_still_takes_the_hire_into_the_queue() {
    let mut full = crew();
    full["subscriptions"][0]["limitPercent"] = json!(1);
    let next = order(&full, ORDER, "hire-r1", None).expect("staged");
    assert_eq!(next["hiring"][0]["id"], "hire-r1");
}

#[test]
fn the_officer_says_whom_she_takes_and_not_her_order() {
    let words = |order: &str| hire_words(&serde_json::from_str(order).unwrap(), "en");
    assert_eq!(
        words(ORDER),
        "Taking on a new colleague: Operator. I will pick the model now."
    );
    assert_eq!(
        words(r#"{"action":"hire","role":" Analyst "}"#),
        "Taking on a new colleague: Analyst. I will pick the model now."
    );
}

#[test]
fn the_order_keeps_its_own_role_words_when_a_duty_matches() {
    let next = order(&crew(), ORDER, "hire-r1", None).expect("staged");
    assert_eq!(next["hiring"][0]["person"]["role"], "Operator");
}

#[test]
fn the_name_of_the_order_is_the_name_of_the_hire() {
    let named = |name: &str| {
        let answer = format!(
            r#"{{"action":"hire","role":"Tester","subscriptionId":"main","name":"{name}"}}"#
        );
        order(&crew(), &answer, "hire-r1", None).expect("staged")["hiring"][0]["person"].clone()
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
            let answer = format!(
                r#"{{"action":"hire","role":"Tester","name":"Нина","portrait":"{portrait}"}}"#
            );
            let next = order(&crew(), &answer, "hire-r1", None).expect("staged");
            assert_eq!(female(&next["hiring"][0]["person"]), she);
        }
    }
    assert_eq!(named("lara")["name"], "lara 2");
    assert!(!named("  ")["name"].as_str().unwrap().is_empty());
}

fn staged() -> Value {
    order(&crew(), ORDER, "hire-r1", None).expect("staged")
}

/// The page gives this id to the same letter (`stableRequestId` of the mailbox): an order waiting through
/// the update is asked once.
#[test]
fn the_letter_of_a_hire_has_the_id_the_page_gave_it() {
    let pending = json!({ "id": "hire-r1", "person": { "name": "Ада Lovelace 🚀" } });
    assert_eq!(letter_id(&pending), "hire_320c9b763bfe1252");
}

#[test]
fn a_choice_from_the_list_makes_the_member_once() {
    let crew = staged();
    let pending = &crew["hiring"][0];
    let models = [json!({ "id": "actual", "efforts": ["medium", "high"] })];
    let choice = r#"{"model":"actual","effort":"high","instructions":"Verify progress."}"#;
    let person = chosen(pending, &models, choice).expect("chosen");
    let next = approve(&crew, pending, &person).expect("hired");
    assert_eq!(next["hiring"], Value::Null);
    let hired = next["members"].as_array().unwrap().last().unwrap();
    assert_eq!(hired["model"], "actual");
    assert_eq!(hired["effort"], "high");
    assert_eq!(hired["prompt"], "Verify progress.");
    // The same answer again, or an older tab after the server: nothing more.
    assert_eq!(approve(&next, pending, &person), None);
}

/// The choice is read as every block of an answer is: with words around it, and with nothing to add to the role.
#[test]
fn a_choice_with_words_around_it_makes_the_member() {
    let crew = staged();
    let models = [json!({ "id": "actual", "efforts": ["medium", "high"] })];
    let choice = "This one fits:\n```json\n{\"model\":\"actual\",\"effort\":\"high\"}\n```\nDone.";
    let person = chosen(&crew["hiring"][0], &models, choice).expect("chosen");
    assert_eq!(person["model"], "actual");
}

/// A long brief is cut to what a member takes, never a reason to leave the newcomer out.
#[test]
fn a_long_brief_still_makes_the_member() {
    let long = "a".repeat(9000);
    let order_long = format!(
        r#"{{"action":"hire","role":"Tester","subscriptionId":"main","instructions":"{long}"}}"#
    );
    let crew = order(&crew(), &order_long, "hire-r1", None).expect("staged");
    let pending = &crew["hiring"][0];
    let models = [json!({ "id": "actual", "efforts": [] })];
    let choice = r#"{"model":"actual","effort":null,"instructions":"Verify."}"#;
    let person = chosen(pending, &models, choice).expect("chosen");
    assert_eq!(person["prompt"], "a".repeat(8000));
}

#[test]
fn nothing_is_substituted_for_a_choice_outside_the_list() {
    let crew = staged();
    let models = [json!({ "id": "actual", "efforts": ["medium", "high"] })];
    for choice in [
        "{}",
        "null",
        r#"{"model":"obsolete","effort":"high","instructions":""}"#,
        r#"{"model":"actual","effort":"xhigh","instructions":""}"#,
        r#"{"model":"actual","effort":null,"instructions":""}"#,
    ] {
        assert_eq!(
            chosen(&crew["hiring"][0], &models, choice),
            None,
            "{choice}"
        );
    }
}

#[test]
fn only_the_first_officers_answer_is_heard() {
    let owner = Principal {
        id: "crew:inbox".into(),
        name: "inbox".into(),
        email: String::new(),
        owner: false,
    };
    let heard = step_on(
        &json!({ "do": "apply", "agent": "kai" }),
        || Some(crew()),
        |_| panic!("{} writes nothing", owner.name),
    );
    assert_eq!(heard, Ok(json!({})));
}

/// F76: after the first officer is replaced, hiring is the successor's, and the excluded one's answer is not taken.
#[test]
fn the_successor_of_the_first_officer_hires() {
    let mut crew = crew();
    crew["members"][1]["excluded"] = json!({ "by": "owner", "at": 1 });
    crew["members"].as_array_mut().unwrap().push(json!(
        {"id":"ada","kind":"agent","role":"Coordinator","name":"Ada","subscriptionId":"main"}
    ));
    let record = std::cell::RefCell::new(crew);
    let answer = |agent: &str| {
        step_on(
            &json!({ "do": "apply", "agent": agent, "requestId": agent, "text": ORDER }),
            || Some(record.borrow().clone()),
            |edit| {
                let next = edit(&record.borrow());
                if let Some(next) = next {
                    *record.borrow_mut() = next;
                }
                Ok(())
            },
        )
    };
    answer("mira").unwrap();
    assert!(record.borrow()["hiring"].is_null());
    answer("ada").unwrap();
    let hiring = record.borrow()["hiring"].clone();
    assert_eq!(hiring[0]["id"], "hire-ada");
    assert_eq!(hiring[0]["person"]["managerId"], "ada");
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

/// The owner's order is data: a crew list that cannot be read hears nothing, so the mailbox keeps the answer
/// and tells it again.
#[test]
fn an_answer_is_not_taken_while_the_crew_cannot_be_read() {
    let input = json!({ "do": "apply", "agent": "mira", "requestId": "r1", "text": ORDER });
    assert_eq!(
        step_on(&input, || None, |_| Ok(())),
        Err(app_platform::operations::OperationError::Internal)
    );
}

/// The officer's answer is not lost while their subscription, or the one of the hire it chooses for, does not
/// work, or the crew cannot be written.
#[test]
fn an_answer_is_kept_until_it_can_be_taken() {
    let kept = Err(app_platform::operations::OperationError::Internal);
    let apply = |crew: &Value, request: &str, text: &str| {
        let input = json!({ "do": "apply", "agent": "mira", "requestId": request, "text": text });
        step_on(
            &input,
            || Some(crew.clone()),
            |_| panic!("nothing to write"),
        )
    };

    let mut off = crew();
    off["subscriptions"][0]["enabled"] = json!(false);
    assert_eq!(apply(&off, "r1", ORDER), kept);

    let mut waiting = staged();
    let mut own = waiting["subscriptions"][0].clone();
    own["id"] = json!("own");
    own["profileId"] = json!("own-profile");
    waiting["subscriptions"].as_array_mut().unwrap().push(own);
    waiting["members"][1]["subscriptionId"] = json!("own");
    let letter = letter_id(&waiting["hiring"][0]);
    let choice = r#"{"model":"actual","effort":null,"instructions":""}"#;
    let mut anew = waiting.clone();
    anew["subscriptions"][0]["profileId"] = json!("anew");
    waiting["subscriptions"][0]["enabled"] = json!(false);
    assert_eq!(apply(&waiting, &letter, choice), kept);
    assert_eq!(apply(&anew, &letter, choice), kept);

    let input = json!({ "do": "apply", "agent": "mira", "requestId": "r1", "text": ORDER });
    let busy = step_on(
        &input,
        || Some(crew()),
        |_| tried(Err((StatusCode::CONFLICT, String::new()))),
    );
    assert_eq!(busy, kept);
    let full = Err((StatusCode::INSUFFICIENT_STORAGE, String::new()));
    assert!(tried(full).is_err());
    let refused = Err((StatusCode::UNPROCESSABLE_ENTITY, String::new()));
    assert!(tried(refused).is_ok() && tried(Ok(None)).is_ok());
}

/// An answer no model can be taken from stays with the hire as its reason: it is not asked again and stands in
/// nobody's way.
#[test]
fn an_unfit_answer_is_written_at_the_hire_and_not_asked_again() {
    let crew = staged();
    let models = [json!({ "id": "actual", "efforts": ["high"] })];
    let answer = r#"{"model":"obsolete","effort":"high","instructions":""}"#;
    let next = choose(&crew, &crew["hiring"][0], &models, answer).expect("written");
    assert_eq!(next["hiring"][0]["unfit"], true);
    assert_eq!(next["members"], crew["members"]);
    assert!(waiting(&next).is_empty());
    let name = next["hiring"][0]["person"]["name"].as_str().unwrap();
    assert!(!news(&next).contains(name));
    assert!(news(&crew).contains(name));
}

/// While the models were asked for, the hire was given another manager: it joins under that one.
#[test]
fn a_choice_joins_the_hire_as_it_waits_now() {
    let asked = staged();
    let mut crew = asked.clone();
    crew["hiring"][0]["person"]["managerId"] = json!("nav");
    let models = [json!({ "id": "actual", "efforts": ["high"] })];
    let answer = r#"{"model":"actual","effort":"high","instructions":""}"#;
    let next = choose(&crew, &asked["hiring"][0], &models, answer).expect("joined");
    let joined = next["members"].as_array().unwrap().last().unwrap();
    assert_eq!(joined["managerId"], "nav");
    assert_eq!(joined["model"], "actual");
}

/// The officer learns the order's format from the server.
#[test]
fn the_officer_is_told_how_to_order_a_hire_on_the_listed_subscriptions() {
    let told = instruction();
    assert!(told.starts_with("You are the first officer of the ship"));
    assert!(told.contains(r#"{"action":"hire","role":"job title"#));
    let now = news(&crew());
    let listed: Value = serde_json::from_str(now.lines().last().unwrap()).unwrap();
    assert_eq!(
        listed["subscriptions"][0]["id"],
        crew()["subscriptions"][0]["id"]
    );
    assert!(listed["subscriptions"][0]["profileId"].is_null());
    let rule: Value = serde_json::from_str(told.lines().last().unwrap()).unwrap();
    assert!(!rule["duties"].as_array().unwrap().is_empty());
    assert!(rule["subscriptions"].is_null());
    let mut none = crew();
    none["subscriptions"] = json!([]);
    assert!(news(&none).starts_with("Aboard now: "));
}

/// A real key in a plan reaches neither the card nor a messenger; a word that only looks like one stays.
#[test]
fn a_plan_is_written_with_its_keys_masked() {
    let plan = r#"{"title":"Site","result":"Up","branches":[{"title":"A","reason":"r","tasks":[
        {"title":"t","detail":"key sk-0123456789abc,\nghp_0123456789abc and task-description-long","role":"x"}]}]}"#;
    let shown = said(plan, true, false, "en");
    let kept: Value = serde_json::from_str(shown["plan"].as_str().unwrap()).unwrap();
    assert_eq!(
        kept["branches"][0]["tasks"][0]["detail"],
        "key …,\n… and task-description-long"
    );
}

/// Whatever reads the chat gets words: the block of a plan or an order is cut off, a broken one too.
#[test]
fn the_block_of_an_answer_is_never_shown() {
    let plan = r#"{"title":"Site","result":"Up","branches":[{"title":"A","reason":"r","tasks":[{"title":"t","detail":"d","role":"x"}]}]}"#;
    let shown = said(
        &format!("Here is the plan.\n```json\n{plan}\n```"),
        true,
        false,
        "en",
    );
    assert_eq!(shown["text"], "Here is the plan.");
    let kept: Value = serde_json::from_str(shown["plan"].as_str().unwrap()).unwrap();
    assert_eq!(kept["title"], "Site");
    assert_eq!(said(plan, false, false, "en")["text"], "Site");
    let broken = said(
        r#"Here. {"title":"Site","branches":[{"title":"#,
        true,
        false,
        "en",
    );
    assert_eq!(broken["text"], "Here.");
    assert!(broken["refused"].is_string() && broken["plan"].is_null());
    let empty = said(r#"{"title":"Site","branches":[]}"#, true, false, "en");
    assert!(empty["refused"].is_string() && empty["plan"].is_null());
    let hire = said(&format!("Taking them.\n{ORDER}"), false, false, "en");
    assert_eq!(hire, json!({ "text": "Taking them." }));
    assert_ne!(said(ORDER, false, false, "en")["text"], "");
    assert!(order(&crew(), &format!("Taking them. {ORDER}"), "hire-r1", None).is_some());
    let yes = said(r#"Поехали. {"approve":true}"#, true, false, "ru");
    assert_eq!(yes["text"], "Поехали.");
    assert_eq!(yes["go"], true);
    let other = said(r#"{"approve":true}"#, false, false, "en");
    assert_eq!(other["go"], false);
    let change = said(r#"{"action":"tasks","change":[]}"#, false, false, "en");
    assert_eq!(
        (&change["text"], &change["tasks"]),
        (&json!(""), &json!(r#"{"action":"tasks","change":[]}"#))
    );
    for talk in [
        "What if {we} wait?",
        r#"{"action":"crew","reply":"a","text":"b"}"#,
    ] {
        assert_eq!(said(talk, true, false, "en"), json!({}));
    }
}

/// A newcomer with the officer's role would take the post: not staged, not announced, told back.
#[test]
fn nobody_is_hired_as_a_second_first_officer() {
    for role in ["Coordinator", " Старпом "] {
        let answer =
            json!({ "action": "hire", "role": role, "subscriptionId": "main" }).to_string();
        assert_eq!(order(&crew(), &answer, "hire-r1", None), None, "{role}");
        let shown = said(&format!("Look. {answer}"), false, false, "en");
        assert_eq!(shown["text"], "Look.");
        let why = shown["refused"].as_str().unwrap();
        assert!(why.contains("aboard already"), "{why}");
    }
}

#[test]
fn every_block_of_an_answer_is_taken_by_its_own_rule() {
    let board = r#"{"action":"tasks","change":[],"add":[{"title":"Cart"}]}"#;
    let both = format!(
        "I will hire, and the cart is on the board.\n```json\n{ORDER}\n```\nAnd the task:\n```json\n{board}\n```"
    );
    let shown = said(&both, false, false, "en");
    assert_eq!(
        shown["text"],
        "I will hire, and the cart is on the board.\n\nAnd the task:"
    );
    let tasks: Value = serde_json::from_str(shown["tasks"].as_str().unwrap()).unwrap();
    assert_eq!(tasks["add"][0]["title"], "Cart");
    assert!(shown["refused"].is_null());
    let hired = order(&crew(), &both, "hire-r1", None).expect("staged");
    assert_eq!(hired["hiring"].as_array().unwrap().len(), 1);

    let two = format!("{ORDER}\n{ORDER}");
    let hired = order(&crew(), &two, "hire-r1", None).expect("staged");
    let queue = hired["hiring"].as_array().unwrap();
    assert_eq!(
        (&queue[0]["id"], &queue[1]["id"]),
        (&json!("hire-r1"), &json!("hire-r1-2"))
    );
    assert_ne!(queue[0]["person"]["name"], queue[1]["person"]["name"]);
    assert_eq!(order(&hired, &two, "hire-r1", None), None);
}

#[test]
fn a_broken_block_refuses_only_itself() {
    let broken = r#"{"action":"tasks","add":[{"title":"Cart",}]}"#;
    for answer in [
        format!("Both.\n```json\n{broken}\n```\n```json\n{ORDER}\n```"),
        format!("Both. {broken} {ORDER}"),
    ] {
        let shown = said(&answer, false, false, "en");
        assert_eq!(shown["text"], "Both.", "{answer}");
        assert_eq!(shown["partly"], true);
        let why = shown["refused"].as_str().unwrap();
        assert!(why.contains(r#"{"action":"tasks""#), "{why}");
        assert!(
            order(&crew(), &answer, "hire-r1", None).is_some(),
            "{answer}"
        );
    }
}

#[test]
fn the_words_around_the_blocks_are_what_people_read() {
    let board = |text: &str| format!(r#"{{"action":"tasks","change":[],"text":"{text}"}}"#);
    let added = board("The task is added.");
    let shown = said(&format!("I hire.\n{ORDER}\n{added}"), false, false, "en");
    assert_eq!(shown["text"], "I hire.");
    let one = said(
        &format!("Igor is aboard already. {added}"),
        false,
        false,
        "en",
    );
    assert_eq!(one["text"], "Igor is aboard already.");
    let two = said(
        &format!("{added}\n{}", board("I wait.")),
        false,
        false,
        "en",
    );
    assert_eq!(two["text"], "The task is added.\nI wait.");
}

#[test]
fn the_word_of_a_member_hires_on_their_own_subscription_or_not_at_all() {
    let mut crew = crew();
    // Nothing of theirs: the captain's subscription is not taken, named or not, and they are told why.
    assert_eq!(order(&crew, ORDER, "hire-r1", Some("anna")), None);
    assert!(members_word(&crew, "anna").contains("no subscription that works now"));
    let shown = said(&format!("I take them on. {ORDER}"), false, true, "en");
    let text = shown["text"].as_str().unwrap();
    assert!(text.ends_with("(Settings, Subscriptions)."), "{text}");
    let people = crew["members"].as_array_mut().unwrap();
    people.push(json!({"id":"anna","kind":"human","name":"Anna"}));
    let subscriptions = crew["subscriptions"].as_array_mut().unwrap();
    subscriptions.push(
        json!({"id":"hers","provider":"Claude","name":"Hers","profileId":"q",
        "machineId":"local","ownerId":"anna","enabled":true}),
    );
    // The officer named the captain's: the hire goes on hers.
    let next = order(&crew, ORDER, "hire-r1", Some("anna")).expect("staged");
    assert_eq!(next["hiring"][0]["person"]["subscriptionId"], "hers");
    let note = members_word(&crew, "anna");
    assert!(note.ends_with("not the captain."), "{note}");
    // The captain keeps every choice.
    let next = order(&crew, ORDER, "hire-r1", None).expect("staged");
    assert_eq!(next["hiring"][0]["person"]["subscriptionId"], "main");
}

#[test]
fn only_the_captains_own_word_declares_the_goal_failed() {
    let answer = r#"Понял. {"action":"goal_failed"}"#;
    let owner = said(answer, true, false, "ru");
    assert_eq!(owner["text"], "Понял.");
    assert_eq!(owner["failed"], "Цель отмечена как проваленная.");
    let other = said(answer, false, false, "ru");
    assert_eq!(other["text"], "Понял.");
    assert!(other.get("failed").is_none());
    let bare = said(r#"{"action":"goal_failed"}"#, true, false, "ru");
    // Nothing is said before the mailbox knows what was written.
    assert_eq!(bare["text"], "");
    assert_eq!(bare["failed"], "Цель отмечена как проваленная.");
    let other = said(r#"{"action":"goal_failed"}"#, false, false, "ru");
    assert_eq!(other["text"], "");
    assert!(other.get("failed").is_none());
}

/// Two writers and a head are three hires and no plan: one department, made once, with its head.
#[test]
fn hires_that_name_a_department_make_one_with_its_head() {
    let block = |role: &str, more: &str| {
        format!(r#"{{"action":"hire","role":"{role}","subscriptionId":"sub"{more}}}"#)
    };
    let answer = [
        block("Writer", r#","department":"Press""#),
        block("Editor", r#","department":"Press","head":true"#),
        block("Cook", ""),
    ]
    .join("\n");
    let crew = json!({ "members": [{ "id": "h-1" }],
        "hiring": [{ "person": { "id": "h-1-2" } }, { "person": { "id": "h-1-3" } }] });
    assert_eq!(
        departments(&crew, &answer, "h-1"),
        [json!({ "name": "Press", "leadId": "h-1-2" })]
    );
    // Nothing was taken under another letter's number.
    assert!(departments(&crew, &answer, "h-2").is_empty());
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
fn the_officer_moves_an_agent_aboard_by_word_and_a_member_only_their_own() {
    let answer = r#"Done. {"action":"seat","member":"lara","subscriptionId":"other"}"#;
    let mut crew = two();
    crew["members"][1]["model"] = json!("gemini");
    let next = seated(&crew, answer, None).expect("moved");
    assert_eq!(next["members"][1]["subscriptionId"], "other");
    assert_eq!(next["members"][1]["machineId"], "local");
    // Another provider has its own models.
    assert!(next["members"][1]["model"].is_null());
    // Told again, nothing is left to do.
    assert_eq!(seated(&next, answer, None), None);
    assert_eq!(seated(&two(), answer, Some("guest")), None);
    let told = super::said(answer, false, false, "en", &two(), None);
    assert_eq!(told["text"], "Done.");
    let told = super::said(answer, false, false, "en", &two(), Some("guest"));
    assert!(told["refused"].is_string(), "{told}");
}
