//! F96: the installation takes new versions of Hornhoof by itself, inside its container. A version is a release
//! `v2.x` of our repository: `release.json` and an archive of `app-server` and `dist/` for each architecture. It
//! is downloaded into `<private>/update/versions/<version>`, checked against the release's SHA-256, tried, and
//! the image's `app-server` execs it when the server starts over. The first start of a version is a trial that lasts until
//! the server is ready: the door is closed and no background work runs, the JSON state is copied before it, and
//! a start that finds a trial already begun lays the copy back, drops the version and does not take it again by
//! itself. After the trial neither the data nor the version go back. The image's own version is always there.
//!
//! The 3D world is too large to travel with every version: a release `world-<version>` of its own, which
//! `world.json` names. It is downloaded once into `<private>/update/world/<version>`.
use crate::aicore::Refused;
use rustix::process::{Pid, Signal, WaitOptions, kill_process, waitpid};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    io::Write,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, LazyLock, Mutex, OnceLock, PoisonError},
    time::Duration,
};

pub const RELEASES: &str =
    "https://api.github.com/repos/Invariant0x/hornhoof/releases?per_page=100";
/// In the environment of the container: another place of the releases, for tests and the stand.
const RELEASES_ENV: &str = "HORNHOOF_RELEASES";
/// The argument a downloaded `app-server` answers by leaving at once: it loads on this image.
pub const SELF_CHECK: &str = "self-check";
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
/// A version on trial that is not ready by this term leaves.
const GIVE_UP_AFTER: Duration = Duration::from_secs(300);
/// A core that has not said by then whether it rests does not answer.
const REST_PATIENCE: Duration = Duration::from_secs(60);
const ASK_EVERY: u64 = 30 * 60;
/// The most an archive may be.
const MOST_ARCHIVE: u64 = 512 << 20;
/// The most a file of the state is copied.
const MOST_STATE: u64 = 64 << 20;

fn triple(version: &str) -> Option<(u64, u64, u64)> {
    let mut parts = version.split('.').map(|p| p.parse::<u64>().ok());
    let found = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(found)
}

fn arch() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "linux-arm64"
    } else {
        "linux-amd64"
    }
}

/// The world this version shows, as `release.sh world` printed it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
struct World {
    version: String,
    size: u64,
    sha256: String,
}
static WORLD: LazyLock<World> =
    LazyLock::new(|| serde_json::from_str(include_str!("world.json")).expect("world.json"));

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Record {
    /// The downloaded version that runs; none: the image's own.
    pub used: Option<String>,
    /// What ran before the version on trial.
    former: Option<String>,
    trial: Option<Trial>,
    /// The version that failed its trial.
    pub unfit: Option<String>,
    /// The owner's checkbox.
    pub auto: bool,
}

/// An installation takes new versions by itself until its owner says otherwise.
impl Default for Record {
    fn default() -> Self {
        Self {
            used: None,
            former: None,
            trial: None,
            unfit: None,
            auto: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct Trial {
    version: String,
    begun: bool,
}

/// A release as this installation can take it.
#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub version: String,
    /// The number of the image its binary needs.
    pub image: u64,
    url: String,
    size: u64,
    sha256: String,
    /// The 3D world it shows; none: the release does not say.
    world: Option<World>,
}

/// Where the versions lie and what a going back restores.
pub struct Folder {
    root: PathBuf,
    data: PathBuf,
    private: PathBuf,
}

impl Folder {
    pub fn new(private: PathBuf, data: PathBuf) -> Self {
        Self {
            root: private.join("update"),
            data,
            private,
        }
    }

    /// Only a record that is not there is an empty one: taken for empty, a record that cannot be read would
    /// put the image's old program on newer data.
    pub fn record(&self) -> io::Result<Record> {
        match fs::read(self.root.join("record.json")) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Record::default()),
            Err(e) => Err(e),
        }
    }

    fn save(&self, record: &Record) -> io::Result<()> {
        fs::create_dir_all(&self.root)?;
        let new = self.root.join("record.new");
        fs::write(&new, serde_json::to_vec(record)?)?;
        fs::File::open(&new)?.sync_all()?;
        fs::rename(new, self.root.join("record.json"))?;
        fs::File::open(&self.root)?.sync_all()
    }

    /// Reads, changes and saves the record as one step, for the writers that run while the server serves: the
    /// checkbox and the end of a download. One lock for the process: every call has a `Folder` of its own.
    fn change(&self, with: impl FnOnce(&mut Record)) -> io::Result<()> {
        static WRITING: Mutex<()> = Mutex::new(());
        // The lock guards no data: after a panic the record on the disk is still whole.
        let _held = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        let mut record = self.record()?;
        with(&mut record);
        self.save(&record)
    }

    fn version(&self, version: &str) -> PathBuf {
        self.root.join("versions").join(version)
    }

    /// Whether this process is a downloaded version itself.
    pub fn holds(&self, program: &Path) -> bool {
        program.starts_with(&self.root)
    }

    /// The folder of the downloaded version that has passed its trial and is newer than the image's `own`: for
    /// the commands of the installation, which start no trial. While one waits for its trial, the one before.
    pub fn settled(&self, own: &str) -> io::Result<Option<PathBuf>> {
        let record = self.record()?;
        let used = match record.trial {
            Some(_) => record.former,
            None => record.used,
        };
        Ok(used.and_then(|used| self.newer(&used, own)))
    }

    /// Only a version strictly newer than the image's: an image put in by hand under the same number runs.
    fn newer(&self, version: &str, own: &str) -> Option<PathBuf> {
        let folder = self.version(version);
        (triple(version)? > triple(own)? && folder.join("app-server").is_file()).then_some(folder)
    }

    /// At the start of the image's server: the folder of the version to exec, if another than the image's
    /// `own`. A trial found begun has failed. An error ends the start, and the container is started again.
    pub fn start(&self, own: &str) -> io::Result<Option<PathBuf>> {
        let mut record = self.record()?;
        if record.trial.as_ref().is_some_and(|t| t.begun) {
            // The mark goes last: a return cut off by the power is simply done again.
            self.restore()?;
            record.unfit = self.drop_trial(&mut record);
            self.save(&record)?;
        }
        // Only what runs and what a trial may go back to stays: whatever a download or a removal cut off by
        // the end of the process left goes now.
        if record.trial.is_none() {
            let _ = fs::remove_dir_all(self.root.join("state"));
        }
        let wanted = [&record.used, &record.former]
            .into_iter()
            .flatten()
            .filter(|version| self.newer(version, own).is_some());
        self.keep_only(&wanted.map(String::as_str).collect::<Vec<_>>());
        let Some(folder) = record.used.as_ref().and_then(|used| self.newer(used, own)) else {
            return Ok(None);
        };
        if let Some(trial) = record.trial.as_mut() {
            // The mark is written only after the whole copy.
            if self.keep_state().is_ok() {
                trial.begun = true;
                self.save(&record)?;
            } else {
                // Half a copy must not stay: the disk may be what was short.
                let _ = fs::remove_dir_all(self.root.join("state"));
                // Not taken again by itself, or it would be downloaded and fail to be copied without end.
                record.unfit = self.drop_trial(&mut record);
                self.save(&record)?;
                // Only now: the record on the disk never names a version that is gone.
                self.keep_only(record.used.as_deref().as_slice());
                return Ok(record.used.as_ref().and_then(|used| self.newer(used, own)));
            }
        }
        Ok(Some(folder))
    }

    /// The version on trial is no longer the one in use. Neither the record is saved nor a file removed here.
    fn drop_trial(&self, record: &mut Record) -> Option<String> {
        let version = record.trial.take()?.version;
        eprintln!("Hornhoof {version} did not get ready: the version before it runs");
        // A version taken anew over itself is no way back.
        record.used = record.former.take().filter(|former| *former != version);
        Some(version)
    }

    /// The server of the version on trial is ready: the mark goes, then the copy and the other versions, as
    /// far as they can be removed.
    pub fn ready(&self) -> io::Result<()> {
        let mut record = self.record()?;
        if record.trial.take().is_none() {
            return Ok(());
        }
        record.former = None;
        self.save(&record)?;
        let _ = fs::remove_dir_all(self.root.join("state"));
        self.keep_only(record.used.as_deref().as_slice());
        Ok(())
    }

    /// Removes every folder of a version but those named, as far as they can be removed.
    fn keep_only(&self, versions: &[&str]) {
        keep_only(&self.root.join("versions"), versions);
    }

    fn world(&self, version: &str) -> PathBuf {
        self.root.join("world").join(version)
    }

    /// Brings `world` unless it is there. There or not at all: it is downloaded, checked and unpacked beside its
    /// place. A download broken off begins again.
    async fn take_world(
        &self,
        releases: &str,
        world: &World,
        percent: impl Fn(u8),
    ) -> Result<(), &'static str> {
        let folder = self.world(&world.version);
        if !folder.is_dir() {
            let part = self.root.join("world").join("part");
            let _ = fs::remove_dir_all(&part);
            fs::create_dir_all(&part).map_err(|_| "update_no_space")?;
            let brought = match fetch_world(releases, world, &part, percent).await {
                Ok(()) => place(part.clone(), folder).await,
                failed => failed,
            };
            if brought.is_err() {
                let _ = fs::remove_dir_all(&part);
                return brought;
            }
        }
        Ok(())
    }

    pub fn on_trial(&self) -> bool {
        self.record()
            .is_ok_and(|r| r.trial.is_some_and(|t| t.begun))
    }

    pub fn set_auto(&self, auto: bool) -> io::Result<()> {
        self.change(|record| record.auto = auto)
    }

    /// The JSON state, sign-ins included: of the project's data and of the private folder, without repositories
    /// and downloads.
    fn keep_state(&self) -> io::Result<()> {
        let kept = self.root.join("state");
        let _ = fs::remove_dir_all(&kept);
        for (from, name) in [(&self.data, "data"), (&self.private, "private")] {
            walk(from, Path::new(""), &mut |rel| {
                put(&from.join(rel), &kept.join(name).join(rel))
            })?;
        }
        // Not `kept`: with nothing to copy it is not there.
        flush(&self.root)
    }

    /// The copy goes back over what the failed version wrote. Files it added stay: the old one does not look.
    fn restore(&self) -> io::Result<()> {
        let kept = self.root.join("state");
        for (to, name) in [(&self.data, "data"), (&self.private, "private")] {
            let from = kept.join(name);
            walk(&from, Path::new(""), &mut |rel| {
                put(&from.join(rel), &to.join(rel))
            })?;
            // The data and the private folder may be file systems of their own.
            if from.exists() {
                flush(to)?;
            }
        }
        Ok(())
    }

    /// The newest release `v2.x` at `releases`, or the one of `exact`.
    pub async fn latest(&self, releases: &str, exact: Option<&str>) -> Option<Release> {
        let http = http(releases)?;
        let list: Value = get(&http, releases).await?;
        let (version, found) = list
            .as_array()?
            .iter()
            .filter(|r| r["draft"] != true && r["prerelease"] != true)
            .filter_map(|r| Some((r["tag_name"].as_str()?.strip_prefix('v')?, r)))
            .filter(|(v, _)| triple(v).is_some_and(|t| t.0 == 2))
            .filter(|(v, _)| exact.is_none_or(|exact| exact == *v))
            .max_by_key(|(v, _)| triple(v))?;
        let manifest: Value = get(&http, &asset(found, "release.json")?).await?;
        let file = &manifest["files"][arch()];
        (manifest["version"] == version).then_some(())?;
        Some(Release {
            version: version.to_owned(),
            image: manifest["image"].as_u64()?,
            url: asset(found, file["name"].as_str()?)?,
            size: file["size"].as_u64().filter(|size| *size <= MOST_ARCHIVE)?,
            sha256: file["sha256"].as_str()?.to_owned(),
            world: World::deserialize(&manifest["world"]).ok(),
        })
    }

    /// Downloads, checks, unpacks and tries `release`, and names it for the next start. Anything that fails
    /// leaves the record as it was.
    pub async fn take(&self, releases: &str, release: &Release) -> Result<(), &'static str> {
        let folder = self.version(&release.version);
        let part = self.root.join("versions").join("part");
        let _ = fs::remove_dir_all(&part);
        fs::create_dir_all(&part).map_err(|_| "update_no_space")?;
        let taken = self.fetch(releases, release, &part).await;
        // On the disk before the record names it.
        let placed = match taken {
            Ok(()) => place(part.clone(), folder).await,
            failed => failed,
        };
        if placed.is_err() {
            let _ = fs::remove_dir_all(&part);
            return placed;
        }
        self.change(|record| {
            record.former = record.used.replace(release.version.clone());
            record.trial = Some(Trial {
                version: release.version.clone(),
                begun: false,
            });
        })
        .map_err(|_| "update_no_space")?;
        // The world shown now stays until the new version starts, which then finds its own there. One that does not come
        // now comes after the start. A machine of the fleet shows none, and its ship waits for the version.
        if let Some(world) = &release.world
            && self.world(&WORLD.version).is_dir()
            && live(|live| live.ship.is_none()) == Some(true)
        {
            let _ = self.take_world(releases, world, installed).await;
        }
        Ok(())
    }

    async fn fetch(
        &self,
        releases: &str,
        release: &Release,
        into: &Path,
    ) -> Result<(), &'static str> {
        let archive = into.join("package.tar.gz");
        let Release {
            url, size, sha256, ..
        } = release;
        download(releases, url, *size, sha256, &archive, installed).await?;
        let into = into.to_owned();
        tokio::task::spawn_blocking(move || unpack(&into, &archive))
            .await
            .map_err(|_| "update_unfit")?
    }
}

/// How much of what is being installed is downloaded.
fn installed(percent: u8) {
    live(|live| live.percent = percent);
}

fn asset(release: &Value, name: &str) -> Option<String> {
    release["assets"]
        .as_array()?
        .iter()
        .find(|a| a["name"] == name)?["browser_download_url"]
        .as_str()
        .map(str::to_owned)
}

/// The file at `url` into `into`, held to its size and digest.
async fn download(
    releases: &str,
    url: &str,
    size: u64,
    sha256: &str,
    into: &Path,
    percent: impl Fn(u8),
) -> Result<(), &'static str> {
    const DOWNLOAD: &str = "update_download";
    let mut answer = http(releases)
        .ok_or(DOWNLOAD)?
        .get(url)
        .send()
        .await
        .and_then(|a| a.error_for_status())
        .map_err(|_| DOWNLOAD)?;
    let mut file = fs::File::create(into).map_err(|_| "update_no_space")?;
    let (mut hash, mut got) = (Sha256::new(), 0u64);
    while let Some(chunk) = answer.chunk().await.map_err(|_| DOWNLOAD)? {
        got += chunk.len() as u64;
        if got > size {
            return Err("update_integrity");
        }
        hash.update(&chunk);
        file.write_all(&chunk).map_err(|_| "update_no_space")?;
        percent((got * 100 / size.max(1)) as u8);
    }
    let digest = crate::ports::linking::hex(&hash.finalize());
    if got != size || digest != sha256 {
        return Err("update_integrity");
    }
    Ok(())
}

/// The release is asked for by its tag: among all of them it would in time drop off the list.
async fn fetch_world(
    releases: &str,
    world: &World,
    into: &Path,
    percent: impl Fn(u8),
) -> Result<(), &'static str> {
    const DOWNLOAD: &str = "update_download";
    let version = &world.version;
    let list = releases.split('?').next().unwrap_or(releases);
    let at = format!("{}/tags/world-{version}", list.trim_end_matches('/'));
    let http = http(releases).ok_or(DOWNLOAD)?;
    let found = get(&http, &at).await.ok_or(DOWNLOAD)?;
    let url = asset(&found, &format!("hornhoof-world-{version}.tar.gz")).ok_or(DOWNLOAD)?;
    let archive = into.join("world.tar.gz");
    download(releases, &url, world.size, &world.sha256, &archive, percent).await?;
    let into = into.to_owned();
    tokio::task::spawn_blocking(move || {
        let unpacked = untar(&into, &archive, &[]);
        let _ = fs::remove_file(&archive);
        unpacked
            .then_some(())
            // The digest was right: what is left is the disk.
            .ok_or("update_no_space")
    })
    .await
    .map_err(|_| "update_unfit")?
}

/// The unpacked folder `from` takes the place of `to`, and is on the disk.
async fn place(from: PathBuf, to: PathBuf) -> Result<(), &'static str> {
    let _ = fs::remove_dir_all(&to);
    tokio::task::spawn_blocking(move || {
        // Before it has its name: that the folder is there says that it is whole.
        flush(&from)?;
        fs::rename(from, &to)?;
        flush(&to).inspect_err(|_| {
            let _ = fs::remove_dir_all(&to);
        })
    })
    .await
    .ok()
    .and_then(Result::ok)
    .ok_or("update_no_space")
}

/// Removes every folder below `root` but those named, as far as they can be removed.
fn keep_only(root: &Path, names: &[&str]) {
    for entry in fs::read_dir(root).into_iter().flatten().flatten() {
        if !entry
            .file_name()
            .to_str()
            .is_some_and(|name| names.contains(&name))
        {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// `names` of the archive, or all of it.
fn untar(into: &Path, archive: &Path, names: &[&str]) -> bool {
    Command::new("tar")
        .arg("-xzf")
        .arg(archive)
        .arg("-C")
        .arg(into)
        .args(names)
        .stdin(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// `app-server` and `dist/` of the archive, and a trial that the program starts.
fn unpack(into: &Path, archive: &Path) -> Result<(), &'static str> {
    const UNFIT: &str = "update_unfit";
    let unpacked = untar(into, archive, &["app-server", "dist"]);
    let _ = fs::remove_file(archive);
    let tried = Command::new(into.join("app-server"))
        .arg(SELF_CHECK)
        .stdin(Stdio::null())
        .status();
    (unpacked && tried.is_ok_and(|s| s.success()))
        .then_some(())
        .ok_or(UNFIT)
}

/// Puts on the disk all that was written to the file system of `folder`.
fn flush(folder: &Path) -> io::Result<()> {
    let done = Command::new("sync")
        .arg("-f")
        .arg(folder)
        .stdin(Stdio::null())
        .status()?;
    done.success()
        .then_some(())
        .ok_or_else(|| io::Error::other("sync failed"))
}

/// A whole file in place of `to`. It is on the disk after `flush`.
fn put(from: &Path, to: &Path) -> io::Result<()> {
    if let Some(folder) = to.parent() {
        fs::create_dir_all(folder)?;
    }
    let new = to.with_extension("new-copy");
    fs::copy(from, &new)?;
    fs::rename(new, to)
}

/// The installer files of the computers lie beside the web client in the image; a downloaded `dist` has none
/// and lends the image's.
pub fn lend_installers(image_dist: &Path, dist: &Path) {
    for name in ["install.sh", "install.ps1", "kits"] {
        let (theirs, ours) = (image_dist.join(name), dist.join(name));
        if theirs.exists() && fs::symlink_metadata(&ours).is_err() {
            let _ = std::os::unix::fs::symlink(theirs, ours);
        }
    }
}

/// Every `.json` and `.jsonl` below `root` that the server itself writes, by its path from it. Left out:
/// repositories and checkouts, downloads, and the homes of the programs (the folders inside a `provider`), whose
/// journals are large and which nothing changes before ready, when no program runs; the core's folder, whose
/// database and journals belong together: one put back without the other would tear them apart.
fn walk(root: &Path, rel: &Path, each: &mut dyn FnMut(&Path) -> io::Result<()>) -> io::Result<()> {
    let entries = match fs::read_dir(root.join(rel)) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let kind = entry.file_type()?;
        let below = rel.join(&name);
        if kind.is_dir() {
            let left_out = rel == Path::new("provider")
                || below == Path::new("aicore")
                || ["git", "clients", "update"].iter().any(|n| name == *n)
                || root.join(&below).join(".git").exists();
            if !left_out {
                walk(root, &below, each)?;
            }
        } else if kind.is_file()
            && below
                .extension()
                .is_some_and(|e| e == "json" || e == "jsonl")
            && entry.metadata()?.len() <= MOST_STATE
        {
            each(&below)?;
        }
    }
    Ok(())
}

fn http(releases: &str) -> Option<reqwest::Client> {
    reqwest::Client::builder()
        .https_only(releases.starts_with("https://"))
        .user_agent("hornhoof")
        .connect_timeout(Duration::from_secs(30))
        .read_timeout(Duration::from_secs(120))
        .build()
        .ok()
}

async fn get(http: &reqwest::Client, url: &str) -> Option<Value> {
    let answer = http.get(url).send().await.ok()?;
    answer.error_for_status().ok()?.json().await.ok()
}

/// What this installation knows of updates now.
#[derive(Debug, Default, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub current: String,
    /// A newer version that is offered.
    pub available: Option<String>,
    /// The offered version needs a newer image: only a full install brings it.
    pub full_install: bool,
    pub auto: bool,
    pub installing: bool,
    /// How much of the version being installed is downloaded; at 100 it is unpacked and tried.
    pub percent: u8,
    /// Downloaded: it is put in when the agents' turns end.
    pub waiting: bool,
    pub error: Option<&'static str>,
}

#[derive(Default)]
struct Live {
    found: Option<Release>,
    /// The version of the ship this machine of the fleet follows.
    ship: Option<String>,
    asked: bool,
    installing: bool,
    percent: u8,
    /// A version is in place and the server has to restart into it.
    waiting: bool,
    error: Option<&'static str>,
    /// Why the world did not come, until it is tried again.
    world_failed: Option<&'static str>,
    /// How much of the world is downloaded, while it is on its way; at 100 it is unpacked.
    world_percent: Option<u8>,
}

static LIVE: Mutex<Option<Live>> = Mutex::new(None);
static RESTART: OnceLock<tokio::sync::Notify> = OnceLock::new();
static WORLD_AGAIN: tokio::sync::Notify = tokio::sync::Notify::const_new();
type Start = Box<dyn FnOnce() + Send>;
static DEFERRED: Mutex<Vec<Start>> = Mutex::new(Vec::new());

fn live<T>(with: impl FnOnce(&mut Live) -> T) -> Option<T> {
    let mut held = LIVE.lock().ok()?;
    Some(with(held.get_or_insert_with(Live::default)))
}

fn set(name: &str) -> Option<std::ffi::OsString> {
    std::env::var_os(name).filter(|v| !v.is_empty())
}

/// The folder of this installation; none where it has no private folder.
pub fn folder() -> Option<Folder> {
    Some(Folder::new(
        set("HORNHOOF_PRIVATE_DIR")?.into(),
        set("APP_DATA_DIR")?.into(),
    ))
}

fn releases() -> String {
    std::env::var(RELEASES_ENV).unwrap_or_else(|_| RELEASES.into())
}

fn image() -> u64 {
    std::env::var("HORNHOOF_IMAGE")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

pub fn on_trial() -> bool {
    folder().is_some_and(|f| f.on_trial())
}

/// Work with an effect outside the request that starts it (a tick, a sign-in, a line to another computer):
/// at once, and on a trial only when the server is ready.
pub fn after_ready(start: impl FnOnce() + Send + 'static) {
    match DEFERRED.lock() {
        Ok(mut deferred) if on_trial() => deferred.push(Box::new(start)),
        _ => start(),
    }
}

/// On a trial: a server that is not ready in time leaves, and the next start goes back.
pub fn watch_trial() {
    if on_trial() {
        // On a thread of its own: a server that hangs does not run a task of its runtime.
        std::thread::spawn(|| {
            std::thread::sleep(GIVE_UP_AFTER);
            if on_trial() {
                std::process::exit(1);
            }
        });
    }
}

/// The server is ready and the door is still closed: the trial is over and the deferred work starts.
pub fn open() -> io::Result<()> {
    if let Some(folder) = folder() {
        folder.ready()?;
    }
    let deferred = DEFERRED
        .lock()
        .map(|mut d| std::mem::take(&mut *d))
        .unwrap_or_default();
    deferred.into_iter().for_each(|start| start());
    Ok(())
}

/// Waits until the server is to leave for the version that was put in place.
pub async fn restart_asked() {
    RESTART.get_or_init(Default::default).notified().await;
}

/// The program and the files of the image (`stack/docker/Dockerfile`).
const IMAGE_SERVER: &str = "/app/app-server";
const IMAGE_DIST: &str = "/app/dist";

/// Begins anew in the same process, as at a start of the container: what agents left running in the container, a
/// collector or a site, goes on. Returns only if that failed.
pub fn start_over() -> io::Error {
    end_children();
    Command::new(IMAGE_SERVER)
        .env("APP_DIST", IMAGE_DIST)
        .exec()
}

/// Ends the helpers the server started itself: the new server starts its own. The agents' programs are the core's
/// children, never the server's.
fn end_children() {
    let Ok(all) = fs::read_dir("/proc") else {
        return;
    };
    let own = std::process::id();
    for entry in all.flatten() {
        let id = entry.file_name().to_str().and_then(|n| n.parse().ok());
        let Some(pid) = id.and_then(Pid::from_raw) else {
            continue;
        };
        let stat = fs::read_to_string(entry.path().join("stat")).unwrap_or_default();
        // `pid (name) state parent …`; the name may hold anything.
        let parent = stat
            .rsplit_once(')')
            .and_then(|(_, rest)| rest.split_whitespace().nth(1));
        if parent == Some(own.to_string().as_str()) {
            let _ = kill_process(pid, Signal::KILL);
            let _ = waitpid(Some(pid), WaitOptions::empty());
        }
    }
}

/// Where the world of this version lies, or will when it has come. None: an installation that takes nothing
/// by itself and where nobody has put it.
pub fn world() -> Option<PathBuf> {
    let at = folder()?.world(&WORLD.version);
    (image() != 0 || at.is_dir()).then_some(at)
}

/// Why the world did not come; none while it is on the way or there.
pub fn world_failure() -> Option<&'static str> {
    live(|live| live.world_failed).flatten()
}

/// How much of the world on its way is downloaded.
pub fn world_percent() -> Option<u8> {
    live(|live| live.world_percent).flatten()
}

/// A person asks for a world that did not come: it is downloaded anew at once.
pub fn world_again() {
    if live(|live| live.world_failed.take()).flatten().is_some() {
        WORLD_AGAIN.notify_one();
    }
}

/// Brings `world`, and only then removes the others; after a failure it is tried again in half an hour, or at
/// [`world_again`].
async fn bring_world(folder: Folder, releases: &str, world: &World) {
    let told = |percent| {
        live(|live| live.world_percent = Some(percent));
    };
    while let Err(why) = folder.take_world(releases, world, told).await {
        live(|live| live.world_percent = None);
        eprintln!("The world {} was not taken: {why}", world.version);
        live(|live| live.world_failed = Some(why));
        let half_hour = Duration::from_secs(ASK_EVERY);
        let _ = tokio::time::timeout(half_hour, WORLD_AGAIN.notified()).await;
        live(|live| live.world_failed = None);
    }
    live(|live| live.world_percent = None);
    keep_only(&folder.root.join("world"), &[&world.version]);
}

/// None on an image that takes no versions, and on a machine of the fleet, which has no choice of its own.
pub fn status() -> Option<Status> {
    if image() == 0 {
        return None;
    }
    let record = folder()?.record().ok()?;
    live(|live| {
        let found = live.found.as_ref();
        live.ship.is_none().then(|| Status {
            current: CURRENT.into(),
            available: found.map(|r| r.version.clone()),
            full_install: found.is_some_and(|r| r.image > image()),
            auto: record.auto,
            installing: live.installing,
            percent: live.percent,
            waiting: live.waiting,
            // A version that did not get ready is taken again only by a press.
            error: live.error.or(found
                .is_some_and(|r| record.unfit.as_ref() == Some(&r.version))
                .then_some("update_failed")),
        })
    })
    .flatten()
}

pub fn set_auto(auto: bool) -> io::Result<()> {
    folder().ok_or(io::ErrorKind::Unsupported)?.set_auto(auto)
}

/// On a machine of the fleet: the version its ship runs. The machine takes that one, by itself. None: it left
/// the ship and has its own choice again.
pub fn follow(version: Option<&str>) {
    live(|live| {
        if live.ship.as_deref() != version {
            live.ship = version.map(str::to_owned);
            live.asked = false;
        }
    });
}

/// What an exit for another version waits for: the push of a result, held by each copy of this.
static HELD: LazyLock<Arc<()>> = LazyLock::new(Arc::default);

pub fn hold() -> Arc<()> {
    HELD.clone()
}

fn pushing() -> bool {
    Arc::strong_count(&HELD) > 1
}

/// Whether the server leaves now for the downloaded version: there is one and the core rests, so no agent works and
/// nothing new begins. Until then the core begins nothing either, for on a busy ship somebody always waits for a turn:
/// what is under way ends, the rest is kept and goes on after the start, which tells the core of the pause anew. Only
/// while a call, a sign-in or a question lasts, which a person ends when they like, the others go on.
/// A core that does not answer holds nothing: the update may be its cure. Only its next start opens a core that rests,
/// so from there on the server leaves, and every way from [`restart_asked`] ends in a new start.
pub async fn leave() -> bool {
    leave_by(crate::aicore::ask).await
}

async fn leave_by<F>(ask: impl Fn(&'static str, Value) -> F) -> bool
where
    F: Future<Output = Result<Value, Refused>>,
{
    // A core that rests stays closed: it is asked when everything else is ready to go.
    if live(|live| live.waiting) != Some(true) || pushing() {
        return false;
    }
    let rest = ask("core.rest", json!({ "min_seconds": 0 }));
    let said = tokio::time::timeout(REST_PATIENCE, rest).await;
    if let Ok(Ok(said)) = said
        && said["resting"] == false
    {
        let mut held = said["held"].as_array().into_iter().flatten();
        let person =
            held.any(|one| matches!(one["why"].as_str(), Some("call" | "login" | "question")));
        let word = match person && !app_core::pause::is_paused() {
            true => "core.resume",
            false => "core.pause",
        };
        let _ = tokio::time::timeout(REST_PATIENCE, ask(word, json!({}))).await;
        return false;
    }
    // A push that began while the core was asked.
    while pushing() {
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    RESTART.get_or_init(Default::default).notify_one();
    true
}

/// "Update now": a person asked, also for a version that failed before.
pub fn install_now() {
    tokio::spawn(install(true));
}

/// The release to take now. By itself (not `asked`) not one that did not get ready, and after a failure not
/// before the releases were asked again.
fn due(live: &Live, asked: bool, unfit: Option<&str>, image: u64) -> Option<Release> {
    let release = live.found.clone().filter(|r| r.image <= image)?;
    let held_back = !asked && (live.error.is_some() || unfit == Some(&release.version));
    let other = live
        .ship
        .as_ref()
        .is_some_and(|ship| *ship != release.version);
    (!live.installing && !live.waiting && !other && !held_back).then_some(release)
}

/// The list of releases was had: what it offers, and what failed before may be tried again.
fn listed(live: &mut Live, found: Release) {
    live.error = None;
    live.found = (triple(&found.version) > triple(CURRENT)).then_some(found);
}

async fn install(asked: bool) {
    let Some(folder) = folder() else { return };
    let Ok(Record { unfit, .. }) = folder.record() else {
        return;
    };
    let release = live(|live| {
        let release = due(live, asked, unfit.as_deref(), image())?;
        live.installing = true;
        live.percent = 0;
        live.error = None;
        Some(release)
    })
    .flatten();
    let Some(release) = release else { return };
    let taken = folder.take(&releases(), &release).await;
    // A machine of the fleet has no screen that says it.
    if let Err(why) = &taken {
        eprintln!("Hornhoof {} was not taken: {why}", release.version);
    }
    live(|live| {
        live.installing = false;
        live.waiting = taken.is_ok();
        live.error = taken.err();
    });
}

/// Whether the releases could be had.
async fn ask(folder: &Folder, releases: &str) -> bool {
    let ship = live(|live| live.ship.clone()).flatten();
    if ship.as_deref() == Some(CURRENT) {
        live(|live| live.found = None);
        return true;
    }
    // A release list that cannot be had changes nothing.
    let Some(found) = folder.latest(releases, ship.as_deref()).await else {
        return false;
    };
    live(|live| listed(live, found));
    true
}

/// "Check for updates": a person asks the releases now. False: they could not be had.
pub async fn check() -> bool {
    match folder() {
        Some(folder) => pressed(&folder, &releases()).await,
        None => false,
    }
}

/// A person waits for this answer: a request that did not get through is made once more.
async fn pressed(folder: &Folder, releases: &str) -> bool {
    ask(folder, releases).await || ask(folder, releases).await
}

/// The life of the updates while the server runs: the releases are asked every half hour, a version is taken by
/// itself when the owner allows it or the ship runs it, and the server leaves for it when no agent works.
pub fn run() {
    let Some(folder) = folder() else { return };
    if image() == 0 {
        return;
    }
    // A task of its own: it takes minutes, and no version waits for it.
    if let Some(of_world) = self::folder() {
        tokio::spawn(async move { bring_world(of_world, &releases(), &WORLD).await });
    }
    tokio::spawn(async move {
        let mut since = 0u64;
        loop {
            let asked = live(|live| std::mem::replace(&mut live.asked, true)).unwrap_or(true);
            if !asked || since >= ASK_EVERY {
                ask(&folder, &releases()).await;
                since = 0;
            }
            if folder.record().is_ok_and(|r| r.auto) || live(|l| l.ship.is_some()).unwrap_or(false)
            {
                install(false).await;
            }
            if live(|l| l.ship.is_none()) == Some(true) {
                leave().await;
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
            since += 5;
        }
    });
}

#[cfg(test)]
#[path = "update_tests.rs"]
mod tests;
