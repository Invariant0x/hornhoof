// PORT: a profile home is named from the granted folder's real path, never from the configured one, so the
// runtime store and the staging folders find it under one name (on a Mac `/var/…` is `/private/var/…`).
use super::*;
use std::{env, path::PathBuf, process::Command};

const CHILD: &str = "HORNHOOF_PROFILES_TEST_ROOT";

fn profile(id: &str, kind: &str) -> Profile {
    Profile {
        id: id.into(),
        name: id.into(),
        kind: kind.into(),
        calls: 0,
        limit: 0,
        week: 0,
        confirmed: None,
    }
}

#[test]
fn a_profile_home_is_named_by_the_granted_folders_real_path_not_by_a_link_in_the_setting() {
    let Some(root) = env::var_os(CHILD).map(PathBuf::from) else {
        let temp = super::super::super::resources().temp("profiles").unwrap();
        temp.create_dir_all("real", 0o700).unwrap();
        std::os::unix::fs::symlink(temp.join("real").unwrap(), temp.join("link").unwrap()).unwrap();
        let link = temp.join("link").unwrap();
        let run = Command::new(env::current_exe().unwrap())
            .arg("--exact")
            .arg(std::thread::current().name().unwrap())
            .env_clear()
            .env(CHILD, temp.path())
            .env("HOME", temp.path())
            .env("TMPDIR", temp.path())
            .env("APP_DATA_DIR", &link)
            .env("HORNHOOF_PRIVATE_DIR", &link)
            .output()
            .unwrap();
        assert!(
            run.status.success(),
            "{}{}",
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        );
        return;
    };
    let real = root.join("real").join("provider");
    let claude = target_for(&profile("p1", "claude")).unwrap();
    assert_eq!(claude.home, real.join("claude").join("p1"));
    let plan = target_for(&profile("main", "plan")).unwrap();
    assert_eq!(plan.home, real.join("codex"));
    for home in [&claude.home, &plan.home] {
        assert!(!home.starts_with(root.join("link")), "{}", home.display());
        assert!(granted(home).is_some(), "{}", home.display());
    }
    assert_eq!(private().unwrap().path(), real);
    assert_eq!(data().unwrap().path(), real);
}

// F45 (2d): the profiles file has no lock of its own, and its writers read it, change it and write it whole.
// Two of them at the same moment, on two threads, must not lose each other's change.
const RACE: &str = "HORNHOOF_PROFILES_RACE_ROOT";

/// `Some` in the child process (a data folder of its own, with the one confirmed profile `pa1` in the file);
/// `None` in the parent, once the child passed.
fn race_child() -> Option<PathBuf> {
    if let Some(root) = env::var_os(RACE) {
        let mut one = profile("pa1", "plan");
        one.confirmed = Some(true);
        save(&Meta {
            active: "pa1".into(),
            profiles: vec![one],
        })
        .unwrap();
        return Some(PathBuf::from(root));
    }
    let temp = super::super::super::resources()
        .temp("profiles-race")
        .unwrap();
    let run = Command::new(env::current_exe().unwrap())
        .arg("--exact")
        .arg(std::thread::current().name().unwrap())
        .env_clear()
        .env(RACE, temp.path())
        .env("HOME", temp.path())
        .env("TMPDIR", temp.path())
        .env("APP_DATA_DIR", temp.path())
        .env("HORNHOOF_PRIVATE_DIR", temp.path())
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    None
}

fn row_pa1() -> Profile {
    load()
        .unwrap()
        .profiles
        .into_iter()
        .find(|p| p.id == "pa1")
        .unwrap()
}

#[test]
fn profiles_marked_from_four_threads_are_all_kept() {
    if race_child().is_none() {
        return;
    }
    const IDS: [&str; 4] = ["pa2", "pa3", "pa4", "pa5"];
    for round in 0..50 {
        save(&Meta {
            active: "main".into(),
            profiles: IDS.map(|id| profile(id, "plan")).to_vec(),
        })
        .unwrap();
        let threads = IDS.map(|id| std::thread::spawn(move || mark_confirmed(id).unwrap()));
        for thread in threads {
            thread.join().unwrap();
        }
        let after = load().unwrap().profiles;
        for id in IDS {
            let row = after.iter().find(|p| p.id == id).unwrap();
            assert_eq!(
                row.confirmed,
                Some(true),
                "a mark was lost in round {round}"
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_change_of_the_file_and_marks_at_the_same_time_lose_neither() {
    if race_child().is_none() {
        return;
    }
    let ids: Vec<_> = (0..100).map(|n| format!("pb{n}")).collect();
    let mut m = load().unwrap();
    for id in &ids {
        m.profiles.push(Profile {
            confirmed: Some(false),
            ..profile(id, "plan")
        });
    }
    m.profiles[0].confirmed = Some(true);
    save(&m).unwrap();
    let marked = ids.clone();
    let marking = tokio::task::spawn_blocking(move || {
        for id in &marked {
            mark_confirmed(id).unwrap();
        }
    });
    let mut draft = None;
    for n in 0..50 {
        let body = json!({"action": "rename", "id": "pa1", "name": format!("Name {n}")});
        change(&body, &mut draft, &Runtime::default(), false)
            .await
            .unwrap();
    }
    marking.await.unwrap();
    assert_eq!(row_pa1().name, "Name 49", "a change was lost");
    let after = load().unwrap().profiles;
    assert!(
        after.iter().all(|p| p.confirmed == Some(true)),
        "a mark was lost"
    );
    assert!(
        mark_confirmed("pa9").is_err(),
        "a profile that is not there"
    );
}

/// A file written when turns were counted against a weekly limit opens and its spent limit holds no turn back. A
/// turn on a confirmed profile writes nothing; the next change writes zeros in the fields a 2.0.24 requires.
#[tokio::test]
async fn an_old_count_and_limit_hold_nothing_back_and_are_written_as_zeros() {
    if race_child().is_none() {
        return;
    }
    let week = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
        / 604_800;
    let spent = |id: &str| {
        json!({"id": id, "name": id, "kind": "plan", "calls": 7, "limit": 7, "week": week,
            "confirmed": true})
    };
    let old = json!({"active": "pa1", "profiles": [spent("main"), spent("pa1")]}).to_string();
    data().unwrap().write(META, old.as_bytes(), 0o600).unwrap();
    mark_confirmed("pa1").unwrap();
    assert_eq!(data().unwrap().read(META).unwrap(), old.as_bytes());
    let body = json!({"action": "rename", "id": "pa1", "name": "Renamed"});
    change(&body, &mut None, &Runtime::default(), false)
        .await
        .unwrap();
    let written: Value = serde_json::from_slice(&data().unwrap().read(META).unwrap()).unwrap();
    for row in written["profiles"].as_array().unwrap() {
        assert_eq!(
            [&row["calls"], &row["limit"], &row["week"]],
            [&json!(0), &json!(0), &json!(0)]
        );
    }
}

// F98: a sign-in that renews itself on use is written where it goes and nothing is run with it: a client started here
// would leave the copy it came from dead.
#[tokio::test]
async fn a_moved_codex_sign_in_is_written_without_running_the_client() {
    const MOVE: &str = "HORNHOOF_PROFILES_MOVE_ROOT";
    let Some(root) = env::var_os(MOVE).map(PathBuf::from) else {
        let temp = super::super::super::resources()
            .temp("profiles-move")
            .unwrap();
        temp.create_dir_all("bin", 0o700).unwrap();
        // The fake renews the token it is run with, as Codex does.
        let fake = "#!/bin/sh\necho rotated > \"$CODEX_HOME/auth.json\"\n";
        temp.write("bin/codex", fake.as_bytes(), 0o700).unwrap();
        let path = format!("{}:/usr/bin:/bin", temp.join("bin").unwrap().display());
        let run = Command::new(env::current_exe().unwrap())
            .arg("--exact")
            .arg(std::thread::current().name().unwrap())
            .env_clear()
            .env(MOVE, temp.path())
            .env("HOME", temp.path())
            .env("TMPDIR", temp.path())
            .env("PATH", path)
            .env("APP_DATA_DIR", temp.path())
            .env("HORNHOOF_PRIVATE_DIR", temp.path())
            .output()
            .unwrap();
        assert!(
            run.status.success(),
            "{}{}",
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        );
        return;
    };
    let runtime = Runtime::default();
    let token = "{\"tokens\":{\"refresh\":\"one\"}}";
    // A 2.0.24 sends `limit` with the sign-in it moves.
    let order = json!({"action":"put","id":"pab2","kind":"plan","name":"Codex","limit":7,
        "files":{"auth.json":token}});
    transfer::put(&order, &runtime).await.unwrap();
    let home = target_for(&profile("pab2", "plan")).unwrap().home;
    assert!(home.starts_with(root.canonicalize().unwrap()));
    assert_eq!(
        std::fs::read_to_string(home.join("auth.json")).unwrap(),
        token
    );
    let taken = transfer::take("pab2", &runtime).await.unwrap();
    assert_eq!(taken["files"]["auth.json"], token);
    let stray =
        json!({"action":"put","id":"pab3","kind":"plan","name":"x","files":{"config.toml":"a"}});
    assert!(transfer::put(&stray, &runtime).await.is_err());
    assert!(!target_for(&profile("pab3", "plan")).unwrap().home.exists());
}

#[test]
fn a_subscription_not_probed_yet_stays_listed_while_its_program_is_awaited() {
    let meta = Meta {
        active: "waits".into(),
        profiles: vec![
            profile("waits", "claude"),
            profile("unknown", "codex_api"),
            // A full reinstall over an old ship's data: verified before, listed while the program is fetched.
            Profile {
                confirmed: Some(true),
                ..profile("verified", "claude")
            },
            Profile {
                confirmed: Some(false),
                ..profile("out", "claude")
            },
        ],
    };
    let view = view_with(&meta, None, |p| p.kind == "claude");
    assert_eq!(view["active"], "waits");
    let ids: Vec<_> = view["profiles"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|row| row["id"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(ids, ["waits", "verified"]);
}

#[tokio::test]
async fn a_program_that_could_not_be_fetched_is_what_the_work_is_told() {
    const UNFETCHED: &str = "HORNHOOF_PROFILES_UNFETCHED_ROOT";
    if env::var_os(UNFETCHED).is_none() {
        let temp = super::super::super::resources()
            .temp("profiles-unfetched")
            .unwrap();
        let run = Command::new(env::current_exe().unwrap())
            .arg("--exact")
            .arg(std::thread::current().name().unwrap())
            .env_clear()
            .env(UNFETCHED, temp.path())
            .env("HOME", temp.path())
            .env("TMPDIR", temp.path())
            .env("APP_DATA_DIR", temp.path())
            .env("HORNHOOF_PRIVATE_DIR", temp.path())
            .output()
            .unwrap();
        assert!(
            run.status.success(),
            "{}{}",
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        );
        return;
    }
    save(&Meta {
        active: "pab1".into(),
        profiles: vec![profile("pab1", "claude")],
    })
    .unwrap();
    let failed = async |_| Err("client_update_download");
    let told = settle_with("pab1", &Runtime::default(), failed).await;
    assert_eq!(told, Err("client_update_download"));
}
