//! F07 2b: the whole way of work through the routes on a local bare repository: two executors, two
//! branches, hand-in, review packet, check, integrate (the review a stand-in of this test), the mark told to
//! assignments, send without force (closed while nothing confirms the project's checks, 97), and the
//! refusals after which the work stays and goes on. What single tests already cover is not repeated here:
//! a conflict (`a_conflict_refuses_integration_and_changes_nothing`), a remote that moved
//! (`sending_never_overwrites_newer_work_on_the_remote`), a repeat hand-in (`..._a_repeat_moves_nothing`),
//! a hand-in outside the executor's work turn, and `base_moved`, which only a race on the ref can reach.
use super::*;
use std::sync::atomic::Ordering;

fn me() -> Option<Access> {
    Some(access(true, false))
}

async fn post(rig: &Rig, uri: &str) -> (StatusCode, Value) {
    rig.call(Method::POST, uri, me()).await
}

fn mirror(rig: &Rig) -> std::path::PathBuf {
    rig.world.place.root().join("mirrors/dept-1/shop.git")
}

fn in_mirror(rig: &Rig, args: &[&str]) -> String {
    sh(&mirror(rig), args)
}

fn merges(rig: &Rig) -> String {
    in_mirror(rig, &["rev-list", "--count", "--merges", "refs/heads/main"])
}

fn remote_refs(rig: &Rig) -> String {
    sh(&rig.world.remote, &["for-each-ref"])
}

/// A commit in the task's copy, handed in and checked: its head.
async fn work(rig: &Rig, task: &str, file: &str, text: &str) -> String {
    let copy = rig.world.place.root().join("copies").join(task);
    commit(&copy, file, text, &format!("Work on {task}"));
    let head = hand_in(&rig.world, &rig.world.target(task));
    let (st, body) = post(rig, &format!("/{task}/check")).await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!(body["check"]["passed"], true, "{body}");
    assert_eq!(body["check"]["head"], head.as_str());
    head
}

/// The task's copy prepared through the route, then [`work`].
async fn ready(rig: &Rig, task: &str, file: &str, text: &str) -> String {
    let (st, body) = post(rig, &format!("/{task}/prepare")).await;
    assert_eq!(st, StatusCode::CREATED, "{body}");
    work(rig, task, file, text).await
}

/// The stand-in of assignments' `review_state`: valid for exactly this commit.
fn valid(rig: &Rig, head: &str) {
    *rig.review.lock().unwrap() = json!({ "outcome": "valid", "reviewerId": "r", "commit": head });
}

async fn integrated(rig: &Rig, task: &str) -> String {
    let (st, body) = post(rig, &format!("/{task}/integrate")).await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!(body["outcome"], "integrated", "{body}");
    body["integrated"]["commit"].as_str().unwrap().to_owned()
}

async fn listed(rig: &Rig, task: &str) -> Value {
    let (st, body) = rig.call(Method::GET, "/", me()).await;
    assert_eq!(st, StatusCode::OK);
    body["copies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["taskId"] == task)
        .cloned()
        .unwrap_or(Value::Null)
}

fn told(rig: &Rig) -> Vec<Value> {
    rig.told.lock().unwrap().clone()
}

#[tokio::test]
async fn two_executors_work_apart_and_nothing_is_sent_while_the_checks_are_unconfirmed() {
    let rig = Rig::new("scenario-flow");
    rig.others.lock().unwrap().push(rig.world.target("t2"));
    let start = rig.world.remote_main();
    let h1 = ready(&rig, "t1", "a.txt", "a\n").await;
    let h2 = ready(&rig, "t2", "b.txt", "b\n").await;
    assert_ne!(h1, h2);

    // The reviewer's packet shows the diff of the task's branch only.
    let (st, body) = rig.call(Method::GET, "/t1/review", me()).await;
    assert_eq!(st, StatusCode::OK, "{body}");
    let files = body["review"]["files"].as_array().unwrap();
    assert!(
        files
            .iter()
            .any(|f| f.as_str().is_some_and(|f| f.contains("a.txt")))
    );
    assert!(
        !files
            .iter()
            .any(|f| f.as_str().is_some_and(|f| f.contains("b.txt")))
    );

    valid(&rig, &h1);
    let merged1 = integrated(&rig, "t1").await;
    valid(&rig, &h2);
    let merged2 = integrated(&rig, "t2").await;
    assert_eq!(in_mirror(&rig, &["rev-parse", "refs/heads/main"]), merged2);
    assert_eq!(merges(&rig), "2");
    assert_eq!(
        rig.world.remote_main(),
        start,
        "integration alone sends nothing"
    );

    // What assignments is told is what the mirror holds: the parents of the merge commit.
    let said = told(&rig);
    assert_eq!(said.len(), 2, "{said:?}");
    let parent = |commit: &str, n: u8| in_mirror(&rig, &["rev-parse", &format!("{commit}^{n}")]);
    for (told, task, head, merged) in [
        (&said[0], "t1", &h1, &merged1),
        (&said[1], "t2", &h2, &merged2),
    ] {
        assert_eq!(told["taskId"], task);
        assert_eq!(told["repositoryId"], "repo-1");
        assert_eq!(told["base"], "main");
        assert_eq!(told["commit"], merged.as_str());
        assert_eq!(told["head"], head.as_str());
        assert_eq!(told["head"], parent(merged, 2).as_str());
        assert_eq!(told["baseHead"], parent(merged, 1).as_str());
        assert!(told["at"].is_u64());
    }
    assert_eq!(said[0]["baseHead"], start.as_str());
    assert_eq!(said[1]["baseHead"], merged1.as_str());

    // Send is closed: nothing leaves, nothing is marked, the work stays.
    let before = remote_refs(&rig);
    let (st, body) = post(&rig, "/t1/send").await;
    assert_eq!(
        (st, body["code"].as_str()),
        (StatusCode::CONFLICT, Some("tests_unconfirmed")),
        "{body}"
    );
    assert_eq!(remote_refs(&rig), before);
    assert_eq!(rig.world.remote_main(), start);
    assert_eq!(in_mirror(&rig, &["rev-parse", "refs/heads/main"]), merged2);
    for task in ["t1", "t2"] {
        assert!(rig.world.place.root().join("copies").join(task).exists());
        let entry = listed(&rig, task).await;
        assert!(entry["sent"].is_null(), "{entry}");
        assert!(entry["integrated"]["commit"].is_string(), "{entry}");
    }
    assert_eq!(told(&rig).len(), 2);

    // Confirmed, it goes without force: the remote holds the merge of t1 and not the merge of t2.
    rig.confirmed.store(true, Ordering::SeqCst);
    let (st, body) = post(&rig, "/t1/send").await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!(body["outcome"], "sent");
    assert_eq!(rig.world.remote_main(), merged1);
    sh(
        &rig.world.other,
        &["pull", "-q", "--ff-only", "origin", "main"],
    );
    assert!(rig.world.other.join("a.txt").is_file());
    assert!(
        !rig.world.other.join("b.txt").exists(),
        "the work of t2 did not leave"
    );
    let said = told(&rig);
    assert_eq!(said.len(), 3);
    assert_eq!(said[2]["taskId"], "t1");
    assert_eq!(said[2]["sent"], merged1.as_str());
    assert_eq!(said[2].as_object().unwrap().len(), 3, "{}", said[2]);
}

#[tokio::test]
async fn the_told_inputs_carry_exactly_the_keys_of_the_contract() {
    // The two slices are not joined in one test: each side keeps to the public contract of assignments.
    let contract: Value =
        serde_json::from_str(include_str!("../../assignments/contract/operations.json")).unwrap();
    let keys = |fields: &Value| -> std::collections::BTreeSet<String> {
        fields.as_object().unwrap().keys().cloned().collect()
    };
    let named = keys(&contract["integration"]["input"]);
    let mark: std::collections::BTreeSet<String> = named
        .iter()
        .filter(|k| !matches!(k.as_str(), "sent" | "checks" | "returned"))
        .cloned()
        .collect();
    let sent: std::collections::BTreeSet<String> =
        ["taskId", "sent", "at"].map(String::from).into();
    assert!(named.is_superset(&sent));

    let rig = Rig::new("scenario-keys");
    let head = ready(&rig, "t1", "a.txt", "a\n").await;
    valid(&rig, &head);
    integrated(&rig, "t1").await;
    rig.confirmed.store(true, Ordering::SeqCst);
    assert_eq!(post(&rig, "/t1/send").await.0, StatusCode::OK);
    let said = told(&rig);
    assert_eq!(said.len(), 2);
    assert_eq!(keys(&said[0]), mark);
    assert_eq!(keys(&said[1]), sent);
}

#[tokio::test]
async fn a_told_that_failed_is_told_again_with_no_new_merge_and_no_new_push() {
    let rig = Rig::new("scenario-resend");
    let head = ready(&rig, "t1", "a.txt", "a\n").await;
    valid(&rig, &head);
    *rig.told_answer.lock().unwrap() = json!({ "outcome": "unavailable" });
    let (st, body) = post(&rig, "/t1/integrate").await;
    assert_eq!(
        (st, body["code"].as_str()),
        (StatusCode::BAD_GATEWAY, Some("mark_unsent")),
        "{body}"
    );
    let merged = in_mirror(&rig, &["rev-parse", "refs/heads/main"]);
    assert_eq!(merges(&rig), "1");
    assert_eq!(
        listed(&rig, "t1").await["integrated"]["commit"],
        merged.as_str()
    );

    // The answer is back: the same mark again, the merge is not made twice, git is not touched.
    *rig.told_answer.lock().unwrap() = json!({ "outcome": "written" });
    let (st, body) = post(&rig, "/t1/integrate").await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!(body["outcome"], "unchanged");
    assert_eq!(body["integrated"]["commit"], merged.as_str());
    assert_eq!(merges(&rig), "1");
    assert_eq!(in_mirror(&rig, &["rev-parse", "refs/heads/main"]), merged);
    let said = told(&rig);
    assert_eq!(said.len(), 2);
    assert_eq!(said[0], said[1]);

    // The same for send: pushed once, its mark told again, the remote is not touched twice.
    rig.confirmed.store(true, Ordering::SeqCst);
    *rig.told_answer.lock().unwrap() = json!({ "outcome": "unavailable" });
    let (st, body) = post(&rig, "/t1/send").await;
    assert_eq!(
        (st, body["code"].as_str()),
        (StatusCode::BAD_GATEWAY, Some("mark_unsent")),
        "{body}"
    );
    assert_eq!(rig.world.remote_main(), merged);
    let refs = remote_refs(&rig);
    *rig.told_answer.lock().unwrap() = json!({ "outcome": "written" });
    let (st, body) = post(&rig, "/t1/send").await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!(body["outcome"], "unchanged");
    assert_eq!(remote_refs(&rig), refs);
    let said = told(&rig);
    assert_eq!(said.len(), 4);
    assert_eq!(said[2], said[3]);
    assert_eq!(said[3]["sent"], merged.as_str());
}

#[tokio::test]
async fn a_refusal_by_assignments_is_a_refusal_of_the_step_with_its_reason_only() {
    let rig = Rig::new("scenario-refused");
    let head = ready(&rig, "t1", "a.txt", "a\n").await;
    valid(&rig, &head);
    *rig.told_answer.lock().unwrap() = json!({ "outcome": "refused", "reason": "other_head" });
    let (st, body) = post(&rig, "/t1/integrate").await;
    assert_eq!(
        (st, body["code"].as_str()),
        (StatusCode::CONFLICT, Some("mark_refused")),
        "{body}"
    );
    assert_eq!(body["reason"], "other_head");
    assert!(!body.to_string().contains("outcome"), "{body}");
    // Not a code of the contract: not echoed.
    *rig.told_answer.lock().unwrap() = json!({ "outcome": "refused", "reason": "Секрет <b>" });
    let (_, body) = post(&rig, "/t1/integrate").await;
    assert_eq!(body["code"], "mark_refused");
    assert_eq!(body["reason"], "unavailable");
}

#[tokio::test]
async fn a_foreign_repository_refuses_and_the_work_goes_on_after_the_fix() {
    let rig = Rig::new("scenario-foreign");
    let head = ready(&rig, "t1", "a.txt", "a\n").await;
    valid(&rig, &head);
    let own = rig.target.lock().unwrap().clone().unwrap();
    let mut foreign = own.clone();
    foreign.url = "https://example.test/other.git".into();
    *rig.target.lock().unwrap() = Some(foreign);
    let before = remote_refs(&rig);
    let (st, body) = post(&rig, "/t1/integrate").await;
    assert_eq!(
        (st, body["code"].as_str()),
        (StatusCode::CONFLICT, Some("repository_changed")),
        "{body}"
    );
    assert_eq!(remote_refs(&rig), before);
    assert!(told(&rig).is_empty());
    assert_eq!(in_mirror(&rig, &["rev-parse", "refs/heads/task-t1"]), head);
    assert!(rig.world.place.root().join("copies/t1").exists());

    // The binding is the task's again; the executor hands in more; the new head is checked and integrated.
    *rig.target.lock().unwrap() = Some(own);
    let more = work(&rig, "t1", "b.txt", "b\n").await;
    valid(&rig, &more);
    integrated(&rig, "t1").await;
    assert_eq!(told(&rig).len(), 1);
    assert_eq!(told(&rig)[0]["head"], more.as_str());
}

#[tokio::test]
async fn a_review_of_an_older_head_refuses_and_the_work_goes_on_after_the_fix() {
    let rig = Rig::new("scenario-stale");
    let first = ready(&rig, "t1", "a.txt", "a\n").await;
    valid(&rig, &first);
    let second = work(&rig, "t1", "b.txt", "b\n").await;
    let before = remote_refs(&rig);
    let (st, body) = post(&rig, "/t1/integrate").await;
    assert_eq!(
        (st, body["code"].as_str()),
        (StatusCode::CONFLICT, Some("review_stale")),
        "{body}"
    );
    assert_eq!(remote_refs(&rig), before);
    assert!(told(&rig).is_empty());
    assert_eq!(
        in_mirror(&rig, &["rev-parse", "refs/heads/task-t1"]),
        second
    );
    valid(&rig, &second);
    integrated(&rig, "t1").await;
    assert_eq!(told(&rig)[0]["head"], second.as_str());
}

#[tokio::test]
async fn a_repository_taken_away_refuses_and_the_work_goes_on_when_it_is_given_back() {
    let rig = Rig::new("scenario-revoked");
    let head = ready(&rig, "t1", "a.txt", "a\n").await;
    valid(&rig, &head);
    let own = rig.target.lock().unwrap().clone();
    *rig.target.lock().unwrap() = None;
    let before = remote_refs(&rig);
    let (st, body) = post(&rig, "/t1/integrate").await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(remote_refs(&rig), before);
    assert!(told(&rig).is_empty());
    assert_eq!(in_mirror(&rig, &["rev-parse", "refs/heads/task-t1"]), head);
    assert!(rig.world.place.root().join("copies/t1").exists());
    *rig.target.lock().unwrap() = own;
    integrated(&rig, "t1").await;
    assert_eq!(told(&rig).len(), 1);
}

#[test]
fn the_only_confirmation_is_the_records_own_delivered_receipt_and_send_runs_from_one_place_after_the_gate()
 {
    let api = include_str!("../logic/api.rs");
    let delivery = include_str!("../logic/delivery.rs");
    // The source of the confirmation in the delivery is `delivered`, written once: no `|_| false`, no flag.
    assert_eq!(api.matches("confirmed: Arc::new(").count(), 1);
    assert!(api.contains("confirmed: Arc::new(delivered)"));
    assert!(!api.contains("Arc::new(|_| false)") && !api.contains("Arc::new(|_| true)"));
    // `delivered` is `confirms`, and `confirms` reads the record's `checks` and its merge, nothing else: not
    // the file of runs (an undelivered receipt opens nothing), not another slice, not a clock.
    let at = api.find("fn delivered(").expect("delivered");
    let body = &api[at..at + api[at..].find("\n}\n").unwrap()];
    assert!(body.contains("delivery::confirms(entry)"), "{body}");
    let at = delivery.find("pub(super) fn confirms(").expect("confirms");
    let body = &delivery[at..at + delivery[at..].find("\n}\n").unwrap()];
    assert!(
        body.contains("entry.checks") && body.contains("entry.integrated"),
        "{body}"
    );
    for foreign in ["read_file", "store", "operations::call", "deps.", "now"] {
        assert!(!body.contains(foreign), "{foreign}");
    }
    // The record's `checks` is set in one place: after the delivery told assignments and re-read the file.
    assert_eq!(delivery.matches("entry.checks = Some(").count(), 1);
    assert_eq!(api.matches("entry.checks = ").count(), 0);
    // `Place::send` is called from the route of send, once, and after the gate's refusal.
    assert_eq!(api.matches("place.send(").count(), 1);
    let gate = api.find("tests_unconfirmed").expect("the gate of send");
    assert!(gate < api.find("place.send(").unwrap());
    for (name, source) in [
        ("copies.rs", include_str!("../logic/copies.rs")),
        ("gates.rs", include_str!("../logic/gates.rs")),
        ("git.rs", include_str!("../logic/git.rs")),
        ("target.rs", include_str!("../logic/target.rs")),
        ("delivery.rs", delivery),
    ] {
        assert!(!source.contains("place.send("), "{name} sends");
    }
}
