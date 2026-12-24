//! The system's own store, `APP_SYSTEM_DIR`: outside every project and never written by a slice of a project or an agent.
//! It holds the owner of the system (`owner.json`) and the canon (`canon/`: releases, approvals, active edition, history).
//! The owner is bound only from this side, by the command line on the machine; no web request can create or change it.
use app_core::access::Principal;
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    io::Write,
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

const OWNER: &str = "owner.json";
const SOURCES: &str = "canon/sources.json";

/// The one person the system belongs to. Not the captain of a project and not an administrator.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Owner {
    pub principal_id: String,
    pub bound_at: u64,
}

/// The principal of the owner the system is bound to (`app-server system-owner bind`), the one who runs commands
/// on this machine as the local owner: the id of the binding, owner true, no name and no email (a name is a
/// thing of a project, and the system does not read any project's records). `None`: no system, or no owner
/// bound. A binding that cannot be read is an error, never a stand-in.
fn owner_principal(system: Option<&System>) -> io::Result<Option<Principal>> {
    let Some(owner) = system.map(System::owner).transpose()?.flatten() else {
        return Ok(None);
    };
    Ok(Some(Principal {
        id: owner.principal_id,
        name: String::new(),
        email: String::new(),
        owner: true,
    }))
}

/// [`owner_principal`] over the system of this process (`APP_SYSTEM_DIR`).
pub(crate) fn bound_owner() -> io::Result<Option<Principal>> {
    owner_principal(System::configured()?.as_ref())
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
        let lex_dir = normalize_lexical(&dir);
        let lex_data = normalize_lexical(&data);
        let canon_dir = canonicalize_existing_prefix(&dir);
        let canon_data = canonicalize_existing_prefix(&data);
        if paths_overlap(&lex_dir, &lex_data) || paths_overlap(&canon_dir, &canon_data) {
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

fn paths_overlap(a: &Path, b: &Path) -> bool {
    a.starts_with(b) || b.starts_with(a)
}

pub(crate) fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(prefix) => out.push(prefix.as_os_str()),
            Component::RootDir => out.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else if !out.has_root() {
                    out.push(comp.as_os_str());
                }
            }
            Component::Normal(part) => out.push(part),
        }
    }
    out
}

pub(crate) fn canonicalize_existing_prefix(path: &Path) -> PathBuf {
    let mut current = path.to_path_buf();
    for _ in 0..8 {
        let next = canonicalize_existing_prefix_once(&current);
        if next == current {
            break;
        }
        current = next;
    }
    current
}

fn canonicalize_existing_prefix_once(path: &Path) -> PathBuf {
    let comps: Vec<Component<'_>> = path.components().collect();
    let mut split = comps.len();
    loop {
        let candidate: PathBuf = comps[..split].iter().map(|c| c.as_os_str()).collect();
        if !candidate.as_os_str().is_empty()
            && let Ok(canon) = fs::canonicalize(&candidate)
        {
            let mut combined = canon;
            for comp in &comps[split..] {
                combined.push(comp.as_os_str());
            }
            return normalize_lexical(&combined);
        }
        if split == 0 {
            return normalize_lexical(path);
        }
        split -= 1;
    }
}

fn sync_dir(path: &Path) -> io::Result<()> {
    match path.parent().filter(|p| !p.as_os_str().is_empty()) {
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
    const MAX_TMP_ATTEMPTS: usize = 64;
    static SEQ: AtomicU64 = AtomicU64::new(0);

    let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
    if let Some(dir) = parent {
        fs::create_dir_all(dir)?;
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "некорректный путь файла"))?;
    let pid = std::process::id();
    let mut opened = None;
    for _ in 0..MAX_TMP_ATTEMPTS {
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_name = format!(".{name}.{pid}.{seq}.tmp");
        let candidate = match parent {
            Some(dir) => dir.join(tmp_name),
            None => PathBuf::from(tmp_name),
        };
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => {
                opened = Some((candidate, file));
                break;
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    let (sibling, mut file) = opened.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::AlreadyExists,
            "не удалось создать временный файл",
        )
    })?;
    let result = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&sibling, path)?;
        sync_dir(path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&sibling);
    }
    result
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
    fn the_bound_owner_is_a_principal_with_the_id_of_the_binding_and_nothing_else() {
        let base = temp("owner-principal");
        let system = System::at(&base.0);
        system.bind_owner("p-1", 5, false).unwrap();
        let owner = owner_principal(Some(&system)).unwrap().unwrap();
        assert_eq!(
            (owner.id.as_str(), owner.name.as_str(), owner.owner),
            ("p-1", "", true)
        );
        assert!(owner.email.is_empty());
        system.bind_owner("p-9", 6, true).unwrap();
        assert_eq!(owner_principal(Some(&system)).unwrap().unwrap().id, "p-9");
    }

    #[test]
    fn nobody_is_the_owner_without_a_system_or_a_binding_and_a_binding_that_cannot_be_read_is_an_error()
     {
        assert!(owner_principal(None).unwrap().is_none());
        let base = temp("owner-principal-none");
        let system = System::at(&base.0);
        assert!(
            owner_principal(Some(&system)).unwrap().is_none(),
            "a system with nobody bound"
        );
        fs::create_dir_all(&base.0).unwrap();
        fs::write(base.0.join(OWNER), b"{ not json").unwrap();
        assert!(owner_principal(Some(&system)).is_err());
    }

    #[test]
    fn the_system_reads_no_record_of_any_project() {
        // The name of a person is a record of another slice: the platform knows neither it nor its path. The
        // words are put together here so that this test is not what the check finds.
        let source = include_str!("system.rs");
        for word in [
            ["member", "ship"].concat(),
            ["acc", "ounts"].concat(),
            ["storage::", "Store"].concat(),
        ] {
            assert!(!source.contains(&word), "{word}");
        }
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
            ("/data/sub/../inner", "/data"),
            ("/x/../data/sys", "/data"),
        ] {
            assert!(
                System::from_paths(os(system), os(data)).is_err(),
                "{system} {data}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_store_overlap_check_resolves_symlinks_without_creating_dirs() {
        let os = |s: &std::path::Path| Some(s.as_os_str().to_os_string());
        let base = temp("overlap-symlink");
        let real_data = base.0.join("real-data");
        fs::create_dir_all(&real_data).unwrap();
        let link_data = base.0.join("link-data");
        std::os::unix::fs::symlink(&real_data, &link_data).unwrap();

        let sys_via_link = link_data.join("uncreated-sys");
        assert!(System::from_paths(os(&sys_via_link), os(&real_data)).is_err());
        assert!(!sys_via_link.exists());

        let sys_real = real_data.join("uncreated-sys-2");
        assert!(System::from_paths(os(&sys_real), os(&link_data)).is_err());
        assert!(!sys_real.exists());

        let sys_after_missing_parent = base.0.join("missing/../link-data/uncreated-sys");
        assert!(
            System::from_paths(os(&sys_after_missing_parent), os(&real_data)).is_err(),
            "missing/../link-data/uncreated-sys must resolve link-data after collapsing missing/.."
        );
        assert!(
            System::from_paths(os(&sys_real), os(&base.0.join("missing/../link-data"))).is_err(),
            "symmetric missing/../link-data must resolve link-data after collapsing missing/.."
        );
        assert!(!base.0.join("missing").exists());
        assert!(!real_data.join("uncreated-sys").exists());

        let outside = base.0.join("outside-sys");
        assert!(
            System::from_paths(os(&outside), os(&link_data))
                .unwrap()
                .is_some()
        );
        assert!(!outside.exists());
    }

    #[test]
    fn replace_file_is_safe_under_concurrent_writers_and_leaves_no_tmp_files() {
        let temp = temp("replace-concurrent");
        let target = temp.0.join("record.json");
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
        let handles: Vec<_> = (0..8u32)
            .map(|tid| {
                let path = target.clone();
                let b = barrier.clone();
                std::thread::spawn(move || {
                    b.wait();
                    for iter in 0..25u32 {
                        let body = format!("{{\"t\":{tid},\"i\":{iter}}}");
                        replace_file(&path, body.as_bytes()).unwrap();
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        let final_text = fs::read_to_string(&target).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&final_text).unwrap();
        assert!(parsed.get("t").is_some() && parsed.get("i").is_some());
        let leftovers: Vec<_> = fs::read_dir(&temp.0)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "leftover tmp files: {leftovers:?}");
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
