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

#[test]
fn the_open_tasks_of_agents_who_can_work_are_due_in_board_order_until_sent() {
    let mut rows = vec![
        task("t-1", "dev", "pending"),
        task("t-2", "new", "pending"),
        task("t-3", "qa", "active"),
        task("t-4", "dev", "blocked"),
    ];
    let work = |rows: &[Value]| -> Vec<Value> {
        let letters = listed(&board(rows.to_vec()));
        letters.into_iter().filter(|l| l["work"] == true).collect()
    };
    let letters = work(&rows);
    let of: Vec<&Value> = letters.iter().map(|l| &l["taskId"]).collect();
    assert_eq!(of, ["t-1", "t-3"]);
    rows[0]["sent"] = letters[0]["id"].clone();
    assert_eq!(work(&rows)[0]["taskId"], "t-3");
    // Another doer, a change of somebody else's or more to follow is a new letter.
    for (field, value) in [
        ("ownerIds", json!(["qa"])),
        ("revision", json!(1)),
        ("after", json!(["gone"])),
    ] {
        let mut changed = rows.clone();
        changed[0][field] = value;
        assert_eq!(work(&changed)[0]["taskId"], "t-1", "{field}");
    }
}

#[test]
fn a_cancelled_task_is_told_to_the_agent_it_was_sent_to_once() {
    let mut row = task("t-1", "dev", "cancelled");
    assert!(listed(&board(vec![row.clone()])).is_empty(), "never sent");
    row["sent"] = json!("an earlier letter");
    let letter = listed(&board(vec![row.clone()])).remove(0);
    assert_eq!(letter["agent"], "dev");
    assert!(letter["text"].as_str().unwrap().ends_with("is cancelled."));
    row["sent"] = letter["id"].clone();
    assert!(listed(&board(vec![row])).is_empty());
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
    assert!(result_letters(&done, &crew(), &BTreeSet::new(), "dev", Some("dev")).is_empty());
    // A task manager's own result is decided on by the first officer.
    let theirs = result_letters(&done, &crew(), &BTreeSet::new(), "dev", Some("qa"));
    assert_eq!(theirs[0]["agent"], "qa");

    told["remark"] = json!("Add totals");
    told["revision"] = json!(1);
    let back = board(vec![told]);
    assert!(
        officer(&back).is_empty(),
        "nothing to decide until it is redone"
    );
    let work = &listed(&back)[0];
    assert_eq!(work["agent"], "dev");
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
        let sent = listed(&board).iter().any(|l| l["taskId"] == "t2");
        assert_eq!(sent, !waits, "{status}");
    }
}

/// A long letter loses the end of a result, never the remark or what may be decided. The mailbox counts
/// bytes.
#[test]
fn a_long_letter_keeps_the_remark_and_the_result() {
    let mut back = board(vec![task("t-1", "dev", "pending")]);
    let row = &mut back["items"][0];
    row["detail"] = json!("я".repeat(8_000));
    row["acceptanceCriteria"] = json!("я".repeat(8_000));
    row["output"] = json!({"agentId": "dev", "text": "ы".repeat(8_000), "at": 4});
    let decide = &result_letters(&back, &crew(), &BTreeSet::new(), "qa", None)[0];
    let decide = decide["text"].as_str().unwrap();
    assert!(decide.contains("Result:\nыы"), "{decide}");
    assert!(decide.len() < 16 * 1024, "{}", decide.len());

    back["items"][0]["remark"] = json!("Поправь итог");
    let work = listed(&back)[0]["text"].as_str().unwrap().to_owned();
    assert!(work.contains("Поправь итог"), "{work}");
    assert!(work.len() < 16 * 1024, "{}", work.len());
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

/// F07: with an agreed sub-goal and nothing waiting the first officer is asked for tasks.
#[test]
fn an_empty_queue_under_an_agreed_goal_is_the_officers_letter() {
    let mut empty = board(vec![]);
    empty["subgoals"] = json!([{ "id": "g", "title": "Data" }]);
    let letters = due(&empty, &crew(), &BTreeSet::new(), Some("qa"));
    assert_eq!(letters.len(), 1);
    assert_eq!(letters[0]["agent"], "qa");
    assert!(listed(&board(vec![])).is_empty(), "no agreed goal yet");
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
    // A task whose copy cannot be had stays open, and its letter of work does not go (`with_copy`).
    let mut stopped = task("t-1", "dev", "pending");
    stopped["reason"] = json!(no_copy("invalid_url"));
    // A task on a computer that was put out is held.
    let mut left = task("t-2", "qa", "blocked");
    left["reason"] = json!(LEFT);
    let told = listed(&board(vec![stopped, left]));
    let told: Vec<&str> = told
        .iter()
        .filter(|letter| letter["work"] != true)
        .filter_map(|letter| letter["text"].as_str())
        .collect();
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(told[0].contains("is not an https address"), "{told:?}");
    assert!(told[1].contains("is not connected"), "{told:?}");
    assert!(
        told.iter().all(|t| t.contains("Nobody else has been told")),
        "{told:?}"
    );
}

#[test]
fn a_move_before_the_result_writes_the_task_anew_each_time() {
    let at = |board: &mut Value, computer: &str| board["computers"] = json!({ "dev": computer });
    let mut shown = board(vec![task("t-1", "dev", "active")]);
    let send = |shown: &mut Value| -> Option<String> {
        let letter = listed(shown).into_iter().find(|l| l["work"] == true)?;
        let id = letter["id"].as_str().unwrap().to_owned();
        let seen = shown.clone();
        written(&seen, &mut shown["items"][0], &id);
        Some(id)
    };
    let first = send(&mut shown).unwrap();
    assert_eq!(send(&mut shown), None, "not moved");
    at(&mut shown, "node");
    let there = send(&mut shown).unwrap();
    assert_eq!(send(&mut shown), None);
    at(&mut shown, "");
    let back = send(&mut shown).unwrap();
    assert_eq!(send(&mut shown), None);
    assert!(first != there && first != back && there != back);
    shown["items"][0]["output"] = json!({ "agentId": "dev", "text": "done", "at": 1 });
    at(&mut shown, "node");
    assert_eq!(send(&mut shown), None, "handed in");
}

#[test]
fn a_turn_still_going_where_the_agent_left_and_a_seat_not_known_move_nothing() {
    let mut shown = board(vec![task("t-1", "dev", "active")]);
    shown["computers"] = json!({ "dev": "" });
    let send = |shown: &mut Value| -> Option<String> {
        let letter = listed(shown).into_iter().find(|l| l["work"] == true)?;
        let id = letter["id"].as_str().unwrap().to_owned();
        let seen = shown.clone();
        written(&seen, &mut shown["items"][0], &id);
        Some(id)
    };
    send(&mut shown).unwrap();
    shown["computers"] = json!({ "dev": "node" });
    shown["held"] = json!([["dev", ""]]);
    assert_eq!(send(&mut shown), None, "its turn goes on at the ship");
    let mut edited = shown.clone();
    edited["items"][0]["revision"] = json!(1);
    assert_eq!(send(&mut edited), None, "changed before the turn ends");
    edited["held"] = json!([]);
    assert!(send(&mut edited).is_some(), "one letter once it has ended");
    assert_eq!(send(&mut edited), None);
    let mut done = shown.clone();
    done["items"][0]["output"] = json!({ "agentId": "dev", "text": "done", "at": 1 });
    done["held"] = json!([]);
    assert_eq!(send(&mut done), None, "handed in there");
    shown["held"] = json!([]);
    assert!(send(&mut shown).is_some(), "called off with nothing handed in");
    assert_eq!(send(&mut shown), None);
    shown["computers"] = json!({});
    assert_eq!(send(&mut shown), None, "switched off");
    shown["computers"] = json!({ "dev": "node" });
    assert_eq!(send(&mut shown), None, "and on again");
}

#[test]
fn a_state_the_task_comes_back_to_is_a_new_letter() {
    let mut row = task("t-1", "dev", "active");
    let mut given: Vec<Value> = Vec::new();
    let mut put = |row: &mut Value| {
        let letters = listed(&board(vec![row.clone()]));
        let letter = letters.into_iter().find(|l| l["taskId"] == "t-1");
        let letter = letter.expect("a letter");
        let stored = board(vec![row.clone()]);
        written(&stored, row, letter["id"].as_str().unwrap());
        let again = listed(&board(vec![row.clone()]));
        assert!(again.iter().all(|l| l["taskId"] != "t-1"));
        let id = &letter["id"];
        assert!(!given.contains(id), "the mailbox takes a number once");
        given.push(letter["id"].clone());
    };
    put(&mut row);
    // Passed on and back, twice.
    for owner in ["qa", "dev", "qa", "dev"] {
        row["ownerIds"] = json!([owner]);
        put(&mut row);
    }
    // Cancelled, returned to the queue and cancelled again.
    for status in ["cancelled", "pending", "cancelled"] {
        row["status"] = json!(status);
        put(&mut row);
    }
}
