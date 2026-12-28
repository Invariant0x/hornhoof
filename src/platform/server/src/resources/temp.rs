//! Space in the temporary directory and the machine around it: `scratch`, `temp`, `program`, `installed`.

use super::dir::{DIR, Dir};
use super::{Resources, denied, errno, rules, unique};
use rustix::fs::{self as sys, FileType, Mode, RawMode};
use std::{
    io,
    os::{
        fd::AsFd,
        unix::fs::{MetadataExt, PermissionsExt},
    },
    path::{Component, Path, PathBuf},
    sync::OnceLock,
};

/// The longest socket path a platform takes: `sun_path` is 104 bytes on macOS, with its NUL.
pub const SOCKET_PATH_MAX: usize = 103;
/// The longest name of a short folder, the longest prefix of a short temporary one, and the folder's path:
/// `/private/tmp/hh` (15) + tag (8) + `-` + 16 leaves a separator and a 62-byte socket name.
const SHORT_NAME_MAX: usize = 16;
const SHORT_PREFIX_MAX: usize = 8;
const SHORT_PATH_MAX: usize = SOCKET_PATH_MAX - 1 - 62;

/// A unique private folder in the temporary directory, removed with everything in it when dropped. The removal
/// goes by the folder's path (it is the platform's own, mode `0o700`, made a moment before), not by a handle.
#[derive(Debug)]
pub struct TempDir {
    dir: Dir,
}

impl std::ops::Deref for TempDir {
    type Target = Dir;
    fn deref(&self) -> &Dir {
        &self.dir
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.dir.path());
    }
}

/// A name made of letters, digits, `-` and `_` only.
fn plain_word(word: &str, what: &str) -> io::Result<()> {
    let plain = !word.is_empty()
        && word
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if plain {
        Ok(())
    } else {
        Err(denied(&format!("{what} is letters, digits, '-' and '_'")))
    }
}

/// Eight hex digits naming a slice for one user in a short folder: the hash of the slice ID xor the user's number
/// times an odd constant. For one user that is a bijection of the hash, so two slices the build keeps apart stay
/// apart; for one slice, two users get two tags.
pub(super) fn user_tag(slice: &str, euid: u32) -> String {
    let mask = euid.wrapping_mul(0x9E37_79B1);
    format!("{:08x}", rules::short_hash(slice) ^ mask)
}

/// Whether an open folder is one only we can enter: a folder, ours (`euid`), no right for group or others.
pub(super) fn check_ours(st: &sys::Stat, euid: u32) -> io::Result<()> {
    let kind = FileType::from_raw_mode(st.st_mode as RawMode);
    if kind != FileType::Directory {
        return Err(denied("the folder is not a folder"));
    }
    if st.st_uid != euid {
        return Err(denied("the folder is not ours"));
    }
    if st.st_mode as RawMode & 0o077 != 0 {
        return Err(denied("the folder is not private"));
    }
    Ok(())
}

/// The user this process acts as. Found by making a folder and asking whose it is (the platform's `rustix` has
/// no `process` feature, and the dependencies are not to change).
pub(super) fn effective_uid() -> io::Result<u32> {
    static UID: OnceLock<u32> = OnceLock::new();
    if let Some(uid) = UID.get() {
        return Ok(*uid);
    }
    let probe = temp_base()?.join(format!("hornhoof-uid{}", unique("")));
    private_dir(&probe)?;
    let owner = std::fs::metadata(&probe).map(|m| m.uid());
    let _ = std::fs::remove_dir(&probe);
    Ok(*UID.get_or_init(|| owner.unwrap_or(u32::MAX)))
}

/// Opens a folder by its path as a [`Dir`], refusing a link at the name and a folder that is not ours and private.
fn open_checked(path: PathBuf) -> io::Result<Dir> {
    // `DIR` does not follow a link at the name.
    let fd = sys::open(&path, DIR, Mode::empty()).map_err(errno)?;
    check_ours(&sys::fstat(fd.as_fd()).map_err(errno)?, effective_uid()?)?;
    Ok(Dir {
        fd,
        path,
        write: true,
        only: &[],
    })
}

/// The folder at `path`, made when missing (mode `0o700`), and checked when it was there.
fn open_ours(path: PathBuf) -> io::Result<Dir> {
    match private_dir(&path) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    open_checked(path)
}

impl Resources {
    /// A private folder in the temporary directory named for this slice: `<temp>/hornhoof-<slice>-<name>`.
    fn temp_place(&self, name: &str) -> io::Result<PathBuf> {
        Ok(temp_base()?.join(format!("hornhoof-{}-{name}", self.slice.replace('/', "-"))))
    }

    /// The short folder `/tmp/hh<tag>-<tail>`: `tag` is eight hex digits of the slice ID and the user running it
    /// (see [`user_tag`]), so two users of one machine never meet in a name. The whole path is never longer than
    /// `SHORT_PATH_MAX`, so a socket name of up to 62 bytes in it fits [`SOCKET_PATH_MAX`].
    fn short_place(&self, tail: &str) -> io::Result<PathBuf> {
        let base = std::fs::canonicalize("/tmp")?;
        let tag = user_tag(self.slice, effective_uid()?);
        let path = base.join(format!("hh{tag}-{tail}"));
        if path.as_os_str().len() > SHORT_PATH_MAX {
            return Err(denied("the short folder name does not fit a socket path"));
        }
        Ok(path)
    }

    /// A private folder with a stable name in the temporary directory, for sockets, scratch files and the like.
    /// The real name carries the slice, so two slices never meet in one folder. `name` is a plain word. A folder
    /// already there must be a folder (no link), ours and closed to others, or it is refused.
    pub fn scratch(&self, name: &str) -> io::Result<Dir> {
        plain_word(name, "a scratch name")?;
        open_ours(self.temp_place(name)?)
    }

    /// Like [`Resources::scratch`], in a name short enough for a socket: `/tmp/hh<tag>-<name>`, `name` up to 16.
    ///
    /// The name stays on purpose: after a crash or a restart the same slice finds it by name and closes what a
    /// program left running there (a line finds its old tmux on the same socket). Because the name is the same
    /// every time it can be guessed, and another user of the machine may take it first in the shared `/tmp`: the
    /// result is `PermissionDenied` for the caller (a line stays in its preparing state), never access. What does
    /// not have to live through a restart takes [`Resources::temp_short`], a name nobody can guess.
    pub fn scratch_short(&self, name: &str) -> io::Result<Dir> {
        plain_word(name, "a scratch name")?;
        if name.len() > SHORT_NAME_MAX {
            return Err(denied("a short scratch name is at most 16 bytes"));
        }
        open_ours(self.short_place(name)?)
    }

    /// A unique folder in the temporary directory, removed with its content when the value is dropped.
    pub fn temp(&self, prefix: &str) -> io::Result<TempDir> {
        plain_word(prefix, "a temporary folder prefix")?;
        let place = |tail: &str| self.temp_place(tail);
        make_temp(prefix, &place, || unique("").replace(['.', '/'], ""))
    }

    /// Like [`Resources::temp`], in a name short enough for a socket: `/tmp/hh<tag>-<prefix><8 hex>`, `prefix`
    /// up to 8.
    pub fn temp_short(&self, prefix: &str) -> io::Result<TempDir> {
        plain_word(prefix, "a temporary folder prefix")?;
        if prefix.len() > SHORT_PREFIX_MAX {
            return Err(denied("a short temporary prefix is at most 8 bytes"));
        }
        let place = |tail: &str| self.short_place(tail);
        make_temp(prefix, &place, || rules::short_tag(&unique("")))
    }

    /// How many files this process holds open, counted from `/dev/fd` without the one that count uses. Only the
    /// number comes back: no name, no path.
    pub fn open_fds(&self) -> io::Result<usize> {
        let entries = std::fs::read_dir("/dev/fd")?.count();
        Ok(entries.saturating_sub(1))
    }

    /// Where an executable is: the granted variable `variable` when it is set (and then only that), else the first
    /// of `names` that is found. A plain name is looked up in `PATH`; an absolute name (`/usr/bin/adb`) is tried
    /// as it stands. `None` when nothing is an executable regular file.
    pub fn program(&self, variable: Option<&str>, names: &[&str]) -> io::Result<Option<PathBuf>> {
        if let Some(variable) = variable
            && let Some(set) = self.env_path(variable)?
        {
            return Ok(executable(&set).then_some(set));
        }
        let path = (self.lookup)("PATH").unwrap_or_default();
        for name in names {
            let candidates: Vec<PathBuf> = if Path::new(name).is_absolute() {
                vec![PathBuf::from(name)]
            } else if name.is_empty() || name.contains('/') {
                Vec::new()
            } else {
                std::env::split_paths(&path)
                    .map(|dir| dir.join(name))
                    .collect()
            };
            if let Some(found) = candidates.into_iter().find(|c| executable(c)) {
                return Ok(Some(found));
            }
        }
        Ok(None)
    }

    /// Whether an installed file (a script a program runs, say) exists at an absolute path: a regular file outside
    /// the temporary directory, the project's data and the private folder. Nothing but the answer comes back.
    pub fn installed(&self, path: &Path) -> bool {
        let plain = path.is_absolute()
            && path
                .components()
                .all(|c| matches!(c, Component::RootDir | Component::Normal(_)));
        let own_ground = [self.data_root(), self.private_root()]
            .into_iter()
            .flatten()
            .chain([std::env::temp_dir(), temp_base().unwrap_or_default()])
            .any(|root| path.starts_with(root));
        plain && !own_ground && std::fs::metadata(path).is_ok_and(|m| m.is_file())
    }

    /// Whether the server runs inside a container (Docker). The platform finds that out itself, once for the
    /// process; a slice gets only the answer and never reads a file for it.
    pub fn in_container(&self) -> bool {
        self.container
    }

    /// Whether `/etc/hosts` writes the name `host.docker.internal`: `--add-host` writes it there, Docker Desktop
    /// answers it from its own DNS. A file that cannot be read says no.
    pub fn docker_host_in_hosts(&self) -> bool {
        std::fs::read_to_string("/etc/hosts").is_ok_and(|hosts| writes_docker_host(&hosts))
    }

    #[cfg(test)]
    pub fn with_container(mut self, in_container: bool) -> Self {
        self.container = in_container;
        self
    }
}

/// Whether the process runs in a Docker container: the platform looks at `/.dockerenv` the first time and keeps
/// the answer.
pub(super) fn detect_container() -> bool {
    static ANSWER: OnceLock<bool> = OnceLock::new();
    *ANSWER.get_or_init(|| std::fs::symlink_metadata("/.dockerenv").is_ok_and(|m| m.is_file()))
}

/// Whether a line of this hosts file names `host.docker.internal`: an address, then its names, then a comment.
pub(super) fn writes_docker_host(hosts: &str) -> bool {
    hosts.lines().any(|line| {
        let entry = line.split('#').next().unwrap_or_default();
        let mut names = entry.split_whitespace().skip(1);
        names.any(|name| name == "host.docker.internal")
    })
}

/// A user's own folder in the temporary directory, `/tmp/<sub>-<euid>`, for reading: never made, never followed
/// through a link, and a folder that is not ours or is open to others is refused.
pub(super) fn open_user_temp(sub: &str) -> io::Result<Dir> {
    let place = std::fs::canonicalize("/tmp")?.join(format!("{sub}-{}", effective_uid()?));
    let mut dir = open_checked(place)?;
    dir.write = false;
    Ok(dir)
}

/// A folder like that of [`Resources::temp`] for the platform itself: `<temp>/hornhoof-<prefix>…`.
pub(crate) fn platform_temp(prefix: &str) -> io::Result<TempDir> {
    let place = |tail: &str| Ok(temp_base()?.join(format!("hornhoof-{tail}")));
    make_temp(prefix, &place, || unique("").replace(['.', '/'], ""))
}

/// A new folder named `<prefix><fresh>` by `place`, tried again with another name (up to 16 times) when taken.
fn make_temp(
    prefix: &str,
    place: &dyn Fn(&str) -> io::Result<PathBuf>,
    fresh: impl Fn() -> String,
) -> io::Result<TempDir> {
    for _ in 0..16 {
        let path = place(&format!("{prefix}{}", fresh()))?;
        match private_dir(&path) {
            Ok(()) => {
                // A folder that cannot be opened as ours is not left behind.
                return open_checked(path.clone())
                    .map(|dir| TempDir { dir })
                    .inspect_err(|_| {
                        let _ = std::fs::remove_dir(&path);
                    });
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("no free temporary name"))
}

fn executable(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// The temporary directory by its real name (on a Mac `/var/…` is `/private/var/…`).
pub(super) fn temp_base() -> io::Result<PathBuf> {
    std::fs::canonicalize(std::env::temp_dir())
}

/// Makes a folder of mode `0o700`, and with `above` the missing ones above it; one that exists is left as it is
/// (`AlreadyExists` when `above` is not asked for).
fn make_private(path: &Path, above: bool) -> io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.recursive(above).create(path)
}

fn private_dir(path: &Path) -> io::Result<()> {
    make_private(path, false)
}

pub(super) fn private_dirs(path: &Path) -> io::Result<()> {
    make_private(path, true)
}
