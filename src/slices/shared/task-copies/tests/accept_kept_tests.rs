//! F69: `accept_kept` takes a kept bundle only forward. A bundle that comes late never takes newer work out of the
//! task's branch, one whose commit the branch already holds moves nothing, and none is removed without having been
//! looked into. `accept_work` (F91), which hands in through the same `accept`, is not changed by this.
use super::super::copies::Check;
use super::*;

const BRANCH: &str = "refs/heads/task-t1";

fn mira() -> Principal {
    app_platform::documents::crew_principal("mira", "Mira")
}

fn mirror(d: &Desk) -> std::path::PathBuf {
    d.w.place.root().join("mirrors/dept-1/shop.git")
}

fn branch(d: &Desk) -> String {
    d.w.mirror_ref(BRANCH)
}

/// Every file of the mirror's objects, by name.
fn objects(d: &Desk) -> Vec<std::path::PathBuf> {
    let mut found = files_under(&mirror(d).join("objects"));
    found.sort();
    found
}

/// The owner accepts the bundle kept as session `n` at `commit`, for the task's executor.
fn take(d: &Desk, n: u8, commit: &str) -> Result<Value, OperationError> {
    let input =
        json!({ "taskId": "t1", "sessionId": hex32(n), "commit": commit, "agentId": "mira" });
    d.accept_kept(&owner(), &ready_turn(), input)
}

/// The next commit of the sessions' own line (it begins on the base), kept as the work of session `n`: its head and
/// the bytes of its bundle.
fn keep_work(d: &Desk, n: u8) -> (String, Vec<u8>) {
    let bytes = d.work_bundle(n);
    let head = sh(&d.w.dir.join("session-work"), &["rev-parse", "HEAD"]);
    d.kept(&hex32(n), &bytes);
    (head, bytes)
}

/// The executor hands in work of its copy, which is not of the sessions' line: the head taken.
fn handed_in(d: &Desk, file: &str) -> String {
    let head = d.bundle_work(&mira(), file);
    let answer = d.accept(&mira(), work_turn(&head)).unwrap();
    assert_eq!(answer["outcome"], "taken", "{answer}");
    head
}

/// Another task goes into the base, and the mirror takes it.
fn base_moves_on(d: &Desk) {
    commit(&d.w.other, "later.txt", "later\n", "Another task, merged");
    sh(&d.w.other, &["push", "-q", "origin", "main"]);
    d.w.place.prepare(&d.w.target("t2")).unwrap();
    assert_eq!(d.w.mirror_ref("refs/heads/main"), d.w.remote_main());
}

fn refused(code: &'static str) -> Result<Value, OperationError> {
    Err(OperationError::Invalid(code))
}

#[test]
fn a_late_bundle_that_parts_from_the_branch_is_branch_moved_and_changes_nothing() {
    let d = desk("late-parts");
    let newer = handed_in(&d, "a.txt");
    let (late, bytes) = keep_work(&d, 1);
    let (refs, objects_before) = (refs_of(&mirror(&d)), objects(&d));
    // The repeat of the same call finds everything as it was, and says the same.
    for call in ["first", "again"] {
        assert_eq!(take(&d, 1, &late), refused("branch_moved"), "{call}");
        assert_eq!(branch(&d), newer, "{call}");
        assert_eq!(refs_of(&mirror(&d)), refs, "{call}");
        assert_eq!(objects(&d), objects_before, "{call}");
        assert_eq!(
            std::fs::read(d.kept_file(&hex32(1))).unwrap(),
            bytes,
            "{call}"
        );
    }
}

#[test]
fn the_same_work_kept_again_is_unchanged_and_its_bundle_goes() {
    let d = desk("late-again");
    let (head, bytes) = keep_work(&d, 1);
    assert_eq!(take(&d, 1, &head).unwrap()["outcome"], "taken");
    d.kept(&hex32(2), &bytes);
    let objects_before = objects(&d);
    assert_eq!(
        take(&d, 2, &head),
        Ok(json!({ "outcome": "unchanged", "commit": head }))
    );
    assert_eq!(branch(&d), head);
    assert_eq!(objects(&d), objects_before);
    assert!(!d.kept_file(&hex32(2)).exists());
}

#[test]
fn an_older_bundle_whose_commit_the_branch_holds_is_unchanged_and_the_head_stays() {
    let d = desk("late-older");
    let (older, bytes) = keep_work(&d, 1);
    let (newer, _) = keep_work(&d, 2);
    assert_eq!(take(&d, 2, &newer).unwrap()["outcome"], "taken");
    assert_eq!(
        take(&d, 1, &older),
        Ok(json!({ "outcome": "unchanged", "commit": older }))
    );
    assert_eq!(branch(&d), newer);
    assert!(!d.kept_file(&hex32(1)).exists());

    // The same when the base has moved on since: nothing is to be taken, so the base is not asked about.
    d.kept(&hex32(3), &bytes);
    base_moves_on(&d);
    assert_eq!(
        take(&d, 3, &older),
        Ok(json!({ "outcome": "unchanged", "commit": older }))
    );
    assert_eq!(branch(&d), newer);
    assert!(!d.kept_file(&hex32(3)).exists());
}

#[test]
fn work_that_goes_on_from_the_branch_is_taken() {
    let d = desk("late-goes-on");
    let (first, _) = keep_work(&d, 1);
    let (next, _) = keep_work(&d, 2);
    assert_eq!(take(&d, 1, &first).unwrap()["outcome"], "taken");
    assert_eq!(branch(&d), first);
    assert_eq!(
        take(&d, 2, &next),
        Ok(json!({ "outcome": "taken", "commit": next }))
    );
    assert_eq!(branch(&d), next);
    // It goes on to the repository by the same way as a hand-in.
    assert_eq!(sh(&d.w.remote, &["rev-parse", "task-t1"]), next);
}

/// A machine that names the head the branch already has, over a bundle that holds other work, would lose that work if
/// the bundle went unread.
#[test]
fn the_branchs_head_named_over_a_bundle_of_other_work_is_wrong_commit_and_the_bundle_stays() {
    let d = desk("late-named-head");
    let head = handed_in(&d, "a.txt");
    let (_, bytes) = keep_work(&d, 1);
    assert_eq!(take(&d, 1, &head), refused("wrong_commit"));
    assert_eq!(branch(&d), head);
    assert_eq!(std::fs::read(d.kept_file(&hex32(1))).unwrap(), bytes);
}

#[test]
fn a_branch_that_moves_while_the_bundle_is_looked_at_is_branch_moved_and_the_new_head_stays() {
    let d = desk("late-moves");
    let (late, bytes) = keep_work(&d, 1);
    let mirror = mirror(&d);
    let head = branch(&d);
    let tree = format!("{head}^{{tree}}");
    let newer = sh(&mirror, &["commit-tree", &tree, "-p", &head, "-m", "Newer"]);
    let (at, to) = (mirror.clone(), newer.clone());
    d.w.place.at_seam("before_branch_move", move || {
        sh(&at, &["update-ref", BRANCH, &to]);
    });
    assert_eq!(take(&d, 1, &late), refused("branch_moved"));
    assert_eq!(branch(&d), newer);
    assert_eq!(std::fs::read(d.kept_file(&hex32(1))).unwrap(), bytes);
}

#[test]
fn accept_work_still_takes_rewritten_work() {
    let d = desk("late-rewritten");
    let first = handed_in(&d, "a.txt");
    let copy = d.w.place.root().join("copies/t1");
    sh(&copy, &["checkout", "-q", "-B", "task-t1", "HEAD~1"]);
    let rewritten = handed_in(&d, "b.txt");
    assert_ne!(rewritten, first);
    assert_eq!(branch(&d), rewritten);
}

#[test]
fn the_contract_names_branch_moved_for_accept_kept_and_not_for_accept_work() {
    let rules: Value = serde_json::from_str(include_str!("../contract/operations.json")).unwrap();
    let names = |op: &str| rules[op]["refusals"].to_string().contains("branch_moved");
    assert!(names("accept_kept"));
    assert!(!names("accept_work"));
}

// ── The base moves on while a session works (Liza): `accept_kept` checks from the commit the work shares with
// it, as keep does, but only for a bundle that goes on from the branch's head ─────────────────────────────────

/// A task of the same repository with its copy prepared, ready for [`integrated`].
fn prepared(d: &Desk, id: &str) -> Target {
    let other = d.w.target(id);
    d.w.place.prepare(&other).unwrap();
    other
}

/// The other task writes `file` and hands it in, on the base of now; its check, which its integration needs.
fn done(d: &Desk, other: &Target, file: &str) -> Check {
    let copy = d.w.place.root().join("copies").join(&other.task_id);
    commit(&copy, file, "of another task\n", "Another task");
    hand_in(&d.w, other);
    d.w.place.check(other).unwrap()
}

/// The other task goes into the base of the mirror: the new head of the base.
fn integrated(d: &Desk, other: &Target, check: &Check) -> String {
    d.w.place.integrate(other, Some(check)).unwrap()
}

/// Every ref of the mirror but the task's branch.
fn other_refs(d: &Desk) -> Vec<String> {
    refs_of(&mirror(d))
        .lines()
        // The branch itself, and the record of it having gone on to the repository.
        .filter(|line| !line.starts_with(&format!("{BRANCH} ")))
        .filter(|line| !line.starts_with("refs/remotes/origin/task-t1 "))
        .map(str::to_owned)
        .collect()
}

#[test]
fn work_begun_before_another_task_went_into_the_base_is_taken_turn_after_turn_and_integrates() {
    let d = desk("base-two-turns");
    let other = prepared(&d, "t2");
    let (first, _) = keep_work(&d, 1);
    let base = integrated(&d, &other, &done(&d, &other, "other.txt"));
    let refs = other_refs(&d);

    assert_eq!(
        take(&d, 1, &first),
        Ok(json!({ "outcome": "taken", "commit": first }))
    );
    // The branch is at the commit of the work itself: nothing is merged on the way.
    assert_eq!(branch(&d), first);
    assert_eq!(other_refs(&d), refs);
    let (next, _) = keep_work(&d, 2);
    assert_eq!(take(&d, 2, &next).unwrap()["outcome"], "taken");
    assert_eq!(branch(&d), next);
    assert_eq!(other_refs(&d), refs);

    let check = d.w.place.check(&d.t).unwrap();
    assert!(check.passed);
    let merged = d.w.place.integrate(&d.t, Some(&check)).unwrap();
    assert_ne!(merged, base);
    assert_eq!(d.w.mirror_ref("refs/heads/main"), merged);
    for file in ["other.txt", "w1.txt", "w2.txt"] {
        sh(
            &mirror(&d),
            &["cat-file", "-e", &format!("{merged}:{file}")],
        );
    }
}

#[test]
fn work_that_conflicts_with_the_base_is_taken_and_integration_refuses_conflict() {
    let d = desk("base-conflict");
    let (second, third) = (prepared(&d, "t2"), prepared(&d, "t3"));
    // The session writes `w1.txt`, and so does the third task.
    let (head, _) = keep_work(&d, 1);
    let (of_second, of_third) = (done(&d, &second, "other.txt"), done(&d, &third, "w1.txt"));
    integrated(&d, &second, &of_second);
    assert_eq!(take(&d, 1, &head).unwrap()["outcome"], "taken");
    let check = d.w.place.check(&d.t).unwrap();
    assert!(check.passed);
    // The third task goes in before this one is integrated.
    let base = integrated(&d, &third, &of_third);
    let refused = d.w.place.integrate(&d.t, Some(&check)).unwrap_err();
    assert_eq!(refused.code, "conflict");
    assert_eq!(refused.files, ["w1.txt"]);
    assert_eq!(d.w.mirror_ref("refs/heads/main"), base);
    assert_eq!(branch(&d), head);
}

#[test]
fn work_that_parts_from_the_branch_is_branch_moved_on_a_moved_base_too() {
    let d = desk("base-parts");
    let newer = handed_in(&d, "a.txt");
    let (late, bytes) = keep_work(&d, 1);
    base_moves_on(&d);
    assert_eq!(take(&d, 1, &late), refused("branch_moved"));
    assert_eq!(branch(&d), newer);
    assert_eq!(std::fs::read(d.kept_file(&hex32(1))).unwrap(), bytes);
}

/// `accept_kept` itself asks for a branch with a head first, so this is asked of the place.
#[test]
fn with_no_head_of_the_branch_work_on_an_earlier_base_is_taken() {
    let d = desk("base-no-branch");
    let (head, _) = keep_work(&d, 1);
    base_moves_on(&d);
    sh(&mirror(&d), &["update-ref", "-d", BRANCH]);
    let kept = d.w.place.kept("t1", &hex32(1)).unwrap();
    assert!(d.w.place.accept_kept_from(&kept, &d.t, &head).is_ok());
    assert_eq!(branch(&d), head);
}

/// The bundle goes on from the branch's head, and that head shares no commit with the base.
#[test]
fn work_that_shares_no_commit_with_the_base_is_not_on_base() {
    let d = desk("base-nothing-shared");
    let mirror = mirror(&d);
    let tree = format!("{}^{{tree}}", branch(&d));
    let lone = sh(&mirror, &["commit-tree", &tree, "-m", "Of no base"]);
    let next = sh(&mirror, &["commit-tree", &tree, "-p", &lone, "-m", "On it"]);
    let outbox = d.w.scene.sub_create("lone", 0o700).unwrap();
    sh(&mirror, &["update-ref", BRANCH, &next]);
    bundle_of(&mirror, &outbox.path().join("task-t1.bundle"), &["task-t1"]);
    sh(&mirror, &["update-ref", BRANCH, &lone]);
    let taken = d.w.place.accept_kept_from(&outbox, &d.t, &next);
    assert_eq!(taken.map_err(|r| r.code), Err("not_on_base"));
    assert_eq!(branch(&d), lone);
}
