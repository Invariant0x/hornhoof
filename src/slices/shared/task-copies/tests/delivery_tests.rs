//! F07 7: the receipt of the project's checks (written by `check-project finish` in its own process) is
//! delivered to assignments by the server only: by `POST /{task}/deliver` and first inside send. What
//! delivery reads of other slices (the department's rules, the review) it reads before the step; under the
//! lock it only compares them with the record's snapshot; assignments is told after the step. A delivered
//! receipt that passed for the merge and round the record holds is the one thing that opens send.
use super::super::check_run::{self, Env};
use super::*;
use std::sync::atomic::Ordering;

async fn post(rig: &Rig, uri: &str) -> (StatusCode, Value) {
    rig.call(Method::POST, uri, Some(access(true, false))).await
}

async fn get(rig: &Rig, uri: &str) -> Value {
    rig.call(Method::GET, uri, Some(access(true, false)))
        .await
        .1
}

fn rule() -> CheckRule {
    CheckRule {
        image: format!("sha256:{}", "ab".repeat(32)),
        argv: vec!["sh".into(), "run-tests.sh".into()],
        timeout: 120,
    }
}

fn store(rig: &Rig) -> SliceStore {
    Store::new(rig.world.dir.join("data"), DEFAULT_QUOTA_BYTES)
        .for_slice(SLICE_ID)
        .unwrap()
}

fn edit(rig: &Rig, change: impl FnOnce(&mut Entry)) {
    let store = store(rig);
    let mut data = load(&store).ok().unwrap();
    change(data.copies.get_mut("t1").unwrap());
    save(&store, &mut data).ok().unwrap();
}

/// The task integrated through the routes, with the department's rules and the delivered receipt as the
/// only confirmation: (the rig, the merge commit).
async fn integrated(name: &str) -> (Rig, String) {
    let rig = Rig::new(name);
    *rig.rules.lock().unwrap() = Some(rule());
    rig.real_confirm.store(true, Ordering::SeqCst);
    assert_eq!(post(&rig, "/t1/prepare").await.0, StatusCode::CREATED);
    commit(
        &rig.world.place.root().join("copies/t1"),
        "a.txt",
        "a\n",
        "Work",
    );
    let head = hand_in(&rig.world, &rig.world.target("t1"));
    assert_eq!(post(&rig, "/t1/check").await.0, StatusCode::OK);
    *rig.review.lock().unwrap() = json!({ "outcome": "valid", "reviewerId": "r", "commit": head });
    let (st, body) = post(&rig, "/t1/integrate").await;
    assert_eq!(st, StatusCode::OK, "{body}");
    let merged = body["integrated"]["commit"].as_str().unwrap().to_owned();
    (rig, merged)
}

/// What `check-project start` and `finish` do in their own process, run here with a clock of the test's.
fn run_check(rig: &Rig, result: &str, clock: u64) -> String {
    let store = store(rig);
    let now = || clock;
    let env = Env {
        store: &store,
        place: &rig.world.place,
        now: &now,
        limit: check_run::ARCHIVE_LIMIT,
        crew: &local_crew,
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(check_run::start(&env, "t1", &mut out, &mut err), 0);
    let at = out.iter().position(|b| *b == b'\n').unwrap();
    let header: Value = serde_json::from_slice(&out[..at]).unwrap();
    let (run, commit) = (
        header["run"].as_str().unwrap(),
        header["commit"].as_str().unwrap(),
    );
    let args = ["t1", run, commit, result];
    assert_eq!(check_run::finish(&env, &args, &mut err), 0);
    run.to_owned()
}

/// A start with no finish: a run in force, or one that has expired when the clock is far back.
fn start_only(rig: &Rig, clock: u64) {
    let store = store(rig);
    let now = || clock;
    let env = Env {
        store: &store,
        place: &rig.world.place,
        now: &now,
        limit: check_run::ARCHIVE_LIMIT,
        crew: &local_crew,
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(check_run::start(&env, "t1", &mut out, &mut err), 0);
}

const NOW: u64 = 1_700_000_000_500;

fn told_checks(rig: &Rig) -> Vec<Value> {
    rig.told
        .lock()
        .unwrap()
        .iter()
        .filter(|v| v.get("checks").is_some())
        .cloned()
        .collect()
}

async fn state(rig: &Rig) -> Value {
    get(rig, "/").await["copies"][0]["checkRun"].clone()
}

#[tokio::test]
async fn a_receipt_waits_until_it_is_delivered_and_only_then_send_opens() {
    let (rig, merged) = integrated("delivery-whole").await;
    assert_eq!(state(&rig).await, "none");
    let (st, body) = post(&rig, "/t1/send").await;
    assert_eq!(
        (st, body["code"].as_str()),
        (StatusCode::CONFLICT, Some("tests_unconfirmed")),
        "{body}"
    );
    run_check(&rig, "passed", NOW);
    // A GET shows that a receipt waits and writes nothing: the record and the file are as they were.
    let record = std::fs::read(rig.world.dir.join("data/state/task-copies.json")).unwrap();
    let file = std::fs::read(rig.world.dir.join("data/task-copies/check-runs/t1.json")).unwrap();
    assert_eq!(state(&rig).await, "waits");
    assert_eq!(state(&rig).await, "waits");
    assert_eq!(get(&rig, "/t1").await["copy"]["checks"], Value::Null);
    assert_eq!(
        std::fs::read(rig.world.dir.join("data/state/task-copies.json")).unwrap(),
        record
    );
    assert_eq!(
        std::fs::read(rig.world.dir.join("data/task-copies/check-runs/t1.json")).unwrap(),
        file
    );
    // And a receipt that lies in the file but was not delivered is not a confirmation of the record.
    let _ = merged;
}

#[tokio::test]
async fn delivery_tells_assignments_the_receipt_once_and_records_it() {
    let (rig, merged) = integrated("delivery-told").await;
    let run = run_check(&rig, "passed", NOW);
    let (st, body) = post(&rig, "/t1/deliver").await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!(body["outcome"], "delivered");
    let said = told_checks(&rig);
    assert_eq!(said.len(), 1, "{said:?}");
    let mut keys: Vec<&str> = said[0]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, ["checks", "taskId"]);
    assert_eq!(said[0]["taskId"], "t1");
    let checks = &said[0]["checks"];
    let mut keys: Vec<&str> = checks
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, ["at", "commit", "result", "run", "seq"]);
    assert_eq!(checks["run"], run.as_str());
    assert_eq!(checks["seq"], 1);
    assert_eq!(checks["commit"], merged.as_str());
    assert_eq!(checks["result"], "passed");
    assert!(checks["at"].is_u64());
    assert_eq!(state(&rig).await, "delivered:passed");
    // The same again changes nothing and tells nothing.
    let (st, body) = post(&rig, "/t1/deliver").await;
    assert_eq!(
        (st, body["outcome"].as_str()),
        (StatusCode::OK, Some("unchanged")),
        "{body}"
    );
    assert_eq!(told_checks(&rig).len(), 1);
    // Delivered and passed, send goes out with exactly the task's merge.
    let (st, body) = post(&rig, "/t1/send").await;
    assert_eq!(
        (st, body["outcome"].as_str()),
        (StatusCode::OK, Some("sent")),
        "{body}"
    );
    assert_eq!(rig.world.remote_main(), merged);
}

#[tokio::test]
async fn send_delivers_a_waiting_receipt_first_and_then_goes() {
    let (rig, merged) = integrated("delivery-in-send").await;
    run_check(&rig, "passed", NOW);
    let (st, body) = post(&rig, "/t1/send").await;
    assert_eq!(
        (st, body["outcome"].as_str()),
        (StatusCode::OK, Some("sent")),
        "{body}"
    );
    assert_eq!(rig.world.remote_main(), merged);
    let told = rig.told.lock().unwrap().clone();
    let at = |what: &str| told.iter().position(|v| v.get(what).is_some());
    assert!(at("checks").unwrap() < at("sent").unwrap(), "{told:?}");
}

#[tokio::test]
async fn a_delivery_that_fails_stops_send_with_its_own_code_and_pushes_nothing() {
    let (rig, _) = integrated("delivery-in-send-refused").await;
    run_check(&rig, "passed", NOW);
    let before = rig.world.remote_main();
    *rig.told_answer.lock().unwrap() = json!({ "outcome": "unavailable" });
    let (st, body) = post(&rig, "/t1/send").await;
    assert_eq!(
        (st, body["code"].as_str()),
        (StatusCode::BAD_GATEWAY, Some("mark_unsent")),
        "{body}"
    );
    assert_eq!(rig.world.remote_main(), before);
    assert_eq!(get(&rig, "/t1").await["copy"]["checks"], Value::Null);
    *rig.rules.lock().unwrap() = None;
    *rig.told_answer.lock().unwrap() = json!({ "outcome": "written" });
    let (st, body) = post(&rig, "/t1/send").await;
    assert_eq!(
        (st, body["code"].as_str()),
        (StatusCode::CONFLICT, Some("rules_changed")),
        "{body}"
    );
    assert_eq!(rig.world.remote_main(), before);
}

#[tokio::test]
async fn a_failed_receipt_is_delivered_and_opens_nothing_until_a_later_run_passes() {
    let (rig, merged) = integrated("delivery-failed-then-passed").await;
    run_check(&rig, "failed", NOW);
    let (st, body) = post(&rig, "/t1/deliver").await;
    assert_eq!(
        (st, body["outcome"].as_str()),
        (StatusCode::OK, Some("delivered")),
        "{body}"
    );
    assert_eq!(state(&rig).await, "delivered:failed");
    let before = rig.world.remote_main();
    let (st, body) = post(&rig, "/t1/send").await;
    assert_eq!(
        (st, body["code"].as_str()),
        (StatusCode::CONFLICT, Some("tests_unconfirmed")),
        "{body}"
    );
    assert_eq!(rig.world.remote_main(), before);
    run_check(&rig, "passed", NOW);
    assert_eq!(state(&rig).await, "waits");
    let (st, body) = post(&rig, "/t1/send").await;
    assert_eq!(
        (st, body["outcome"].as_str()),
        (StatusCode::OK, Some("sent")),
        "{body}"
    );
    let said = told_checks(&rig);
    assert_eq!(said.len(), 2, "{said:?}");
    assert_eq!(
        (
            said[0]["checks"]["seq"].clone(),
            said[0]["checks"]["result"].clone()
        ),
        (json!(1), json!("failed"))
    );
    assert_eq!(
        (
            said[1]["checks"]["seq"].clone(),
            said[1]["checks"]["result"].clone()
        ),
        (json!(2), json!("passed"))
    );
    assert_eq!(rig.world.remote_main(), merged);
}

#[tokio::test]
async fn nothing_to_deliver_is_no_receipt_and_the_states_are_told_apart() {
    let (rig, _) = integrated("delivery-none").await;
    let (st, body) = post(&rig, "/t1/deliver").await;
    assert_eq!(
        (st, body["code"].as_str()),
        (StatusCode::CONFLICT, Some("no_receipt")),
        "{body}"
    );
    // A run in force has no result to deliver; one whose time is up is told as expired.
    start_only(&rig, NOW);
    assert_eq!(state(&rig).await, "running");
    assert_eq!(post(&rig, "/t1/deliver").await.1["code"], "no_receipt");
    let (rig2, _) = integrated("delivery-expired").await;
    start_only(&rig2, 1_000);
    assert_eq!(state(&rig2).await, "expired");
    assert!(
        rig.told
            .lock()
            .unwrap()
            .iter()
            .all(|v| v.get("checks").is_none())
    );
}

#[tokio::test]
async fn what_the_rules_say_now_must_be_what_the_snapshot_says() {
    let (rig, _) = integrated("delivery-rules").await;
    run_check(&rig, "passed", NOW);
    let mut other = rule();
    other.timeout = 30;
    for now in [Some(other), None] {
        *rig.rules.lock().unwrap() = now;
        let (st, body) = post(&rig, "/t1/deliver").await;
        assert_eq!(
            (st, body["code"].as_str()),
            (StatusCode::CONFLICT, Some("rules_changed")),
            "{body}"
        );
        assert!(told_checks(&rig).is_empty());
        assert_eq!(get(&rig, "/t1").await["copy"]["checks"], Value::Null);
    }
    assert!(
        !rig.rules_under_lock.load(Ordering::SeqCst),
        "the rules are asked with no step lock held"
    );
    *rig.rules.lock().unwrap() = Some(rule());
    assert_eq!(post(&rig, "/t1/deliver").await.1["outcome"], "delivered");
}

#[tokio::test]
async fn a_review_that_no_longer_stands_refuses_the_delivery() {
    let (rig, _) = integrated("delivery-review").await;
    run_check(&rig, "passed", NOW);
    let valid = rig.review.lock().unwrap().clone();
    *rig.review.lock().unwrap() = json!({ "outcome": "none" });
    let (st, body) = post(&rig, "/t1/deliver").await;
    assert_eq!(st, StatusCode::CONFLICT, "{body}");
    assert!(told_checks(&rig).is_empty());
    assert_eq!(get(&rig, "/t1").await["copy"]["checks"], Value::Null);
    *rig.review.lock().unwrap() = valid;
    assert_eq!(post(&rig, "/t1/deliver").await.1["outcome"], "delivered");
}

#[tokio::test]
async fn a_receipt_of_another_round_or_snapshot_is_stale_and_counts_for_nothing() {
    for (name, change) in [
        (
            "round",
            Box::new(|e: &mut Entry| e.round = 2) as Box<dyn Fn(&mut Entry)>,
        ),
        (
            "commit",
            Box::new(|e: &mut Entry| e.integrated.as_mut().unwrap().commit = "3".repeat(40)),
        ),
        (
            "base",
            Box::new(|e: &mut Entry| e.merged.as_mut().unwrap().base_head = "4".repeat(40)),
        ),
    ] {
        let (rig, _) = integrated(&format!("delivery-stale-{name}")).await;
        run_check(&rig, "passed", NOW);
        edit(&rig, |e| change(e));
        assert_eq!(state(&rig).await, "refused:receipt_stale", "{name}");
        let (st, body) = post(&rig, "/t1/deliver").await;
        assert_eq!(
            (st, body["code"].as_str()),
            (StatusCode::CONFLICT, Some("receipt_stale")),
            "{name}: {body}"
        );
        let before = rig.world.remote_main();
        let (st, body) = post(&rig, "/t1/send").await;
        assert_eq!(
            (st, body["code"].as_str()),
            (StatusCode::CONFLICT, Some("receipt_stale")),
            "{name}: {body}"
        );
        assert_eq!(rig.world.remote_main(), before);
        assert!(told_checks(&rig).is_empty(), "{name}");
    }
}

#[tokio::test]
async fn assignments_refusing_or_absent_leaves_the_receipt_undelivered_and_it_goes_again() {
    let (rig, _) = integrated("delivery-told-fails").await;
    run_check(&rig, "passed", NOW);
    *rig.told_answer.lock().unwrap() =
        json!({ "outcome": "refused", "reason": "checks_other_commit" });
    let (st, body) = post(&rig, "/t1/deliver").await;
    assert_eq!(
        (st, body["code"].as_str()),
        (StatusCode::CONFLICT, Some("mark_refused")),
        "{body}"
    );
    assert_eq!(body["reason"], "checks_other_commit");
    *rig.told_answer.lock().unwrap() = json!({ "outcome": "unavailable" });
    let (st, body) = post(&rig, "/t1/deliver").await;
    assert_eq!(
        (st, body["code"].as_str()),
        (StatusCode::BAD_GATEWAY, Some("mark_unsent")),
        "{body}"
    );
    assert_eq!(get(&rig, "/t1").await["copy"]["checks"], Value::Null);
    assert_eq!(state(&rig).await, "waits");
    *rig.told_answer.lock().unwrap() = json!({ "outcome": "written" });
    assert_eq!(post(&rig, "/t1/deliver").await.1["outcome"], "delivered");
    assert_eq!(
        told_checks(&rig).len(),
        3,
        "the same receipt was told each time"
    );
}

#[test]
fn the_keys_told_with_checks_are_those_of_the_contract_of_assignments() {
    let contract: Value =
        serde_json::from_str(include_str!("../../assignments/contract/operations.json")).unwrap();
    let text = contract["integration"]["input"]["checks"].as_str().unwrap();
    let inner = &text[text.find("{ ").unwrap() + 2..text.find(" }").unwrap()];
    let mut named: Vec<&str> = inner.split(", ").collect();
    named.sort_unstable();
    assert_eq!(named, ["at", "commit", "result", "run", "seq"]);
    assert!(text.contains("only with taskId"));
    // The slice builds exactly these, and not the keys of the mark or of the send.
    let api = include_str!("../logic/delivery.rs");
    let at = api
        .find("fn checks_of(")
        .expect("one place builds the told receipt");
    let body = &api[at..at + api[at..].find("\n}\n").unwrap()];
    for key in [
        "\"taskId\"",
        "\"checks\"",
        "\"run\"",
        "\"seq\"",
        "\"commit\"",
        "\"result\"",
        "\"at\"",
    ] {
        assert!(body.contains(key), "{key}");
    }
    for foreign in [
        "repositoryId",
        "baseHead",
        "\"head\"",
        "\"sent\"",
        "\"round\"",
    ] {
        assert!(!body.contains(foreign), "{foreign}");
    }
}
