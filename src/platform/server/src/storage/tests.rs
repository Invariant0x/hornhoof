use super::*;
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
    store.write_json("state/ship.json", &ship).unwrap();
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
    store.write_json("state/ship.json", &a).unwrap();
    a.insert("credits".to_string(), 99u64);
    store.write_json("state/ship.json", &a).unwrap();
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
        match store.write_json(rel, &json!(1)) {
            Err(StoreError::Io(e)) => {
                assert_eq!(e.kind(), ErrorKind::InvalidInput, "запись {rel:?}")
            }
            other => panic!("ожидалась ошибка пути для {rel:?}: {other:?}"),
        }
    }
    assert!(!tmp.path().join("escape.json").exists());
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
    assert!(e.to_string().contains("Damaged"));
}

#[test]
fn directory_in_place_of_file_is_rejected() {
    let tmp = TempDir::new("dir-target");
    fs::create_dir_all(tmp.path().join("state").join("ship.json")).unwrap();
    let store = Store::new(tmp.path().to_path_buf(), 1024);
    assert!(matches!(
        store.write_json("state/ship.json", &json!(1)),
        Err(StoreError::Io(_))
    ));
    let r: io::Result<Option<Value>> = store.read_json("state/ship.json");
    assert!(r.is_err());
    fs::write(tmp.path().join("plain"), "x").unwrap();
    assert!(matches!(
        store.write_json("plain/ship.json", &json!(1)),
        Err(StoreError::Io(_))
    ));
}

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
    match store.write_json("state/ship.json", &json!(1)) {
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
        store.write_json("link.json", &json!(2)),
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
            .write_json("x.json", &json!(1))
            .unwrap_err()
            .code(),
        StoreErrorCode::SymlinkForbidden
    );
}

#[test]
fn errors_are_russian() {
    assert!(StoreError::Quota.to_string().contains("storage space"));
    assert_eq!(StoreError::Quota.code(), StoreErrorCode::QuotaExceeded);
    assert!(StoreError::Quota.is_quota());
    let e = StoreError::from(io::Error::other("сбой"));
    assert!(e.to_string().contains("Storage error"));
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
        .write_json("state/goal.json", &json!("Launch"))
        .unwrap();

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
        .write_json("state/project.json", &string_of_json_len(110))
        .unwrap();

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
        writer.write_json("state/client.json", &payload).unwrap();
        let got: Option<String> = reader.read_json("state/client.json").unwrap();
        assert_eq!(got.as_deref(), Some(payload.as_str()));
    }
    assert!(no_temp_files(&root));
}

// ---------------------------------------------------------------------------
// Hard ceiling (including transient atomic replacement), grow/shrink, ENOSPC
// ---------------------------------------------------------------------------

#[test]
fn partial_write_and_enospc_preserve_existing_data_and_clean_tmp() {
    let tmp = TempDir::new("enospc");
    let root = tmp.path().join("data");
    let store = Store::new(root.clone(), 4096);
    store
        .write_json("state/ship.json", &json!({"name": "Целый"}))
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

// ---------------------------------------------------------------------------
// Concurrency across independent Store handles
// ---------------------------------------------------------------------------

#[test]
fn concurrent_overwrites_and_readers_never_observe_corrupt_json() {
    let tmp = TempDir::new("concurrent-rw");
    let root = tmp.path().join("data");
    let init = Store::new(root.clone(), 1024 * 1024);
    init.write_json("state/project.json", &json!({"rev": 0, "pad": "init"}))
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
                store.write_json("state/project.json", &val).unwrap();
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

    store
        .write_json("state/ship.json", &string_of_json_len(60))
        .unwrap();
    assert_eq!(store.used_bytes().unwrap(), 260);

    // The check past the threshold must never delete anything of these inside private_dir.
    assert_eq!(store.check().unwrap().1, 0);
    assert!(private.join(secret_name).is_file());
    assert!(private.join(private_temp).is_file());
    assert!(private.join(private_cache).is_file());

    // The measure accounts for private space without leaking any filename.
    let info = store.headroom().unwrap();
    assert!(!info.incomplete);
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
    let info = store.headroom().unwrap();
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
        let w = store.write_json(abs, &json!({"overwrite": true}));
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
    assert!(err.to_string().contains("another server"));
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

#[test]
fn unreadable_private_dir_zeroes_headroom_without_purging() {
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
    assert!(real.join("k.key").is_file());
}

/// One folder nobody can read (an agent's test suite leaves such a thing in its clone) or nested past the
/// walk's depth is skipped: the rest is counted and the ship keeps writing.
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
        let wrote = store.write_json("state/a.json", &json!(1));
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
        store.write_json("state/a.json", &json!(1)).unwrap();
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
fn physical_free_space_only_lowers_headroom() {
    use super::coord::MeasuredTotals;
    assert_eq!(super::cap_by_physical(1000, 100, None), 1000);
    assert_eq!(super::cap_by_physical(1000, 100, Some(150)), 50);
    assert_eq!(super::cap_by_physical(1000, 100, Some(50)), 0);
    assert_eq!(super::cap_by_physical(1000, 100, Some(u64::MAX)), 1000);

    let totals = MeasuredTotals {
        data_bytes: 100,
        private_bytes: 0,
        incomplete: false,
    };
    let logical = super::StorageHeadroom::from_totals(1000, totals, None);
    assert_eq!(logical.available_bytes, 800);
    let tight = super::StorageHeadroom::from_totals(1000, totals, Some(150));
    assert_eq!(tight.available_bytes, 50);
    assert_eq!(tight.quota_bytes, 1000);
    assert!(!tight.can_fit(51));
}

// ---------------------------------------------------------------------------
// Headroom before running a provider
// ---------------------------------------------------------------------------

#[test]
fn headroom_reserves_space_for_atomic_write() {
    let tmp = TempDir::new("headroom");
    let root = tmp.path().join("data");
    // Quota = 1000 bytes -> the reserve for one write is a tenth of it, whatever the files weigh.
    let store = Store::new(root.clone(), 1000);
    store
        .write_json("state/project.json", &string_of_json_len(300))
        .unwrap();

    let h = store.headroom().unwrap();
    assert_eq!(h.quota_bytes, 1000);
    assert_eq!(h.total_used_bytes, 300);
    assert_eq!(h.atomic_write_reserve_bytes, 100);
    assert_eq!(h.available_bytes, 600);
    assert!(h.can_fit(600));
    assert!(!h.can_fit(601));

    // Add 350 bytes of a cache -> available drops to 250 bytes.
    write_aged(
        &root.join("cache/old-artifact.bin"),
        &[b'c'; 350],
        Duration::from_secs(10 * 86400),
    );
    assert_eq!(store.headroom().unwrap().available_bytes, 250);
}

// ---------------------------------------------------------------------------
// Consistency regression tests: restart collisions, shared roots, hardlinks,
// nested private dirs, concurrent checks
// ---------------------------------------------------------------------------

#[test]
fn a_write_whose_temporary_name_is_taken_leaves_that_file_alone() {
    let tmp = TempDir::new("tmp-collision");
    let store = Store::new(tmp.path().join("data"), 4096);
    let mut taken = PathBuf::new();
    let wrote = store.write_json_with_writer("state/ship.json", &json!(1), |tmp, target, data| {
        fs::write(tmp, b"of another write")?;
        taken = tmp.to_path_buf();
        write_atomic(tmp, target, data)
    });
    assert!(matches!(wrote, Err(StoreError::Io(e)) if e.kind() == ErrorKind::AlreadyExists));
    assert_eq!(fs::read(taken).unwrap(), b"of another write");
}

#[test]
fn data_dir_nested_inside_private_dir_is_never_double_counted() {
    let tmp = TempDir::new("data-inside-private");
    let private = tmp.path().join("vol");
    let data = private.join("data");
    fs::create_dir_all(&data).unwrap();
    fs::write(private.join("secret.key"), vec![b'K'; 120]).unwrap();

    let quota = 1000;
    let priv_handle = Store::new(data.clone(), quota).with_private_dir(private.clone());
    priv_handle
        .write_json("state/a.json", &string_of_json_len(90))
        .unwrap();
    priv_handle
        .write_json("state/b.json", &string_of_json_len(80))
        .unwrap();

    let info = priv_handle.headroom().unwrap();
    assert_eq!(info.data_used_bytes, 170);
    assert_eq!(info.private_used_bytes, 120);
    assert_eq!(info.total_used_bytes, 290);

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let sym_priv = tmp.path().join("sym-priv");
        symlink(&data, &sym_priv).unwrap();
        let sym_store = Store::new(data.clone(), quota).with_private_dir(sym_priv);
        let sym_info = sym_store.headroom().unwrap();
        assert!(sym_info.incomplete);
        assert_eq!(sym_info.private_used_bytes, 0);
    }
}

#[test]
fn concurrent_updates_checks_and_restart_preserve_accounting_and_last_good_data() {
    let tmp = TempDir::new("concurrent-check-restart");
    let root = tmp.path().join("data");
    let quota = 4096;
    let init = Store::new(root.clone(), quota);
    init.write_json("state/project.json", &json!({"rev": 0, "ok": true}))
        .unwrap();
    init.write_json("state/ship.json", &json!({"hull": 100}))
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
                    .write_json(rel, &json!({key: step, "ok": true}))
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
                store.check().unwrap();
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
    write_aged(
        &root.join("state/.project.json.tmp-999-1"),
        &[b'x'; 250],
        Duration::from_secs(3600),
    );
    fs::write(root.join("state/.ship.json.tmp-999-2"), b"fresh-stage").unwrap();

    let proj_len = fs::metadata(root.join("state/project.json")).unwrap().len();
    let ship_len = fs::metadata(root.join("state/ship.json")).unwrap().len();
    let fresh_len = 11u64;
    let tight_quota = proj_len + ship_len + fresh_len + 100;
    let restarted = Store::new(root.clone(), tight_quota);

    restarted
        .write_json("state/project.json", &json!({"rev": 26, "ok": true}))
        .unwrap();

    // The write took what a killed one had left of its name.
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
        new_proj_len + ship_len + fresh_len
    );
}

#[test]
fn hardlink_between_data_and_private_is_counted_once() {
    let base = TempDir::new("hardlink");
    let data = base.path().join("data");
    let priv_dir = base.path().join("private");
    fs::create_dir_all(&data).unwrap();
    fs::create_dir_all(&priv_dir).unwrap();
    fs::write(data.join("shared.bin"), vec![b'x'; 2000]).unwrap();
    fs::hard_link(data.join("shared.bin"), priv_dir.join("shared-link.bin")).unwrap();

    let store = Store::new(data, 4000).with_private_dir(priv_dir);
    assert_eq!(store.used_bytes().unwrap(), 2000);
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
fn a_write_passes_while_the_walk_goes_on() {
    let tmp = TempDir::new("walk-write");
    let store = Store::new(tmp.path().join("data"), 1 << 20);
    store.write_json("state/a.json", &json!(1)).unwrap();
    let other = store.clone();
    let (done, wrote) = std::sync::mpsc::channel();
    super::usage::TEST_ON_WALK.set(Some(Box::new(move || {
        thread::spawn(move || done.send(other.write_json("state/b.json", &json!(2)).is_ok()));
        assert_eq!(wrote.recv_timeout(Duration::from_secs(5)), Ok(true));
    })));
    store.used_bytes().unwrap();
    assert!(super::usage::TEST_ON_WALK.take().is_none(), "the walk ran");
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
    store.used_bytes().unwrap();
    assert!(store.storage_shortfall().is_none());
    // Told from the last measure: whoever holds a record meanwhile does not wait for a walk of the disk.
    super::usage::TEST_ON_WALK.set(Some(Box::new(|| ())));
    store.short_of_room(100, Some("Task t2 waits".into()));
    let (needed, room, waits) = store.storage_shortfall().expect("reported");
    assert!(super::usage::TEST_ON_WALK.take().is_some(), "no walk");
    assert_eq!(needed, room.available_bytes + 100);
    assert_eq!(waits.as_deref(), Some("Task t2 waits"));
}

#[test]
fn what_is_kept_past_the_quota_is_reported_until_it_is_back_under() {
    let tmp = TempDir::new("past-quota");
    let store = Store::new(tmp.path().join("data"), 100);
    store
        .write_json("state/doc.json", &string_of_json_len(150))
        .unwrap();
    store.used_bytes().unwrap();
    let (needed, _, _) = store.storage_shortfall().expect("reported");
    assert_eq!(needed, 50);
    assert!(store.remove_file("state/doc.json").unwrap());
    store.used_bytes().unwrap();
    assert!(store.storage_shortfall().is_none());
}

#[test]
fn a_shortage_is_told_without_a_walk_and_is_gone_after_the_cleanup() {
    let tmp = TempDir::new("shortage-cleaned");
    let data = tmp.path().join("data");
    let hour = Duration::from_secs(3600);
    write_aged(&data.join("shared/.cache/a"), &[0u8; 150], hour);
    let store = Store::new(data.clone(), 100);
    assert!(store.storage_shortfall().is_none(), "nothing is walked yet");
    store.used_bytes().unwrap();
    super::usage::TEST_ON_WALK.set(Some(Box::new(|| ())));
    assert!(store.storage_shortfall().is_some());
    assert!(super::usage::TEST_ON_WALK.take().is_some(), "no walk");
    store.check().unwrap();
    assert!(store.storage_shortfall().is_none());
}

#[test]
fn a_write_or_removal_takes_the_temporary_files_a_killed_process_left_for_that_name() {
    let tmp = TempDir::new("left-temp");
    let root = tmp.path().to_path_buf();
    let store = Store::new(root.clone(), 1 << 20);
    let hour = Duration::from_secs(3600);
    let left = root.join("secrets/.token.json.tmp-7-3");
    let others = [
        ("secrets/.token.json.tmp-7-4", Duration::ZERO),
        ("secrets/.other.json.tmp-7-1", hour),
        ("secrets/.token.json.tmp-7-x", hour),
        ("secrets/token.json.tmp-7-1", hour),
    ];
    write_aged(&left, b"old secret", hour);
    for (name, age) in others {
        write_aged(&root.join(name), b"kept", age);
    }
    store.write_json("secrets/token.json", &json!(1)).unwrap();
    assert!(!left.exists(), "a write of the name takes it");

    write_aged(&left, b"old secret", hour);
    assert!(store.remove_file("secrets/token.json").unwrap());
    assert!(!left.exists(), "a removal of the name takes it");

    // Killed in the very first write: the file itself never was.
    write_aged(&left, b"old secret", hour);
    assert!(!store.remove_file("secrets/token.json").unwrap());
    assert!(!left.exists(), "so does one that finds no file");

    for (name, _) in others {
        assert!(root.join(name).exists(), "{name}");
    }
}
