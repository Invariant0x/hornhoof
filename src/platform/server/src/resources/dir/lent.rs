//! A folder lent for one operation: made only from the owner's own held folder, by [`Dir::lend`].
use super::{Dir, denied};
use std::{
    ffi::{OsStr, OsString},
    fs::File,
    io,
    os::unix::fs::MetadataExt,
    path::Path,
};

/// Which folder a [`Lent`] holds: the device and the inode of its open descriptor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FolderId {
    pub dev: u64,
    pub ino: u64,
}

/// A sub-folder an owner lends for one operation. There is no way to make one but [`Dir::lend`]: the field is
/// closed, so neither the root of the owner's grant nor a folder outside it can be lent.
#[derive(Debug)]
pub struct Lent {
    dir: Dir,
}

impl std::ops::Deref for Lent {
    type Target = Dir;
    fn deref(&self) -> &Dir {
        &self.dir
    }
}

/// The script of [`Lent::enter`], the same text every time; only `stat`'s way of asking for a format differs
/// between systems (`-c` on Linux, `-f` on macOS). Values reach it as positional arguments, never in its text.
macro_rules! enter_script {
    ($format:literal) => {
        concat!(
            "id=$1; dir=$2; shift 2\n",
            "cd -P -- \"$dir\" 2>/dev/null || { echo unsafe_path >&2; exit 124; }\n",
            "for s in /usr/bin/stat /bin/stat; do [ -x \"$s\" ] && break; s=; done\n",
            "[ -n \"$s\" ] && [ \"$(pwd -P)\" = \"$dir\" ] && ",
            "[ \"$(\"$s\" ",
            $format,
            " %d:%i . 2>/dev/null)\" = \"$id\" ] || { echo unsafe_path >&2; exit 124; }\n",
            "exec \"$@\"\n",
        )
    };
}
#[cfg(target_os = "macos")]
const ENTER: &str = enter_script!("-f");
#[cfg(not(target_os = "macos"))]
const ENTER: &str = enter_script!("-c");

impl Lent {
    /// The device and inode of the held folder. A descriptor that cannot be looked at gives the id no folder
    /// has (inode 0), so an entry with it is refused.
    pub fn identity(&self) -> FolderId {
        self.dir
            .fd
            .try_clone()
            .and_then(|fd| File::from(fd).metadata())
            .map_or(FolderId { dev: 0, ino: 0 }, |m| FolderId {
                dev: m.dev(),
                ino: m.ino(),
            })
    }

    /// The command line that runs `program args…` inside this very folder, or exits 124 (`unsafe_path`)
    /// before `program` starts. The shell steps in with `cd -P`, then checks where it really stands: `pwd -P`
    /// must be this folder's canonical path and `stat .` its device and inode (those of the held descriptor).
    /// A path swapped after the `cd` no longer moves the process; a swap before it changes the device, the
    /// inode or the path. `program` is absolute, so its name cannot be taken for an option of `exec` and is
    /// never looked up on `PATH`; `stat` is run from a fixed place too.
    pub fn enter(&self, program: &Path, args: &[impl AsRef<OsStr>]) -> io::Result<Vec<OsString>> {
        if !program.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the program of an entry is an absolute path",
            ));
        }
        let id = self.identity();
        let mut line: Vec<OsString> = vec![
            "/bin/sh".into(),
            "-c".into(),
            ENTER.into(),
            "hornhoof-enter".into(),
            format!("{}:{}", id.dev, id.ino).into(),
            self.dir.path.clone().into_os_string(),
            program.as_os_str().to_owned(),
        ];
        line.extend(args.iter().map(|a| a.as_ref().to_owned()));
        Ok(line)
    }
}

impl Dir {
    /// A sub-folder to lend for one operation. `rel` names at least one step, every step is opened from the
    /// one above without following a link and must be a folder, and a limited folder lends only the names it
    /// was granted. The grant's right to write is kept. The folder itself (`""`, `.`) is never lent.
    pub fn lend(&self, rel: impl AsRef<Path>) -> io::Result<Lent> {
        let rel = rel.as_ref();
        let parts = self.steps(rel)?;
        if parts.is_empty() {
            return Err(denied("the whole folder is not lent"));
        }
        Ok(Lent {
            dir: Dir {
                fd: self.open_parts(&parts)?,
                path: self.join(rel)?,
                write: self.write,
                only: &[],
            },
        })
    }
}
