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

const ORDER: &str =
    r#"{"action":"hire","role":"Operator","subscriptionId":"main","duty":"ops-task-watch"}"#;

#[test]
fn an_order_waits_in_the_queue_once_and_is_no_member_yet() {
    let next = order(&crew(), ORDER, "hire-r1").expect("staged");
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
    assert_eq!(order(&next, ORDER, "hire-r1"), None);
}

#[test]
fn an_older_tab_that_staged_or_hired_first_is_not_doubled() {
    let mut hired = crew();
    hired["members"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"hire-r1","kind":"agent","name":"Sofia","role":"Operator"}));
    assert_eq!(order(&hired, ORDER, "hire-r1"), None);
}

#[test]
fn talk_and_an_unknown_subscription_hire_nobody() {
    for answer in [
        "What if I hire an operator?",
        r#"{"action":"hire","role":"  ","subscriptionId":"main"}"#,
        r#"{"action":"hire","role":"Operator","subscriptionId":"gone"}"#,
    ] {
        assert_eq!(order(&crew(), answer, "hire-r1"), None, "{answer}");
    }
}

#[test]
fn a_subscription_at_its_limit_still_takes_the_hire_into_the_queue() {
    let mut full = crew();
    full["subscriptions"][0]["limitPercent"] = json!(1);
    let next = order(&full, ORDER, "hire-r1").expect("staged");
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
    let next = order(&crew(), ORDER, "hire-r1").expect("staged");
    assert_eq!(next["hiring"][0]["person"]["role"], "Operator");
}

#[test]
fn the_name_of_the_order_is_the_name_of_the_hire() {
    let named = |name: &str| {
        let answer = format!(
            r#"{{"action":"hire","role":"Tester","subscriptionId":"main","name":"{name}"}}"#
        );
        order(&crew(), &answer, "hire-r1").expect("staged")["hiring"][0]["person"].clone()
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
    assert_eq!(named("lara")["name"], "lara 2");
    assert!(!named("  ")["name"].as_str().unwrap().is_empty());
}

fn staged() -> Value {
    order(&crew(), ORDER, "hire-r1").expect("staged")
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

/// A long brief is cut to what a member takes, never a reason to leave the newcomer out.
#[test]
fn a_long_brief_still_makes_the_member() {
    let long = "a".repeat(9000);
    let order_long = format!(
        r#"{{"action":"hire","role":"Tester","subscriptionId":"main","instructions":"{long}"}}"#
    );
    let crew = order(&crew(), &order_long, "hire-r1").expect("staged");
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
    assert_eq!(
        step(&owner, &json!({ "do": "apply", "agent": "kai" })),
        Ok(json!({}))
    );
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
    let who = app_platform::documents::crew_principal("inbox", "inbox");
    let input = json!({ "do": "apply", "agent": "mira", "requestId": "r1", "text": ORDER });
    assert_eq!(
        step_on(&who, &input, || None),
        Err(app_platform::operations::OperationError::Internal)
    );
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
    assert!(!instruction(&next).contains(name));
    assert!(instruction(&crew).contains(name));
}

/// The officer learns the order's format from the server.
#[test]
fn the_officer_is_told_how_to_order_a_hire_on_the_listed_subscriptions() {
    let told = instruction(&crew());
    assert!(told.starts_with("You are here to find out what the captain wants"));
    assert!(told.contains("somebody is needed"));
    assert!(told.contains(r#"{"action":"hire","role":"job title"#));
    let listed: Value = serde_json::from_str(told.lines().last().unwrap()).unwrap();
    assert_eq!(
        listed["subscriptions"][0]["id"],
        crew()["subscriptions"][0]["id"]
    );
    assert!(listed["subscriptions"][0]["profileId"].is_null());
    assert!(!listed["duties"].as_array().unwrap().is_empty());
    let mut none = crew();
    none["subscriptions"] = json!([]);
    assert!(instruction(&none).starts_with(PLAN_ORDER.trim()));
    assert!(instruction(&none).contains("\nAboard now: "));
}

/// Whatever reads the chat gets words: the block of a plan or an order is cut off, a broken one too.
#[test]
fn the_block_of_an_answer_is_never_shown() {
    let plan = r#"{"title":"Site","result":"Up","branches":[{"title":"A","reason":"r","tasks":[{"title":"t","detail":"d","role":"x"}]}]}"#;
    let shown = said(
        &format!("Here is the plan.\n```json\n{plan}\n```"),
        true,
        "en",
    );
    assert_eq!(shown["text"], "Here is the plan.");
    let kept: Value = serde_json::from_str(shown["plan"].as_str().unwrap()).unwrap();
    assert_eq!(kept["title"], "Site");
    assert_eq!(said(plan, false, "en")["text"], "Let me show you the plan.");
    let broken = said(r#"Here. {"title":"Site","branches":[{"title":"#, true, "en");
    assert_eq!(broken["text"], "Here.");
    assert!(broken["refused"].is_string() && broken["plan"].is_null());
    let empty = said(r#"{"title":"Site","branches":[]}"#, true, "en");
    assert!(empty["refused"].is_string() && empty["plan"].is_null());
    let hire = said(&format!("Taking them.\n{ORDER}"), false, "en");
    assert_eq!(hire, json!({ "text": "Taking them." }));
    assert_ne!(said(ORDER, false, "en")["text"], "");
    assert!(order(&crew(), &format!("Taking them. {ORDER}"), "hire-r1").is_some());
    let yes = said(r#"Поехали. {"approve":true}"#, true, "ru");
    assert_eq!(yes["text"], "Поехали.");
    assert_eq!(yes["go"], true);
    let no = said(r#"{"approve":true}"#, false, "en");
    assert_eq!(no["go"], false);
    assert_eq!(no["text"], "Waiting for the captain's yes.");
    let change = said(r#"{"action":"tasks","change":[]}"#, false, "en");
    assert_eq!(
        (&change["text"], &change["tasks"]),
        (&json!(""), &json!(r#"{"action":"tasks","change":[]}"#))
    );
    for talk in [
        "What if {we} wait?",
        r#"{"action":"crew","reply":"a","text":"b"}"#,
    ] {
        assert_eq!(said(talk, true, "en"), json!({}));
    }
}
