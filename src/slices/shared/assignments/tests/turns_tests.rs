use super::*;

fn crew() -> Value {
    json!({"members": [
        {"id": "owner", "kind": "human"},
        {"id": "dev", "kind": "agent", "subscriptionId": "s1"},
        {"id": "qa", "kind": "agent", "subscriptionId": "s2"},
        {"id": "new", "kind": "agent"},
    ]})
}

fn task(id: &str, owner: &str, status: &str) -> Value {
    json!({"id": id, "title": id, "detail": "", "ownerIds": [owner], "status": status})
}

fn board(items: Vec<Value>) -> Value {
    json!({"scope": "p", "items": items})
}

fn listed(board: &Value) -> Vec<Value> {
    due(board, &crew(), &BTreeSet::new(), Some("mira"))
}

fn first_id(board: &Value) -> String {
    listed(board)[0]["id"].as_str().unwrap().to_owned()
}

#[test]
fn the_open_tasks_of_agents_who_can_work_are_due_in_board_order() {
    let board = board(vec![
        task("t-done", "dev", "done"),
        task("t-wait", "dev", "blocked"),
        task("t-1", "dev", "pending"),
        task("t-2", "qa", "active"),
        task("t-3", "owner", "active"),
        task("t-4", "new", "active"),
    ]);
    let told: Vec<_> = listed(&board)
        .iter()
        .map(|l| {
            (
                l["taskId"].clone(),
                l["agent"].clone(),
                l["send"].clone(),
                l["taken"].clone(),
            )
        })
        .collect();
    assert_eq!(
        told,
        vec![
            (json!("t-1"), json!("dev"), json!("free"), json!(false)),
            (json!("t-2"), json!("qa"), json!("free"), json!(true)),
        ]
    );
    assert!(
        due(
            &board,
            &crew(),
            &BTreeSet::from(["dev".into(), "qa".into()]),
            None
        )
        .is_empty()
    );
}

#[test]
fn a_task_held_by_hand_names_its_letter_to_be_taken_off() {
    let open = board(vec![task("a", "dev", "pending")]);
    let letter = json!({"agent": "dev", "id": first_id(&open)});
    assert!(held(&open, &crew(), &BTreeSet::new()).is_empty());
    for status in ["blocked", "cancelled", "done"] {
        let stopped = board(vec![task("a", "dev", status)]);
        assert_eq!(
            held(&stopped, &crew(), &BTreeSet::new()),
            std::slice::from_ref(&letter)
        );
    }
    // Closed with its result: its letter was answered, there is nothing to take off.
    let mut accepted = task("a", "dev", "done");
    accepted["output"] = json!({"agentId": "dev", "text": "Report", "at": 77});
    assert!(held(&board(vec![accepted]), &crew(), &BTreeSet::new()).is_empty());
}

#[test]
fn the_letter_number_is_one_the_mailbox_takes() {
    let id = letter_id(&"задача:1".repeat(20), "work", u64::MAX, 9);
    assert!(id.len() <= 75);
    assert!(
        id.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    );
    assert_ne!(letter_id("t", "work", 0, 0), letter_id("t", "work", 0, 1));
    assert_ne!(letter_id("t", "work", 0, 0), letter_id("t", "work", 1, 0));
}

#[test]
fn a_taken_up_task_is_active_before_the_answer_and_the_answer_is_written_once() {
    let start = board(vec![task("t-1", "dev", "pending")]);
    let id = first_id(&start);
    let taken = turn(&start, "t-1", "dev", &id, End::Started, 10).unwrap();
    assert_eq!(taken["items"][0]["status"], "active");
    assert_eq!(turn(&taken, "t-1", "dev", &id, End::Started, 11), None);

    let done = turn(&taken, "t-1", "dev", &id, End::Answered("Report", None), 77).unwrap();
    assert_eq!(
        done["items"][0]["output"],
        json!({"agentId": "dev", "text": "Report", "at": 77})
    );
    // Told again, after a restart: the board has moved on.
    assert_eq!(
        turn(&done, "t-1", "dev", &id, End::Answered("Report", None), 78),
        None
    );
    assert_eq!(listed(&done)[0]["send"], "never");

    // The hand-in is part of the same write: it cannot be lost on the way.
    let told = json!({"outcome": "refused", "reason": "busy"});
    let both = turn(
        &taken,
        "t-1",
        "dev",
        &id,
        End::Answered("Report", Some(&told)),
        77,
    )
    .unwrap();
    assert_eq!(both["items"][0]["handIn"], told);
}

#[test]
fn an_answer_does_not_go_onto_a_task_that_left_the_agent() {
    let start = board(vec![task("t-1", "dev", "pending")]);
    let id = first_id(&start);
    for changed in [
        task("t-1", "qa", "pending"),
        task("t-1", "dev", "cancelled"),
    ] {
        let changed = board(vec![changed]);
        assert_eq!(
            turn(
                &changed,
                "t-1",
                "dev",
                &id,
                End::Answered("Report", None),
                77
            ),
            None
        );
    }
}

#[test]
fn a_task_whose_turns_failed_waits_and_the_officer_is_told_once() {
    let start = board(vec![task("t-1", "dev", "pending")]);
    let id = first_id(&start);
    let next = turn(&start, "t-1", "dev", &id, End::Gone, 77).unwrap();
    let row = &next["items"][0];
    assert_eq!(
        (&row["status"], &row["tries"]),
        (&json!("blocked"), &json!(1))
    );
    assert!(row["reason"].as_str().is_some_and(|r| !r.is_empty()));

    let letter = listed(&next);
    assert_eq!(letter.len(), 1);
    assert_eq!(
        (&letter[0]["agent"], &letter[0]["send"]),
        (&json!("mira"), &json!("now"))
    );
    assert_eq!(
        listed(&next),
        letter,
        "the same letter on every tick and after a restart"
    );

    // Put back to work by the owner, the task asks for a new letter.
    let mut back = next.clone();
    back["items"][0]["status"] = json!("pending");
    assert_ne!(first_id(&back), id);
}

#[test]
fn the_button_names_the_same_letter_and_carries_the_remark() {
    let mut row = task("t-1", "dev", "active");
    row["output"] = json!({"agentId": "dev", "text": "Draft", "at": 5});
    let start = board(vec![row, task("t-2", "dev", "blocked")]);
    let ask = |task: &str, agent: &str, remark| {
        wanted(&start, &crew(), &BTreeSet::new(), task, agent, remark)
    };
    let letter = ask("t-1", "dev", Some("Add the dates")).unwrap();
    assert_eq!(letter["id"], json!(letter_id("t-1", "work", 5, 0)));
    let text = letter["text"].as_str().unwrap();
    assert!(text.contains("Draft") && text.contains("Add the dates"));
    assert!(ask("t-1", "qa", None).is_none() && ask("t-2", "dev", None).is_none());
}

#[test]
fn the_letter_names_the_goal() {
    let mut start = board(vec![task("t-1", "dev", "pending")]);
    start["goal"] = json!("Safe launch");
    let text = listed(&start)[0]["text"].as_str().unwrap().to_owned();
    assert!(text.contains("\"goal\":\"Safe launch\""));
}

/// A result the repository will not take stops the task, keeps the answer and tells the first officer.
#[test]
fn a_result_not_written_to_the_repository_stops_the_task_and_is_told() {
    let now = board(vec![task("t-1", "dev", "pending")]);
    let answered = turn(
        &now,
        "t-1",
        "dev",
        &first_id(&now),
        End::Answered("Done", None),
        7,
    )
    .unwrap();
    let stopped = unkept(answered, "t-1", "git");
    assert_eq!(stopped["items"][0]["status"], "blocked");
    assert_eq!(stopped["items"][0]["output"]["text"], "Done");
    let told = listed(&stopped);
    assert!(
        told.iter().any(|l| l["agent"] == "mira"
            && l["text"]
                .as_str()
                .is_some_and(|t| t.contains("не записан в репозиторий: git"))),
        "{told:?}"
    );
}

#[test]
fn a_work_letter_names_the_other_assignees_who_can_work() {
    let mut start = board(vec![task("t-1", "dev", "pending")]);
    start["items"][0]["ownerIds"] = json!(["dev", "new", "qa"]);
    assert_eq!(listed(&start)[0]["also"], json!(["qa"]));
    let asked = wanted(&start, &crew(), &BTreeSet::new(), "t-1", "qa", None).unwrap();
    assert_eq!(asked["also"], json!(["dev"]));
}

/// A task that named a repository of a department and was reviewed there (an earlier version's) is an
/// ordinary task now: no letter of a review or a decision, its result waits for a person, and the button
/// runs it again. A reply to a letter of that time changes nothing.
#[test]
fn an_old_task_with_a_review_is_an_ordinary_task() {
    let mut row = task("t-1", "dev", "active");
    row["repository"] = json!({"departmentId": "d1", "repositoryId": "r1"});
    row["output"] = json!({"agentId": "dev", "text": "Report", "at": 5});
    row["review"] = json!({"reviewerId": "qa", "status": "assigned"});
    let start = board(vec![row]);
    let letters = listed(&start);
    assert_eq!(letters.len(), 1, "{letters:?}");
    assert_eq!(
        (&letters[0]["agent"], &letters[0]["send"]),
        (&json!("dev"), &json!("never"))
    );
    assert!(wanted(&start, &crew(), &BTreeSet::new(), "t-1", "qa", None).is_none());
    let again = wanted(
        &start,
        &crew(),
        &BTreeSet::new(),
        "t-1",
        "dev",
        Some("Dates"),
    )
    .unwrap();
    assert!(again["text"].as_str().unwrap().contains("Dates"));
    let old = letter_id("t-1", "review\nqa\n\n0", 5, 0);
    assert_eq!(
        turn(&start, "t-1", "qa", &old, End::Answered("{}", None), 9),
        None
    );
}

#[test]
fn an_answer_the_board_refuses_is_a_failed_turn_and_the_third_stops_with_the_reason() {
    let mut now = board(vec![task("t-1", "dev", "active")]);
    for _ in 0..3 {
        assert_eq!(now["items"][0]["status"], "active");
        now = refused(&now, "t-1", "busy").unwrap();
    }
    assert_eq!(now["items"][0]["status"], "blocked");
    let why = now["items"][0]["reason"].as_str().unwrap();
    assert!(why.ends_with("busy"));
    // In another language the reason is said in it, what follows stays, and the officer still hears of it.
    now = in_language(now, "t-1", "en");
    assert_eq!(
        now["items"][0]["reason"],
        "The agent's answer was not accepted: busy"
    );
    let letters = due(&now, &crew(), &BTreeSet::new(), Some("mira"));
    assert!(
        letters
            .iter()
            .any(|l| l["agent"] == "mira" && l["send"] == "now")
    );
}

#[test]
fn a_handed_over_task_puts_one_letter_to_the_officer_through_the_mailbox() {
    let mut handed = task("t-1", "qa", "handed-off");
    handed["ownerIds"] = json!([]);
    handed["handoff"] = json!({"from": "dev", "to": "mira", "at": 1, "letter": "handoff-dev-t-1"});
    let mut old = handed.clone();
    old["id"] = json!("t-old");
    old["handoff"]["letter"] = json!("handoff:dev:t-old");
    let mut done = handed.clone();
    done["id"] = json!("t-done");
    done["status"] = json!("done");
    let letters = listed(&board(vec![handed.clone(), old, done]));
    assert_eq!(letters.len(), 1, "{letters:?}");
    assert_eq!(letters[0]["agent"], "mira");
    assert_eq!(letters[0]["send"], "now");
    let id = letters[0]["id"].as_str().unwrap();
    // What the mailbox takes: up to 80 letters, digits, - or _.
    assert!(
        id.len() <= 80
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    );
    assert_eq!(first_id(&board(vec![handed])), id);
}

/// Every task works on a branch of the project's repository: its one letter asks for the answer and the commit.
#[test]
fn a_task_is_asked_to_answer_and_commit_on_its_branch() {
    let letter = listed(&board(vec![task("t-1", "dev", "pending")]))[0]["text"].clone();
    let text = letter.as_str().unwrap();
    assert!(text.contains("Your answer is its result"), "{text}");
    assert!(text.contains("pushed to your branch"), "{text}");
}

#[test]
fn a_copy_not_prepared_three_times_stops_the_task_with_why_and_one_letter_to_the_officer() {
    let why = no_copy("copy_key");
    let mut now = board(vec![task("t-1", "dev", "pending")]);
    let failing = |start: &Value| {
        let id = first_id(start);
        turn(start, "t-1", "dev", &id, End::NoCopy(why), 77).unwrap()
    };
    for _round in 0..2 {
        for tried in 1..=3 {
            let next = failing(&now);
            let row = &next["items"][0];
            if tried < 3 {
                // It passes by itself: the same task, a new letter to the same agent.
                assert_eq!(row["status"], "pending");
                assert_eq!(listed(&next)[0]["agent"], "dev");
                assert_ne!(first_id(&next), first_id(&now));
            } else {
                assert_eq!(
                    (&row["status"], &row["reason"]),
                    (&json!("blocked"), &json!(why))
                );
                let letters = listed(&next);
                assert_eq!(letters.len(), 1, "no fourth attempt");
                assert_eq!(letters[0]["agent"], "mira");
                assert!(letters[0]["text"].as_str().unwrap().contains(why));
            }
            now = next;
        }
        // The owner changed the key and put the task back to work: three tries again.
        now["items"][0]["status"] = json!("pending");
    }
    // A reason with no words of its own stops the task the same way, and the officer hears of it.
    let why = no_copy("no_criteria");
    assert_eq!(why, "Рабочая копия задачи недоступна");
    let mut now = board(vec![task("t-1", "dev", "pending")]);
    for tried in 1..=3 {
        let id = first_id(&now);
        let end = End::NoCopy(why);
        now = turn(&now, "t-1", "dev", &id, end, 77).unwrap();
        assert_eq!(now["items"][0]["status"] == "blocked", tried == 3);
    }
    assert_eq!(listed(&now)[0]["agent"], "mira");
}

/// F07: with an agreed sub-goal and nothing waiting the first officer is asked for tasks.
#[test]
fn an_empty_queue_under_an_agreed_goal_is_the_officers_letter() {
    let mut empty = board(vec![]);
    empty["subgoals"] = json!([{ "id": "g", "title": "Data" }]);
    let letters = due(&empty, &crew(), &BTreeSet::new(), Some("qa"));
    assert_eq!(letters.len(), 1);
    assert_eq!(letters[0]["agent"], "qa");
    assert_eq!(letters[0]["send"], "free");
    assert!(listed(&board(vec![])).is_empty(), "no agreed goal yet");
}

/// The number of the officer's letter follows why he is asked, so his answer is read though the board moved on.
#[test]
fn the_officers_letter_keeps_its_number_until_the_reason_changes() {
    let board = |first: &str, second: &str| {
        json!({"subgoals":[{"id":"g","title":"Data"}],"items":[
            {"id":"a","goalId":"g","title":"A","ownerIds":[],"status":first},
            {"id":"b","goalId":"g","title":"B","ownerIds":[],"status":second},
        ]})
    };
    let number = |board: &Value| board_letter(board, "qa", &[]).map(|letter| letter["id"].clone());
    assert_eq!(number(&board("active", "done")), None, "work is under way");
    let asked = number(&board("done", "done"));
    assert!(asked.is_some());
    assert_eq!(
        number(&board("blocked", "done")),
        asked,
        "a stop has its own letter"
    );
    let mut added = board("done", "done");
    added["items"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"c","goalId":"g","title":"C","ownerIds":[],"status":"done"}));
    assert_ne!(
        number(&added),
        asked,
        "his tasks are on the board: the old answer is not applied again"
    );
}

#[test]
fn a_result_goes_to_the_first_officer_and_a_returned_one_back_to_its_executor() {
    let mut told = task("t-1", "dev", "active");
    told["output"] = json!({"agentId": "dev", "text": "Done", "at": 5});
    let officer = |b: &Value| result_letters(b, &crew(), &BTreeSet::new(), "qa");
    let done = board(vec![told.clone()]);
    let letter = officer(&done).remove(0);
    assert_eq!(letter["agent"], "qa");
    assert!(
        letter["text"].as_str().unwrap().contains("Done"),
        "{letter}"
    );
    assert!(letter["taskId"].is_null(), "answered as the board's letter");
    assert!(result_letters(&done, &crew(), &BTreeSet::new(), "dev").is_empty());

    told["remark"] = json!("Add totals");
    told["returns"] = json!(1);
    let back = board(vec![told]);
    assert!(
        officer(&back).is_empty(),
        "nothing to decide until it is redone"
    );
    let work = &listed(&back)[0];
    assert_eq!(
        (&work["agent"], &work["send"]),
        (&json!("dev"), &json!("free"))
    );
    assert!(
        work["text"].as_str().unwrap().contains("Add totals"),
        "{work}"
    );
}
