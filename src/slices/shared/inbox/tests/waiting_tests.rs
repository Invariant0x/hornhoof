//! A letter lies in the queue until the agent has dealt with it: a failure only puts off the next try.

use super::off_tab_tests::{
    MockRunner, TestFixture, answering_runner, binding_b, refusing_runner, run_tick, silent_runner,
};
use super::tests::{binding_a, owner_access};
use super::*;
use app_platform::work::DeliveryError;
use axum::http::Method;
use std::sync::Mutex;

const MINUTE: u64 = 60_000;

async fn post(fx: &TestFixture, uri: &str, body: Value) -> (StatusCode, Value) {
    fx.call(Method::POST, uri, Some(owner_access()), Some(body))
        .await
}

/// The answers of providers to come, and what it was asked.
fn stub(fx: &mut TestFixture, outcomes: Vec<Option<Value>>) -> Arc<Mutex<Vec<Value>>> {
    let asked: Arc<Mutex<Vec<Value>>> = Arc::default();
    let (log, rest) = (asked.clone(), Mutex::new(outcomes));
    fx.state.outcomes = Arc::new(move |_, input| {
        log.lock().unwrap().push(input);
        let mut rest = rest.lock().unwrap();
        assert!(!rest.is_empty(), "providers was asked once too often");
        rest.remove(0)
    });
    fx.restart();
    asked
}

fn said(outcome: &str) -> Option<Value> {
    Some(json!({ "outcome": outcome, "reply": "Done" }))
}

async fn take(fx: &TestFixture, binding: Value) -> Value {
    let (status, body) = fx.claim("mira", binding, "tab").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["batch"].clone()
}

async fn lose(fx: &TestFixture, batch: &Value) {
    let body = json!({ "claimId": batch["claimId"], "ambiguous": true, "reason": "lost" });
    assert_eq!(post(fx, "/mira/fail", body).await.0, StatusCode::OK);
}

async fn by_request(fx: &TestFixture, request: &str) -> Value {
    let uri = format!("/mira/letters/{request}");
    fx.call(Method::GET, &uri, Some(owner_access()), None)
        .await
        .1
}

#[tokio::test]
async fn a_failed_letter_waits_and_is_delivered_later() {
    let mut fx = TestFixture::new("wait-later");
    stub(
        &mut fx,
        vec![said("not_sent"), said("not_sent"), said("not_sent")],
    );
    let a = fx.send_plain("mira", "a", "One", binding_a()).await;

    let batch = take(&fx, binding_a()).await;
    lose(&fx, &batch).await;
    // Never given to a client: five minutes every time.
    for last in [false, false, true] {
        assert_eq!(take(&fx, binding_a()).await, Value::Null);
        let letter = fx.letter("mira", &a).await;
        assert_eq!(letter["deliveryState"], "pending", "{letter}");
        assert_eq!(letter["error"], Value::Null);
        assert_eq!(fx.page("mira", "").await["status"], "open");
        fx.advance(5 * MINUTE - 1);
        assert_eq!(take(&fx, binding_a()).await, Value::Null);
        fx.advance(1);
        let batch = take(&fx, binding_a()).await;
        assert_eq!(batch["letters"][0]["id"], json!(a), "{batch}");
        assert_eq!(batch["requestId"], "a");
        if last {
            break;
        }
        lose(&fx, &batch).await;
    }
}

#[tokio::test]
async fn the_letters_behind_a_waiting_one_go_on() {
    let mut fx = TestFixture::new("wait-behind");
    stub(&mut fx, vec![said("not_sent")]);
    fx.send_plain("mira", "a", "One", binding_a()).await;
    let batch = take(&fx, binding_a()).await;
    lose(&fx, &batch).await;
    let b = fx.send_plain("mira", "b", "Two", binding_a()).await;

    let batch = take(&fx, binding_a()).await;
    assert_eq!(batch["letters"].as_array().unwrap().len(), 1, "{batch}");
    assert_eq!(batch["letters"][0]["id"], json!(b));
}

#[tokio::test]
async fn an_answered_letter_is_completed_and_not_sent_twice() {
    let mut fx = TestFixture::new("wait-answered");
    stub(&mut fx, vec![said("answered")]);
    fx.send_plain("mira", "a", "One", binding_a()).await;
    let batch = take(&fx, binding_a()).await;
    lose(&fx, &batch).await;
    fx.advance(5 * MINUTE);

    assert_eq!(take(&fx, binding_a()).await, Value::Null);
    let letter = by_request(&fx, "a").await;
    assert_eq!(letter["deliveryState"], "completed", "{letter}");
    assert_eq!(letter["responseText"], "Done");
}

#[tokio::test]
async fn a_running_turn_is_waited_for_and_an_unknown_one_is_closed() {
    let mut fx = TestFixture::new("wait-unknown");
    let asked = stub(&mut fx, vec![said("running"), None, said("unknown")]);
    let a = fx.send_plain("mira", "a", "One", binding_a()).await;
    let batch = take(&fx, binding_a()).await;
    lose(&fx, &batch).await;

    // Running, not answering, unknown: asked every few seconds, then never given again.
    for _ in 0..3 {
        assert_eq!(take(&fx, binding_a()).await, Value::Null);
        fx.advance(5_000);
    }
    fx.advance(48 * 60 * MINUTE);
    assert_eq!(take(&fx, binding_a()).await, Value::Null);
    let letter = fx.letter("mira", &a).await;
    assert_eq!(letter["deliveryState"], "abandoned", "{letter}");
    assert_eq!(letter["errorCode"], "outcome_unknown", "{letter}");
    assert_eq!(asked.lock().unwrap()[0]["request"]["id"], "a");
}

/// An unknown outcome is never sent again by itself, under the same number or a new one: not at the first
/// look after a restart, and not after any wait.
#[tokio::test]
async fn an_unknown_outcome_is_never_sent_again_by_itself() {
    let mut fx = TestFixture::new("wait-no-resend");
    fx.send_plain("mira", "a", "One", binding_a()).await;
    take(&fx, binding_a()).await;
    fx.advance(1_000);
    stub(&mut fx, vec![said("unknown"); 4]);

    for wait in [0, 5 * MINUTE, 24 * 60 * MINUTE, 48 * 60 * MINUTE] {
        fx.advance(wait);
        assert_eq!(take(&fx, binding_a()).await, Value::Null, "after {wait} ms");
    }
}

#[tokio::test]
async fn a_letter_taken_before_a_restart_is_delivered_after_it() {
    let mut fx = TestFixture::new("wait-restart");
    fx.send_plain("mira", "a", "One", binding_a()).await;
    take(&fx, binding_a()).await;
    stub(&mut fx, vec![said("not_sent")]);
    fx.advance(LEASE_TTL_MS);

    assert_eq!(take(&fx, binding_a()).await, Value::Null);
    assert_eq!(by_request(&fx, "a").await["deliveryState"], "pending");
    fx.advance(5 * MINUTE);
    assert_eq!(take(&fx, binding_a()).await["requestId"], "a");
}

#[tokio::test]
async fn a_new_binding_or_the_end_of_a_pause_clears_the_time() {
    let mut fx = TestFixture::new("wait-cleared");
    stub(&mut fx, vec![said("not_sent"), said("not_sent")]);
    let a = fx.send_plain("mira", "a", "One", binding_a()).await;
    let batch = take(&fx, binding_a()).await;
    lose(&fx, &batch).await;
    fx.set_pause(1);
    fx.set_pause(2);
    let batch = take(&fx, binding_a()).await;
    assert_eq!(batch["letters"][0]["id"], json!(a), "{batch}");
    lose(&fx, &batch).await;

    fx.set_crew(
        vec![json!({ "id": "mira", "kind": "agent", "boundSubscriptionId": "sub-1" })],
        vec![json!({ "id": "sub-1", "profileId": "prof-2" })],
    );
    let batch = take(&fx, binding_b()).await;
    assert_eq!(batch["letters"][0]["id"], json!(a), "{batch}");
}

#[tokio::test]
async fn a_letter_the_pause_refused_before_its_turn_goes_at_once_after_it() {
    let mut fx = TestFixture::new("wait-pause-refused");
    stub(&mut fx, vec![said("not_sent")]);
    let a = fx.send_plain("mira", "a", "One", binding_a()).await;
    let batch = take(&fx, binding_a()).await;
    fx.set_pause(1);
    let body = json!({ "claimId": batch["claimId"], "ambiguous": true, "reason": "paused",
        "reasonCode": "paused" });
    assert_eq!(post(&fx, "/mira/fail", body).await.0, StatusCode::OK);
    fx.set_pause(2);

    let batch = take(&fx, binding_a()).await;
    assert_eq!(batch["letters"][0]["id"], json!(a), "{batch}");
    assert_eq!(batch["requestId"], "a");
    assert_eq!(batch["crewContext"], Value::Null);
}

#[tokio::test]
async fn an_old_file_with_a_block_waits_like_any_other_letter() {
    let mut fx = TestFixture::new("wait-old");
    let asked = stub(&mut fx, vec![said("unknown"), said("unknown")]);
    let plain = fx.send_plain("mira", "a", "One", binding_a()).await;
    let body = json!({ "id": "cmd", "text": "Plan", "source": "plan", "scope": "plan:x",
        "deliveryKind": "plan", "hasOverride": true, "binding": binding_a() });
    let (_, sent) = post(&fx, "/mira/send", body).await;
    let command = sent["letter"]["id"].as_str().unwrap().to_owned();

    let mut file: Value = fx
        .state
        .store
        .read_json("inbox/mira.json")
        .unwrap()
        .unwrap();
    file["meta"][&plain]["deliveryState"] = json!("blocked");
    file["meta"][&command]["deliveryState"] = json!("deferred");
    file["blocked"] = json!({ "letterIds": [plain], "reason": "lost", "blockedAtMs": 1,
        "binding": binding_a(), "scope": "direct:captain" });
    fx.state.store.write_json("inbox/mira.json", &file).unwrap();

    assert_eq!(fx.letter("mira", &plain).await["deliveryState"], "pending");
    // Nobody can tell how their turns ended: both are kept, closed, and neither is sent again. The command
    // lost its instruction, so there is nothing to say of it but that it is closed.
    assert_eq!(take(&fx, binding_a()).await, Value::Null);
    assert_eq!(by_request(&fx, "a").await["errorCode"], "outcome_unknown");
    for request in ["a", "cmd"] {
        assert_eq!(by_request(&fx, request).await["deliveryState"], "abandoned");
    }
    assert_eq!(asked.lock().unwrap().len(), 2);
}

/// A refusal before anything was sent does not put the letter further off.
#[tokio::test]
async fn a_refusal_before_sending_waits_one_minute_every_time() {
    let fx = TestFixture::new("wait-refused");
    let a = fx.send_plain("mira", "a", "One", binding_a()).await;
    for _ in 0..3 {
        let batch = take(&fx, binding_a()).await;
        assert_eq!(batch["letters"][0]["id"], json!(a), "{batch}");
        let body = json!({ "claimId": batch["claimId"], "ambiguous": false, "reason": "limit" });
        assert_eq!(post(&fx, "/mira/fail", body).await.0, StatusCode::OK);
        assert_eq!(take(&fx, binding_a()).await, Value::Null);
        fx.advance(MINUTE);
    }
}

/// The owner's ship: a plan answered in the journal, its block says it cannot be resumed.
#[tokio::test]
async fn the_blocked_plan_of_an_old_version_is_closed_with_its_answer_by_the_worker() {
    let mut fx = TestFixture::new("wait-plan");
    let asked = stub(&mut fx, vec![said("answered")]);
    let body = json!({ "id": "hire-1", "text": "Hire Mira", "source": "plan", "scope": "plan:hire:1",
        "deliveryKind": "plan", "hasOverride": true,
        "instruction": { "kind": "plan", "instructions": "Invented rules" }, "binding": binding_a() });
    let (_, sent) = post(&fx, "/mira/send", body).await;
    let id = sent["letter"]["id"].as_str().unwrap().to_owned();
    let mut file: Value = fx
        .state
        .store
        .read_json("inbox/mira.json")
        .unwrap()
        .unwrap();
    file["meta"][&id]["deliveryState"] = json!("blocked");
    file["meta"][&id]["error"] = json!("lost");
    file["blocked"] = json!({ "letterIds": [id], "reason": "lost", "blockedAtMs": 1,
        "binding": binding_a(), "scope": "plan:hire:1", "canResume": false });
    fx.state.store.write_json("inbox/mira.json", &file).unwrap();
    fx.restart();

    super::off_tab_tests::run_tick(&fx, silent_runner(binding_a())).await;

    let letter = by_request(&fx, "hire-1").await;
    assert_eq!(letter["deliveryState"], "completed", "{letter}");
    assert_eq!(letter["responseText"], "Done");
    assert_eq!(asked.lock().unwrap().len(), 1);
}

/// What providers keeps may be an answer the mailbox had refused: it is not taken, and nothing is sent again.
#[tokio::test]
async fn an_answer_that_repeats_the_instruction_is_not_taken_from_providers() {
    let mut fx = TestFixture::new("wait-echo");
    stub(
        &mut fx,
        vec![Some(
            json!({ "outcome": "answered", "reply": "Sure: SECRET rules" }),
        )],
    );
    let send = json!({ "id": "a", "text": "Plan", "source": "plan", "scope": "plan:x", "binding": binding_a(),
        "deliveryKind": "plan", "instruction": { "kind": "plan", "instructions": "SECRET rules" } });
    assert_eq!(post(&fx, "/mira/send", send).await.0, StatusCode::CREATED);
    let batch = take(&fx, binding_a()).await;
    lose(&fx, &batch).await;
    assert_eq!(take(&fx, binding_a()).await, Value::Null);
    assert_eq!(by_request(&fx, "a").await["errorCode"], "outcome_unknown");
    let page = fx.page("mira", "").await;
    assert!(
        !page["conversation"].to_string().contains("SECRET"),
        "{page}"
    );
}

async fn write(fx: &TestFixture, n: usize, scope: &str, who: usize) {
    let letter = Delivery {
        step: 0,
        origin: None,
        request: format!("m{n}"),
        text: format!("note {n}"),
        sender: Party {
            kind: "person".into(),
            name: format!("Person {who}"),
            id: format!("p{who}"),
            role: None,
            department: None,
        },
        source: "group".into(),
        scope: scope.into(),
        binding: serde_json::from_value(binding_a()).unwrap(),
        delivery_kind: DeliveryKind::Plain,
        has_override: false,
        instruction: None,
        task: None,
        once: false,
        owners_word: false,
    };
    assert!(deliver(&fx.state, "mira", letter).await.is_ok());
}

/// An agent who is not the first officer, whose own turn is one person's word.
fn of_the_crew(name: &str) -> TestFixture {
    let mut fx = TestFixture::new(name);
    fx.state.officer = Arc::new(|| None);
    fx.restart();
    fx
}

async fn finish(fx: &TestFixture, batch: &Value) {
    let body = json!({ "claimId": batch["claimId"], "responseText": "Ok", "binding": binding_a() });
    assert_eq!(post(fx, "/mira/complete", body).await.0, StatusCode::OK);
}

#[tokio::test]
async fn all_that_waits_of_a_conversation_is_one_request_whoever_wrote_it() {
    let fx = of_the_crew("wait-group");
    for n in 0..50 {
        write(&fx, n, "group:x", n % 5).await;
    }
    for size in [32, 18] {
        let batch = take(&fx, binding_a()).await;
        assert_eq!(
            batch["letters"].as_array().map(Vec::len),
            Some(size),
            "{batch}"
        );
        finish(&fx, &batch).await;
    }
}

#[tokio::test]
async fn two_mixed_conversations_are_two_requests_each_in_the_order_of_time() {
    let fx = of_the_crew("wait-two");
    for n in 0..20 {
        write(
            &fx,
            n,
            if n % 2 == 0 { "group:x" } else { "group:y" },
            n % 3,
        )
        .await;
    }
    for first in [0, 1] {
        let batch = take(&fx, binding_a()).await;
        let texts: Vec<&str> = batch["letters"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l["text"].as_str().unwrap())
            .collect();
        let expected: Vec<String> = (first..20)
            .step_by(2)
            .map(|n| format!("note {n}"))
            .collect();
        assert_eq!(texts, expected);
        finish(&fx, &batch).await;
    }
    assert_eq!(take(&fx, binding_a()).await, Value::Null);
}

/// The mailbox as the version before the queue without blocks saved it.
#[tokio::test]
async fn an_old_mailbox_loses_nothing_and_sends_nothing_that_was_given_up() {
    let mut fx = TestFixture::new("wait-old-box");
    stub(&mut fx, vec![said("unknown"), said("not_sent")]);
    let mut ids = Vec::new();
    for request in ["given-up", "stuck", "given-up-too", "later"] {
        ids.push(fx.send_plain("mira", request, request, binding_a()).await);
    }
    let mut file: Value = fx
        .state
        .store
        .read_json("inbox/mira.json")
        .unwrap()
        .unwrap();
    for (id, state) in ids
        .iter()
        .zip(["abandoned", "blocked", "abandoned", "deferred"])
    {
        let meta = file["meta"][id].as_object_mut().unwrap();
        meta.remove("retry");
        meta.insert("deliveryState".into(), json!(state));
    }
    for row in file["entries"].as_array_mut().unwrap() {
        if row["Letter"]["id"] == json!(ids[0]) || row["Letter"]["id"] == json!(ids[2]) {
            row["state"] = json!("abandoned");
        }
    }
    file["version"] = json!(1);
    file["blocked"] = json!({ "letterIds": [ids[1]], "reason": "lost", "blockedAtMs": 1,
        "binding": binding_a(), "scope": "direct:captain", "canResume": false });
    fx.state.store.write_json("inbox/mira.json", &file).unwrap();
    fx.restart();

    let page = fx.page("mira", "").await;
    assert_eq!(page["total"], 4, "{page}");
    assert_eq!(page["pendingCount"], 2);
    let letters = page["letters"].as_array().unwrap();
    let abandoned = letters.iter().filter(|l| l["deliveryState"] == "abandoned");
    assert_eq!(abandoned.count(), 2, "{page}");
    // The stuck one is closed, nobody knows how it ended; the one proven never sent goes after its pause.
    assert_eq!(take(&fx, binding_a()).await, Value::Null);
    fx.advance(5 * MINUTE);
    let batch = take(&fx, binding_a()).await;
    assert_eq!(batch["letters"][0]["id"], json!(ids[3]), "{batch}");
    assert_eq!(batch["letters"].as_array().map(Vec::len), Some(1));
    for id in &ids[..3] {
        assert_eq!(fx.letter("mira", id).await["deliveryState"], "abandoned");
    }
}

#[tokio::test]
async fn a_request_holds_only_so_much_and_the_rest_goes_with_the_next() {
    let fx = TestFixture::new("wait-long");
    for n in 0..3 {
        let body = json!({ "id": format!("l{n}"), "text": "x".repeat(2500), "source": "captain",
            "scope": "direct:captain", "binding": binding_a() });
        assert_eq!(post(&fx, "/mira/send", body).await.0, StatusCode::CREATED);
    }
    for n in 0..3 {
        let batch = take(&fx, binding_a()).await;
        assert_eq!(batch["requestId"], format!("l{n}"), "{batch}");
        finish(&fx, &batch).await;
    }
}

/// A turn proven never given to a client goes again, with what has come since.
#[tokio::test]
async fn a_turn_never_sent_goes_again_with_what_has_come_since() {
    let mut fx = TestFixture::new("wait-same");
    stub(&mut fx, vec![said("not_sent")]);
    let first = fx.send_plain("mira", "a", "One", binding_a()).await;
    let batch = take(&fx, binding_a()).await;
    lose(&fx, &batch).await;
    assert_eq!(take(&fx, binding_a()).await, Value::Null);
    let new = fx.send_plain("mira", "b", "Two", binding_a()).await;
    fx.advance(5 * MINUTE);

    let batch = take(&fx, binding_a()).await;
    let ids: Vec<&Value> = batch["letters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| &l["id"])
        .collect();
    assert_eq!(ids, [&json!(first), &json!(new)], "{batch}");
}

/// The stand: the greeting waits for a tab, the crew's word behind it is answered by the server, though it
/// is of the same conversation and comes later.
#[tokio::test]
async fn a_letter_only_a_tab_can_deliver_stands_in_nobodys_way() {
    let fx = TestFixture::new("wait-greeting");
    let body = json!({ "id": "hello", "text": "The first officer opens the conversation", "source": "captain",
        "scope": "direct:captain", "deliveryKind": "opening", "hasOverride": true, "binding": binding_a() });
    assert_eq!(post(&fx, "/mira/send", body).await.0, StatusCode::CREATED);
    fx.send_plain("mira", "all", "Hello all", binding_a()).await;

    run_tick(&fx, answering_runner(binding_a())).await;
    assert_eq!(by_request(&fx, "all").await["deliveryState"], "completed");
    assert_eq!(by_request(&fx, "hello").await["deliveryState"], "pending");
}

/// What the tab sends for a greeting when its page goes away: the letter waits its time, the others go on.
#[tokio::test]
async fn a_greeting_given_back_by_a_closed_tab_is_closed_without_one() {
    let mut fx = TestFixture::new("wait-closed");
    stub(&mut fx, vec![said("unknown")]);
    let body = json!({ "id": "hello", "text": "Open", "source": "captain", "scope": "direct:captain",
        "deliveryKind": "opening", "hasOverride": true, "binding": binding_a() });
    assert_eq!(post(&fx, "/mira/send", body).await.0, StatusCode::CREATED);
    let batch = take(&fx, binding_a()).await;
    let body = json!({ "claimId": batch["claimId"], "ambiguous": true, "reasonCode": "instructions_lost" });
    assert_eq!(post(&fx, "/mira/fail", body).await.0, StatusCode::OK);
    fx.send_plain("mira", "all", "Hello all", binding_a()).await;

    run_tick(&fx, answering_runner(binding_a())).await;
    assert_eq!(by_request(&fx, "all").await["deliveryState"], "completed");
    fx.advance(5 * MINUTE);
    assert_eq!(take(&fx, binding_a()).await, Value::Null);
    assert_eq!(by_request(&fx, "hello").await["deliveryState"], "abandoned");
}

#[tokio::test]
async fn a_busy_line_is_waited_for_a_minute_and_is_no_lost_turn() {
    let mut fx = TestFixture::new("wait-busy");
    let asked = stub(&mut fx, vec![]);
    fx.send_plain("mira", "a", "One", binding_a()).await;
    run_tick(&fx, refusing_runner(binding_a(), StatusCode::CONFLICT)).await;
    fx.advance(MINUTE);
    // The pause of the line's runner runs on the real clock.
    fx.restart();
    run_tick(&fx, answering_runner(binding_a())).await;
    assert_eq!(by_request(&fx, "a").await["deliveryState"], "completed");
    assert!(asked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_greeting_of_an_agent_that_got_another_model_is_not_taken_by_the_server() {
    let mut fx = TestFixture::new("wait-greeting-moved");
    let body = json!({ "id": "hello", "text": "Open", "source": "captain", "scope": "direct:captain",
        "deliveryKind": "opening", "hasOverride": true, "binding": binding_a() });
    assert_eq!(post(&fx, "/mira/send", body).await.0, StatusCode::CREATED);
    fx.set_crew(
        vec![json!({ "id": "mira", "subscriptionId": "sub-1", "boundSubscriptionId": "sub-1" })],
        vec![json!({ "id": "sub-1", "profileId": "prof-2" })],
    );

    run_tick(&fx, silent_runner(binding_b())).await;
    assert_eq!(by_request(&fx, "hello").await["deliveryState"], "pending");
}

/// An agent that is on no reserve has no `boundSubscriptionId`.
#[tokio::test]
async fn letters_follow_an_agent_to_its_new_subscription() {
    let mut fx = TestFixture::new("wait-moved");
    let first = fx.send_plain("mira", "a", "One", binding_a()).await;
    let moved = json!({ "subscriptionId": "sub-2", "profileId": "prof-2", "machineId": "local" });
    fx.set_crew(
        vec![json!({ "id": "mira", "subscriptionId": "sub-2" })],
        vec![
            json!({ "id": "sub-1", "profileId": "prof-1" }),
            json!({ "id": "sub-2", "profileId": "prof-2" }),
        ],
    );
    // A binding the crew does not run takes nothing.
    let other = json!({ "subscriptionId": "sub-3", "profileId": "prof-3", "machineId": "local" });
    assert_eq!(fx.claim("mira", other, "tab").await.0, StatusCode::CONFLICT);

    run_tick(&fx, answering_runner(moved.clone())).await;
    assert_eq!(
        fx.letter("mira", &first).await["deliveryState"],
        "completed"
    );
    let later = fx.send_plain("mira", "b", "Two", binding_a()).await;
    run_tick(&fx, answering_runner(moved)).await;
    assert_eq!(
        fx.letter("mira", &later).await["deliveryState"],
        "completed"
    );
}

#[tokio::test]
async fn a_letter_with_no_machine_is_taken_by_a_tab_that_says_local() {
    let fx = TestFixture::new("wait-local");
    let none = json!({ "subscriptionId": "sub-1", "profileId": "prof-1" });
    let a = fx.send_plain("mira", "a", "One", none).await;
    let batch = take(&fx, binding_a()).await;
    assert_eq!(batch["letters"][0]["id"], json!(a), "{batch}");
    let done = json!({ "claimId": batch["claimId"], "responseText": "Hi", "binding": binding_a() });
    assert_eq!(post(&fx, "/mira/complete", done).await.0, StatusCode::OK);
}

/// Two people: what one of them was answered does not leave with the other's traffic.
#[tokio::test]
async fn an_answer_stays_while_another_conversation_outgrows_what_is_kept() {
    let fx = TestFixture::new("keep-two");
    let first = fx.send_plain("mira", "a", "One", binding_a()).await;
    finish(&fx, &take(&fx, binding_a()).await).await;
    for n in 0..=KEPT_PER_CONVERSATION {
        write(&fx, n, "group:x", 1).await;
        finish(&fx, &take(&fx, binding_a()).await).await;
    }
    assert_eq!(fx.letter("mira", &first).await["responseText"], "Ok");
    // The other conversation keeps its newest ones.
    assert_eq!(
        fx.page("mira", "").await["total"],
        KEPT_PER_CONVERSATION + 1
    );
}

/// A person may write to an agent that is not theirs because it wrote to them first: a long talk does not take
/// that away.
#[tokio::test]
async fn a_long_talk_leaves_the_person_the_right_to_go_on() {
    let mut fx = TestFixture::new("keep-word");
    fx.set_crew(
        vec![
            json!({ "id": "mira", "subscriptionId": "sub-1", "machineId": "local" }),
            json!({ "id": "p1", "kind": "human", "name": "Lena" }),
        ],
        vec![json!({ "id": "sub-1", "profileId": "prof-1" })],
    );
    let told =
        json!({ "agent": "mira", "person": "p1", "id": "t1", "text": "Your task is ready." });
    let mira = app_platform::documents::crew_principal("mira", "mira");
    super::port::on_own_thread(&fx.state, &mira, "tell", &told).unwrap();
    for n in 0..=KEPT_PER_CONVERSATION {
        write(&fx, n, "direct:p1", 1).await;
        finish(&fx, &take(&fx, binding_a()).await).await;
    }
    assert!(super::read::wrote(&fx.state, "mira", "p1").await.unwrap());
}

#[tokio::test]
async fn a_box_full_of_done_letters_takes_a_new_one() {
    let fx = TestFixture::new("keep-full");
    fx.send_plain("mira", "a", "One", binding_a()).await;
    finish(&fx, &take(&fx, binding_a()).await).await;
    let path = "inbox/mira.json";
    let mut file: Value = fx.state.store.read_json(path).unwrap().unwrap();
    let row = file["entries"][0].clone();
    let id = row["Letter"]["id"].as_str().unwrap().to_owned();
    let meta = file["meta"][&id].clone();
    for n in 0..1200 {
        let mut copy = row.clone();
        let copy_id = format!("{n:026}");
        copy["Request"] = json!(format!("old-{n}"));
        copy["Letter"]["id"] = json!(copy_id);
        copy["Letter"]["text"] = json!("x".repeat(4_000));
        file["entries"].as_array_mut().unwrap().push(copy);
        file["meta"][&copy_id] = meta.clone();
    }
    fx.state.store.write_json(path, &file).unwrap();
    fx.send_plain("mira", "b", "Two", binding_a()).await;
    assert_eq!(
        fx.page("mira", "").await["total"],
        KEPT_PER_CONVERSATION + 1
    );
}

#[tokio::test]
async fn a_memory_reset_keeps_what_nobody_has_answered_and_the_handoffs() {
    let fx = TestFixture::new("keep-reset");
    let done = fx.send_plain("mira", "a", "One", binding_a()).await;
    finish(&fx, &take(&fx, binding_a()).await).await;
    let handoff = fx.send_plain("mira", "h", "Handed over", binding_a()).await;
    finish(&fx, &take(&fx, binding_a()).await).await;
    let taken = fx.send_plain("mira", "b", "Two", binding_a()).await;
    take(&fx, binding_a()).await;
    let waiting = fx.send_plain("mira", "c", "Three", binding_a()).await;
    let mut doc = fx.state.load_doc("mira").await.unwrap();
    doc.meta.get_mut(&handoff).unwrap().sender_id = "task-turns".into();

    let reset = doc.for_generation(u64::MAX);
    let kept: Vec<&String> = reset.meta.keys().collect();
    assert_eq!(kept.len(), 3, "{kept:?}");
    assert!(!reset.meta.contains_key(&done));
    for id in [&taken, &waiting] {
        assert_eq!(reset.meta[id].delivery_state, DeliveryState::Pending);
    }
    assert!(reset.lease.is_none());
}

/// The server's own blocks (the character) go with a turn once: the claim of the tab adds them, and a
/// server turn has them from the dispatch, so its context must not.
#[tokio::test]
async fn the_character_goes_with_a_turn_from_the_tab_and_from_the_server_once() {
    let claimed = |tag: &str| {
        let mut fx = TestFixture::new(tag);
        fx.state.tab_blocks = Arc::new(|member| vec![format!("Calm {}", member["id"])]);
        fx.set_crew(vec![json!({"id": "mira", "kind": "agent"})], Vec::new());
        fx
    };
    let tab = claimed("character-tab");
    tab.send_plain("mira", "a", "One", binding_a()).await;
    let batch = take(&tab, binding_a()).await;
    let context = batch["crewContext"].as_str().unwrap();
    assert_eq!(context.matches("Calm \"mira\"").count(), 1, "{context}");
    assert!(!context.contains("character"), "{context}");

    let server = claimed("character-server");
    server.send_plain("mira", "a", "One", binding_a()).await;
    let runner = MockRunner::new(&[("mira", binding_a())], |_, _| {
        Box::pin(async { Ok("Hello".to_owned()) })
    });
    run_tick(&server, runner.clone()).await;
    let contexts = runner.contexts.lock().unwrap();
    assert_eq!(contexts.len(), 1);
    assert!(!contexts[0].contains("Calm"), "{}", contexts[0]);
    assert!(!contexts[0].contains("character"), "{}", contexts[0]);
}

/// A runner whose turn never ends: the ship is restarted under it.
async fn cut_by_a_restart(fx: &mut TestFixture) -> std::sync::Arc<MockRunner> {
    let runner = MockRunner::new(&[("mira", binding_a())], |_, _| {
        Box::pin(std::future::pending())
    });
    // Ten ticks, then give up: a letter that waits its pause is never sent.
    let mut turns = Vec::new();
    for _ in 0..10 {
        turns.extend(off_tab_worker::tick_once(&fx.state, runner.clone()).await);
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        if runner.count() > 0 {
            break;
        }
    }
    assert!(runner.count() > 0, "ten ticks and the letter did not go");
    for turn in turns {
        turn.abort();
        let _ = turn.await;
    }
    fx.advance(MINUTE);
    fx.restart();
    runner
}

/// Every update restarts the ship: a turn it cut is sent again by the next tick, the agent told to look first at
/// what is done. A letter that brings the ship down again waits its pause.
#[tokio::test]
async fn a_turn_cut_by_a_restart_goes_again_at_once_and_the_second_time_after_a_pause() {
    let mut fx = TestFixture::new("wait-cut");
    stub(&mut fx, vec![]);
    fx.state.outcomes = std::sync::Arc::new(|_, _| said("no_answer"));
    fx.send_plain("mira", "a", "One", binding_a()).await;
    cut_by_a_restart(&mut fx).await;

    let again = cut_by_a_restart(&mut fx).await;
    let told = again.contexts.lock().unwrap()[0].clone();
    assert!(told.contains("cut off"), "{told}");

    let third = MockRunner::new(&[("mira", binding_a())], |_, _| {
        Box::pin(async { Ok("Hello".to_owned()) })
    });
    run_tick(&fx, third.clone()).await;
    assert_eq!(third.count(), 0, "the second loss waits");
    fx.advance(5 * MINUTE);
    run_tick(&fx, third.clone()).await;
    assert_eq!(third.count(), 1);
    assert_eq!(by_request(&fx, "a").await["deliveryState"], "completed");
}

/// A server that is stopping ends its own lines: it takes no letter and says nothing of a turn that fails, so the
/// next start judges it. An answer that came whole is still written.
#[tokio::test]
async fn a_turn_ended_by_the_stop_is_judged_by_the_next_start() {
    let mut fx = TestFixture::new("wait-stop");
    stub(&mut fx, vec![said("no_answer")]);
    fx.send_plain("mira", "a", "One", binding_a()).await;
    let cut = take(&fx, binding_a()).await;
    fx.state.leaving = Arc::new(|| true);
    fx.restart_app();
    lose(&fx, &cut).await;
    let none = MockRunner::new(&[("mira", binding_a())], |_, _| {
        Box::pin(async { Ok("Hello".to_owned()) })
    });
    run_tick(&fx, none.clone()).await;
    assert_eq!(none.count(), 0, "a leaving server takes no letter");
    assert_eq!(by_request(&fx, "a").await["deliveryState"], "claimed");
    fx.state.leaving = Arc::new(|| false);
    fx.advance(MINUTE);
    fx.restart();
    let batch = take(&fx, binding_a()).await;
    assert_eq!(batch["letters"][0]["requestId"], "a", "at once: {batch}");
    assert!(
        batch["crewContext"].as_str().unwrap().contains("cut off"),
        "{batch}"
    );
    fx.state.leaving = Arc::new(|| true);
    fx.restart_app();
    let body =
        json!({ "claimId": batch["claimId"], "responseText": "Done", "binding": binding_a() });
    assert_eq!(post(&fx, "/mira/complete", body).await.0, StatusCode::OK);
    assert_eq!(by_request(&fx, "a").await["deliveryState"], "completed");
}

/// The computer that ran the turn says it lost it: nothing here proves what was done there.
#[tokio::test]
async fn a_turn_its_computer_says_it_lost_is_not_sent_again() {
    super::super::ensure_catalog();
    let mut fx = TestFixture::new("wait-air");
    stub(&mut fx, vec![said("unknown")]);
    fx.send_plain("mira", "a", "One", binding_a()).await;
    let lost = MockRunner::new(&[("mira", binding_a())], |_, _| {
        Box::pin(async { Err(DeliveryError::Lost) })
    });
    run_tick(&fx, lost.clone()).await;
    for _ in 0..3 {
        fx.advance(5 * MINUTE);
        run_tick(&fx, lost.clone()).await;
    }
    assert_eq!(lost.count(), 1);
    assert_eq!(by_request(&fx, "a").await["errorCode"], "outcome_unknown");
}

/// The page passes on the word the chat refused it with.
#[tokio::test]
async fn a_tabs_turn_the_other_computer_lost_is_not_sent_again() {
    let mut fx = TestFixture::new("wait-air-tab");
    stub(&mut fx, vec![said("unknown")]);
    fx.send_plain("mira", "a", "One", binding_a()).await;
    let first = take(&fx, binding_a()).await;
    let body = json!({ "claimId": first["claimId"], "ambiguous": true, "reason": "lost", "reasonCode": "outcome_unknown" });
    assert_eq!(post(&fx, "/mira/fail", body).await.0, StatusCode::OK);
    fx.advance(MINUTE);
    assert_eq!(take(&fx, binding_a()).await, Value::Null);
    assert_eq!(by_request(&fx, "a").await["errorCode"], "outcome_unknown");
}

/// The turn of a tab's claim ran in the server too: the claim does not outlive the process.
#[tokio::test]
async fn a_tabs_claim_from_before_the_start_holds_nothing() {
    let mut fx = TestFixture::new("wait-old-claim");
    let a = fx.send_plain("mira", "a", "One", binding_a()).await;
    take(&fx, binding_a()).await;
    fx.advance(1_000);
    stub(&mut fx, vec![said("no_answer")]);
    fx.restart();

    let batch = take(&fx, binding_a()).await;
    assert_eq!(batch["letters"][0]["id"], json!(a), "{batch}");
    // Taken after the start, it stays the tab's.
    assert_eq!(
        fx.claim("mira", binding_a(), "tab").await.0,
        StatusCode::CONFLICT
    );
}

/// A turn on another computer runs on there while the ship restarts: the letter waits until that computer
/// says it has no order of this agent. A tab's claim of such a letter is the same case.
#[tokio::test]
async fn a_turn_still_on_another_computer_is_not_given_again_until_it_says_so() {
    let mut fx = TestFixture::new("wait-away");
    let away =
        json!({ "subscriptionId": "sub-1", "profileId": "prof-1", "machineId": "a".repeat(64) });
    fx.send_plain("mira", "a", "One", away.clone()).await;
    take(&fx, away.clone()).await;
    fx.advance(MINUTE);
    stub(
        &mut fx,
        // This server's providers each time, the computer once it holds no order.
        vec![
            said("unknown"),
            said("unknown"),
            said("unknown"),
            said("no_answer"),
        ],
    );
    let said_holds = Arc::new(Mutex::new(vec![None, Some(true), Some(false)]));
    fx.state.holds = Arc::new(move |_, input| {
        assert_eq!(input["machine"], "a".repeat(64));
        said_holds
            .lock()
            .unwrap()
            .remove(0)
            .map(|holds: bool| json!({ "holds": holds }))
    });
    fx.restart();
    for why in ["not heard from", "still has the order"] {
        let batch = take(&fx, away.clone()).await;
        assert!(batch.is_null(), "{why}: {batch}");
        fx.advance(5_000);
    }
    // It holds no order now and says the turn has no answer: the letter goes again.
    let batch = take(&fx, away).await;
    assert_eq!(batch["letters"][0]["requestId"], "a", "{batch}");
    assert_ne!(batch["requestId"], "a", "{batch}");
}

/// An agent put on another computer meanwhile does not wait for the one they left.
#[tokio::test]
async fn a_letter_of_an_agent_moved_to_another_computer_is_closed() {
    super::super::ensure_catalog();
    let mut fx = TestFixture::new("wait-moved-off");
    let away =
        json!({ "subscriptionId": "sub-1", "profileId": "prof-1", "machineId": "a".repeat(64) });
    let here = json!({ "subscriptionId": "sub-2", "profileId": "prof-2", "machineId": "local" });
    fx.send_plain("mira", "a", "One", away.clone()).await;
    take(&fx, away).await;
    fx.advance(MINUTE);
    stub(&mut fx, vec![said("unknown"), said("unknown")]);
    fx.state.holds = Arc::new(|_, _| Some(json!({ "holds": true })));
    fx.set_crew(
        vec![
            json!({ "id": "mira", "kind": "agent", "name": "Мира", "role": "Старпом",
            "subscriptionId": "sub-2" }),
        ],
        vec![
            json!({ "id": "sub-2", "name": "Main", "provider": "Claude", "ownerId": "captain",
            "machineId": "local", "profileId": "prof-2", "enabled": true }),
        ],
    );
    assert_eq!(take(&fx, here).await, Value::Null);
    assert_eq!(by_request(&fx, "a").await["errorCode"], "outcome_unknown");
}

/// Taking one letter of a turn off leaves the turn to the others: they are asked about under its number.
#[tokio::test]
async fn one_letter_taken_off_does_not_end_the_turn_of_the_rest() {
    let mut fx = TestFixture::new("wait-one-of-two");
    let asked = stub(&mut fx, vec![said("running")]);
    let a = fx.send_plain("mira", "a", "One", binding_a()).await;
    fx.send_plain("mira", "b", "Two", binding_a()).await;
    let batch = take(&fx, binding_a()).await;
    let number = batch["requestId"].clone();
    lose(&fx, &batch).await;
    let mut doc = fx.state.load_doc("mira").await.unwrap();
    let mut mailbox = doc.load_mailbox().unwrap();
    let ids = std::slice::from_ref(&a);
    super::close(&mut doc, &mut mailbox, ids, fx.state.now(), None).unwrap();
    fx.state.save_doc("mira", doc).await.unwrap();

    fx.advance(5 * MINUTE);
    assert_eq!(take(&fx, binding_a()).await, Value::Null);
    assert_eq!(asked.lock().unwrap()[0]["request"]["id"], number);
    let doc = fx.state.load_doc("mira").await.unwrap();
    assert!(doc.records.values().all(|r| r.may_have_begun()));
}

/// A letter the older version kept for a repeat is asked about under the number it was sent with, and goes
/// nowhere by itself.
#[tokio::test]
async fn a_letter_an_older_version_kept_for_a_repeat_is_asked_about_first() {
    let mut fx = TestFixture::new("wait-old-repeat");
    let a = fx.send_plain("mira", "a", "One", binding_a()).await;
    let asked = stub(&mut fx, vec![said("unknown")]);
    let mut file: Value = fx
        .state
        .store
        .read_json("inbox/mira.json")
        .unwrap()
        .unwrap();
    let retry = json!({ "atMs": null, "epoch": 0, "check": false, "again": 1, "lost": false });
    file["meta"][&a]["retry"] = retry;
    fx.state.store.write_json("inbox/mira.json", &file).unwrap();
    fx.restart();

    assert_eq!(take(&fx, binding_a()).await, Value::Null);
    assert_eq!(asked.lock().unwrap()[0]["request"]["id"], "a");
    assert_eq!(by_request(&fx, "a").await["errorCode"], "outcome_unknown");
}

/// The answer of the computer an agent was moved off comes after the letter was closed.
#[tokio::test]
async fn the_late_answer_of_a_computer_an_agent_left_is_told() {
    super::super::ensure_catalog();
    let mut fx = TestFixture::new("wait-moved-off");
    let away =
        json!({ "subscriptionId": "sub-1", "profileId": "prof-1", "machineId": "a".repeat(64) });
    let here = json!({ "subscriptionId": "sub-2", "profileId": "prof-2", "machineId": "local" });
    fx.send_plain("mira", "a", "One", away.clone()).await;
    take(&fx, away).await;
    fx.advance(MINUTE);
    stub(
        &mut fx,
        vec![
            said("unknown"),
            said("unknown"),
            said("unknown"),
            said("answered"),
        ],
    );
    fx.state.holds = Arc::new(|_, _| Some(json!({ "holds": true })));
    fx.set_crew(
        vec![
            json!({ "id": "mira", "kind": "agent", "name": "Мира", "role": "Старпом",
            "subscriptionId": "sub-2" }),
        ],
        vec![
            json!({ "id": "sub-2", "name": "Main", "provider": "Claude", "ownerId": "captain",
            "machineId": "local", "profileId": "prof-2", "enabled": true }),
        ],
    );
    assert_eq!(take(&fx, here).await, Value::Null);
    assert_eq!(by_request(&fx, "a").await["errorCode"], "outcome_unknown");

    // The computer they left comes back with the answer: the letter is answered after all, and only once.
    assert!(super::recover::late(&fx.state).await);
    assert!(super::recover::late(&fx.state).await);
    let letter = by_request(&fx, "a").await;
    assert_eq!(letter["deliveryState"], "completed", "{letter}");
    assert_eq!(letter["responseText"], "Done");
}

/// The board's own letter has been asked anew by the time its old answer comes: that answer is not taken.
#[tokio::test]
async fn a_late_answer_of_the_boards_own_letter_is_not_taken() {
    let mut fx = TestFixture::new("wait-late-board");
    let a = fx.send_plain("mira", "a", "One", binding_a()).await;
    let batch = take(&fx, binding_a()).await;
    let asked = stub(&mut fx, vec![said("unknown")]);
    lose(&fx, &batch).await;
    assert_eq!(take(&fx, binding_a()).await, Value::Null);
    let mut doc = fx.state.load_doc("mira").await.unwrap();
    doc.meta.get_mut(&a).unwrap().sender_id = "task-turns".into();
    fx.state.save_doc("mira", doc).await.unwrap();

    assert!(super::recover::late(&fx.state).await);
    assert_eq!(asked.lock().unwrap().len(), 1);
    assert_eq!(fx.letter("mira", &a).await["deliveryState"], "abandoned");
}

/// The answer of a turn from before the agent's memory was reset is kept and not told.
#[tokio::test]
async fn an_answer_from_before_a_memory_reset_is_not_told() {
    let mut fx = TestFixture::new("wait-reset");
    let asked = stub(&mut fx, vec![said("answered")]);
    let a = fx.send_plain("mira", "a", "One", binding_a()).await;
    let batch = take(&fx, binding_a()).await;
    lose(&fx, &batch).await;
    let mut doc = fx.state.load_doc("mira").await.unwrap();
    doc.memory.since = fx.state.now() + 1;
    fx.state.save_doc("mira", doc).await.unwrap();

    assert_eq!(take(&fx, binding_a()).await, Value::Null);
    assert_eq!(take(&fx, binding_a()).await, Value::Null);
    assert_eq!(asked.lock().unwrap().len(), 1);
    let letter = fx.letter("mira", &a).await;
    assert_eq!(letter["deliveryState"], "abandoned", "{letter}");
    assert_eq!(letter["responseText"], Value::Null, "{letter}");
}

/// A turn a person stopped in the terminal goes again after a pause, not under their hands.
#[tokio::test]
async fn a_turn_a_person_stopped_goes_again_after_a_pause() {
    let mut fx = TestFixture::new("wait-by-hand");
    stub(&mut fx, vec![said("interrupted")]);
    fx.send_plain("mira", "a", "One", binding_a()).await;
    let batch = take(&fx, binding_a()).await;
    lose(&fx, &batch).await;
    assert_eq!(take(&fx, binding_a()).await, Value::Null);
    fx.advance(5 * MINUTE);
    assert_eq!(take(&fx, binding_a()).await["letters"][0]["requestId"], "a");
}

/// The turn on a task is marked under its task: the question names it, so a turn the restart cut goes again like any
/// letter's, and one that had finished is taken without a second call.
#[tokio::test]
async fn a_task_turn_cut_by_a_restart_is_asked_under_its_task() {
    for ended in ["no_answer", "answered"] {
        let mut fx = TestFixture::new(&format!("wait-task-{ended}"));
        fx.set_crew(
            vec![json!({ "id": "mira", "subscriptionId": "sub-1", "machineId": "local" })],
            vec![json!({ "id": "sub-1", "profileId": "prof-1" })],
        );
        // As providers answers: asked without the task and whose turn, it knows nothing of a task's turn.
        fx.state.outcomes = Arc::new(move |_, input| {
            let named = input["request"]["task"] == "t-1" && input["turn"] == "work";
            said(if named { ended } else { "unknown" })
        });
        let handed: Arc<Mutex<Vec<Value>>> = Arc::default();
        let log = handed.clone();
        fx.state.hand_ins = Arc::new(move |_, input| {
            log.lock().unwrap().push(input);
            Some(json!({ "handIn": { "outcome": "taken" } }))
        });
        fx.restart();
        let task = json!({ "id": "t-1", "turn": "work" });
        let letter = json!({ "agent": "mira", "id": "wk-1", "text": "Do it", "task": task });
        let who = app_platform::documents::crew_principal("task-turns", "task-turns");
        port::on_own_thread(&fx.state, &who, "send", &letter).unwrap();
        cut_by_a_restart(&mut fx).await;

        let next = MockRunner::new(&[("mira", binding_a())], |_, _| {
            Box::pin(async { Ok("Again".to_owned()) })
        });
        run_tick(&fx, next.clone()).await;
        let letter = by_request(&fx, "wk-1").await;
        assert_eq!(letter["deliveryState"], "completed", "{ended}: {letter}");
        if ended == "answered" {
            assert_eq!(next.count(), 0, "a finished turn is not paid for twice");
            assert_eq!(letter["responseText"], "Done");
            // The board is told of the hand-in with the answer, as after a turn that lived to say it.
            let asked = json!({ "agent": "mira", "requestIds": ["wk-1"] });
            let told = port::on_own_thread(&fx.state, &who, "answer", &asked).unwrap();
            assert_eq!(told["answers"][0]["handIn"]["outcome"], "taken", "{told}");
            let once = [json!({ "agent": "mira", "taskId": "t-1" })];
            assert_eq!(*handed.lock().unwrap(), once);
        } else {
            assert_eq!(next.count(), 1);
            let told = next.contexts.lock().unwrap()[0].clone();
            assert!(told.contains("cut off"), "{told}");
        }
    }
}

/// The line of a turn on another computer is there: this server has no copy of its work to hand in.
#[tokio::test]
async fn the_answer_of_another_computers_task_turn_asks_no_hand_in_here() {
    let mut fx = TestFixture::new("wait-task-there");
    fx.set_crew(
        vec![json!({ "id": "mira", "subscriptionId": "sub-1", "machineId": "m-2" })],
        vec![json!({ "id": "sub-1", "profileId": "prof-1", "machineId": "m-2" })],
    );
    fx.state.outcomes = Arc::new(|_, _| said("answered"));
    fx.state.hand_ins = Arc::new(|_, _| panic!("asked to hand in another computer's work"));
    fx.restart();
    let task = json!({ "id": "t-1", "turn": "work" });
    let letter = json!({ "agent": "mira", "id": "wk-1", "text": "Do it", "task": task });
    let who = app_platform::documents::crew_principal("task-turns", "task-turns");
    port::on_own_thread(&fx.state, &who, "send", &letter).unwrap();
    let there = json!({ "subscriptionId": "sub-1", "profileId": "prof-1", "machineId": "m-2" });
    let batch = take(&fx, there.clone()).await;
    lose(&fx, &batch).await;
    fx.advance(5 * MINUTE);
    take(&fx, there).await;
    let letter = by_request(&fx, "wk-1").await;
    assert_eq!(letter["deliveryState"], "completed", "{letter}");
    assert_eq!(letter["responseText"], "Done");
}
