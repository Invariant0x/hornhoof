use super::*;

#[test]
fn an_agent_owns_one_journal_across_profiles_but_not_across_a_memory_reset() {
    let mut doc = MailboxFile::default();
    for i in 0..18 {
        doc.memory.notes.push(Note {
            scope: "direct:captain".to_owned(),
            at: i,
            question: format!("question {i}"),
            result: if i == 5 {
                "change the turbine".into()
            } else {
                format!("result {i}")
            },
        });
    }
    doc.memory.notes.push(Note {
        scope: "direct:guest".to_owned(),
        at: 20,
        question: "private".into(),
        result: "private answer".into(),
    });
    let bytes = serde_json::to_vec(&doc).unwrap();
    let restored: MailboxFile = serde_json::from_slice(&bytes).unwrap();
    let recall = restored.recall("direct:captain", "turbine");
    assert_eq!(recall.len(), 3);
    assert_eq!(recall[0]["request"], "question 0");
    assert_eq!(recall[1]["answer"], "change the turbine");
    assert_eq!(recall[2]["answer"], "result 17");
    assert!(restored.recall("group:crew", "turbine").is_empty());
    let reset = restored.for_generation(100);
    assert!(reset.recall("direct:captain", "turbine").is_empty());
    assert!(doc.recall("direct:guest", "").len() == 1);
}

#[test]
fn briefing_keeps_the_goal_the_agents_tasks_and_handoff_only() {
    let tasks = json!({"items":[
        {"title":"secret","ownerIds":["other"],"status":"active"},
        {"title":"accepted","ownerIds":["me"],"status":"done"},
        {"id":"r","title":"recover","handoff":{"from":"past","to":"me"},"output":{"text":"already verified"},"status":"handed-off"}
    ]});
    let value = project(
        "me",
        &json!({"title":"Build the receiver"}),
        &tasks,
        Some("r"),
    );
    assert_eq!(value["goal"], "Build the receiver");
    assert_eq!(value["assignments"][0]["result"], "already verified");
    assert!(!value.to_string().contains("secret"));
    let now = "another line of yours is working on it right now, in its own copy";
    assert_eq!(value["assignments"][0]["now"], now);
    assert!(value["assignments"][1]["now"].is_null());
}

#[test]
fn a_meeting_on_a_task_knows_the_task_its_result_and_its_files() {
    let tasks = json!({"items":[
        {"id":"other","title":"another one"},
        {"id":"t1","title":"Play once more","status":"done","ownerIds":["olga"],
            "output":{"agentId":"olga","text":"The totals are easy to read"}}
    ]});
    let crew = json!({"members":[{"id":"olga","name":"Olga"}]});
    let about = discussed("t1", &tasks, &crew, &json!(["page.html"])).unwrap();
    assert_eq!(about["resultBy"], "Olga");
    assert_eq!(about["title"], "Play once more");
    assert_eq!(about["result"], "The totals are easy to read");
    assert_eq!(about["files"][0], "page.html");
    assert!(discussed("gone", &tasks, &crew, &json!([])).is_none());
}

#[test]
fn the_team_sees_the_words_of_a_task_a_person_changed_and_of_no_other() {
    let long = "a point, ".repeat(100) + "the seventh point";
    let tasks = json!({"items":[
        {"id":"a","title":"Page","detail":"Do","acceptanceCriteria":long,"status":"pending","edited":true},
        {"id":"b","title":"Tests","detail":"Check","status":"pending"}
    ]});
    let seen = team(&json!({}), &tasks, &HashMap::new());
    assert_eq!(seen["tasks"][0]["acceptanceCriteria"], long.as_str());
    assert_eq!(seen["tasks"][0]["detail"], "Do");
    assert!(seen["tasks"][1].get("detail").is_none());
}
