//! F07 4: the rules of the project's checks (image by digest, argv, timeout) as the department gives them are
//! copied into the task's record when integrate makes the merge, never half of them, never again afterwards.
use super::super::checks::{CheckRule, rule_of};
use super::*;
use std::sync::atomic::Ordering;

fn digest() -> String {
    format!("sha256:{}", "ab".repeat(32))
}

fn repository(image: Value, command: Value, timeout: Value) -> Value {
    json!({ "id": "repo-1", "name": "Shop", "url": "https://example.test/shop.git", "branch": "main",
        "folder": "shop", "checkImage": image, "checkCommand": command, "checkTimeoutSec": timeout })
}

fn good() -> Value {
    repository(json!(digest()), json!(["sh", "run-tests.sh"]), json!(120))
}

#[test]
fn a_whole_valid_rule_is_read() {
    assert_eq!(
        rule_of(&good()),
        Some(CheckRule {
            image: digest(),
            argv: vec!["sh".into(), "run-tests.sh".into()],
            timeout: 120,
        })
    );
    let longest = repository(
        json!(digest()),
        json!(vec!["a".repeat(256); 32]),
        json!(900),
    );
    assert!(rule_of(&longest).is_some());
    assert!(rule_of(&repository(json!(digest()), json!(["x"]), json!(1))).is_some());
}

#[test]
fn nothing_or_a_part_or_a_bad_value_is_no_rule() {
    // None of the three, or only some of them.
    let plain = json!({ "id": "repo-1", "url": "https://example.test/shop.git", "branch": "main", "folder": "shop" });
    assert_eq!(rule_of(&plain), None);
    for drop in ["checkImage", "checkCommand", "checkTimeoutSec"] {
        let mut part = good();
        part.as_object_mut().unwrap().remove(drop);
        assert_eq!(rule_of(&part), None, "{drop} missing");
    }
    let bad = [
        // The image: a tag, upper case, short, long, another algorithm, not text.
        repository(json!("shop:latest"), json!(["x"]), json!(5)),
        repository(
            json!(format!("sha256:{}", "AB".repeat(32))),
            json!(["x"]),
            json!(5),
        ),
        repository(
            json!(format!("sha256:{}", "ab".repeat(31))),
            json!(["x"]),
            json!(5),
        ),
        repository(
            json!(format!("sha256:{}", "ab".repeat(33))),
            json!(["x"]),
            json!(5),
        ),
        repository(
            json!(format!("sha512:{}", "ab".repeat(32))),
            json!(["x"]),
            json!(5),
        ),
        repository(json!(7), json!(["x"]), json!(5)),
        // The command: empty, too many, an empty string, too long, NUL, a control character, not text, not a list.
        repository(json!(digest()), json!([]), json!(5)),
        repository(json!(digest()), json!(vec!["a"; 33]), json!(5)),
        repository(json!(digest()), json!(["x", ""]), json!(5)),
        repository(json!(digest()), json!(["a".repeat(257)]), json!(5)),
        repository(json!(digest()), json!(["a\u{0}b"]), json!(5)),
        repository(json!(digest()), json!(["a\nb"]), json!(5)),
        repository(json!(digest()), json!(["x", 3]), json!(5)),
        repository(json!(digest()), json!("sh run-tests.sh"), json!(5)),
        // The timeout: zero, over, negative, fraction, text.
        repository(json!(digest()), json!(["x"]), json!(0)),
        repository(json!(digest()), json!(["x"]), json!(901)),
        repository(json!(digest()), json!(["x"]), json!(-1)),
        repository(json!(digest()), json!(["x"]), json!(1.5)),
        repository(json!(digest()), json!(["x"]), json!("60")),
    ];
    for (n, repo) in bad.iter().enumerate() {
        assert_eq!(rule_of(repo), None, "case {n}: {repo}");
    }
}

fn rule() -> CheckRule {
    rule_of(&good()).expect("a valid rule")
}

async fn step(rig: &Rig, task: &str, what: &str) -> (StatusCode, Value) {
    rig.call(
        Method::POST,
        &format!("/{task}/{what}"),
        Some(access(true, false)),
    )
    .await
}

async fn recorded(rig: &Rig, task: &str) -> Value {
    let (st, body) = rig.call(Method::GET, "/", Some(access(true, false))).await;
    assert_eq!(st, StatusCode::OK);
    body["copies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["taskId"] == task)
        .cloned()
        .unwrap()
}

async fn integrated(rig: &Rig) {
    assert_eq!(step(rig, "t1", "prepare").await.0, StatusCode::CREATED);
    let copy = rig.world.place.root().join("copies/t1");
    commit(&copy, "a.txt", "a\n", "Work");
    let head = hand_in(&rig.world, &rig.world.target("t1"));
    assert_eq!(step(rig, "t1", "check").await.0, StatusCode::OK);
    *rig.review.lock().unwrap() = json!({ "outcome": "valid", "reviewerId": "r", "commit": head });
    let (st, body) = step(rig, "t1", "integrate").await;
    assert_eq!(st, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn integrate_copies_the_rules_into_the_record_and_later_steps_leave_them() {
    let rig = Rig::new("rules-copied");
    *rig.rules.lock().unwrap() = Some(rule());
    integrated(&rig).await;
    let entry = recorded(&rig, "t1").await;
    assert_eq!(
        entry["rule"],
        json!({ "image": digest(), "argv": ["sh", "run-tests.sh"], "timeout": 120 })
    );
    assert!(entry["merged"]["baseHead"].is_string() && entry["merged"]["head"].is_string());

    // The department changes its rules afterwards: the record keeps what integrate saw, through a repeat of
    // integrate and through a send.
    *rig.rules.lock().unwrap() = Some(CheckRule {
        timeout: 30,
        ..rule()
    });
    assert_eq!(
        step(&rig, "t1", "integrate").await.1["outcome"],
        "unchanged"
    );
    rig.confirmed
        .store(true, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(step(&rig, "t1", "send").await.0, StatusCode::OK);
    assert_eq!(recorded(&rig, "t1").await["rule"]["timeout"], 120);
}

#[tokio::test]
async fn a_repository_without_rules_integrates_with_none_recorded() {
    let rig = Rig::new("rules-none");
    integrated(&rig).await;
    let entry = recorded(&rig, "t1").await;
    assert!(entry.get("rule").is_none(), "{entry}");
    assert!(entry["integrated"]["commit"].is_string());
}

#[tokio::test]
async fn the_rules_are_asked_of_the_department_outside_step_lock() {
    let rig = Rig::new("rules-no-lock");
    *rig.rules.lock().unwrap() = Some(rule());
    integrated(&rig).await;
    assert!(
        rig.rules_asked.load(std::sync::atomic::Ordering::SeqCst) >= 1,
        "integrate asked for the rules"
    );
    assert!(
        !rig.rules_under_lock
            .load(std::sync::atomic::Ordering::SeqCst),
        "the rules were asked under STEP_LOCK: a call to another slice"
    );
    // And what was had before the step is what the record keeps.
    assert_eq!(recorded(&rig, "t1").await["rule"]["timeout"], 120);
}

#[test]
fn the_rules_are_taken_before_the_step_and_only_written_in_it() {
    let api = include_str!("../logic/api.rs");
    // The route and the tick share `integrate_task`: the step and what comes before it stand there.
    let integrate = &api[api.find("async fn integrate_task(").unwrap()..];
    let integrate = &integrate[..integrate.find("\n}\n").unwrap()];
    assert_eq!(api.matches("(deps.rules)(").count(), 1);
    assert_eq!(api.matches("entry.rule = ").count(), 1);
    // The one ask is in `rules_for`; integrate calls it before the step and the step only writes the answer.
    let asked = integrate
        .find("rules_for(")
        .expect("integrate asks for the rules");
    assert!(
        asked < integrate.find("step(deps").unwrap(),
        "before the step"
    );
    assert!(integrate.find("entry.rule = ").unwrap() > integrate.find("step(deps").unwrap());
    let rules_for = &api[api.find("fn rules_for(").unwrap()..];
    assert!(rules_for[..rules_for.find("\n}\n").unwrap()].contains("(deps.rules)("));
}

fn who() -> Principal {
    Principal {
        id: "captain".into(),
        name: "Someone".into(),
        email: String::new(),
        owner: true,
    }
}

#[tokio::test]
async fn the_probe_sees_the_rules_asked_inside_a_step_and_not_the_ones_asked_before_it() {
    let rig = Rig::new("probe-in-step");
    let target = rig.world.target("t1");
    let asked = rig.deps.rules.clone();
    // Before a step, on a thread of no step: not caught.
    asked(&who(), &target);
    assert!(!rig.rules_under_lock.load(Ordering::SeqCst));
    // Inside a real step (its closure, on the thread that holds both locks): caught.
    let (inside, who_now, target_now) = (asked.clone(), who(), target.clone());
    // The step of the logic (api.rs, two modules up), not the helper of this file that has the same name.
    super::super::step(rig.deps.clone(), move |_, _, _| {
        inside(&who_now, &target_now);
        Ok(((), false))
    })
    .await
    .ok()
    .unwrap();
    assert!(
        rig.rules_under_lock.load(Ordering::SeqCst),
        "the probe missed a call made inside a step"
    );
}

#[tokio::test]
async fn the_probe_is_not_fooled_by_another_threads_step_holding_the_global_lock() {
    // Another test's step holds STEP_LOCK (it is process-wide) while this test asks outside any step.
    let rig = Rig::new("probe-other-thread");
    let target = rig.world.target("t1");
    let (held, hold) = std::sync::mpsc::channel::<()>();
    let (release, wait) = std::sync::mpsc::channel::<()>();
    let other = std::thread::spawn(move || {
        let _guard = STEP_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        held.send(()).unwrap();
        let _ = wait.recv();
    });
    hold.recv().unwrap();
    (rig.deps.rules)(&who(), &target);
    release.send(()).unwrap();
    other.join().unwrap();
    assert!(
        !rig.rules_under_lock.load(Ordering::SeqCst),
        "a step of another thread is no call made inside this one"
    );
}
