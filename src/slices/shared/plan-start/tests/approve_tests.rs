use super::*;
use std::collections::BTreeMap;

const PLAN: &str = r#"{"title":"Shop","result":"It sells","branches":[{"title":"Site","reason":"to sell","tasks":[
{"title":"Pages","detail":"d","criteria":"c","difficulty":"3","role":"Developer","skills":["web"],"area":"software"},
{"title":"Words","detail":"d","role":"анна","skills":[],"area":""},
{"title":"Money","detail":"d","role":"Captain","after":["1",2,"0","x"]},
{"title":"Tests","detail":"d","role":"developer","skills":["web","tests"]}]}],
"departments":[{"name":"Sales","lead":"2","tasks":["3"]},{"name":"Build","purpose":"p","lead":"2","tasks":["4"]}]}"#;

fn crew() -> Value {
    json!({ "firstOfficer": "mira", "members": [
        { "id": "captain", "name": "Ivan", "kind": "human", "role": "Owner" },
        { "id": "mira", "name": "Мира", "kind": "agent", "role": "First officer" },
        { "id": "a1", "name": "Анна", "kind": "agent", "role": "Writer" },
    ] })
}

fn input() -> Value {
    let plan: Value = serde_json::from_str(PLAN).unwrap();
    json!({ "plan": plan, "letter": "letter-0001" })
}

/// Who sees no card gets the plan under the officer's words.
#[test]
fn the_letter_carries_the_plan_in_short_for_who_sees_no_card() {
    let plan: Value = serde_json::from_str(PLAN).unwrap();
    let send = words::letter("plan-1", "Here is how.", &plan, "ru-RU");
    assert_eq!(send["text"], "Here is how.");
    assert_eq!(
        send["below"],
        "Shop\nIt sells\n\n01 Site · задач: 4\nРоли: Developer, анна, Captain, developer\n\
         Отделы: Sales, Build\nЧтобы начать, ответьте: да."
    );
    let bare = words::letter("plan-1", "Shop", &plan, "en");
    assert!(bare["below"].as_str().unwrap().starts_with("It sells\n"));
}

/// The criteria the captain said yes to reach the board whole.
#[test]
fn criteria_go_to_the_board_as_long_as_it_takes() {
    let mut plan: Value = serde_json::from_str(PLAN).unwrap();
    let long = "ъ".repeat(2001);
    plan["branches"][0]["tasks"][0]["criteria"] = json!(long);
    let planned = planned(&plan, &crew(), "mira", "x");
    assert_eq!(planned.tasks[0]["acceptanceCriteria"], "ъ".repeat(2000));
}

/// Who is aboard takes their work by name; a role nobody has is one newcomer however often it is named.
#[test]
fn people_aboard_are_used_and_a_new_role_is_one_newcomer() {
    let planned = planned(&serde_json::from_str(PLAN).unwrap(), &crew(), "mira", "x");
    let owners: Vec<&Value> = planned.tasks.iter().map(|t| &t["ownerIds"][0]).collect();
    assert_eq!(
        owners,
        [
            &json!("x-r1"),
            &json!("a1"),
            &json!("captain"),
            &json!("x-r1")
        ]
    );
    assert_eq!(
        planned.roles,
        [
            json!({ "id": "x-r1", "role": "Developer", "skills": ["web", "tests"], "department": "Build" })
        ]
    );
    assert_eq!(
        planned.members,
        [json!({ "id": "a1", "department": "Sales" })]
    );
    assert_eq!(planned.departments[1]["leadId"], "a1");
    assert_eq!(planned.tasks[2]["after"], json!(["x-t1", "x-t2"]));
    assert!(planned.tasks[0].get("after").is_none());
    assert_eq!(planned.tasks[0]["difficulty"], 3);
    assert!(planned.software);
}

/// A role that would make a newcomer the first officer is the officer's own work.
#[test]
fn an_officers_role_of_the_plan_is_the_officer() {
    for role in ["Координатор", "Orchestrator", "First mate"] {
        let plan = json!({ "branches": [{ "tasks": [{ "role": role }] }] });
        let planned = planned(&plan, &crew(), "mira", "x");
        assert_eq!(planned.tasks[0]["ownerIds"][0], "mira", "{role}");
        assert!(planned.roles.is_empty(), "{role}");
    }
}

/// The crew after the newcomer joined gives the same owners: a repeat names the same people.
#[test]
fn a_repeat_after_the_hire_names_the_same_people() {
    let mut joined = crew();
    joined["hiring"] = json!([{ "id": "letter0001-r1",
        "person": { "id": "letter0001-r1", "name": "Lev", "role": "Developer", "kind": "agent" } }]);
    let plan = serde_json::from_str(PLAN).unwrap();
    let (first, again) = (
        planned(&plan, &crew(), "mira", "letter0001"),
        planned(&plan, &joined, "mira", "letter0001"),
    );
    assert_eq!(first.tasks, again.tasks);
    assert_eq!(first.departments, again.departments);
    assert!(again.roles.is_empty());
}

/// Work is not given to a hire no model was chosen for: the role is hired anew.
#[test]
fn a_failed_hire_takes_no_work_of_the_plan() {
    let mut failed = crew();
    failed["hiring"] = json!([{ "id": "hire-1", "unfit": true,
        "person": { "id": "hire-1", "name": "Lev", "role": "Developer", "kind": "agent" } }]);
    let planned = planned(&serde_json::from_str(PLAN).unwrap(), &failed, "mira", "x");
    assert_eq!(planned.tasks[0]["ownerIds"][0], "x-r1");
    assert_eq!(planned.roles[0]["id"], "x-r1");
}

/// A stop between any two steps is finished by the repeat: every step is asked again with the same ids, and
/// the goal is confirmed only when all the rest is written.
#[test]
fn a_start_cut_short_anywhere_is_finished_by_the_repeat() {
    let steps = [CREW, MEDIA, BOARD, DEPARTMENTS, GOALS];
    for stop in 0..steps.len() {
        let mut written: BTreeMap<String, Value> = BTreeMap::new();
        let mut asked = 0;
        let cut = approve(&crew(), &Value::Null, &input(), |slice, value| {
            if asked == stop {
                return Err(OperationError::Internal);
            }
            asked += 1;
            written.insert(slice.to_owned(), value);
            Ok(json!({}))
        });
        assert!(cut.is_err());
        assert!(!written.contains_key(GOALS));
        let before = written.clone();
        // The newcomers ordered before the cut wait in the queue: the repeat names them, not new ones.
        let mut now = crew();
        if let Some(ordered) = before.get(CREW) {
            let waiting = |role: &Value| json!({ "id": role["id"], "person": role });
            now["hiring"] = rows(ordered, "roles").map(waiting).collect();
        }
        approve(&now, &Value::Null, &input(), |slice, value| {
            let name = slice.to_owned();
            // Crew alone is asked with less: nobody is left to order.
            let same = before.get(&name).is_none_or(|old| *old == value);
            assert!(same || slice == CREW, "{name}");
            written.insert(name, value);
            Ok(json!({}))
        })
        .unwrap();
        assert_eq!(written.len(), steps.len());
    }
}

/// A refusal stops the start and is given back with its reason; one that passes by itself is only repeated.
#[test]
fn a_step_that_cannot_pass_is_told_and_a_passing_one_is_not() {
    for (status, told) in [(400, true), (409, false), (500, false)] {
        let mut asked = Vec::new();
        let done = approve(&crew(), &Value::Null, &input(), |slice, _| {
            asked.push(slice.to_owned());
            Ok(if slice == BOARD {
                json!({ "outcome": "refused", "status": status, "message": "too many" })
            } else {
                json!({})
            })
        });
        assert_eq!(done.ok(), told.then(|| Some(json!("too many"))));
        assert_eq!(asked, [CREW, MEDIA, BOARD]);
    }
}

/// Nobody to hire on: nothing is written, so no task waits on a newcomer who was never ordered and none
/// the captain deleted comes back with the next try.
#[test]
fn a_refused_hire_writes_nothing() {
    let mut asked = Vec::new();
    let done = approve(&crew(), &Value::Null, &input(), |slice, _| {
        asked.push(slice.to_owned());
        Ok(if slice == CREW {
            json!({ "outcome": "refused", "status": 400, "message": "no subscription" })
        } else {
            json!({})
        })
    });
    assert_eq!(done, Ok(Some(json!("no subscription"))));
    assert_eq!(asked, [CREW]);
}

#[test]
fn a_launched_goal_is_only_added_to() {
    let goal = json!({ "title": "Shop", "confirmed": true });
    let mut asked = Vec::new();
    approve(&crew(), &goal, &input(), |slice, _| {
        asked.push(slice.to_owned());
        Ok(json!({}))
    })
    .unwrap();
    assert_eq!(asked, [CREW, MEDIA, BOARD, DEPARTMENTS]);
}

#[test]
fn a_failed_goal_is_stated_anew_by_the_next_start() {
    let goal = json!({ "title": "Shop", "confirmed": true, "failed": { "title": "Shop" } });
    let mut last = String::new();
    approve(&crew(), &goal, &input(), |slice, _| {
        last = slice.to_owned();
        Ok(json!({}))
    })
    .unwrap();
    assert_eq!(last, GOALS);
}

#[test]
fn a_task_that_names_a_subscription_hands_it_to_its_newcomer() {
    let mut plan: Value = serde_json::from_str(PLAN).unwrap();
    plan["branches"][0]["tasks"][0]["subscriptionId"] = json!("s2");
    let planned = planned(&plan, &crew(), "mira", "x");
    assert_eq!(planned.roles[0]["subscriptionId"], "s2");
}

/// A plan the page cannot draw is refused before anything is kept or sent; a key in it is masked.
#[test]
fn a_plan_that_cannot_be_drawn_is_not_shown() {
    let plan: Value = serde_json::from_str(PLAN).unwrap();
    assert_eq!(unread(&plan), None);
    for key in ["title", "result", "branches"] {
        let mut bad = plan.clone();
        bad[key] = Value::Null;
        assert!(unread(&bad).is_some(), "{key}");
    }
    let mut bad = plan.clone();
    bad["branches"][0]["tasks"][0]["role"] = json!(" ");
    assert!(unread(&bad).is_some());
    for (first, second) in [(json!([1]), json!([])), (json!([2]), json!(["1"]))] {
        let mut bad = plan.clone();
        let task = bad["branches"][0]["tasks"][0].clone();
        let mut pair = [task.clone(), task];
        pair[0]["after"] = first;
        pair[1]["after"] = second;
        bad["branches"][0]["tasks"] = json!(pair);
        assert!(unread(&bad).is_some(), "{pair:?}");
    }
    let key = format!("sk-ant-api03-{}", "a1B2".repeat(12));
    let mut keyed = plan;
    keyed["result"] = json!(format!("with {key}"));
    mask_keys(&mut keyed);
    assert!(!keyed.to_string().contains(&key));
}

#[test]
fn the_shown_plan_is_read_with_whether_it_is_started() {
    assert!(read(&Value::Null)["refused"].is_string());
    let done = read(&json!({ "letter": "plan-1", "plan": { "title": "Shop" }, "started": true }));
    let plan: Value = serde_json::from_str(done["done"].as_str().unwrap()).unwrap();
    assert_eq!(
        plan,
        json!({ "started": true, "plan": { "title": "Shop" } })
    );
}
