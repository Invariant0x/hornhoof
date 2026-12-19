//! Private storage for the OpenCode runtime.
//! Directories are owner-only (0700) with no symlinks; profiles and checkpoints
//! are sealed with HKDF-SHA256 + AES-256-GCM bound to their scope AAD.
//! Nothing here removes user directories, only regular files written by this module.
use super::super::profiles::Target;
use super::endpoint::{Endpoint, Kind, Protocol, normalize};
use super::filters::{ARCHIVE, Secret, agent_id, runtime_profile_id, wipe};
use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, Payload},
};
use rand_core::{OsRng, RngCore};
use ring::hkdf;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, DirBuilder, File, OpenOptions},
    io::{self, ErrorKind, Read, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::{Component, Path, PathBuf},
};

const FILE: &str = "model-connection.sealed";
const MAX_PROFILE: u64 = 4 << 20;
const MAGIC: &[u8; 4] = b"HHR1";
const OVERHEAD: usize = MAGIC.len() + 12 + 16;

fn bad() -> io::Error {
    io::Error::other("private storage unavailable")
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn digest(b: &[u8]) -> String {
    hex(&Sha256::digest(b))
}

fn ensure_root(root: &Path) -> io::Result<()> {
    if !root.is_absolute()
        || root.parent().is_none()
        || root
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
    {
        return Err(bad());
    }
    match fs::symlink_metadata(root) {
        Ok(m) if m.is_dir() => Ok(()),
        Ok(_) => Err(bad()),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            match DirBuilder::new().mode(0o700).create(root) {
                Ok(()) => {}
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                Err(_) => return Err(bad()),
            }
            if fs::symlink_metadata(root)?.is_dir() {
                Ok(())
            } else {
                Err(bad())
            }
        }
        Err(_) => Err(bad()),
    }
}

/// Every part below a trusted root is owner-owned, mode 0700, and not a symlink.
pub(super) fn private_dir(root: &Path, create: bool, parts: &[&str]) -> io::Result<PathBuf> {
    if !root.is_absolute()
        || root.parent().is_none()
        || root
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
    {
        return Err(bad());
    }
    let root_meta = fs::symlink_metadata(root)?;
    if !root_meta.is_dir() {
        return Err(bad());
    }
    let owner_uid = root_meta.uid();
    let mut path = root.to_path_buf();
    for part in parts {
        if part.is_empty() || *part == "." || *part == ".." || part.contains(['/', '\0']) {
            return Err(bad());
        }
        path.push(part);
        let mut st = fs::symlink_metadata(&path);
        if create && matches!(&st, Err(e) if e.kind() == ErrorKind::NotFound) {
            match DirBuilder::new().mode(0o700).create(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                Err(_) => return Err(bad()),
            }
            st = fs::symlink_metadata(&path);
        }
        let st = st?;
        if !st.is_dir() || st.mode() & 0o777 != 0o700 || st.uid() != owner_uid {
            return Err(bad());
        }
    }
    Ok(path)
}

fn private_read(p: &Path, limit: u64, owner_uid: u32) -> io::Result<Vec<u8>> {
    let info = fs::symlink_metadata(p)?;
    if !info.is_file() || info.mode() & 0o077 != 0 || info.uid() != owner_uid || info.len() > limit
    {
        return Err(bad());
    }
    let f = File::open(p)?;
    let cur = f.metadata()?;
    if cur.dev() != info.dev() || cur.ino() != info.ino() || cur.uid() != owner_uid {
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

fn private_write(p: &Path, d: &[u8]) -> io::Result<()> {
    let dir = p.parent().ok_or_else(bad)?;
    let mut r = [0u8; 8];
    OsRng.fill_bytes(&mut r);
    let tmp = dir.join(format!(".hh-write-{}", hex(&r)));
    let res = (|| {
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        f.write_all(d)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, p)
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    res.map_err(|_| bad())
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

/// Layout: 4-byte magic ("HHR1"), 12-byte OsRng nonce, ciphertext with tag. AAD is the scope name.
fn seal(key: &[u8; 32], aad: &[u8], data: &[u8]) -> io::Result<Vec<u8>> {
    let c = Aes256Gcm::new_from_slice(key).map_err(|_| bad())?;
    let mut n = [0u8; 12];
    OsRng.fill_bytes(&mut n);
    let ct = c
        .encrypt(Nonce::from_slice(&n), Payload { msg: data, aad })
        .map_err(|_| bad())?;
    let mut out = Vec::with_capacity(MAGIC.len() + n.len() + ct.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&n);
    out.extend_from_slice(&ct);
    Ok(out)
}

fn open(key: &[u8; 32], aad: &[u8], sealed: &[u8]) -> io::Result<Vec<u8>> {
    if sealed.len() < MAGIC.len() || &sealed[..MAGIC.len()] != MAGIC {
        // Incompatible legacy sealed envelope (e.g., pre-Rust format): require re-configuration.
        return Err(io::Error::new(ErrorKind::NotFound, "legacy sealed format"));
    }
    if sealed.len() < OVERHEAD {
        return Err(bad());
    }
    let c = Aes256Gcm::new_from_slice(key).map_err(|_| bad())?;
    c.decrypt(
        Nonce::from_slice(&sealed[MAGIC.len()..MAGIC.len() + 12]),
        Payload {
            msg: &sealed[MAGIC.len() + 12..],
            aad,
        },
    )
    .map_err(|_| bad())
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

pub(super) struct Store {
    root: PathBuf,
    legacy: Option<PathBuf>,
    owner_uid: u32,
    master: [u8; 32],
}

impl Drop for Store {
    fn drop(&mut self) {
        wipe(&mut self.master);
    }
}

impl Store {
    pub(super) fn open(root: &Path, legacy: &Path) -> io::Result<Self> {
        ensure_root(root)?;
        let dir = private_dir(root, true, &["agent-runtime"])?;
        let owner_uid = fs::symlink_metadata(&dir)?.uid();
        let path = dir.join("machine.key");
        let mut master = [0u8; 32];
        match private_read(&path, 32, owner_uid) {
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
                let mut r = [0u8; 8];
                OsRng.fill_bytes(&mut r);
                let tmp = dir.join(format!(".hh-key-{}", hex(&r)));
                let write_res = (|| -> io::Result<()> {
                    let mut f = OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .mode(0o600)
                        .open(&tmp)?;
                    f.write_all(&master)?;
                    f.sync_all()?;
                    drop(f);
                    fs::hard_link(&tmp, &path)
                })();
                let _ = fs::remove_file(&tmp);
                match write_res {
                    Ok(()) => {}
                    Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                        wipe(&mut master);
                        let mut k = private_read(&path, 32, owner_uid)?;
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
            root: root.to_path_buf(),
            legacy: legacy.is_absolute().then(|| legacy.to_path_buf()),
            owner_uid,
            master,
        })
    }

    pub(super) fn work_dir(&self) -> io::Result<PathBuf> {
        private_dir(&self.root, true, &["agent-runtime", "run"])
    }

    /// The profile directory must be exactly the one derived from the id and kind.
    /// Only an "api" profile may use the old installation home instead.
    pub(super) fn location(&self, t: &Target, agent: &str) -> Option<Location> {
        if !runtime_profile_id(&t.id) || !agent_id(agent) {
            return None;
        }
        let (kind, base) = match t.kind.as_str() {
            "api" => (Kind::Api, "custom_api"),
            "glm" => (Kind::Glm, "glm"),
            "custom_api" => (Kind::CustomApi, "custom_api"),
            "local_model" => (Kind::LocalModel, "local_model"),
            _ => return None,
        };
        let home = self.root.join("provider").join(&t.kind).join(&t.id);
        let mut legacy = false;
        if t.home != home {
            let old = self
                .legacy
                .as_ref()?
                .join("provider")
                .join("profiles")
                .join(&t.id);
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

    pub(super) fn ensure_profile_dir(&self, l: &Location) -> io::Result<PathBuf> {
        self.dir(l, true)
    }

    fn dir(&self, l: &Location, create: bool) -> io::Result<PathBuf> {
        private_dir(&self.root, create, &["provider", &l.kind_dir, &l.profile])
    }

    pub(super) fn save(&self, l: &Location, e: &Endpoint) -> io::Result<()> {
        let dir = self.dir(l, true)?;
        let mut key = scoped(&self.master, &l.name)?;
        let mut data = serde_json::to_vec(e).map_err(|_| bad())?;
        let sealed = seal(&key, l.name.as_bytes(), &data);
        wipe(&mut key);
        wipe(&mut data);
        private_write(&dir.join(FILE), &sealed?)
    }

    pub(super) fn read(&self, l: &Location, migrate: bool) -> io::Result<Endpoint> {
        let sealed = self
            .dir(l, false)
            .and_then(|d| private_read(&d.join(FILE), MAX_PROFILE, self.owner_uid));
        let (mut e, imported) = match sealed {
            Ok(data) => (self.unseal(l, &data)?, false),
            Err(x) if x.kind() == ErrorKind::NotFound && l.legacy => (self.legacy_key(l)?, true),
            Err(x) => return Err(x),
        };
        normalize(l.kind, &mut e).map_err(|_| bad())?;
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

    fn revoked(&self, l: &Location) -> PathBuf {
        self.root
            .join("agent-runtime")
            .join(format!("{}.revoked", l.name))
    }

    /// Only auth.json of this installation's own profile. No home directories,
    /// no OAuth sessions, no other provider. A revoked profile is absent.
    fn legacy_key(&self, l: &Location) -> io::Result<Endpoint> {
        match fs::symlink_metadata(self.revoked(l)) {
            Ok(_) => return Err(ErrorKind::NotFound.into()),
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(_) => return Err(bad()),
        }
        let legacy = self.legacy.as_deref().ok_or_else(bad)?;
        let dir = private_dir(legacy, false, &["provider", "profiles", &l.profile])?;
        let mut old = private_read(&dir.join("auth.json"), 64 << 10, self.owner_uid)?;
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
        })
    }

    /// Atomically revokes legacy profiles and removes sealed profile + archives.
    /// Directories outside agent-runtime and legacy auth.json are not touched.
    pub(super) fn forget(&self, l: &Location) -> io::Result<()> {
        if l.legacy {
            let dir = private_dir(&self.root, true, &["agent-runtime"])?;
            private_write(&dir.join(format!("{}.revoked", l.name)), &[])?;
        }
        match self.dir(l, false) {
            Ok(d) => match fs::remove_file(d.join(FILE)) {
                Ok(()) => {}
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Err(_) => return Err(bad()),
            },
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(_) => return Err(bad()),
        }
        let dir = match private_dir(&self.root, false, &["agent-runtime", "archives", &l.name]) {
            Ok(d) => d,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            Err(_) => return Err(bad()),
        };
        for entry in fs::read_dir(&dir).map_err(|_| bad())? {
            let path = entry.map_err(|_| bad())?.path();
            if fs::symlink_metadata(&path).map_err(|_| bad())?.is_file() {
                fs::remove_file(&path).map_err(|_| bad())?;
            }
        }
        let _ = fs::remove_dir(&dir);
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
        let dir = private_dir(&self.root, true, &["agent-runtime", "archives", &l.name])?;
        let scope = format!("session/{}/{}/{}/{}", l.name, agent, e.revision, e.model);
        let id = digest(scope.as_bytes());
        Ok(Checkpoints {
            path: dir.join(format!("{id}.sealed")),
            key: scoped(&self.master, &scope)?,
            owner_uid: self.owner_uid,
            id,
        })
    }
}

pub(super) struct Checkpoints {
    id: String,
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
        let data = private_read(&self.path, ARCHIVE as u64, self.owner_uid)?;
        open(&self.key, self.id.as_bytes(), &data)
    }

    pub(super) fn write(&self, d: &[u8]) -> io::Result<()> {
        if d.len() + OVERHEAD > ARCHIVE {
            return Err(bad());
        }
        private_write(&self.path, &seal(&self.key, self.id.as_bytes(), d)?)
    }
}
