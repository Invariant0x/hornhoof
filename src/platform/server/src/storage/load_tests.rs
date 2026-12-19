//! Long-running tight-quota load, stale-temp retention, task preservation,
//! external-free recovery, and bounded-cleanup starvation tests (I3).

use super::retention::{DEFAULT_CACHE_AGE, DEFAULT_ROTATED_DIAGNOSTICS_AGE, MAX_WALK_ENTRIES};
use super::*;
use serde_json::{Value, json};
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

static LOAD_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let n = LOAD_COUNTER.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!(
            "hornhoof-i3-load-{tag}-{}-{nanos}-{n}",
            std::process::id()
        ));
        fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_aged(path: &Path, bytes: &[u8], age: Duration) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
    let f = OpenOptions::new().write(true).open(path).unwrap();
    f.set_modified(SystemTime::now() - age).unwrap();
}

#[test]
fn long_running_tight_quota_cleans_stale_preserves_tasks_and_recovers_after_free() {
    let tmp = TempDir::new("cycles");
    let data = tmp.path().join("data");
    let priv_dir = tmp.path().join("private");
    fs::create_dir_all(&data).unwrap();
    fs::create_dir_all(&priv_dir).unwrap();

    // Small 8 KiB logical quota shared by data + private directories.
    const QUOTA: u64 = 8 * 1024;
    let store = Store::new(data.clone(), QUOTA).with_private_dir(priv_dir.clone());
    let secret_path = priv_dir.join("owner.key");
    fs::write(&secret_path, vec![b'K'; 512]).unwrap();

    let stale_temp_age = Duration::from_secs(3600);
    let stale_cache_age = DEFAULT_CACHE_AGE + Duration::from_secs(3600);
    let stale_log_age = DEFAULT_ROTATED_DIAGNOSTICS_AGE + Duration::from_secs(3600);
    let pid = std::process::id();
    let fresh_tmp = data
        .join("state")
        .join(format!(".active.json.tmp-{pid}-999999"));

    // 120 cycles of updates under tight quota with continuous stale temp/cache/log churn.
    let mut last_committed = json!({});
    let mut total_freed = 0u64;
    for cycle in 1..=120u64 {
        let tasks = json!({
            "revision": cycle,
            "records": {
                "tasks": {
                    "items": [
                        { "id": format!("t-{cycle}"), "title": "Active task", "status": "in_progress" }
                    ]
                }
            }
        });
        // Same-PID stale leftover, aged cache, aged rotated log, and a fresh temp that must survive.
        if cycle % 3 == 0 {
            write_aged(
                &data
                    .join("state")
                    .join(format!(".project.json.tmp-{pid}-{cycle}")),
                &[b't'; 1400],
                stale_temp_age,
            );
            write_aged(
                &data.join("cache").join(format!("tile-{cycle}.bin")),
                &[b'c'; 2200],
                stale_cache_age,
            );
            write_aged(
                &data.join("diagnostics").join(format!("server.log.{cycle}")),
                &[b'l'; 1800],
                stale_log_age,
            );
        }
        if cycle == 1 {
            fs::create_dir_all(fresh_tmp.parent().unwrap()).unwrap();
            fs::write(&fresh_tmp, b"fresh-in-flight").unwrap();
        }
        // Oversized spike every 10 cycles must fail cleanly with Quota and keep prior state.
        if cycle % 10 == 0 {
            let err = store
                .write_json("state/project.json", &json!({ "blob": "X".repeat(9000) }))
                .unwrap_err();
            assert!(matches!(err, StoreError::Quota), "cycle {cycle}: {err:?}");
            let kept: Value = store.read_json("state/project.json").unwrap().unwrap();
            assert_eq!(kept, last_committed, "cycle {cycle} corrupted prior state");
        }
        store.write_json("state/project.json", &tasks).unwrap();
        last_committed = tasks;
        if let Some(report) = store.maintenance_info().unwrap().last_cleanup {
            total_freed = total_freed.max(report.freed_bytes);
        }
    }

    assert!(
        total_freed > 0,
        "expected stale data reclamation during pressure"
    );
    assert!(fresh_tmp.is_file(), "fresh temp file must not be deleted");
    assert_eq!(fs::read(&secret_path).unwrap(), vec![b'K'; 512]);
    // Reopen fresh handle to confirm durability.
    let reopened = Store::new(data.clone(), QUOTA).with_private_dir(priv_dir.clone());
    assert_eq!(
        reopened.read_json::<Value>("state/project.json").unwrap(),
        Some(last_committed.clone())
    );

    // Fill remaining space legitimately with an external blob inside private_dir so
    // retention has nothing expendable to delete -> writes fail cleanly with Quota.
    let filler = priv_dir.join("external-cli-cache.bin");
    fs::write(&filler, vec![b'F'; 7200]).unwrap();
    let err = reopened
        .write_json(
            "state/project.json",
            &json!({ "revision": 121, "pad": "Z".repeat(500) }),
        )
        .unwrap_err();
    assert!(
        matches!(err, StoreError::Quota),
        "expected hard Quota, got {err:?}"
    );
    assert_eq!(
        reopened.read_json::<Value>("state/project.json").unwrap(),
        Some(last_committed)
    );

    // Free space externally and verify immediate recovery on the very next write (no 5s wait).
    fs::remove_file(&filler).unwrap();
    let recovered = json!({ "revision": 122, "recovered": true });
    reopened
        .write_json("state/project.json", &recovered)
        .unwrap();
    assert_eq!(
        reopened.read_json::<Value>("state/project.json").unwrap(),
        Some(recovered)
    );
}

#[test]
fn concurrent_writers_readers_and_maintain_under_tight_quota() {
    let tmp = TempDir::new("concurrent-pressure");
    let data = tmp.path().join("data");
    fs::create_dir_all(&data).unwrap();
    const QUOTA: u64 = 12 * 1024;

    let init = Store::new(data.clone(), QUOTA);
    init.write_json("state/project.json", &json!({ "rev": 0, "ok": true }))
        .unwrap();

    // Seed expendable stale cache so maintain() and quota-triggered writes race safely.
    let old = DEFAULT_CACHE_AGE + Duration::from_secs(3600);
    for i in 0..4u32 {
        write_aged(&data.join(format!("cache/old-{i}.bin")), &[b'c'; 2000], old);
    }

    let barrier = Arc::new(Barrier::new(5));
    let mut handles = Vec::new();
    for w in 0..3u64 {
        let dir = data.clone();
        let b = Arc::clone(&barrier);
        handles.push(thread::spawn(move || {
            let s = Store::new(dir, QUOTA);
            b.wait();
            let mut ok = 0u64;
            for step in 1..=30u64 {
                let doc = json!({ "rev": w * 100 + step, "ok": true });
                match s.write_json("state/project.json", &doc) {
                    Ok(()) => ok += 1,
                    Err(StoreError::Quota) => {}
                    Err(e) => panic!("unexpected write error: {e:?}"),
                }
            }
            ok
        }));
    }
    {
        let dir = data.clone();
        let b = Arc::clone(&barrier);
        handles.push(thread::spawn(move || {
            let s = Store::new(dir, QUOTA);
            b.wait();
            for _ in 0..60 {
                let doc: Option<Value> = s.read_json("state/project.json").unwrap();
                let obj = doc.expect("active project.json must never vanish");
                assert_eq!(obj.get("ok").and_then(Value::as_bool), Some(true));
                assert!(obj.get("rev").and_then(Value::as_u64).is_some());
            }
            0
        }));
    }
    {
        let dir = data.clone();
        let b = Arc::clone(&barrier);
        handles.push(thread::spawn(move || {
            let s = Store::new(dir, QUOTA);
            b.wait();
            for _ in 0..10 {
                let _ = s.maintain().unwrap();
            }
            0
        }));
    }

    let total_ok: u64 = handles.into_iter().map(|h| h.join().unwrap()).sum();
    assert!(
        total_ok >= 30,
        "expected steady write progress, got {total_ok}"
    );
    assert!(Store::new(data, QUOTA).used_bytes().unwrap() <= QUOTA);
}

#[test]
#[ignore = "creates 50,050 files on disk to verify bounded cleanup priority"]
fn cleanup_reclaims_expendable_dirs_even_when_bulk_exceeds_walk_cap() {
    let tmp = TempDir::new("bulk-starvation");
    let data = tmp.path().join("data");
    // Create two bulk dirs named both before and after cache/diagnostics/state so the test
    // catches DFS starvation regardless of filesystem read_dir order.
    let per_dir = (MAX_WALK_ENTRIES / 2) + 50;
    for bulk_name in ["aaa-bulk", "zzz-bulk"] {
        let dir = data.join(bulk_name);
        fs::create_dir_all(&dir).unwrap();
        for i in 0..per_dir {
            fs::write(dir.join(format!("f{i}")), b"x").unwrap();
        }
    }

    let stale_temp = data.join("state/.project.json.tmp-777-1");
    let stale_cache = data.join("cache/old-artifact.bin");
    let stale_diag = data.join("diagnostics/server.log.1");
    let active_state = data.join("state/project.json");
    write_aged(&stale_temp, &[b't'; 4096], Duration::from_secs(3600));
    write_aged(
        &stale_cache,
        &[b'c'; 8192],
        DEFAULT_CACHE_AGE + Duration::from_secs(3600),
    );
    write_aged(
        &stale_diag,
        &[b'd'; 4096],
        DEFAULT_ROTATED_DIAGNOSTICS_AGE + Duration::from_secs(3600),
    );
    fs::write(&active_state, br#"{"active":true}"#).unwrap();

    let store = Store::new(data.clone(), 512 * 1024);
    let report = store.run_maintenance().unwrap();
    assert!(report.scan_truncated, "bulk must still keep pass bounded");
    assert!(!stale_temp.exists(), "stale temp starved by bulk");
    assert!(!stale_cache.exists(), "stale cache starved by bulk");
    assert!(!stale_diag.exists(), "stale diagnostic starved by bulk");
    assert!(active_state.is_file(), "active task data must stay intact");
    assert!(report.freed_bytes >= 16_384);
}
