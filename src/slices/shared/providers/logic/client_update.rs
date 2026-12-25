//! F94: a newer CLI from its publisher's registry. The archive is checked against the registry's integrity
//! value, only the known member is unpacked, and the program says its version and passes a trial without an
//! account before it is put in use. Anything that fails leaves the version in use.
use super::clients::{Client, ClientPin, Kept, Record, Shelf, digest, triple};
use app_platform::download;
use base64::Engine;
use serde_json::Value;
use std::{
    future::Future,
    path::{Path, PathBuf},
    pin::Pin,
    process::Stdio,
    sync::Arc,
    time::Duration,
};

pub(super) const DOWNLOAD: &str = "client_update_download";
pub(super) const INTEGRITY: &str = "client_update_integrity";
pub(super) const NO_SPACE: &str = "client_update_no_space";
pub(super) const UNFIT: &str = "client_update_unfit";
/// A trial that gave no answer and will be made again.
pub(super) const SILENT: &str = "client_update_silent";
/// A version that did not answer this many times is as unfit as one that answered wrongly.
const ATTEMPTS: u8 = 3;
const REQUEST: Duration = Duration::from_secs(600);

/// What a trial of a downloaded version told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Verdict {
    Fit,
    /// Another version, a screen that is known to be wrong, a link that is refused: final.
    Unfit,
    /// The program did not start or showed nothing known in time (a loaded machine does that): an attempt.
    Silent,
}

pub(super) type Trial =
    fn(Client, PathBuf) -> Pin<Box<dyn Future<Output = Verdict> + Send + 'static>>;

#[derive(Clone)]
pub(super) struct Updater {
    pub shelf: Arc<Shelf>,
    pub registry: String,
    /// Whether that many more bytes fit what the machine allots.
    pub room: fn(u64) -> bool,
    pub trial: Trial,
    /// The image's file of a client, and the node that runs a script.
    pub image: fn(Client) -> PathBuf,
    pub node: PathBuf,
}

/// Why a release was not taken, before it is written down.
enum Failure {
    Code(&'static str),
    Trial(Verdict),
}

impl From<&'static str> for Failure {
    fn from(code: &'static str) -> Self {
        Failure::Code(code)
    }
}

#[derive(Debug)]
pub(super) struct Release {
    pub version: String,
    url: String,
    integrity: Vec<u8>,
    unpacked: u64,
}

fn arch() -> (&'static str, &'static str) {
    if cfg!(target_arch = "aarch64") {
        ("arm64", "aarch64-unknown-linux-musl")
    } else {
        ("x64", "x86_64-unknown-linux-musl")
    }
}

/// The publisher's package and the one member taken from its archive.
fn package(client: Client) -> Option<(String, String)> {
    let (arch, triple) = arch();
    let (name, member) = match client {
        Client::Claude => (
            format!("@anthropic-ai/claude-code-linux-{arch}"),
            "claude".into(),
        ),
        Client::Codex => ("@openai/codex".into(), format!("vendor/{triple}/bin/codex")),
        Client::Kimi => ("@moonshot-ai/kimi-code".into(), "dist/main.mjs".into()),
        Client::OpenCode => {
            let baseline = if arch == "x64" { "-baseline" } else { "" };
            (
                format!("opencode-linux-{arch}{baseline}"),
                "bin/opencode".to_owned(),
            )
        }
        Client::Antigravity => return None,
    };
    Some((name, format!("package/{member}")))
}

/// The code of a failure, with what the record keeps of a failed trial.
fn note(record: &mut Record, version: &str, failure: Failure) -> &'static str {
    let verdict = match failure {
        Failure::Code(code) => return code,
        Failure::Trial(verdict) => verdict,
    };
    let before = record.unanswered.take().filter(|(of, _)| of == version);
    let times = before.map_or(0, |(_, times)| times) + 1;
    if verdict == Verdict::Unfit || times >= ATTEMPTS {
        record.unfit = Some(version.to_owned());
        UNFIT
    } else {
        record.unanswered = Some((version.to_owned(), times));
        SILENT
    }
}

/// One member of the archive as a file of the shelf.
fn extract(
    shelf: &Shelf,
    archive: &Path,
    member: &str,
    to: &Path,
    mode: u32,
) -> Result<(), &'static str> {
    shelf
        .dir
        .write_with(to, mode, |out| {
            let status = std::process::Command::new("tar")
                .arg("-xzOf")
                .arg(archive)
                .arg(member)
                .stdin(Stdio::null())
                .stdout(Stdio::from(out.try_clone()?))
                .stderr(Stdio::null())
                .status()?;
            match status.success() {
                true => Ok(()),
                false => Err(std::io::Error::other("tar")),
            }
        })
        .map_err(|_| DOWNLOAD)
}

impl Updater {
    fn http(&self) -> Option<reqwest::Client> {
        reqwest::Client::builder()
            .https_only(self.registry.starts_with("https://"))
            .redirect(reqwest::redirect::Policy::none())
            .timeout(REQUEST)
            .build()
            .ok()
    }

    async fn manifest(&self, path: &str) -> Option<Value> {
        let url = format!("{}/{path}", self.registry);
        let answer = self.http()?.get(url).send().await.ok()?;
        answer.error_for_status().ok()?.json().await.ok()
    }

    /// The publisher's newest release, noted in the record.
    pub(super) async fn latest(&self, client: Client) -> Option<Release> {
        let (name, _) = package(client)?;
        let release = self.release(client, &name).await;
        let Some(mut record) = self.shelf.read(client) else {
            return release;
        };
        match &release {
            Some(found) => {
                record.available = Some(found.version.clone());
                let unfit = record.unfit.as_ref() == Some(&found.version);
                record.error = unfit.then(|| UNFIT.into());
            }
            None => record.error = Some(DOWNLOAD.into()),
        }
        self.shelf.save(client, &record);
        release
    }

    async fn release(&self, client: Client, name: &str) -> Option<Release> {
        let mut found = self.manifest(&format!("{name}/latest")).await?;
        let version = found["version"].as_str()?.to_owned();
        triple(&version)?;
        // Codex publishes each platform as a version of its one package.
        if client == Client::Codex {
            let platform = format!("{name}/{version}-linux-{}", arch().0);
            found = self.manifest(&platform).await?;
        }
        let dist = &found["dist"];
        let url = dist["tarball"].as_str()?;
        if !url.starts_with(&format!("{}/", self.registry)) {
            return None;
        }
        let integrity = dist["integrity"].as_str()?.strip_prefix("sha512-")?;
        Some(Release {
            version,
            url: url.to_owned(),
            integrity: base64::engine::general_purpose::STANDARD
                .decode(integrity)
                .ok()?,
            unpacked: dist["unpackedSize"].as_u64()?,
        })
    }

    /// The version a new line of the client starts with.
    pub(super) async fn in_use(&self, client: Client) -> Option<String> {
        match self.shelf.placed(client) {
            Some(kept) => Some(kept.version),
            None => self.image_version(client).await,
        }
    }

    /// Asked once: the image does not change while the server runs.
    pub(super) async fn image_version(&self, client: Client) -> Option<String> {
        if let Some(known) = self.shelf.image_version(client) {
            return Some(known);
        }
        let asked = self.version_of(client, &self.held(client)?).await?;
        self.shelf.keep_image_version(client, &asked);
        Some(asked)
    }

    async fn version_of(&self, client: Client, file: &Path) -> Option<String> {
        let mut command = match client {
            Client::Kimi => {
                let mut node = tokio::process::Command::new(&self.node);
                node.arg(file);
                node
            }
            _ => tokio::process::Command::new(file),
        };
        // On the private volume: the temporary folder is small.
        let home = self.shelf.scratch(client.name())?;
        command
            .arg("--version")
            .env_clear()
            .env("HOME", &home)
            .env("PATH", "/usr/bin:/bin")
            .env("DISABLE_AUTOUPDATER", "1")
            .current_dir(&home)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let output = tokio::time::timeout(Duration::from_secs(30), command.output())
            .await
            .ok()?
            .ok()?;
        self.shelf.clear(client.name());
        String::from_utf8_lossy(&output.stdout)
            .split_whitespace()
            .find(|word| triple(word).is_some())
            .map(str::to_owned)
    }

    /// Whether a line of the client has a file to start: the image's, or one of the shelf.
    pub(super) fn present(&self, client: Client) -> bool {
        self.shelf.placed(client).is_some() || self.held(client).is_some()
    }

    /// The image's file, when the image holds the whole client: one without its helper holds none. A computer set up
    /// from an older image keeps such a file through every update of the server.
    fn held(&self, client: Client) -> Option<PathBuf> {
        let file = (self.image)(client);
        let helped = client
            .helper()
            .is_none_or(|helper| file.with_file_name(helper).is_file());
        (file.is_file() && helped).then_some(file)
    }

    /// The client is there, or the pinned file is fetched from its publisher first. One download at a time: who
    /// comes while it runs waits for it. It goes on when the caller that started it does not wait to the end.
    pub(super) async fn ensure(&self, client: Client, pin: ClientPin) -> Result<(), &'static str> {
        if self.present(client) {
            return Ok(());
        }
        let me = self.clone();
        tokio::spawn(async move { me.fetch_pinned(client, pin).await })
            .await
            .unwrap_or(Err(DOWNLOAD))
    }

    /// For a sign-in, which does not wait: `true` while the pinned file is being fetched (started here when no
    /// sign-in has asked for it yet), `false` when the client is there. A download that failed is told once.
    pub(super) fn coming(&self, client: Client, pin: ClientPin) -> Result<bool, &'static str> {
        let mut wanted = self.shelf.wanted.lock().map_err(|_| DOWNLOAD)?;
        if self.present(client) {
            wanted.remove(&client);
            return Ok(false);
        }
        match wanted.get(&client) {
            Some(None) => Ok(true),
            Some(Some(code)) => {
                let code = *code;
                wanted.remove(&client);
                Err(code)
            }
            None => {
                wanted.insert(client, None);
                let me = self.clone();
                tokio::spawn(async move {
                    let ended = me.ensure(client, pin).await;
                    if let Ok(mut wanted) = me.shelf.wanted.lock() {
                        match ended {
                            Ok(()) => wanted.remove(&client),
                            Err(code) => wanted.insert(client, Some(code)),
                        };
                    }
                });
                Ok(true)
            }
        }
    }

    /// What was downloaded before is checked and put in use ([`Shelf::load`]), and where the image has none,
    /// nothing older than `pinned`. Under the client's turn, which is handed back: a download that runs keeps
    /// its folder.
    pub(super) async fn load(
        &self,
        client: Client,
        image: Option<String>,
        pinned: Option<String>,
    ) -> tokio::sync::MutexGuard<'_, ()> {
        let turn = self.shelf.fetching[client as usize].lock().await;
        let shelf = self.shelf.clone();
        let _ = tokio::task::spawn_blocking(move || {
            shelf.load(client, image.as_deref());
            if let Some(pinned) = pinned {
                shelf.drop_older(client, &pinned);
            }
        })
        .await;
        turn
    }

    async fn fetch_pinned(&self, client: Client, pin: ClientPin) -> Result<(), &'static str> {
        // Fetched by the one waited for, or by an earlier run of the server.
        let _turn = self.load(client, None, Some(pin.version.clone())).await;
        if self.present(client) {
            return Ok(());
        }
        let _shown = self.shelf.start(client);
        // What a server stopped in the middle of this download left.
        let folder = Path::new(client.name()).join(&pin.version);
        let _ = self.shelf.dir.remove_dir_all(folder);
        let taken = self.fetch_file(client, &pin).await;
        self.conclude(client, |record| {
            record.available = Some(pin.version.clone());
            taken
        })
    }

    /// The archive and then the file are exactly those of the release, so nothing more is tried.
    async fn fetch_file(&self, client: Client, pin: &ClientPin) -> Result<Kept, &'static str> {
        let kept = self
            .obtain(
                client,
                &pin.version,
                &pin.url,
                pin.archive_sha256.clone(),
                pin.member.clone(),
                pin.bytes,
            )
            .await?;
        if (kept.sha256, kept.bytes) != (pin.sha256, pin.bytes) {
            return Err(INTEGRITY);
        }
        Ok(kept)
    }

    /// The archive of a version, checked against `sum` and unpacked into the version's folder; it does not stay.
    async fn obtain(
        &self,
        client: Client,
        version: &str,
        url: &str,
        sum: Vec<u8>,
        member: String,
        size: u64,
    ) -> Result<Kept, &'static str> {
        // The archive is smaller than what it unpacks to, and both lie there for a moment.
        if !(self.room)(size.saturating_mul(2)) {
            return Err(NO_SPACE);
        }
        let folder = Path::new(client.name()).join(version);
        self.shelf
            .dir
            .create_dir_all(&folder, 0o700)
            .map_err(|_| DOWNLOAD)?;
        let archive = folder.join("package.tgz");
        let unpacked = match self.download(url, sum, &archive).await {
            Ok(()) => self.unpack(client, member, &folder, &archive).await,
            Err(code) => Err(code),
        };
        let _ = self.shelf.dir.remove_file(&archive);
        Ok(Kept {
            version: version.to_owned(),
            ..unpacked?
        })
    }

    /// Takes `release` when it is newer than the version in use. `Ok(true)`: it is now the one in use.
    pub(super) async fn take(
        &self,
        client: Client,
        release: Release,
    ) -> Result<bool, &'static str> {
        // Not beside a download of the pinned one: both write under the client's folder.
        let _turn = self.shelf.fetching[client as usize].lock().await;
        if triple(&release.version) <= self.in_use(client).await.as_deref().and_then(triple) {
            return Ok(false);
        }
        if self.shelf.record(client).unfit.as_ref() == Some(&release.version) {
            return Err(UNFIT);
        }
        let taken = self.fetch(client, &release).await;
        self.conclude(client, |record| {
            taken.map_err(|failure| note(record, &release.version, failure))
        })
        .map(|()| true)
    }

    /// Writes down how a download ended and puts a new version in use. Whether that could be written or not,
    /// only the version in use and the one before it stay on the disk.
    fn conclude(
        &self,
        client: Client,
        ended: impl FnOnce(&mut Record) -> Result<Kept, &'static str>,
    ) -> Result<(), &'static str> {
        let mut record = self.shelf.read(client).ok_or(DOWNLOAD)?;
        let former = record.current.clone();
        let ended = ended(&mut record);
        match &ended {
            Ok(kept) => {
                record.current = Some(kept.clone());
                record.error = None;
            }
            Err(code) => record.error = Some((*code).into()),
        }
        let saved = self.shelf.save(client, &record);
        let ended = ended.and_then(|kept| {
            saved.ok_or(DOWNLOAD)?;
            self.shelf.place(client, Some(kept));
            Ok(())
        });
        self.sweep(client, former);
        ended
    }

    /// F08: at the limit of space a former version goes at once, unless a process still runs from it.
    pub(super) fn drop_former(&self) {
        let held = app_platform::processes::held();
        for client in Client::ALL {
            // Not beside a download: it writes under the client's folder.
            let Ok(_turn) = self.shelf.fetching[client as usize].try_lock() else {
                continue;
            };
            let (Some(record), Ok(root)) =
                (self.shelf.read(client), self.shelf.dir.join(client.name()))
            else {
                continue;
            };
            let versions = self.shelf.dir.list(client.name()).unwrap_or_default();
            let running = versions
                .iter()
                .filter_map(|entry| entry.name.to_str())
                .filter(|v| held.iter().any(|at| at.starts_with(root.join(v))));
            let keep: Vec<_> = running
                .map(str::to_owned)
                .chain(record.current.map(|k| k.version))
                .collect();
            self.shelf.keep_only(client, &keep);
        }
    }

    /// The version in use stays, and the one that was in use until now: a turn that runs may work from its
    /// folder. That one goes at the next start of the server or the next update.
    fn sweep(&self, client: Client, former: Option<Kept>) {
        let Some(record) = self.shelf.read(client) else {
            return;
        };
        let keep: Vec<_> = [record.current, former]
            .into_iter()
            .flatten()
            .map(|k| k.version)
            .collect();
        self.shelf.keep_only(client, &keep);
    }

    async fn fetch(&self, client: Client, release: &Release) -> Result<Kept, Failure> {
        let (_, member) = package(client).ok_or(DOWNLOAD)?;
        let kept = self
            .obtain(
                client,
                &release.version,
                &release.url,
                release.integrity.clone(),
                member,
                release.unpacked,
            )
            .await?;
        let file = self
            .shelf
            .dir
            .join(Shelf::rel(client, &release.version))
            .map_err(|_| DOWNLOAD)?;
        let verdict = match self.version_of(client, &file).await {
            None => Verdict::Silent,
            Some(said) if said != release.version => Verdict::Unfit,
            Some(_) => (self.trial)(client, file).await,
        };
        if verdict != Verdict::Fit {
            return Err(Failure::Trial(verdict));
        }
        Ok(kept)
    }

    /// The archive, put in place only when its sum is the expected one (sha512 of a registry, sha256 of a pin).
    async fn download(&self, url: &str, expected: Vec<u8>, to: &Path) -> Result<(), &'static str> {
        let http = self.http().ok_or(DOWNLOAD)?;
        let dir = self.shelf.dir.try_clone().map_err(|_| DOWNLOAD)?;
        download::download(&http, url, expected, dir, to.to_owned())
            .await
            .map_err(|failed| match failed {
                download::Failed::Integrity => INTEGRITY,
                download::Failed::Download => DOWNLOAD,
            })
    }

    /// The one member, as the client's file; its digest and length are what is checked from now on.
    async fn unpack(
        &self,
        client: Client,
        member: String,
        folder: &Path,
        archive: &Path,
    ) -> Result<Kept, &'static str> {
        let shelf = self.shelf.clone();
        let file = folder.join(client.file());
        let archive = shelf.dir.join(archive).map_err(|_| DOWNLOAD)?;
        let folder = folder.to_owned();
        tokio::task::spawn_blocking(move || {
            extract(&shelf, &archive, &member, &file, 0o700)?;
            if client == Client::Kimi {
                // The script asks its package file what it is: the publisher's own, from the same archive.
                let manifest = folder.join("package.json");
                extract(&shelf, &archive, "package/package.json", &manifest, 0o600)?;
            }
            let sum = |file: &Path| {
                let written = shelf.dir.open_read(file).map_err(|_| DOWNLOAD)?;
                digest(written).map_err(|_| DOWNLOAD)
            };
            let helper = match client.helper() {
                Some(name) => {
                    // It lies beside the client in the publisher's archive too.
                    let from = Path::new(&member).with_file_name(name);
                    let to = folder.join(name);
                    extract(&shelf, &archive, from.to_str().ok_or(DOWNLOAD)?, &to, 0o700)?;
                    Some(sum(&to)?)
                }
                None => None,
            };
            let (sha256, bytes) = sum(&file)?;
            Ok(Kept {
                version: String::new(),
                sha256,
                bytes,
                helper,
            })
        })
        .await
        .map_err(|_| DOWNLOAD)?
    }
}

#[cfg(test)]
#[path = "../tests/client_update_tests.rs"]
mod tests;
