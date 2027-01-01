//! F69: `accept_kept` takes the bundle of a slot only forward. A bundle that comes late never takes newer work out of
//! the task's branch, one whose commit the branch already holds moves nothing, each is looked into, and the slot goes
//! whatever the end. `accept_work` (F91), which hands in through the same `accept`, is not changed by this.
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

/// Machines accepts the bundle in the slot of session `n` at `commit`, for the task's executor; the slot goes.
fn take(d: &Desk, n: u8, commit: &str) -> Result<Value, OperationError> {
    let input =
        json!({ "taskId": "t1", "sessionId": hex32(n), "commit": commit, "agentId": "mira" });
    let taken = d.accept_kept(&machines(), &ready_turn(), input);
    assert!(!slot_of(d, n).exists(), "{taken:?}: the slot stays");
    taken
}

fn slot_of(d: &Desk, n: u8) -> std::path::PathBuf {
    d.w.place.root().join("incoming/t1").join(hex32(n))
}

/// The next commit of the sessions' own line (it begins on the base), in the slot of session `n`: its head and the
/// bytes of its bundle.
fn send_work(d: &Desk, n: u8) -> (String, Vec<u8>) {
    let bytes = d.work_bundle(n);
    let head = sh(&d.w.dir.join("session-work"), &["rev-parse", "HEAD"]);
    d.slot(&hex32(n), &bytes).unwrap();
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
    let (late, bytes) = send_work(&d, 1);
    let (refs, objects_before) = (refs_of(&mirror(&d)), objects(&d));
    // The same work sent again finds everything as it was, and is told the same.
    for call in ["first", "again"] {
        d.slot(&hex32(1), &bytes).unwrap();
        assert_eq!(take(&d, 1, &late), refused("branch_moved"), "{call}");
        assert_eq!(branch(&d), newer, "{call}");
        assert_eq!(refs_of(&mirror(&d)), refs, "{call}");
        assert_eq!(objects(&d), objects_before, "{call}");
    }
}

/// Work refused turn after turn takes no place on the ship, and is taken when it goes on from the branch at last.
#[test]
fn work_refused_turn_after_turn_does_not_stand_in_the_way_of_the_next() {
    let d = desk("late-turns");
    let newer = handed_in(&d, "a.txt");
    for n in 1..=5 {
        let (late, _) = send_work(&d, n);
        assert_eq!(take(&d, n, &late), refused("branch_moved"), "{n}");
    }
    let work = d.w.dir.join("session-work");
    let from = mirror(&d);
    sh(&work, &["fetch", "-q", from.to_str().unwrap(), "task-t1"]);
    sh(&work, &["reset", "-q", "--hard", &newer]);
    let (next, _) = send_work(&d, 6);
    assert_eq!(take(&d, 6, &next).unwrap()["outcome"], "taken");
    assert_eq!(branch(&d), next);
}

#[test]
fn the_same_work_sent_again_is_unchanged() {
    let d = desk("late-again");
    let (head, bytes) = send_work(&d, 1);
    assert_eq!(take(&d, 1, &head).unwrap()["outcome"], "taken");
    d.slot(&hex32(2), &bytes).unwrap();
    let objects_before = objects(&d);
    assert_eq!(
        take(&d, 2, &head),
        Ok(json!({ "outcome": "unchanged", "commit": head }))
    );
    assert_eq!(branch(&d), head);
    assert_eq!(objects(&d), objects_before);
}

#[test]
fn an_older_bundle_whose_commit_the_branch_holds_is_unchanged_and_the_head_stays() {
    let d = desk("late-older");
    let (older, bytes) = send_work(&d, 1);
    let (newer, _) = send_work(&d, 2);
    assert_eq!(take(&d, 2, &newer).unwrap()["outcome"], "taken");
    assert_eq!(
        take(&d, 1, &older),
        Ok(json!({ "outcome": "unchanged", "commit": older }))
    );
    assert_eq!(branch(&d), newer);

    // The same when the base has moved on since: nothing is to be taken, so the base is not asked about.
    d.slot(&hex32(3), &bytes).unwrap();
    base_moves_on(&d);
    assert_eq!(
        take(&d, 3, &older),
        Ok(json!({ "outcome": "unchanged", "commit": older }))
    );
    assert_eq!(branch(&d), newer);
}

#[test]
fn work_that_goes_on_from_the_branch_is_taken() {
    let d = desk("late-goes-on");
    let (first, _) = send_work(&d, 1);
    let (next, _) = send_work(&d, 2);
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
fn the_branchs_head_named_over_a_bundle_of_other_work_is_wrong_commit() {
    let d = desk("late-named-head");
    let head = handed_in(&d, "a.txt");
    send_work(&d, 1);
    assert_eq!(take(&d, 1, &head), refused("wrong_commit"));
    assert_eq!(branch(&d), head);
}

#[test]
fn a_branch_that_moves_while_the_bundle_is_looked_at_is_branch_moved_and_the_new_head_stays() {
    let d = desk("late-moves");
    let (late, _) = send_work(&d, 1);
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
fn the_contract_names_branch_moved_for_both_ways_of_taking_work() {
    let rules: Value = serde_json::from_str(include_str!("../contract/operations.json")).unwrap();
    let names = |op: &str| rules[op]["refusals"].to_string().contains("branch_moved");
    assert!(names("accept_kept"));
    assert!(names("accept_work"));
}

// ── The base moves on while a session works (Liza): `accept_kept` checks from the commit the work shares with
// it, but only for a bundle that goes on from the branch's head ─────────────────────────────────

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
fn work_begun_before_another_task_went_into_the_base_is_taken_turn_after_turn() {
    let d = desk("base-two-turns");
    let (first, _) = send_work(&d, 1);
    base_moves_on(&d);
    let refs = other_refs(&d);

    assert_eq!(
        take(&d, 1, &first),
        Ok(json!({ "outcome": "taken", "commit": first }))
    );
    // The branch is at the commit of the work itself: nothing is merged on the way.
    assert_eq!(branch(&d), first);
    assert_eq!(other_refs(&d), refs);
    let (next, _) = send_work(&d, 2);
    assert_eq!(take(&d, 2, &next).unwrap()["outcome"], "taken");
    assert_eq!(branch(&d), next);
    assert_eq!(other_refs(&d), refs);
}

#[test]
fn work_that_parts_from_the_branch_is_branch_moved_on_a_moved_base_too() {
    let d = desk("base-parts");
    let newer = handed_in(&d, "a.txt");
    let (late, _) = send_work(&d, 1);
    base_moves_on(&d);
    assert_eq!(take(&d, 1, &late), refused("branch_moved"));
    assert_eq!(branch(&d), newer);
}

/// `accept_kept` itself asks for a branch with a head first, so this is asked of the place.
#[test]
fn with_no_head_of_the_branch_work_on_an_earlier_base_is_taken() {
    let d = desk("base-no-branch");
    let (head, _) = send_work(&d, 1);
    base_moves_on(&d);
    sh(&mirror(&d), &["update-ref", "-d", BRANCH]);
    let slot = d.w.place.slot("t1", &hex32(1)).unwrap();
    assert!(d.w.place.accept_kept_from(&slot, &d.t, &head).is_ok());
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

/// What a disconnected computer left is never turned away for its task's sake: beside, not over.
#[test]
fn left_work_the_branch_does_not_take_gets_a_branch_of_its_own() {
    let d = desk("late-left");
    let newer = handed_in(&d, "a.txt");
    let (late, _) = send_work(&d, 1);
    let input = json!({ "taskId": "t1", "sessionId": hex32(1), "commit": late, "agentId": "mira", "left": true });
    let answer = d.accept_kept(&machines(), &ready_turn(), input).unwrap();
    assert_eq!(answer["outcome"], "aside", "{answer}");
    assert_eq!(branch(&d), newer);
    let aside = format!("refs/heads/left-task-t1-{}", &late[..8]);
    assert_eq!(d.w.mirror_ref(&aside), late);
    assert!(!slot_of(&d, 1).exists());
}

/// Work of no recorded agent never moves the task's branch, though it would go forward.
#[test]
fn left_work_of_no_agent_gets_a_branch_of_its_own() {
    let d = desk("late-nobody");
    let (late, _) = send_work(&d, 1);
    let branches = || {
        let refs = refs_of(&mirror(&d));
        refs.lines()
            .filter(|r| r.starts_with("refs/heads/"))
            .count()
    };
    let before = branches();
    let input = json!({ "taskId": "t1", "sessionId": hex32(1), "commit": late, "agentId": "", "left": true });
    let answer = d.accept_kept(&machines(), &ready_turn(), input).unwrap();
    assert_eq!(answer["outcome"], "aside", "{answer}");
    assert_eq!(
        d.w.mirror_ref(&format!("refs/heads/left-task-t1-{}", &late[..8])),
        late
    );
    assert_eq!(branches(), before + 1);
}

/// The copy on the ship stands where it was made while a connected computer handed work in: a turn there with
/// nothing new takes nothing back.
#[test]
fn a_copy_behind_the_branch_takes_none_of_anothers_work_back() {
    let d = desk("behind");
    let start = branch(&d);
    let (theirs, _) = send_work(&d, 1);
    assert_eq!(take(&d, 1, &theirs).unwrap()["outcome"], "taken");
    let copy = d.w.place.root().join("copies/t1");
    let outbox = open_outbox_in(&d.store, &d.w.place, &ready_turn(), &mira(), "t1").unwrap();
    bundle_of(&copy, &outbox.path().join("task-t1.bundle"), &["task-t1"]);
    let answer = d.accept(&mira(), work_turn(&start)).unwrap();
    assert_eq!(answer["outcome"], "unchanged", "{answer}");
    assert_eq!(branch(&d), theirs);
}

/// The task was given to another meanwhile, and the repository has an address: the work is there to be seen.
#[test]
fn left_work_of_a_task_given_to_another_is_in_the_repository() {
    let d = desk("late-given");
    let (late, _) = send_work(&d, 1);
    let input = json!({ "taskId": "t1", "sessionId": hex32(1), "commit": late, "agentId": "nobody-of-it", "left": true });
    let answer = d.accept_kept(&machines(), &ready_turn(), input).unwrap();
    assert_eq!(answer["outcome"], "aside", "{answer}");
    let aside = format!("left-task-t1-{}", &late[..8]);
    assert_eq!(sh(&d.w.remote, &["rev-parse", &aside]), late);
}

/// A merge into the base of the ship's own repository that the ship had no place for is kept beside too.
#[test]
fn left_work_brings_the_base_it_merged() {
    let w = World::new("late-base");
    let own = Target {
        url: String::new(),
        folder: "own".into(),
        ..w.target("t1")
    };
    w.place.prepare(&own).unwrap();
    let mirror = w.place.root().join("mirrors/dept-1/own.git");
    sh(
        &w.dir,
        &["clone", "-q", mirror.to_str().unwrap(), "computer"],
    );
    let computer = w.dir.join("computer");
    sh(&computer, &["checkout", "-q", "-b", "task-t1"]);
    let work = commit(&computer, "work.txt", "work\n", "work");
    sh(&computer, &["checkout", "-q", "main"]);
    let merged = commit(&computer, "merged.txt", "merged\n", "merged");
    let slot = w.dir.join("slot");
    std::fs::create_dir(&slot).unwrap();
    bundle_of(
        &computer,
        &slot.join("task-t1.bundle"),
        &["task-t1", "main"],
    );

    // The ship's base goes its own way meanwhile.
    sh(&w.dir, &["clone", "-q", mirror.to_str().unwrap(), "ship"]);
    let ship = w.dir.join("ship");
    commit(&ship, "ship.txt", "ship\n", "ship");
    sh(&ship, &["push", "-q", "origin", "main"]);

    let slot = w.scene.sub("slot").unwrap();
    w.place.accept_aside(&slot, &own, &work).unwrap();
    let aside = format!("left-main-{}", &merged[..8]);
    assert_eq!(sh(&mirror, &["rev-parse", &aside]), merged);
}

/// What there is no room for is not unpacked beside either.
#[test]
fn left_work_that_does_not_fit_is_not_taken_at_all() {
    let d = desk("late-no-room");
    let (late, _) = send_work(&d, 1);
    // A sparse file: three times its size is more than any disk has free.
    std::fs::File::options()
        .write(true)
        .open(slot_of(&d, 1).join("task-t1.bundle"))
        .and_then(|file| file.set_len(1 << 43))
        .unwrap();
    let input = json!({ "taskId": "t1", "sessionId": hex32(1), "commit": late, "agentId": "mira", "left": true });
    let answer = d.accept_kept(&machines(), &ready_turn(), input);
    assert_eq!(answer, Err(OperationError::Invalid("no_room")));
}

/// When the task's branch refuses before checking space (another agent, or none), a left bundle that does
/// not fit is still `no_room`: no aside branch is made and the slot goes.
#[test]
fn left_work_of_another_or_no_agent_that_does_not_fit_is_no_room() {
    let d = desk("late-no-room-aside");
    for (n, agent) in [(1, "nobody-of-it"), (2, "")] {
        let (late, _) = send_work(&d, n);
        std::fs::File::options()
            .write(true)
            .open(slot_of(&d, n).join("task-t1.bundle"))
            .and_then(|file| file.set_len(1 << 43))
            .unwrap();
        let input = json!({
            "taskId": "t1",
            "sessionId": hex32(n),
            "commit": late,
            "agentId": agent,
            "left": true
        });
        let answer = d.accept_kept(&machines(), &ready_turn(), input);
        assert_eq!(answer, Err(OperationError::Invalid("no_room")), "{agent}");
        assert!(
            !refs_of(&mirror(&d)).contains("refs/heads/left-task-t1-"),
            "{agent}: an aside branch was made"
        );
        assert!(!slot_of(&d, n).exists(), "{agent}: the slot stays");
    }
}
