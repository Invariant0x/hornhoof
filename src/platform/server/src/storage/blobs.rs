//! Binary files of a slice (MEDIA, F08): the bytes a person attached to a conversation.
//!
//! The same guarantees as the JSON records: one atomic replacement under the logical quota,
//! no symlinks on the way, nothing outside the slice's own folder. A slice names a blob
//! `<its folder>/…/<stem>.bin`; any other name is refused, so a blob can never become a
//! record, a platform file or another slice's data.
use std::fs::{self, File};
use std::io::{self, ErrorKind};

#[cfg(unix)]
use std::os::unix::fs::MetadataExt;

use super::{
    RESERVED_TOP_DIRS, SliceStore, Store, StoreError, coordinator_for, not_dir_error,
    slice_storage_prefix, symlink_error, sync_dir, validate_rel, write_atomic,
};

/// What tells one version of a file from another without reading it. An atomic replacement is another
/// file; a rewrite in place moves its times.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FileStamp {
    len: u64,
    #[cfg(unix)]
    file: (u64, u64),
    #[cfg(unix)]
    times: (i64, i64, i64, i64),
    #[cfg(not(unix))]
    modified: Option<std::time::SystemTime>,
}

impl FileStamp {
    pub(crate) fn of(meta: &fs::Metadata) -> Self {
        Self {
            len: meta.len(),
            #[cfg(unix)]
            file: (meta.dev(), meta.ino()),
            #[cfg(unix)]
            times: (
                meta.mtime(),
                meta.mtime_nsec(),
                meta.ctime(),
                meta.ctime_nsec(),
            ),
            #[cfg(not(unix))]
            modified: meta.modified().ok(),
        }
    }
}

impl Store {
    /// Platform-internal unrestricted binary write. Slices write through [`SliceStore::write_blob`].
    pub(crate) fn write_bytes(&self, rel: &str, data: &[u8]) -> Result<(), StoreError> {
        self.write_bytes_with_writer(rel, data, true, write_atomic)
    }

    /// The regular file at `rel` and its length, opened without following a symlink.
    pub(crate) fn open_file(&self, rel: &str) -> io::Result<Option<(File, u64)>> {
        let parts = validate_rel(rel)?;
        let Some(file) = self.open_confined(rel, &parts)? else {
            return Ok(None);
        };
        let len = file.metadata()?.len();
        Ok(Some((file, len)))
    }

    /// Removes the regular file at `rel`. `Ok(false)` when there was none.
    pub(crate) fn remove_file(&self, rel: &str) -> Result<bool, StoreError> {
        let parts = validate_rel(rel)?;
        let coord = coordinator_for(&self.dir);
        let mut state = coord.lock();
        let Some(path) = self.resolve_existing(rel, &parts)? else {
            return Ok(false);
        };
        match fs::symlink_metadata(&path) {
            Ok(m) if m.file_type().is_symlink() => return Err(symlink_error(rel).into()),
            Ok(m) if !m.is_file() => {
                return Err(StoreError::Io(io::Error::other(format!(
                    "Путь «{rel}» не является файлом данных"
                ))));
            }
            Ok(_) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(e.into()),
        }
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(e.into()),
        }
        if let Some(parent) = path.parent() {
            sync_dir(parent);
        }
        // The cached total no longer matches the disk: the next write measures again.
        state.invalidate();
        Ok(true)
    }
}

impl SliceStore {
    /// Writes a binary file of this slice: `<slice folder>/…/<stem>.bin`, under the quota.
    pub fn write_blob(&self, rel: &str, data: &[u8]) -> Result<(), StoreError> {
        self.check_blob(rel)?;
        self.store.write_bytes(rel, data)
    }

    /// Opens a binary file of this slice for reading (range reads seek in it).
    pub fn open_blob(&self, rel: &str) -> io::Result<Option<(File, u64)>> {
        self.check_blob(rel).map_err(|e| match e {
            StoreError::Io(e) => e,
            other => io::Error::new(ErrorKind::PermissionDenied, other.to_string()),
        })?;
        self.store.open_file(rel)
    }

    /// Removes a binary file or a record of this slice. `Ok(false)` when there was none.
    pub fn remove(&self, rel: &str) -> Result<bool, StoreError> {
        if self.check_blob(rel).is_err() {
            super::validate_slice_path(&self.owner, rel, self.private)?;
        }
        self.store.remove_file(rel)
    }

    /// What lies directly in a folder of this slice, as `(name, is folder)`, sorted by name.
    ///
    /// Only the slice's own folder and the folders under it can be listed. Only plain files and
    /// folders whose names a slice can address are shown: links, hidden names (the platform's
    /// temporary files) and anything else are neither shown nor followed. A link on the way to
    /// the folder, or the folder itself being a link, is refused. A folder that is not there
    /// lists empty. The names are only names: whatever the slice does next goes through the
    /// confined calls again.
    pub fn list(&self, rel_dir: &str) -> io::Result<Vec<(String, bool)>> {
        let parts = self.check_folder(rel_dir)?;
        let Some(path) = self.store.resolve_existing(rel_dir, &parts)? else {
            return Ok(Vec::new());
        };
        let before = match fs::symlink_metadata(&path) {
            Ok(m) if m.file_type().is_symlink() => return Err(symlink_error(rel_dir)),
            Ok(m) if m.is_dir() => m,
            Ok(_) => return Err(not_dir_error(rel_dir)),
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let entries = match fs::read_dir(&path) {
            Ok(entries) => entries,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut found = Vec::new();
        for entry in entries {
            let entry = entry?;
            // The type of a folder entry is that of the entry itself: a link is not followed.
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if !kind.is_dir() && !kind.is_file() {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if validate_rel(&name).is_ok() {
                found.push((name, kind.is_dir()));
            }
        }
        // The folder read must be the folder checked: a link swapped in meanwhile is refused.
        #[cfg(unix)]
        match fs::symlink_metadata(&path) {
            Ok(after)
                if after.is_dir() && after.dev() == before.dev() && after.ino() == before.ino() => {
            }
            _ => {
                return Err(io::Error::new(
                    ErrorKind::Interrupted,
                    format!("Папка «{rel_dir}» изменилась во время чтения, повторите попытку"),
                ));
            }
        }
        #[cfg(not(unix))]
        let _ = before;
        found.sort();
        Ok(found)
    }

    /// `rel` is the slice's own folder or a folder under it, as path parts.
    fn check_folder(&self, rel: &str) -> io::Result<Vec<String>> {
        let denied = |why: &str| {
            io::Error::new(
                ErrorKind::PermissionDenied,
                format!(
                    "срез «{}» не может читать папку «{rel}»: {why}",
                    self.owner.as_str()
                ),
            )
        };
        if self.private {
            return Err(denied("в приватном хранилище нет папок"));
        }
        let parts = validate_rel(rel).map_err(|e| denied(&e.to_string()))?;
        if parts[0] != slice_storage_prefix(&self.owner)
            || RESERVED_TOP_DIRS.contains(&parts[0].as_str())
        {
            return Err(denied("читать можно только папку своего среза"));
        }
        Ok(parts)
    }

    fn check_blob(&self, rel: &str) -> Result<(), StoreError> {
        let denied = |why: &str| {
            StoreError::OwnershipDenied(format!(
                "срез «{}» не может хранить файл «{rel}»: {why}",
                self.owner.as_str()
            ))
        };
        if self.private {
            return Err(denied("приватное хранилище допускает только записи .json"));
        }
        let parts = validate_rel(rel).map_err(|e| denied(&e.to_string()))?;
        let prefix = slice_storage_prefix(&self.owner);
        if parts.len() < 2 || parts[0] != prefix || RESERVED_TOP_DIRS.contains(&parts[0].as_str()) {
            return Err(denied("файл лежит только в папке своего среза"));
        }
        let leaf = &parts[parts.len() - 1];
        let ok = leaf.strip_suffix(".bin").is_some_and(|stem| {
            !stem.is_empty()
                && stem
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        });
        if !ok {
            return Err(denied("имя файла — <буквы и цифры>.bin"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::{SliceStore, Store, StoreError};
    use std::io::{Read, Seek, SeekFrom};
    use std::path::PathBuf;

    struct Tmp(PathBuf);
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn tmp(name: &str) -> Tmp {
        let dir = std::env::temp_dir().join(format!(
            "hornhoof-blobs-{name}-{}-{}",
            std::process::id(),
            super::super::next_tmp_counter()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Tmp(dir)
    }
    fn slice(dir: &std::path::Path, quota: u64) -> SliceStore {
        Store::new(dir.join("data"), quota)
            .for_slice("shared/message-media")
            .unwrap()
    }

    #[test]
    fn a_blob_is_written_read_by_range_and_removed_within_the_quota() {
        let t = tmp("cycle");
        let s = slice(&t.0, 1024 * 1024);
        let rel = "message-media/direct-mira/0123abcd.bin";
        s.write_blob(rel, b"hello media").unwrap();
        let (mut f, len) = s.open_blob(rel).unwrap().unwrap();
        assert_eq!(len, 11);
        f.seek(SeekFrom::Start(6)).unwrap();
        let mut tail = String::new();
        f.read_to_string(&mut tail).unwrap();
        assert_eq!(tail, "media");
        let used = s.used_bytes().unwrap();
        assert!(used >= 11);
        assert!(s.remove(rel).unwrap());
        assert!(!s.remove(rel).unwrap(), "a second removal finds nothing");
        assert!(s.open_blob(rel).unwrap().is_none());
        assert!(s.used_bytes().unwrap() <= used - 11, "the space is freed");
    }

    #[test]
    fn a_blob_over_the_quota_is_refused_and_leaves_nothing() {
        let t = tmp("quota");
        let s = slice(&t.0, 64);
        let rel = "message-media/direct-mira/big.bin";
        let err = s.write_blob(rel, &[7u8; 128]).unwrap_err();
        assert!(matches!(err, StoreError::Quota), "{err}");
        assert!(s.open_blob(rel).unwrap().is_none());
    }

    #[test]
    fn a_blob_never_leaves_its_slice_folder_nor_becomes_a_record() {
        let t = tmp("names");
        let s = slice(&t.0, 1024 * 1024);
        for rel in [
            "message-media/../inbox/x.bin",
            "inbox/mira.bin",
            "state/project.bin",
            "message-media/x.json",
            "message-media/x.html",
            "message-media/.x.bin",
            "message-media/a b.bin",
            "message-media.bin",
            "/message-media/x.bin",
        ] {
            assert!(s.write_blob(rel, b"x").is_err(), "{rel} must be refused");
            assert!(s.open_blob(rel).is_err(), "{rel} must not open");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_blob_is_neither_read_nor_removed_through() {
        let t = tmp("link");
        let s = slice(&t.0, 1024 * 1024);
        let outside = t.0.join("secret.txt");
        std::fs::write(&outside, b"secret").unwrap();
        let dir = t.0.join("data/message-media/direct-mira");
        std::fs::create_dir_all(&dir).unwrap();
        std::os::unix::fs::symlink(&outside, dir.join("aa.bin")).unwrap();
        assert!(s.open_blob("message-media/direct-mira/aa.bin").is_err());
        assert!(s.remove("message-media/direct-mira/aa.bin").is_err());
        assert_eq!(std::fs::read(&outside).unwrap(), b"secret");
    }

    #[test]
    fn a_folder_of_the_slice_lists_its_files_and_folders_and_a_missing_one_lists_empty() {
        let t = tmp("list");
        let s = slice(&t.0, 1024 * 1024);
        assert_eq!(
            s.list("message-media").unwrap(),
            vec![],
            "nothing written yet"
        );
        s.write_blob("message-media/direct-mira/bb.bin", b"x")
            .unwrap();
        s.write_json("message-media/direct-mira/bb.json", &serde_json::json!({}))
            .unwrap();
        s.write_json("message-media/group-ops/aa.json", &serde_json::json!({}))
            .unwrap();
        // A hidden name (the platform's temporary files look like this) is not shown.
        std::fs::write(t.0.join("data/message-media/direct-mira/.bb.tmp"), b"x").unwrap();
        assert_eq!(
            s.list("message-media").unwrap(),
            vec![
                ("direct-mira".to_owned(), true),
                ("group-ops".to_owned(), true)
            ]
        );
        assert_eq!(
            s.list("message-media/direct-mira").unwrap(),
            vec![("bb.bin".to_owned(), false), ("bb.json".to_owned(), false)]
        );
        assert_eq!(s.list("message-media/direct-nobody").unwrap(), vec![]);
        assert_eq!(
            s.list("message-media/direct-nobody/deeper").unwrap(),
            vec![]
        );
        assert!(
            s.list("message-media/direct-mira/bb.bin").is_err(),
            "a file is not a folder"
        );
    }

    #[test]
    fn a_slice_lists_only_its_own_folder() {
        let t = tmp("list-own");
        let s = slice(&t.0, 1024 * 1024);
        let inbox = Store::new(t.0.join("data"), 1024 * 1024)
            .for_slice("shared/inbox")
            .unwrap();
        inbox
            .write_json("inbox/mira.json", &serde_json::json!({}))
            .unwrap();
        for rel in [
            "inbox",
            "state",
            "message-media/../inbox",
            "/message-media",
            "message-media/.hidden",
            "",
            "message-mediax",
        ] {
            assert!(s.list(rel).is_err(), "{rel:?} must be refused");
        }
        assert_eq!(
            inbox.list("inbox").unwrap(),
            vec![("mira.json".to_owned(), false)]
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_neither_listed_nor_listed_through() {
        let t = tmp("list-link");
        let s = slice(&t.0, 1024 * 1024);
        let outside = t.0.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret.json"), b"{}").unwrap();
        s.write_json("message-media/direct-mira/aa.json", &serde_json::json!({}))
            .unwrap();
        let root = t.0.join("data/message-media");
        std::os::unix::fs::symlink(&outside, root.join("direct-eve")).unwrap();
        std::os::unix::fs::symlink(
            outside.join("secret.json"),
            root.join("direct-mira/bb.json"),
        )
        .unwrap();
        assert_eq!(
            s.list("message-media").unwrap(),
            vec![("direct-mira".to_owned(), true)],
            "a linked folder is not shown"
        );
        assert_eq!(
            s.list("message-media/direct-mira").unwrap(),
            vec![("aa.json".to_owned(), false)],
            "a linked file is not shown"
        );
        assert!(
            s.list("message-media/direct-eve").is_err(),
            "a linked folder is not entered"
        );

        let t2 = tmp("list-link-root");
        let away = t2.0.join("away");
        std::fs::create_dir_all(away.join("direct-mira")).unwrap();
        std::fs::create_dir_all(t2.0.join("data")).unwrap();
        std::os::unix::fs::symlink(&away, t2.0.join("data/message-media")).unwrap();
        let s2 = slice(&t2.0, 1024 * 1024);
        assert!(
            s2.list("message-media").is_err(),
            "the slice folder itself is a link"
        );
        assert!(
            s2.list("message-media/direct-mira").is_err(),
            "a link on the way is refused"
        );
    }

    #[test]
    fn a_private_slice_has_no_folders_to_list() {
        let t = tmp("list-private");
        let mut private = slice(&t.0, 1024 * 1024);
        private.private = true;
        assert!(private.list("message-media").is_err());
    }

    #[test]
    fn a_record_of_the_slice_can_be_removed_but_not_a_platform_file() {
        let t = tmp("records");
        let s = slice(&t.0, 1024 * 1024);
        s.write_json(
            "message-media/direct-mira/aa.json",
            &serde_json::json!({"a":1}),
        )
        .unwrap();
        assert!(s.remove("message-media/direct-mira/aa.json").unwrap());
        assert!(s.remove("state/project.json").is_err());
    }
}
