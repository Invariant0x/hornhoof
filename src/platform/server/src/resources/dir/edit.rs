//! What changes a folder: atomic writes, folders, modes, renames and removals. Every one needs a writable `Dir`.

use super::{Dir, Kind, Stat, mode_of};
use crate::resources::{denied, errno, unique};
use rustix::fs::{self as sys, AtFlags, Mode, OFlags, RawMode};
use std::{
    ffi::OsStr,
    fs::File,
    io::{self, Write},
    os::{
        fd::{AsFd, BorrowedFd},
        unix::{ffi::OsStrExt, fs::PermissionsExt},
    },
    path::Path,
    time::Duration,
};

/// How long a temporary file lies untouched before its writer is taken for dead: a process killed between the
/// write and the rename leaves the file behind, a private one too. The process ID in the name does not tell, it
/// repeats in a container, and a second process may be writing now.
const STALE_TEMP_AGE: Duration = Duration::from_secs(10 * 60);

/// The part of a name that goes into the name of its temporary file.
fn stem(name: &str) -> String {
    name.chars().take(24).collect()
}

/// Whether `file` is a temporary file of a write of `name`: `.<start of name>.<pid>.<n>.<nanos>.tmp` of a [`Dir`],
/// `.<name>.<pid>.<n>.tmp` of the system store of earlier versions.
fn is_left_of(file: &str, name: &str) -> bool {
    let numbers = |stem: &str, count: usize| {
        let rest = file.strip_prefix('.').and_then(|f| f.strip_prefix(stem));
        let rest = rest.and_then(|rest| rest.strip_prefix('.')?.strip_suffix(".tmp"));
        rest.is_some_and(|text| {
            let mut parts = text.split('.');
            parts.clone().count() == count
                && parts.all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
        })
    };
    numbers(name, 2) || numbers(&stem(name), 3)
}

/// Removes what killed processes left of writes of `name` in this folder, and nothing else. Every write and
/// removal of a name calls it. Best effort: the caller's own work goes on whatever happens here.
fn remove_left(folder: BorrowedFd<'_>, name: &OsStr) {
    let (Some(name), Ok(entries)) = (name.to_str(), sys::Dir::read_from(folder)) else {
        return;
    };
    for entry in entries.map_while(Result::ok) {
        let file = entry.file_name();
        if !file.to_str().is_ok_and(|file| is_left_of(file, name)) {
            continue;
        }
        let stale = sys::statat(folder, file, AtFlags::SYMLINK_NOFOLLOW).is_ok_and(|st| {
            let st = Stat::of(&st);
            st.is_file()
                && st
                    .modified
                    .and_then(|then| then.elapsed().ok())
                    .is_some_and(|age| age >= STALE_TEMP_AGE)
        });
        if stale {
            let _ = sys::unlinkat(folder, file, AtFlags::empty());
        }
    }
}

impl Dir {
    fn stage(
        &self,
        parent: BorrowedFd<'_>,
        last: &OsStr,
        fill: impl FnOnce(&mut File) -> io::Result<()>,
        mode: u32,
    ) -> io::Result<String> {
        let tag = unique(&stem(&last.to_string_lossy()));
        let fd = sys::openat(
            parent,
            tag.as_str(),
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            mode_of(mode),
        )
        .map_err(errno)?;
        let mut file = File::from(fd);
        let written = file
            .set_permissions(std::fs::Permissions::from_mode(mode))
            .and_then(|()| fill(&mut file))
            .and_then(|()| file.sync_all());
        match written {
            Ok(()) => Ok(tag),
            Err(e) => {
                let _ = sys::unlinkat(parent, tag.as_str(), AtFlags::empty());
                Err(e)
            }
        }
    }

    /// Replaces the file atomically with `bytes` (mode `mode`, for example `0o600`), making missing folders.
    /// See [`Dir::write_with`].
    pub fn write(&self, rel: impl AsRef<Path>, bytes: &[u8], mode: u32) -> io::Result<()> {
        self.write_with(rel, mode, |file| file.write_all(bytes))
    }

    /// Replaces the file atomically with what `fill` writes, making missing folders (mode `0o700`). The content
    /// goes to a new temporary file next to the name (`create_new`, no link followed, mode `mode`), is synced, is
    /// renamed over the name, and the folder is synced: a reader sees the old or the new file, never a part, and
    /// when `fill` or the sync fails the temporary file is removed. A link standing at the name is refused, not
    /// replaced and not followed (to replace it, `remove_file` first).
    pub fn write_with(
        &self,
        rel: impl AsRef<Path>,
        mode: u32,
        fill: impl FnOnce(&mut File) -> io::Result<()>,
    ) -> io::Result<()> {
        self.may_write()?;
        let (parent, last) = self.parent_of(rel.as_ref(), Some(0o700))?;
        let there = sys::statat(parent.as_fd(), last, AtFlags::SYMLINK_NOFOLLOW);
        if there.is_ok_and(|st| Kind::of(st.st_mode as RawMode) == Kind::Symlink) {
            return Err(denied("a link stands at the name"));
        }
        remove_left(parent.as_fd(), last);
        let tag = self.stage(parent.as_fd(), last, fill, mode)?;
        sys::renameat(parent.as_fd(), tag.as_str(), parent.as_fd(), last).map_err(|e| {
            let _ = sys::unlinkat(parent.as_fd(), tag.as_str(), AtFlags::empty());
            errno(e)
        })?;
        sys::fsync(&parent).map_err(errno)
    }

    /// Creates the file only if the name is free (`AlreadyExists` otherwise); the content appears complete.
    pub fn write_new(&self, rel: impl AsRef<Path>, bytes: &[u8], mode: u32) -> io::Result<()> {
        self.may_write()?;
        let (parent, last) = self.parent_of(rel.as_ref(), Some(0o700))?;
        remove_left(parent.as_fd(), last);
        let tag = self.stage(parent.as_fd(), last, |file| file.write_all(bytes), mode)?;
        let linked = sys::linkat(
            parent.as_fd(),
            tag.as_str(),
            parent.as_fd(),
            last,
            AtFlags::empty(),
        );
        let _ = sys::unlinkat(parent.as_fd(), tag.as_str(), AtFlags::empty());
        linked.map_err(errno)?;
        sys::fsync(&parent).map_err(errno)
    }

    /// Adds `bytes` to the end of the file, making it (mode `mode`) and missing folders. A link is not followed.
    pub fn append(&self, rel: impl AsRef<Path>, bytes: &[u8], mode: u32) -> io::Result<()> {
        self.may_write()?;
        let (parent, last) = self.parent_of(rel.as_ref(), Some(0o700))?;
        let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::APPEND;
        let flags = flags | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let fd = sys::openat(parent.as_fd(), last, flags, mode_of(mode)).map_err(errno)?;
        File::from(fd).write_all(bytes)
    }

    /// Sets the permission bits of a file or folder (never of what a link points to).
    pub fn set_mode(&self, rel: impl AsRef<Path>, mode: u32) -> io::Result<()> {
        self.may_write()?;
        let rel = rel.as_ref();
        let fd = if self.steps(rel)?.is_empty() {
            self.fd.try_clone()?
        } else {
            let (parent, last) = self.parent_of(rel, None)?;
            sys::openat(
                parent.as_fd(),
                last,
                OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
                Mode::empty(),
            )
            .map_err(errno)?
        };
        sys::fchmod(fd.as_fd(), mode_of(mode)).map_err(errno)
    }

    pub fn rename(&self, from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
        self.may_write()?;
        let (from_parent, from_name) = self.parent_of(from.as_ref(), None)?;
        let (to_parent, to_name) = self.parent_of(to.as_ref(), Some(0o700))?;
        sys::renameat(from_parent.as_fd(), from_name, to_parent.as_fd(), to_name).map_err(errno)
    }

    /// Removes a file or a link (the link itself, never what it points to).
    pub fn remove_file(&self, rel: impl AsRef<Path>) -> io::Result<()> {
        self.may_write()?;
        let (parent, last) = self.parent_of(rel.as_ref(), None)?;
        remove_left(parent.as_fd(), last);
        sys::unlinkat(parent.as_fd(), last, AtFlags::empty()).map_err(errno)
    }

    /// Removes an empty folder.
    pub fn remove_dir(&self, rel: impl AsRef<Path>) -> io::Result<()> {
        self.may_write()?;
        let (parent, last) = self.parent_of(rel.as_ref(), None)?;
        sys::unlinkat(parent.as_fd(), last, AtFlags::REMOVEDIR).map_err(errno)
    }

    /// Removes a name and everything under it. A link met on the way is removed as a link: what it points to stays.
    pub fn remove_dir_all(&self, rel: impl AsRef<Path>) -> io::Result<()> {
        self.may_write()?;
        let (parent, last) = self.parent_of(rel.as_ref(), None)?;
        remove_tree(parent.as_fd(), last)
    }
}

fn remove_tree(parent: BorrowedFd<'_>, name: &OsStr) -> io::Result<()> {
    let st = sys::statat(parent, name, AtFlags::SYMLINK_NOFOLLOW).map_err(errno)?;
    if Kind::of(st.st_mode as RawMode) != Kind::Dir {
        return sys::unlinkat(parent, name, AtFlags::empty()).map_err(errno);
    }
    let folder = Dir::open_step(parent, name)?;
    // Nothing goes out of a folder closed to writing, such as those Go keeps its modules in.
    if st.st_mode as RawMode & 0o700 != 0o700 {
        sys::fchmod(&folder, mode_of(0o700)).map_err(errno)?;
    }
    let mut names = Vec::new();
    for entry in sys::Dir::read_from(folder.as_fd()).map_err(errno)? {
        let entry = entry.map_err(errno)?;
        let child = OsStr::from_bytes(entry.file_name().to_bytes()).to_owned();
        if child != "." && child != ".." {
            names.push(child);
        }
    }
    for child in names {
        remove_tree(folder.as_fd(), &child)?;
    }
    sys::unlinkat(parent, name, AtFlags::REMOVEDIR).map_err(errno)
}
