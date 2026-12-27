//! How many bytes the files of a folder take. No link is followed, no file is opened and no path is told. What a
//! killed server left of its writes goes on the way.

use std::collections::HashSet;
use std::fs::{self, Metadata};
use std::io::{self, ErrorKind};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

#[cfg(test)]
thread_local! {
    /// Run once inside the next walk of the data folder on the test's own thread.
    pub(super) static TEST_ON_WALK: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}

/// The deepest folder a walk enters.
const MAX_WALK_DEPTH: usize = 64;

/// A file or a folder, whatever its name.
pub(super) type InodeId = (u64, u64);

pub(super) fn inode_id(meta: &Metadata) -> InodeId {
    (meta.dev(), meta.ino())
}

/// The bytes of the files under `root`, none when it is not there; it takes as long as it takes. A file of
/// several names is counted once: such files of the walks so far are in `seen`. The folder `skip` is left out,
/// and so is one that cannot be read, unless it is `root` itself.
pub(super) fn measure(
    root: &Path,
    seen: &mut HashSet<InodeId>,
    skip: Option<InodeId>,
) -> io::Result<u64> {
    #[cfg(test)]
    if let Some(hook) = TEST_ON_WALK.take() {
        hook();
    }
    let meta = match fs::symlink_metadata(root) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(0),
        found => found?,
    };
    super::check_root(&meta)?;
    let mut total: u64 = 0;
    let mut folders = vec![(root.to_path_buf(), 0, inode_id(&meta))];
    while let Some((dir, depth, id)) = folders.pop() {
        // Another folder or a link may have taken its place meanwhile.
        if !fs::symlink_metadata(&dir).is_ok_and(|now| now.is_dir() && inode_id(&now) == id) {
            continue;
        }
        let entries = match fs::read_dir(&dir) {
            Err(e) if depth == 0 && e.kind() != ErrorKind::NotFound => return Err(e),
            entries => entries.into_iter().flatten().flatten(),
        };
        for entry in entries {
            let Ok(meta) = entry.metadata() else { continue };
            let id = inode_id(&meta);
            if meta.is_dir() && depth < MAX_WALK_DEPTH && skip != Some(id) {
                folders.push((entry.path(), depth + 1, id));
            } else if meta.is_file() && super::left_by_killed(&entry.file_name()) {
                let _ = fs::remove_file(entry.path());
            } else if meta.is_file() && (meta.nlink() <= 1 || seen.insert(id)) {
                total = total.saturating_add(meta.len());
            }
        }
    }
    Ok(total)
}
