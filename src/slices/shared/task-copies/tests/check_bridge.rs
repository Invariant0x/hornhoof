//! F07 11: the bridge. The real launcher (`hornhoof-launcher check <task>`), the real `app-server check-project`
//! binary, a real docker, and the real routes and mirror of task-copies, on one data folder made for the test. Not
//! the neighbours: `assignments` and `departments` are stand-in `Deps` here, as in the other tests of this slice
//! (the rules, the review and what is told), and their meeting points are tested by their own tests and by the keys
//! of the contract (`check-project.json`, `operations.json`).
//!
//! Ignored: it is run only by the command below, and without any of its four variables it FAILS, never passes
//! silently. `cargo build` the two binaries first (they are not built by `cargo test` of this crate):
//!
//! ```text
//! cargo build --locked -p app-server -p hornhoof-launcher
//! HORNHOOF_DOCKER_E2E=1 HORNHOOF_E2E_IMAGE=debian:bookworm-slim \
//!   HORNHOOF_APP_SERVER_BIN=<target>/debug/app-server HORNHOOF_LAUNCHER_BIN=<target>/debug/hornhoof-launcher \
//!   cargo test --locked -p app-server check_bridge -- --ignored --nocapture
//! ```
//!
//! The two stand-in records of the test beyond `Deps` are in `state/`: `membership.json` (one account, `owner1`):
//! the command that binds the owner of the system (`app-server system-owner bind`) asks for an account of the
//! project, and making one takes a login the test is not about; and `project.json`, the project's document with the
//! crew record (one agent of this installation with a subscription of no machine, `agent-local`): the project's
//! checks start only for agents that are on this machine, and the crew slice's operations are reached over its
//! server, which this test has none of, nor may a slice call another. No operation or owner command of the crew
//! makes an agent and its subscription outside that server. The record is written in the form the platform reads
//! (`documents::crew_snapshot`), as the platform's own tests write it. The owner itself is bound by the command,
//! typed as the operator types it; before it the binary refuses (`no_owner`).
//!
//! The test runs itself again in a process of its own (the lead, as the other tests of this slice do with their
//! helpers), over a scene whose `data`, `private` and `system` folders are the data folders of the real
//! binary too: the lead does what the server does (the owner's routes: prepare, check, integrate, deliver, send),
//! the binary does what it does in its own process, and a script in the place of docker gives the launcher the
//! server's `exec <instance> /app/app-server check-project …` and every other call to the real docker. No live
//! data, no listening server, no network, no pull; the instance of the test is `hornhoof-e2ebridge<nonce>`.
use super::*;
use sha2::{Digest, Sha256};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path as FsPath, PathBuf};
use std::process::Command;

const ROLE: &str = "HORNHOOF_BRIDGE_ROLE";
const SCENE: &str = "HORNHOOF_BRIDGE_SCENE";
const DOCKER: &str = "HORNHOOF_BRIDGE_DOCKER";
const NEEDS: [&str; 4] = [
    "HORNHOOF_DOCKER_E2E",
    "HORNHOOF_E2E_IMAGE",
    "HORNHOOF_APP_SERVER_BIN",
    "HORNHOOF_LAUNCHER_BIN",
];

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| {
        panic!("{name} is not set: this test is run only as its header says (the four variables)")
    })
}

fn is_id(text: &str) -> bool {
    text.strip_prefix("sha256:").is_some_and(|hex| {
        hex.len() == 64 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

/// The image of the project: the base given, and a label to find (and remove) the test's images by. The same words
/// as the launcher's own test image (`app/launcher/tests/data/check-image/Dockerfile`), which a slice may not read.
const DOCKERFILE: &str =
    "ARG BASE\nFROM ${BASE}\nUSER root\nLABEL app.hornhoof.e2e=\"check-project\"\n";

/// The files of the test project: `marker` is what a check that cannot see the archive does not find, and the
/// script reads the flags of the tasks' own work (`fail.flag`, `sleep.flag`).
///
/// Each step has an exit of its own (no `set -e`), so that a failed run says which one in the launcher's note
/// "ended with exit N": 11 the archive's file is not seen, 12 the user is not 65532. The walls themselves (network,
/// capabilities, read-only, the socket) are the proof of `check_e2e` of the launcher, step by step, and are not
/// repeated here: this test is about the way from the owner's routes to the real docker and back.
const SCRIPT: &str = r#"test "$(cat marker)" = from-the-archive || exit 11
test "$(id -u)" = 65532 || exit 12
if [ -e sleep.flag ]; then sleep 600; fi
if [ -e fail.flag ]; then exit 1; fi
exit 0
"#;

const WRAP: &str = r#"#!/bin/sh
if [ "$1" = exec ] && [ "$2" = '@INSTANCE@' ] && [ "$3" = /app/app-server ] && [ "$4" = check-project ]; then
  shift 4
  exec env -i PATH='@PATH@' HOME='@HOME@' TMPDIR='@HOME@' APP_DATA_DIR='@DATA@' HORNHOOF_PRIVATE_DIR='@PRIVATE@' APP_SYSTEM_DIR='@SYSTEM@' '@SERVER@' check-project "$@"
fi
exec '@DOCKER@' "$@"
"#;

/// Outside: checks what is needed, makes the scene and runs the lead over it.
#[test]
#[ignore = "needs Docker and the built binaries: see the header of check_bridge.rs"]
fn check_bridge() {
    super::super::super::ensure_catalog();
    if std::env::var(ROLE).as_deref() == Ok("lead") {
        lead();
        return;
    }
    assert_eq!(var(NEEDS[0]), "1", "{} must be 1", NEEDS[0]);
    for name in [NEEDS[2], NEEDS[3]] {
        let path = var(name);
        assert!(
            FsPath::new(&path).is_absolute() && FsPath::new(&path).is_file(),
            "{name} must be the absolute path of a built binary, and there is none at {path}"
        );
    }
    let docker = find_docker();
    let scene = super::super::super::resources().temp("bridge").unwrap();
    for made in ["data", "private", "system", "home"] {
        std::fs::create_dir_all(scene.path().join(made)).unwrap();
    }
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.arg("--exact")
        .arg(std::thread::current().name().unwrap())
        .arg("--ignored")
        .arg("--nocapture")
        .env_clear()
        .env(ROLE, "lead")
        .env(SCENE, scene.path())
        .env(DOCKER, &docker)
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", scene.path().join("home"))
        .env("TMPDIR", scene.path())
        .env("APP_DATA_DIR", scene.path().join("data"))
        .env("HORNHOOF_PRIVATE_DIR", scene.path().join("private"))
        .env("APP_SYSTEM_DIR", scene.path().join("system"));
    for name in NEEDS {
        cmd.env(name, var(name));
    }
    // The lead never reads the owner's docker folder (contexts, credential helpers, logins): it is told the one
    // thing it needs, the address of the local daemon, found here once; its own DOCKER_CONFIG is an empty folder.
    let config = scene.path().join("dockercfg");
    std::fs::create_dir_all(&config).unwrap();
    cmd.env("DOCKER_HOST", daemon_host(&docker))
        .env("DOCKER_CONFIG", &config);
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "the lead failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        scene.path().join("passed").exists(),
        "the lead did not pass"
    );
}

/// The address of the daemon the client uses, as the launcher asks for it (`DOCKER_HOST`, else the active context's
/// docker endpoint): a local unix socket or the test stops, as the launcher would.
fn daemon_host(docker: &FsPath) -> String {
    let given = std::env::var("DOCKER_HOST").unwrap_or_default();
    let host = if given.trim().is_empty() {
        says(
            docker,
            &[
                "context",
                "inspect",
                "--format",
                "{{.Endpoints.docker.Host}}",
            ],
        )
    } else {
        given.trim().to_owned()
    };
    assert!(
        host.starts_with("unix:///") && host.len() > "unix:///".len(),
        "the docker daemon is not a local unix socket ({host:?}): the launcher would refuse it too"
    );
    host
}

/// The docker client by an absolute path: the first on the PATH, or where the usual installs put it.
fn find_docker() -> PathBuf {
    let mut dirs: Vec<PathBuf> =
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    for usual in [
        "/usr/local/bin",
        "/opt/homebrew/bin",
        "/Applications/Docker.app/Contents/Resources/bin",
        "/usr/bin",
    ] {
        dirs.push(usual.into());
    }
    dirs.into_iter()
        .map(|dir| dir.join("docker"))
        .find(|path| path.is_file())
        .expect("no docker client was found on the PATH or where the usual installs put it")
}

/// What the lead holds: the world and its rig, the docker, the kit of the launcher and the images.
struct Lab {
    scene: PathBuf,
    docker: PathBuf,
    rig: Rig,
    instance: String,
    base_id: String,
    tag: String,
    tag_made: bool,
    project_image: String,
    heads: std::cell::RefCell<std::collections::HashMap<String, String>>,
}

fn says(docker: &FsPath, args: &[&str]) -> String {
    let out = Command::new(docker).args(args).output().unwrap();
    assert!(
        out.status.success(),
        "docker {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

impl Lab {
    fn new() -> Lab {
        let scene = PathBuf::from(var(SCENE));
        let docker = PathBuf::from(var(DOCKER));
        let reference = var(NEEDS[1]);
        let base_id = says(
            &docker,
            &["image", "inspect", "--format", "{{.Id}}", &reference],
        );
        assert!(
            is_id(&base_id),
            "the image {reference} has no local ID: {base_id}"
        );
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .subsec_nanos();
        let nonce = format!("{:08x}", nanos ^ std::process::id());
        // The department's repository holds the project: the script of its tests and what the checks must see.
        let world = World::in_data(
            "bridge-lead",
            "https://bridge.test/shop.git",
            &scene.join("home"),
        );
        commit(
            &world.other,
            "run-tests.sh",
            SCRIPT,
            "The tests of the project",
        );
        commit(
            &world.other,
            "marker",
            "from-the-archive",
            "A file the check must see",
        );
        sh(&world.other, &["push", "-q", "origin", "main"]);
        let rig = Rig::over(world, scene.join("data"));
        rig.real_confirm
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let mut lab = Lab {
            scene,
            docker,
            rig,
            instance: format!("hornhoof-e2ebridge{nonce}"),
            tag: format!("hornhoof-e2e-base:{nonce}"),
            tag_made: false,
            base_id,
            project_image: String::new(),
            heads: Default::default(),
        };
        lab.project_image = lab.build();
        lab.rules(60);
        lab.bind_owner();
        lab.kit();
        lab
    }

    /// The rules of the project's checks the department gives (the image is the project's, built here).
    fn rules(&self, timeout: u32) {
        *self.rig.rules.lock().unwrap() = Some(CheckRule {
            image: self.project_image.clone(),
            argv: vec!["sh".into(), "run-tests.sh".into()],
            timeout,
        });
    }

    /// The image of the project, from the base by its ID (or by a local tag of it, if the builder cannot take a
    /// bare ID): `--pull=false`, `--network=none`, nothing is pulled.
    fn build(&mut self) -> String {
        let ctx = self.scene.join("ctx");
        std::fs::create_dir_all(&ctx).unwrap();
        std::fs::write(ctx.join("Dockerfile"), DOCKERFILE).unwrap();
        let docker = self.docker.clone();
        let build = |base: &str| {
            Command::new(&docker)
                .args([
                    "build",
                    "--pull=false",
                    "--network=none",
                    "-q",
                    "--build-arg",
                ])
                .arg(format!("BASE={base}"))
                .arg(&ctx)
                .output()
                .unwrap()
        };
        let mut out = build(&self.base_id);
        if !out.status.success() {
            says(&self.docker, &["tag", &self.base_id, &self.tag]);
            self.tag_made = true;
            out = build(&self.tag);
        }
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let id = String::from_utf8(out.stdout).unwrap().trim().to_owned();
        assert!(is_id(&id), "the image built has no ID: {id}");
        id
    }

    /// The second stand-in record: the project's document with the crew record, one agent of this installation (a
    /// subscription that names no machine) and a person, in the form `documents::crew_snapshot` reads. The
    /// review of the lead names `agent-local` as the executor (the rig's answer).
    fn crew_record(&self) {
        std::fs::write(
            self.data("data").join("state/project.json"),
            json!({
                "revision": 1,
                "records": { "shared/crew": {
                    "revision": 1,
                    "value": {
                        "members": [
                            { "id": "owner1", "name": "Owner", "role": "Owner", "kind": "human" },
                            { "id": "agent-local", "name": "Local", "role": "Developer", "kind": "agent",
                              "subscriptionId": "sub-agent-local" }
                        ],
                        "subscriptions": [
                            { "id": "sub-agent-local", "profileId": "prof-agent-local", "provider": "Codex",
                              "ownerId": "owner1", "enabled": true }
                        ]
                    },
                    "grants": {},
                    "spent": 0
                } }
            })
            .to_string(),
        )
        .unwrap();
    }

    /// The owner of the system, bound by the real command of the operator: `app-server system-owner bind
    /// --principal owner1`, the identifier typed on its standard input as it asks. The command wants the
    /// principal to be an account of the project (`state/membership.json`, the membership slice's), and that file
    /// is the ONE stand-in record of this test: it is written as the account list has it, `{"accounts":[{"id",
    /// "name"}]}`, because making an account takes a login that is not what this test is about. `owner.json` is
    /// written by the platform's own bind, not by hand. Before it, the binary has no owner: `start` is refused.
    fn bind_owner(&self) {
        let (code, said) = self.binary(&["start", "t1"]);
        assert!(
            code == 3 && said.contains("no_owner"),
            "before the binding the binary has no owner, and says so: {code} {said}"
        );
        std::fs::create_dir_all(self.data("data").join("state")).unwrap();
        std::fs::write(
            self.data("data").join("state/membership.json"),
            json!({ "accounts": [{ "id": "owner1", "name": "Owner" }] }).to_string(),
        )
        .unwrap();
        self.crew_record();
        let mut child = Command::new(var(NEEDS[2]))
            .args(["system-owner", "bind", "--principal", "owner1"])
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", self.data("home"))
            .env("TMPDIR", self.data("home"))
            .env("APP_DATA_DIR", self.data("data"))
            .env("HORNHOOF_PRIVATE_DIR", self.data("private"))
            .env("APP_SYSTEM_DIR", self.data("system"))
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        std::io::Write::write_all(&mut child.stdin.take().unwrap(), b"owner1\n").unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "system-owner bind failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            self.data("system").join("owner.json").is_file(),
            "the command bound no owner"
        );
    }

    fn data(&self, name: &str) -> PathBuf {
        self.scene.join(name)
    }

    /// The kit the launcher runs from: its own copy of the real binary, the file of the image, the manifest.
    fn kit(&self) {
        let kit = self.data("kit");
        std::fs::create_dir_all(kit.join("bin")).unwrap();
        std::fs::create_dir_all(kit.join("image")).unwrap();
        let launcher = kit.join("bin/hornhoof-launcher");
        std::fs::copy(var(NEEDS[3]), &launcher).unwrap();
        std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o755)).unwrap();
        let image = b"not an image: the check never loads one".to_vec();
        std::fs::write(
            kit.join(concat!(
                "image/hornhoof-trading-",
                env!("CARGO_PKG_VERSION"),
                ".tar.gz"
            )),
            &image,
        )
        .unwrap();
        let hex = |bytes: &[u8]| format!("{:x}", Sha256::digest(bytes));
        std::fs::write(
            kit.join("manifest.json"),
            json!({
                "image_id": self.base_id,
                "image_sha256": hex(&image),
                "launcher_sha256": hex(&std::fs::read(&launcher).unwrap()),
            })
            .to_string(),
        )
        .unwrap();
        let wrap = WRAP
            .replace("@INSTANCE@", &self.instance)
            .replace("@PATH@", &std::env::var("PATH").unwrap_or_default())
            .replace("@HOME@", self.data("home").to_str().unwrap())
            .replace("@DATA@", self.data("data").to_str().unwrap())
            .replace("@PRIVATE@", self.data("private").to_str().unwrap())
            .replace("@SYSTEM@", self.data("system").to_str().unwrap())
            .replace("@SERVER@", &var(NEEDS[2]))
            .replace("@DOCKER@", self.docker.to_str().unwrap());
        let script = self.data("docker-wrap");
        std::fs::write(&script, wrap).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// `hornhoof-launcher check <task>` as the owner runs it: whether it ended well, and what it said.
    fn launcher(&self, task: &str) -> (bool, String) {
        let mut cmd = Command::new(self.data("kit/bin/hornhoof-launcher"));
        cmd.args(["check", task])
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", self.data("home"))
            .env("TMPDIR", self.data("home"))
            .env("HORNHOOF_DOCKER_BIN", self.data("docker-wrap"))
            .env(
                "HORNHOOF_INSTANCE",
                self.instance.strip_prefix("hornhoof-").unwrap(),
            );
        for name in ["DOCKER_CONFIG", "DOCKER_HOST", "DOCKER_CONTEXT"] {
            if let Some(value) = std::env::var_os(name) {
                cmd.env(name, value);
            }
        }
        let out = cmd.output().unwrap();
        let said = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        (out.status.success(), said)
    }

    /// `app-server check-project <args>` in a process of its own, over this data: its exit code.
    fn binary(&self, args: &[&str]) -> (i32, String) {
        let out = Command::new(var(NEEDS[2]))
            .arg("check-project")
            .args(args)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", self.data("home"))
            .env("TMPDIR", self.data("home"))
            .env("APP_DATA_DIR", self.data("data"))
            .env("HORNHOOF_PRIVATE_DIR", self.data("private"))
            .env("APP_SYSTEM_DIR", self.data("system"))
            .output()
            .unwrap();
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }

    /// Nothing of this instance's is left in docker: no container, no volume.
    fn assert_clean(&self) {
        let mine = format!("label=app.hornhoof.instance={}", self.instance);
        let containers = says(
            &self.docker,
            &["ps", "-a", "-q", "--no-trunc", "--filter", &mine],
        );
        assert_eq!(containers, "", "containers left");
        let volumes = says(&self.docker, &["volume", "ls", "-q", "--filter", &mine]);
        assert_eq!(volumes, "", "volumes left");
    }

    /// The images of the test go; the given base image is not ours and stays. `false` when one is left.
    fn remove_images(&mut self) -> bool {
        let mut names = Vec::new();
        if !self.project_image.is_empty() {
            names.push(std::mem::take(&mut self.project_image));
        }
        if self.tag_made {
            self.tag_made = false;
            names.push(self.tag.clone());
        }
        let mut gone = true;
        for image in names {
            gone &= Command::new(&self.docker)
                .args(["image", "rm", &image])
                .output()
                .is_ok_and(|out| out.status.success());
        }
        let left = says(
            &self.docker,
            &[
                "image",
                "ls",
                "-q",
                "--filter",
                "label=app.hornhoof.e2e=check-project",
            ],
        );
        gone && left.is_empty()
    }

    fn entry(&self, task: &str) -> Entry {
        let store = Store::new(self.data("data"), DEFAULT_QUOTA_BYTES)
            .for_slice(SLICE_ID)
            .unwrap();
        load(&store).ok().unwrap().copies[task].clone()
    }

    /// The file of runs of a task, as the binary wrote it.
    fn run_file(&self, task: &str) -> Value {
        let path = self
            .data("data")
            .join(format!("task-copies/check-runs/{task}.json"));
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
    }
}

impl Drop for Lab {
    /// On the way out of a failed test too: what the checks left, and the images.
    fn drop(&mut self) {
        let mine = format!("label=app.hornhoof.instance={}", self.instance);
        for (kind, list) in [
            (
                "container",
                vec!["ps", "-a", "-q", "--no-trunc", "--filter", mine.as_str()],
            ),
            (
                "volume",
                vec!["volume", "ls", "-q", "--filter", mine.as_str()],
            ),
        ] {
            let out = Command::new(&self.docker).args(list).output();
            for name in out.iter().flat_map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            }) {
                let args: Vec<&str> = if kind == "container" {
                    vec!["rm", "-f", "-v", &name]
                } else {
                    vec!["volume", "rm", "-f", &name]
                };
                let _ = Command::new(&self.docker).args(args).output();
            }
        }
        let _ = self.remove_images();
    }
}

// ── the routes, as the owner calls them ────────────────────────────────────────────────────────

async fn post(lab: &Lab, uri: &str) -> (StatusCode, Value) {
    lab.rig
        .call(Method::POST, uri, Some(access(true, false)))
        .await
}

async fn get(lab: &Lab, uri: &str) -> Value {
    lab.rig
        .call(Method::GET, uri, Some(access(true, false)))
        .await
        .1
}

/// What the review says of a task's head (the stand-in answers one task at a time).
fn reviewed(lab: &Lab, task: &str) {
    let head = lab.heads.borrow()[task].clone();
    *lab.rig.review.lock().unwrap() =
        json!({ "outcome": "valid", "reviewerId": "r", "commit": head });
}

async fn state(lab: &Lab, task: &str) -> String {
    let listed = get(lab, "/").await;
    listed["copies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["taskId"] == task)
        .unwrap_or_else(|| panic!("{task} is not listed: {listed}"))["checkRun"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// A task with its copy, its work (one file), handed in and checked by the built-in check: the head.
async fn ready(lab: &Lab, task: &str, file: &str) {
    let world = &lab.rig.world;
    if task != "t1" {
        lab.rig.others.lock().unwrap().push(world.target(task));
    }
    assert_eq!(
        post(lab, &format!("/{task}/prepare")).await.0,
        StatusCode::CREATED
    );
    commit(
        &world.place.root().join("copies").join(task),
        file,
        "work\n",
        &format!("Work of {task}"),
    );
    let head = hand_in(world, &world.target(task));
    lab.heads.borrow_mut().insert(task.to_owned(), head);
    assert_eq!(post(lab, &format!("/{task}/check")).await.0, StatusCode::OK);
}

/// The merge of a task into the base of the mirror: its commit.
async fn integrate_task(lab: &Lab, task: &str) -> String {
    reviewed(lab, task);
    let (status, body) = post(lab, &format!("/{task}/integrate")).await;
    assert_eq!(status, StatusCode::OK, "{task}: {body}");
    body["integrated"]["commit"].as_str().unwrap().to_owned()
}

fn told(lab: &Lab) -> Vec<Value> {
    lab.rig.told.lock().unwrap().clone()
}

fn told_checks(lab: &Lab, task: &str) -> Vec<Value> {
    told(lab)
        .into_iter()
        .filter(|v| v["taskId"] == task && v.get("checks").is_some())
        .collect()
}

fn told_sent(lab: &Lab, task: &str) -> Vec<Value> {
    told(lab)
        .into_iter()
        .filter(|v| v["taskId"] == task && v.get("sent").is_some())
        .collect()
}

/// Whether the commit is in the remote repository (a bare one: `cat-file -e` says by its exit).
fn remote_has(lab: &Lab, commit: &str) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(&lab.rig.world.remote)
        .args(["cat-file", "-e", commit])
        .status()
        .unwrap()
        .success()
}

fn remote_main(lab: &Lab) -> String {
    lab.rig.world.remote_main()
}

fn is_ancestor(lab: &Lab, older: &str, newer: &str) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(lab.rig.world.place.root().join("mirrors/dept-1/shop.git"))
        .args(["merge-base", "--is-ancestor", older, newer])
        .status()
        .unwrap()
        .success()
}

/// Somebody else's work on the remote as it is (their clone is brought up to it first).
fn their_push(lab: &Lab) -> String {
    let other = &lab.rig.world.other;
    sh(other, &["pull", "-q", "--ff-only", "origin", "main"]);
    let theirs = commit(other, "theirs.txt", "theirs\n", "Their work");
    sh(other, &["push", "-q", "origin", "main"]);
    theirs
}

fn keys(value: &Value) -> Vec<&str> {
    let mut keys: Vec<&str> = value
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    keys
}

/// One check by the real launcher: it ended well and said what came of it.
fn launched(lab: &Lab, task: &str, said: &str) {
    let (ok, out) = lab.launcher(task);
    assert!(ok, "the launcher failed for {task}: {out}");
    assert!(out.contains(said), "{task}: {out}");
    assert!(
        out.contains(&format!("task {task} ")) && out.contains("The server has the result."),
        "{out}"
    );
    lab.assert_clean();
}

fn lead() {
    let mut lab = Lab::new();
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(story(&lab));
    assert!(lab.remove_images(), "an image of the test is left");
    std::fs::write(lab.scene.join("passed"), b"").unwrap();
}

/// The send of a task, as the owner asks for it: the status and the body.
async fn send_it(lab: &Lab, task: &str) -> (StatusCode, Value) {
    reviewed(lab, task);
    post(lab, &format!("/{task}/send")).await
}

async fn deliver_it(lab: &Lab, task: &str) -> (StatusCode, Value) {
    reviewed(lab, task);
    post(lab, &format!("/{task}/deliver")).await
}

fn code(answer: &(StatusCode, Value)) -> (u16, Option<&str>) {
    (answer.0.as_u16(), answer.1["code"].as_str())
}

async fn story(lab: &Lab) {
    // ── 1. two tasks integrated; the first goes out alone, with the receipt of its own run ─────
    ready(lab, "t1", "t1.txt").await;
    ready(lab, "t2", "t2.txt").await;
    let m1 = integrate_task(lab, "t1").await;
    let m2 = integrate_task(lab, "t2").await;
    assert!(
        is_ancestor(lab, &m1, &m2),
        "the merge of t2 is made on a base that has the merge of t1"
    );
    assert_eq!(state(lab, "t1").await, "none");
    launched(lab, "t1", "has passed");
    assert_eq!(state(lab, "t1").await, "waits");
    // The same finish again is handled; another result for the same run is refused (the contract: 0 and 3).
    let file = lab.run_file("t1");
    let (run1, commit1) = (
        file["run"].as_str().unwrap().to_owned(),
        file["commit"].as_str().unwrap().to_owned(),
    );
    assert_eq!(commit1, m1);
    assert_eq!(lab.binary(&["finish", "t1", &run1, &m1, "passed"]).0, 0);
    assert_eq!(lab.binary(&["finish", "t1", &run1, &m1, "failed"]).0, 3);
    let answer = deliver_it(lab, "t1").await;
    assert_eq!(
        (answer.0, answer.1["outcome"].as_str()),
        (StatusCode::OK, Some("delivered")),
        "{}",
        answer.1
    );
    let said = told_checks(lab, "t1");
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(keys(&said[0]), ["checks", "taskId"]);
    assert_eq!(
        keys(&said[0]["checks"]),
        ["at", "commit", "result", "run", "seq"]
    );
    assert_eq!(said[0]["checks"]["commit"], m1.as_str());
    assert_eq!(said[0]["checks"]["run"], run1.as_str());
    assert_eq!(said[0]["checks"]["result"], "passed");
    assert_eq!(state(lab, "t1").await, "delivered:passed");
    let answer = send_it(lab, "t1").await;
    assert_eq!(answer.0, StatusCode::OK, "{}", answer.1);
    assert_eq!(
        remote_main(lab),
        m1,
        "the remote holds exactly the merge of t1"
    );
    assert!(
        !remote_has(lab, &m2),
        "the merge of t2 is not in the remote"
    );
    let t1 = lab.entry("t1");
    assert_eq!(t1.sent.as_ref().unwrap().commit, m1);
    assert_eq!(t1.checks.as_ref().unwrap().run, run1);
    assert_eq!(told_sent(lab, "t1").len(), 1);

    // ── 2. t2: its receipt of round 1 is delivered, then somebody else's work moves the remote: the send is
    //       refused, the task is integrated again (round 2), the old receipt opens nothing, a new run does ──
    launched(lab, "t2", "has passed");
    assert_eq!(state(lab, "t2").await, "waits");
    let answer = deliver_it(lab, "t2").await;
    assert_eq!(answer.1["outcome"], "delivered", "{}", answer.1);
    let run_a = lab.run_file("t2")["run"].as_str().unwrap().to_owned();
    assert_eq!(
        (
            lab.entry("t2").round,
            lab.entry("t2").checks.unwrap().commit
        ),
        (1, m2.clone())
    );
    let theirs = their_push(lab);
    assert_eq!(remote_main(lab), theirs);
    let answer = send_it(lab, "t2").await;
    assert_eq!(code(&answer), (409, Some("remote_moved")), "{}", answer.1);
    assert_eq!(remote_main(lab), theirs, "nothing went out");
    assert_eq!(post(lab, "/t2/prepare").await.0, StatusCode::OK);
    let m2b = integrate_task(lab, "t2").await;
    assert_ne!(m2b, m2);
    assert_eq!(lab.entry("t2").round, 2);
    assert!(is_ancestor(lab, &theirs, &m2b) && is_ancestor(lab, &m1, &m2b));
    assert_eq!(state(lab, "t2").await, "refused:receipt_stale");
    let answer = deliver_it(lab, "t2").await;
    assert_eq!(code(&answer), (409, Some("receipt_stale")), "{}", answer.1);
    let answer = send_it(lab, "t2").await;
    assert_eq!(code(&answer), (409, Some("receipt_stale")), "{}", answer.1);
    assert_eq!(remote_main(lab), theirs);
    launched(lab, "t2", "has passed");
    let file = lab.run_file("t2");
    let run_b = file["run"].as_str().unwrap().to_owned();
    assert_ne!(run_b, run_a, "a new run");
    assert_eq!(
        (file["seq"].as_u64(), file["commit"].as_str()),
        (Some(2), Some(m2b.as_str()))
    );
    assert_eq!(state(lab, "t2").await, "waits");
    assert_eq!(deliver_it(lab, "t2").await.1["outcome"], "delivered");
    let answer = send_it(lab, "t2").await;
    assert_eq!(answer.0, StatusCode::OK, "{}", answer.1);
    assert_eq!(
        remote_main(lab),
        m2b,
        "the remote holds the new merge of t2, on their work and t1's"
    );
    let t2 = lab.entry("t2");
    let checks = t2.checks.as_ref().unwrap();
    assert_eq!(
        (checks.run.as_str(), checks.commit.as_str(), checks.round),
        (run_b.as_str(), m2b.as_str(), 2)
    );
    assert_eq!(t2.sent.as_ref().unwrap().commit, m2b);
    assert_ne!(checks.run, run1, "not the run of t1");
    let said = told_checks(lab, "t2");
    assert_eq!(said.len(), 2, "{said:?}");
    assert_eq!(
        (
            said[0]["checks"]["seq"].clone(),
            said[0]["checks"]["commit"].clone()
        ),
        (json!(1), json!(m2))
    );
    assert_eq!(
        (
            said[1]["checks"]["seq"].clone(),
            said[1]["checks"]["commit"].clone()
        ),
        (json!(2), json!(m2b))
    );

    // ── 3. the other task goes first: its merge carries the first one's, which stays without its receipt ──
    ready(lab, "t5", "t5.txt").await;
    ready(lab, "t6", "t6.txt").await;
    let m5 = integrate_task(lab, "t5").await;
    let m6 = integrate_task(lab, "t6").await;
    assert!(is_ancestor(lab, &m5, &m6));
    launched(lab, "t6", "has passed");
    assert_eq!(deliver_it(lab, "t6").await.1["outcome"], "delivered");
    let answer = send_it(lab, "t6").await;
    assert_eq!(answer.0, StatusCode::OK, "{}", answer.1);
    assert_eq!(remote_main(lab), m6);
    assert!(remote_has(lab, &m5), "the merge of t5 went out under t6's");
    // t5 has no receipt: it is not let through, and nothing of it is recorded or told as sent.
    let answer = send_it(lab, "t5").await;
    assert_eq!(
        code(&answer),
        (409, Some("tests_unconfirmed")),
        "{}",
        answer.1
    );
    assert!(lab.entry("t5").sent.is_none());
    assert!(told_sent(lab, "t5").is_empty());
    launched(lab, "t5", "has passed");
    assert_eq!(deliver_it(lab, "t5").await.1["outcome"], "delivered");
    let answer = send_it(lab, "t5").await;
    assert_eq!(answer.0, StatusCode::OK, "{}", answer.1);
    assert_eq!(
        remote_main(lab),
        m6,
        "nothing moved: it was in the remote already"
    );
    let (t5, t6) = (lab.entry("t5"), lab.entry("t6"));
    assert!(t5.sent.is_some());
    let (c5, c6) = (t5.checks.unwrap(), t6.checks.unwrap());
    assert_eq!(c5.commit, m5, "t5 is sent with its own checks");
    assert_ne!(
        (c5.run, c5.commit),
        (c6.run, c6.commit),
        "not the checks of t6"
    );

    // ── 4. a project whose tests fail: delivered, and it opens nothing ────────────────────────────
    ready(lab, "t3", "fail.flag").await;
    integrate_task(lab, "t3").await;
    launched(lab, "t3", "has failed");
    assert_eq!(deliver_it(lab, "t3").await.1["outcome"], "delivered");
    assert_eq!(state(lab, "t3").await, "delivered:failed");
    let before = remote_main(lab);
    let answer = send_it(lab, "t3").await;
    assert_eq!(
        code(&answer),
        (409, Some("tests_unconfirmed")),
        "{}",
        answer.1
    );
    assert_eq!(remote_main(lab), before);

    // ── 5. a project that does not end in its time: killed at its time (the header's ten seconds, the unpacking in them), removed by its ID, its volume gone ────
    lab.rules(10);
    ready(lab, "t4", "sleep.flag").await;
    integrate_task(lab, "t4").await;
    let started = std::time::Instant::now();
    launched(lab, "t4", "did not end in its time");
    assert!(started.elapsed() >= std::time::Duration::from_secs(10));
    assert_eq!(deliver_it(lab, "t4").await.1["outcome"], "delivered");
    assert_eq!(state(lab, "t4").await, "delivered:timeout");
    let answer = send_it(lab, "t4").await;
    assert_eq!(
        code(&answer),
        (409, Some("tests_unconfirmed")),
        "{}",
        answer.1
    );
    lab.assert_clean();
}
