//! A folder opened for a slice: every name is relative, every step is opened from the folder above it with
//! `O_NOFOLLOW`, so a link, `..` or an absolute name never gets out. Reads and looking are here, changes in `edit`.

use super::{denied, errno, steps};
use rustix::fs::{self as sys, AtFlags, FileType, Mode, OFlags, RawMode};
use std::{
    ffi::{OsStr, OsString},
    fs::File,
    io::{self, Read},
    os::{
        fd::{AsFd, BorrowedFd, OwnedFd},
        unix::ffi::OsStrExt,
    },
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

mod edit;
mod lent;
mod lock;
pub(crate) use edit::{STALE_TEMP_AGE, remove_left};
pub use lent::{FolderId, Lent};
pub use lock::Lock;

/// What a name is, without following a link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Dir,
    Symlink,
    Socket,
    Other,
}

impl Kind {
    fn of(mode: RawMode) -> Self {
        match FileType::from_raw_mode(mode) {
            FileType::RegularFile => Self::File,
            FileType::Directory => Self::Dir,
            FileType::Symlink => Self::Symlink,
            FileType::Socket => Self::Socket,
            _ => Self::Other,
        }
    }
}

/// `lstat` of a name: nothing here was reached through a link.
#[derive(Clone, Copy, Debug)]
pub struct Stat {
    pub kind: Kind,
    pub len: u64,
    /// Permission and special mode bits only (`0o7777`).
    pub mode: u32,
    pub uid: u32,
    pub modified: Option<SystemTime>,
}

// The native mode is a u16 on Darwin and a u32 on Linux.
fn permission_bits(mode: impl Into<u32>) -> u32 {
    mode.into() & 0o7777
}

impl Stat {
    fn of(st: &sys::Stat) -> Self {
        // The whole time of the system, nanoseconds too; a time before 1970 is none.
        let nanos = u32::try_from(st.st_mtime_nsec).unwrap_or(0);
        let modified = u64::try_from(st.st_mtime)
            .ok()
            .map(|seconds| UNIX_EPOCH + std::time::Duration::new(seconds, nanos));
        Self {
            kind: Kind::of(st.st_mode as RawMode),
            len: u64::try_from(st.st_size).unwrap_or(0),
            mode: permission_bits(st.st_mode),
            uid: st.st_uid,
            modified,
        }
    }
    pub fn is_file(&self) -> bool {
        self.kind == Kind::File
    }
    pub fn is_dir(&self) -> bool {
        self.kind == Kind::Dir
    }
    pub fn is_symlink(&self) -> bool {
        self.kind == Kind::Symlink
    }
}

/// One name in a listing.
#[derive(Clone, Debug)]
pub struct Entry {
    pub name: OsString,
    pub kind: Kind,
}

/// A folder the holder may use and nothing above it. Names are relative; every step is opened from the folder
/// above without following a link, so the folder cannot be left through `..`, an absolute name or a link.
#[derive(Debug)]
pub struct Dir {
    pub(super) fd: OwnedFd,
    pub(super) path: PathBuf,
    pub(super) write: bool,
    /// When not empty, the only first-level names of this folder the holder may reach.
    pub(super) only: &'static [&'static str],
}

pub(super) const DIR: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);

pub(super) fn mode_of(bits: u32) -> Mode {
    Mode::from_raw_mode(bits as RawMode)
}

impl Dir {
    /// The platform opens a root by its trusted path (the path itself may pass through links, e.g. `/tmp`).
    /// The path is made canonical first, so `path()` and `join()` are the real names (on a Mac `/var` is
    /// `/private/var`): a program that trusts a folder by its real path asks again for nothing.
    pub(crate) fn open_root(
        path: &Path,
        write: bool,
        only: &'static [&'static str],
    ) -> io::Result<Self> {
        let path = &std::fs::canonicalize(path)?;
        let fd = sys::open(
            path,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(errno)?;
        Ok(Self {
            fd,
            path: path.to_owned(),
            write,
            only,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn is_writable(&self) -> bool {
        self.write
    }

    /// Physical space available on this folder's volume. A renamed path cannot redirect the query.
    /// This does not reserve storage or change the project's logical quota.
    pub fn available_bytes(&self) -> io::Result<u64> {
        let stats = sys::fstatvfs(&self.fd).map_err(errno)?;
        Ok(crate::storage::volume_available(&stats))
    }

    /// The absolute name of `rel` inside this folder, for handing to a child process. Checked like every name.
    pub fn join(&self, rel: impl AsRef<Path>) -> io::Result<PathBuf> {
        let mut out = self.path.clone();
        out.extend(self.steps(rel.as_ref())?);
        Ok(out)
    }

    pub fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            fd: self.fd.try_clone()?,
            path: self.path.clone(),
            write: self.write,
            only: self.only,
        })
    }

    /// The steps of `rel`, the first one checked against the names this folder is limited to. When the folder
    /// is limited, an empty name (or `.`) is not a name it was granted: it would be the whole root.
    fn steps<'a>(&self, rel: &'a Path) -> io::Result<Vec<&'a OsStr>> {
        let parts = self.steps_or_root(rel)?;
        if parts.is_empty() && !self.only.is_empty() {
            return Err(denied("the whole folder is not granted to the slice"));
        }
        Ok(parts)
    }

    /// Like [`Dir::steps`], but the folder itself may be named: for what only looks (`stat`, `list`).
    fn steps_or_root<'a>(&self, rel: &'a Path) -> io::Result<Vec<&'a OsStr>> {
        let parts = steps(rel)?;
        match parts.first() {
            Some(first)
                if !self.only.is_empty() && !self.only.iter().any(|n| OsStr::new(n) == *first) =>
            {
                Err(denied("this name is not granted to the slice"))
            }
            _ => Ok(parts),
        }
    }

    fn may_write(&self) -> io::Result<()> {
        if self.write {
            Ok(())
        } else {
            Err(denied("this folder is read-only for the holder"))
        }
    }

    fn open_step(parent: BorrowedFd<'_>, name: &OsStr) -> io::Result<OwnedFd> {
        sys::openat(parent, name, DIR, Mode::empty()).map_err(errno)
    }

    /// The folder above the last step of `rel`, and that step. With `create`, missing folders are made.
    fn parent_of<'a>(
        &self,
        rel: &'a Path,
        create: Option<u32>,
    ) -> io::Result<(OwnedFd, &'a OsStr)> {
        let steps = self.steps(rel)?;
        let Some((last, above)) = steps.split_last() else {
            return Err(denied("the name is the folder itself"));
        };
        let mut fd = self.fd.try_clone()?;
        for name in above {
            fd = match Self::open_step(fd.as_fd(), name) {
                Err(e) if e.kind() == io::ErrorKind::NotFound && create.is_some() => {
                    match sys::mkdirat(fd.as_fd(), *name, mode_of(create.unwrap_or(0o700))) {
                        Ok(()) | Err(rustix::io::Errno::EXIST) => {}
                        Err(e) => return Err(errno(e)),
                    }
                    Self::open_step(fd.as_fd(), name)?
                }
                other => other?,
            };
        }
        Ok((fd, last))
    }

    /// The folder `rel` names (this folder for an empty name), as a folder of its own.
    fn folder(&self, rel: &Path) -> io::Result<OwnedFd> {
        self.open_parts(&self.steps(rel)?)
    }

    fn open_parts(&self, parts: &[&OsStr]) -> io::Result<OwnedFd> {
        let mut fd = self.fd.try_clone()?;
        for name in parts {
            fd = Self::open_step(fd.as_fd(), name)?;
        }
        Ok(fd)
    }

    /// A smaller folder inside this one. It keeps this folder's read or write right.
    pub fn sub(&self, rel: impl AsRef<Path>) -> io::Result<Self> {
        let rel = rel.as_ref();
        Ok(Self {
            fd: self.folder(rel)?,
            path: self.join(rel)?,
            write: self.write,
            only: &[],
        })
    }

    /// Like [`Dir::sub`], making the folders that are missing (mode `mode`, usually `0o700`).
    pub fn sub_create(&self, rel: impl AsRef<Path>, mode: u32) -> io::Result<Self> {
        self.create_dir_all(rel.as_ref(), mode)?;
        self.sub(rel)
    }

    pub fn create_dir_all(&self, rel: impl AsRef<Path>, mode: u32) -> io::Result<()> {
        self.may_write()?;
        let rel = rel.as_ref();
        if self.steps(rel)?.is_empty() {
            return Ok(());
        }
        let (parent, last) = self.parent_of(rel, Some(mode))?;
        match sys::mkdirat(parent.as_fd(), last, mode_of(mode)) {
            Ok(()) | Err(rustix::io::Errno::EXIST) => {}
            Err(e) => return Err(errno(e)),
        }
        // Whatever stands there must be a real folder, not a link or a file.
        Self::open_step(parent.as_fd(), last).map(drop)
    }

    /// The state of a name, or of the folder itself for an empty name. A link is reported as a link.
    pub fn stat(&self, rel: impl AsRef<Path>) -> io::Result<Stat> {
        let rel = rel.as_ref();
        if self.steps_or_root(rel)?.is_empty() {
            return sys::fstat(self.fd.as_fd())
                .map(|st| Stat::of(&st))
                .map_err(errno);
        }
        let (parent, last) = self.parent_of(rel, None)?;
        sys::statat(parent.as_fd(), last, AtFlags::SYMLINK_NOFOLLOW)
            .map(|st| Stat::of(&st))
            .map_err(errno)
    }

    pub fn exists(&self, rel: impl AsRef<Path>) -> bool {
        self.stat(rel).is_ok()
    }

    /// Opens a regular file for reading. A link or anything else that is not a regular file is refused.
    pub fn open_read(&self, rel: impl AsRef<Path>) -> io::Result<File> {
        let (parent, last) = self.parent_of(rel.as_ref(), None)?;
        let fd = sys::openat(
            parent.as_fd(),
            last,
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
            Mode::empty(),
        )
        .map_err(errno)?;
        let file = File::from(fd);
        if !file.metadata()?.is_file() {
            return Err(denied("not a regular file"));
        }
        Ok(file)
    }

    pub fn read(&self, rel: impl AsRef<Path>) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        self.open_read(rel)?.read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    pub fn read_to_string(&self, rel: impl AsRef<Path>) -> io::Result<String> {
        String::from_utf8(self.read(rel)?)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "not UTF-8"))
    }

    pub fn read_link(&self, rel: impl AsRef<Path>) -> io::Result<PathBuf> {
        let (parent, last) = self.parent_of(rel.as_ref(), None)?;
        let target = sys::readlinkat(parent.as_fd(), last, Vec::new()).map_err(errno)?;
        Ok(PathBuf::from(OsStr::from_bytes(target.to_bytes())))
    }

    /// Everything in this folder goes; the folder stays.
    pub fn empty(&self) -> io::Result<()> {
        for entry in self.list("")? {
            if entry.kind == Kind::Dir {
                self.remove_dir_all(&entry.name)?;
            } else {
                self.remove_file(&entry.name)?;
            }
        }
        Ok(())
    }

    /// The names in a folder (this one for an empty name). Not recursive.
    pub fn list(&self, rel: impl AsRef<Path>) -> io::Result<Vec<Entry>> {
        let parts = self.steps_or_root(rel.as_ref())?;
        let folder_is_root = parts.is_empty();
        let folder = self.open_parts(&parts)?;
        let mut out = Vec::new();
        for entry in sys::Dir::read_from(folder.as_fd()).map_err(errno)? {
            let entry = entry.map_err(errno)?;
            let name = OsStr::from_bytes(entry.file_name().to_bytes()).to_owned();
            let hidden = !self.only.is_empty()
                && folder_is_root
                && !self.only.iter().any(|n| OsStr::new(n) == name);
            if name == "." || name == ".." || hidden {
                continue;
            }
            let kind = match entry.file_type() {
                FileType::Unknown => {
                    sys::statat(folder.as_fd(), entry.file_name(), AtFlags::SYMLINK_NOFOLLOW)
                        .map(|st| Kind::of(st.st_mode as RawMode))
                        .map_err(errno)?
                }
                known => Kind::of(known.as_raw_mode()),
            };
            out.push(Entry { name, kind });
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }
}
