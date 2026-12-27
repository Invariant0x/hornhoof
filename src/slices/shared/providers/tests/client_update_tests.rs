//! F94: taking a newer client, against a registry and archives of the test's own.
use super::*;
use axum::{Router, extract::State, http::Uri};
use sha2::{Digest, Sha512};
use std::{fs, sync::Mutex, time::Duration};

type Published = Arc<Mutex<(String, Vec<u8>, String)>>;

/// The version, the archive and its integrity value of one publisher, over http on this machine.
async fn registry(published: Published) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let served = base.clone();
    let answer = move |State(state): State<Published>, uri: Uri| {
        let base = served.clone();
        async move {
            let (version, archive, integrity) = state.lock().unwrap().clone();
            if uri.path().ends_with(".tgz") {
                return archive;
            }
            serde_json::to_vec(&serde_json::json!({
                "version": version,
                "dist": {"tarball": format!("{base}/p.tgz"), "integrity": integrity, "unpackedSize": 1000},
            }))
            .unwrap()
        }
    };
    let router = Router::new().fallback(answer).with_state(published);
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    base
}

/// Publishes these members of `work` as the archive of `version`.
fn pack(published: &Published, work: &Path, version: &str, members: &[&str]) {
    let archive = work.join("p.tgz");
    let made = std::process::Command::new("tar")
        .arg("-czf")
        .arg(&archive)
        .arg("-C")
        .arg(work)
        .args(members)
        .status()
        .unwrap();
    assert!(made.success());
    let bytes = fs::read(archive).unwrap();
    let sum = base64::engine::general_purpose::STANDARD.encode(Sha512::digest(&bytes));
    *published.lock().unwrap() = (version.to_owned(), bytes, format!("sha512-{sum}"));
}

/// Publishes a `claude` that says `says` as its version.
fn publish(published: &Published, work: &Path, version: &str, says: &str) {
    let package = work.join("package");
    fs::create_dir_all(&package).unwrap();
    fs::write(
        package.join("claude"),
        format!("#!/bin/sh\necho '{says} (stand-in)'\n"),
    )
    .unwrap();
    pack(published, work, version, &["package/claude"]);
}

type Told = Pin<Box<dyn Future<Output = Verdict> + Send>>;

fn passes(_: Client, _: PathBuf) -> Told {
    Box::pin(async { Verdict::Fit })
}

fn fails(_: Client, _: PathBuf) -> Told {
    Box::pin(async { Verdict::Unfit })
}

fn silent(_: Client, _: PathBuf) -> Told {
    Box::pin(async { Verdict::Silent })
}

fn image(_: Client) -> PathBuf {
    "/nonexistent/client".into()
}

async fn take(updater: &Updater) -> Result<bool, &'static str> {
    let release = updater.latest(Client::Claude).await.unwrap();
    updater.take(Client::Claude, release).await
}

fn used(updater: &Updater) -> Option<String> {
    updater.shelf.placed(Client::Claude).map(|k| k.version)
}

#[tokio::test]
async fn a_newer_client_is_taken_only_whole_fit_and_fitting() {
    let temp = super::super::super::resources().temp_short("up").unwrap();
    let work = temp.join("work").unwrap();
    let published = Published::default();
    let shelf = Arc::new(Shelf::new(temp.sub_create("shelf", 0o700).unwrap()));
    let mut updater = Updater {
        shelf: shelf.clone(),
        registry: registry(published.clone()).await,
        room: |_| true,
        trial: passes,
        image,
        node: "/bin/sh".into(),
    };
    for version in ["1.0.1", "1.0.2", "1.0.3"] {
        publish(&published, &work, version, version);
        assert_eq!(take(&updater).await, Ok(true), "{version}");
    }
    assert_eq!(used(&updater).as_deref(), Some("1.0.3"));
    assert_eq!(take(&updater).await, Ok(false), "the same version again");
    let versions = shelf.dir.list("claude").unwrap().len();
    assert_eq!(
        versions, 2,
        "the one a turn may still work from, and none older"
    );
    shelf.load(Client::Claude, None);
    let kept = shelf.dir.list("claude").unwrap().len();
    assert_eq!(kept, 1, "at the next start only the one in use");

    // Another file than the registry names, another version than it says, a failed trial, no room.
    publish(&published, &work, "1.0.4", "1.0.4");
    published.lock().unwrap().1.push(0);
    assert_eq!(take(&updater).await, Err(INTEGRITY));
    publish(&published, &work, "1.0.4", "9.9.9");
    assert_eq!(take(&updater).await, Err(UNFIT));
    publish(&published, &work, "1.0.5", "1.0.5");
    updater.room = |_| false;
    assert_eq!(take(&updater).await, Err(NO_SPACE));
    updater.room = |_| true;
    updater.trial = fails;
    assert_eq!(take(&updater).await, Err(UNFIT));
    updater.trial = passes;
    assert_eq!(
        take(&updater).await,
        Err(UNFIT),
        "an unfit version is not tried again"
    );
    assert_eq!(used(&updater).as_deref(), Some("1.0.3"));
    assert_eq!(shelf.record(Client::Claude).error.as_deref(), Some(UNFIT));
    // A check that fails in between does not stay over the unfit version.
    let registry = std::mem::replace(&mut updater.registry, "http://127.0.0.1:1".into());
    assert!(updater.latest(Client::Claude).await.is_none());
    updater.registry = registry;
    assert!(updater.latest(Client::Claude).await.is_some());
    assert_eq!(shelf.record(Client::Claude).error.as_deref(), Some(UNFIT));
    publish(&published, &work, "1.0.6", "1.0.6");
    assert_eq!(take(&updater).await, Ok(true), "the next version is tried");

    no_answer_is_tried_again(&mut updater, &published, &work).await;

    let file = shelf.path(Client::Claude).unwrap();
    assert_eq!(shelf.version_at(&file).as_deref(), Some("1.0.7"));
    assert_eq!(shelf.version_at(Path::new("/usr/local/bin/claude")), None);

    let mark = shelf.dir.read_to_string("CACHEDIR.TAG").unwrap();
    assert!(mark.starts_with("Signature: 8a477f597d28d172789f06886806bc55"));

    changed_files_are_not_given_out(&shelf);
}

/// No answer in time is an attempt: the version is tried again, and is final only after the third.
async fn no_answer_is_tried_again(updater: &mut Updater, published: &Published, work: &Path) {
    publish(published, work, "1.0.7", "1.0.7");
    updater.trial = silent;
    for _ in 0..2 {
        assert_eq!(take(updater).await, Err(SILENT));
        assert_eq!(
            updater.shelf.record(Client::Claude).unfit.as_deref(),
            Some("1.0.5")
        );
    }
    updater.trial = passes;
    assert_eq!(take(updater).await, Ok(true), "the third try answered");

    publish(published, work, "1.0.8", "1.0.8");
    updater.trial = silent;
    for told in [SILENT, SILENT, UNFIT] {
        assert_eq!(take(updater).await, Err(told));
    }
    updater.trial = passes;
    assert_eq!(
        take(updater).await,
        Err(UNFIT),
        "three silent tries are final"
    );
    assert_eq!(used(updater).as_deref(), Some("1.0.7"));
}

/// The digest is checked at the start and before a new line: a changed file gives way to the image's.
fn changed_files_are_not_given_out(shelf: &Arc<Shelf>) {
    let spoil = || {
        let path = shelf.path(Client::Claude).unwrap();
        fs::write(&path, "#!/bin/sh\n").unwrap();
        path
    };
    shelf.load(Client::Claude, Some("1.0.0"));
    let path = shelf.path(Client::Claude).unwrap();
    assert!(shelf.usable(&path) && shelf.usable(Path::new("/bin/sh")));
    // What did not change is not read again, however many lines start.
    let read = || shelf.reads.load(std::sync::atomic::Ordering::Relaxed);
    let before = read();
    assert!(shelf.usable(&path) && shelf.usable(&path));
    assert_eq!(read(), before);
    spoil();
    assert!(!shelf.usable(&path));
    assert!(shelf.placed(Client::Claude).is_none());
    // At the start nothing but the version in use stays; an image newer than it wins, and it goes.
    shelf.dir.create_dir_all("claude/0.9.0", 0o700).unwrap();
    shelf.load(Client::Claude, Some("2.0.0"));
    assert!(shelf.placed(Client::Claude).is_none());
    assert!(shelf.dir.list("claude").unwrap().is_empty());
}

/// Kimi's script asks its package file what it is, so the publisher's own comes with it.
#[tokio::test]
async fn kimi_is_taken_with_its_own_package_file() {
    let temp = super::super::super::resources().temp_short("kimi").unwrap();
    let work = temp.join("work").unwrap();
    fs::create_dir_all(work.join("package/dist")).unwrap();
    fs::write(work.join("package/dist/main.mjs"), "echo 2.0.0\n").unwrap();
    fs::write(
        work.join("package/package.json"),
        r#"{"type":"module","bin":1}"#,
    )
    .unwrap();
    let published = Published::default();
    pack(
        &published,
        &work,
        "2.0.0",
        &["package/dist/main.mjs", "package/package.json"],
    );
    let shelf = Arc::new(Shelf::new(temp.sub_create("shelf", 0o700).unwrap()));
    let updater = Updater {
        shelf: shelf.clone(),
        registry: registry(published).await,
        room: |_| true,
        trial: passes,
        image,
        node: "/bin/sh".into(),
    };
    let release = updater.latest(Client::Kimi).await.unwrap();
    assert_eq!(updater.take(Client::Kimi, release).await, Ok(true));
    let manifest = shelf.dir.read_to_string("kimi/2.0.0/package.json").unwrap();
    assert!(manifest.contains("\"bin\":1"), "{manifest}");
}

/// Codex runs commands through a program beside it: no version is taken, or stays in use, without that one.
#[tokio::test]
async fn codex_is_taken_only_with_its_command_host() {
    let temp = super::super::super::resources()
        .temp_short("codex")
        .unwrap();
    let work = temp.join("work").unwrap();
    let bin = format!("package/vendor/{}/bin", arch().1);
    fs::create_dir_all(work.join(&bin)).unwrap();
    let (program, host) = (
        format!("{bin}/codex"),
        format!("{bin}/codex-code-mode-host"),
    );
    fs::write(work.join(&program), "#!/bin/sh\necho 'codex-cli 2.0.0'\n").unwrap();
    fs::write(work.join(&host), "host\n").unwrap();
    let published = Published::default();
    pack(&published, &work, "2.0.0", &[&program]);
    let shelf = Arc::new(Shelf::new(temp.sub_create("shelf", 0o700).unwrap()));
    let updater = Updater {
        shelf: shelf.clone(),
        registry: registry(published.clone()).await,
        room: |_| true,
        trial: passes,
        image,
        node: "/bin/sh".into(),
    };
    let release = updater.latest(Client::Codex).await.unwrap();
    assert_eq!(updater.take(Client::Codex, release).await, Err(DOWNLOAD));
    assert!(shelf.placed(Client::Codex).is_none());
    pack(&published, &work, "2.0.0", &[&program, &host]);
    let release = updater.latest(Client::Codex).await.unwrap();
    assert_eq!(updater.take(Client::Codex, release).await, Ok(true));
    let file = shelf.path(Client::Codex).unwrap();
    assert!(shelf.usable(&file));
    fs::remove_file(file.with_file_name("codex-code-mode-host")).unwrap();
    assert!(!shelf.usable(&file));
}

/// An unread record names no version to keep: nothing is removed by it.
#[tokio::test]
async fn an_unread_record_removes_no_version() {
    let temp = super::super::super::resources()
        .temp_short("up-cut")
        .unwrap();
    let shelf = Arc::new(Shelf::new(temp.sub_create("shelf", 0o700).unwrap()));
    shelf.dir.create_dir_all("claude/1.0.1", 0o700).unwrap();
    shelf.dir.write("claude.json", b"{cut", 0o600).unwrap();
    let updater = Updater {
        shelf: shelf.clone(),
        registry: String::new(),
        room: |_| true,
        trial: passes,
        image,
        node: "/bin/sh".into(),
    };
    updater.sweep(Client::Claude, None);
    assert_eq!(shelf.dir.list("claude").unwrap().len(), 1);
}

/// A line runs for days, over more than one update: its version goes only after it.
#[tokio::test]
async fn a_version_a_line_still_runs_from_outlives_every_update() {
    let temp = super::super::super::resources()
        .temp_short("up-line")
        .unwrap();
    let shelf = Arc::new(Shelf::new(temp.sub_create("shelf", 0o700).unwrap()));
    for version in ["1.0.0", "1.0.1", "1.0.2"] {
        let folder = format!("claude/{version}");
        shelf.dir.create_dir_all(folder, 0o700).unwrap();
    }
    let record = Record {
        current: Some(Kept {
            version: "1.0.2".into(),
            sha256: [0; 32],
            bytes: 0,
            helper: None,
        }),
        ..Record::default()
    };
    shelf.save(Client::Claude, &record).unwrap();
    let mut line = std::process::Command::new("sleep")
        .arg("60")
        .current_dir(shelf.dir.join("claude/1.0.0").unwrap())
        .spawn()
        .unwrap();
    let updater = Updater {
        shelf: shelf.clone(),
        registry: String::new(),
        room: |_| true,
        trial: passes,
        image,
        node: "/bin/sh".into(),
    };
    updater.sweep(Client::Claude, None);
    let running = shelf.dir.list("claude").unwrap().len();
    line.kill().unwrap();
    line.wait().unwrap();
    updater.sweep(Client::Claude, None);
    let after = shelf.dir.list("claude").unwrap().len();
    assert_eq!((running, after), (2, 1));
}

/// A load would remove the folder a download is filling: it waits for the client's turn.
#[tokio::test]
async fn nothing_is_loaded_while_a_download_runs() {
    let temp = super::super::super::resources()
        .temp_short("up-turn")
        .unwrap();
    let shelf = Arc::new(Shelf::new(temp.sub_create("shelf", 0o700).unwrap()));
    shelf.dir.create_dir_all("claude/1.0.1", 0o700).unwrap();
    let updater = Updater {
        shelf: shelf.clone(),
        registry: String::new(),
        room: |_| true,
        trial: passes,
        image,
        node: "/bin/sh".into(),
    };
    let download = shelf.fetching[Client::Claude as usize].lock().await;
    let load = updater.load(Client::Claude, None, None);
    let waited = tokio::time::timeout(Duration::from_millis(50), load).await;
    assert!(waited.is_err());
    assert_eq!(shelf.dir.list("claude").unwrap().len(), 1);
    drop(download);
    drop(updater.load(Client::Claude, None, None).await);
    assert!(shelf.dir.list("claude").unwrap().is_empty());
}

/// A version whose record cannot be written is not put in use and does not stay on the disk.
#[tokio::test]
async fn a_version_that_cannot_be_written_down_is_removed() {
    use std::os::unix::fs::PermissionsExt;
    let temp = super::super::super::resources()
        .temp_short("up-ro")
        .unwrap();
    let work = temp.join("work").unwrap();
    let published = Published::default();
    let shelf = Arc::new(Shelf::new(temp.sub_create("shelf", 0o700).unwrap()));
    let updater = Updater {
        shelf: shelf.clone(),
        registry: registry(published.clone()).await,
        room: |_| true,
        trial: passes,
        image,
        node: "/bin/sh".into(),
    };
    publish(&published, &work, "1.0.1", "1.0.1");
    assert_eq!(take(&updater).await, Ok(true));
    publish(&published, &work, "1.0.2", "1.0.2");
    let root = temp.join("shelf").unwrap();
    fs::set_permissions(&root, fs::Permissions::from_mode(0o500)).unwrap();
    let ended = take(&updater).await;
    fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(ended, Err(DOWNLOAD));
    assert_eq!(used(&updater).as_deref(), Some("1.0.1"));
    assert_eq!(shelf.dir.list("claude").unwrap().len(), 1);
}

/// The publisher of a pinned client: how often it was asked, and how many of the next answers break off.
#[derive(Clone, Default)]
struct Store(Arc<Mutex<(Vec<u8>, usize, usize)>>);

impl Store {
    fn asked(&self) -> usize {
        self.0.lock().unwrap().1
    }
}

/// An updater with an empty shelf and no client in the image, and the pin of the `claude` the store holds.
async fn pinned(temp: &super::super::super::TempDir) -> (Updater, Store, ClientPin) {
    let work = temp.join("work").unwrap();
    let published = Published::default();
    publish(&published, &work, "3.0.0", "3.0.0");
    let file = fs::read(work.join("package/claude")).unwrap();
    let archive = published.lock().unwrap().1.clone();
    let store = Store::default();
    store.0.lock().unwrap().0 = archive.clone();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let answer = |State(Store(held)): State<Store>| async move {
        let (mut archive, cut) = {
            let mut held = held.lock().unwrap();
            held.1 += 1;
            let cut = held.2 > 0;
            held.2 = held.2.saturating_sub(1);
            (held.0.clone(), cut)
        };
        // Long enough for a second caller to come while the first one is downloading.
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        if cut {
            archive.truncate(archive.len() / 2);
        }
        archive
    };
    let router = Router::new().fallback(answer).with_state(store.clone());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let pin = ClientPin {
        version: "3.0.0".into(),
        url: format!("{base}/claude.tgz"),
        archive_sha256: sha2::Sha256::digest(&archive).to_vec(),
        sha256: sha2::Sha256::digest(&file).into(),
        bytes: file.len() as u64,
        member: "package/claude".into(),
    };
    let updater = Updater {
        shelf: Arc::new(Shelf::new(temp.sub_create("shelf", 0o700).unwrap())),
        registry: base,
        room: |_| true,
        trial: passes,
        image,
        node: "/bin/sh".into(),
    };
    (updater, store, pin)
}

#[tokio::test]
async fn a_missing_client_is_fetched_once_for_all_who_wait() {
    let temp = super::super::super::resources().temp_short("pin").unwrap();
    let (updater, store, pin) = pinned(&temp).await;
    assert!(!updater.present(Client::Claude));
    let (first, second) = tokio::join!(
        updater.ensure(Client::Claude, pin.clone()),
        updater.ensure(Client::Claude, pin.clone()),
    );
    assert_eq!((first, second), (Ok(()), Ok(())));
    assert_eq!(updater.ensure(Client::Claude, pin.clone()).await, Ok(()));
    assert_eq!(store.asked(), 1);
    assert!(updater.present(Client::Claude));
    assert_eq!(used(&updater).as_deref(), Some("3.0.0"));
}

/// F94: a sign-in does not wait for the download. However often it asks while the client comes, one download
/// runs; its failure is told once, and the ask after that starts it anew.
#[tokio::test]
async fn a_sign_in_is_told_at_once_that_the_client_is_coming() {
    let temp = super::super::super::resources()
        .temp_short("pin-come")
        .unwrap();
    let (updater, store, pin) = pinned(&temp).await;
    store.0.lock().unwrap().2 = 1;
    let ended = async || loop {
        match updater.coming(Client::Claude, pin.clone()) {
            Ok(true) => tokio::time::sleep(std::time::Duration::from_millis(20)).await,
            ended => return ended,
        }
    };
    for _ in 0..3 {
        assert_eq!(updater.coming(Client::Claude, pin.clone()), Ok(true));
    }
    assert_eq!(ended().await, Err(INTEGRITY));
    assert_eq!(store.asked(), 1);
    assert_eq!(updater.coming(Client::Claude, pin.clone()), Ok(true));
    assert_eq!(ended().await, Ok(false));
    assert_eq!(store.asked(), 2);
    assert!(updater.present(Client::Claude));
}

#[tokio::test]
async fn a_download_older_than_the_pin_is_fetched_anew() {
    let temp = super::super::super::resources()
        .temp_short("pin-old")
        .unwrap();
    let (mut updater, store, mut pin) = pinned(&temp).await;
    assert_eq!(updater.ensure(Client::Claude, pin.clone()).await, Ok(()));
    pin.version = "3.0.1".into();
    // The server starts again: a shelf of its own over the same folder.
    updater.shelf = Arc::new(Shelf::new(temp.sub_create("shelf", 0o700).unwrap()));
    assert_eq!(updater.ensure(Client::Claude, pin).await, Ok(()));
    assert_eq!(store.asked(), 2);
    assert_eq!(used(&updater).as_deref(), Some("3.0.1"));
}

#[tokio::test]
async fn what_a_stopped_server_left_of_a_download_is_removed() {
    let temp = super::super::super::resources()
        .temp_short("pin-left")
        .unwrap();
    let (updater, _, pin) = pinned(&temp).await;
    let left = temp.join("shelf/claude/3.0.0/.package.tgz.tmp").unwrap();
    fs::create_dir_all(left.parent().unwrap()).unwrap();
    fs::write(&left, "half").unwrap();
    assert_eq!(updater.ensure(Client::Claude, pin).await, Ok(()));
    assert!(!left.exists());
}

#[tokio::test]
async fn a_wrong_sum_is_thrown_away() {
    let temp = super::super::super::resources()
        .temp_short("pin-sum")
        .unwrap();
    let (updater, _, pin) = pinned(&temp).await;
    let mut archive = pin.clone();
    archive.archive_sha256[0] ^= 1;
    let mut file = pin.clone();
    file.sha256[0] ^= 1;
    for wrong in [archive, file] {
        assert_eq!(updater.ensure(Client::Claude, wrong).await, Err(INTEGRITY));
        assert!(!updater.present(Client::Claude));
        let record = updater.shelf.record(Client::Claude);
        assert_eq!(record.error.as_deref(), Some(INTEGRITY));
        assert_eq!(updater.shelf.dir.list("claude").unwrap().len(), 0);
    }
}

#[tokio::test]
async fn a_download_that_breaks_off_is_tried_again() {
    let temp = super::super::super::resources()
        .temp_short("pin-cut")
        .unwrap();
    let (updater, store, pin) = pinned(&temp).await;
    store.0.lock().unwrap().2 = 1;
    assert!(updater.ensure(Client::Claude, pin.clone()).await.is_err());
    assert!(!updater.present(Client::Claude));
    assert_eq!(updater.ensure(Client::Claude, pin).await, Ok(()));
    assert_eq!(store.asked(), 2);
    assert_eq!(updater.shelf.record(Client::Claude).error, None);
}

#[tokio::test]
async fn an_image_that_has_the_client_fetches_nothing() {
    let temp = super::super::super::resources()
        .temp_short("pin-img")
        .unwrap();
    let (mut updater, store, pin) = pinned(&temp).await;
    updater.image = |_| "/bin/sh".into();
    assert_eq!(updater.ensure(Client::Claude, pin).await, Ok(()));
    assert_eq!(store.asked(), 0);
}

/// A computer set up from an older image has that image's Codex, which has no command host: the pinned one is fetched and,
/// though its number is the image's, stays after a restart. An image with the host is used as it is.
#[tokio::test]
async fn an_image_without_the_command_host_holds_no_client() {
    static IMAGE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    let temp = super::super::super::resources()
        .temp_short("cdx-img")
        .unwrap();
    let work = temp.join("work").unwrap();
    let bin = format!("package/vendor/{}/bin", arch().1);
    fs::create_dir_all(work.join(&bin)).unwrap();
    let (program, host) = (
        format!("{bin}/codex"),
        format!("{bin}/codex-code-mode-host"),
    );
    let script = "#!/bin/sh\necho 'codex-cli 2.0.0'\n";
    fs::write(work.join(&program), script).unwrap();
    fs::write(work.join(&host), "host\n").unwrap();
    let published = Published::default();
    pack(&published, &work, "2.0.0", &[&program, &host]);
    let image = IMAGE.get_or_init(|| temp.join("codex").unwrap());
    fs::write(image, script).unwrap();
    fs::set_permissions(image, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    let base = registry(published.clone()).await;
    let pin = ClientPin {
        version: "2.0.0".into(),
        url: format!("{base}/p.tgz"),
        archive_sha256: sha2::Sha256::digest(&published.lock().unwrap().1).to_vec(),
        sha256: sha2::Sha256::digest(script).into(),
        bytes: script.len() as u64,
        member: program,
    };
    let mut updater = Updater {
        shelf: Arc::new(Shelf::new(temp.sub_create("shelf", 0o700).unwrap())),
        registry: base,
        room: |_| true,
        trial: passes,
        image: |_| IMAGE.get().unwrap().clone(),
        node: "/bin/sh".into(),
    };
    assert!(!updater.present(Client::Codex));
    assert_eq!(updater.ensure(Client::Codex, pin.clone()).await, Ok(()));
    updater.shelf = Arc::new(Shelf::new(temp.sub_create("shelf", 0o700).unwrap()));
    let held = updater.image_version(Client::Codex).await;
    updater.shelf.load(Client::Codex, held.as_deref());
    assert_eq!(
        updater.shelf.placed(Client::Codex).map(|k| k.version),
        Some("2.0.0".into())
    );

    fs::write(temp.join("codex-code-mode-host").unwrap(), "host\n").unwrap();
    updater.shelf = Arc::new(Shelf::new(temp.sub_create("fresh", 0o700).unwrap()));
    assert_eq!(updater.ensure(Client::Codex, pin).await, Ok(()));
    assert!(
        updater.shelf.placed(Client::Codex).is_none(),
        "nothing fetched"
    );
}

/// The list built into the server names every client, with a version the shelf can compare.
#[test]
fn every_client_has_a_pin_in_the_built_in_list() {
    for client in Client::ALL {
        let pin = super::super::clients::pin(client).unwrap_or_else(|| panic!("{}", client.name()));
        assert!(
            super::super::clients::triple(&pin.version).is_some(),
            "{}",
            client.name()
        );
        assert!(pin.url.starts_with("https://") && pin.bytes > 0);
    }
}
