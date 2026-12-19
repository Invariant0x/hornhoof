use super::*;
use serde_json::json;
use std::sync::{
    Barrier,
    atomic::{AtomicU64, Ordering},
};

struct TestStoreDir {
    dir: PathBuf,
}

impl TestStoreDir {
    fn new(tag: &str) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("hh-p2-runtime-{tag}-{}-{id}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self { dir }
    }

    fn store(&self) -> Store {
        Store::new(self.dir.clone(), 16 * 1024 * 1024)
    }

    fn store_with_quota(&self, quota_bytes: u64) -> Store {
        Store::new(self.dir.clone(), quota_bytes)
    }

    fn root(&self) -> &std::path::Path {
        &self.dir
    }
}

impl Drop for TestStoreDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn v1() -> SchemaVersion {
    SchemaVersion::new(1, 0).unwrap()
}

fn policy_v1() -> VersionPolicy {
    VersionPolicy::exact(v1())
}

fn make_cmd(
    id: &str,
    session: &str,
    expected_revision: Option<u64>,
    payload: Value,
) -> Command<Value> {
    Command::new(
        CommandId::parse(id).unwrap(),
        SessionId::parse(session).unwrap(),
        FeatureId::parse("workspace/sample").unwrap(),
        v1(),
        "step.apply",
        expected_revision,
        100,
        payload,
    )
    .unwrap()
}

#[test]
fn command_deduplication_survives_retries_and_restart() {
    let dir = TestStoreDir::new("p2-dedup");
    let session = SessionId::parse("sess-dedup").unwrap();
    let rt =
        SessionRuntime::open(dir.store(), session.clone(), policy_v1(), json!({ "n": 0 })).unwrap();

    let cmd = make_cmd("cmd-once", "sess-dedup", Some(0), json!({ "add": 5 }));
    let mut calls = 0u32;
    let first = rt
        .submit(&cmd, |state, _| {
            calls += 1;
            state["n"] = json!(state["n"].as_u64().unwrap() + 5);
            Ok(("step.done".into(), json!({ "n": state["n"] })))
        })
        .unwrap();
    assert!(matches!(first, SubmitOutcome::Applied(_)));
    assert_eq!(calls, 1);

    // Repeating the same CommandId returns the original event without re-running apply.
    let second = rt
        .submit(&cmd, |state, _| {
            calls += 1;
            state["n"] = json!(999);
            Ok(("step.done".into(), json!({})))
        })
        .unwrap();
    assert_eq!(second, SubmitOutcome::Duplicate(first.event().clone()));
    assert_eq!(calls, 1);
    assert_eq!(rt.revision(), 1);
    assert_eq!(rt.events().len(), 1);
    assert!(first.event().to_core_event().is_some());

    // After restart, the same CommandId is still deduplicated and state is intact.
    drop(rt);
    let reopened =
        SessionRuntime::open(dir.store(), session, policy_v1(), json!({ "n": 0 })).unwrap();
    assert_eq!(reopened.revision(), 1);
    assert_eq!(reopened.state_value(), json!({ "n": 5 }));
    let after_restart = reopened
        .submit(&cmd, |_, _| {
            calls += 1;
            Ok(("step.done".into(), json!({})))
        })
        .unwrap();
    assert_eq!(
        after_restart,
        SubmitOutcome::Duplicate(first.event().clone())
    );
    assert_eq!(calls, 1);
}

#[test]
fn two_windows_detect_stale_revision_and_retry_cleanly() {
    let dir = TestStoreDir::new("p2-two-windows");
    let session = SessionId::parse("sess-win").unwrap();
    let rt = SessionRuntime::open(dir.store(), session, policy_v1(), json!({ "log": [] })).unwrap();

    let seen_rev = rt.revision();
    let win_a = make_cmd("cmd-a", "sess-win", Some(seen_rev), json!("A"));
    let win_b = make_cmd("cmd-b", "sess-win", Some(seen_rev), json!("B"));

    let res_a = rt
        .submit(&win_a, |state, _| {
            state["log"].as_array_mut().unwrap().push(json!("A"));
            Ok(("item.added".into(), json!("A")))
        })
        .unwrap();
    assert!(matches!(res_a, SubmitOutcome::Applied(_)));

    // Window B still holds stale revision 0 -> explicit conflict, zero mutation.
    let err_b = rt.submit(&win_b, |state, _| {
        state["log"].as_array_mut().unwrap().push(json!("B"));
        Ok(("item.added".into(), json!("B")))
    });
    assert!(matches!(
        err_b,
        Err(RuntimeError::RevisionConflict {
            expected: 0,
            actual: 1
        })
    ));
    assert_eq!(rt.state_value(), json!({ "log": ["A"] }));

    // Window B refreshes revision and retries with a new command id -> succeeds.
    let win_b_retry = make_cmd("cmd-b-2", "sess-win", Some(rt.revision()), json!("B"));
    let res_b = rt
        .submit(&win_b_retry, |state, _| {
            state["log"].as_array_mut().unwrap().push(json!("B"));
            Ok(("item.added".into(), json!("B")))
        })
        .unwrap();
    assert!(matches!(res_b, SubmitOutcome::Applied(_)));
    assert_eq!(rt.revision(), 2);
    assert_eq!(rt.state_value(), json!({ "log": ["A", "B"] }));
    let seqs: Vec<u64> = rt.events().into_iter().map(|e| e.seq).collect();
    assert_eq!(seqs, vec![1, 2]);
}

#[test]
fn single_writer_per_session_rejects_second_writer_until_released() {
    let dir = TestStoreDir::new("p2-single-writer");
    let s1 = SessionId::parse("sess-1").unwrap();
    let s2 = SessionId::parse("sess-2").unwrap();

    let writer_a = SessionRuntime::open(dir.store(), s1.clone(), policy_v1(), json!({})).unwrap();
    assert!(matches!(
        SessionRuntime::open(dir.store(), s1.clone(), policy_v1(), json!({})),
        Err(RuntimeError::WriterActive(id)) if id == "sess-1"
    ));

    // A different session on the same store is independent and allowed.
    let writer_other = SessionRuntime::open(dir.store(), s2, policy_v1(), json!({})).unwrap();
    assert_eq!(writer_other.session().as_str(), "sess-2");

    drop(writer_a);
    let writer_reopened = SessionRuntime::open(dir.store(), s1, policy_v1(), json!({})).unwrap();
    assert_eq!(writer_reopened.revision(), 0);
}

#[test]
fn last_step_concurrent_race_commits_exactly_one_winner() {
    let dir = TestStoreDir::new("p2-last-step-race");
    let session = SessionId::parse("sess-race").unwrap();
    let rt = SessionRuntime::open(
        dir.store(),
        session,
        policy_v1(),
        json!({ "steps": 0, "done": false }),
    )
    .unwrap();

    let barrier = Arc::new(Barrier::new(2));
    let mut handles = Vec::new();
    for idx in 0..2 {
        let rt = Arc::clone(&rt);
        let barrier = Arc::clone(&barrier);
        handles.push(std::thread::spawn(move || {
            let cmd = make_cmd(&format!("final-{idx}"), "sess-race", Some(0), json!(idx));
            barrier.wait();
            rt.submit(&cmd, |state, _| {
                if state["done"] == json!(true) {
                    return Err("уже завершено".into());
                }
                state["steps"] = json!(state["steps"].as_u64().unwrap() + 1);
                state["done"] = json!(true);
                Ok(("step.final".into(), json!({ "winner": idx })))
            })
        }));
    }

    let outcomes: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    let applied = outcomes
        .iter()
        .filter(|r| matches!(r, Ok(SubmitOutcome::Applied(_))))
        .count();
    let conflicts = outcomes
        .iter()
        .filter(|r| {
            matches!(
                r,
                Err(RuntimeError::RevisionConflict {
                    expected: 0,
                    actual: 1
                })
            )
        })
        .count();
    assert_eq!((applied, conflicts), (1, 1));
    assert_eq!(rt.revision(), 1);
    assert_eq!(rt.events().len(), 1);
    assert_eq!(rt.state_value()["steps"], json!(1));
}

#[test]
fn simulation_clock_pauses_resumes_and_recovers_after_failure() {
    let dir = TestStoreDir::new("p2-clock-recovery");
    let session = SessionId::parse("sess-clock").unwrap();
    let rt = SessionRuntime::open(
        dir.store(),
        session.clone(),
        policy_v1(),
        json!({ "ok": 0 }),
    )
    .unwrap();

    let t1 = rt.tick(250).unwrap();
    assert_eq!((t1.elapsed_ms, t1.tick, t1.paused), (250, 1, false));

    let p = rt.pause().unwrap();
    assert!(p.paused && p.pause_epoch == 1);
    assert!(matches!(rt.tick(100), Err(RuntimeError::Paused)));
    let paused_cmd = make_cmd("cmd-paused", "sess-clock", Some(0), json!({}));
    assert!(matches!(
        rt.submit(&paused_cmd, |_, _| Ok(("x".into(), json!({})))),
        Err(RuntimeError::Paused)
    ));
    assert_eq!(rt.clock().elapsed_ms, 250);

    rt.resume().unwrap();
    let t2 = rt.tick(500).unwrap();
    assert_eq!((t2.elapsed_ms, t2.tick, t2.paused), (750, 2, false));

    // A rejected handler leaves state, revision and journal completely untouched.
    let bad = make_cmd("cmd-reject", "sess-clock", Some(0), json!({}));
    assert!(matches!(
        rt.submit(&bad, |state, _| {
            state["ok"] = json!(42);
            Err("отказ правила".into())
        }),
        Err(RuntimeError::Rejected(_))
    ));
    assert_eq!(rt.state_value(), json!({ "ok": 0 }));
    assert_eq!(rt.revision(), 0);
    assert!(rt.events().is_empty());

    // Quota exhaustion rolls back memory and preserves last committed save on disk.
    drop(rt);
    let tiny = dir.store_with_quota(64);
    let limited = SessionRuntime::open(tiny, session.clone(), policy_v1(), json!({})).unwrap();
    assert_eq!(limited.clock().elapsed_ms, 750);
    let big = make_cmd("cmd-big", "sess-clock", Some(0), json!("x".repeat(512)));
    assert!(matches!(
        limited.submit(&big, |state, _| {
            state["blob"] = json!("x".repeat(512));
            Ok(("big.write".into(), json!("x".repeat(512))))
        }),
        Err(RuntimeError::Storage(_))
    ));
    assert_eq!(limited.revision(), 0);
    assert!(limited.events().is_empty());

    // Reopen with normal quota: last good snapshot (clock 750ms, rev 0) is intact.
    drop(limited);
    let recovered = SessionRuntime::open(dir.store(), session, policy_v1(), json!({})).unwrap();
    assert_eq!(recovered.clock().elapsed_ms, 750);
    assert_eq!(recovered.clock().tick, 2);
    assert_eq!(recovered.revision(), 0);
}

#[test]
fn unknown_version_on_disk_or_command_is_rejected_without_touching_save() {
    let dir = TestStoreDir::new("p2-version-guard");
    let session = SessionId::parse("sess-ver").unwrap();
    let key = "runtime/sessions/sess-ver.json";
    let future_payload = json!({
        "version": "9.0",
        "revision": 7,
        "clock": { "elapsed_ms": 1000, "tick": 4, "paused": false, "pause_epoch": 0 },
        "value": { "kept": true },
        "events": [],
        "dedup": {}
    });
    dir.store().write_json(key, &future_payload).unwrap();
    let before = std::fs::read(dir.root().join(key)).unwrap();

    assert!(matches!(
        SessionRuntime::open(dir.store(), session.clone(), policy_v1(), json!({})),
        Err(RuntimeError::Version(VersionError::UnknownMajor { .. }))
    ));
    let after = std::fs::read(dir.root().join(key)).unwrap();
    assert_eq!(
        before, after,
        "unknown save version must stay untouched on disk"
    );

    // Also reject commands carrying an unsupported schema version.
    let s2 = SessionId::parse("sess-ver-cmd").unwrap();
    let rt = SessionRuntime::open(dir.store(), s2, policy_v1(), json!({ "n": 0 })).unwrap();
    let future_cmd = Command::new(
        CommandId::parse("cmd-v9").unwrap(),
        SessionId::parse("sess-ver-cmd").unwrap(),
        FeatureId::parse("workspace/sample").unwrap(),
        SchemaVersion::new(9, 0).unwrap(),
        "step.apply",
        Some(0),
        0,
        json!({}),
    )
    .unwrap();
    assert!(matches!(
        rt.submit(&future_cmd, |_, _| Ok(("never".into(), json!({})))),
        Err(RuntimeError::Version(VersionError::UnknownMajor { .. }))
    ));
    assert_eq!(rt.revision(), 0);
}

#[test]
fn invalid_event_kind_is_rejected_before_write_and_idempotent_pause_avoids_disk_write() {
    let dir = TestStoreDir::new("p2-event-kind-and-pause-noop");
    let session = SessionId::parse("sess-valid").unwrap();
    let rt =
        SessionRuntime::open(dir.store(), session.clone(), policy_v1(), json!({ "n": 0 })).unwrap();

    // Idempotent resume on already running session does not create a save file on disk.
    let path = dir.root().join(rt.storage_key());
    assert!(!path.exists());
    rt.resume().unwrap();
    assert!(!path.exists(), "no-op resume must not write to disk");

    // Handler returning an invalid event kind is rejected via Event::new before persisting.
    let bad_kind_cmd = make_cmd("cmd-bad-kind", "sess-valid", Some(0), json!({}));
    assert!(matches!(
        rt.submit(&bad_kind_cmd, |state, _| {
            state["n"] = json!(99);
            Ok(("INVALID EVENT KIND".into(), json!({})))
        }),
        Err(RuntimeError::Rejected(_))
    ));
    assert_eq!(rt.revision(), 0);
    assert_eq!(rt.state_value(), json!({ "n": 0 }));
    assert!(rt.events().is_empty());
    assert!(!path.exists(), "rejected event kind must not write to disk");

    // First pause writes once; repeated pause under zero quota succeeds without disk write.
    let p1 = rt.pause().unwrap();
    assert!(p1.paused && p1.pause_epoch == 1);
    drop(rt);
    let zero_quota = dir.store_with_quota(1);
    let reopened = SessionRuntime::open(zero_quota, session, policy_v1(), json!({})).unwrap();
    let p2 = reopened.pause().unwrap();
    assert_eq!(
        p2, p1,
        "idempotent pause must not attempt redundant disk write"
    );
}

#[cfg(unix)]
#[test]
fn single_writer_blocks_second_open_across_nonexistent_dir_and_symlink() {
    let base = TestStoreDir::new("p2-writer-symlink");
    let real_parent = base.root().join("real-parent");
    std::fs::create_dir_all(&real_parent).unwrap();
    let link_parent = base.root().join("link-parent");
    std::os::unix::fs::symlink(&real_parent, &link_parent).unwrap();

    let symlink_store_dir = link_parent.join("uncreated-store");
    let real_store_dir = real_parent.join("uncreated-store");
    assert!(!symlink_store_dir.exists());

    let session = SessionId::parse("sess-sym").unwrap();
    let writer = SessionRuntime::open(
        Store::new(symlink_store_dir.clone(), 16 * 1024 * 1024),
        session.clone(),
        policy_v1(),
        json!({ "n": 0 }),
    )
    .unwrap();

    // First write creates the backing directory on disk.
    let cmd = make_cmd("cmd-create", "sess-sym", Some(0), json!({}));
    writer
        .submit(&cmd, |state, _| {
            state["n"] = json!(1);
            Ok(("step.done".into(), json!({})))
        })
        .unwrap();
    assert!(symlink_store_dir.exists());
    assert!(real_store_dir.exists());

    // Second open via either the symlink path or the real path must be rejected.
    assert!(
        matches!(
            SessionRuntime::open(
                Store::new(symlink_store_dir, 16 * 1024 * 1024),
                session.clone(),
                policy_v1(),
                json!({}),
            ),
            Err(RuntimeError::WriterActive(id)) if id == "sess-sym"
        ),
        "second writer via symlink path after dir creation must be rejected"
    );
    assert!(
        matches!(
            SessionRuntime::open(
                Store::new(real_store_dir, 16 * 1024 * 1024),
                session,
                policy_v1(),
                json!({}),
            ),
            Err(RuntimeError::WriterActive(id)) if id == "sess-sym"
        ),
        "second writer via real path after dir creation must be rejected"
    );
}

#[tokio::test]
async fn open_with_global_pause_gates_new_work_and_cancels_pause_resume_race() {
    let _guard = crate::work::pause_test_guard().await;
    let dir = TestStoreDir::new("p2-global-pause");
    let session = SessionId::parse("sess-gp").unwrap();
    let rt = SessionRuntime::open_with_global_pause(
        dir.store(),
        session.clone(),
        policy_v1(),
        json!({ "n": 0 }),
    )
    .unwrap();

    // Seed one committed command before pause.
    let first = make_cmd("cmd-before-pause", "sess-gp", Some(0), json!({}));
    let applied = rt
        .submit(&first, |state, _| {
            state["n"] = json!(1);
            Ok(("step.done".into(), json!({ "n": 1 })))
        })
        .unwrap();
    assert!(matches!(applied, SubmitOutcome::Applied(_)));
    let disk_before = std::fs::read(dir.root().join(rt.storage_key())).unwrap();

    // (a) Active global pause blocks new submit and tick, while duplicate CommandId still succeeds.
    app_core::pause::set(true);
    crate::work::sync_pause_watch();

    let blocked = make_cmd("cmd-during-pause", "sess-gp", Some(1), json!({}));
    assert!(matches!(
        rt.submit(&blocked, |_, _| Ok(("never".into(), json!({})))),
        Err(RuntimeError::Paused)
    ));
    assert!(matches!(rt.tick(100), Err(RuntimeError::Paused)));
    let dup = rt
        .submit(&first, |_, _| Ok(("never".into(), json!({}))))
        .unwrap();
    assert_eq!(dup, SubmitOutcome::Duplicate(applied.event().clone()));

    app_core::pause::set(false);
    crate::work::sync_pause_watch();

    // (b) Fast pause -> resume inside apply aborts commit without mutating disk or revision.
    let race_cmd = make_cmd("cmd-race-pause-resume", "sess-gp", Some(1), json!({}));
    let race_res = rt.submit(&race_cmd, |state, _| {
        app_core::pause::set(true);
        crate::work::sync_pause_watch();
        app_core::pause::set(false);
        crate::work::sync_pause_watch();
        state["n"] = json!(99);
        Ok(("step.race".into(), json!({ "n": 99 })))
    });
    assert!(
        matches!(race_res, Err(RuntimeError::Paused)),
        "fast pause-resume inside apply must abort commit with RuntimeError::Paused"
    );
    assert_eq!(rt.revision(), 1);
    assert_eq!(rt.state_value(), json!({ "n": 1 }));
    assert_eq!(
        std::fs::read(dir.root().join(rt.storage_key())).unwrap(),
        disk_before
    );

    // (c) Subsequent command after resume commits normally.
    let after = make_cmd("cmd-after-resume", "sess-gp", Some(1), json!({}));
    let ok = rt
        .submit(&after, |state, _| {
            state["n"] = json!(2);
            Ok(("step.done".into(), json!({ "n": 2 })))
        })
        .unwrap();
    assert!(matches!(ok, SubmitOutcome::Applied(_)));
    assert_eq!(rt.revision(), 2);
    assert_eq!(rt.state_value(), json!({ "n": 2 }));
    assert_eq!(rt.clock().tick, 0);
    let ticked = rt.tick(250).unwrap();
    assert_eq!((ticked.elapsed_ms, ticked.tick), (250, 1));
}

#[test]
fn version_policy_range_upgrades_compatible_save_and_rejects_invalid_or_old_minor() {
    let dir = TestStoreDir::new("p2-version-range");
    let key = "runtime/sessions/sess-range.json";
    let save_v1_0 = json!({
        "version": "1.0",
        "revision": 2,
        "clock": { "elapsed_ms": 100, "tick": 1, "paused": false, "pause_epoch": 0 },
        "value": { "n": 10 },
        "events": [],
        "dedup": {}
    });
    dir.store().write_json(key, &save_v1_0).unwrap();
    let raw_v1_0 = std::fs::read(dir.root().join(key)).unwrap();

    // range(1, 1, 2) rejects unsupported minor "1.0" without touching disk.
    let session = SessionId::parse("sess-range").unwrap();
    let narrow = VersionPolicy::range(1, 1, 2).unwrap();
    assert!(matches!(
        SessionRuntime::open(dir.store(), session.clone(), narrow, json!({})),
        Err(RuntimeError::Version(VersionError::UnsupportedMinor { .. }))
    ));
    assert_eq!(std::fs::read(dir.root().join(key)).unwrap(), raw_v1_0);

    // range(1, 0, 2) accepts compatible "1.0" and upgrades persisted version to "1.2" on write.
    let wide = VersionPolicy::range(1, 0, 2).unwrap();
    let rt = SessionRuntime::open(dir.store(), session, wide, json!({})).unwrap();
    assert_eq!(rt.revision(), 2);
    let cmd = Command::new(
        CommandId::parse("cmd-upgrade").unwrap(),
        SessionId::parse("sess-range").unwrap(),
        FeatureId::parse("workspace/sample").unwrap(),
        SchemaVersion::new(1, 1).unwrap(),
        "step.apply",
        Some(2),
        0,
        json!({}),
    )
    .unwrap();
    rt.submit(&cmd, |state, _| {
        state["n"] = json!(11);
        Ok(("step.done".into(), json!({ "n": 11 })))
    })
    .unwrap();
    let saved: Value = dir.store().read_json(key).unwrap().unwrap();
    assert_eq!(saved["version"], "1.2");
    assert_eq!(saved["revision"], 3);

    // Non-canonical "01.0" is rejected without modifying the file on disk.
    let bad_key = "runtime/sessions/sess-badver.json";
    let non_canonical = json!({
        "version": "01.0",
        "revision": 1,
        "clock": { "elapsed_ms": 0, "tick": 0, "paused": false, "pause_epoch": 0 },
        "value": {},
        "events": [],
        "dedup": {}
    });
    dir.store().write_json(bad_key, &non_canonical).unwrap();
    let raw_bad = std::fs::read(dir.root().join(bad_key)).unwrap();
    let bad_session = SessionId::parse("sess-badver").unwrap();
    assert!(matches!(
        SessionRuntime::open(dir.store(), bad_session, wide, json!({})),
        Err(RuntimeError::Version(VersionError::InvalidFormat(_)))
    ));
    assert_eq!(std::fs::read(dir.root().join(bad_key)).unwrap(), raw_bad);
}
