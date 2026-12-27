//! F94: the one place that says where a provider CLI is: in the image, or in this server's private folder
//! when a newer one was downloaded, checked and tried there (`client_update.rs`).
use super::super::{Dir, resources};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    io::Read,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex},
};

/// The standard file that marks a folder as a cache (CACHEDIR.TAG).
const CACHE_MARK: &str = "CACHEDIR.TAG";
const CACHE_SIGNATURE: &[u8] = b"Signature: 8a477f597d28d172789f06886806bc55\n";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Client {
    Claude,
    Codex,
    Kimi,
    OpenCode,
    Antigravity,
}

impl Client {
    pub(super) const ALL: [Client; 5] = [
        Client::Claude,
        Client::Codex,
        Client::Kimi,
        Client::OpenCode,
        Client::Antigravity,
    ];

    pub(super) fn name(self) -> &'static str {
        match self {
            Client::Claude => "claude",
            Client::Codex => "codex",
            Client::Kimi => "kimi",
            Client::OpenCode => "opencode",
            Client::Antigravity => "antigravity",
        }
    }

    /// The client a subscription profile of this kind runs.
    pub(super) fn of_profile(kind: &str) -> Client {
        match kind {
            "claude" => Client::Claude,
            "plan" | "codex_api" => Client::Codex,
            "kimi" => Client::Kimi,
            "antigravity" => Client::Antigravity,
            _ => Client::OpenCode,
        }
    }

    /// The file a downloaded version is run by (Kimi: the script its node runs).
    pub(super) fn file(self) -> &'static str {
        match self {
            Client::Claude => "claude",
            Client::Codex => "codex",
            Client::Kimi => "main.mjs",
            Client::OpenCode => "opencode",
            Client::Antigravity => "antigravity",
        }
    }

    /// A program the client starts from its own file's folder, of the same release: no version of the client
    /// is used without it (Codex runs no command then).
    pub(super) fn helper(self) -> Option<&'static str> {
        (self == Client::Codex).then_some("codex-code-mode-host")
    }

    /// The variable the host may name another place by, and where the image holds it.
    fn place(self) -> (&'static str, &'static str) {
        match self {
            Client::Claude => ("HORNHOOF_CLAUDE_BIN", "/usr/local/bin/claude"),
            Client::Codex => ("HORNHOOF_CODEX_BIN", "/usr/local/bin/codex"),
            Client::Kimi => ("HORNHOOF_KIMI_JS", "/opt/hornhoof/kimi/main.mjs"),
            Client::OpenCode => ("HORNHOOF_OPENCODE_BIN", "/usr/local/bin/opencode"),
            Client::Antigravity => ("HORNHOOF_ANTIGRAVITY_BIN", "/usr/local/bin/antigravity"),
        }
    }

    /// Where the image holds it, unless the host names another place.
    pub(super) fn image(self) -> PathBuf {
        let (key, default) = self.place();
        named(key).unwrap_or_else(|| default.into())
    }

    /// The file its turns run: the one the host names, else the downloaded one, else the image's.
    pub(super) fn installed(self) -> PathBuf {
        let (key, default) = self.place();
        named(key)
            .or_else(|| downloaded(self))
            .unwrap_or_else(|| default.into())
    }
}

/// The place the host names by this variable.
fn named(key: &str) -> Option<PathBuf> {
    resources().env_path(key).ok().flatten()
}

/// The exact file of a client that this release was built with, and where its publisher keeps it.
#[derive(Clone, Debug)]
pub(super) struct ClientPin {
    pub version: String,
    pub url: String,
    pub archive_sha256: Vec<u8>,
    pub sha256: [u8; 32],
    pub bytes: u64,
    /// The file's name inside the archive.
    pub member: String,
}

pub(super) fn pin(client: Client) -> Option<ClientPin> {
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "amd64"
    };
    let key = match client {
        Client::Kimi => client.name().to_owned(),
        _ => format!("{}-{arch}", client.name()),
    };
    let list: serde_json::Value = serde_json::from_str(super::super::CLIENT_LIST).ok()?;
    let entry = &list[key];
    let text = |name: &str| entry[name].as_str().map(str::to_owned);
    let sum = |name: &str| -> Option<[u8; 32]> {
        let hex = entry[name].as_str().filter(|h| h.len() == 64)?;
        let mut sum = [0; 32];
        for (i, byte) in sum.iter_mut().enumerate() {
            *byte = u8::from_str_radix(hex.get(2 * i..2 * i + 2)?, 16).ok()?;
        }
        Some(sum)
    };
    Some(ClientPin {
        version: text("version")?,
        url: text("url")?,
        archive_sha256: sum("archive_sha256")?.to_vec(),
        sha256: sum("sha256")?,
        bytes: entry["bytes"].as_u64()?,
        member: text("member")?,
    })
}

/// `major.minor.patch`, the only form of a version taken or compared. A pre-release has none.
pub(super) fn triple(version: &str) -> Option<(u64, u64, u64)> {
    let mut parts = version.split('.').map(|p| {
        (!p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
            .then(|| p.parse().ok())
            .flatten()
    });
    let found = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(found)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub(super) struct Kept {
    pub version: String,
    pub sha256: [u8; 32],
    pub bytes: u64,
    /// The digest and length of [`Client::helper`]; a record of a download made without it has none.
    #[serde(default)]
    pub helper: Option<([u8; 32], u64)>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct Record {
    pub current: Option<Kept>,
    /// The version that failed its trial: not taken again.
    pub unfit: Option<String>,
    /// A version whose trial gave no answer, and how many times: the next run tries it again.
    pub unanswered: Option<(String, u8)>,
    pub available: Option<String>,
    pub error: Option<String>,
}

/// What a file was when it was read: device, inode, length and the times of its content and of its record. The
/// last one nobody can set back.
type Stamp = (u64, u64, u64, i64, i64, i64, i64);
/// The digest of a file and its length.
type Sum = ([u8; 32], u64);

/// The downloaded clients: `<client>/<version>/<file>` and a record beside each client's folder.
pub(super) struct Shelf {
    pub(super) dir: Dir,
    placed: Mutex<HashMap<Client, Kept>>,
    /// The digest of each file as last read. Held while one is read: starts that come together share it.
    sums: Mutex<HashMap<PathBuf, (Stamp, Sum)>>,
    #[cfg(test)]
    pub(super) reads: std::sync::atomic::AtomicUsize,
    busy: Mutex<HashSet<Client>>,
    images: Mutex<HashMap<Client, String>>,
    /// Held while a missing client is fetched: whoever else needs it waits here.
    pub(super) fetching: [tokio::sync::Mutex<()>; Client::ALL.len()],
    /// What a sign-in waits for: `None` while it is fetched, the code of a failure nobody has been told yet.
    pub(super) wanted: Mutex<HashMap<Client, Option<&'static str>>>,
}

/// Held while one client is downloaded.
pub(super) struct Downloading(Arc<Shelf>, Client);

impl Drop for Downloading {
    fn drop(&mut self) {
        if let Ok(mut busy) = self.0.busy.lock() {
            busy.remove(&self.1);
        }
    }
}

impl Shelf {
    pub(super) fn new(dir: Dir) -> Self {
        // Everything here can be fetched again: the mark keeps it out of the backup of the private volume.
        let _ = dir.write(CACHE_MARK, CACHE_SIGNATURE, 0o600);
        Self {
            dir,
            placed: Mutex::default(),
            sums: Mutex::default(),
            #[cfg(test)]
            reads: Default::default(),
            busy: Mutex::default(),
            images: Mutex::default(),
            fetching: Default::default(),
            wanted: Mutex::default(),
        }
    }

    pub(super) fn image_version(&self, client: Client) -> Option<String> {
        self.images.lock().ok()?.get(&client).cloned()
    }

    pub(super) fn keep_image_version(&self, client: Client, version: &str) {
        if let Ok(mut images) = self.images.lock() {
            images.insert(client, version.to_owned());
        }
    }

    /// An empty folder of the shelf for a program that is only asked about itself.
    pub(super) fn scratch(&self, name: &str) -> Option<PathBuf> {
        let rel = Path::new("scratch").join(name);
        self.clear(name);
        self.dir.create_dir_all(&rel, 0o700).ok()?;
        self.dir.join(rel).ok()
    }

    pub(super) fn clear(&self, name: &str) {
        let _ = self.dir.remove_dir_all(Path::new("scratch").join(name));
    }

    pub(super) fn record(&self, client: Client) -> Record {
        self.read(client).unwrap_or_default()
    }

    /// `None`: there is a record and it cannot be read now. Nothing is written or removed by it then.
    pub(super) fn read(&self, client: Client) -> Option<Record> {
        match self.dir.read(format!("{}.json", client.name())) {
            Ok(bytes) => serde_json::from_slice(&bytes).ok(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Record::default()),
            Err(_) => None,
        }
    }

    pub(super) fn save(&self, client: Client, record: &Record) -> Option<()> {
        let bytes = serde_json::to_vec(record).ok()?;
        let name = format!("{}.json", client.name());
        self.dir.write(name, &bytes, 0o600).ok()
    }

    pub(super) fn rel(client: Client, version: &str) -> PathBuf {
        Path::new(client.name()).join(version).join(client.file())
    }

    /// Whether the files of this version are still the ones that were checked when it was taken.
    pub(super) fn intact(&self, client: Client, kept: &Kept) -> bool {
        let file = Self::rel(client, &kept.version);
        let now = |path: &Path| self.digest_of(path);
        now(&file) == Some((kept.sha256, kept.bytes))
            && client.helper().is_none_or(|helper| {
                kept.helper.is_some() && now(&file.with_file_name(helper)) == kept.helper
            })
    }

    /// The digest of a file of the shelf; its content is read again only when the file is not what it was.
    fn digest_of(&self, rel: &Path) -> Option<Sum> {
        let file = self.dir.open_read(rel).ok()?;
        let at = file.metadata().ok()?;
        let stamp = (
            at.dev(),
            at.ino(),
            at.len(),
            at.mtime(),
            at.mtime_nsec(),
            at.ctime(),
            at.ctime_nsec(),
        );
        let mut sums = self.sums.lock().ok()?;
        if let Some((_, found)) = sums.get(rel).filter(|(was, _)| *was == stamp) {
            return Some(*found);
        }
        #[cfg(test)]
        self.reads
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let found = digest(file).ok()?;
        sums.insert(rel.to_owned(), (stamp, found));
        Some(found)
    }

    pub(super) fn place(&self, client: Client, kept: Option<Kept>) {
        if let Ok(mut placed) = self.placed.lock() {
            match kept {
                Some(kept) => placed.insert(client, kept),
                None => placed.remove(&client),
            };
        }
    }

    pub(super) fn placed(&self, client: Client) -> Option<Kept> {
        self.placed.lock().ok()?.get(&client).cloned()
    }

    pub(super) fn path(&self, client: Client) -> Option<PathBuf> {
        let kept = self.placed(client)?;
        self.dir.join(Self::rel(client, &kept.version)).ok()
    }

    /// The version a file of the shelf is, by the folder it lies in. `None`: not the shelf's file.
    pub(super) fn version_at(&self, file: &Path) -> Option<String> {
        let own = self.dir.join(".").ok()?;
        let mut parts = file.strip_prefix(own).ok()?.components();
        let version = parts.nth(1)?.as_os_str().to_str()?;
        triple(version).map(|_| version.to_owned())
    }

    /// At the server's start: the current version, when its file is intact and it is newer than the image's
    /// (`image`: that version, when it says one). No other version stays on the disk.
    pub(super) fn load(&self, client: Client, image: Option<&str>) {
        // A record that cannot be read removes nothing.
        let Some(record) = self.read(client) else {
            return;
        };
        let newer = |k: &Kept| triple(&k.version) > image.and_then(triple);
        let kept = record
            .current
            .filter(|k| newer(k) && self.intact(client, k));
        let version = kept.as_ref().map(|k| k.version.clone());
        self.keep_only(client, version.as_slice());
        self.place(client, kept);
    }

    /// Removes every downloaded version of the client but those named, as far as it can be removed.
    pub(super) fn keep_only(&self, client: Client, versions: &[String]) {
        for entry in self.dir.list(client.name()).unwrap_or_default() {
            if !versions.iter().any(|v| entry.name.to_str() == Some(v)) {
                let _ = self
                    .dir
                    .remove_dir_all(Path::new(client.name()).join(&entry.name));
            }
        }
    }

    /// Where the image has none, the pinned version is the oldest that will do: an older download is fetched anew.
    pub(super) fn drop_older(&self, client: Client, pinned: &str) {
        if self
            .placed(client)
            .is_some_and(|kept| triple(&kept.version) < triple(pinned))
        {
            self.place(client, None);
        }
    }

    pub(super) fn busy(&self, client: Client) -> bool {
        self.busy.lock().is_ok_and(|busy| busy.contains(&client))
    }

    pub(super) fn start(self: &Arc<Self>, client: Client) -> Option<Downloading> {
        let mine = self.busy.lock().ok()?.insert(client);
        mine.then(|| Downloading(self.clone(), client))
    }

    /// Before a new line: `false` when `path` is a downloaded client's file and is no longer what was
    /// checked. It is then no longer given out; the next line takes the image's.
    pub(super) fn usable(&self, path: &Path) -> bool {
        let Some(client) = Client::ALL
            .into_iter()
            .find(|c| self.path(*c).as_deref() == Some(path))
        else {
            return self
                .dir
                .join(".")
                .map_or(true, |own| !path.starts_with(own));
        };
        let Some(kept) = self.placed(client) else {
            return false;
        };
        if self.intact(client, &kept) {
            return true;
        }
        self.place(client, None);
        false
    }
}

pub(super) fn digest(mut file: impl Read) -> std::io::Result<([u8; 32], u64)> {
    let (mut hash, mut bytes, mut buffer) = (Sha256::new(), 0, vec![0; 1 << 16]);
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            return Ok((hash.finalize().into(), bytes));
        }
        hash.update(&buffer[..read]);
        bytes += read as u64;
    }
}

static SHELF: LazyLock<Option<Arc<Shelf>>> =
    LazyLock::new(|| Some(Arc::new(Shelf::new(resources().dir("clients").ok()?))));

pub(super) fn shelf() -> Option<Arc<Shelf>> {
    SHELF.clone()
}

/// The downloaded version's file, when one is in use. A resolver asks it after the host's own variable and
/// before the image's place.
pub(super) fn downloaded(client: Client) -> Option<PathBuf> {
    shelf()?.path(client)
}

/// See [`Shelf::usable`].
pub(super) async fn usable(path: PathBuf) -> bool {
    let Some(shelf) = shelf() else {
        return true;
    };
    tokio::task::spawn_blocking(move || shelf.usable(&path))
        .await
        .unwrap_or(false)
}
