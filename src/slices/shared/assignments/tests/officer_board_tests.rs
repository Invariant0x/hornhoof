use super::*;
use std::collections::BTreeSet;

fn board() -> Value {
    json!({
        "scope": "Project",
        "subgoals": [{"id": "data", "title": "Collect data", "reason": "For the report"}],
        "items": [
            {"id": "a", "goalId": "data", "title": "Table", "detail": "", "ownerIds": [], "status": "done"},
        ],
    })
}

fn dev() -> Value {
    json!({"id": "dev", "name": "Anna", "role": "Developer"})
}

fn crew() -> Value {
    json!({"members": [
        {"id": "dev", "name": "Anna", "kind": "agent", "subscriptionId": "s1"},
        {"id": "u1", "name": "Boris", "kind": "human"},
    ]})
}

#[test]
fn who_answers_for_a_task_is_changed_on_the_task_itself() {
    super::super::super::ensure_catalog();
    let mut crew = crew();
    let captain = json!({"id": "captain", "name": "Captain", "kind": "human"});
    crew["members"].as_array_mut().unwrap().push(captain);
    let mut board = board();
    board["items"][0]["responsibleId"] = json!("u1");
    let reply = r#"{"action":"tasks","change":[{"id":"a","responsible":"Captain"}]}"#;
    let next = apply(reply, &board, &crew, &BTreeSet::new(), true, 7)
        .0
        .unwrap();
    assert_eq!(next["items"].as_array().unwrap().len(), 1);
    assert_eq!(next["items"][0]["responsibleId"], "captain");
}

#[test]
fn a_task_goes_to_a_person_named_and_somebody_is_named_to_answer() {
    super::super::super::ensure_catalog();
    let reply = r#"{"action":"tasks","add":[{"goalId":"data","title":"Sign","ownerIds":["Boris"],"responsible":"boris"}]}"#;
    let next = apply(reply, &board(), &crew(), &BTreeSet::new(), true, 7)
        .0
        .unwrap();
    assert_eq!(next["items"][1]["ownerIds"], json!(["u1"]));
    assert_eq!(next["items"][1]["responsibleId"], "u1");
}

#[test]
fn a_letter_is_written_for_an_empty_queue_under_agreed_sub_goals() {
    let dev = dev();
    let text = letter(&board(), &[&dev]).unwrap().1;
    // With nothing to do no word is asked for: the captain's talk gets none.
    assert!(
        text.ends_with(r#"{"action":"silent"} alone sends nothing."#),
        "{text}"
    );
    // What was finished goes to the captain with its files, not as words about where they lie.
    assert!(
        text.contains(r#"{"action":"captain","text":"…","files":["ID or name"]}"#),
        "{text}"
    );
    assert!(text.contains("- dev «Anna» Developer"), "{text}");
    assert!(
        text.contains("- data «Collect data»") && text.contains("- a «Table» done"),
        "{text}"
    );
    for status in ["pending", "active"] {
        let mut busy = board();
        busy["items"][0]["status"] = json!(status);
        assert_eq!(letter(&busy, &[&dev]), None, "{status}");
    }
    let mut none = board();
    none["subgoals"] = json!([]);
    assert_eq!(letter(&none, &[&dev]), None, "no agreed goal yet");
}

/// The tasks are saved by the board's own rule, as the tick writes them; what may not be added is left out.
#[test]
fn a_reply_adds_what_is_allowed_and_leaves_out_the_rest() {
    super::super::super::ensure_catalog();
    let reply = r#"Here: {"action":"tasks","add":[{"goalId":"new","title":"Outside","ownerIds":["dev"]},
        {"goalId":"data","title":"","ownerIds":["dev"]},{"goalId":"data","title":"Nobody"},
        {"goalId":"data","title":"Stranger","ownerIds":["ghost"]},
        {"goalId":"data","title":"Check","acceptanceCriteria":"Totals match","ownerIds":["ghost","dev"]}],
        "cancel":["a"]}"#;
    let next = apply(reply, &board(), &crew(), &BTreeSet::new(), true, 7)
        .0
        .unwrap();
    assert_eq!(rows(&next, "items").count(), 2);
    assert_eq!(next["items"][0]["status"], "done");
    assert_eq!(next["items"][1]["title"], "Check");
    assert_eq!(next["items"][1]["ownerIds"], json!(["dev"]));
    assert_eq!(next["items"][1]["acceptanceCriteria"], "Totals match");
}

/// A task added by the answer is named by its number, one on the board by its id; a change may set the list.
#[test]
fn a_reply_says_what_a_task_follows() {
    super::super::super::ensure_catalog();
    let reply = r#"{"action":"tasks","add":[{"goalId":"data","title":"Count","ownerIds":["dev"],"after":["a"]},
        {"goalId":"data","title":"Check","ownerIds":["dev"],"after":[1]}],
        "change":[{"id":"a","after":["x"]}]}"#;
    let next = apply(reply, &board(), &crew(), &BTreeSet::new(), true, 7)
        .0
        .unwrap();
    assert_eq!(next["items"][0]["after"], json!(["x"]));
    assert_eq!(next["items"][1]["after"], json!(["a"]));
    assert_eq!(next["items"][2]["after"], json!(["officer-7-0"]));
}

/// A task the board did not take has nowhere to keep its files.
#[test]
fn files_go_only_to_the_tasks_on_the_board() {
    super::super::super::ensure_catalog();
    let reply = r#"{"action":"tasks","add":[{"goalId":"data","title":"Nobody","files":["lost.txt"]},
        {"goalId":"data","title":"Check","ownerIds":["dev"],"files":["kept.txt"]}],
        "change":[{"id":"a","files":["a.txt"]},{"id":"gone","files":["b.txt"]}]}"#;
    let next = apply(reply, &board(), &crew(), &BTreeSet::new(), true, 7).0;
    let kept = [("officer-7-1", "kept.txt"), ("a", "a.txt")];
    assert_eq!(
        files(reply, &next.unwrap(), 7),
        kept.map(|(task, file)| (task.to_owned(), vec![file.to_owned()]))
    );
}

#[test]
fn a_change_names_an_added_task_by_its_number() {
    super::super::super::ensure_catalog();
    let mut board = board();
    board["items"][0] = json!({"id": "a", "goalId": "data", "title": "Table", "detail": "",
        "ownerIds": ["dev"], "status": "active",
        "output": {"agentId": "dev", "text": "Done", "at": 5}});
    for after in ["[1]", r#"["1"]"#] {
        let reply = format!(
            r#"{{"action":"tasks","add":[{{"goalId":"data","title":"Count","ownerIds":["dev"]}}],
            "change":[{{"id":"a","status":"done","after":{after}}}]}}"#
        );
        let next = apply(&reply, &board, &crew(), &BTreeSet::new(), true, 7)
            .0
            .unwrap();
        assert_eq!(next["items"][0]["after"], json!(["officer-7-0"]), "{after}");
        assert_eq!(next["items"][0]["status"], "done", "{after}");
    }
}

#[test]
fn a_reply_without_an_allowed_task_changes_nothing() {
    super::super::super::ensure_catalog();
    for reply in [
        "Nothing to add.",
        r#"{"action":"crew_vote"}"#,
        r#"{"action":"tasks","add":[]}"#,
        r#"{"action":"tasks","add":[{"goalId":"new","title":"Outside","ownerIds":["dev"]}]}"#,
    ] {
        assert_eq!(
            apply(reply, &board(), &crew(), &BTreeSet::new(), true, 1).0,
            None,
            "{reply}"
        );
    }
}

#[test]
fn the_officer_changes_the_board_as_the_captain_does() {
    super::super::super::ensure_catalog();
    let mut board = board();
    let result = json!({"agentId": "dev", "text": "Done", "at": 5});
    board["items"][0] = json!({"id": "a", "goalId": "data", "title": "Table", "detail": "",
        "ownerIds": ["dev"], "status": "active", "output": result});
    let accept = r#"{"action":"tasks","change":[{"id":"a","status":"done"}]}"#;
    let next = apply(accept, &board, &crew(), &BTreeSet::new(), true, 1)
        .0
        .unwrap();
    assert_eq!(next["items"][0]["status"], "done");
    let back = r#"{"action":"tasks","change":[{"id":"a","remark":"Add totals"}],
        "goals":[{"id":"send","title":"Send it","reason":"They wait"}]}"#;
    let next = apply(back, &board, &crew(), &BTreeSet::new(), true, 1)
        .0
        .unwrap();
    assert_eq!(next["items"][0]["remark"], "Add totals");
    assert_eq!(next["items"][0]["returns"], 1);
    assert_eq!(next["subgoals"][1]["id"], "send");
    assert_eq!(
        apply(back, &next, &crew(), &BTreeSet::new(), true, 1).0,
        None,
        "read again, it changes nothing"
    );
    let forged =
        r#"{"action":"tasks","change":[{"id":"a","output":{"text":"Mine"}},{"id":"none"}]}"#;
    assert_eq!(
        apply(forged, &board, &crew(), &BTreeSet::new(), true, 1).0,
        None
    );
    assert_eq!(
        apply(forged, &board, &crew(), &BTreeSet::new(), true, 1).1,
        ["none: no such task"]
    );
}

#[test]
fn an_agent_not_the_officer_puts_tasks_and_closes_a_persons_on_their_word() {
    super::super::super::ensure_catalog();
    let add = r#"{"action":"tasks","add":[
        {"goalId":"data","title":"Publish","ownerIds":["Boris"]},
        {"goalId":"data","title":"Draft","ownerIds":["Anna"]}]}"#;
    let next = apply(add, &board(), &crew(), &BTreeSet::new(), false, 1)
        .0
        .unwrap();
    let added = next["items"].as_array().unwrap();
    let person = added.iter().find(|t| t["title"] == "Publish").unwrap();
    assert_eq!(person["ownerIds"], json!(["u1"]));
    assert!(added.iter().any(|t| t["title"] == "Draft"));
    let done = json!({"action":"tasks","change":[{"id":person["id"],"status":"done"}]});
    let (closed, why) = apply(
        &done.to_string(),
        &next,
        &crew(),
        &BTreeSet::new(),
        false,
        2,
    );
    assert_eq!(why, Vec::<String>::new());
    let closed = closed.unwrap();
    let rows = closed["items"].as_array().unwrap();
    assert!(
        rows.iter()
            .any(|t| t["id"] == person["id"] && t["status"] == "done")
    );
}

/// A change names who does a task as an added one does: by id or by name.
#[test]
fn a_change_gives_a_task_to_somebody_by_name() {
    super::super::super::ensure_catalog();
    let reply =
        r#"{"action":"tasks","change":[{"id":"a","status":"pending","ownerIds":["@anna","u1"]}]}"#;
    let next = apply(reply, &board(), &crew(), &BTreeSet::new(), false, 7)
        .0
        .unwrap();
    assert_eq!(next["items"][0]["ownerIds"], json!(["dev", "u1"]));
}

/// The officer takes somebody on and gives them a task in one answer.
#[test]
fn a_task_goes_to_a_hire_on_its_way_and_not_to_one_that_failed() {
    super::super::super::ensure_catalog();
    let mut crew = crew();
    crew["hiring"] = json!([
        {"id": "h1", "person": {"id": "h1", "name": "Yara", "kind": "agent"}},
        {"id": "h2", "unfit": true, "person": {"id": "h2", "name": "Rex", "kind": "agent"}},
    ]);
    let said = |who: &str| {
        let change = json!({"id": "a", "status": "pending", "ownerIds": [who]});
        let reply = json!({"action": "tasks", "change": [change]}).to_string();
        apply(&reply, &board(), &crew, &BTreeSet::new(), false, 7)
    };
    assert_eq!(
        said("Yara").0.unwrap()["items"][0]["ownerIds"],
        json!(["h1"])
    );
    assert_eq!(said("Rex").1, ["a: Rex is nobody of the team"]);
}

/// Somebody who cannot take a task is told as nobody of the team, not written down to be "no longer aboard".
#[test]
fn a_name_nobody_can_take_a_task_by_is_refused() {
    super::super::super::ensure_catalog();
    let mut crew = crew();
    let new = json!({"id": "new", "name": "Vera", "kind": "agent"});
    crew["members"].as_array_mut().unwrap().push(new);
    let mut board = board();
    board["items"][0]["status"] = json!("pending");
    board["items"][0]["ownerIds"] = json!(["new"]);
    let said = |change: Value| {
        let reply = json!({"action": "tasks", "change": [change]}).to_string();
        apply(&reply, &board, &crew, &BTreeSet::new(), false, 7)
    };
    for change in [
        json!({"id": "a", "ownerIds": ["Vera"]}),
        json!({"id": "a", "ownerIds": ["dev"], "responsible": "Vera"}),
    ] {
        let why = vec!["a: Vera is nobody of the team".to_owned()];
        assert_eq!(said(change), (None, why));
    }
    // One who stands on the task already may stay beside another.
    let (next, why) = said(json!({"id": "a", "ownerIds": ["new", "Anna"]}));
    assert_eq!(why, Vec::<String>::new());
    assert_eq!(next.unwrap()["items"][0]["ownerIds"], json!(["new", "dev"]));
    // An added task is kept, and the usual person answers for it.
    let add = r#"{"action":"tasks","add":[{"goalId":"data","title":"Sign","ownerIds":["Boris"],"responsible":"Vera"}]}"#;
    let (next, why) = apply(add, &board, &crew, &BTreeSet::new(), false, 7);
    assert_eq!(why, ["Sign: Vera is nobody of the team"]);
    assert_eq!(next.unwrap()["items"][1].get("responsibleId"), None);
}

/// An empty word names nobody: the change is taken, and the usual person answers for the task again.
#[test]
fn an_empty_responsible_is_the_usual_person() {
    super::super::super::ensure_catalog();
    let mut board = board();
    board["items"][0]["status"] = json!("pending");
    board["items"][0]["responsibleId"] = json!("u1");
    let reply = r#"{"action":"tasks","change":[{"id":"a","title":"Clean","responsible":""}],"add":[{"goalId":"data","title":"Sign","ownerIds":["Boris"],"responsible":""}]}"#;
    let (next, why) = apply(reply, &board, &crew(), &BTreeSet::new(), false, 7);
    assert_eq!(why, Vec::<String>::new());
    let items = &next.unwrap()["items"];
    assert_eq!(items[0]["title"], "Clean");
    assert_eq!(items[0]["responsibleId"], "");
    assert_eq!(items[1]["title"], "Sign");
}

#[test]
fn a_rewritten_task_is_told_once_to_the_doer_who_began_it() {
    super::super::super::ensure_catalog();
    let row = |status: &str, criteria: &str| {
        json!({"id":"t-1","title":"Page","detail":"Totals","acceptanceCriteria":criteria,
            "ownerIds":["dev"],"status":status})
    };
    let saved = |status: &str| {
        let old = json!({"scope":"site","items":[row(status, "Fits a phone")],"subgoals":[]});
        let next = json!({"scope":"site","items":[row(status, "Copies the total")],"subgoals":[]});
        super::super::super::document::save(&super::super::tick(), &old, next)
            .unwrap()
            .value["items"][0]
            .clone()
    };
    let begun = saved("active");
    assert!(begun["remark"].is_string(), "{begun}");
    assert_eq!(begun["returns"], 1);
    assert!(saved("pending")["remark"].is_null());
}
