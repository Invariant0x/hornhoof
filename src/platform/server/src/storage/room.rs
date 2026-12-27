//! Room at the limit of space, after the stale temporary files: what can be fetched or built again and no
//! process stands in goes, the longest untouched first, until enough is free. Never a folder of work.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use app_core::storage_pressure::bytes_over_ok;

/// Folders that by their names hold only what is fetched again.
const CACHES: [&str; 3] = [".cache", "_cacache", "_npx"];
/// With `package.json` beside one of these, `node_modules` is installed again exactly.
const LOCKS: [&str; 5] = [
    "package-lock.json",
    "npm-shrinkwrap.json",
    "yarn.lock",
    "pnpm-lock.yaml",
    "bun.lock",
];
/// How a `CACHEDIR.TAG` begins (the Cache Directory Tagging Specification).
pub const CACHE_TAG: &[u8; 43] = b"Signature: 8a477f597d28d172789f06886806bc55";
const DEPTH: usize = 64;

struct Found {
    path: PathBuf,
    /// The folder stays while a process stands anywhere in this one.
    kept_while_in: PathBuf,
    touched: SystemTime,
}

/// Frees `need` bytes below `roots` if there is as much; what was freed.
pub(super) fn make(roots: &[&Path], need: u64) -> u64 {
    if need == 0 {
        return 0;
    }
    let mut found = Vec::new();
    for root in roots {
        find(root, 0, &mut found);
    }
    found.sort_by_key(|one| one.touched);
    let held = crate::processes::held();
    let mut freed = 0;
    for one in found {
        if freed >= need {
            break;
        }
        if held.iter().any(|at| at.starts_with(&one.kept_while_in)) {
            continue;
        }
        let bytes = size(&one.path);
        if fs::remove_dir_all(&one.path).is_ok() {
            freed += bytes;
        }
    }
    if freed > 0 {
        eprintln!("Storage: {freed} bytes that can be fetched again were removed");
    }
    freed
}

/// `/tmp` of a ship is a place of its own, in memory, with the disk's threshold. Outside a container it is the
/// machine's, and not ours to clear.
pub(super) fn tmp() {
    #[cfg(unix)]
    if Path::new("/.dockerenv").exists()
        && let Ok(at) = rustix::fs::statvfs("/tmp")
    {
        let total = at.f_blocks.saturating_mul(at.f_frsize);
        let used = total.saturating_sub(at.f_bfree.saturating_mul(at.f_frsize));
        make(&[Path::new("/tmp")], bytes_over_ok(total, used));
    }
}

fn folders(at: &Path) -> impl Iterator<Item = fs::DirEntry> {
    let entries = fs::read_dir(at).into_iter().flatten().flatten();
    entries.filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
}

fn find(at: &Path, depth: usize, found: &mut Vec<Found>) {
    for entry in folders(at) {
        let (path, name) = (entry.path(), entry.file_name());
        // The CLIs the ship downloaded are a cache too, and their owner lets the former ones go.
        if depth == 0 && name == "clients" {
            continue;
        }
        match kept_while_in(at, &path, &name.to_string_lossy()) {
            Some(kept_while_in) => {
                let touched = entry.metadata().and_then(|m| m.modified());
                found.push(Found {
                    kept_while_in,
                    touched: touched.unwrap_or_else(|_| SystemTime::now()),
                    path,
                });
            }
            None if depth < DEPTH => find(&path, depth + 1, found),
            None => {}
        }
    }
}

/// The folder a process keeps `path` by, when `path` can be fetched or built again: a project's packages and
/// build output by its git working copy (or the project, outside one), a cache by itself.
fn kept_while_in(parent: &Path, path: &Path, name: &str) -> Option<PathBuf> {
    let has = |file: &str| parent.join(file).is_file();
    // An agent stands in the root of its copy while it works on a package in a folder below.
    let project = || {
        let copy = parent.ancestors().find(|at| at.join(".git").exists());
        copy.unwrap_or(parent).to_owned()
    };
    if name == "node_modules" {
        let installed = has("package.json") && LOCKS.into_iter().any(has);
        return installed.then(project);
    }
    let cargo = parent.ends_with(".cargo") && matches!(name, "registry" | "git");
    if CACHES.contains(&name) || cargo {
        return Some(path.to_owned());
    }
    let mut head = [0; CACHE_TAG.len()];
    let tag = path.join("CACHEDIR.TAG");
    let tagged = tag.symlink_metadata().is_ok_and(|m| m.is_file())
        && fs::File::open(tag).is_ok_and(|mut file| file.read_exact(&mut head).is_ok())
        && &head == CACHE_TAG;
    tagged.then(project)
}

fn size(at: &Path) -> u64 {
    let entries = fs::read_dir(at).into_iter().flatten().flatten();
    entries
        .map(|entry| match entry.metadata() {
            Ok(m) if m.is_dir() => size(&entry.path()),
            Ok(m) => m.len(),
            Err(_) => 0,
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, file: &str, bytes: &[u8]) {
        let at = root.join(file);
        fs::create_dir_all(at.parent().unwrap()).unwrap();
        fs::write(at, bytes).unwrap();
    }

    #[test]
    fn only_what_is_fetched_again_and_stands_free_goes_oldest_first() {
        let root = std::env::temp_dir().join(format!("hh-room-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let big = [b'x'; 1000];
        for project in ["old", "new", "used", "unlocked"] {
            write(&root, &format!("{project}/package.json"), b"{}");
            write(&root, &format!("{project}/node_modules/a/index.js"), &big);
            if project != "unlocked" {
                write(&root, &format!("{project}/package-lock.json"), b"{}");
            }
        }
        write(&root, "repo/.git/HEAD", b"ref");
        write(&root, "repo/web/package.json", b"{}");
        write(&root, "repo/web/package-lock.json", b"{}");
        write(&root, "repo/web/node_modules/a/index.js", &big);
        write(&root, "work/notes.txt", &big);
        write(&root, "home/.npm/_cacache/content", &big);
        write(&root, "rust/target/CACHEDIR.TAG", CACHE_TAG);
        write(&root, "made/target/CACHEDIR.TAG", b"not a tag");
        write(&root, "clients/CACHEDIR.TAG", CACHE_TAG);
        let aged = |at: &str, seconds: u64| {
            let when = SystemTime::now() - std::time::Duration::from_secs(seconds);
            let folder = fs::File::open(root.join(at)).unwrap();
            folder.set_modified(when).unwrap();
        };
        aged("old/node_modules", 3000);
        aged("used/node_modules", 9000);
        aged("new/node_modules", 10);
        let open = fs::File::open(root.join("used/package.json")).unwrap();
        let at_root = fs::File::open(root.join("repo/.git/HEAD")).unwrap();
        let held = cfg!(target_os = "linux");

        // Only as much as is asked for, from the longest untouched that no process stands in.
        let gone = if held { "old" } else { "used" };
        assert!(make(&[&root], 1) >= 1);
        assert!(!root.join(gone).join("node_modules").exists());
        assert!(root.join("new/node_modules").exists());

        make(&[&root], u64::MAX);
        for gone in ["new/node_modules", "home/.npm/_cacache", "rust/target"] {
            assert!(!root.join(gone).exists(), "{gone} stayed");
        }
        for kept in [
            "unlocked/node_modules",
            "work/notes.txt",
            "made/target",
            "clients",
        ] {
            assert!(root.join(kept).exists(), "{kept} went");
        }
        for in_use in ["used/node_modules", "repo/web/node_modules"] {
            assert_eq!(root.join(in_use).exists(), held, "{in_use}");
        }
        drop((open, at_root));
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_cache_a_program_was_started_from_stays() {
        let root = std::env::temp_dir().join(format!("hh-room-run-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        write(&root, "home/_npx/tool/run.sh", b"");
        let script = root.join("home/_npx/tool/run.sh");
        // The word of a command, as of `node <script>`: the program itself and its folder are elsewhere.
        let mut tool = std::process::Command::new("sh")
            .args(["-c", "read line", script.to_str().unwrap()])
            .current_dir("/")
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        make(&[&root], u64::MAX);
        assert!(script.exists());
        drop(tool.stdin.take());
        tool.wait().unwrap();
        make(&[&root], u64::MAX);
        assert!(!script.exists());
        fs::remove_dir_all(root).unwrap();
    }
}
