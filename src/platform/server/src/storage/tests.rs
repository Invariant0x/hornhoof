use super::*;
use crate::storage::coord::{HOT_PATH_RESCAN_INTERVAL, SMALL_TREE_ENTRY_THRESHOLD};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let n = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!(
            "hornhoof-storage-{tag}-{}-{nanos}-{n}",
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

fn no_temp_files(dir: &Path) -> bool {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let entries = match fs::read_dir(&d) {
            Ok(e) => e,
            Err(_) => continue,
        };
        for entry in entries {
            let entry = entry.unwrap();
            let name = entry.file_name().to_string_lossy().to_string();
            if name.contains(".tmp-") {
                return false;
            }
            if entry.file_type().unwrap().is_dir() {
                stack.push(entry.path());
            }
        }
    }
    true
}

fn string_of_json_len(len: usize) -> Value {
    Value::String("x".repeat(len - 2))
}

fn write_aged(path: &Path, bytes: &[u8], age: Duration) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
    let f = OpenOptions::new().write(true).open(path).unwrap();
    f.set_modified(SystemTime::now() - age).unwrap();
}

// ---------------------------------------------------------------------------
// Preserved baseline tests
// ---------------------------------------------------------------------------

#[test]
fn roundtrip_state_ship_creates_parents() {
    let tmp = TempDir::new("roundtrip");
    let root = tmp.path().join("data");
    let store = Store::new(root.clone(), 1024 * 1024);
    let ship = json!({"name": "Рогокопыт", "hull": 100, "cargo": ["руда", "лёд"]});
    store.write_held("state/ship.json", &ship).unwrap();
    assert!(root.join("state").join("ship.json").is_file());
    let back: Option<Value> = store.read_json("state/ship.json").unwrap();
    assert_eq!(back, Some(ship));
    assert!(no_temp_files(&root));
}

#[test]
fn overwrite_replaces_content() {
    let tmp = TempDir::new("overwrite");
    let store = Store::new(tmp.path().to_path_buf(), 1024 * 1024);
    let mut a = BTreeMap::new();
    a.insert("credits".to_string(), 10u64);
    store.write_held("state/ship.json", &a).unwrap();
    a.insert("credits".to_string(), 99u64);
    store.write_held("state/ship.json", &a).unwrap();
    let back: Option<BTreeMap<String, u64>> = store.read_json("state/ship.json").unwrap();
    assert_eq!(back.unwrap().get("credits"), Some(&99));
    assert!(no_temp_files(tmp.path()));
}

#[test]
fn missing_returns_none() {
    let tmp = TempDir::new("missing");
    let store = Store::new(tmp.path().join("nope"), 1024);
    let r: Option<Value> = store.read_json("state/ship.json").unwrap();
    assert!(r.is_none());
    let store2 = Store::new(tmp.path().to_path_buf(), 1024);
    let r2: Option<Value> = store2.read_json("state/ship.json").unwrap();
    assert!(r2.is_none());
}

#[test]
fn rejects_traversal_and_bad_paths() {
    let tmp = TempDir::new("traversal");
    let root = tmp.path().join("data");
    let store = Store::new(root.clone(), 1024 * 1024);
    let bad = [
        "",
        "../escape.json",
        "state/../../escape.json",
        "/etc/passwd",
        "./state/ship.json",
        "state//ship.json",
        "state/",
        "state\\ship.json",
        ".hidden.json",
        "state/.ship.json.tmp-1-1",
        "state/ship\0.json",
    ];
    for rel in bad {
        let r: io::Result<Option<Value>> = store.read_json(rel);
        assert_eq!(
            r.unwrap_err().kind(),
            ErrorKind::InvalidInput,
            "чтение {rel:?}"
        );
        match store.write_held(rel, &json!(1)) {
            Err(StoreError::Io(e)) => {
                assert_eq!(e.kind(), ErrorKind::InvalidInput, "запись {rel:?}")
            }
            other => panic!("ожидалась ошибка пути для {rel:?}: {other:?}"),
        }
    }
    assert!(!tmp.path().join("escape.json").exists());
}

#[test]
fn quota_exceeded_leaves_nothing() {
    let tmp = TempDir::new("quota");
    let root = tmp.path().join("data");
    let store = Store::new(root.clone(), 16);
    let r = store.write_held("state/ship.json", &string_of_json_len(100));
    assert!(matches!(r, Err(StoreError::Quota)));
    assert!(!root.join("state").join("ship.json").exists());
    assert!(no_temp_files(&root));
}

#[test]
fn quota_counts_existing_files() {
    let tmp = TempDir::new("quota-existing");
    let store = Store::new(tmp.path().to_path_buf(), 200);
    store
        .write_held("a.json", &string_of_json_len(100))
        .unwrap();
    assert_eq!(store.used_bytes().unwrap(), 100);
    let r = store.write_held("b.json", &string_of_json_len(120));
    assert!(matches!(r, Err(StoreError::Quota)));
    store
        .write_held("b.json", &string_of_json_len(100))
        .unwrap();
    assert_eq!(store.used_bytes().unwrap(), 200);
}

#[test]
fn quota_counts_temp_leftovers() {
    let tmp = TempDir::new("quota-temp");
    fs::write(tmp.path().join(".stray.json.tmp-1-1"), vec![b'z'; 100]).unwrap();
    let store = Store::new(tmp.path().to_path_buf(), 150);
    let r = store.write_held("state/ship.json", &string_of_json_len(60));
    assert!(matches!(r, Err(StoreError::Quota)));
    store
        .write_held("state/ship.json", &string_of_json_len(40))
        .unwrap();
}

#[test]
fn corrupted_json_is_invalid_data() {
    let tmp = TempDir::new("corrupt");
    fs::create_dir_all(tmp.path().join("state")).unwrap();
    fs::write(tmp.path().join("state").join("ship.json"), "{не json").unwrap();
    let store = Store::new(tmp.path().to_path_buf(), 1024);
    let r: io::Result<Option<Value>> = store.read_json("state/ship.json");
    let e = r.unwrap_err();
    assert_eq!(e.kind(), ErrorKind::InvalidData);
    assert!(e.to_string().contains("Повреждённый"));
}

#[test]
fn directory_in_place_of_file_is_rejected() {
    let tmp = TempDir::new("dir-target");
    fs::create_dir_all(tmp.path().join("state").join("ship.json")).unwrap();
    let store = Store::new(tmp.path().to_path_buf(), 1024);
    assert!(matches!(
        store.write_held("state/ship.json", &json!(1)),
        Err(StoreError::Io(_))
    ));
    let r: io::Result<Option<Value>> = store.read_json("state/ship.json");
    assert!(r.is_err());
    fs::write(tmp.path().join("plain"), "x").unwrap();
    assert!(matches!(
        store.write_held("plain/ship.json", &json!(1)),
        Err(StoreError::Io(_))
    ));
}

#[cfg(unix)]
#[test]
fn symlinks_are_rejected() {
    use std::os::unix::fs::symlink;
    let tmp = TempDir::new("symlink");
    let outside = tmp.path().join("outside");
    let root = tmp.path().join("data");
    fs::create_dir_all(&outside).unwrap();
    fs::create_dir_all(&root).unwrap();
    fs::write(outside.join("secret.json"), "{\"a\":1}").unwrap();

    symlink(&outside, root.join("state")).unwrap();
    let store = Store::new(root.clone(), 1024 * 1024);
    match store.write_held("state/ship.json", &json!(1)) {
        Err(StoreError::Io(e)) => assert_eq!(e.kind(), ErrorKind::PermissionDenied),
        other => panic!("ожидался отказ: {other:?}"),
    }
    assert!(!outside.join("ship.json").exists());
    let r: io::Result<Option<Value>> = store.read_json("state/secret.json");
    assert_eq!(r.unwrap_err().kind(), ErrorKind::PermissionDenied);

    symlink(outside.join("secret.json"), root.join("link.json")).unwrap();
    let r: io::Result<Option<Value>> = store.read_json("link.json");
    assert_eq!(r.unwrap_err().kind(), ErrorKind::PermissionDenied);
    assert!(matches!(
        store.write_held("link.json", &json!(2)),
        Err(StoreError::Io(_))
    ));
    assert_eq!(
        fs::read_to_string(outside.join("secret.json")).unwrap(),
        "{\"a\":1}"
    );

    // Symlinked store root itself must also be rejected.
    let link_root = tmp.path().join("link-root");
    symlink(&outside, &link_root).unwrap();
    let link_store = Store::new(link_root, 1024 * 1024);
    assert_eq!(
        link_store
            .read_json::<Value>("secret.json")
            .unwrap_err()
            .kind(),
        ErrorKind::PermissionDenied
    );
    assert_eq!(
        link_store
            .write_held("x.json", &json!(1))
            .unwrap_err()
            .code(),
        StoreErrorCode::SymlinkForbidden
    );
}

#[test]
fn errors_are_russian() {
    assert!(StoreError::Quota.to_string().contains("квота"));
    assert_eq!(StoreError::Quota.code(), StoreErrorCode::QuotaExceeded);
    assert!(StoreError::Quota.is_quota());
    let e = StoreError::from(io::Error::other("сбой"));
    assert!(e.to_string().contains("Ошибка хранилища игры"));
    assert_eq!(e.code(), StoreErrorCode::Io);
}

// ---------------------------------------------------------------------------
// Ported V2 projectdisk tests (adapted to native logical-quota Store)
// ---------------------------------------------------------------------------

#[test]
fn v2_retains_data_across_reopen_and_rejects_overflow() {
    let tmp = TempDir::new("v2-retain");
    let root = tmp.path().join("data");
    const QUOTA: u64 = 128 * 1024;
    let store = Store::new(root.clone(), QUOTA);

    store
        .write_held("state/goal.json", &json!("Launch"))
        .unwrap();
    let overflow = store.write_held("state/other.json", &string_of_json_len(QUOTA as usize));
    assert!(matches!(overflow, Err(StoreError::Quota)));
    assert!(!root.join("state/other.json").exists());

    // Reopen via a fresh independent Store handle on the same directory.
    let reopened = Store::new(root.clone(), QUOTA);
    let back: Option<String> = reopened.read_json("state/goal.json").unwrap();
    assert_eq!(back.as_deref(), Some("Launch"));
    assert!(reopened.used_bytes().unwrap() <= QUOTA);
    assert!(no_temp_files(&root));
}

#[test]
fn v2_interrupted_temp_can_retry_but_damaged_data_is_preserved() {
    let tmp = TempDir::new("v2-damaged");
    let root = tmp.path().join("data");
    // Simulate a stale interrupted atomic write leftover from an earlier crash.
    write_aged(
        &root.join("state/.project.json.tmp-999-1"),
        b"{\"partial\":",
        Duration::from_secs(3600),
    );
    let store = Store::new(root.clone(), 120);
    store
        .write_held("state/project.json", &string_of_json_len(110))
        .unwrap();
    assert!(no_temp_files(&root));

    // Damage the ready file on disk; reading must report InvalidData and keep
    // the damaged bytes untouched (never silently reformatting or wiping it).
    let raw_corrupt = "{damaged-user-data";
    fs::write(root.join("state/project.json"), raw_corrupt).unwrap();
    let err = store.read_json::<Value>("state/project.json").unwrap_err();
    assert_eq!(err.kind(), ErrorKind::InvalidData);
    assert_eq!(
        fs::read_to_string(root.join("state/project.json")).unwrap(),
        raw_corrupt
    );
}

#[test]
fn v2_shared_reads_see_overwrites_immediately() {
    let tmp = TempDir::new("v2-overwrites");
    let root = tmp.path().join("data");
    let writer = Store::new(root.clone(), 4 * 1024 * 1024);
    let reader = Store::new(root.clone(), 4 * 1024 * 1024);

    for word in ["original", "updated", "final"] {
        let payload = word.repeat(4096);
        writer.write_held("state/client.json", &payload).unwrap();
        let got: Option<String> = reader.read_json("state/client.json").unwrap();
        assert_eq!(got.as_deref(), Some(payload.as_str()));
    }
    assert!(no_temp_files(&root));
}

// ---------------------------------------------------------------------------
// Hard ceiling (including transient atomic replacement), grow/shrink, ENOSPC
// ---------------------------------------------------------------------------

#[test]
fn transient_atomic_replacement_ceiling_enforced_on_overwrite() {
    let tmp = TempDir::new("transient-ceiling");
    let store = Store::new(tmp.path().to_path_buf(), 200);
    store
        .write_held("state/doc.json", &string_of_json_len(120))
        .unwrap();
    assert_eq!(store.used_bytes().unwrap(), 120);

    // Peak during atomic replacement would be 120 + 90 = 210 > 200 -> refused.
    let err = store.write_held("state/doc.json", &string_of_json_len(90));
    assert!(matches!(err, Err(StoreError::Quota)));
    let kept: Option<Value> = store.read_json("state/doc.json").unwrap();
    assert_eq!(kept, Some(string_of_json_len(120)));

    // Peak 120 + 80 = 200 <= 200 -> allowed; after rename usage shrinks to 80.
    store
        .write_held("state/doc.json", &string_of_json_len(80))
        .unwrap();
    assert_eq!(store.used_bytes().unwrap(), 80);
    assert_eq!(
        store.read_json::<Value>("state/doc.json").unwrap(),
        Some(string_of_json_len(80))
    );
    assert!(no_temp_files(tmp.path()));
}

#[test]
fn grow_and_shrink_updates_available_quota() {
    let tmp = TempDir::new("grow-shrink");
    let store = Store::new(tmp.path().to_path_buf(), 300);

    // Write 100, grow to 180 (peak 280 <= 300).
    store
        .write_held("a.json", &string_of_json_len(100))
        .unwrap();
    store
        .write_held("a.json", &string_of_json_len(180))
        .unwrap();
    assert_eq!(store.used_bytes().unwrap(), 180);

    // Second file of 150 fails (180 + 150 = 330 > 300).
    assert!(matches!(
        store.write_held("b.json", &string_of_json_len(150)),
        Err(StoreError::Quota)
    ));

    // Shrink a.json to 40 (peak 180 + 40 = 220 <= 300, post-rename used = 40).
    store.write_held("a.json", &string_of_json_len(40)).unwrap();
    assert_eq!(store.used_bytes().unwrap(), 40);

    // Now b.json of 150 fits (40 + 150 = 190 <= 300).
    store
        .write_held("b.json", &string_of_json_len(150))
        .unwrap();
    assert_eq!(store.used_bytes().unwrap(), 190);
}

#[test]
fn partial_write_and_enospc_preserve_existing_data_and_clean_tmp() {
    let tmp = TempDir::new("enospc");
    let root = tmp.path().join("data");
    let store = Store::new(root.clone(), 4096);
    store
        .write_held("state/ship.json", &json!({"name": "Целый"}))
        .unwrap();

    // Simulate a partial write followed by OS ENOSPC / StorageFull.
    let err = store
        .write_json_with_writer(
            "state/ship.json",
            &json!({"name": "Неполный"}),
            |tmp_path, _target, data| {
                let mut f = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(tmp_path)?;
                f.write_all(&data[..data.len() / 2])?;
                Err(io::Error::new(ErrorKind::StorageFull, "no space left"))
            },
        )
        .unwrap_err();

    assert!(matches!(err, StoreError::Quota));
    assert_eq!(err.code(), StoreErrorCode::QuotaExceeded);
    assert!(no_temp_files(&root));
    let kept: Option<Value> = store.read_json("state/ship.json").unwrap();
    assert_eq!(kept, Some(json!({"name": "Целый"})));
}

#[test]
fn enospc_triggers_pressure_cleanup_and_retries_once() {
    let tmp = TempDir::new("enospc-retry");
    let root = tmp.path().join("data");
    write_aged(
        &root.join("state/.old.json.tmp-77-1"),
        &[b't'; 256],
        Duration::from_secs(3600),
    );
    let store = Store::new(root.clone(), 4096);

    let mut attempts = 0usize;
    store
        .write_json_with_writer(
            "state/ship.json",
            &json!({"name": "После очистки"}),
            |tmp_path, target, data| {
                attempts += 1;
                if attempts == 1 {
                    return Err(io::Error::new(ErrorKind::StorageFull, "simulated ENOSPC"));
                }
                write_atomic(tmp_path, target, data)
            },
        )
        .unwrap();

    assert_eq!(attempts, 2);
    assert!(!root.join("state/.old.json.tmp-77-1").exists());
    assert_eq!(
        store.read_json::<Value>("state/ship.json").unwrap(),
        Some(json!({"name": "После очистки"}))
    );
}

// ---------------------------------------------------------------------------
// Concurrency across independent Store handles
// ---------------------------------------------------------------------------

#[test]
fn concurrent_independent_store_handles_serialize_writes_and_never_exceed_quota() {
    let tmp = TempDir::new("concurrency");
    let root = tmp.path().join("data");
    // Each file is 60 bytes; quota allows at most 3 files (180 bytes).
    const QUOTA: u64 = 180;
    let threads = 8;
    let barrier = Arc::new(Barrier::new(threads));

    let mut handles = Vec::new();
    for i in 0..threads {
        let dir = root.clone();
        let b = Arc::clone(&barrier);
        handles.push(thread::spawn(move || {
            let store = Store::new(dir, QUOTA);
            b.wait();
            store.write_held(&format!("slot-{i}.json"), &string_of_json_len(60))
        }));
    }

    let mut ok = 0usize;
    let mut quota_err = 0usize;
    for h in handles {
        match h.join().unwrap() {
            Ok(()) => ok += 1,
            Err(StoreError::Quota) => quota_err += 1,
            Err(other) => panic!("unexpected error: {other:?}"),
        }
    }

    assert_eq!(ok, 3);
    assert_eq!(quota_err, threads - 3);
    let verifier = Store::new(root.clone(), QUOTA);
    assert_eq!(verifier.used_bytes().unwrap(), 180);
    assert!(no_temp_files(&root));
}

#[test]
fn concurrent_overwrites_and_readers_never_observe_corrupt_json() {
    let tmp = TempDir::new("concurrent-rw");
    let root = tmp.path().join("data");
    let init = Store::new(root.clone(), 1024 * 1024);
    init.write_held("state/project.json", &json!({"rev": 0, "pad": "init"}))
        .unwrap();

    let writers = 4;
    let readers = 4;
    let barrier = Arc::new(Barrier::new(writers + readers));
    let mut joins = Vec::new();

    for w in 0..writers {
        let dir = root.clone();
        let b = Arc::clone(&barrier);
        joins.push(thread::spawn(move || {
            let store = Store::new(dir, 1024 * 1024);
            b.wait();
            for step in 1..=20u64 {
                let val = json!({
                    "rev": w as u64 * 100 + step,
                    "pad": "z".repeat((step as usize) * 32)
                });
                store.write_held("state/project.json", &val).unwrap();
            }
        }));
    }

    for _ in 0..readers {
        let dir = root.clone();
        let b = Arc::clone(&barrier);
        joins.push(thread::spawn(move || {
            let store = Store::new(dir, 1024 * 1024);
            b.wait();
            for _ in 0..40 {
                let doc: Option<Value> = store.read_json("state/project.json").unwrap();
                let obj = doc.expect("file must remain present during atomic overwrite");
                assert!(obj.get("rev").and_then(Value::as_u64).is_some());
                assert!(obj.get("pad").and_then(Value::as_str).is_some());
            }
        }));
    }

    for j in joins {
        j.join().unwrap();
    }
    assert!(no_temp_files(&root));
}

// ---------------------------------------------------------------------------
// Private volume accounting (HORNHOOF_PRIVATE_DIR) & absolute path safety
// ---------------------------------------------------------------------------

#[test]
fn private_dir_actual_space_counts_against_quota_and_is_never_purged() {
    let tmp = TempDir::new("private-dir");
    let data = tmp.path().join("data");
    let private = tmp.path().join("private");
    let secret_name = "ultra-secret-ed25519.key";
    let private_temp = ".cli-active.tmp-1-1";
    let private_cache = "cache/cli-session.bin";

    write_aged(
        &private.join(secret_name),
        &[b'K'; 120],
        Duration::from_secs(30 * 86400),
    );
    write_aged(
        &private.join(private_temp),
        &[b'T'; 50],
        Duration::from_secs(30 * 86400),
    );
    write_aged(
        &private.join(private_cache),
        &[b'C'; 30],
        Duration::from_secs(30 * 86400),
    );

    // Total private usage = 200 bytes, quota = 260 bytes.
    let store = Store::new(data.clone(), 260).with_private_dir(private.clone());
    assert_eq!(store.used_bytes().unwrap(), 200);

    // Writing 70 bytes fails (200 + 70 = 270 > 260) even after pressure cleanup!
    let refused = store.write_held("state/ship.json", &string_of_json_len(70));
    assert!(matches!(refused, Err(StoreError::Quota)));

    // Writing 60 bytes succeeds (200 + 60 = 260 <= 260).
    store
        .write_held("state/ship.json", &string_of_json_len(60))
        .unwrap();
    assert_eq!(store.used_bytes().unwrap(), 260);

    // Explicit maintenance must never delete anything inside private_dir.
    let report = store.run_maintenance().unwrap();
    assert_eq!(report.freed_bytes, 0);
    assert!(private.join(secret_name).is_file());
    assert!(private.join(private_temp).is_file());
    assert!(private.join(private_cache).is_file());

    // Maintenance info accounts for private space without leaking any filename.
    let info = store.maintenance_info().unwrap();
    assert!(info.private_dir_configured);
    assert!(!info.private_dir_unreadable);
    assert_eq!(info.private_used_bytes, 200);
    assert_eq!(info.data_used_bytes, 60);
    assert_eq!(info.total_used_bytes, 260);
    let debug_dump = format!("{info:?}");
    assert!(!debug_dump.contains(secret_name));
    assert!(!debug_dump.contains(private_temp));
}

#[test]
fn private_dir_overlapping_data_dir_is_not_double_counted() {
    let tmp = TempDir::new("private-overlap");
    let data = tmp.path().join("data");
    let nested_private = data.join("keys");
    fs::create_dir_all(&nested_private).unwrap();
    fs::write(nested_private.join("identity.pem"), vec![b'k'; 100]).unwrap();

    let store = Store::new(data.clone(), 500).with_private_dir(nested_private);
    let info = store.maintenance_info().unwrap();
    assert_eq!(info.data_used_bytes, 100);
    assert_eq!(info.private_used_bytes, 0);
    assert_eq!(info.total_used_bytes, 100);
}

#[test]
fn absolute_paths_for_keys_and_cli_rejected_and_untouched() {
    let tmp = TempDir::new("abs-paths");
    let data = tmp.path().join("data");
    let key_file = tmp.path().join("host-secret.key");
    let cli_file = tmp.path().join("codex-auth.json");
    fs::write(&key_file, b"PRIVATE-KEY-MATERIAL").unwrap();
    fs::write(&cli_file, b"{\"token\":\"live\"}").unwrap();

    let store = Store::new(data, 1024 * 1024);
    for abs in [key_file.to_str().unwrap(), cli_file.to_str().unwrap()] {
        let r = store.read_json::<Value>(abs);
        assert_eq!(r.unwrap_err().kind(), ErrorKind::InvalidInput);
        let w = store.write_held(abs, &json!({"overwrite": true}));
        assert_eq!(w.unwrap_err().code(), StoreErrorCode::InvalidPath);
    }
    assert_eq!(fs::read(&key_file).unwrap(), b"PRIVATE-KEY-MATERIAL");
    assert_eq!(fs::read(&cli_file).unwrap(), b"{\"token\":\"live\"}");
}

#[test]
fn claim_server_refuses_second_owner_and_allows_reclaim_after_drop() {
    let tmp = TempDir::new("claim");
    let root = tmp.path().join("data");
    let store = Store::new(root.clone(), 1024);
    let held = store.claim_server().unwrap();
    assert!(root.is_dir());
    let err = Store::new(root.clone(), 1024).claim_server().unwrap_err();
    assert_eq!(err.kind(), ErrorKind::WouldBlock);
    assert!(err.to_string().contains("другим сервером"));
    drop(held);
    let _again = store.claim_server().unwrap();
}

#[test]
fn quota_env_parsing_defaults_and_bounds() {
    assert_eq!(parse_quota(None).unwrap(), DEFAULT_QUOTA_BYTES);
    assert_eq!(parse_quota(Some("  ")).unwrap(), DEFAULT_QUOTA_BYTES);
    assert_eq!(parse_quota(Some(" 64 ")).unwrap(), 64);
    assert_eq!(parse_quota(Some("1")).unwrap(), 1);
    assert_eq!(parse_quota(Some("4398046511104")).unwrap(), MAX_QUOTA_BYTES);
    for bad in ["0", "-1", "abc", "1.5", "4398046511105"] {
        assert_eq!(
            parse_quota(Some(bad)).unwrap_err().kind(),
            ErrorKind::InvalidInput,
            "{bad}"
        );
    }
}

#[cfg(unix)]
#[test]
fn unreadable_private_dir_zeroes_headroom_and_refuses_without_purging() {
    use std::os::unix::fs::symlink;
    let tmp = TempDir::new("private-unreadable");
    let data = tmp.path().join("data");
    fs::create_dir_all(&data).unwrap();
    let real = tmp.path().join("real-private");
    write_aged(
        &real.join("k.key"),
        &[b'K'; 10],
        Duration::from_secs(90 * 86400),
    );
    let link = tmp.path().join("link-private");
    symlink(&real, &link).unwrap();

    let store = Store::new(data, 1000).with_private_dir(link);
    assert_eq!(store.headroom().unwrap().available_bytes, 0);
    assert!(matches!(store.ensure_headroom(0), Err(StoreError::Quota)));
    assert!(matches!(
        store.write_held("state/a.json", &json!(1)),
        Err(StoreError::Quota)
    ));
    assert!(real.join("k.key").is_file());
}

/// One folder nobody can read (an agent's test suite leaves such a thing in its clone) or nested past the
/// walk's depth is skipped: the rest is counted and the ship keeps writing.
#[cfg(unix)]
#[test]
fn a_folder_that_cannot_be_measured_stops_no_write() {
    use std::os::unix::fs::PermissionsExt;
    let lock =
        |dir: &Path, mode| fs::set_permissions(dir, fs::Permissions::from_mode(mode)).unwrap();
    for (tag, in_private) in [("locked-data", false), ("locked-private", true)] {
        let tmp = TempDir::new(tag);
        let (data, private) = (tmp.path().join("data"), tmp.path().join("private"));
        fs::create_dir_all(&data).unwrap();
        fs::create_dir_all(&private).unwrap();
        let root = if in_private { &private } else { &data };
        write_aged(&root.join("clone/readable.bin"), &[1; 42], Duration::ZERO);
        let locked = root.join("clone/locked");
        fs::create_dir_all(&locked).unwrap();
        lock(&locked, 0o000);
        // Root reads any folder: there is nothing to check.
        if fs::read_dir(&locked).is_ok() {
            return;
        }
        let store = Store::new(data, 1_000_000).with_private_dir(private);
        let wrote = store.write_held("state/a.json", &json!(1));
        let used = store.used_bytes();
        lock(&locked, 0o700);
        wrote.unwrap();
        assert_eq!(used.unwrap(), 43, "{tag}");
    }
    for (tag, in_private) in [("deep-data", false), ("deep-private", true)] {
        let tmp = TempDir::new(tag);
        let (data, private) = (tmp.path().join("data"), tmp.path().join("private"));
        fs::create_dir_all(&data).unwrap();
        fs::create_dir_all(&private).unwrap();
        let mut deep = if in_private {
            private.clone()
        } else {
            data.clone()
        };
        deep.extend(std::iter::repeat_n("d", 70));
        fs::create_dir_all(&deep).unwrap();
        let store = Store::new(data, 1_000_000).with_private_dir(private);
        store.write_held("state/a.json", &json!(1)).unwrap();
        assert_eq!(store.used_bytes().unwrap(), 1, "{tag}");
    }
}

/// A big file of an agent's build is counted once: it is not kept free a second time as a reserve for one write.
#[test]
fn a_big_file_is_not_reserved_twice() {
    let tmp = TempDir::new("big-file");
    let data = tmp.path().join("data");
    write_aged(
        &data.join("task-copies/t1/target/app.bin"),
        &[0; 400],
        Duration::ZERO,
    );
    assert_eq!(
        Store::new(data, 1000).headroom().unwrap().available_bytes,
        500
    );
}

#[test]
fn configured_from_defaults_and_private_dir() {
    let tmp = TempDir::new("configured-from");
    let data = tmp.path().join("data");
    let priv_dir = tmp.path().join("priv");
    fs::create_dir_all(&priv_dir).unwrap();
    fs::write(priv_dir.join("k.bin"), vec![1u8; 42]).unwrap();

    let store = Store::configured_from(data, DEFAULT_QUOTA_BYTES, Some(priv_dir));
    assert_eq!(DEFAULT_QUOTA_BYTES, 20 * 1024 * 1024 * 1024);
    assert_eq!(store.used_bytes().unwrap(), 42);
}

// ---------------------------------------------------------------------------
// Pressure cleanup, allowlist, age gating, and strict safety exclusions
// ---------------------------------------------------------------------------

#[test]
fn pressure_cleanup_purges_stale_temp_and_allowlisted_old_diagnostics_and_cache() {
    let tmp = TempDir::new("pressure-cleanup");
    let root = tmp.path().join("data");

    write_aged(
        &root.join("state/.ship.json.tmp-42-9"),
        &[b't'; 100],
        Duration::from_secs(3600),
    );
    write_aged(
        &root.join("diagnostics/server.log.1"),
        &[b'd'; 120],
        Duration::from_secs(20 * 86400),
    );
    write_aged(
        &root.join("logs/app.diag.old"),
        &[b'l'; 80],
        Duration::from_secs(20 * 86400),
    );
    write_aged(
        &root.join("cache/render/tile-7.bin"),
        &[b'c'; 150],
        Duration::from_secs(10 * 86400),
    );

    // Total stale expendable bytes = 450; quota = 200.
    // Without pressure cleanup, writing 120 bytes would fail.
    let store = Store::new(root.clone(), 200);
    store
        .write_held("state/ship.json", &string_of_json_len(120))
        .unwrap();

    let info = store.maintenance_info().unwrap();
    let cleanup = info.last_cleanup.expect("cleanup report recorded");
    assert_eq!(cleanup.removed_temp_files, 1);
    assert_eq!(cleanup.removed_diagnostics_files, 2);
    assert_eq!(cleanup.removed_cache_files, 1);
    assert_eq!(cleanup.freed_bytes, 450);
    assert_eq!(info.total_used_bytes, 120);
}

#[test]
fn physical_free_space_only_lowers_headroom() {
    use super::coord::MeasuredTotals;
    assert_eq!(super::cap_by_physical(1000, 100, None), 1000);
    assert_eq!(super::cap_by_physical(1000, 100, Some(150)), 50);
    assert_eq!(super::cap_by_physical(1000, 100, Some(50)), 0);
    assert_eq!(super::cap_by_physical(1000, 100, Some(u64::MAX)), 1000);

    let totals = MeasuredTotals {
        data_bytes: 100,
        private_bytes: 0,
        private_unreadable: false,
    };
    let logical = super::StorageHeadroom::from_totals(1000, totals, None);
    assert_eq!(logical.available_bytes, 800);
    let tight = super::StorageHeadroom::from_totals(1000, totals, Some(150));
    assert_eq!(tight.available_bytes, 50);
    assert_eq!(tight.quota_bytes, 1000);
    assert!(!tight.can_fit(51));
}

#[test]
fn retention_refuses_to_delete_fresh_or_protected_data_and_symlinks() {
    let tmp = TempDir::new("retention-guards");
    let root = tmp.path().join("data");
    let outside = tmp.path().join("outside");
    let very_old = Duration::from_secs(90 * 86400);

    // Protected categories — even when 90 days old, none may ever be deleted.
    let protected_files = [
        "state/project.json",
        "secrets/api.json",
        "tasks/t1.json",
        "assignments/a1.json",
        "backups/snapshot-1.json",
        "conversations/c1.json",
        "leases/l1.json",
        "provider/codex/auth.json",
        "provider/.tmp-like.tmp-1-2",
        "cli/session.json",
        "user-notes.txt",
        // Active (non-rotated) log and fresh cache/temp:
        "logs/server.log",
        // Protected keyword inside allowlisted dirs:
        "cache/secret-token.bin",
        "cache/user-backup.bin",
        "cache/active-lease.dat",
        "diagnostics/auth-secret.log.1",
        "diagnostics/backup.log.old",
    ];
    for rel in protected_files {
        write_aged(&root.join(rel), b"keep-me", very_old);
    }

    // Fresh expendable entries (below age threshold) must stay.
    fs::create_dir_all(root.join("cache")).unwrap();
    fs::write(root.join("cache/fresh.bin"), b"fresh-cache").unwrap();
    fs::write(root.join("state/.fresh.json.tmp-10-1"), b"fresh-tmp").unwrap();
    fs::create_dir_all(root.join("diagnostics")).unwrap();
    fs::write(root.join("diagnostics/recent.log.1"), b"recent-rot").unwrap();

    // Outside target linked via symlink inside cache/ and hard-linked file.
    write_aged(&outside.join("victim.bin"), b"outside-target", very_old);
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink(outside.join("victim.bin"), root.join("cache/sym.bin")).unwrap();
        symlink(&outside, root.join("cache/symdir")).unwrap();
        write_aged(
            &root.join("state/shared-origin.bin"),
            b"shared-link",
            very_old,
        );
        fs::hard_link(
            root.join("state/shared-origin.bin"),
            root.join("cache/hardlinked.bin"),
        )
        .unwrap();
    }

    let store = Store::new(root.clone(), 1024 * 1024);
    let report = store.run_maintenance().unwrap();
    assert_eq!(report.removed_temp_files, 0);
    assert_eq!(report.removed_diagnostics_files, 0);
    assert_eq!(report.removed_cache_files, 0);
    assert_eq!(report.freed_bytes, 0);

    for rel in protected_files {
        assert!(root.join(rel).is_file(), "protected file deleted: {rel}");
    }
    assert!(root.join("cache/fresh.bin").is_file());
    assert!(root.join("state/.fresh.json.tmp-10-1").is_file());
    assert!(root.join("diagnostics/recent.log.1").is_file());
    assert!(outside.join("victim.bin").is_file());
    #[cfg(unix)]
    assert!(root.join("cache/hardlinked.bin").is_file());
}

// ---------------------------------------------------------------------------
// Headroom before running a provider & maintenance diagnostics
// ---------------------------------------------------------------------------

#[test]
fn headroom_reserves_space_for_atomic_write_and_recovers_via_cleanup() {
    let tmp = TempDir::new("headroom");
    let root = tmp.path().join("data");
    // Quota = 1000 bytes -> the reserve for one write is a tenth of it, whatever the files weigh.
    let store = Store::new(root.clone(), 1000);
    store
        .write_held("state/project.json", &string_of_json_len(300))
        .unwrap();

    let h = store.headroom().unwrap();
    assert_eq!(h.quota_bytes, 1000);
    assert_eq!(h.total_used_bytes, 300);
    assert_eq!(h.atomic_write_reserve_bytes, 100);
    assert_eq!(h.available_bytes, 600);
    assert!(h.can_fit(600));
    assert!(!h.can_fit(601));

    // Add 350 bytes of stale cache -> available drops to 250 bytes.
    write_aged(
        &root.join("cache/old-artifact.bin"),
        &[b'c'; 350],
        Duration::from_secs(10 * 86400),
    );
    assert_eq!(store.headroom().unwrap().available_bytes, 250);

    // Requesting 300 bytes for a provider triggers cleanup and recovers 600 bytes headroom.
    let recovered = store.ensure_headroom(300).unwrap();
    assert_eq!(recovered.available_bytes, 600);
    assert!(!root.join("cache/old-artifact.bin").exists());

    // Requesting more than total recoverable headroom (650 > 600) refuses cleanly.
    let refused = store.ensure_headroom(650).unwrap_err();
    assert!(matches!(refused, StoreError::Quota));
    assert_eq!(refused.code(), StoreErrorCode::QuotaExceeded);
}

#[test]
fn maintenance_info_reports_stats_and_explicit_docker_limitation() {
    let tmp = TempDir::new("maint-info");
    let root = tmp.path().join("data");
    let store = Store::new(root.clone(), 10_000);
    store
        .write_held("state/ship.json", &json!({"name": "Киль"}))
        .unwrap();

    let info = store.maintenance_info().unwrap();
    assert_eq!(info.quota_bytes, 10_000);
    assert!(!info.private_dir_configured);
    assert!(info.available_headroom_bytes > 0);
    assert!(info.limitation.contains("Docker"));
    assert!(info.limitation.contains("квот"));
}

// ---------------------------------------------------------------------------
// Hot-path performance on large directory trees (cached incremental accounting)
// ---------------------------------------------------------------------------

#[test]
fn hot_path_writes_do_not_reenumerate_large_tree() {
    let tmp = TempDir::new("hot-path");
    let root = tmp.path().join("data");
    let bulk = root.join("bulk");
    fs::create_dir_all(&bulk).unwrap();

    // Populate more entries than SMALL_TREE_ENTRY_THRESHOLD so hot-path caching engages.
    let bulk_count = SMALL_TREE_ENTRY_THRESHOLD + 40;
    for i in 0..bulk_count {
        fs::write(bulk.join(format!("item-{i:04}.dat")), b"1234567890").unwrap();
    }

    // Freeze this root's clock before the first write: time passes only when the test says so,
    // so a slow machine (the 30 writes taking longer than HOT_PATH_RESCAN_INTERVAL) cannot add a
    // legitimate interval rescan. Holding `coord` also keeps it in the registry for the whole test.
    let coord = coordinator_for(&root);
    coord.lock().test_now = Some(std::time::Instant::now());

    let store = Store::new(root.clone(), 1024 * 1024);
    store
        .write_held("state/project.json", &json!({"tick": 0}))
        .unwrap();

    let scans_after_first = coord.lock().data_scan_count;
    assert_eq!(scans_after_first, 1);

    // 30 hot-path overwrites must not re-walk the bulk directory tree.
    for tick in 1..=30u64 {
        store
            .write_held("state/project.json", &json!({"tick": tick}))
            .unwrap();
    }

    let scans_after_hot_writes = coord.lock().data_scan_count;
    assert_eq!(
        scans_after_hot_writes, scans_after_first,
        "hot-path writes re-enumerated directory tree unnecessarily"
    );

    // Accounting still matches actual disk usage exactly.
    let actual = store.used_bytes().unwrap();
    let expected_bulk = (bulk_count as u64) * 10;
    let project_len = fs::metadata(root.join("state/project.json")).unwrap().len();
    assert_eq!(actual, expected_bulk + project_len);
}

#[test]
fn hot_path_rescans_exactly_once_after_the_interval_passes() {
    let tmp = TempDir::new("hot-path-interval");
    let root = tmp.path().join("data");
    let bulk = root.join("bulk");
    fs::create_dir_all(&bulk).unwrap();
    for i in 0..SMALL_TREE_ENTRY_THRESHOLD + 40 {
        fs::write(bulk.join(format!("item-{i:04}.dat")), b"1234567890").unwrap();
    }

    let coord = coordinator_for(&root);
    let start = std::time::Instant::now();
    coord.lock().test_now = Some(start);

    let store = Store::new(root.clone(), 1024 * 1024);
    store
        .write_held("state/project.json", &json!({"tick": 0}))
        .unwrap();
    assert_eq!(coord.lock().data_scan_count, 1);

    // Just short of the interval: still served from the cache.
    coord.lock().test_now = Some(start + HOT_PATH_RESCAN_INTERVAL - Duration::from_millis(1));
    store
        .write_held("state/project.json", &json!({"tick": 1}))
        .unwrap();
    assert_eq!(
        coord.lock().data_scan_count,
        1,
        "rescanned before the interval"
    );

    // The interval has passed: exactly one rescan, and the next writes use the fresh cache again.
    coord.lock().test_now = Some(start + HOT_PATH_RESCAN_INTERVAL);
    for tick in 2..=10u64 {
        store
            .write_held("state/project.json", &json!({"tick": tick}))
            .unwrap();
    }
    assert_eq!(
        coord.lock().data_scan_count,
        2,
        "expected exactly one interval rescan"
    );

    // Accounting still matches actual disk usage exactly.
    let actual = store.used_bytes().unwrap();
    let project_len = fs::metadata(root.join("state/project.json")).unwrap().len();
    assert_eq!(
        actual,
        ((SMALL_TREE_ENTRY_THRESHOLD + 40) as u64) * 10 + project_len
    );
}

// ---------------------------------------------------------------------------
// Consistency regression tests: restart collisions, ENOSPC retry accounting,
// shared roots, hardlinks, nested private dirs, concurrent compaction, safety
// ---------------------------------------------------------------------------

#[test]
fn restart_temp_collision_retries_without_deleting_preexisting_staging_file() {
    let tmp = TempDir::new("tmp-collision");
    let root = tmp.path().join("data");
    let store = Store::new(root.clone(), 4096);
    store
        .write_held("state/ship.json", &json!({"name": "Прежний"}))
        .unwrap();

    let staging_bytes = b"{\"staging\":\"active\"}";
    let mut collided_path: Option<PathBuf> = None;
    let mut attempts = 0usize;
    store
        .write_json_with_writer(
            "state/ship.json",
            &json!({"name": "Обновлённый"}),
            |tmp_path, target, data| {
                attempts += 1;
                if collided_path.is_none() {
                    fs::write(tmp_path, staging_bytes)?;
                    collided_path = Some(tmp_path.to_path_buf());
                }
                write_atomic(tmp_path, target, data)
            },
        )
        .unwrap();

    assert_eq!(attempts, 2);
    let collided = collided_path.expect("collision path recorded");
    assert_eq!(fs::read(&collided).unwrap(), staging_bytes);
    assert_eq!(
        store.read_json::<Value>("state/ship.json").unwrap(),
        Some(json!({"name": "Обновлённый"}))
    );
    let ship_len = fs::metadata(root.join("state/ship.json")).unwrap().len();
    assert_eq!(
        store.used_bytes().unwrap(),
        staging_bytes.len() as u64 + ship_len
    );
}

#[test]
fn enospc_retry_after_cleanup_recreates_deleted_parent_and_keeps_accounting_exact() {
    let tmp = TempDir::new("enospc-cache-parent");
    let root = tmp.path().join("data");
    let bulk = root.join("bulk");
    fs::create_dir_all(&bulk).unwrap();
    let bulk_count = SMALL_TREE_ENTRY_THRESHOLD + 20;
    for i in 0..bulk_count {
        fs::write(bulk.join(format!("item-{i:04}.dat")), b"1234567890").unwrap();
    }
    let bulk_bytes = (bulk_count as u64) * 10;

    write_aged(
        &root.join("cache/old-sub/item.json"),
        &[b'c'; 500],
        Duration::from_secs(10 * 86400),
    );

    // Quota allows bulk + 500 (existing old item) + 200 (new write) so the write
    // reaches `writer` without pre-write cleanup, then triggers ENOSPC cleanup.
    // Cleanup deletes both `cache/old-sub/item.json` (500 B) and the empty
    // `cache/old-sub/` dir. Without re-ensuring parents and refreshing `old_len`,
    // retry fails with NotFound or undercounts cached bytes by 500 B.
    let quota = bulk_bytes + 700;
    let store = Store::new(root.clone(), quota).with_retention_policy(RetentionPolicy {
        cache_max_age: Duration::ZERO,
        ..RetentionPolicy::default()
    });
    // Prime cache while old-sub/item.json is present.
    assert_eq!(store.used_bytes().unwrap(), bulk_bytes + 500);

    let mut attempts = 0usize;
    store
        .write_json_with_writer(
            "cache/old-sub/item.json",
            &string_of_json_len(200),
            |tmp_path, target, data| {
                attempts += 1;
                if attempts == 1 {
                    return Err(io::Error::new(ErrorKind::StorageFull, "simulated ENOSPC"));
                }
                write_atomic(tmp_path, target, data)
            },
        )
        .unwrap();

    assert_eq!(attempts, 2);
    assert!(root.join("cache/old-sub/item.json").is_file());
    // Actual usage is bulk + 200 (remaining = 500 B). Use a second handle sharing
    // the same coordinator with default retention so the fresh cache file stays
    // protected; if cached bytes had been undercounted by 500 B, writing 600 B
    // would falsely fit on the hot path (actual peak bulk + 800 > bulk + 700).
    let verifier = Store::new(root.clone(), quota);
    let overflow = verifier.write_held("state/extra.json", &string_of_json_len(600));
    assert!(matches!(overflow, Err(StoreError::Quota)));
    assert_eq!(verifier.used_bytes().unwrap(), bulk_bytes + 200);
}

#[cfg(unix)]
#[test]
fn hardlinked_overwrite_on_large_tree_does_not_undercount_quota() {
    let tmp = TempDir::new("hardlink-accounting");
    let root = tmp.path().join("data");
    let bulk = root.join("bulk");
    fs::create_dir_all(&bulk).unwrap();
    let bulk_count = SMALL_TREE_ENTRY_THRESHOLD + 20;
    for i in 0..bulk_count {
        fs::write(bulk.join(format!("item-{i:04}.dat")), b"1234567890").unwrap();
    }
    let bulk_bytes = (bulk_count as u64) * 10;

    fs::create_dir_all(root.join("state")).unwrap();
    fs::create_dir_all(root.join("backups")).unwrap();
    fs::write(root.join("state/doc.json"), vec![b'a'; 500]).unwrap();
    fs::hard_link(root.join("state/doc.json"), root.join("backups/doc.json")).unwrap();

    let quota = bulk_bytes + 800;
    let store_a = Store::new(root.clone(), quota);
    let store_b = Store::new(root.clone(), quota);
    assert_eq!(store_a.used_bytes().unwrap(), bulk_bytes + 500);

    // Overwriting state/doc.json creates a new 200 B inode while backups/doc.json
    // still retains the 500 B inode (actual usage = bulk + 700 B).
    store_a
        .write_held("state/doc.json", &string_of_json_len(200))
        .unwrap();

    // Writing 200 B more via a second handle sharing the root would peak at
    // bulk + 900 > quota and must be rejected.
    let overflow = store_b.write_held("state/other.json", &string_of_json_len(200));
    assert!(matches!(overflow, Err(StoreError::Quota)));
    assert_eq!(store_b.used_bytes().unwrap(), bulk_bytes + 700);
    assert_eq!(
        fs::metadata(root.join("backups/doc.json")).unwrap().len(),
        500
    );
}

#[test]
fn data_dir_nested_inside_private_dir_never_double_counted_on_hot_path() {
    let tmp = TempDir::new("data-inside-private");
    let private = tmp.path().join("vol");
    let data = private.join("data");
    let bulk = data.join("bulk");
    fs::create_dir_all(&bulk).unwrap();

    let bulk_count = SMALL_TREE_ENTRY_THRESHOLD + 20;
    for i in 0..bulk_count {
        fs::write(bulk.join(format!("item-{i:04}.dat")), b"1234567890").unwrap();
    }
    let bulk_bytes = (bulk_count as u64) * 10;
    fs::write(private.join("secret.key"), vec![b'K'; 120]).unwrap();

    // Tight quota: if data_dir were double-counted inside private_dir on a hot-path
    // write, total would jump by +bulk_bytes and falsely reject writes.
    let quota = bulk_bytes + 120 + 300;
    let plain_handle = Store::new(data.clone(), quota);
    let priv_handle = Store::new(data.clone(), quota).with_private_dir(private.clone());

    // First write warms `self.data` cache without scanning `private_dir`.
    plain_handle
        .write_held("state/a.json", &string_of_json_len(80))
        .unwrap();
    // Second write hits cached `self.data` while scanning `private_dir` for the first time.
    priv_handle
        .write_held("state/b.json", &string_of_json_len(80))
        .unwrap();
    // Third write exercises repeated hot-path accounting with small `private_dir`.
    priv_handle
        .write_held("state/a.json", &string_of_json_len(90))
        .unwrap();

    let info = priv_handle.maintenance_info().unwrap();
    assert_eq!(info.data_used_bytes, bulk_bytes + 170);
    assert_eq!(info.private_used_bytes, 120);
    assert_eq!(info.total_used_bytes, bulk_bytes + 290);

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let sym_priv = tmp.path().join("sym-priv");
        symlink(&data, &sym_priv).unwrap();
        let sym_store = Store::new(data.clone(), quota).with_private_dir(sym_priv);
        let sym_info = sym_store.maintenance_info().unwrap();
        assert!(sym_info.private_dir_unreadable);
        assert_eq!(sym_info.private_used_bytes, 0);
    }
}

#[cfg(unix)]
#[test]
fn two_handles_via_symlink_parent_dotdot_share_coordinator_and_enforce_quota() {
    use std::os::unix::fs::symlink;
    let tmp = TempDir::new("symlink-dotdot-coord");
    let real_parent = tmp.path().join("real/a/b");
    let data = real_parent.join("data");
    let sub = real_parent.join("sub");
    fs::create_dir_all(&data).unwrap();
    fs::create_dir_all(&sub).unwrap();

    let sym_sub = tmp.path().join("sym-sub");
    symlink(&sub, &sym_sub).unwrap();
    let aliased_data = sym_sub.join("..").join("data");

    const QUOTA: u64 = 180;
    let threads = 8;
    let barrier = Arc::new(Barrier::new(threads));
    let mut joins = Vec::new();
    for i in 0..threads {
        let dir = if i % 2 == 0 {
            data.clone()
        } else {
            aliased_data.clone()
        };
        let b = Arc::clone(&barrier);
        joins.push(thread::spawn(move || {
            let store = Store::new(dir, QUOTA);
            b.wait();
            store.write_held(&format!("slot-{i}.json"), &string_of_json_len(60))
        }));
    }

    let mut ok = 0usize;
    let mut quota_err = 0usize;
    for j in joins {
        match j.join().unwrap() {
            Ok(()) => ok += 1,
            Err(StoreError::Quota) => quota_err += 1,
            Err(other) => panic!("unexpected error: {other:?}"),
        }
    }

    assert_eq!(ok, 3);
    assert_eq!(quota_err, threads - 3);
    assert_eq!(Store::new(data.clone(), QUOTA).used_bytes().unwrap(), 180);
    assert!(no_temp_files(&data));
}

#[test]
fn concurrent_updates_compaction_and_restart_preserve_accounting_and_last_good_data() {
    let tmp = TempDir::new("concurrent-compact-restart");
    let root = tmp.path().join("data");
    let bulk = root.join("bulk");
    fs::create_dir_all(&bulk).unwrap();
    let bulk_count = SMALL_TREE_ENTRY_THRESHOLD + 16;
    for i in 0..bulk_count {
        fs::write(bulk.join(format!("item-{i:04}.dat")), b"1234567890").unwrap();
    }
    let bulk_bytes = (bulk_count as u64) * 10;

    // Seed expendable stale cache + diagnostics alongside protected saves.
    write_aged(
        &root.join("cache/old-tile.bin"),
        &[b'c'; 300],
        Duration::from_secs(10 * 86400),
    );
    write_aged(
        &root.join("diagnostics/server.log.1"),
        &[b'd'; 200],
        Duration::from_secs(20 * 86400),
    );

    let quota = bulk_bytes + 4096;
    let init = Store::new(root.clone(), quota);
    init.write_held("state/project.json", &json!({"rev": 0, "ok": true}))
        .unwrap();
    init.write_held("state/ship.json", &json!({"hull": 100}))
        .unwrap();

    let barrier = Arc::new(Barrier::new(4));
    let mut joins = Vec::new();

    for (rel, key) in [("state/project.json", "rev"), ("state/ship.json", "hull")] {
        let dir = root.clone();
        let b = Arc::clone(&barrier);
        joins.push(thread::spawn(move || {
            let store = Store::new(dir, quota);
            b.wait();
            for step in 1..=25u64 {
                store
                    .write_held(rel, &json!({key: step, "ok": true}))
                    .unwrap();
            }
        }));
    }

    {
        let dir = root.clone();
        let b = Arc::clone(&barrier);
        joins.push(thread::spawn(move || {
            let store = Store::new(dir, quota);
            b.wait();
            for _ in 0..10 {
                store.run_maintenance().unwrap();
            }
        }));
    }

    {
        let dir = root.clone();
        let b = Arc::clone(&barrier);
        joins.push(thread::spawn(move || {
            let store = Store::new(dir, quota);
            b.wait();
            for _ in 0..40 {
                let p: Option<Value> = store.read_json("state/project.json").unwrap();
                assert!(p.unwrap().get("rev").and_then(Value::as_u64).is_some());
                let s: Option<Value> = store.read_json("state/ship.json").unwrap();
                assert!(s.unwrap().get("hull").and_then(Value::as_u64).is_some());
            }
        }));
    }

    for j in joins {
        j.join().unwrap();
    }

    // Simulate process restart under tight quota with one stale temp leftover
    // and one fresh staging leftover.
    coordinator_for(&root).lock().invalidate();
    write_aged(
        &root.join("state/.project.json.tmp-999-1"),
        &[b'x'; 250],
        Duration::from_secs(3600),
    );
    fs::write(root.join("state/.ship.json.tmp-999-2"), b"fresh-stage").unwrap();

    let proj_len = fs::metadata(root.join("state/project.json")).unwrap().len();
    let ship_len = fs::metadata(root.join("state/ship.json")).unwrap().len();
    let fresh_len = 11u64;
    let tight_quota = bulk_bytes + proj_len + ship_len + fresh_len + 100;
    let restarted = Store::new(root.clone(), tight_quota);

    // Without pressure cleanup of the 250 B stale temp, writing 60 B would fail.
    restarted
        .write_held("state/project.json", &json!({"rev": 26, "ok": true}))
        .unwrap();

    assert!(!root.join("state/.project.json.tmp-999-1").exists());
    assert!(root.join("state/.ship.json.tmp-999-2").is_file());
    assert_eq!(
        restarted.read_json::<Value>("state/project.json").unwrap(),
        Some(json!({"rev": 26, "ok": true}))
    );
    assert_eq!(
        restarted.read_json::<Value>("state/ship.json").unwrap(),
        Some(json!({"hull": 25, "ok": true}))
    );

    let new_proj_len = fs::metadata(root.join("state/project.json")).unwrap().len();
    assert_eq!(
        restarted.used_bytes().unwrap(),
        bulk_bytes + new_proj_len + ship_len + fresh_len
    );
}

#[test]
fn retention_protects_nested_private_dir_hidden_staging_and_protected_subdirs() {
    let tmp = TempDir::new("retention-hardening");
    let root = tmp.path().join("data");
    let nested_priv = root.join("custom-priv");
    let very_old = Duration::from_secs(90 * 86400);

    let keep_files = [
        // Nested HORNHOOF_PRIVATE_DIR with custom name:
        "custom-priv/.cli.tmp-1-1",
        "custom-priv/cache/old-token.bin",
        // Hidden staging dirs (e.g. provider .hh-claude-*):
        ".hh-claude-abc123/.cred.json.tmp-1-1",
        "state/.staging/.part.json.tmp-1-2",
        // Protected-keyword subdirs inside cache/ and diagnostics/:
        "cache/staging-job/chunk.bin",
        "cache/inbox-sync/msg.bin",
        "cache/save-backup/slot.bin",
        "cache/user-uploads/photo.dat",
        "cache/secret-export/part.dat",
        "diagnostics/inbox-state/worker.log.1",
        // Protected filenames inside cache/:
        "cache/inbox-state.json",
        "cache/checkpoint.dat",
        "cache/schedule.json",
        "cache/claude-oauth.json",
        // Active work / inbox / saves:
        "inbox/operator.json",
        "state/schedules.json",
        "state/operations.json",
        "staging/.in-progress.tmp-5-1",
    ];
    for rel in keep_files {
        write_aged(&root.join(rel), b"protected", very_old);
    }

    // One genuine aged expendable cache entry should still be reclaimed.
    write_aged(
        &root.join("cache/render/tile-old.bin"),
        &[b'r'; 64],
        very_old,
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink(
            tmp.path().join("nonexistent-target"),
            root.join("cache/dangling.bin"),
        )
        .unwrap();
        symlink("../state/schedules.json", root.join("cache/rel-save.bin")).unwrap();
        symlink("..", root.join("cache/loop-dir")).unwrap();
    }

    let store = Store::new(root.clone(), 1024 * 1024).with_private_dir(nested_priv);
    let report = store.run_maintenance().unwrap();
    assert_eq!(report.removed_cache_files, 1);
    assert_eq!(report.removed_temp_files, 0);
    assert_eq!(report.removed_diagnostics_files, 0);
    assert_eq!(report.freed_bytes, 64);
    assert!(!root.join("cache/render/tile-old.bin").exists());

    for rel in keep_files {
        assert!(root.join(rel).is_file(), "protected file removed: {rel}");
    }
    #[cfg(unix)]
    {
        assert!(fs::symlink_metadata(root.join("cache/dangling.bin")).is_ok());
        assert!(fs::symlink_metadata(root.join("cache/rel-save.bin")).is_ok());
        assert!(fs::symlink_metadata(root.join("cache/loop-dir")).is_ok());
    }
}

#[test]
fn i3_quota_pressure_safe_cleanup_preserves_tasks_and_allows_continuation() {
    let tmp = TempDir::new("i3-recovery");
    let data = tmp.path().join("data");
    let priv_dir = tmp.path().join("private");
    fs::create_dir_all(&data).unwrap();
    fs::create_dir_all(&priv_dir).unwrap();

    // Persist an existing project task + private vault record inside a tight 4 KiB quota.
    let store = Store::new(data.clone(), 4096).with_private_dir(priv_dir.clone());
    let initial_tasks = json!({
        "records": {
            "shared/assignments": {
                "revision": 1,
                "value": { "items": [{ "id": "t1", "title": "Keep across quota pressure", "status": "pending" }] }
            }
        }
    });
    store
        .write_held("state/project.json", &initial_tasks)
        .unwrap();
    fs::write(priv_dir.join("vault.json"), b"{\"secret\":\"keep\"}").unwrap();

    // Fill quota past critical (>=95%) with stale reclaimable cache + rotated log + leftover temp.
    let very_old = Duration::from_secs(60 * 60 * 24 * 15);
    write_aged(&data.join("cache/stale-a.bin"), &[b'x'; 2800], very_old);
    write_aged(&data.join("diagnostics/old.log.1"), &[b'y'; 800], very_old);
    write_aged(
        &data.join("diagnostics/server.log"),
        b"active-log\n",
        very_old,
    );
    write_aged(
        &data.join("state/.project.json.tmp-99999-1"),
        &[b't'; 300],
        very_old,
    );

    // Reopen fresh handle to verify accounting and pressure signal.
    let reopened = Store::new(data.clone(), 4096).with_private_dir(priv_dir.clone());
    let before = reopened.pressure().unwrap();
    assert!(
        before.level == super::pressure::LEVEL_WARNING
            || before.level == super::pressure::LEVEL_CRITICAL,
        "expected warning/critical pressure, got {:?}",
        before
    );

    // Safe maintenance frees stale cache, rotated log, and stale Store temp while keeping
    // active diagnostics/server.log, state/project.json, and private/ intact.
    let report = reopened.run_maintenance().unwrap();
    assert!(
        report.freed_bytes >= 3900,
        "expected >=3900 freed, got {}",
        report.freed_bytes
    );
    assert!(!data.join("cache/stale-a.bin").exists());
    assert!(!data.join("diagnostics/old.log.1").exists());
    assert!(!data.join("state/.project.json.tmp-99999-1").exists());
    assert!(data.join("diagnostics/server.log").is_file());
    assert!(data.join("state/project.json").is_file());
    assert_eq!(
        reopened.pressure().unwrap().level,
        super::pressure::LEVEL_OK
    );
    assert_eq!(
        fs::read(priv_dir.join("vault.json")).unwrap(),
        b"{\"secret\":\"keep\"}"
    );

    // Continuation: saving a second task succeeds cleanly after safe cleanup.
    let updated_tasks = json!({
        "records": {
            "shared/assignments": {
                "revision": 2,
                "value": {
                    "items": [
                        { "id": "t1", "title": "Keep across quota pressure", "status": "pending" },
                        { "id": "t2", "title": "Saved after safe cleanup", "status": "pending" }
                    ]
                }
            }
        }
    });
    reopened
        .write_held("state/project.json", &updated_tasks)
        .unwrap();

    // Hard quota exhaustion (no reclaimable files): oversized write fails cleanly with Quota
    // AND leaves the last committed state/project.json completely uncorrupted across reopen!
    let huge = json!({ "blob": "Z".repeat(5000) });
    let err = reopened
        .write_held("state/project.json", &huge)
        .unwrap_err();
    assert!(
        matches!(err, StoreError::Quota),
        "expected Quota error, got {err:?}"
    );

    let after_fail = Store::new(data, 4096).with_private_dir(priv_dir);
    let survived: Value = after_fail.read_json("state/project.json").unwrap().unwrap();
    assert_eq!(survived, updated_tasks);
}

#[test]
fn coordinator_registry_evicts_deleted_roots_without_unbounded_growth() {
    let base = TempDir::new("coord-evict");
    // Touch 90 ephemeral storage roots and delete each one immediately.
    for i in 0..90u32 {
        let root = base.path().join(format!("ephemeral-{i}"));
        let store = Store::new(root.clone(), 16 * 1024);
        store
            .write_held("state/probe.json", &json!({ "i": i }))
            .unwrap();
        fs::remove_dir_all(&root).unwrap();
    }
    // Trigger one more coordinator lookup so deleted idle entries are pruned.
    let live = base.path().join("live-root");
    let store = Store::new(live.clone(), 16 * 1024);
    store
        .write_held("state/probe.json", &json!({ "ok": true }))
        .unwrap();

    // Only the single live root should remain under `base`; all 90 deleted roots were reclaimed.
    assert_eq!(super::coord::registry_count_under(base.path()), 1);
}

#[cfg(unix)]
#[test]
fn hardlink_between_data_and_private_counted_once_after_unpaired_warmup() {
    let base = TempDir::new("hardlink-warmup");
    let data = base.path().join("data");
    let priv_dir = base.path().join("private");
    fs::create_dir_all(data.join("bulk")).unwrap();
    fs::create_dir_all(&priv_dir).unwrap();

    // Populate > SMALL_TREE_ENTRY_THRESHOLD entries so hot-path caching activates.
    for i in 0..80u32 {
        fs::write(data.join("bulk").join(format!("f-{i}.txt")), b"1234567890").unwrap();
    }
    let shared_payload = vec![b'x'; 2000];
    let shared_data = data.join("bulk").join("shared.bin");
    fs::write(&shared_data, &shared_payload).unwrap();
    fs::hard_link(&shared_data, priv_dir.join("shared-link.bin")).unwrap();

    // Quota fits 80*10 (800) + 2000 (counted once) + small JSON write + reserve,
    // but would FAIL if shared.bin were double-counted (+2000 more -> 4800 > 4000).
    let quota = 4000u64;

    // Handle A has private_dir = None and warms the shared RootCoordinator cache.
    let store_a = Store::new(data.clone(), quota);
    store_a
        .write_held("state/a.json", &json!({ "ok": 1 }))
        .unwrap();

    // Handle B attaches private_dir immediately on the warm cache: shared hardlink
    // must still be counted once, so a tiny update succeeds.
    let store_b = Store::new(data.clone(), quota).with_private_dir(priv_dir.clone());
    store_b
        .write_held("state/a.json", &json!({ "ok": 2 }))
        .unwrap();

    // Negative check: replacing the hardlink with a distinct 2000 B inode in private_dir
    // genuinely consumes +2000 B and must be rejected with StoreError::Quota.
    fs::remove_file(priv_dir.join("shared-link.bin")).unwrap();
    fs::write(priv_dir.join("distinct.bin"), &shared_payload).unwrap();
    let err = store_b
        .write_held("state/a.json", &json!({ "ok": 3 }))
        .unwrap_err();
    assert!(
        matches!(err, StoreError::Quota),
        "expected Quota, got {err:?}"
    );
}

#[test]
fn slice_store_enforces_runtime_ownership_boundaries() {
    let dir = TempDir::new("slice-ownership");
    let data = dir.path().join("data");
    let private = dir.path().join("private");
    let base = Store::new(data.clone(), 1024 * 1024);

    // Invalid owner IDs fail closed.
    assert!(matches!(
        base.for_slice("bad/id/here"),
        Err(StoreError::OwnershipDenied(_))
    ));
    assert!(matches!(
        base.for_slice("state"),
        Err(StoreError::OwnershipDenied(_))
    ));

    // Positive: canonical single file, dotted suffix, dynamic subdir, world prefix.
    let alpha = base.for_slice("shared/alpha").unwrap();
    alpha
        .write_json("state/alpha.json", &json!({ "v": 1 }))
        .unwrap();
    alpha
        .write_json("state/alpha.sealed.json", &json!({ "v": 2 }))
        .unwrap();
    let dyn_own = format!("alpha/{}.json", "item-1");
    alpha.write_json(&dyn_own, &json!({ "v": 3 })).unwrap();
    assert_eq!(
        alpha.read_json::<Value>("state/alpha.json").unwrap(),
        Some(json!({ "v": 1 }))
    );
    assert_eq!(
        alpha.read_json::<Value>(&dyn_own).unwrap(),
        Some(json!({ "v": 3 }))
    );

    let world = base.for_slice("directions/demo/beacon").unwrap();
    world
        .write_json("state/demo-beacon.json", &json!({ "on": true }))
        .unwrap();
    world
        .write_json("demo-beacon/log-1.json", &json!({ "ok": true }))
        .unwrap();
    assert_eq!(
        world.read_json::<Value>("state/demo-beacon.json").unwrap(),
        Some(json!({ "on": true }))
    );

    // Positive: dedicated private slice directory allows flat .json files only.
    let priv_alpha = Store::open_private_slice("shared/alpha", &private, 1024 * 1024).unwrap();
    priv_alpha
        .write_json("links.json", &json!({ "links": [] }))
        .unwrap();
    assert_eq!(
        priv_alpha.read_json::<Value>("links.json").unwrap(),
        Some(json!({ "links": [] }))
    );

    // Negative: private slice rejects nested dirs, platform paths, and traversal.
    for denied in [
        "state/alpha.json",
        "state/project.json",
        "sub/links.json",
        "../beta/links.json",
        "notes.txt",
        ".hidden.json",
    ] {
        assert!(
            matches!(
                priv_alpha.write_json(denied, &json!({ "x": 1 })),
                Err(StoreError::OwnershipDenied(_))
            ),
            "private slice must reject {denied}"
        );
    }

    // Negative: foreign slice paths (literal & dynamic), prefix collisions, traversal, service files.
    let dyn_foreign = format!("state/{}.json", "beta");
    let dyn_traversal = format!("alpha/../state/{}.json", "beta");
    let dyn_service = format!("runtime/sessions/{}.json", "s1");
    for denied in [
        "state/beta.json",
        dyn_foreign.as_str(),
        dyn_traversal.as_str(),
        "beta/item.json",
        "state/alpha-extra.json",
        "state/alpha..json",
        "state/alpha/nested.json",
        "state/project.json",
        "state/project.bak.json",
        "state/installation.json",
        "state/owner-link.json",
        "state/.initialized",
        dyn_service.as_str(),
        "cache/x.json",
        "alpha/not-json.txt",
        "alpha/.json",
        "links.json",
        "/etc/passwd",
        "alpha\\..\\beta\\x.json",
    ] {
        assert_eq!(
            alpha.read_json::<Value>(denied).unwrap_err().kind(),
            ErrorKind::PermissionDenied,
            "{denied}"
        );
        let res = alpha.write_json(denied, &json!({ "evil": true }));
        assert!(
            matches!(res, Err(StoreError::OwnershipDenied(_))),
            "slice alpha must reject {denied}, got {res:?}"
        );
        assert_eq!(
            res.unwrap_err().code(),
            StoreErrorCode::OwnershipDenied,
            "error code for {denied}"
        );
    }

    // Negative: platform service stems stay blocked even when prefix matches a stem.
    let proj_slice = base.for_slice("shared/project").unwrap();
    assert!(matches!(
        proj_slice.write_json("state/project.json", &json!({})),
        Err(StoreError::OwnershipDenied(_))
    ));
    let proj_tools = base.for_slice("shared/project-tools").unwrap();
    proj_tools
        .write_json("state/project-tools.json", &json!({ "ok": true }))
        .unwrap();

    // Negative: world slice cannot write sibling world or bare slug file.
    assert!(matches!(
        world.write_json("state/demo.json", &json!({})),
        Err(StoreError::OwnershipDenied(_))
    ));
    assert!(matches!(
        world.write_json("state/demo-other.json", &json!({})),
        Err(StoreError::OwnershipDenied(_))
    ));

    // Negative: reserved top-level dir cannot be used as dynamic subdir.
    let state_slice = base.for_slice("shared/state").unwrap();
    assert!(matches!(
        state_slice.write_json("state/foreign.json", &json!({})),
        Err(StoreError::OwnershipDenied(_))
    ));
    assert!(matches!(
        Store::open_private_slice("shared/state", &private, 1024),
        Err(StoreError::OwnershipDenied(_))
    ));
    assert!(!data.join("state/beta.json").exists());
    assert!(!data.join("state/project.json").exists());
}

#[test]
fn slice_store_rejects_data_root_subdirectories_and_overlapping_private_roots() {
    let dir = TempDir::new("slice-root-isolation");
    let data = dir.path().join("data");
    let nested_alpha = data.join("alpha");
    let base = Store::new(data.clone(), 1024 * 1024);

    // Using Store::scoped sets ACTIVE_STORE without mutating global env vars.
    base.scoped(|| {
        // Strict subdirectory of data root (e.g., sibling slice directory) must be refused.
        assert!(matches!(
            Store::new(data.join("beta"), 1024 * 1024).for_slice("shared/alpha"),
            Err(StoreError::OwnershipDenied(_))
        ));
        // Symmetric private-root overlap: private_root inside data root.
        assert!(matches!(
            Store::open_private_slice("shared/alpha", &data.join("priv"), 1024 * 1024),
            Err(StoreError::OwnershipDenied(_))
        ));
        // Symmetric private-root overlap: parent of data root (ancestor overlap).
        assert!(matches!(
            Store::open_private_slice("shared/alpha", dir.path(), 1024 * 1024),
            Err(StoreError::OwnershipDenied(_))
        ));
        // Exact target match: ACTIVE_STORE = .../data/alpha, private_root = .../data.
        Store::new(nested_alpha.clone(), 1024 * 1024).scoped(|| {
            assert!(matches!(
                Store::open_private_slice("shared/alpha", &data, 1024 * 1024),
                Err(StoreError::OwnershipDenied(_))
            ));
        });
        // Symlinked private_root is rejected.
        #[cfg(unix)]
        {
            let real_priv = dir.path().join("real-priv");
            let link_priv = dir.path().join("link-priv");
            fs::create_dir_all(&real_priv).unwrap();
            std::os::unix::fs::symlink(&real_priv, &link_priv).unwrap();
            assert!(matches!(
                Store::open_private_slice("shared/alpha", &link_priv, 1024 * 1024),
                Err(StoreError::Io(_))
            ));
        }
    });

    // Also refuses default target/local-data overlap even when APP_DATA_DIR is unset.
    assert!(matches!(
        Store::open_private_slice("shared/alpha", Path::new("target/local-data"), 1024),
        Err(StoreError::OwnershipDenied(_))
    ));
}

#[test]
fn i3_1_fair_budget_prevents_starvation_across_root_dirs() {
    let policy = RetentionPolicy::default();
    let old_temp = Duration::from_secs(3600);
    let old_cache = super::retention::DEFAULT_CACHE_AGE + Duration::from_secs(3600);
    let old_diag = super::retention::DEFAULT_ROTATED_DIAGNOSTICS_AGE + Duration::from_secs(3600);
    let now = SystemTime::now();

    // Case 1: 250 fresh files in cache/ must not starve state/, inbox/, or diagnostics/.
    let t1 = TempDir::new("i3-1-cache-bloat");
    let d1 = t1.path().join("data");
    for i in 0..250u32 {
        let p = d1.join(format!("cache/fresh-{i}.bin"));
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, b"fresh").unwrap();
    }
    write_aged(&d1.join("state/.project.json.tmp-111-1"), b"tmp", old_temp);
    write_aged(&d1.join("inbox/.agent.json.tmp-111-2"), b"tmp", old_temp);
    write_aged(&d1.join("diagnostics/server.log.1"), b"oldlog", old_diag);
    let r1 =
        super::retention::run_controlled_cleanup_with_cap(&d1, None, &policy, now, 200).unwrap();
    assert!(r1.scan_truncated);
    assert!(!d1.join("state/.project.json.tmp-111-1").exists());
    assert!(!d1.join("inbox/.agent.json.tmp-111-2").exists());
    assert!(!d1.join("diagnostics/server.log.1").exists());

    // Case 2: 250 fresh files in diagnostics/ must not starve cache/ or state/.
    let t2 = TempDir::new("i3-1-diag-bloat");
    let d2 = t2.path().join("data");
    for i in 0..250u32 {
        let p = d2.join(format!("diagnostics/fresh-{i}.log"));
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, b"fresh").unwrap();
    }
    write_aged(&d2.join("cache/old.bin"), b"oldcache", old_cache);
    write_aged(&d2.join("state/.project.json.tmp-222-1"), b"tmp", old_temp);
    let r2 =
        super::retention::run_controlled_cleanup_with_cap(&d2, None, &policy, now, 200).unwrap();
    assert!(r2.scan_truncated);
    assert!(!d2.join("cache/old.bin").exists());
    assert!(!d2.join("state/.project.json.tmp-222-1").exists());

    // Case 3: 250 files in aaa-bulk/ and zzz-bulk/ must not starve state/, inbox/, diagnostics/, or cache/.
    let t3 = TempDir::new("i3-1-bulk-bloat");
    let d3 = t3.path().join("data");
    for dir in ["aaa-bulk", "zzz-bulk"] {
        for i in 0..250u32 {
            let p = d3.join(format!("{dir}/blob-{i}.dat"));
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, b"bulk").unwrap();
        }
    }
    write_aged(&d3.join("state/.project.json.tmp-333-1"), b"tmp", old_temp);
    write_aged(&d3.join("inbox/.agent.json.tmp-333-2"), b"tmp", old_temp);
    write_aged(&d3.join("diagnostics/server.log.1"), b"oldlog", old_diag);
    write_aged(&d3.join("cache/old.bin"), b"oldcache", old_cache);
    let r3 =
        super::retention::run_controlled_cleanup_with_cap(&d3, None, &policy, now, 200).unwrap();
    assert!(r3.scan_truncated);
    assert!(!d3.join("state/.project.json.tmp-333-1").exists());
    assert!(!d3.join("inbox/.agent.json.tmp-333-2").exists());
    assert!(!d3.join("diagnostics/server.log.1").exists());
    assert!(!d3.join("cache/old.bin").exists());
}

#[test]
fn i3_r1_cleanup_keeps_aged_root_cache_dir_and_removes_empty_nested_cache_dir() {
    let tmp = TempDir::new("i3-r1-cache-root");
    let data = tmp.path().join("data");
    let cache_root = data.join("cache");
    let nested_old = cache_root.join("nested-old");
    fs::create_dir_all(&nested_old).unwrap();

    let old_cache = super::retention::DEFAULT_CACHE_AGE + Duration::from_secs(3600);
    let old_mtime = SystemTime::now() - old_cache;
    write_aged(&nested_old.join("stale.bin"), b"nested-stale", old_cache);
    File::open(&nested_old)
        .unwrap()
        .set_modified(old_mtime)
        .unwrap();
    File::open(&cache_root)
        .unwrap()
        .set_modified(old_mtime)
        .unwrap();

    let policy = RetentionPolicy::default();
    let report = super::retention::run_controlled_cleanup_with_cap(
        &data,
        None,
        &policy,
        SystemTime::now(),
        100,
    )
    .unwrap();
    assert_eq!(report.removed_cache_files, 1);
    assert!(
        !nested_old.exists(),
        "empty aged nested cache subdir should be removed"
    );
    assert!(
        cache_root.is_dir(),
        "root data_dir/cache must never be removed"
    );
}

#[test]
fn maintenance_of_a_full_quota_takes_the_oldest_leftovers_and_keeps_the_rest() {
    let tmp = TempDir::new("i3-recovery-maintain");
    let data = tmp.path().join("data");
    let priv_dir = tmp.path().join("private");
    fs::create_dir_all(&priv_dir).unwrap();
    let store = Store::new(data.clone(), 4096).with_private_dir(priv_dir.clone());
    store
        .write_held("state/project.json", &string_of_json_len(150))
        .unwrap();
    fs::write(priv_dir.join("vault.json"), b"secret").unwrap();
    let leftovers = [
        "state/.project.json.tmp-99999-1",
        "diagnostics/old.log.1",
        "cache/stale-a.bin",
    ];
    write_aged(&data.join(leftovers[0]), &[b't'; 300], DAY * 40);
    write_aged(&data.join(leftovers[1]), &[b'y'; 800], DAY * 30);
    write_aged(&data.join(leftovers[2]), &[b'x'; 2800], DAY * 15);
    // Older than all of them, and the live log is never a leftover.
    write_aged(
        &data.join("diagnostics/server.log"),
        b"active-log\n",
        DAY * 50,
    );

    let (after, _) = store.check().unwrap();
    assert_eq!(kept(&data, &leftovers), [false, false, true]);
    assert_eq!(after.freed_bytes, 1100);
    assert_eq!(after.level, super::pressure::LEVEL_OK);
    let protected = ["diagnostics/server.log", "state/project.json"];
    assert_eq!(kept(&data, &protected), [true, true]);
    assert!(priv_dir.join("vault.json").is_file());
}

#[test]
fn maintenance_takes_the_older_crash_leftover_only_and_keeps_the_queue() {
    let tmp = TempDir::new("i3-2-queue-maintain");
    let data = tmp.path().join("data");
    let store = Store::new(data.clone(), 4096);
    let inbox = store.for_slice("shared/inbox").unwrap();
    let queue = json!({ "pending": [{ "id": "msg-1", "task": "keep-queue-intact" }] });
    inbox.write_json("inbox/agent-1.json", &queue).unwrap();
    let leftovers = [
        "inbox/.agent-1.json.tmp-777-1",
        "team-log/.entry-1.json.tmp-777-2",
    ];
    let hour = DAY / 24;
    write_aged(&data.join(leftovers[0]), &[b'q'; 1800], hour);
    write_aged(&data.join(leftovers[1]), &[b'l'; 1800], hour * 3);
    // A temp still in flight, and old files that their names protect.
    let spared = [
        "inbox/.agent-2.json.tmp-777-99",
        "cache/inbox-keep.bin",
        "diagnostics/team-log-keep.log.1",
    ];
    write_aged(&data.join(spared[0]), b"in-flight", Duration::ZERO);
    write_aged(&data.join(spared[1]), b"keep", DAY * 30);
    write_aged(&data.join(spared[2]), b"keep", DAY * 30);

    let (after, _) = store.check().unwrap();
    assert_eq!(kept(&data, &leftovers), [true, false]);
    assert_eq!(after.freed_bytes, 1800);
    assert_eq!(after.level, super::pressure::LEVEL_OK);
    assert_eq!(kept(&data, &spared), [true, true, true]);
    assert_eq!(
        inbox.read_json::<Value>("inbox/agent-1.json").unwrap(),
        Some(queue)
    );
}

#[test]
fn i3_2_inbox_and_team_log_stale_temp_cleanup_preserves_queue_and_recovers() {
    let tmp = TempDir::new("i3-2-queue-recovery");
    let data = tmp.path().join("data");
    let priv_dir = tmp.path().join("private");
    fs::create_dir_all(&data).unwrap();
    fs::create_dir_all(&priv_dir).unwrap();

    const QUOTA: u64 = 4096;
    let store = Store::new(data.clone(), QUOTA).with_private_dir(priv_dir.clone());
    let inbox = store.for_slice("shared/inbox").unwrap();
    let team_log = store.for_slice("shared/team-log").unwrap();

    let queue_v1 = json!({
        "pending": [{ "id": "msg-1", "task": "keep-queue-intact" }]
    });
    let log_v1 = json!({ "entry": "event-1" });
    let tasks = json!({ "items": [{ "id": "t1", "status": "open" }] });
    let schedules = json!({ "jobs": [{ "id": "s1", "enabled": true }] });

    inbox.write_json("inbox/agent-1.json", &queue_v1).unwrap();
    team_log
        .write_json("team-log/entry-1.json", &log_v1)
        .unwrap();
    store.write_held("state/project.json", &tasks).unwrap();
    store
        .write_held("state/schedules.json", &schedules)
        .unwrap();
    fs::write(priv_dir.join("vault.json"), br#"{"secret":"keep"}"#).unwrap();

    // Simulate failed partial write (ENOSPC) -> must not corrupt queue or leave live temp behind.
    let err = store
        .write_json_with_writer(
            "inbox/agent-1.json",
            &json!({ "corrupt": true }),
            |tmp, _dest, _| {
                fs::write(tmp, br#"{"partial":"#)?;
                Err(io::Error::new(
                    io::ErrorKind::StorageFull,
                    "simulated ENOSPC",
                ))
            },
        )
        .unwrap_err();
    assert!(matches!(err, StoreError::Quota), "got {err:?}");
    assert!(
        fs::read_dir(data.join("inbox"))
            .unwrap()
            .filter_map(Result::ok)
            .all(|e| !e.file_name().to_string_lossy().contains(".tmp-")),
        "failed ENOSPC write must not leave .tmp-* files in inbox/"
    );
    assert_eq!(
        inbox.read_json::<Value>("inbox/agent-1.json").unwrap(),
        Some(queue_v1.clone())
    );

    // Seed aged crash leftovers + fresh in-flight temp + protected-name files in cache/diagnostics.
    let old_temp = Duration::from_secs(3600);
    let old_cache = super::retention::DEFAULT_CACHE_AGE + Duration::from_secs(3600);
    let old_diag = super::retention::DEFAULT_ROTATED_DIAGNOSTICS_AGE + Duration::from_secs(3600);
    let pid = std::process::id();
    let fresh_inbox_tmp = data
        .join("inbox")
        .join(format!(".agent-2.json.tmp-{pid}-99"));
    write_aged(
        &data.join("inbox/.agent-1.json.tmp-777-1"),
        &[b'q'; 1700],
        old_temp,
    );
    write_aged(
        &data.join("team-log/.entry-1.json.tmp-777-2"),
        &[b'l'; 1700],
        old_temp,
    );
    fs::write(&fresh_inbox_tmp, b"in-flight").unwrap();
    write_aged(&data.join("cache/inbox-keep.bin"), b"keep", old_cache);
    write_aged(
        &data.join("diagnostics/team-log-keep.log.1"),
        b"keep",
        old_diag,
    );

    let before = store.pressure().unwrap();
    assert!(
        before.level == super::pressure::LEVEL_WARNING
            || before.level == super::pressure::LEVEL_CRITICAL,
        "expected pressure warning/critical, got {before:?}"
    );
    let report = store.run_maintenance().unwrap();
    assert!(report.freed_bytes >= 3400, "freed={}", report.freed_bytes);
    assert!(!data.join("inbox/.agent-1.json.tmp-777-1").exists());
    assert!(!data.join("team-log/.entry-1.json.tmp-777-2").exists());
    // Protected records, fresh temp, and keyword-protected files must survive.
    assert!(fresh_inbox_tmp.is_file());
    assert!(data.join("cache/inbox-keep.bin").is_file());
    assert!(data.join("diagnostics/team-log-keep.log.1").is_file());
    assert_eq!(
        inbox.read_json::<Value>("inbox/agent-1.json").unwrap(),
        Some(queue_v1)
    );
    assert_eq!(
        team_log
            .read_json::<Value>("team-log/entry-1.json")
            .unwrap(),
        Some(log_v1)
    );
    assert_eq!(
        store.read_json::<Value>("state/project.json").unwrap(),
        Some(tasks)
    );
    assert_eq!(
        store.read_json::<Value>("state/schedules.json").unwrap(),
        Some(schedules)
    );
    assert_eq!(
        fs::read(priv_dir.join("vault.json")).unwrap(),
        br#"{"secret":"keep"}"#
    );

    // Subsequent queue write succeeds and survives reopen.
    let queue_v2 = json!({
        "pending": [
            { "id": "msg-1", "task": "keep-queue-intact" },
            { "id": "msg-2", "task": "saved-after-cleanup" }
        ]
    });
    inbox.write_json("inbox/agent-1.json", &queue_v2).unwrap();
    let reopened = Store::new(data.clone(), QUOTA).with_private_dir(priv_dir);
    let reopened_inbox = reopened.for_slice("shared/inbox").unwrap();
    assert_eq!(
        reopened_inbox
            .read_json::<Value>("inbox/agent-1.json")
            .unwrap(),
        Some(queue_v2.clone())
    );

    // Hard quota exhaustion via SliceStore returns Quota, leaves no new .tmp-*, preserves queue_v2.
    let oversized = json!({ "pending": "X".repeat(5000) });
    let q_err = reopened
        .write_held("inbox/agent-1.json", &oversized)
        .unwrap_err();
    assert!(matches!(q_err, StoreError::Quota), "got {q_err:?}");
    let inbox_temps: Vec<_> = fs::read_dir(data.join("inbox"))
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.contains(".tmp-"))
        .collect();
    assert_eq!(inbox_temps, vec![format!(".agent-2.json.tmp-{pid}-99")]);
    assert_eq!(
        reopened_inbox
            .read_json::<Value>("inbox/agent-1.json")
            .unwrap(),
        Some(queue_v2)
    );
}

// ---------------------------------------------------------------------------
// Cleanup under pressure: the oldest files first, and only as many as needed
// ---------------------------------------------------------------------------

const DAY: Duration = Duration::from_secs(86400);

/// Which of the files are still there.
fn kept(root: &Path, files: &[&str]) -> Vec<bool> {
    files.iter().map(|rel| root.join(rel).exists()).collect()
}

#[test]
fn a_write_removes_only_the_oldest_file_that_makes_room() {
    let files = ["cache/a/one.bin", "cache/b/two.bin", "cache/c/three.bin"];
    // Both ways round, so that the order of the walk cannot give the answer by chance.
    for (ages, expected) in [
        ([30, 20, 10], [false, true, true]),
        ([10, 20, 30], [true, true, false]),
    ] {
        let tmp = TempDir::new("oldest-write");
        let root = tmp.path().join("data");
        for (rel, age) in files.iter().zip(ages) {
            write_aged(&root.join(rel), &[b'c'; 100], DAY * age);
        }
        // 300 used, 150 to write, quota 400: one file of 100 is enough.
        Store::new(root.clone(), 400)
            .write_held("state/ship.json", &string_of_json_len(150))
            .unwrap();
        assert_eq!(kept(&root, &files), expected, "ages {ages:?}");
    }
}

#[test]
fn maintenance_stops_as_soon_as_the_level_is_ok() {
    let tmp = TempDir::new("oldest-maintain");
    let root = tmp.path().join("data");
    let store = Store::new(root.clone(), 1000);
    for n in 0..6 {
        store
            .write_held(&format!("state/doc-{n}.json"), &string_of_json_len(100))
            .unwrap();
    }
    let files = ["cache/a/one.bin", "cache/b/two.bin", "cache/c/three.bin"];
    for (rel, age) in files.iter().zip([10, 30, 20]) {
        write_aged(&root.join(rel), &[b'c'; 90], DAY * age);
    }
    // 870 of 1000: a little over the warning threshold, one file of 90 takes it below.
    let (after, _) = store.check().unwrap();
    assert_eq!(kept(&root, &files), [true, false, true]);
    assert_eq!(after.freed_bytes, 90);
    assert_eq!(after.level, super::pressure::LEVEL_OK);
}

#[test]
fn age_decides_before_the_kind_of_file() {
    let tmp = TempDir::new("oldest-kind");
    let root = tmp.path().join("data");
    let files = ["cache/old.bin", "state/.ship.json.tmp-42-1"];
    write_aged(&root.join(files[0]), &[b'c'; 100], DAY * 30);
    write_aged(&root.join(files[1]), &[b't'; 100], DAY / 24);
    Store::new(root.clone(), 300)
        .write_held("state/ship.json", &string_of_json_len(150))
        .unwrap();
    assert_eq!(kept(&root, &files), [false, true]);
}

#[cfg(unix)]
#[test]
fn a_file_that_cannot_be_removed_frees_nothing_and_the_next_oldest_goes() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = TempDir::new("oldest-locked");
    let root = tmp.path().join("data");
    let files = ["cache/a/one.bin", "cache/b/two.bin", "cache/c/three.bin"];
    for (rel, age) in files.iter().zip([30, 20, 10]) {
        write_aged(&root.join(rel), &[b'c'; 100], DAY * age);
    }
    let locked = root.join("cache/a");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o500)).unwrap();
    let written =
        Store::new(root.clone(), 400).write_held("state/ship.json", &string_of_json_len(150));
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
    written.unwrap();
    assert_eq!(kept(&root, &files), [true, false, true]);
}

#[test]
fn headroom_frees_only_what_it_is_short_of() {
    let tmp = TempDir::new("oldest-headroom");
    let root = tmp.path().join("data");
    let files = ["cache/a/one.bin", "cache/b/two.bin", "cache/c/three.bin"];
    for (rel, age) in files.iter().zip([10, 20, 30]) {
        write_aged(&root.join(rel), &[b'c'; 100], DAY * age);
    }
    // 300 used and a reserve of 100 by the floor of a tenth: 600 are free, 650 are asked for.
    let room = Store::new(root.clone(), 1000).ensure_headroom(650).unwrap();
    assert_eq!(room.available_bytes, 700);
    assert_eq!(kept(&root, &files), [true, true, false]);
}

#[test]
fn a_full_cleanup_leaves_what_is_inside_a_git_folder() {
    let tmp = TempDir::new("git-tree");
    let root = tmp.path().join("data");
    // The same name, old enough both times: one is an agent's file in a working copy.
    let files = [
        "task-copies/git/copies/t1/.draft.md.tmp-4242-1",
        "task-copies/.draft.md.tmp-4242-1",
    ];
    for rel in files {
        write_aged(&root.join(rel), b"draft", DAY);
    }
    let report = Store::new(root.clone(), 1024 * 1024)
        .run_maintenance()
        .unwrap();
    assert_eq!(kept(&root, &files), [true, false]);
    assert_eq!(report.removed_temp_files, 1);
}

/// A walk that ran out of time says nothing: the last finished one stands, and before the first one only
/// the disk's free space decides.
#[test]
fn an_unfinished_measure_is_not_an_answer() {
    let slow = |on: bool| super::retention::TEST_BUDGET.set(on.then_some(Duration::ZERO));
    let tmp = TempDir::new("unfinished");
    let data = tmp.path().join("data");
    fs::create_dir_all(data.join("state")).unwrap();
    fs::write(data.join("state/a.bin"), [0u8; 100]).unwrap();

    slow(true);
    let store = Store::new(data.clone(), 1 << 20);
    let first = store.ensure_headroom(1000).unwrap();
    assert!(first.available_bytes > 0, "{first:?}");
    assert_eq!(store.pressure().unwrap().level, "ok");

    slow(false);
    let finished = store.headroom().unwrap();
    assert_eq!(finished.total_used_bytes, 100);

    slow(true);
    assert_eq!(store.headroom().unwrap(), finished);
    store.ensure_headroom(1000).unwrap();
    assert_eq!(store.pressure().unwrap().level, "ok");
    slow(false);
}

/// A ship past its limit still says what happened: a record is held back by the disk alone, a file by the quota.
#[test]
fn a_record_is_written_past_the_quota_and_a_file_is_not() {
    let tmp = TempDir::new("record-past-quota");
    let store = Store::new(tmp.path().join("data"), 16);
    let value = json!({ "text": "x".repeat(100) });
    store.write_json("state/project.json", &value).unwrap();
    assert!(matches!(
        store.write_held("state/file.json", &value),
        Err(StoreError::Quota)
    ));
    assert_eq!(
        store.read_json::<Value>("state/project.json").unwrap(),
        Some(value)
    );
}

#[test]
fn the_disk_alone_holds_back_a_launch() {
    let tmp = TempDir::new("disk-has");
    let store = Store::new(tmp.path().join("data"), 1);
    assert!(store.disk_has(4096));
    assert!(!store.disk_has(u64::MAX));
}

#[test]
fn room_asked_for_and_not_had_is_reported_until_it_is_there() {
    let tmp = TempDir::new("short-of-room");
    let store = Store::new(tmp.path().join("data"), 1 << 20);
    assert!(store.storage_shortfall().is_none());
    store.short_of_room(100);
    let (needed, room) = store.storage_shortfall().expect("reported");
    assert_eq!(needed, room.available_bytes + 100);
}
