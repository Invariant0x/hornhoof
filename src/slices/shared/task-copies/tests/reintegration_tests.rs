//! F07: a task integrated, not sent, whose merge can no longer go to the remote because the remote moved, is
//! integrated again on the base as prepare brought the remote's work in: round 2, a new merge commit (parents:
//! that base and the task's head), a new record and snapshot; the same head on a base that did not move is
//! still `unchanged` and touches no git; after a send there is no new round.
use super::*;
use std::sync::atomic::Ordering;

fn start() -> (World, Target, String, Check) {
    let w = World::new("again");
    let t = w.target("t1");
    let (copy, _) = w.place.prepare(&t).unwrap();
    commit(&copy, "a.txt", "a\n", "Task work");
    hand_in(&w, &t);
    let check = w.place.check(&t).unwrap();
    let merged = w.place.integrate(&t, Some(&check)).unwrap();
    (w, t, merged, check)
}

/// Somebody else's work on the remote as it is: their clone is brought up to the remote first, then they commit
/// and push (a push from a clone that is behind would be refused and would be nobody's work).
pub(super) fn their_push(w: &World) -> String {
    sh(&w.other, &["pull", "-q", "--ff-only", "origin", "main"]);
    let theirs = commit(&w.other, "b.txt", "b\n", "Their work");
    sh(&w.other, &["push", "-q", "origin", "main"]);
    theirs
}

#[test]
fn their_work_stands_on_the_remote_as_it_is_and_never_on_an_old_clone() {
    // Somebody else pushes after our send: their clone is brought to the remote first, so their commit is a
    // fast-forward of it (a push from a clone that is behind is refused, and nobody's work is "theirs").
    let (w, t, merged, _) = start();
    assert_eq!(w.place.send(&t, &merged).unwrap(), Sent::Pushed);
    let theirs = their_push(&w);
    assert_eq!(w.remote_main(), theirs);
    assert_eq!(sh(&w.remote, &["rev-parse", &format!("{theirs}^")]), merged);
    // And once more, on top of that.
    their_push_again(&w);
    assert_ne!(w.remote_main(), theirs);
}

#[test]
fn a_merge_goes_again_only_when_the_remote_moved_and_does_not_hold_it() {
    let (w, t, merged, _) = start();
    assert!(!w.place.needs_again(&t, &merged).unwrap(), "nothing moved");
    their_push(&w);
    // The mirror has not fetched yet: it does not know.
    assert!(!w.place.needs_again(&t, &merged).unwrap());
    w.place.prepare(&t).unwrap();
    assert!(w.place.needs_again(&t, &merged).unwrap());
    // Sent: it is on the remote, and nothing is needed.
    let (w2, t2, merged2, _) = start();
    assert_eq!(w2.place.send(&t2, &merged2).unwrap(), Sent::Pushed);
    their_push(&w2);
    w2.place.prepare(&t2).unwrap();
    assert!(!w2.place.needs_again(&t2, &merged2).unwrap(), "it went out");
}

#[test]
fn integrating_again_makes_a_new_merge_on_the_new_base_and_it_goes_without_force() {
    let (w, t, merged, check) = start();
    // Not before the remote moved.
    assert!(w.place.integrate_again(&t, Some(&check), &merged).is_err());
    let theirs = their_push(&w);
    w.place.prepare(&t).unwrap();
    let base = w.mirror_ref("refs/heads/main");
    assert_ne!(base, merged, "prepare brought their work in");
    let again = w.place.integrate_again(&t, Some(&check), &merged).unwrap();
    assert_ne!(again, merged);
    assert_eq!(w.mirror_ref("refs/heads/main"), again);
    assert_eq!(w.mirror_ref(&format!("{again}^1")), base);
    assert_eq!(w.mirror_ref(&format!("{again}^2")), check.head);
    // The old merge still cannot go; the new one does, on top of their work.
    assert_eq!(w.place.send(&t, &merged).unwrap_err().code, "remote_moved");
    assert_eq!(w.remote_main(), theirs);
    assert_eq!(w.place.send(&t, &again).unwrap(), Sent::Pushed);
    assert_eq!(w.remote_main(), again);
    sh(&w.other, &["pull", "-q", "--ff-only", "origin", "main"]);
    assert!(w.other.join("a.txt").is_file() && w.other.join("b.txt").is_file());
    // It is in the remote now: no third merge.
    assert!(w.place.integrate_again(&t, Some(&check), &again).is_err());
}

#[test]
fn a_check_of_another_head_is_not_enough_to_integrate_again() {
    let (w, t, merged, check) = start();
    their_push(&w);
    w.place.prepare(&t).unwrap();
    let mut stale = check.clone();
    stale.head = "0".repeat(40);
    assert_eq!(
        w.place
            .integrate_again(&t, Some(&stale), &merged)
            .unwrap_err()
            .code,
        "check_required"
    );
    assert_eq!(
        w.place.integrate_again(&t, None, &merged).unwrap_err().code,
        "check_required"
    );
}

async fn post(rig: &Rig, uri: &str) -> (StatusCode, Value) {
    rig.call(Method::POST, uri, Some(access(true, false))).await
}

fn merges(rig: &Rig) -> String {
    sh(
        &rig.world.place.root().join("mirrors/dept-1/shop.git"),
        &["rev-list", "--count", "--merges", "refs/heads/main"],
    )
}

#[tokio::test]
async fn through_the_routes_the_task_goes_again_after_the_remote_moved_and_then_goes_out() {
    let rig = Rig::new("again-routes");
    assert_eq!(post(&rig, "/t1/prepare").await.0, StatusCode::CREATED);
    commit(
        &rig.world.place.root().join("copies/t1"),
        "a.txt",
        "a\n",
        "Task work",
    );
    let head = hand_in(&rig.world, &rig.world.target("t1"));
    assert_eq!(post(&rig, "/t1/check").await.0, StatusCode::OK);
    *rig.review.lock().unwrap() = json!({ "outcome": "valid", "reviewerId": "r", "commit": head });
    let (st, body) = post(&rig, "/t1/integrate").await;
    assert_eq!(st, StatusCode::OK, "{body}");
    let first = body["integrated"]["commit"].as_str().unwrap().to_owned();
    assert_eq!(rig.told.lock().unwrap()[0]["round"], 1);

    // Same head, base not moved: unchanged, no git, round stays.
    let (_, body) = post(&rig, "/t1/integrate").await;
    assert_eq!(body["outcome"], "unchanged");
    assert_eq!(merges(&rig), "1");

    // Somebody pushes: the send is refused and nothing leaves.
    let theirs = their_push(&rig.world);
    rig.confirmed.store(true, Ordering::SeqCst);
    let (st, body) = post(&rig, "/t1/send").await;
    assert_eq!(
        (st, body["code"].as_str()),
        (StatusCode::CONFLICT, Some("remote_moved")),
        "{body}"
    );
    assert_eq!(rig.world.remote_main(), theirs);
    // Integrating before the base has their work changes nothing: the mirror does not know yet.
    assert_eq!(post(&rig, "/t1/integrate").await.1["outcome"], "unchanged");

    // The review of the head is still asked for the second round: without it, nothing changes.
    assert_eq!(post(&rig, "/t1/prepare").await.0, StatusCode::OK);
    *rig.review.lock().unwrap() = json!({ "outcome": "none" });
    let (st, body) = post(&rig, "/t1/integrate").await;
    assert_eq!(
        (st, body["code"].as_str()),
        (StatusCode::CONFLICT, Some("review_required")),
        "{body}"
    );
    // (Each unchanged integrate told the same first mark again: three tells so far, none of round 2.)
    assert_eq!(rig.told.lock().unwrap().len(), 3);
    assert!(rig.told.lock().unwrap().iter().all(|t| t["round"] == 1));

    // A told that fails after the new merge: refused with the work kept, then told again with no third merge.
    *rig.review.lock().unwrap() = json!({ "outcome": "valid", "reviewerId": "r", "commit": head });
    *rig.told_answer.lock().unwrap() = json!({ "outcome": "unavailable" });
    let (st, body) = post(&rig, "/t1/integrate").await;
    assert_eq!(
        (st, body["code"].as_str()),
        (StatusCode::BAD_GATEWAY, Some("mark_unsent")),
        "{body}"
    );
    let merges_now = merges(&rig);
    *rig.told_answer.lock().unwrap() = json!({ "outcome": "written" });
    let (st, body) = post(&rig, "/t1/integrate").await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!(body["outcome"], "unchanged");
    assert_eq!(merges(&rig), merges_now);
    let second = body["integrated"]["commit"].as_str().unwrap().to_owned();
    assert_ne!(second, first);

    let said = rig.told.lock().unwrap().clone();
    assert_eq!(said.len(), 5, "{said:?}");
    assert_eq!(said[3], said[4], "the same second mark again");
    assert_eq!(said[3]["round"], 2);
    assert_eq!(said[3]["commit"], second.as_str());
    assert_eq!(said[3]["head"], head.as_str());
    let (_, listed) = rig.call(Method::GET, "/", Some(access(true, false))).await;
    assert_eq!(listed["copies"][0]["round"], 2);
    let mirror = rig.world.place.root().join("mirrors/dept-1/shop.git");
    assert_eq!(
        said[3]["baseHead"],
        sh(&mirror, &["rev-parse", &format!("{second}^1")]).as_str()
    );
    assert_eq!(
        said[3]["head"],
        sh(&mirror, &["rev-parse", &format!("{second}^2")]).as_str()
    );

    // It goes out on top of their work; the first merge is not what is sent.
    let (st, body) = post(&rig, "/t1/send").await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!(rig.world.remote_main(), second);
    sh(
        &rig.world.other,
        &["pull", "-q", "--ff-only", "origin", "main"],
    );
    assert!(rig.world.other.join("a.txt").is_file() && rig.world.other.join("b.txt").is_file());
    assert_eq!(
        rig.told.lock().unwrap().last().unwrap()["sent"],
        second.as_str()
    );

    // After the send there is no new round, even when the remote moves again.
    their_push_again(&rig.world);
    assert_eq!(post(&rig, "/t1/prepare").await.0, StatusCode::OK);
    let (st, body) = post(&rig, "/t1/integrate").await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!(body["outcome"], "unchanged");
    // The mark of round 2 is told again, never a round 3.
    let told = rig.told.lock().unwrap().clone();
    assert_eq!(told.len(), 7);
    assert_eq!(told[6], said[3]);
}

fn their_push_again(w: &World) {
    sh(&w.other, &["pull", "-q", "--ff-only", "origin", "main"]);
    commit(&w.other, "c.txt", "c\n", "More of theirs");
    sh(&w.other, &["push", "-q", "origin", "main"]);
}

// ── The mark of a send belongs to the latest merge (a task opened again) ─────────────────────────────────────

async fn listed_sent(rig: &Rig) -> Value {
    let (_, body) = rig.call(Method::GET, "/", Some(access(true, false))).await;
    body["copies"][0]["sent"].clone()
}

async fn integrate(rig: &Rig) -> (String, String) {
    let (st, body) = post(rig, "/t1/integrate").await;
    assert_eq!(st, StatusCode::OK, "{body}");
    let text = |v: &Value| v.as_str().unwrap().to_owned();
    (text(&body["outcome"]), text(&body["integrated"]["commit"]))
}

/// Work of `file` in the task's copy, handed in, checked and reviewed.
async fn work(rig: &Rig, file: &str) {
    commit(
        &rig.world.place.root().join("copies/t1"),
        file,
        "work\n",
        "Task work",
    );
    let head = hand_in(&rig.world, &rig.world.target("t1"));
    assert_eq!(post(rig, "/t1/check").await.0, StatusCode::OK);
    *rig.review.lock().unwrap() = json!({ "outcome": "valid", "reviewerId": "r", "commit": head });
}

/// The task through the routes to its first send: the merge sent.
async fn sent_once(name: &str) -> (Rig, String) {
    let rig = Rig::new(name);
    *rig.rules.lock().unwrap() = Some(CheckRule {
        image: format!("sha256:{}", "ab".repeat(32)),
        argv: vec!["sh".into(), "run-tests.sh".into()],
        timeout: 120,
    });
    rig.confirmed.store(true, Ordering::SeqCst);
    assert_eq!(post(&rig, "/t1/prepare").await.0, StatusCode::CREATED);
    work(&rig, "a.txt").await;
    let (_, first) = integrate(&rig).await;
    let (st, body) = post(&rig, "/t1/send").await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!(listed_sent(&rig).await["commit"], first.as_str());
    (rig, first)
}

/// The task is opened again: its copy goes on from the base as it is now.
fn open_again(rig: &Rig) {
    let copy = rig.world.place.root().join("copies/t1");
    let mirror = rig.world.place.root().join("mirrors/dept-1/shop.git");
    sh(&copy, &["fetch", "-q", mirror.to_str().unwrap(), "main"]);
    sh(&copy, &["merge", "-q", "--ff-only", "FETCH_HEAD"]);
}

/// The project's checks are issued for the merge, and `commit` goes out with its own mark of the send.
async fn is_checked_and_sent(rig: &Rig, commit: &str) {
    let store = (rig.deps.store)().unwrap();
    let now = || 1_700_000_000_500u64;
    let env = check_run::Env {
        store: &store,
        place: &rig.world.place,
        now: &now,
        limit: check_run::ARCHIVE_LIMIT,
        crew: &local_crew,
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = check_run::start(&env, "t1", &mut out, &mut err);
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
    let (st, body) = post(rig, "/t1/send").await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!(body["outcome"], "sent");
    assert_eq!(rig.world.remote_main(), commit);
    assert_eq!(listed_sent(rig).await["commit"], commit);
}

#[tokio::test]
async fn a_merge_of_new_work_has_no_send_yet_so_it_is_checked_and_sent_like_any_other() {
    let (rig, first) = sent_once("sent-again").await;
    open_again(&rig);
    work(&rig, "b.txt").await;
    let (outcome, second) = integrate(&rig).await;
    assert_eq!(outcome, "integrated");
    assert_ne!(second, first);
    assert!(listed_sent(&rig).await.is_null());
    is_checked_and_sent(&rig, &second).await;
}

#[tokio::test]
async fn a_repeat_of_the_same_head_keeps_the_send() {
    let (rig, first) = sent_once("sent-repeat").await;
    assert_eq!(
        integrate(&rig).await,
        ("unchanged".to_owned(), first.clone())
    );
    assert_eq!(listed_sent(&rig).await["commit"], first.as_str());
}

#[tokio::test]
async fn a_record_without_the_merges_parents_keeps_the_send_of_the_merge_found_again() {
    let (rig, first) = sent_once("sent-recovered").await;
    let store = (rig.deps.store)().unwrap();
    let mut data = load(&store).ok().unwrap();
    data.copies.get_mut("t1").unwrap().merged = None;
    assert!(save(&store, &mut data).is_ok());
    let (_, found) = integrate(&rig).await;
    assert_eq!(found, first);
    assert_eq!(listed_sent(&rig).await["commit"], first.as_str());
}

#[tokio::test]
async fn a_repeat_drops_the_send_of_another_merge_that_a_record_still_holds() {
    let (rig, first) = sent_once("sent-left").await;
    open_again(&rig);
    work(&rig, "b.txt").await;
    let (_, second) = integrate(&rig).await;
    // As a record written before the mark was dropped has it.
    let store = (rig.deps.store)().unwrap();
    let mut data = load(&store).ok().unwrap();
    data.copies.get_mut("t1").unwrap().sent = Some(Mark {
        commit: first,
        at: 1,
    });
    assert!(save(&store, &mut data).is_ok());
    let mirror = rig.world.place.root().join("mirrors/dept-1/shop.git");
    let base = sh(&mirror, &["rev-parse", "refs/heads/main"]);
    assert_eq!(
        integrate(&rig).await,
        ("unchanged".to_owned(), second.clone())
    );
    assert_eq!(sh(&mirror, &["rev-parse", "refs/heads/main"]), base);
    assert!(load(&store).ok().unwrap().copies["t1"].sent.is_none());
    is_checked_and_sent(&rig, &second).await;
}
