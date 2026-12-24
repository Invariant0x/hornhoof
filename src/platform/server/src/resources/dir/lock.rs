//! A lock between processes on a file of the folder: `app-server <name> …` runs in a process next to the
//! server, and a `Mutex` holds only within one of them. It is `flock` (a lock of the open file description,
//! let go when unlocked or when its last descriptor is closed), not `fcntl` (a lock of the process, which another descriptor of the
//! same process does not meet and which is let go when any descriptor of the file is closed).
use super::{Dir, mode_of};
use crate::resources::{denied, errno};
use rustix::{
    fs::{self as sys, FlockOperation, OFlags},
    io::Errno,
};
use std::{fs::File, io, path::Path};

/// A lock held on a file of a folder; it is let go when this is dropped (or the process ends).
#[derive(Debug)]
pub struct Lock {
    file: File,
}

impl Drop for Lock {
    /// Unlocked by name, not only closed: a child forked while the lock was held has a copy of the descriptor
    /// until it execs, and `flock` stays with the open file description while any copy of it is open.
    fn drop(&mut self) {
        let _ = sys::flock(&self.file, FlockOperation::Unlock);
    }
}

impl Dir {
    /// A file lock between processes.
    ///
    /// Order of locks, where a process holds this one and a `Mutex` as well (the work session of providers,
    /// `Store::gate`): first the file's lock (`work.lock`), then the `Mutex`, and let go in the other order.
    /// A holder never takes the file's lock while it holds the `Mutex`, so two processes cannot wait for each
    /// other. The lock is never held while another slice is called.
    ///
    /// Takes the exclusive lock (`flock`) on the file `rel`, waiting until the holder lets go. The file is
    /// opened without following a link (a link at the name is refused), and made with mode `0o600` when it
    /// is not there.
    pub fn lock(&self, rel: impl AsRef<Path>) -> io::Result<Lock> {
        self.hold(rel.as_ref(), FlockOperation::LockExclusive)
    }

    /// As [`Dir::lock`], but a lock held by another descriptor is `WouldBlock`, not a wait.
    pub fn try_lock(&self, rel: impl AsRef<Path>) -> io::Result<Lock> {
        self.hold(rel.as_ref(), FlockOperation::NonBlockingLockExclusive)
    }

    /// Opens the file (made with mode `0o600` when it is not there; a link at the name is refused, not
    /// followed, and a folder or anything but a plain file is refused) and takes the lock on it.
    fn hold(&self, rel: &Path, how: FlockOperation) -> io::Result<Lock> {
        self.may_write()?;
        let (parent, last) = self.parent_of(rel, Some(0o700))?;
        let flags = OFlags::RDWR | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
        let opened = sys::openat(&parent, last, flags | OFlags::CREATE, mode_of(0o600));
        // On macOS simultaneous first opens with O_CREAT can return ENOENT to the
        // loser. Open only the winner's existing file, under the same directory.
        #[cfg(target_os = "macos")]
        let opened = match opened {
            Err(Errno::NOENT) => sys::openat(&parent, last, flags, sys::Mode::empty()),
            result => result,
        };
        let fd = opened.map_err(errno)?;
        let file = File::from(fd);
        if !file.metadata()?.is_file() {
            return Err(denied("a lock is taken on a plain file"));
        }
        loop {
            match sys::flock(&file, how) {
                Ok(()) => return Ok(Lock { file }),
                Err(Errno::INTR) => {}
                Err(e) => return Err(errno(e)),
            }
        }
    }
}

#[cfg(test)]
impl Lock {
    /// What a forked child holds of the lock: another descriptor of the same open file description.
    pub(crate) fn copy_as_a_child_has_it(&self) -> File {
        self.file.try_clone().expect("the descriptor is copied")
    }
}
