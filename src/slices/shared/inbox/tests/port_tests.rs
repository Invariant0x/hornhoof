//! The operations other slices call (`contract/operations.json`).

use super::off_tab_tests::{TestFixture, binding_b};
use super::port::on_own_thread;
use super::tests::binding_a;
use super::*;
use app_platform::work::DeliveryError;
use app_platform::{documents::crew_principal, operations::OperationError};

fn fixture(tag: &str) -> TestFixture {
    let mut fx = TestFixture::new(tag);
    fx.set_crew(
        vec![json!({ "id": "mira", "subscriptionId": "sub-1", "machineId": "local" })],
        vec![json!({ "id": "sub-1", "profileId": "prof-1" })],
    );
    fx
}

/// As a caller does it: synchronously, here inside a runtime of one thread.
async fn op(fx: &TestFixture, who: &str, op: &str, input: Value) -> Result<Value, OperationError> {
    on_own_thread(&fx.state, &crew_principal(who, who), op, &input)
}

/// The claimed `batch` of mira is answered with `text`.
async fn complete(fx: &TestFixture, batch: &Value, text: &str) {
    let done = json!({ "claimId": batch["claimId"], "responseText": text, "binding": binding_a() });
    let access = Some(super::tests::owner_access());
    let (status, body) = fx
        .call(
            axum::http::Method::POST,
            "/mira/complete",
            access,
            Some(done),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn a_sent_letter_lies_once_and_its_answer_is_read_back() {
    let fx = fixture("port-send");
    let letter = json!({ "agent": "mira", "id": "slot-1", "text": "Report" });
    for _ in 0..2 {
        let sent = op(&fx, "schedules", "send", letter.clone()).await;
        assert_eq!(sent, Ok(json!({ "state": "waiting" })));
    }

    let (_, body) = fx.claim("mira", binding_a(), "tab").await;
    let batch = &body["batch"];
    assert_eq!(batch["letters"].as_array().map(Vec::len), Some(1), "{body}");
    assert_eq!(batch["requestId"], "slot-1");
    let by_request = json!({ "agent": "mira", "requestIds": ["slot-1"] });
    assert_eq!(
        op(&fx, "schedules", "answer", by_request.clone()).await,
        Ok(json!({ "answers": [{ "state": "waiting" }] }))
    );

    complete(&fx, batch, "Ready").await;
    assert_eq!(
        op(&fx, "schedules", "answer", by_request.clone()).await,
        Ok(json!({ "answers": [{ "state": "completed", "text": "Ready" }] }))
    );
    let two = json!({ "agent": "mira", "requestIds": ["never-put", "slot-1"] });
    assert_eq!(
        op(&fx, "schedules", "answer", two).await,
        Ok(
            json!({ "answers": [{ "state": "absent" }, { "state": "completed", "text": "Ready" }] })
        )
    );
    // Another sender's letter is not to be read.
    assert_eq!(
        op(&fx, "operations", "answer", by_request).await,
        Ok(json!({ "answers": [{ "state": "absent" }] }))
    );
}

/// F05: "forget memory" keeps the receipts of the board's letters. The board offers the letter of a task handed
/// over again at every tick, after a restart too, and it is not put a second time.
#[tokio::test]
async fn a_handover_letter_is_not_put_again_after_a_memory_reset() {
    let mut fx = fixture("port-handover");
    let letter = json!({ "agent": "mira", "id": "handoff-lev-t1-0-0", "text": "Handed over" });
    op(&fx, "task-turns", "send", letter.clone()).await.unwrap();
    let (_, body) = fx.claim("mira", binding_a(), "tab").await;
    complete(&fx, &body["batch"], "Taken").await;

    let reset = fx
        .state
        .load_doc("mira")
        .await
        .unwrap()
        .for_generation(u64::MAX);
    fx.state
        .store
        .write_json("inbox/mira.json", &reset)
        .unwrap();
    fx.restart();

    assert_eq!(
        op(&fx, "task-turns", "send", letter).await,
        Ok(json!({ "state": "completed", "text": "Taken" }))
    );
    let (_, body) = fx.claim("mira", binding_a(), "tab").await;
    assert!(body["batch"].is_null(), "a second letter: {body}");
}

#[tokio::test]
async fn an_old_pin_beside_a_subscription_of_this_installation_binds_no_machine() {
    let mut fx = TestFixture::new("port-pin");
    fx.set_crew(
        vec![json!({ "id": "mira", "subscriptionId": "sub-1", "machineId": "a".repeat(64) })],
        vec![json!({ "id": "sub-1", "profileId": "prof-1", "machineId": "local" })],
    );
    let letter = json!({ "agent": "mira", "id": "slot-1", "text": "Report" });
    op(&fx, "schedules", "send", letter).await.unwrap();
    let (_, body) = fx.claim("mira", binding_a(), "tab").await;
    assert_eq!(body["batch"]["requestId"], "slot-1", "{body}");
}

#[tokio::test]
async fn nobody_is_sent_to_who_is_not_there() {
    let fx = fixture("port-nobody");
    let letter = json!({ "agent": "noone", "id": "a", "text": "Hi" });
    assert_eq!(
        op(&fx, "schedules", "send", letter).await,
        Err(OperationError::Invalid("agent"))
    );
}

#[tokio::test]
async fn only_a_waiting_letter_is_listed_and_dropped() {
    let fx = fixture("port-drop");
    let first = fx.send_plain("mira", "a", "One", binding_a()).await;
    let listed = op(&fx, "operations", "waiting", json!({})).await.unwrap();
    assert_eq!(listed["letters"][0]["id"], json!(first), "{listed}");
    assert_eq!(listed["letters"][0]["agent"], "mira");
    assert!(
        listed["letters"][0]["sinceMs"].as_u64() > Some(0),
        "{listed}"
    );

    let (_, body) = fx.claim("mira", binding_a(), "tab").await;
    assert!(body["batch"].is_object(), "{body}");
    let second = fx.send_plain("mira", "b", "Two", binding_b()).await;
    let listed = op(&fx, "operations", "waiting", json!({})).await.unwrap();
    assert_eq!(listed["letters"][0]["busy"], true, "{listed}");
    assert_eq!(listed["letters"][1]["busy"], false, "{listed}");
    let drop = |id: &str| json!({ "agent": "mira", "id": id });
    assert_eq!(
        op(&fx, "operations", "drop", drop(&first)).await,
        Ok(json!({ "dropped": false }))
    );
    assert_eq!(
        op(&fx, "operations", "drop", drop(&second)).await,
        Ok(json!({ "dropped": true }))
    );
    let listed = op(&fx, "operations", "waiting", json!({})).await.unwrap();
    assert_eq!(
        listed["letters"].as_array().map(Vec::len),
        Some(1),
        "{listed}"
    );
}

#[tokio::test]
async fn a_sender_takes_back_only_its_own_waiting_letter_and_may_send_it_again() {
    let fx = fixture("port-withdraw");
    let letter = |id: &str| json!({ "agent": "mira", "id": id, "text": "Do it" });
    op(&fx, "task-turns", "send", letter("a")).await.unwrap();
    op(&fx, "schedules", "send", letter("b")).await.unwrap();
    let both = json!({ "agent": "mira", "ids": ["a", "b"] });
    assert_eq!(
        op(&fx, "task-turns", "withdraw", both).await,
        Ok(json!({ "withdrawn": 1 }))
    );
    let asked = json!({ "agent": "mira", "requestIds": ["a"] });
    let told = op(&fx, "task-turns", "answer", asked).await.unwrap();
    assert_eq!(told["answers"][0]["state"], "absent", "{told}");
    let again = op(&fx, "task-turns", "send", letter("a")).await.unwrap();
    assert_eq!(again["state"], "waiting", "{again}");
}

/// The claimed letter of mira goes back to its box, its turn begun or not.
async fn fail(fx: &TestFixture, why: Value) {
    let (_, body) = fx.claim("mira", binding_a(), "tab").await;
    let mut lost = why;
    lost["claimId"] = body["batch"]["claimId"].clone();
    let access = Some(super::tests::owner_access());
    let post = axum::http::Method::POST;
    let (status, body) = fx.call(post, "/mira/fail", access, Some(lost)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn a_letter_is_taken_back_also_while_its_agent_waits_for_a_sign_in() {
    let fx = fixture("port-withdraw-login");
    let letter = json!({ "agent": "mira", "id": "a", "text": "Do it" });
    op(&fx, "task-turns", "send", letter).await.unwrap();
    let why = json!({ "ambiguous": false, "reasonCode": "owner_action_login" });
    fail(&fx, why).await;
    let doc = fx.state.load_doc("mira").await.unwrap();
    assert!(doc.waiting_owner_action.is_some());
    let back = json!({ "agent": "mira", "ids": ["a"] });
    assert_eq!(
        op(&fx, "task-turns", "withdraw", back).await,
        Ok(json!({ "withdrawn": 1 }))
    );
}

#[tokio::test]
async fn a_letter_gets_new_words_until_its_turn_may_have_begun() {
    let fx = fixture("port-words");
    let send = async |text: &str| {
        let task = json!({ "id": "t-1", "turn": "work" });
        let letter = json!({ "agent": "mira", "id": "a", "text": text, "task": task });
        op(&fx, "task-turns", "send", letter).await.unwrap();
        let doc = fx.state.load_doc("mira").await.unwrap();
        let letters = doc.load_mailbox().unwrap().chronological_letters();
        letters[0].text.clone()
    };
    assert_eq!(send("One").await, "One");
    assert_eq!(send("Two").await, "Two");
    fail(&fx, json!({ "ambiguous": true })).await;
    assert_eq!(send("Three").await, "Two");
}

/// A letter whose turn is out stays in the box: taken off it, its number could never be asked about.
#[tokio::test]
async fn a_task_asked_anew_leaves_the_letter_whose_turn_is_out() {
    let fx = fixture("port-anew-out");
    let task = json!({ "id": "t-1", "turn": "work" });
    let send = |id: &str| json!({ "agent": "mira", "id": id, "text": "Do it", "task": task });
    op(&fx, "task-turns", "send", send("a")).await.unwrap();
    fail(&fx, json!({ "ambiguous": true })).await;
    op(&fx, "task-turns", "send", send("b")).await.unwrap();
    let asked = json!({ "agent": "mira", "requestIds": ["a"] });
    let told = op(&fx, "task-turns", "answer", asked).await.unwrap();
    assert_eq!(told["answers"][0]["state"], "waiting", "{told}");
}

/// A task rewritten while its letter waits is asked under another number: one letter waits, not two turns.
#[tokio::test]
async fn a_task_asked_anew_leaves_one_waiting_letter() {
    let fx = fixture("port-anew");
    for (id, task) in [("a", "t-1"), ("other", "t-2"), ("b", "t-1")] {
        let task = json!({ "id": task, "turn": "work" });
        let letter = json!({ "agent": "mira", "id": id, "text": "Do it", "task": task });
        op(&fx, "task-turns", "send", letter).await.unwrap();
    }
    let asked = json!({ "agent": "mira", "requestIds": ["a", "other", "b"] });
    let told = op(&fx, "task-turns", "answer", asked).await.unwrap();
    let states: Vec<_> = (0..3)
        .map(|n| told["answers"][n]["state"].clone())
        .collect();
    assert_eq!(states, ["absent", "waiting", "waiting"], "{told}");
}

#[tokio::test]
async fn a_note_lies_once_in_the_lounge_and_wakes_nobody() {
    let fx = fixture("port-note");
    let line = json!({ "id": "n-1", "text": "Disk is full" });
    for _ in 0..2 {
        assert_eq!(
            op(&fx, "operations", "note", line.clone()).await,
            Ok(json!({}))
        );
    }
    let access = Some(super::tests::owner_access());
    let uri = "/groups/crew/messages";
    let (status, body) = fx.call(axum::http::Method::GET, uri, access, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["messages"].as_array().map(Vec::len), Some(1), "{body}");
    assert_eq!(body["messages"][0]["body"], "Disk is full");
    let listed = op(&fx, "operations", "waiting", json!({})).await.unwrap();
    assert_eq!(listed, json!({ "letters": [] }));
}

#[tokio::test]
async fn a_turn_on_a_task_goes_alone_and_is_given_up_after_three_lost_turns() {
    let mut fx = fixture("port-task");
    fx.state.outcomes = std::sync::Arc::new(|_, _| Some(json!({ "outcome": "no_answer" })));
    fx.restart();
    let task = json!({ "id": "t-1", "turn": "work" });
    let letter = json!({ "agent": "mira", "id": "w-1", "text": "Do it", "task": task });
    op(&fx, "task-turns", "send", letter).await.unwrap();
    let stop = json!({ "agent": "mira", "id": "w-1-stop", "text": "It stands" });
    op(&fx, "task-turns", "send", stop).await.unwrap();

    let asked = json!({ "agent": "mira", "requestIds": ["w-1"] });
    let mut turns = 0;
    for _ in 0..12 {
        let (status, body) = fx.claim("mira", binding_a(), "tab").await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let batch = &body["batch"];
        if batch.is_object() {
            assert_eq!(batch["letters"].as_array().map(Vec::len), Some(1), "{body}");
            let lost = json!({ "claimId": batch["claimId"], "ambiguous": batch["letters"][0]["requestId"] == "w-1" });
            let access = Some(super::tests::owner_access());
            let uri = "/mira/fail";
            fx.call(axum::http::Method::POST, uri, access, Some(lost))
                .await;
            turns += usize::from(batch["letters"][0]["requestId"] == "w-1");
        }
        // The restart is what proves that the client is gone.
        fx.advance(3_600_000);
        fx.restart();
    }
    assert_eq!(turns, 3);
    assert_eq!(
        op(&fx, "task-turns", "answer", asked).await,
        Ok(json!({ "answers": [{ "state": "gone", "reason": "turns_lost" }] }))
    );
}

/// With no copy of the repository the task's letter waits, told why; once the copy is had it goes out, once.
#[tokio::test]
async fn a_task_letter_waits_for_its_copy_and_goes_out_once() {
    let mut fx = fixture("port-copy");
    let task = json!({ "id": "t-1", "turn": "work" });
    let letter = json!({ "agent": "mira", "id": "w-1", "text": "Do it", "task": task });
    op(&fx, "task-turns", "send", letter).await.unwrap();
    let had = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let copy = had.clone();
    let runner = super::off_tab_tests::MockRunner::new(&[("mira", binding_a())], move |_, text| {
        let had = text != "Do it" || copy.load(std::sync::atomic::Ordering::SeqCst);
        Box::pin(async move {
            match had {
                true => Ok("Done".to_owned()),
                false => Err(DeliveryError::Refused("storage".into())),
            }
        })
    });
    let asked = json!({ "agent": "mira", "requestIds": ["w-1"] });
    for _ in 0..5 {
        super::off_tab_tests::run_tick(&fx, runner.clone()).await;
        let told = op(&fx, "task-turns", "answer", asked.clone()).await;
        let waiting = json!({ "answers": [{ "state": "waiting", "reason": "storage" }] });
        assert_eq!(told, Ok(waiting));
        fx.advance(60_000);
        fx.restart();
    }
    // The waiting letter holds up neither other work nor a person.
    super::off_tab_tests::run_tick(&fx, runner.clone()).await;
    let other = json!({ "id": "t-2", "turn": "work" });
    let letter = json!({ "agent": "mira", "id": "w-2", "text": "Other", "task": other });
    op(&fx, "task-turns", "send", letter).await.unwrap();
    let person = fx
        .send_plain("mira", "m-1", "Where are you?", binding_a())
        .await;
    super::off_tab_tests::run_tick(&fx, runner.clone()).await;
    let talk = fx.letter("mira", &person).await;
    assert_eq!(talk["deliveryState"], "completed", "{talk}");
    let asked_other = json!({ "agent": "mira", "requestIds": ["w-2"] });
    let told = op(&fx, "task-turns", "answer", asked_other).await.unwrap();
    assert_eq!(told["answers"][0]["state"], "completed", "{told}");
    had.store(true, std::sync::atomic::Ordering::SeqCst);
    fx.advance(60_000);
    fx.restart();
    let before = runner.count();
    for _ in 0..3 {
        super::off_tab_tests::run_tick(&fx, runner.clone()).await;
        fx.advance(60_000);
        fx.restart();
    }
    assert_eq!(runner.count(), before + 1);
    let told = op(&fx, "task-turns", "answer", asked).await.unwrap();
    assert_eq!(told["answers"][0]["state"], "completed", "{told}");
}

/// A task's turn that says why it did not start gives the letter up with that code; a busy agent is waited for
/// without count, and a letter of no task waits whatever is said.
#[tokio::test]
async fn a_task_turn_that_says_why_it_did_not_start_is_no_busy_agent() {
    let refused = |why: &str| DeliveryError::Refused(why.into());
    let busy = DeliveryError::Status(axum::http::StatusCode::CONFLICT);
    let task = json!({ "id": "t-1", "turn": "work" });
    for (answer, of_task, given_up) in [
        (refused("unsafe_path"), true, Some("unsafe_path")),
        (refused("no_criteria"), true, Some("no_criteria")),
        (busy, true, None),
        (refused("attachments_unsupported"), false, None),
    ] {
        let mut fx = fixture("port-refused");
        let mut letter = json!({ "agent": "mira", "id": "w-1", "text": "Do it" });
        if of_task {
            letter["task"] = task.clone();
        }
        op(&fx, "task-turns", "send", letter).await.unwrap();
        let said = answer.clone();
        let runner =
            super::off_tab_tests::MockRunner::new(&[("mira", binding_a())], move |_, _| {
                let said = said.clone();
                Box::pin(async move { Err(said) })
            });
        for _ in 0..5 {
            super::off_tab_tests::run_tick(&fx, runner.clone()).await;
            fx.advance(60_000);
            fx.restart();
        }
        assert_eq!(runner.count(), if given_up.is_some() { 1 } else { 5 });
        let asked = json!({ "agent": "mira", "requestIds": ["w-1"] });
        let told = op(&fx, "task-turns", "answer", asked).await.unwrap();
        let told = &told["answers"][0];
        match given_up {
            Some(why) => assert_eq!(told, &json!({ "state": "gone", "reason": why })),
            None => assert_eq!(told["state"], "waiting", "{told}"),
        }
    }
}

#[tokio::test]
async fn a_work_turn_answers_with_what_it_handed_in() {
    let fx = fixture("port-hand-in");
    let task = json!({ "id": "t-1", "turn": "work" });
    let letter = json!({ "agent": "mira", "id": "w-1", "text": "Do it", "task": task });
    op(&fx, "task-turns", "send", letter).await.unwrap();
    let runner = super::off_tab_tests::answering_runner(binding_a());
    super::off_tab_tests::run_tick(&fx, runner).await;

    let asked = json!({ "agent": "mira", "requestIds": ["w-1"] });
    let answered = op(&fx, "task-turns", "answer", asked).await.unwrap();
    let answered = &answered["answers"][0];
    assert_eq!(answered["state"], "completed", "{answered}");
    assert_eq!(answered["handIn"], json!({ "task": "t-1" }));

    let kept = json!({ "agent": "mira", "id": "w-1" });
    let taken = op(&fx, "task-turns", "taken", kept).await;
    assert_eq!(taken, Ok(json!({ "taken": true })));
    let asked = json!({ "agent": "mira", "requestIds": ["w-1"] });
    let receipt = op(&fx, "task-turns", "answer", asked).await;
    assert_eq!(
        receipt,
        Ok(json!({ "answers": [{ "state": "completed" }] }))
    );
    let letter = json!({ "agent": "mira", "id": "w-1", "text": "Do it", "task": task });
    let repeated = op(&fx, "task-turns", "send", letter).await;
    assert_eq!(repeated, Ok(json!({ "state": "completed" })));
}

/// A task's work and the talk are held apart: the captain is answered while the work runs, and the talk's
/// worker leaves the work's lease alone.
#[tokio::test]
async fn the_talk_goes_on_beside_a_running_work_turn() {
    let fx = fixture("port-beside");
    let task = json!({ "id": "t-1", "turn": "work" });
    let letter = json!({ "agent": "mira", "id": "w-1", "text": "Do it", "task": task });
    op(&fx, "task-turns", "send", letter).await.unwrap();
    let gate = std::sync::Arc::new(tokio::sync::Semaphore::new(0));
    let wait = gate.clone();
    let runner = super::off_tab_tests::MockRunner::new(&[("mira", binding_a())], move |_, text| {
        let wait = wait.clone();
        Box::pin(async move {
            if text == "Do it" {
                let _permit = wait.acquire().await;
            }
            Ok("Done".to_owned())
        })
    });
    let work = super::off_tab_worker::tick_once(&fx.state, runner.clone()).await;
    let taken = async {
        while runner.count() == 0 {
            tokio::task::yield_now().await;
        }
    };
    let taken = tokio::time::timeout(std::time::Duration::from_secs(30), taken);
    taken
        .await
        .expect("the letter was never handed to the agent");
    let asked = fx
        .send_plain("mira", "m-1", "Where are you?", binding_a())
        .await;
    super::off_tab_tests::run_tick(&fx, runner.clone()).await;
    let talk = fx.letter("mira", &asked).await;
    assert_eq!(talk["deliveryState"], "completed", "{talk}");
    let doc = fx.state.load_doc("mira").await.unwrap();
    assert!(doc.work.is_some() && doc.lease.is_none());
    gate.add_permits(1);
    for handle in work {
        handle.await.unwrap();
    }
    let asked = json!({ "agent": "mira", "requestIds": ["w-1"] });
    let told = op(&fx, "task-turns", "answer", asked).await.unwrap();
    assert_eq!(told["answers"][0]["state"], "completed", "{told}");
    assert_eq!(runner.count(), 2);
}

/// A colleague's letter is worked on a line of its own: the captain is answered meanwhile, each letter once,
/// and the captain's turn is told what the other line is at.
#[tokio::test]
async fn a_person_is_answered_while_a_colleagues_letter_is_worked_on() {
    let mut fx = fixture("port-people-first");
    // A turn is briefed only with a crew to be of.
    let agent = |id: &str, name: &str| json!({ "id": id, "kind": "agent", "name": name, "subscriptionId": "sub-1" });
    let crew = json!({
        "members": [agent("mira", "Mira"), agent("lev", "Lev")],
        "subscriptions": [{ "id": "sub-1", "profileId": "prof-1" }]
    });
    let sources = super::groups::Sources::fixed(Vec::new(), crew);
    fx.state = fx.state.clone().with_groups(sources);
    fx.restart_app();
    let gate = std::sync::Arc::new(tokio::sync::Semaphore::new(0));
    let wait = gate.clone();
    let told = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let heard = told.clone();
    let runner = super::off_tab_tests::MockRunner::new(&[("mira", binding_a())], move |_, text| {
        let wait = wait.clone();
        heard.lock().unwrap().push(text.clone());
        Box::pin(async move {
            if text == "Check the branch" {
                wait.acquire().await.unwrap().forget();
            }
            Ok("Done".to_owned())
        })
    });
    let lev = json!({ "kind": "agent", "id": "lev", "name": "Lev" });
    let letter =
        json!({ "id": "c-1", "text": "Check the branch", "sender": lev, "binding": binding_a() });
    let access = Some(super::tests::owner_access());
    let (status, sent) = fx
        .call(axum::http::Method::POST, "/mira/send", access, Some(letter))
        .await;
    assert_eq!(status, axum::http::StatusCode::CREATED, "{sent}");
    let colleague = sent["letter"]["id"].as_str().unwrap().to_owned();
    let crew = super::off_tab_worker::tick_once(&fx.state, runner.clone()).await;
    let taken = async {
        while runner.count() == 0 {
            tokio::task::yield_now().await;
        }
    };
    let taken = tokio::time::timeout(std::time::Duration::from_secs(30), taken);
    taken
        .await
        .expect("the letter was never handed to the agent");
    let asked = fx
        .send_plain("mira", "m-1", "What are you doing?", binding_a())
        .await;
    super::off_tab_tests::run_tick(&fx, runner.clone()).await;
    let talk = fx.letter("mira", &asked).await;
    assert_eq!(talk["deliveryState"], "completed", "{talk}");
    let running = fx.letter("mira", &colleague).await;
    assert_ne!(running["deliveryState"], "completed", "{running}");
    let context = runner.contexts.lock().unwrap().last().unwrap().clone();
    assert!(context.contains("Lev: Check the branch"), "{context}");
    gate.add_permits(1);
    for handle in crew {
        handle.await.unwrap();
    }
    super::off_tab_tests::run_tick(&fx, runner.clone()).await;
    let done = fx.letter("mira", &colleague).await;
    assert_eq!(done["deliveryState"], "completed", "{done}");
    assert_eq!(
        *told.lock().unwrap(),
        ["Check the branch", "What are you doing?"]
    );
    // The crew's line learns at its next turn what the captain asked for on the talk's.
    let next =
        json!({ "id": "c-2", "text": "And the next one", "sender": lev, "binding": binding_a() });
    let access = Some(super::tests::owner_access());
    fx.call(axum::http::Method::POST, "/mira/send", access, Some(next))
        .await;
    super::off_tab_tests::run_tick(&fx, runner.clone()).await;
    let context = runner.contexts.lock().unwrap().last().unwrap().clone();
    assert!(context.contains("What are you doing?"), "{context}");
}

/// An older version gave a person's and an agent's letter as one turn. Cut by the update, that turn is asked
/// about whole, though its letters are of two lines now.
#[tokio::test]
async fn a_cut_turn_of_both_lines_is_asked_about_whole() {
    let mut fx = fixture("port-old-batch");
    fx.state.outcomes =
        std::sync::Arc::new(|_, _| Some(json!({ "outcome": "answered", "reply": "Done" })));
    fx.restart();
    let mine = fx.send_plain("mira", "m-1", "One", binding_a()).await;
    let lev = json!({ "kind": "agent", "id": "lev", "name": "Lev" });
    let letter = json!({ "id": "c-1", "text": "Two", "sender": lev, "binding": binding_a() });
    let access = Some(super::tests::owner_access());
    let (_, sent) = fx
        .call(axum::http::Method::POST, "/mira/send", access, Some(letter))
        .await;
    let theirs = sent["letter"]["id"].as_str().unwrap().to_owned();
    let mut doc = fx.state.load_doc("mira").await.unwrap();
    for meta in doc.meta.values_mut() {
        meta.batch_id = Some("old".into());
        meta.retry.check = true;
    }
    fx.state.save_doc("mira", doc).await.unwrap();
    let runner = super::off_tab_tests::silent_runner(binding_a());
    super::off_tab_tests::run_tick(&fx, runner).await;
    for id in [mine, theirs] {
        let done = fx.letter("mira", &id).await;
        assert_eq!(done["deliveryState"], "completed", "{done}");
    }
}

/// Each place holds one turn: a second talk letter waits, and a pause parks both answers.
#[tokio::test]
async fn each_place_holds_one_turn_and_a_pause_parks_both() {
    let fx = fixture("port-places");
    let task = json!({ "id": "t-1", "turn": "work" });
    let letter = json!({ "agent": "mira", "id": "w-1", "text": "Do it", "task": task });
    op(&fx, "task-turns", "send", letter).await.unwrap();
    let (_, work) = fx.claim("mira", binding_a(), "tab").await;
    fx.send_plain("mira", "m-1", "One", binding_a()).await;
    let (_, talk) = fx.claim("mira", binding_a(), "tab").await;
    assert_eq!(talk["batch"]["letters"][0]["requestId"], "m-1", "{talk}");
    fx.send_plain("mira", "m-2", "Two", binding_a()).await;
    let (status, body) = fx.claim("mira", binding_a(), "tab").await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");

    fx.set_pause(1);
    for batch in [&work["batch"], &talk["batch"]] {
        let done =
            json!({ "claimId": batch["claimId"], "responseText": "Done", "binding": binding_a() });
        let access = Some(super::tests::owner_access());
        let uri = "/mira/complete";
        let (status, body) = fx
            .call(axum::http::Method::POST, uri, access, Some(done))
            .await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    }
    let doc = fx.state.load_doc("mira").await.unwrap();
    for held in [&doc.lease, &doc.work] {
        assert!(held.as_ref().is_some_and(|l| l.parked_response.is_some()));
    }
}

/// The scene goes into every turn, what is decided leaves the answer and reaches the world once, and the world's
/// own letter waits behind every other, is shown nowhere and is not sent again, while what is said from it is said.
#[tokio::test]
async fn a_person_aboard_decides_in_any_turn_and_in_a_moment_of_their_own() {
    let mut fx = fixture("port-aboard");
    // A turn is briefed only with a crew to be of.
    let agent = |id: &str, name: &str| json!({ "id": id, "kind": "agent", "name": name, "subscriptionId": "sub-1" });
    let crew = json!({
        "members": [agent("mira", "Mira"), agent("chen", "Chen")],
        "subscriptions": [{ "id": "sub-1", "profileId": "prof-1" }]
    });
    let sources = super::groups::Sources::fixed(Vec::new(), crew);
    fx.state = fx.state.clone().with_groups(sources);
    fx.restart_app();
    let scene = app_core::living::Scene {
        how: "How one acts aboard.".into(),
        now: "By the window.".into(),
    };
    app_core::living::publish([("mira".to_owned(), scene)].into());
    let moment = json!({ "agent": "mira", "id": "m-1", "text": "A moment of your own." });
    op(&fx, "world", "send", moment).await.unwrap();
    fx.send_plain("mira", "c-1", "Rest a little", binding_a())
        .await;
    let act = r#"{"action":"aboard","doing":"resting"}"#;
    let decided = || {
        let all = app_core::living::decided().into_iter();
        all.map(|d| (d.who, d.act)).collect::<Vec<_>>()
    };
    let once = vec![("mira".to_owned(), act.to_owned())];

    let (_, body) = fx.claim("mira", binding_a(), "tab").await;
    let batch = body["batch"].clone();
    assert_eq!(batch["letters"][0]["text"], "Rest a little", "{body}");
    let context = batch["crewContext"].as_str().unwrap();
    assert!(context.contains("How one acts aboard.") && context.contains("By the window."));
    complete(&fx, &batch, act).await;
    assert_eq!(decided(), once);
    let page = fx.page("mira", "").await;
    let talk = page["conversation"].as_array().unwrap();
    assert_eq!(talk.len(), 1, "{page}");
    assert_eq!(talk[0]["text"], "Rest a little");
    let answer = fx
        .call(
            axum::http::Method::GET,
            "/mira/letters/c-1",
            Some(super::tests::owner_access()),
            None,
        )
        .await
        .1;
    assert!(answer["responseText"].is_null(), "{answer}");

    let (_, body) = fx.claim("mira", binding_a(), "tab").await;
    let batch = body["batch"].clone();
    assert_eq!(batch["scope"], "system:world", "{body}");
    let direct = r#"{"action":"direct","to":"Chen","text":"come"}"#;
    complete(&fx, &batch, &format!("Sitting down.\n{direct}\n{act}")).await;
    assert_eq!(decided(), once);
    let asked = json!({ "agent": "mira", "requestIds": ["m-1"] });
    let told = op(&fx, "world", "answer", asked).await.unwrap();
    assert_eq!(told["answers"][0]["state"], "completed", "{told}");
    let page = fx.page("mira", "").await;
    assert_eq!(page["letters"].as_array().map(Vec::len), Some(1), "{page}");
    // The colleague is asked, apart from the answer.
    let mut chen = fx.page("chen", "").await;
    while chen["letters"].as_array().is_none_or(Vec::is_empty) {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        chen = fx.page("chen", "").await;
    }
    assert_eq!(chen["letters"][0]["text"], "come", "{chen}");

    let moment = json!({ "agent": "mira", "id": "m-c", "text": "A moment of your own." });
    op(&fx, "world", "send", moment).await.unwrap();
    let (_, body) = fx.claim("mira", binding_a(), "tab").await;
    let said = r#"{"action":"captain","text":"Come and see."}"#;
    complete(&fx, &body["batch"], &format!("Hm.\n{said}")).await;
    let page = fx.page("mira", "").await;
    let talk = page["conversation"].to_string();
    assert!(
        talk.contains("Come and see.") && !talk.contains("Hm."),
        "{talk}"
    );

    // The officer's plan has no card on a hidden letter: it comes to the captain's talk.
    fx.state.hiring = std::sync::Arc::new(|input| match input["do"].as_str() {
        Some("said") => json!({ "text": "Here is the plan.", "plan": "PLAN" }),
        _ => Value::Null,
    });
    fx.restart_app();
    let moment = json!({ "agent": "mira", "id": "m-p", "text": "A moment of your own." });
    op(&fx, "world", "send", moment).await.unwrap();
    let (_, body) = fx.claim("mira", binding_a(), "tab").await;
    complete(&fx, &body["batch"], "Here is the plan.").await;
    let access = Some(super::tests::owner_access());
    let (_, body) = fx
        .call(axum::http::Method::GET, "/summary", access, None)
        .await;
    assert_eq!(body["plan"]["block"], "PLAN", "{body}");

    // A turn that may have been sent and left no answer: the moment has passed.
    fx.state.outcomes = std::sync::Arc::new(|_, _| Some(json!({ "outcome": "unknown" })));
    fx.restart_app();
    let moment = json!({ "agent": "mira", "id": "m-2", "text": "A moment of your own." });
    op(&fx, "world", "send", moment).await.unwrap();
    let (_, body) = fx.claim("mira", binding_a(), "tab").await;
    let lost = json!({ "claimId": body["batch"]["claimId"], "reasonCode": "interrupted" });
    let access = Some(super::tests::owner_access());
    let (status, body) = fx
        .call(axum::http::Method::POST, "/mira/fail", access, Some(lost))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, body) = fx.claim("mira", binding_a(), "tab").await;
    assert_eq!(body["claimed"], false, "{body}");
    let asked = json!({ "agent": "mira", "requestIds": ["m-2"] });
    // Not through `op`: it holds this thread, and whoever asked is being told of the loss on it.
    let world = crew_principal("world", "World");
    let told = super::port::run(&fx.state, &world, "answer", &asked).await;
    assert_eq!(told.unwrap()["answers"][0]["state"], "gone");
    assert!(decided().is_empty());
    app_core::living::publish(Default::default());
}

#[tokio::test]
async fn a_moment_waits_for_no_letter_the_server_cannot_give_and_is_in_no_count() {
    let fx = fixture("port-moment-held");
    let tabs = json!({ "id": "meeting", "text": "Public label", "deliveryKind": "command", "hasOverride": true,
        "instruction": { "kind": "command", "prompt": "private" }, "binding": binding_a() });
    let access = || Some(super::tests::owner_access());
    fx.call(axum::http::Method::POST, "/mira/send", access(), Some(tabs))
        .await;
    let moment = json!({ "agent": "mira", "id": "m-1", "text": "A moment of your own." });
    op(&fx, "world", "send", moment).await.unwrap();
    super::off_tab_tests::run_tick(&fx, super::off_tab_tests::answering_runner(binding_a())).await;
    let asked = json!({ "agent": "mira", "requestIds": ["m-1"] });
    let told = op(&fx, "world", "answer", asked).await.unwrap();
    assert_eq!(told["answers"][0]["state"], "completed", "{told}");
    // The tab's letter alone is counted.
    let (_, body) = fx
        .call(axum::http::Method::GET, "/mira/page", access(), None)
        .await;
    assert_eq!(body["total"], 1, "{body}");
}

/// On a task's turn what the answer adds stays in it; any other change of the board goes on.
#[test]
fn what_a_task_turn_adds_is_kept_apart_from_the_rest_of_the_change() {
    let act = r#"{"action":"tasks","add":[{"title":"Sign"}],"change":[{"id":"a"}]}"#;
    let (rest, adds) = super::groups::turn::apart(act);
    assert!(rest.is_some_and(|rest| rest.contains("change") && !rest.contains("add")));
    assert!(adds.is_some_and(|adds| adds.contains("Sign")));
}

#[tokio::test]
async fn a_turn_that_never_reached_a_client_is_none_of_the_three() {
    let mut fx = fixture("port-unsent");
    fx.state.outcomes = std::sync::Arc::new(|_, _| Some(json!({ "outcome": "not_sent" })));
    fx.restart();
    let task = json!({ "id": "t-1", "turn": "work" });
    let letter = json!({ "agent": "mira", "id": "w-1", "text": "Do it", "task": task });
    op(&fx, "task-turns", "send", letter).await.unwrap();

    let mut turns = 0;
    for _ in 0..12 {
        let (_, body) = fx.claim("mira", binding_a(), "tab").await;
        let batch = &body["batch"];
        if batch.is_object() {
            let lost = json!({ "claimId": batch["claimId"], "ambiguous": true });
            let access = Some(super::tests::owner_access());
            fx.call(axum::http::Method::POST, "/mira/fail", access, Some(lost))
                .await;
            turns += 1;
        }
        fx.advance(3_600_000);
    }
    assert!(turns > 3, "{turns}");
    let asked = json!({ "agent": "mira", "requestIds": ["w-1"] });
    assert_eq!(
        op(&fx, "task-turns", "answer", asked).await,
        Ok(json!({ "answers": [{ "state": "waiting" }] }))
    );
}

#[tokio::test]
async fn a_person_reaches_their_own_agents_and_those_that_told_them_something() {
    let mut fx = TestFixture::new("port-reach");
    // The crew publishes who it excluded; the mailbox asks that list.
    fx.state = fx
        .state
        .with_excluded(std::sync::Arc::new(|id| id == "gone"));
    let agent = |id: &str, subscription: &str| json!({ "id": id, "name": id, "kind": "agent", "subscriptionId": subscription });
    let mut gone = agent("gone", "sub-liza");
    gone["excluded"] = json!({ "at": 1 });
    fx.set_crew(
        vec![
            agent("mira", "sub-1"),
            agent("kai", "sub-liza"),
            agent("ops", "sub-1"),
            gone,
            json!({ "id": "liza", "kind": "human", "name": "Liza" }),
        ],
        vec![
            json!({ "id": "sub-1", "ownerId": "captain", "profileId": "prof-1" }),
            json!({ "id": "sub-liza", "ownerId": "liza", "profileId": "prof-2" }),
        ],
    );
    // As Telegram and Slack ask: as the person, not as a service account.
    let ask = |person: &str, owner: bool| {
        let who = app_platform::ports::company::principal(person, person, owner);
        on_own_thread(&fx.state, &who, "reach", &json!({}))
    };
    let row = |id: &str| json!({ "id": id, "name": id });
    let reach = |agents: Vec<Value>, orchestrator: Value| {
        Ok::<_, OperationError>(json!({ "agents": agents, "orchestrator": orchestrator }))
    };
    // The first officer (mira) is offered only to one who may write to it.
    assert_eq!(ask("liza", false), reach(vec![row("kai")], Value::Null));
    let told =
        json!({ "agent": "mira", "person": "liza", "id": "t1", "text": "Your task is ready." });
    op(&fx, "mira", "tell", told).await.unwrap();
    assert_eq!(
        ask("liza", false),
        reach(vec![row("mira"), row("kai")], json!("mira"))
    );
    assert_eq!(
        ask("captain", true),
        reach(vec![row("mira"), row("kai"), row("ops")], json!("mira"))
    );
    // Asked about one agent, only that one is in the answer.
    let one = |agent: &str| {
        let who = app_platform::ports::company::principal("liza", "liza", false);
        on_own_thread(&fx.state, &who, "reach", &json!({ "agent": agent }))
    };
    assert_eq!(one("mira"), reach(vec![row("mira")], json!("mira")));
    assert_eq!(one("ops"), reach(vec![], Value::Null));
    // The page is told the same: whom this person may write to.
    let (status, summary) = fx
        .call(
            axum::http::Method::GET,
            "/summary",
            Some(super::read::tests::member("liza")),
            None,
        )
        .await;
    assert_eq!(status, axum::http::StatusCode::OK, "{summary}");
    assert_eq!(summary["reach"], json!(["kai", "mira"]), "{summary}");
}
