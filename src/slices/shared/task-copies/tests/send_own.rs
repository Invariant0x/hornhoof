//! F07 2b/3: a send puts exactly the task's own merge commit on the remote (fast-forward only, no force), never
//! the whole base of the mirror: the merge of another task that was integrated but is not sent stays where it
//! is. A commit that is already on the remote is not pushed again.
use super::*;
use std::sync::atomic::Ordering;

/// Two tasks prepared, worked, handed in, checked and integrated one after the other: (merged1, merged2).
fn two_integrated(w: &World) -> (Target, Target, String, String) {
    let (t1, t2) = (w.target("t1"), w.target("t2"));
    let mut merged = Vec::new();
    for (t, file) in [(&t1, "a.txt"), (&t2, "b.txt")] {
        let (copy, _) = w.place.prepare(t).unwrap();
        commit(&copy, file, "x\n", &format!("Work on {}", t.task_id));
        hand_in(w, t);
        let check = w.place.check(t).unwrap();
        merged.push(w.place.integrate(t, Some(&check)).unwrap());
    }
    let merged2 = merged.pop().unwrap();
    let merged1 = merged.pop().unwrap();
    (t1, t2, merged1, merged2)
}

fn has(dir: &FsPath, commit: &str) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["cat-file", "-e", &format!("{commit}^{{commit}}")])
        .status()
        .unwrap()
        .success()
}

#[test]
fn sending_the_first_task_leaves_the_second_ones_merge_behind() {
    let w = World::new("own-first");
    let (t1, t2, merged1, merged2) = two_integrated(&w);
    assert_eq!(w.mirror_ref("refs/heads/main"), merged2);
    assert_eq!(w.place.send(&t1, &merged1).unwrap(), Sent::Pushed);
    assert_eq!(w.remote_main(), merged1);
    assert!(
        !has(&w.remote, &merged2),
        "the merge of t2 never reached the remote"
    );
    assert_eq!(w.mirror_ref("refs/remotes/origin/main"), merged1);
    assert_eq!(
        w.mirror_ref("refs/heads/main"),
        merged2,
        "the base of the mirror is as it was"
    );

    // Then the second goes on top of the first, without force.
    assert_eq!(w.place.send(&t2, &merged2).unwrap(), Sent::Pushed);
    assert_eq!(w.remote_main(), merged2);
}

#[test]
fn the_second_task_sent_first_carries_the_first_and_the_first_then_goes_nowhere() {
    let w = World::new("own-second");
    let (t1, t2, merged1, merged2) = two_integrated(&w);
    assert_eq!(w.place.send(&t2, &merged2).unwrap(), Sent::Pushed);
    assert_eq!(w.remote_main(), merged2);
    let before = sh(&w.remote, &["for-each-ref"]);
    // merged1 is an ancestor of what the remote holds: nothing is pushed, nothing changes.
    assert_eq!(w.place.send(&t1, &merged1).unwrap(), Sent::Already);
    assert_eq!(sh(&w.remote, &["for-each-ref"]), before);
    assert_eq!(w.mirror_ref("refs/remotes/origin/main"), merged2);
}

#[test]
fn a_commit_that_is_not_in_the_base_is_not_sent() {
    let w = World::new("own-foreign");
    let (t1, _t2, _m1, _m2) = two_integrated(&w);
    let t3 = w.target("t3");
    let (copy, _) = w.place.prepare(&t3).unwrap();
    commit(&copy, "c.txt", "c\n", "Work on t3");
    let head = hand_in(&w, &t3);
    let start = w.remote_main();
    // The head of an unintegrated task is in the mirror but not in the base: it never goes.
    let refused = w.place.send(&t1, &head).unwrap_err();
    assert_eq!(refused.code, "not_in_base");
    assert_eq!(w.remote_main(), start);
    // Neither does a name that is no commit of the mirror.
    let unknown = "0".repeat(40);
    assert_eq!(w.place.send(&t1, &unknown).unwrap_err().code, "not_in_base");
    assert_eq!(w.remote_main(), start);
}

#[tokio::test]
async fn through_the_routes_the_task_sent_second_gets_its_own_mark_only_with_its_own_confirmed_checks()
 {
    let rig = Rig::new("own-routes");
    rig.others.lock().unwrap().push(rig.world.target("t2"));
    let (access, post) = (Some(access(true, false)), Method::POST);
    for (task, file) in [("t1", "a.txt"), ("t2", "b.txt")] {
        let (st, body) = rig
            .call(post.clone(), &format!("/{task}/prepare"), access.clone())
            .await;
        assert_eq!(st, StatusCode::CREATED, "{body}");
        let copy = rig.world.place.root().join("copies").join(task);
        commit(&copy, file, "x\n", &format!("Work on {task}"));
        let head = hand_in(&rig.world, &rig.world.target(task));
        let (st, body) = rig
            .call(post.clone(), &format!("/{task}/check"), access.clone())
            .await;
        assert_eq!(st, StatusCode::OK, "{body}");
        *rig.review.lock().unwrap() =
            json!({ "outcome": "valid", "reviewerId": "r", "commit": head });
        let (st, body) = rig
            .call(post.clone(), &format!("/{task}/integrate"), access.clone())
            .await;
        assert_eq!(st, StatusCode::OK, "{body}");
    }
    let merged = |task: &str| -> String {
        rig.told
            .lock()
            .unwrap()
            .iter()
            .find(|t| t["taskId"] == task)
            .unwrap()["commit"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let (merged1, merged2) = (merged("t1"), merged("t2"));

    let start = rig.world.remote_main();
    // Only t2's checks are confirmed: t2 goes first and carries t1's merge with it.
    rig.confirmed.store(true, Ordering::SeqCst);
    *rig.confirmed_only.lock().unwrap() = Some(vec!["t2".into()]);
    let (st, body) = rig.call(post.clone(), "/t1/send", access.clone()).await;
    assert_eq!(
        (st, body["code"].as_str()),
        (StatusCode::CONFLICT, Some("tests_unconfirmed")),
        "{body}"
    );
    assert_eq!(rig.world.remote_main(), start);
    let (st, body) = rig.call(post.clone(), "/t2/send", access.clone()).await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!(rig.world.remote_main(), merged2);

    // t1 is not sent while its own checks are not confirmed, though its commit is on the remote.
    let before = sh(&rig.world.remote, &["for-each-ref"]);
    let (st, body) = rig.call(post.clone(), "/t1/send", access.clone()).await;
    assert_eq!(
        (st, body["code"].as_str()),
        (StatusCode::CONFLICT, Some("tests_unconfirmed")),
        "{body}"
    );
    assert!(
        rig.told
            .lock()
            .unwrap()
            .iter()
            .all(|t| t.get("sent").is_none_or(|s| s != merged1.as_str()))
    );

    // Confirmed for t1 as well: its mark is written without a push, and the remote is as it was.
    *rig.confirmed_only.lock().unwrap() = None;
    let (st, body) = rig.call(post.clone(), "/t1/send", access.clone()).await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!(body["outcome"], "sent");
    assert_eq!(body["sent"]["commit"], merged1.as_str());
    assert_eq!(sh(&rig.world.remote, &["for-each-ref"]), before);
    let told = rig.told.lock().unwrap().clone();
    let last = told.last().unwrap();
    assert_eq!(
        (&last["taskId"], &last["sent"]),
        (&json!("t1"), &json!(merged1))
    );
}

/// A stale lock on the mirror's record of the remote's branch: git cannot move it, whatever asks.
fn lock_tracking(w: &World) -> std::path::PathBuf {
    let lock = w
        .place
        .root()
        .join("mirrors/dept-1/shop.git/refs/remotes/origin/main.lock");
    std::fs::write(&lock, "").unwrap();
    lock
}

#[test]
fn a_push_that_went_out_is_not_refused_when_the_mirror_cannot_note_it() {
    let w = World::new("own-stale");
    let (t1, _t2, merged1, _merged2) = two_integrated(&w);
    let lock = lock_tracking(&w);
    // The push went out; the mirror's record could not follow: not a refusal, and not silent either.
    assert_eq!(
        w.place.send(&t1, &merged1).unwrap(),
        Sent::PushedMirrorStale
    );
    assert_eq!(w.remote_main(), merged1);
    // Once the mirror can write again, the same send finds the remote holding it and changes nothing there.
    std::fs::remove_file(lock).unwrap();
    let refs = sh(&w.remote, &["for-each-ref"]);
    assert!(matches!(
        w.place.send(&t1, &merged1).unwrap(),
        Sent::Pushed | Sent::Already
    ));
    assert_eq!(sh(&w.remote, &["for-each-ref"]), refs);
    assert_eq!(w.mirror_ref("refs/remotes/origin/main"), merged1);
}

#[tokio::test]
async fn through_the_route_a_sent_task_is_recorded_and_told_even_when_the_mirror_is_stale() {
    let rig = Rig::new("own-stale-route");
    let (access, post) = (Some(access(true, false)), Method::POST);
    let (st, body) = rig.call(post.clone(), "/t1/prepare", access.clone()).await;
    assert_eq!(st, StatusCode::CREATED, "{body}");
    commit(
        &rig.world.place.root().join("copies/t1"),
        "a.txt",
        "a\n",
        "Work",
    );
    let head = hand_in(&rig.world, &rig.world.target("t1"));
    rig.call(post.clone(), "/t1/check", access.clone()).await;
    *rig.review.lock().unwrap() = json!({ "outcome": "valid", "reviewerId": "r", "commit": head });
    let (st, body) = rig
        .call(post.clone(), "/t1/integrate", access.clone())
        .await;
    assert_eq!(st, StatusCode::OK, "{body}");
    let merged = body["integrated"]["commit"].as_str().unwrap().to_owned();
    rig.confirmed.store(true, Ordering::SeqCst);
    let lock = lock_tracking(&rig.world);

    let (st, body) = rig.call(post.clone(), "/t1/send", access.clone()).await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!(body["outcome"], "sent", "{body}");
    assert_eq!(body["warning"], "mirror_stale", "{body}");
    assert_eq!(rig.world.remote_main(), merged);
    assert_eq!(body["sent"]["commit"], merged.as_str());
    let told: Vec<Value> = rig
        .told
        .lock()
        .unwrap()
        .iter()
        .filter(|t| t.get("sent").is_some())
        .cloned()
        .collect();
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0]["sent"], merged.as_str());

    // Again, the mirror still stale: nothing new is recorded, the same mark is told again, no warning is hidden.
    let (st, body) = rig.call(post.clone(), "/t1/send", access.clone()).await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!(body["outcome"], "unchanged", "{body}");
    assert_eq!(rig.world.remote_main(), merged);

    // The mirror can write again: the repeat is plainly unchanged, with no warning.
    std::fs::remove_file(lock).unwrap();
    let (st, body) = rig.call(post.clone(), "/t1/send", access.clone()).await;
    assert_eq!(
        (st, body["outcome"].as_str()),
        (StatusCode::OK, Some("unchanged")),
        "{body}"
    );
    assert!(body.get("warning").is_none(), "{body}");
}

#[tokio::test]
async fn a_send_that_went_out_and_could_not_be_recorded_says_so_and_a_repeat_records_it() {
    let rig = Rig::new("own-unrecorded");
    let (access, post) = (Some(access(true, false)), Method::POST);
    assert_eq!(
        rig.call(post.clone(), "/t1/prepare", access.clone())
            .await
            .0,
        StatusCode::CREATED
    );
    commit(
        &rig.world.place.root().join("copies/t1"),
        "a.txt",
        "a\n",
        "Work",
    );
    let head = hand_in(&rig.world, &rig.world.target("t1"));
    rig.call(post.clone(), "/t1/check", access.clone()).await;
    *rig.review.lock().unwrap() = json!({ "outcome": "valid", "reviewerId": "r", "commit": head });
    let (st, body) = rig
        .call(post.clone(), "/t1/integrate", access.clone())
        .await;
    assert_eq!(st, StatusCode::OK, "{body}");
    let merged = body["integrated"]["commit"].as_str().unwrap().to_owned();
    rig.confirmed.store(true, Ordering::SeqCst);

    // The store takes no more writes: the push goes out in the step, the record cannot be saved after it.
    rig.quota.store(1, Ordering::SeqCst);
    let (st, body) = rig.call(post.clone(), "/t1/send", access.clone()).await;
    assert_eq!(
        (st, body["code"].as_str()),
        (StatusCode::BAD_GATEWAY, Some("sent_unrecorded")),
        "{body}"
    );
    assert_eq!(rig.world.remote_main(), merged, "the work is on the remote");
    assert!(
        rig.told
            .lock()
            .unwrap()
            .iter()
            .all(|t| t.get("sent").is_none()),
        "nothing was told"
    );

    // The store takes writes again: the repeat finds it on the remote, records it once and tells it.
    rig.quota.store(DEFAULT_QUOTA_BYTES, Ordering::SeqCst);
    let refs = sh(&rig.world.remote, &["for-each-ref"]);
    let (st, body) = rig.call(post.clone(), "/t1/send", access.clone()).await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!(body["outcome"], "sent");
    assert_eq!(body["sent"]["commit"], merged.as_str());
    assert_eq!(sh(&rig.world.remote, &["for-each-ref"]), refs);
    let told: Vec<Value> = rig
        .told
        .lock()
        .unwrap()
        .iter()
        .filter(|t| t.get("sent").is_some())
        .cloned()
        .collect();
    assert_eq!(told.len(), 1, "{told:?}");
}
