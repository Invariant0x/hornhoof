use super::*;
use crate::aicore::tests::Stand;
use axum::{
    Json, Router, http::StatusCode, response::IntoResponse, response::Redirect, routing::get,
};
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

struct Temp(PathBuf);
impl Temp {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("update-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn installation(temp: &Temp) -> Folder {
    write(&temp.0.join("data/state/board.json"), "old board");
    write(&temp.0.join("private/machines/links.json"), "old links");
    Folder::new(temp.0.join("private"), temp.0.join("data"))
}

/// A release list of one version whose archive holds a script for `app-server`; `bad`: the list names another
/// digest than the archive's.
async fn releases(temp: &Temp, version: &str, script: &str, bad: bool) -> String {
    let pack = temp.0.join("pack");
    write(&pack.join("app-server"), script);
    write(&pack.join("dist/index.html"), "new");
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(pack.join("app-server"), fs::Permissions::from_mode(0o755)).unwrap();
    let archive = temp.0.join("new.tar.gz");
    let packed = Command::new("tar")
        .arg("-czf")
        .arg(&archive)
        .arg("-C")
        .arg(&pack)
        .args(["app-server", "dist"])
        .status()
        .unwrap();
    assert!(packed.success());
    let bytes = fs::read(&archive).unwrap();
    let mut sha: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if bad {
        sha = "0".repeat(64);
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let list = json!([
        {"tag_name": "v0.47.0", "assets": []},
        {"tag_name": format!("v{version}"), "assets": [
            {"name": "release.json", "browser_download_url": format!("{base}/release.json")},
            {"name": "new.tar.gz", "browser_download_url": format!("{base}/new.tar.gz")},
        ]},
    ]);
    let manifest = json!({"version": version, "commit": "c", "image": 1,
        "files": {arch(): {"name": "new.tar.gz", "size": bytes.len(), "sha256": sha}}});
    let app = Router::new()
        .route("/", get(move || async move { Json(list) }))
        .route("/release.json", get(move || async move { Json(manifest) }))
        .route("/new.tar.gz", get(move || async move { bytes }));
    tokio::spawn(async move { axum::serve(listener, app).await });
    base
}

/// Serialises tests that call `ask`/`pressed` on the process-global `LIVE`.
static LIVE_ASK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[tokio::test]
async fn a_press_asks_the_releases_now_and_a_list_that_cannot_be_had_is_told() {
    let _held = LIVE_ASK.lock().await;
    let temp = Temp::new("check");
    let folder = installation(&temp);
    let at = releases(&temp, "2.999.0", "#!/bin/sh\n", false).await;
    assert!(ask(&folder, &at).await);
    let found = live(|l| l.found.as_ref().map(|r| r.version.clone())).flatten();
    assert_eq!(found.as_deref(), Some("2.999.0"));
    assert!(!ask(&folder, "http://127.0.0.1:1/").await);
}

#[tokio::test]
async fn a_press_asks_once_more_when_the_first_request_does_not_get_through() {
    let _held = LIVE_ASK.lock().await;
    let temp = Temp::new("again");
    let folder = installation(&temp);
    let at = releases(&temp, "2.999.0", "#!/bin/sh\n", false).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let flaky = format!("http://{}", listener.local_addr().unwrap());
    let asked = Arc::new(AtomicBool::new(false));
    let app = Router::new().route(
        "/",
        get(move || {
            let again = asked.swap(true, Ordering::SeqCst);
            let at = at.clone();
            async move {
                match again {
                    true => Redirect::temporary(&at).into_response(),
                    false => StatusCode::SERVICE_UNAVAILABLE.into_response(),
                }
            }
        }),
    );
    tokio::spawn(async move { axum::serve(listener, app).await });
    assert!(pressed(&folder, &flaky).await);
}

#[tokio::test]
async fn a_joined_machine_waits_for_its_ships_version_before_asking_the_releases() {
    let _held = LIVE_ASK.lock().await;
    struct Unfollow;
    impl Drop for Unfollow {
        fn drop(&mut self) {
            follow(None);
        }
    }
    let _unfollow = Unfollow;
    let temp = Temp::new("joined");
    let folder = installation(&temp);
    let at = releases(&temp, "2.999.0", "#!/bin/sh\n", false).await;
    assert!(ask(&folder, &at).await);
    let found = live(|l| l.found.as_ref().map(|r| r.version.clone())).flatten();
    assert_eq!(found.as_deref(), Some("2.999.0"));

    follow(Some(""));
    assert!(ask(&folder, "http://127.0.0.1:1/").await);
    let found = live(|l| l.found.as_ref().map(|r| r.version.clone())).flatten();
    assert_eq!(found, None);

    live(|l| l.asked = true);
    follow(Some("2.999.0"));
    assert_eq!(live(|l| l.asked), Some(false));
    assert!(ask(&folder, &at).await);
    let found = live(|l| l.found.as_ref().map(|r| r.version.clone())).flatten();
    assert_eq!(found.as_deref(), Some("2.999.0"));
}

#[tokio::test]
async fn a_good_version_is_taken_tried_and_kept() {
    let temp = Temp::new("good");
    let folder = installation(&temp);
    let at = releases(&temp, "2.1.0", "#!/bin/sh\nexit 0\n", false).await;
    let release = folder.latest(&at, None).await.unwrap();
    assert_eq!((release.version.as_str(), release.image), ("2.1.0", 1));
    folder.take(&at, &release).await.unwrap();
    // A download of the next version, cut off by the end of the process.
    write(
        &temp.0.join("private/update/versions/part/package.tar.gz"),
        "half",
    );
    let dir = folder.start("2.0.0").unwrap().unwrap();
    assert!(!temp.0.join("private/update/versions/part").exists());
    assert!(dir.join("app-server").is_file() && dir.join("dist/index.html").is_file());
    folder.ready().unwrap();
    assert!(!folder.on_trial());
    assert_eq!(
        folder.start("2.0.0").unwrap(),
        Some(dir.clone()),
        "also at the next start"
    );
    assert_eq!(
        folder.start("2.1.0").unwrap(),
        None,
        "an image as new runs itself"
    );
}

/// The version that dies before ready and the one that hangs and leaves come to the same: the next start finds
/// the trial begun. So does power cut in the trial.
#[tokio::test]
async fn a_version_that_is_not_ready_is_dropped_with_the_state_as_it_was() {
    let temp = Temp::new("dies");
    let folder = installation(&temp);
    let at = releases(&temp, "2.1.0", "#!/bin/sh\nexit 0\n", false).await;
    let release = folder.latest(&at, None).await.unwrap();
    folder.take(&at, &release).await.unwrap();
    assert_eq!(folder.settled("2.0.0").unwrap(), None, "not tried yet");
    assert!(folder.start("2.0.0").unwrap().is_some() && folder.on_trial());
    // The new version migrates and dies.
    write(&temp.0.join("data/state/board.json"), "new board");
    write(&temp.0.join("private/machines/links.json"), "new links");
    // Power cut in the return: a half of it done, the mark and the copy still there.
    write(&temp.0.join("data/state/board.json"), "old board");
    assert_eq!(
        folder.start("2.0.0").unwrap(),
        None,
        "the image's own again"
    );
    let read = |p: &str| fs::read_to_string(temp.0.join(p)).unwrap();
    assert_eq!(read("data/state/board.json"), "old board");
    assert_eq!(read("private/machines/links.json"), "old links");
    assert_eq!(folder.record().unwrap().unfit.as_deref(), Some("2.1.0"));
    assert!(!folder.on_trial() && !folder.version("2.1.0").exists());
    assert!(!temp.0.join("private/update/state").exists());
}

#[tokio::test]
async fn an_image_of_the_same_number_runs_itself_and_the_installers_are_lent() {
    let temp = Temp::new("equal");
    let folder = installation(&temp);
    let at = releases(&temp, "2.1.0", "#!/bin/sh\nexit 0\n", false).await;
    let release = folder.latest(&at, None).await.unwrap();
    folder.take(&at, &release).await.unwrap();
    let dir = folder.start("2.0.9").unwrap().unwrap();
    let image = temp.0.join("image-dist");
    write(&image.join("install.sh"), "sh");
    write(&image.join("kits/a.tgz"), "kit");
    lend_installers(&image, &dir.join("dist"));
    assert_eq!(
        fs::read_to_string(dir.join("dist/install.sh")).unwrap(),
        "sh"
    );
    assert_eq!(
        fs::read_to_string(dir.join("dist/kits/a.tgz")).unwrap(),
        "kit"
    );
    assert_eq!(folder.start("2.1.0").unwrap(), None);
    assert!(!dir.exists(), "an image as new leaves no download behind");
}

#[tokio::test]
async fn a_broken_download_or_a_program_that_does_not_start_changes_nothing() {
    for (name, script, bad, why) in [
        ("broken", "#!/bin/sh\nexit 0\n", true, "update_integrity"),
        ("unfit", "#!/bin/sh\nexit 1\n", false, "update_unfit"),
    ] {
        let temp = Temp::new(name);
        let folder = installation(&temp);
        let at = releases(&temp, "2.1.0", script, bad).await;
        let release = folder.latest(&at, None).await.unwrap();
        assert_eq!(folder.take(&at, &release).await, Err(why));
        assert_eq!(folder.record().unwrap(), Record::default());
        assert_eq!(folder.start("2.0.0").unwrap(), None);
        assert!(!folder.version("2.1.0").exists());
    }
}

#[test]
fn a_record_that_cannot_be_read_is_not_an_empty_one() {
    let temp = Temp::new("unreadable");
    let folder = installation(&temp);
    let record = temp.0.join("private/update/record.json");
    write(&record, "{half");
    assert!(folder.start("2.0.0").is_err());
    assert!(folder.set_auto(true).is_err());
    assert_eq!(fs::read_to_string(record).unwrap(), "{half");
}

/// The checkbox is pressed while a download ends: each writer has a `Folder` of its own, as in the server.
#[test]
fn writers_of_the_record_at_once_lose_nothing() {
    let temp = Temp::new("atonce");
    let folder = Folder::new(temp.0.join("private"), temp.0.join("data"));
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                let own = Folder::new(temp.0.join("private"), temp.0.join("data"));
                for _ in 0..25 {
                    own.set_auto(true).unwrap();
                }
            });
            scope.spawn(|| {
                let own = Folder::new(temp.0.join("private"), temp.0.join("data"));
                for _ in 0..25 {
                    own.change(|r| r.unfit.get_or_insert_default().push('x'))
                        .unwrap();
                }
            });
        }
    });
    let record = folder.record().unwrap();
    assert_eq!((record.unfit.unwrap().len(), record.auto), (100, true));
}

#[test]
fn the_copy_leaves_out_the_homes_of_the_programs_and_checkouts() {
    let temp = Temp::new("homes");
    let folder = installation(&temp);
    write(&temp.0.join("private/provider/profiles.json"), "{}");
    write(&temp.0.join("data/aicore/workspaces/mira/a.jsonl"), "{}");
    write(
        &temp.0.join("private/provider/claude/p/projects/a.jsonl"),
        "{}",
    );
    write(&temp.0.join("data/copy/.git"), "gitdir: x");
    write(&temp.0.join("data/copy/package.json"), "{}");
    folder.keep_state().unwrap();
    let kept = temp.0.join("private/update/state");
    assert!(kept.join("private/provider/profiles.json").exists());
    assert!(!kept.join("private/provider/claude").exists());
    assert!(!kept.join("data/aicore").exists());
    assert!(!kept.join("data/copy").exists());
}

// F96: the server leaves for a new version only when no agent works, which the core says.
#[tokio::test]
async fn the_server_leaves_when_the_core_rests_and_no_result_is_being_pushed() {
    live(|live| live.waiting = true);
    let mut stand = Stand::new();
    stand.run();
    stand.came_up().await;
    let ask = |op: &'static str, body| stand.ask(op, body);
    // While somebody works nobody else begins, or a busy ship would never rest. What a person ends when they like
    // stops nobody.
    let mut told = "core.resume\n".to_owned();
    for (why, word) in [
        ("working", "pause"),
        ("question", "resume"),
        ("call", "resume"),
    ] {
        let held = json!({ "resting": false, "held": [{ "agent_id": "mira", "why": why }] });
        fs::write(stand.folder.join("rest"), format!("{held}\n")).unwrap();
        assert!(!leave_by(ask).await);
        told.push_str(&format!("core.{word}\n"));
        let now = fs::read_to_string(stand.folder.join("pauses")).unwrap();
        assert_eq!(now, told, "{why}");
    }
    fs::remove_file(stand.folder.join("rest")).unwrap();
    assert!(leave_by(ask).await);
    let asked = fs::read_to_string(stand.folder.join("rests")).unwrap();
    assert!(asked.contains(r#""min_seconds":0"#), "{asked}");
    // No core runs in this process: nothing holds the server.
    assert!(leave().await);
    let push = hold();
    let before = fs::read_to_string(stand.folder.join("rests")).unwrap();
    assert!(!leave_by(ask).await);
    let after = fs::read_to_string(stand.folder.join("rests")).unwrap();
    assert_eq!(
        after, before,
        "the core is not closed while a result is being pushed"
    );
    drop(push);
    assert!(leave_by(ask).await);
    live(|live| live.waiting = false);
    assert!(!leave().await);
}

#[tokio::test]
async fn a_copy_that_fails_keeps_the_former_download_and_the_version_is_not_taken_again() {
    let temp = Temp::new("nocopy");
    let folder = installation(&temp);
    let script = "#!/bin/sh\nexit 0\n";
    let at = releases(&temp, "2.1.0", script, false).await;
    folder
        .take(&at, &folder.latest(&at, None).await.unwrap())
        .await
        .unwrap();
    folder.start("2.0.0").unwrap();
    folder.ready().unwrap();
    let at = releases(&temp, "2.2.0", script, false).await;
    folder
        .take(&at, &folder.latest(&at, None).await.unwrap())
        .await
        .unwrap();
    // Until its trial the commands run on the version before.
    assert_eq!(
        folder.settled("2.0.0").unwrap(),
        Some(folder.version("2.1.0"))
    );
    let board = temp.0.join("data/state/board.json");
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&board, fs::Permissions::from_mode(0o000)).unwrap();
    // The record cannot be saved either: it goes on naming 2.2.0, so its files stay.
    let new = temp.0.join("private/update/record.new");
    fs::create_dir(&new).unwrap();
    assert!(folder.start("2.0.0").is_err());
    assert!(folder.version("2.2.0").join("app-server").is_file());
    fs::remove_dir(&new).unwrap();
    assert_eq!(
        folder.start("2.0.0").unwrap(),
        Some(folder.version("2.1.0"))
    );
    assert_eq!(folder.record().unwrap().unfit.as_deref(), Some("2.2.0"));
    assert!(!folder.version("2.2.0").exists());
    assert!(!temp.0.join("private/update/state").exists());
}

#[test]
fn after_a_failure_it_is_not_taken_by_itself_until_the_releases_were_asked_again() {
    let release = Release {
        version: "9.0.0".into(),
        image: 1,
        url: String::new(),
        size: 0,
        sha256: String::new(),
        world: None,
    };
    let mut live = Live::default();
    listed(&mut live, release.clone());
    assert!(due(&live, false, None, 1).is_some());
    live.error = Some("update_download");
    assert_eq!(due(&live, false, None, 1), None);
    assert!(due(&live, true, None, 1).is_some(), "a press tries at once");
    listed(&mut live, release);
    assert!(due(&live, false, None, 1).is_some());
}

#[test]
fn an_installation_takes_versions_by_itself_until_told_otherwise() {
    let temp = Temp::new("auto");
    let folder = installation(&temp);
    assert!(folder.record().unwrap().auto);
    folder.set_auto(false).unwrap();
    assert!(!folder.record().unwrap().auto);
}

/// The releases of a world `version` whose archive holds one file, and what `world.json` would say of it.
async fn world_releases(temp: &Temp, version: &str) -> (String, World) {
    let pack = temp.0.join("world-pack");
    write(&pack.join("app/version.json"), version);
    write(&pack.join("host.mjs"), "host");
    let archive = temp.0.join("world.tar.gz");
    assert!(pack_world(&pack, &archive));
    let bytes = fs::read(&archive).unwrap();
    let world = World {
        version: version.into(),
        size: bytes.len() as u64,
        sha256: crate::ports::linking::hex(&Sha256::digest(&bytes)),
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let found = json!({"assets": [{"name": format!("hornhoof-world-{version}.tar.gz"),
        "browser_download_url": format!("{base}/file")}]});
    let app = Router::new()
        .route(
            &format!("/tags/world-{version}"),
            get(move || async move { Json(found) }),
        )
        .route("/file", get(move || async move { bytes }));
    tokio::spawn(async move { axum::serve(listener, app).await });
    // As the address of the list is written: with its page.
    (format!("{base}?per_page=100"), world)
}

fn pack_world(folder: &Path, archive: &Path) -> bool {
    Command::new("tar")
        .arg("-czf")
        .arg(archive)
        .arg("-C")
        .arg(folder)
        .args(["host.mjs", "app"])
        .status()
        .unwrap()
        .success()
}

#[tokio::test]
async fn the_world_of_the_next_version_comes_with_it_while_the_present_one_is_shown() {
    let temp = Temp::new("nextworld");
    let folder = installation(&temp);
    let at = releases(&temp, "2.1.0", "#!/bin/sh\n", false).await;
    let mut release = folder.latest(&at, None).await.unwrap();
    assert_eq!(release.world, None);
    let (at, next) = world_releases(&temp, "next").await;
    release.world = Some(next);
    // No world is shown yet: nothing is gained, and the present one may be on its way into the same place.
    folder.take(&at, &release).await.unwrap();
    assert!(!folder.world("next").exists());
    let present = folder.world(&WORLD.version).join("host.mjs");
    write(&present, "host");
    folder.take(&at, &release).await.unwrap();
    assert!(present.is_file() && folder.world("next").join("host.mjs").is_file());
    // A world that cannot be had holds no version back.
    fs::remove_dir_all(folder.world("next")).unwrap();
    folder.take("http://127.0.0.1:1/", &release).await.unwrap();
    assert!(present.is_file() && !folder.world("next").exists());
    assert_eq!(folder.record().unwrap().used.as_deref(), Some("2.1.0"));
}

#[tokio::test]
async fn a_world_is_taken_once_and_the_former_one_goes_only_after_it() {
    let temp = Temp::new("world");
    let folder = installation(&temp);
    write(&folder.world("old").join("host.mjs"), "old host");
    // What a download cut off by the end of the process left.
    write(
        &temp.0.join("private/update/world/part/world.tar.gz"),
        "half",
    );
    let (at, world) = world_releases(&temp, "new").await;
    let told = std::sync::Mutex::new(Vec::new());
    folder
        .take_world(&at, &world, |p| told.lock().unwrap().push(p))
        .await
        .unwrap();
    // The page is told how far the download is.
    assert_eq!(told.lock().unwrap().last(), Some(&100));
    assert!(told.lock().unwrap().is_sorted());
    let there = folder.world("new");
    assert_eq!(fs::read_to_string(there.join("host.mjs")).unwrap(), "host");
    assert!(there.join("app/version.json").is_file() && !there.join("world.tar.gz").exists());
    assert!(folder.world("old").exists() && !folder.world("part").exists());
    // There already: nobody is asked.
    let old = folder.world("old");
    bring_world(folder, "http://127.0.0.1:1/", &world).await;
    assert!(there.exists() && !old.exists());
}

#[tokio::test]
async fn a_world_that_did_not_come_is_told_and_taken_anew_when_asked() {
    let temp = Temp::new("againworld");
    let folder = installation(&temp);
    let (_, world) = world_releases(&temp, "new").await;
    let there = folder.world("new");
    let bringing = tokio::spawn(async move {
        bring_world(folder, "http://127.0.0.1:1/", &world).await;
    });
    tokio::time::timeout(Duration::from_secs(20), async {
        while world_failure() != Some("update_download") {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    // As if the next download brought it: what matters is that it is tried now.
    write(&there.join("host.mjs"), "host");
    world_again();
    assert_eq!(world_failure(), None);
    let done = tokio::time::timeout(Duration::from_secs(20), bringing).await;
    done.unwrap().unwrap();
    // It is there: no percentage any more.
    assert_eq!(world_percent(), None);
}

#[tokio::test]
async fn a_world_that_does_not_come_whole_leaves_the_former_one_and_no_half() {
    let temp = Temp::new("noworld");
    let folder = installation(&temp);
    write(&folder.world("old").join("host.mjs"), "old host");
    let (at, good) = world_releases(&temp, "new").await;
    for (at, size, sha256, why) in [
        (
            "http://127.0.0.1:1/",
            good.size,
            &good.sha256,
            "update_download",
        ),
        (&at, good.size, &"0".repeat(64), "update_integrity"),
        (&at, good.size + 1, &good.sha256, "update_integrity"),
        (&at, good.size - 1, &good.sha256, "update_integrity"),
    ] {
        let world = World {
            version: "new".into(),
            size,
            sha256: sha256.clone(),
        };
        assert_eq!(folder.take_world(at, &world, |_| {}).await, Err(why));
        assert!(!folder.world("new").exists() && !folder.world("part").exists());
        assert!(folder.world("old").join("host.mjs").is_file());
    }
}
