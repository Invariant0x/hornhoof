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
        .filter(|l| l["taskId"].is_string())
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
    // Closed with a result while a letter of the owner's button waits: that one is taken off too.
    let mut row = task("a", "dev", "active");
    row["output"] = json!({"agentId": "dev", "text": "Report", "at": 77});
    let none = BTreeSet::new();
    let asked = wanted(&board(vec![row.clone()]), &crew(), &none, "a", "dev", None).unwrap();
    row["status"] = json!("done");
    assert_eq!(
        held(&board(vec![row]), &crew(), &none),
        [json!({"agent": "dev", "id": asked["id"]})]
    );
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

/// Its text rewritten three times takes no return from the first result; those after it have their limit.
#[test]
fn a_rewritten_tasks_first_refused_result_still_goes_back_by_itself() {
    let mut row = task("t-1", "dev", "active");
    row["returns"] = json!(3);
    let start = board(vec![row]);
    let refused = json!({"outcome": "refused", "reason": "base_moved"});
    let end = || End::Answered("Report", Some(&refused));
    let back = turn(&start, "t-1", "dev", &first_id(&start), end(), 77).unwrap();
    assert_eq!(back["items"][0]["status"], "pending", "{back}");
    assert_eq!(back["items"][0]["returns"], 4);
    let again = turn(&back, "t-1", "dev", &first_id(&back), end(), 78).unwrap();
    assert_eq!(again["items"][0]["status"], "active", "{again}");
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
        (&json!("mira"), &json!("free"))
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
    // The button sends it for a task with a result too: a letter that is not sent is not told the task's files.
    assert_eq!(letter["send"], "free");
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
                .is_some_and(|t| t.contains("was not written to the repository: git"))),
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
    assert_eq!(why, "The agent's answer was not accepted: busy");
    // A reason stored in Russian by an earlier release is still known to the officer.
    now["items"][0]["reason"] = json!("Ответ агента не принят: busy");
    let letters = due(&now, &crew(), &BTreeSet::new(), Some("mira"));
    assert!(
        letters
            .iter()
            .any(|l| l["agent"] == "mira" && l["send"] == "free")
    );
}

#[test]
fn somebody_gone_is_one_letter_to_the_keeper_with_the_open_tasks() {
    let board = board(vec![
        task("t-1", "left", "pending"),
        task("t-2", "left", "pending"),
        task("t-3", "left", "done"),
    ]);
    let letters = listed(&board);
    assert_eq!(letters.len(), 1, "{letters:?}");
    assert_eq!(letters[0]["agent"], "mira");
    let text = letters[0]["text"].as_str().unwrap();
    assert!(text.contains("left is no longer aboard"), "{text}");
    assert!(text.contains("t-2") && !text.contains("t-3"), "{text}");
    assert!(text.contains("answered for now by "), "{text}");
    // Somebody still to be hired is waited for; one who could not be is told of.
    let mut hiring = crew();
    let with = |unfit: bool, hiring: &mut Value| {
        hiring["hiring"] = json!([{ "person": { "id": "left", "name": "Lee" }, "unfit": unfit }]);
        due(&board, hiring, &BTreeSet::new(), Some("mira"))
    };
    assert!(with(false, &mut hiring).is_empty());
    let text = with(true, &mut hiring)[0]["text"].to_string();
    assert!(text.contains("Lee could not be hired"), "{text}");
    assert_eq!(listed(&board), letters, "the same letter on every tick");
}

/// A task that names nobody, or only an agent without a subscription, would lie in the queue without a word.
#[test]
fn a_task_nobody_can_do_is_one_letter_to_the_keeper() {
    let told = |board: &Value| -> Vec<String> {
        let letters = listed(board);
        let letters = letters.iter().filter(|l| l["agent"] == "mira");
        letters
            .map(|l| l["id"].to_string() + l["text"].as_str().unwrap())
            .collect()
    };
    let mut none = task("t-1", "dev", "pending");
    none["ownerIds"] = json!([]);
    for lost in [none, task("t-1", "new", "active")] {
        let mut board = board(vec![lost]);
        let first = told(&board);
        assert_eq!(first.len(), 1, "{first:?}");
        assert!(
            first[0].contains("Nobody can do the task \"t-1\""),
            "{first:?}"
        );
        board["items"][0]["priority"] = json!("high");
        assert_eq!(told(&board), first, "the same letter on every tick");
    }
    let mut waits = task("t-2", "new", "pending");
    waits["after"] = json!(["t-1"]);
    let fine = board(vec![
        task("t-1", "owner", "pending"),
        waits,
        task("t-3", "new", "done"),
    ]);
    assert!(
        told(&fine).is_empty(),
        "a person does one, the other waits, the last is closed"
    );
}

/// The owner's button runs a task that has a result; nothing presses it again when the copy is not there.
#[test]
fn a_run_by_the_button_without_a_copy_stops_the_task_with_why() {
    let mut row = task("t-1", "dev", "active");
    row["output"] = json!({"agentId": "dev", "text": "Draft", "at": 5});
    let start = board(vec![row]);
    let why = no_copy("copy_silent");
    let id = first_id(&start);
    let next = turn(&start, "t-1", "dev", &id, End::NoCopy(why), 7).unwrap();
    let row = &next["items"][0];
    assert_eq!(
        (&row["status"], &row["reason"]),
        (&json!("blocked"), &json!(why))
    );
}

/// The task manager aboard keeps the board: results and what happens to it are theirs, not the officer's.
#[test]
fn a_task_manager_gets_the_results_the_goals_and_the_time_they_set() {
    let mut crew = crew();
    crew["members"].as_array_mut().unwrap().push(
        json!({"id": "pm", "kind": "agent", "subscriptionId": "s3", "skills": ["ops-task-manager"]}),
    );
    let mut ready = task("t-1", "dev", "active");
    ready["output"] = json!({"agentId": "dev", "text": "Done", "at": 5});
    let mut now = board(vec![ready]);
    now["subgoals"] = json!([{"id": "g", "title": "Site"}]);
    now["look"] = json!(100);
    now["now"] = json!(99);
    let kept = |board: &Value| -> Vec<String> {
        due(board, &crew, &BTreeSet::new(), Some("mira"))
            .iter()
            .filter(|l| l["agent"] == "pm")
            .map(|l| l["text"].as_str().unwrap().to_owned())
            .collect()
    };
    let texts = kept(&now);
    assert_eq!(texts.len(), 2, "{texts:?}");
    assert!(texts[0].starts_with("A result of your team"), "{texts:?}");
    assert!(texts[1].contains("The sub-goals now"), "{texts:?}");
    now["now"] = json!(100);
    assert!(
        kept(&now).iter().any(|t| t.contains("the time you set")),
        "{texts:?}"
    );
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
    assert_eq!(why, "The task's working copy is unavailable");
    let mut now = board(vec![task("t-1", "dev", "pending")]);
    for tried in 1..=3 {
        let id = first_id(&now);
        let end = End::NoCopy(why);
        now = turn(&now, "t-1", "dev", &id, end, 77).unwrap();
        assert_eq!(now["items"][0]["status"] == "blocked", tried == 3);
    }
    assert_eq!(listed(&now)[0]["agent"], "mira");
}

#[test]
fn a_task_whose_turn_nobody_can_account_for_stops_and_goes_again_by_the_owners_word() {
    let now = board(vec![task("t-1", "dev", "pending")]);
    let id = first_id(&now);
    let mut next = turn(&now, "t-1", "dev", &id, End::Unknown, 77).unwrap();
    assert_eq!(next["items"][0]["status"], "blocked");
    assert_eq!(next["items"][0]["reason"], UNKNOWN);
    next["items"][0]["status"] = json!("pending");
    assert_ne!(first_id(&next), id);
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
    added["items"].as_array_mut().unwrap().remove(0);
    assert_ne!(
        number(&added),
        asked,
        "as many tasks as before, but not the same board"
    );
}

#[test]
fn a_result_goes_to_the_first_officer_and_a_returned_one_back_to_its_executor() {
    let mut told = task("t-1", "dev", "active");
    told["output"] = json!({"agentId": "dev", "text": "Done", "at": 5});
    let officer = |b: &Value| result_letters(b, &crew(), &BTreeSet::new(), "qa", Some("qa"));
    let done = board(vec![told.clone()]);
    let letter = officer(&done).remove(0);
    assert_eq!(letter["agent"], "qa");
    assert!(
        letter["text"].as_str().unwrap().contains("Done"),
        "{letter}"
    );
    assert!(letter["taskId"].is_null(), "answered as the board's letter");
    assert!(result_letters(&done, &crew(), &BTreeSet::new(), "dev", Some("dev")).is_empty());
    // A task manager's own result is decided on by the first officer.
    let theirs = result_letters(&done, &crew(), &BTreeSet::new(), "dev", Some("qa"));
    assert_eq!(theirs[0]["agent"], "qa");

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

#[test]
fn a_task_waits_for_the_ones_it_follows_until_they_are_done_or_dropped() {
    let mut next = task("t2", "qa", "pending");
    next["after"] = json!(["t1"]);
    for (status, waits) in [
        ("pending", true),
        ("blocked", true),
        ("done", false),
        ("cancelled", false),
    ] {
        let board = board(vec![task("t1", "dev", status), next.clone()]);
        let none = BTreeSet::new();
        let sent = listed(&board).iter().any(|l| l["taskId"] == "t2");
        assert_eq!(sent, !waits, "{status}");
        let off = held(&board, &crew(), &none);
        assert_eq!(off.iter().any(|l| l["agent"] == "qa"), waits, "{status}");
        let button = wanted(&board, &crew(), &none, "t2", "qa", None);
        assert_eq!(button.is_none(), waits, "{status}");
    }
}

#[test]
fn an_answer_that_asks_for_a_part_adds_it_and_the_task_waits_for_it() {
    let mut crew = crew();
    crew["members"][0] = json!({"id": "u1", "name": "Boris", "kind": "human"});
    let start = board(vec![task("t-1", "dev", "pending")]);
    let id = first_id(&start);
    let answer = r#"I need the signature, Boris.
{"action":"tasks","add":[{"title":"Sign","detail":"The paper","ownerIds":["boris"]}]}"#;
    let (added, note) = asks(&crew, &BTreeSet::new(), answer, 5).unwrap();
    assert_eq!(note, None);
    assert_eq!(added[0]["ownerIds"], json!(["u1"]));

    let next = turn(&start, "t-1", "dev", &id, End::Asked(&added, None), 5).unwrap();
    assert_eq!(next["items"][0]["status"], "pending");
    assert!(next["items"][0]["output"].is_null());
    assert_eq!(next["items"][0]["after"], json!(["help-5-1"]));
    let none = BTreeSet::new();
    assert!(due(&next, &crew, &none, None).is_empty());

    let mut closed = next.clone();
    closed["items"][1]["status"] = json!("done");
    closed["items"][1]["output"] = json!({"agentId": "u1", "text": "Signed", "at": 9});
    let letter = &due(&closed, &crew, &none, None)[0];
    assert_ne!(letter["id"].as_str(), Some(id.as_str()));
    let text = letter["text"].as_str().unwrap();
    assert!(
        text.contains(r#""said":"Signed""#) && text.contains(r#""responsible":"#),
        "{text}"
    );
}

/// A name nobody goes by comes back to the agent with the names there are; a task that already has a
/// result is run again when what it asked for is done.
#[test]
fn a_wrong_name_is_told_and_a_task_with_a_result_runs_again() {
    let answer = r#"{"action":"tasks","add":[{"title":"Sign","ownerIds":["ghost"]}]}"#;
    let (added, note) = asks(&crew(), &BTreeSet::new(), answer, 5).unwrap();
    assert!(added.is_empty());
    let start = board(vec![task("t-1", "dev", "pending")]);
    let id = first_id(&start);
    let end = End::Asked(&added, note.as_deref());
    let next = turn(&start, "t-1", "dev", &id, end, 5).unwrap();
    let again = &listed(&next)[0];
    assert_ne!(again["id"], json!(id));
    let text = again["text"].as_str().unwrap();
    assert!(text.contains("the names are"), "{text}");

    let mut done = board(vec![task("t-1", "dev", "active")]);
    done["items"][0]["output"] = json!({"agentId": "dev", "text": "Draft", "at": 4});
    done["items"][0]["remark"] = json!("Sign it");
    let id = first_id(&done);
    let next = turn(&done, "t-1", "dev", &id, End::Asked(&[], None), 5).unwrap();
    assert_ne!(first_id(&next), id);
    assert_eq!(listed(&next)[0]["send"], "free");
}

/// What somebody answers after being taken off a task reaches the keeper and never becomes its result.
#[test]
fn a_late_answer_goes_to_the_keeper() {
    let mut now = board(vec![task("t-1", "qa", "pending")]);
    let had = work_id(&now["items"][0]);
    now["items"][0]["left"] = json!([{ "who": "dev", "letter": had }]);
    // Whoever took the task over answered first: its letters are numbered anew, the one asked about is not.
    now["items"][0]["output"] = json!({"agentId": "qa", "text": "Done", "at": 6});
    assert_ne!(work_id(&now["items"][0]), had);
    assert_eq!(left(&now, &crew(), &BTreeSet::new())[0]["id"], json!(had));
    let id = left(&now, &crew(), &BTreeSet::new())[0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let next = turn(&now, "t-1", "dev", &id, End::Late(Some("Half done")), 7).unwrap();
    assert_eq!(next["items"][0]["output"]["text"], "Done");
    assert_eq!(next["items"][0]["left"], json!([]));
    let told = listed(&next);
    assert!(
        told.iter()
            .any(|l| l["text"].as_str().unwrap().contains("answered: Half done")),
        "{told:?}"
    );
    // Another taken off answers before the keeper read of the first: both are told.
    let mut both = next.clone();
    both["items"][0]["left"] = json!([{ "who": "qa", "letter": "wk-2" }]);
    let both = turn(&both, "t-1", "qa", "wk-2", End::Late(Some("Mine")), 8).unwrap();
    let told = json!(listed(&both)).to_string();
    assert!(told.contains("answered: Half done"), "{told}");
    assert!(told.contains("answered: Mine"), "{told}");
    // A board of an earlier version kept one.
    let mut earlier = next.clone();
    earlier["items"][0]["late"] = json!({ "by": "dev", "said": "Half done" });
    assert_eq!(listed(&earlier), listed(&next));
}

/// Who was told stands on the task, so no new keeper or emptied box tells them again.
#[test]
fn a_person_is_told_of_a_task_once() {
    let none = BTreeSet::new();
    let start = board(vec![task("t-1", "owner", "pending")]);
    let word = tells(&start, &crew(), &none, "dev");
    assert_eq!(word[0]["person"], "owner");
    let next = turn(&start, "t-1", "owner", "", End::Told, 5).unwrap();
    assert!(tells(&next, &crew(), &none, "qa").is_empty());
    assert_eq!(turn(&next, "t-1", "owner", "", End::Told, 5), None);
}

/// A long letter loses the end of a result, never the remark or what may be decided. The mailbox counts
/// bytes.
#[test]
fn a_long_letter_keeps_the_remark_and_the_choice() {
    let mut back = board(vec![task("t-1", "dev", "pending")]);
    let row = &mut back["items"][0];
    row["detail"] = json!("я".repeat(8_000));
    row["acceptanceCriteria"] = json!("я".repeat(8_000));
    row["output"] = json!({"agentId": "dev", "text": "ы".repeat(8_000), "at": 4});
    let decide = &result_letters(&back, &crew(), &BTreeSet::new(), "qa", None)[0];
    let decide = decide["text"].as_str().unwrap();
    assert!(decide.contains("Status done accepts"), "{decide}");
    assert!(decide.contains("Result:\nыы"), "{decide}");
    assert!(decide.len() < 16 * 1024, "{}", decide.len());

    back["items"][0]["remark"] = json!("Поправь итог");
    let work = listed(&back)[0]["text"].as_str().unwrap().to_owned();
    assert!(work.contains("Поправь итог"), "{work}");
    assert!(work.len() < 16 * 1024, "{}", work.len());
}

#[test]
fn results_followed_come_whole_and_two_long_ones_share_the_letter() {
    let followed = |id: &str, text: String| {
        let mut row = task(id, "qa", "done");
        row["output"] = json!({"agentId": "qa", "text": text, "at": 4});
        row
    };
    let letter = |first: String, second: String| {
        let mut next = task("t-3", "dev", "pending");
        next["after"] = json!(["t-1", "t-2"]);
        let rows = vec![followed("t-1", first), followed("t-2", second), next];
        listed(&board(rows))[0]["text"].as_str().unwrap().to_owned()
    };
    let result = "ы".repeat(6_000);
    assert!(letter(result.clone(), "Done".into()).contains(&result));

    let text = letter("ы".repeat(9_000), "ю".repeat(9_000));
    let kept = |letter| text.matches(letter).count();
    assert!(
        kept('ы') > 3_000 && kept('ы').abs_diff(kept('ю')) <= 1,
        "{text}"
    );
    assert_eq!(text.matches("… (cut)").count(), 2, "{text}");
    assert!(text.len() <= 15_000, "{}", text.len());
}

/// Words the first officer adds while nothing is handed in yet reach the doer as more to do, not as a return.
#[test]
fn words_on_a_task_without_a_result_are_no_return() {
    let mut now = board(vec![task("t-1", "dev", "active")]);
    now["items"][0]["remark"] = json!("Whole kopecks");
    let text = |now: &Value| listed(now)[0]["text"].as_str().unwrap().to_owned();
    let more = text(&now);
    assert!(more.contains("added to the task:\nWhole kopecks"), "{more}");
    assert!(!more.contains("returned to you"), "{more}");
    now["items"][0]["output"] = json!({"agentId": "dev", "text": "Draft", "at": 4});
    let back = text(&now);
    assert!(
        back.contains("returned to you with this remark:\nWhole kopecks"),
        "{back}"
    );
}

/// F103: a department does not wait for the whole board.
#[test]
fn an_idle_department_is_asked_of_its_head_once_while_another_works() {
    let mut busy = board(vec![task("a", "dev", "active")]);
    busy["subgoals"] = json!([{ "id": "g", "title": "Data" }]);
    let departments = |head: Value| {
        json!([
            { "id": "d-1", "name": "Development", "agentIds": ["dev"] },
            { "id": "d-2", "name": "Marketing", "leadId": head, "agentIds": ["qa"] },
        ])
    };
    let asked = |board: &Value, head: Value| {
        let all = departments(head);
        department_letters(board, &crew(), &BTreeSet::new(), Some("dev"), &all)
    };
    let first = asked(&busy, json!("qa"));
    assert_eq!(first.len(), 1);
    assert_eq!(first[0]["agent"], "qa");
    assert_eq!(asked(&busy, Value::Null)[0]["agent"], "dev");
    let mut more = busy.clone();
    let items = more["items"].as_array_mut().unwrap();
    items.push(task("b", "dev", "pending"));
    assert_eq!(asked(&more, json!("qa"))[0]["id"], first[0]["id"]);
    // With the whole board idle the officer's own letter covers it.
    busy["items"][0]["status"] = json!("done");
    assert!(asked(&busy, json!("qa")).is_empty());
}

#[test]
fn the_longest_letter_with_many_files_fits_the_mailbox() {
    let mut long = task("t-1", "dev", "pending");
    long["detail"] = json!("я".repeat(8_000));
    let letters = listed(&board(vec![long]));
    let text = letters[0]["text"].as_str().unwrap();
    let files: Vec<String> = (0..60).map(|n| format!("Снимок экрана {n}.png")).collect();
    let whole = naming(text, &files);
    assert!(whole.len() <= 16 * 1024, "{}", whole.len());
    assert!(whole.contains("Снимок экрана 0.png"));
    assert!(naming("Do it", &files[..1]).ends_with("this task: Снимок экрана 0.png"));
}

#[test]
fn whoever_keeps_the_board_hears_that_nobody_else_knows_of_a_stopped_task() {
    let mut stopped = task("t-1", "dev", "blocked");
    stopped["reason"] = json!(no_copy("invalid_url"));
    let told = listed(&board(vec![stopped]));
    let text = told[0]["text"].as_str().unwrap();
    assert!(text.contains("is not an https address"), "{text}");
    assert!(text.contains("Nobody else has been told"), "{text}");
}

#[test]
fn a_letter_that_waits_for_its_copy_says_so_on_the_card_until_answered() {
    let start = board(vec![task("t-1", "dev", "active")]);
    let id = first_id(&start);
    let why = no_copy("storage");
    let waiting = turn(&start, "t-1", "dev", &id, End::Waits(why), 7).unwrap();
    assert_eq!(waiting["items"][0]["reason"], why);
    assert_eq!(waiting["items"][0]["status"], "active");
    assert!(turn(&waiting, "t-1", "dev", &id, End::Waits(why), 8).is_none());
    let done = turn(&waiting, "t-1", "dev", &id, End::Answered("Done", None), 9).unwrap();
    assert!(done["items"][0]["reason"].is_null());
}
