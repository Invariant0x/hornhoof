//! The system's own store, `APP_SYSTEM_DIR`: outside every project and never written by a slice of a project or an agent.
//! It holds the owner of the system (`owner.json`) and the canon (`canon/`: releases, approvals, active edition, history).
//! The owner is bound only from this side, by the command line on the machine; no web request can create or change it.
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    io::Write,
    path::{Path, PathBuf},
};

const OWNER: &str = "owner.json";
const SOURCES: &str = "canon/sources.json";

/// The one person the system belongs to. Not the captain of a project and not an administrator.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Owner {
    pub principal_id: String,
    pub bound_at: u64,
}

#[derive(Clone, Debug)]
pub struct System {
    dir: PathBuf,
}

impl System {
    pub fn at(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// `APP_SYSTEM_DIR`: `None` when it is not set. It must be absolute and must not lie inside the project's data
    /// (`APP_DATA_DIR`) nor contain it: the store of the system and the store of a project never overlap.
    pub fn configured() -> io::Result<Option<Self>> {
        Self::from_paths(
            std::env::var_os("APP_SYSTEM_DIR"),
            std::env::var_os("APP_DATA_DIR"),
        )
    }

    fn from_paths(
        system: Option<std::ffi::OsString>,
        data: Option<std::ffi::OsString>,
    ) -> io::Result<Option<Self>> {
        let Some(raw) = system.filter(|v| !v.is_empty()) else {
            return Ok(None);
        };
        let dir = PathBuf::from(raw);
        if !dir.is_absolute() {
            return Err(io::Error::other(
                "APP_SYSTEM_DIR должен быть абсолютным путём",
            ));
        }
        let data = data
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("target/local-data"));
        let data = if data.is_absolute() {
            data
        } else {
            std::env::current_dir()?.join(data)
        };
        if dir.starts_with(&data) || data.starts_with(&dir) {
            return Err(io::Error::other(
                "APP_SYSTEM_DIR не должен пересекаться с APP_DATA_DIR",
            ));
        }
        Ok(Some(Self { dir }))
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn canon(&self) -> PathBuf {
        self.dir.join("canon")
    }

    pub fn owner(&self) -> io::Result<Option<Owner>> {
        match fs::read(self.dir.join(OWNER)) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map(Some)
                .map_err(io::Error::other),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Binds the owner. The same principal again changes nothing; another one is refused unless `replace`.
    pub fn bind_owner(
        &self,
        principal_id: &str,
        bound_at: u64,
        replace: bool,
    ) -> io::Result<Owner> {
        let valid = !principal_id.is_empty()
            && principal_id.len() <= 64
            && principal_id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
        if !valid {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Недопустимый идентификатор принципала",
            ));
        }
        if let Some(current) = self.owner()? {
            if current.principal_id == principal_id {
                return Ok(current);
            }
            if !replace {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!(
                        "Владелец системы уже привязан ({}): для замены нужен --replace",
                        current.principal_id
                    ),
                ));
            }
        }
        fs::create_dir_all(&self.dir)?;
        let owner = Owner {
            principal_id: principal_id.to_owned(),
            bound_at,
        };
        replace_file(
            &self.dir.join(OWNER),
            &serde_json::to_vec_pretty(&owner).map_err(io::Error::other)?,
        )?;
        Ok(owner)
    }

    /// The projects the system allows to act as a source of the canon (`canon/sources.json`).
    pub fn sources(&self) -> io::Result<Vec<String>> {
        match fs::read(self.dir.join(SOURCES)) {
            Ok(bytes) => {
                let value: serde_json::Value =
                    serde_json::from_slice(&bytes).map_err(io::Error::other)?;
                value["project_ids"]
                    .as_array()
                    .map(|ids| {
                        ids.iter()
                            .filter_map(|id| id.as_str().map(str::to_owned))
                            .collect()
                    })
                    .ok_or_else(|| io::Error::other("sources.json: нет списка project_ids"))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(e),
        }
    }

    /// Adds or removes a project in the list of sources; `true` when the list changed, `false` for a repeat.
    pub fn change_source(&self, project_id: &str, add: bool) -> io::Result<bool> {
        let valid = !project_id.is_empty()
            && project_id.len() <= 64
            && project_id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
        if !valid {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Недопустимый идентификатор проекта",
            ));
        }
        let mut ids = self.sources()?;
        if ids.iter().any(|id| id == project_id) == add {
            return Ok(false);
        }
        if add {
            ids.push(project_id.to_owned());
        } else {
            ids.retain(|id| id != project_id);
        }
        ids.sort();
        let bytes = serde_json::to_vec_pretty(&serde_json::json!({ "project_ids": ids }))
            .map_err(io::Error::other)?;
        replace_file(&self.dir.join(SOURCES), &bytes)?;
        Ok(true)
    }
}

fn sync_dir(path: &Path) -> io::Result<()> {
    match path.parent() {
        Some(parent) => fs::File::open(parent)?.sync_all(),
        None => Ok(()),
    }
}

/// Creates the file only if it does not exist (`AlreadyExists` otherwise): a record is never overwritten.
pub fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    sync_dir(path)
}

/// Replaces the file whole through a sibling and a rename: a reader sees the old file or the new one, never half.
pub fn replace_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let sibling = path.with_extension("tmp");
    let mut file = fs::File::create(&sibling)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(&sibling, path)?;
    sync_dir(path)
}

/// Appends one line (the caller gives it without the newline) and syncs.
pub fn append_line(path: &Path, line: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut file = fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(path)?;
    file.write_all(format!("{line}\n").as_bytes())?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of the test that goes away with it, also when the test fails.
    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn temp(name: &str) -> Temp {
        let path = std::env::temp_dir().join(format!("system-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        Temp(path)
    }

    #[test]
    fn the_store_of_the_system_never_overlaps_the_store_of_a_project() {
        let os = |s: &str| Some(std::ffi::OsString::from(s));
        assert!(System::from_paths(None, os("/data")).unwrap().is_none());
        assert!(System::from_paths(os(""), os("/data")).unwrap().is_none());
        assert!(
            System::from_paths(os("/sys"), os("/data"))
                .unwrap()
                .is_some()
        );
        for (system, data) in [
            ("sys", "/data"),
            ("/data", "/data"),
            ("/data/system", "/data"),
            ("/", "/data"),
        ] {
            assert!(
                System::from_paths(os(system), os(data)).is_err(),
                "{system} {data}"
            );
        }
    }

    #[test]
    fn the_owner_is_bound_once_and_only_replaced_on_purpose() {
        let temp = temp("owner");
        let system = System::at(&temp.0);
        assert_eq!(system.owner().unwrap(), None);
        let first = system.bind_owner("ann", 5, false).unwrap();
        assert_eq!(
            system.bind_owner("ann", 9, false).unwrap(),
            first,
            "the same principal again changes nothing"
        );
        assert_eq!(
            system.bind_owner("bob", 9, false).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(system.owner().unwrap().unwrap().principal_id, "ann");
        assert_eq!(
            system.bind_owner("bob", 9, true).unwrap().principal_id,
            "bob"
        );
        for bad in ["", "a b", "../x", &"a".repeat(65)] {
            assert_eq!(
                system.bind_owner(bad, 1, true).unwrap_err().kind(),
                io::ErrorKind::InvalidInput,
                "{bad}"
            );
        }
    }

    #[test]
    fn the_list_of_sources_changes_by_one_project_and_a_repeat_changes_nothing() {
        let temp = temp("sources");
        let system = System::at(&temp.0);
        assert_eq!(system.sources().unwrap(), Vec::<String>::new());
        assert!(system.change_source("proj-b", true).unwrap());
        assert!(system.change_source("proj-a", true).unwrap());
        assert!(
            !system.change_source("proj-a", true).unwrap(),
            "adding again is a repeat"
        );
        assert_eq!(system.sources().unwrap(), vec!["proj-a", "proj-b"]);
        let raw = fs::read_to_string(temp.0.join("canon/sources.json")).unwrap();
        assert!(system.change_source("proj-a", false).unwrap());
        assert!(
            !system.change_source("proj-a", false).unwrap(),
            "removing again is a repeat"
        );
        assert!(!system.change_source("never-added", false).unwrap());
        assert_eq!(system.sources().unwrap(), vec!["proj-b"]);
        assert_ne!(
            fs::read_to_string(temp.0.join("canon/sources.json")).unwrap(),
            raw
        );
        for bad in ["", "a b", "../x", &"a".repeat(65)] {
            assert_eq!(
                system.change_source(bad, true).unwrap_err().kind(),
                io::ErrorKind::InvalidInput,
                "{bad}"
            );
        }
        assert_eq!(system.sources().unwrap(), vec!["proj-b"]);
    }

    #[test]
    fn a_record_is_never_overwritten_and_a_line_is_never_lost() {
        let temp = temp("files");
        let dir = temp.0.clone();
        let file = dir.join("a/record.json");
        write_new(&file, b"one").unwrap();
        assert_eq!(
            write_new(&file, b"two").unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(&file).unwrap(), b"one");
        replace_file(&file, b"three").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"three");
        let log = dir.join("log.jsonl");
        append_line(&log, "x").unwrap();
        append_line(&log, "y").unwrap();
        assert_eq!(fs::read_to_string(&log).unwrap(), "x\ny\n");
    }
}
