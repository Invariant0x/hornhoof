//! F07: the merge is made inside the step and the record is saved after it. When the save fails (disk, quota)
//! the work is in the mirror but not in the record: the answer says so (`integrated_unrecorded`, 502), and the
//! repeat finds the merge of that head in the base, records it and tells it, making no second merge. A head that
//! came into the base by another way has no merge of its own to find: that stays `already_integrated`.
use super::*;
use std::sync::atomic::Ordering;

async fn post(rig: &Rig, uri: &str) -> (StatusCode, Value) {
    rig.call(Method::POST, uri, Some(access(true, false))).await
}

fn mirror(rig: &Rig) -> std::path::PathBuf {
    rig.world.place.root().join("mirrors/dept-1/shop.git")
}

fn merges(rig: &Rig) -> String {
    sh(
        &mirror(rig),
        &["rev-list", "--count", "--merges", "refs/heads/main"],
    )
}

/// A task with its work handed in, checked and reviewed valid: ready for integrate.
async fn ready(rig: &Rig) -> String {
    assert_eq!(post(rig, "/t1/prepare").await.0, StatusCode::CREATED);
    commit(
        &rig.world.place.root().join("copies/t1"),
        "a.txt",
        "a\n",
        "Work",
    );
    let head = hand_in(&rig.world, &rig.world.target("t1"));
    assert_eq!(post(rig, "/t1/check").await.0, StatusCode::OK);
    *rig.review.lock().unwrap() = json!({ "outcome": "valid", "reviewerId": "r", "commit": head });
    head
}

#[tokio::test]
async fn a_merge_that_could_not_be_recorded_is_found_again_and_recorded_without_a_second_merge() {
    let rig = Rig::new("unrecorded-merge");
    let rule = rule_for_test();
    *rig.rules.lock().unwrap() = Some(rule.clone());
    let head = ready(&rig).await;
    rig.quota.store(1, Ordering::SeqCst);
    let (st, body) = post(&rig, "/t1/integrate").await;
    assert_eq!(
        (st, body["code"].as_str()),
        (StatusCode::BAD_GATEWAY, Some("integrated_unrecorded")),
        "{body}"
    );
    assert_eq!(merges(&rig), "1", "the merge is in the mirror");
    let merged = sh(&mirror(&rig), &["rev-parse", "refs/heads/main"]);
    assert!(rig.told.lock().unwrap().is_empty(), "nothing was told");

    // The store takes writes again: the same merge is found, recorded and told; there is no second one.
    rig.quota.store(DEFAULT_QUOTA_BYTES, Ordering::SeqCst);
    let (st, body) = post(&rig, "/t1/integrate").await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!(body["outcome"], "integrated");
    assert_eq!(body["integrated"]["commit"], merged.as_str());
    assert_eq!(merges(&rig), "1");
    assert_eq!(sh(&mirror(&rig), &["rev-parse", "refs/heads/main"]), merged);
    let said = rig.told.lock().unwrap().clone();
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(said[0]["commit"], merged.as_str());
    assert_eq!(said[0]["head"], head.as_str());
    assert_eq!(said[0]["round"], 1);
    let parent = |n: u8| sh(&mirror(&rig), &["rev-parse", &format!("{merged}^{n}")]);
    assert_eq!(said[0]["baseHead"], parent(1).as_str());
    assert_eq!(said[0]["head"], parent(2).as_str());
    let (_, listed) = rig.call(Method::GET, "/", Some(access(true, false))).await;
    assert_eq!(listed["copies"][0]["merged"]["head"], head.as_str());
    assert_eq!(listed["copies"][0]["rule"]["timeout"], rule.timeout);
    // And now a repeat is the plain unchanged one.
    let (st, body) = post(&rig, "/t1/integrate").await;
    assert_eq!(
        (st, body["outcome"].as_str()),
        (StatusCode::OK, Some("unchanged")),
        "{body}"
    );
    assert_eq!(merges(&rig), "1");
}

fn rule_for_test() -> CheckRule {
    CheckRule {
        image: format!("sha256:{}", "ab".repeat(32)),
        argv: vec!["sh".into(), "run-tests.sh".into()],
        timeout: 120,
    }
}

#[tokio::test]
async fn a_head_that_came_into_the_base_by_another_way_stays_already_integrated() {
    let rig = Rig::new("unrecorded-other-way");
    let head = ready(&rig).await;
    // The base is moved to the head itself (a fast-forward by someone else): no merge of this head exists.
    sh(&mirror(&rig), &["update-ref", "refs/heads/main", &head]);
    let (st, body) = post(&rig, "/t1/integrate").await;
    assert_eq!(
        (st, body["code"].as_str()),
        (StatusCode::CONFLICT, Some("already_integrated")),
        "{body}"
    );
    assert!(rig.told.lock().unwrap().is_empty());
    assert_eq!(merges(&rig), "0");
}

#[tokio::test]
async fn a_merge_of_the_head_that_is_not_ours_is_not_recorded_without_our_check_of_that_head() {
    let rig = Rig::new("unrecorded-foreign-merge");
    let head = ready(&rig).await;
    // Somebody else merged this very branch into the base (it came in with the remote's work): a merge whose
    // second parent is the head, which nothing of ours checked.
    let base = sh(&mirror(&rig), &["rev-parse", "refs/heads/main"]);
    let foreign = sh(
        &mirror(&rig),
        &[
            "commit-tree",
            &format!("{head}^{{tree}}"),
            "-p",
            &base,
            "-p",
            &head,
            "-m",
            "Merged by somebody else",
        ],
    );
    sh(&mirror(&rig), &["update-ref", "refs/heads/main", &foreign]);
    // Our check of the head is gone (the record keeps none): the head's merge is not ours to take over.
    let store = Store::new(rig.world.dir.join("data"), DEFAULT_QUOTA_BYTES)
        .for_slice(SLICE_ID)
        .unwrap();
    let mut data = load(&store).ok().unwrap();
    data.copies.get_mut("t1").unwrap().check = None;
    save(&store, &mut data).ok().unwrap();

    let (st, body) = post(&rig, "/t1/integrate").await;
    assert_eq!(
        (st, body["code"].as_str()),
        (StatusCode::CONFLICT, Some("check_required")),
        "{body}"
    );
    assert!(rig.told.lock().unwrap().is_empty());
    let (_, listed) = rig.call(Method::GET, "/", Some(access(true, false))).await;
    assert!(listed["copies"][0]["integrated"].is_null(), "{listed}");
    assert_eq!(
        sh(&mirror(&rig), &["rev-parse", "refs/heads/main"]),
        foreign
    );
}
