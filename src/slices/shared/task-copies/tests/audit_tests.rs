//! Deep audit 2.2–2.4, 2.9, 3.2: what must not stop, spoil or outlive other people's work.

use super::*;

#[test]
fn no_step_is_held_while_the_repository_answers() {
    let w = World::new("d-audit-fetch");
    let t = w.target("t1");
    let data_dir = w.dir.join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    let store = Store::new(data_dir, DEFAULT_QUOTA_BYTES)
        .for_slice(SLICE_ID)
        .unwrap();
    let free = std::rc::Rc::new(std::cell::Cell::new(None));
    let (seen, place) = (free.clone(), w.place.clone());
    w.place.at_seam("before_fetch", move || {
        // Another task's step, on a thread of its own: it must not have to wait.
        let (took, taken) = std::sync::mpsc::channel();
        std::thread::spawn(move || took.send(place.step_lock().map(drop).is_ok()));
        seen.set(Some(
            taken.recv_timeout(std::time::Duration::from_secs(5)) == Ok(true),
        ));
    });
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let given = t.clone();
    let resolve = move |_: &Principal, _: &str| Ok(given.clone());
    prepare_for(&store, &w.place, &resolve, &ready_turn(), &mira, "t1", 1).unwrap();
    assert_eq!(free.get(), Some(true));
}

/// A git that does not end is ended with what it started: the helper holds the output open.
#[test]
fn a_stopped_run_takes_its_children_with_it() {
    let mut command = std::process::Command::new("/bin/sh");
    command
        .args(["-c", "sleep 30 & wait"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let started = std::time::Instant::now();
    let run = super::super::git::finish(command, std::time::Duration::from_millis(300));
    assert!(run.is_err());
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
}

/// A config that could not be read is no change of it: refused for now, no note, and on once it reads.
#[test]
fn a_failure_to_read_the_config_leaves_no_alarm() {
    use std::os::unix::fs::PermissionsExt;
    let d = desk("d-audit-unread");
    let mirror = d.w.place.root().join("mirrors/dept-1/shop.git");
    let config = mirror.join("config");
    let mode = |bits| {
        std::fs::set_permissions(&config, std::fs::Permissions::from_mode(bits)).unwrap();
    };
    mode(0o000);
    let step = d.w.place.step_lock().unwrap();
    let refused = d.w.place.status(&d.t).err().map(|r| r.code);
    drop(step);
    mode(0o600);
    assert_eq!(refused, Some("storage"));
    assert!(d.w.place.status(&d.t).is_ok(), "a passing failure stayed");
}

/// A copy that could not be looked at is not "no copy": the caller asks again and keeps its line.
#[test]
fn a_failed_look_at_the_copy_is_not_no_copy() {
    use std::os::unix::fs::PermissionsExt;
    let d = desk("d-audit-look");
    let config = d.w.place.root().join("mirrors/dept-1/shop.git/config");
    let mode = |bits| {
        std::fs::set_permissions(&config, std::fs::Permissions::from_mode(bits)).unwrap();
    };
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let data = load(&d.store).ok().unwrap();
    mode(0o000);
    let answer = copy_answer(&d.w.place, &data, "t1", &mira, &ready_turn()).map(drop);
    mode(0o600);
    assert_eq!(answer, Err("storage"));
}

/// Git that cannot read the mirror says nothing of its branches: the work in it is not gone.
#[test]
fn a_mirror_git_cannot_read_is_not_an_empty_one() {
    let d = desk("d-audit-unread");
    let mirror = d.w.place.root().join("mirrors/dept-1/shop.git");
    assert!(d.w.place.status(&d.t).is_ok());
    std::fs::rename(mirror.join("objects"), mirror.join("objects-away")).unwrap();
    let status = d.w.place.status(&d.t).map(|s| s.tip);
    std::fs::rename(mirror.join("objects-away"), mirror.join("objects")).unwrap();
    assert_eq!(status.map_err(|r| r.code), Err("git"));
}

/// A task's exports do not outlive its copy.
#[test]
fn a_removed_copy_takes_its_exports_with_it() {
    let d = desk("d-audit-exports");
    // No work of its own: a copy with unintegrated work is never removed.
    export_bundle_in(
        &d.store,
        &d.w.place,
        &ready_turn(),
        &machines(),
        &json!({ "taskId": "t1", "agentId": "mira", "have": "" }),
    )
    .unwrap();
    let exports = d.w.place.root().join("exports/t1");
    assert!(exports.exists());
    d.remove(5).unwrap();
    assert!(!exports.exists());
}

/// A repository that does not answer at the first use is not "no copy".
#[test]
fn a_copy_that_cannot_be_made_now_is_not_no_copy() {
    let w = World::new("d-audit-first");
    let mut t = w.target("t1");
    t.url = w.dir.join("nowhere.git").to_string_lossy().into_owned();
    let data_dir = w.dir.join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    let store = Store::new(data_dir, DEFAULT_QUOTA_BYTES)
        .for_slice(SLICE_ID)
        .unwrap();
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let resolve = move |_: &Principal, _: &str| Ok(t.clone());
    let answer = path_in(&store, &w.place, &resolve, &ready_turn(), &mira, "t1", 1);
    assert_eq!(
        answer,
        json!({ "outcome": "refused", "reason": "copy_not_found" })
    );
}

/// Why a fetch brought nothing is a code of its own, and nothing of git's words goes with it.
#[test]
fn a_refused_fetch_says_which_of_four_things_is_wrong() {
    let w = World::new("copy-why");
    let mut t = w.target("t1");
    t.base = "no-such-branch".to_owned();
    assert_eq!(
        w.place.fetch(&t).unwrap_err().reason.as_deref(),
        Some("copy_branch")
    );
    for (said, why) in [
        (
            "fatal: Authentication failed for 'https://h/r.git/'",
            "copy_key",
        ),
        (
            "fatal: unable to access 'https://h/r.git/': The requested URL returned error: 403",
            "copy_key",
        ),
        (
            "fatal: could not read Username for 'https://h': terminal prompts disabled",
            "copy_key",
        ),
        (
            "fatal: repository 'https://h/r.git/' not found",
            "copy_not_found",
        ),
        (
            "fatal: unable to access 'https://h/r.git/': Could not resolve host: h",
            "copy_silent",
        ),
    ] {
        assert_eq!(copies::why_not_fetched(said), Some(why), "{said}");
    }
    let full = "fatal: write error: No space left on device";
    assert_eq!(copies::why_not_fetched(full), None);
}
