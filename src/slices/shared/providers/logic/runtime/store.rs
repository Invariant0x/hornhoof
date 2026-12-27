//! Private storage for the OpenCode runtime.
//! Directories are owner-only (0700) with no symlinks; profiles and checkpoints
//! are sealed with HKDF-SHA256 + AES-256-GCM bound to their scope AAD.
//! Nothing here removes user directories, only regular files written by this module.
use super::super::profiles::Target;
use super::Dir;
use super::endpoint::{Endpoint, HostMode, Kind, Protocol, host_mode, normalize_for};
use super::filters::{ARCHIVE, Secret, agent_id, runtime_profile_id, wipe};
use rand_core::{OsRng, RngCore};
use ring::hkdf;
use serde::Deserialize;
use sha2::{Digest, Sha256};
#[cfg(test)]
use std::path::{Path, PathBuf};
use std::{
    io::{self, ErrorKind, Read},
    os::unix::fs::MetadataExt,
};

const FILE: &str = "model-connection.sealed";
const KEY: &str = "machine.key";
const MAX_PROFILE: u64 = 4 << 20;
const MAGIC: &[u8; 4] = b"HHR1";
const OVERHEAD: usize = MAGIC.len() + 12 + 16;

fn bad() -> io::Error {
    io::Error::other("private storage unavailable")
}

pub(in super::super) fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn digest(b: &[u8]) -> String {
    hex(&Sha256::digest(b))
}

/// A folder of the store: a real folder (the platform never follows a link), mode 0700, of `owner_uid`.
fn owned(dir: &Dir, owner_uid: u32) -> io::Result<()> {
    let st = dir.stat("")?;
    if !st.is_dir() || st.mode & 0o777 != 0o700 || st.uid != owner_uid {
        return Err(bad());
    }
    Ok(())
}

/// Every part below a granted folder is owner-owned, mode 0700, and a real folder, never a link.
fn private_dir(base: &Dir, create: bool, parts: &[&str], owner_uid: u32) -> io::Result<Dir> {
    let mut dir = base.try_clone()?;
    for part in parts {
        if part.is_empty() || *part == "." || *part == ".." || part.contains(['/', '\0']) {
            return Err(bad());
        }
        let mut st = dir.stat(part);
        if create && matches!(&st, Err(e) if e.kind() == ErrorKind::NotFound) {
            dir.create_dir_all(part, 0o700).map_err(|_| bad())?;
            st = dir.stat(part);
        }
        let st = st?;
        if !st.is_dir() || st.mode & 0o777 != 0o700 || st.uid != owner_uid {
            return Err(bad());
        }
        dir = dir.sub(part)?;
    }
    Ok(dir)
}

/// A regular file of the owner that no one else may read, at most `limit` bytes. The name is checked
/// without following a link, and the opened file again, so a swap in between is refused.
fn private_read(dir: &Dir, name: &str, limit: u64, owner_uid: u32) -> io::Result<Vec<u8>> {
    let info = dir.stat(name)?;
    if !info.is_file() || info.mode & 0o077 != 0 || info.uid != owner_uid || info.len > limit {
        return Err(bad());
    }
    let f = dir.open_read(name)?;
    let cur = f.metadata()?;
    if !cur.is_file() || cur.mode() & 0o077 != 0 || cur.uid() != owner_uid || cur.len() > limit {
        return Err(bad());
    }
    let mut v = Vec::new();
    f.take(limit + 1).read_to_end(&mut v)?;
    if v.len() as u64 > limit {
        wipe(&mut v);
        return Err(bad());
    }
    Ok(v)
}

/// Written whole or not at all (a temporary file, fsync, rename), mode 0600; a link at the name is refused.
fn private_write(dir: &Dir, name: &str, d: &[u8]) -> io::Result<()> {
    dir.write(name, d, 0o600).map_err(|_| bad())
}

struct Len32;
impl hkdf::KeyType for Len32 {
    fn len(&self) -> usize {
        32
    }
}

/// HKDF-SHA256 from the machine key, bound to one scope.
fn scoped(master: &[u8; 32], scope: &str) -> io::Result<[u8; 32]> {
    let mut k = [0u8; 32];
    hkdf::Salt::new(hkdf::HKDF_SHA256, b"hornhoof-runtime-v1")
        .extract(master)
        .expand(&[scope.as_bytes()], Len32)
        .and_then(|o| o.fill(&mut k))
        .map_err(|_| bad())?;
    Ok(k)
}

/// Layout: 4-byte magic ("HHR1"), then the platform's sealed bytes. AAD is the scope name.
fn seal(key: &[u8; 32], aad: &[u8], data: &[u8]) -> io::Result<Vec<u8>> {
    let mut out = MAGIC.to_vec();
    out.extend(app_platform::storage::seal::seal(key, aad, data).ok_or_else(bad)?);
    Ok(out)
}

fn open(key: &[u8; 32], aad: &[u8], sealed: &[u8]) -> io::Result<Vec<u8>> {
    if sealed.len() < MAGIC.len() || &sealed[..MAGIC.len()] != MAGIC {
        // Incompatible legacy sealed envelope (e.g., pre-Rust format): require re-configuration.
        return Err(io::Error::new(ErrorKind::NotFound, "legacy sealed format"));
    }
    app_platform::storage::seal::open(key, aad, &sealed[MAGIC.len()..]).ok_or_else(bad)
}

pub(super) struct Location {
    pub(super) name: String,
    pub(super) kind: Kind,
    pub(super) legacy: bool,
    kind_dir: String,
    profile: String,
}

impl Location {
    /// The profile ID, as the crew record and the target name it (not the storage name `name`).
    pub(super) fn profile(&self) -> &str {
        &self.profile
    }
}

/// The store's granted folders: `runtime` (agent-runtime: machine key, run, archives, revocations),
/// `private` (provider: sealed profiles) and `legacy` (data/provider: the old installation's profiles).
pub(super) struct Roots {
    pub(super) runtime: Dir,
    pub(super) private: Dir,
    pub(super) legacy: Option<Dir>,
}

impl Roots {
    /// The layout of the granted folders below one folder: `private/agent-runtime`, `private/provider` and
    /// `data/provider` (a test's, and a fleet machine's session's).
    pub(super) fn under(base: &Dir) -> io::Result<Self> {
        Ok(Self {
            runtime: base.sub_create("private/agent-runtime", 0o700)?,
            private: base.sub_create("private/provider", 0o700)?,
            legacy: Some(base.sub_create("data/provider", 0o700)?),
        })
    }
}

pub(super) struct Store {
    runtime: Dir,
    private: Dir,
    legacy: Option<Dir>,
    owner_uid: u32,
    master: [u8; 32],
    /// How the addresses it reads are taken: the process's own ([`host_mode`]), or a native host's for a fleet
    /// machine's session, whose point is in this very process.
    mode: HostMode,
}

impl Drop for Store {
    fn drop(&mut self) {
        wipe(&mut self.master);
    }
}

impl Store {
    pub(super) fn open(roots: Roots) -> io::Result<Self> {
        Self::open_with(roots, host_mode())
    }

    pub(super) fn open_with(roots: Roots, mode: HostMode) -> io::Result<Self> {
        let Roots {
            runtime,
            private,
            legacy,
        } = roots;
        let root = runtime.stat("")?;
        if !root.is_dir() || root.mode & 0o777 != 0o700 {
            return Err(bad());
        }
        let owner_uid = root.uid;
        let mut master = [0u8; 32];
        match private_read(&runtime, KEY, 32, owner_uid) {
            Ok(mut k) if k.len() == 32 => {
                master.copy_from_slice(&k);
                wipe(&mut k);
            }
            Ok(mut k) => {
                wipe(&mut k);
                return Err(bad());
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {
                OsRng.fill_bytes(&mut master);
                // Whole or not at all, and only where nothing stands: a second server that won the race keeps its key.
                match runtime.write_new(KEY, &master, 0o600) {
                    Ok(()) => {}
                    Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                        wipe(&mut master);
                        let mut k = private_read(&runtime, KEY, 32, owner_uid)?;
                        if k.len() != 32 {
                            wipe(&mut k);
                            return Err(bad());
                        }
                        master.copy_from_slice(&k);
                        wipe(&mut k);
                    }
                    Err(_) => {
                        wipe(&mut master);
                        return Err(bad());
                    }
                }
            }
            Err(e) => return Err(e),
        }
        Ok(Store {
            runtime,
            private,
            legacy,
            owner_uid,
            master,
            mode,
        })
    }

    pub(super) fn work_dir(&self) -> io::Result<Dir> {
        private_dir(&self.runtime, true, &["run"], self.owner_uid)
    }

    /// The profile directory must be exactly the one derived from the id and kind.
    /// Only an "api" profile may use the old installation home instead.
    pub(super) fn location(&self, t: &Target, agent: &str) -> Option<Location> {
        if !runtime_profile_id(&t.id) || !agent_id(agent) {
            return None;
        }
        let (kind, base) = match t.kind.as_str() {
            "api" => (Kind::Api, "custom_api"),
            "codex_api" => (Kind::Api, "codex_api"),
            "glm" => (Kind::Glm, "glm"),
            "custom_api" => (Kind::CustomApi, "custom_api"),
            "local_model" => (Kind::LocalModel, "local_model"),
            _ => return None,
        };
        let home = self.private.path().join(&t.kind).join(&t.id);
        let mut legacy = false;
        if t.home != home {
            let old = self.legacy.as_ref()?.path().join("profiles").join(&t.id);
            if t.kind != "api" || t.home != old {
                return None;
            }
            legacy = true;
        }
        let tag = digest(format!("{}/{}", t.kind, t.id).as_bytes());
        Some(Location {
            name: format!("{base}.{}", &tag[..24]),
            kind,
            legacy,
            kind_dir: t.kind.clone(),
            profile: t.id.clone(),
        })
    }

    pub(super) fn ensure_profile_dir(&self, l: &Location) -> io::Result<Dir> {
        self.dir(l, true)
    }

    fn dir(&self, l: &Location, create: bool) -> io::Result<Dir> {
        owned(&self.private, self.owner_uid)?;
        private_dir(
            &self.private,
            create,
            &[&l.kind_dir, &l.profile],
            self.owner_uid,
        )
    }

    pub(super) fn save(&self, l: &Location, e: &Endpoint) -> io::Result<()> {
        let dir = self.dir(l, true)?;
        let mut key = scoped(&self.master, &l.name)?;
        let mut data = serde_json::to_vec(e).map_err(|_| bad())?;
        let sealed = seal(&key, l.name.as_bytes(), &data);
        wipe(&mut key);
        wipe(&mut data);
        private_write(&dir, FILE, &sealed?)
    }

    pub(super) fn read(&self, l: &Location, migrate: bool) -> io::Result<Endpoint> {
        let sealed = self
            .dir(l, false)
            .and_then(|d| private_read(&d, FILE, MAX_PROFILE, self.owner_uid));
        let (mut e, imported) = match sealed {
            Ok(data) => (self.unseal(l, &data)?, false),
            Err(x) if x.kind() == ErrorKind::NotFound && l.legacy => (self.legacy_key(l)?, true),
            Err(x) => return Err(x),
        };
        normalize_for(l.kind, &mut e, self.mode).map_err(|_| bad())?;
        if migrate && imported {
            self.save(l, &e)?;
            return self.read(l, false);
        }
        Ok(e)
    }

    fn unseal(&self, l: &Location, data: &[u8]) -> io::Result<Endpoint> {
        let mut key = scoped(&self.master, &l.name)?;
        let plain = open(&key, l.name.as_bytes(), data);
        wipe(&mut key);
        let mut plain = plain?;
        let parsed = serde_json::from_slice::<Endpoint>(&plain);
        wipe(&mut plain);
        let mut e = parsed.map_err(|_| bad())?;
        e.revision = digest(data);
        Ok(e)
    }

    fn revoked(l: &Location) -> String {
        format!("{}.revoked", l.name)
    }

    /// Only auth.json of this installation's own profile. No home directories,
    /// no OAuth sessions, no other provider. A revoked profile is absent.
    fn legacy_key(&self, l: &Location) -> io::Result<Endpoint> {
        match self.runtime.stat(Self::revoked(l)) {
            Ok(_) => return Err(ErrorKind::NotFound.into()),
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(_) => return Err(bad()),
        }
        let legacy = self.legacy.as_ref().ok_or_else(bad)?;
        owned(legacy, self.owner_uid)?;
        let dir = private_dir(legacy, false, &["profiles", &l.profile], self.owner_uid)?;
        let mut old = private_read(&dir, "auth.json", 64 << 10, self.owner_uid)?;
        #[derive(Deserialize)]
        struct Login {
            #[serde(rename = "OPENAI_API_KEY")]
            key: String,
        }
        let parsed = serde_json::from_slice::<Login>(&old);
        let revision = digest(&old);
        wipe(&mut old);
        let key = parsed.map_err(|_| bad())?.key;
        if key.is_empty() {
            return Err(bad());
        }
        Ok(Endpoint {
            model: String::new(),
            protocol: Protocol::OpenAi,
            base_url: String::new(),
            key: Secret::new(key),
            revision,
            served: String::new(),
        })
    }

    /// Atomically revokes legacy profiles and removes sealed profile + archives.
    /// Directories outside agent-runtime and legacy auth.json are not touched.
    pub(super) fn forget(&self, l: &Location) -> io::Result<()> {
        if l.legacy {
            private_write(&self.runtime, &Self::revoked(l), &[])?;
        }
        match self.dir(l, false) {
            Ok(d) => match d.remove_file(FILE) {
                Ok(()) => {}
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Err(_) => return Err(bad()),
            },
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(_) => return Err(bad()),
        }
        let dir = match private_dir(&self.runtime, false, &["archives", &l.name], self.owner_uid) {
            Ok(d) => d,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            Err(_) => return Err(bad()),
        };
        for entry in dir.list("").map_err(|_| bad())? {
            if dir.stat(&entry.name).map_err(|_| bad())?.is_file() {
                dir.remove_file(&entry.name).map_err(|_| bad())?;
            }
        }
        let _ = self
            .runtime
            .sub("archives")
            .and_then(|archives| archives.remove_dir(&l.name));
        Ok(())
    }

    /// One checkpoint per installation profile, employee, revision and model.
    pub(super) fn archive(
        &self,
        l: &Location,
        agent: &str,
        e: &Endpoint,
    ) -> io::Result<Checkpoints> {
        if !agent_id(agent) {
            return Err(bad());
        }
        let dir = private_dir(&self.runtime, true, &["archives", &l.name], self.owner_uid)?;
        let mut scope = format!("session/{}/{}/{}/{}", l.name, agent, e.revision, e.model);
        let reset = app_core::exclusion::memory_reset_at(agent);
        if reset > 0 {
            scope.push_str(&format!("/reset/{reset}"));
        }
        let id = digest(scope.as_bytes());
        let file = format!("{id}.sealed");
        Ok(Checkpoints {
            #[cfg(test)]
            path: dir.join(&file)?,
            dir,
            file,
            key: scoped(&self.master, &scope)?,
            owner_uid: self.owner_uid,
            id,
        })
    }
}

pub(super) struct Checkpoints {
    id: String,
    dir: Dir,
    file: String,
    #[cfg(test)]
    path: PathBuf,
    owner_uid: u32,
    key: [u8; 32],
}

impl Drop for Checkpoints {
    fn drop(&mut self) {
        wipe(&mut self.key);
    }
}

impl Checkpoints {
    pub(super) fn id(&self) -> &str {
        &self.id
    }

    #[cfg(test)]
    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn read(&self) -> io::Result<Vec<u8>> {
        let data = private_read(&self.dir, &self.file, ARCHIVE as u64, self.owner_uid)?;
        open(&self.key, self.id.as_bytes(), &data)
    }

    pub(super) fn write(&self, d: &[u8]) -> io::Result<()> {
        if d.len() + OVERHEAD > ARCHIVE {
            return Err(bad());
        }
        private_write(
            &self.dir,
            &self.file,
            &seal(&self.key, self.id.as_bytes(), d)?,
        )
    }
}

#[cfg(test)]
#[path = "../../tests/sealed_tests.rs"]
mod sealed_tests;
