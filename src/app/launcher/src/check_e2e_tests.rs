//! F07 10c: a check on a real docker. Ignored: it is run only by the command below
//! (`HORNHOOF_DOCKER_E2E=1 HORNHOOF_E2E_IMAGE=<a local image> cargo test -p hornhoof-launcher check_e2e --
//! --ignored --nocapture`), and without the variables it FAILS, never passes silently.
//!
//! The real `check_flow::run` and `sweep`, the real docker (all of its calls but two), real containers and a real
//! volume. The two calls that are not docker's are the server's `check-project start` and `finish`: a script
//! (`docker-wrap`) gives the header and the archive that the test made and writes the line of `finish` to a file.
//! The server itself is the other test's (`check_bridge`, task-copies). No network, no pull: the image is the one
//! given, by its local ID, and the project's image is built from it with `--network=none`.
use super::*;
use crate::check_cmd::Real;
use crate::docker::RealDocker;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;

fn need(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| {
        panic!("{name} is not set: this test is run only as the command of the check says (its header says how)")
    })
}

fn is_id(text: &str) -> bool {
    text.strip_prefix("sha256:").is_some_and(|hex| {
        hex.len() == 64 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

/// A call of the real docker that must work: its answer, trimmed.
fn docker_says(real: &RealDocker, args: &[&str]) -> String {
    let out = Command::new(&real.path).args(args).output().unwrap();
    assert!(
        out.status.success(),
        "docker {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

const WRAP: &str = r#"#!/bin/sh
D='@D@'
if [ "$1" = exec ] && [ "$2" = '@INSTANCE@' ] && [ "$3" = /app/app-server ] && [ "$4" = check-project ]; then
  case "$5" in
    start) cat "$D/start.out"; exit 0 ;;
    finish) echo "$*" >> "$D/finish.log"; exit 0 ;;
  esac
  exit 97
fi
exec '@REAL@' "$@"
"#;

/// The steps of the project that sees everything, in the order they are made, each with the exit code that says
/// which one failed: (code, what it proves, the shell test; the step fails when the test is false). The script of
/// the project is made from this table (`sees_everything`), and the message of a failed assert is read from it
/// (`why`): one source, so that a failed run tells the captain which wall is not as it must be without reading
/// the code. There is no `set -e`: every step has a code of its own, and the first that fails ends the script.
/// The network is looked at by what it does, never by the names of the interfaces: 18 (what the wall means, in
/// short), 19 nothing but `lo` is up (state and the flag UP), 26 no address but `lo`'s, 27 no route but `lo`'s, 28
/// the loopback answers "Connection refused" (lo works, nothing listens on port 1), 29 a TEST-NET address answers
/// "Network is unreachable" (no route at all, so the kernel refuses at once and no packet goes anywhere). 19 was a
/// list of names (only `lo`); it is replaced by the decision of the captain after the run on Docker Desktop: the
/// kernel there makes tunnel devices (`tunl0`, `ip6tnl0`, `sit0`, ...) in every new network space, down, with no
/// address and no route. The isolation is not changed: the check's container has `--network none` (the launcher's
/// list and its audit), and the test that the table is made so is an ordinary one. 20 to 25 keep their codes.
const STEPS: [(i32, &str, &str); 19] = [
    (
        11,
        "the file of the archive is seen (marker.txt)",
        r#"test "$(cat marker.txt)" = from-the-archive"#,
    ),
    (12, "the user is 65532", r#"test "$(id -u)" = 65532"#),
    (13, "the group is 65532", r#"test "$(id -g)" = 65532"#),
    (14, "the working folder is /src", r#"test "$(pwd)" = /src"#),
    (15, "HOME is /tmp", r#"test "$HOME" = /tmp"#),
    (
        16,
        "no capability is held (CapEff 0)",
        r#"grep -q '^CapEff:[[:space:]]*0000000000000000$' /proc/self/status"#,
    ),
    (
        17,
        "no new privileges (NoNewPrivs 1)",
        r#"grep -q '^NoNewPrivs:[[:space:]]*1$' /proc/self/status"#,
    ),
    (
        18,
        "no network: no interface but lo is up, no route, no address but lo's",
        "net_quiet",
    ),
    (
        19,
        "nothing is up but lo (the state is not up and the flag UP is off, for every interface)",
        "nothing_up_but_lo",
    ),
    (
        26,
        "no address but lo's (IPv6 list, IPv4 table, and `ip` when the image has it)",
        "no_addresses_but_lo",
    ),
    (
        27,
        "no route but lo's (IPv4 table has only its header, IPv6 only lo)",
        "no_routes_but_lo",
    ),
    (
        28,
        "loopback: 127.0.0.1 port 1 is refused (lo works, nothing listens)",
        "tcp_says 127.0.0.1 1 'Connection refused'",
    ),
    (
        29,
        "TEST-NET: 192.0.2.1 port 9 is unreachable (no route; nothing is sent)",
        "tcp_says 192.0.2.1 9 'Network is unreachable'",
    ),
    (
        20,
        "no docker socket (/var/run/docker.sock)",
        "test ! -e /var/run/docker.sock",
    ),
    (21, "/etc is read-only", "! touch /etc/x 2>/dev/null"),
    (22, "/usr is read-only", "! touch /usr/x 2>/dev/null"),
    (23, "/tmp is writable", "touch /tmp/ok"),
    (24, "/src is writable", "touch /src/ok"),
    (
        25,
        "twenty megabytes of output can be written",
        "(yes | head -c 20000000)",
    ),
];

/// The shell functions of the network steps, from /proc and /sys only where that can be (no tool that a small image
/// may lack), and `bash` with `timeout` for the two that reach for an address: a missing one makes the step fail with
/// its own code, never pass.
const NET_FUNCTIONS: &str = r#"net_quiet() {
  for f in /sys/class/net/*; do
    [ "${f##*/}" = lo ] && continue
    [ "$(cat "$f/operstate" 2>/dev/null)" = up ] && return 1
  done
  [ "$(wc -l < /proc/net/route)" -le 1 ] || return 1
  if grep -qv ' lo$' /proc/net/if_inet6 2>/dev/null; then return 1; fi
  if grep -B1 'host LOCAL' /proc/net/fib_trie 2>/dev/null | grep -e '|--' | grep -qv ' 127\.'; then return 1; fi
  return 0
}
nothing_up_but_lo() {
  for f in /sys/class/net/*; do
    [ -d "$f" ] || continue
    [ "${f##*/}" = lo ] && continue
    [ "$(cat "$f/operstate" 2>/dev/null)" = up ] && return 1
    flags=$(cat "$f/flags" 2>/dev/null) || return 1
    case "$flags" in 0x*) ;; *) return 1 ;; esac
    [ $((flags & 1)) -eq 0 ] || return 1
  done
  return 0
}
no_addresses_but_lo() {
  if grep -qv ' lo$' /proc/net/if_inet6 2>/dev/null; then return 1; fi
  if grep -B1 'host LOCAL' /proc/net/fib_trie 2>/dev/null | grep -e '|--' | grep -qv ' 127\.'; then return 1; fi
  if command -v ip >/dev/null 2>&1; then
    if ip -o addr 2>/dev/null | grep -qv '^[0-9][0-9]*: lo '; then return 1; fi
  fi
  return 0
}
no_routes_but_lo() {
  [ "$(wc -l < /proc/net/route)" -le 1 ] || return 1
  if [ -r /proc/net/ipv6_route ] && grep -qv ' lo$' /proc/net/ipv6_route 2>/dev/null; then return 1; fi
  return 0
}
tcp_says() {
  command -v bash >/dev/null 2>&1 || return 1
  said=$(LC_ALL=C timeout 5 bash -c "exec 3<>/dev/tcp/$1/$2" 2>&1)
  case "$said" in *"$3"*) return 0 ;; esac
  return 1
}
"#;

fn sees_everything() -> String {
    let mut script = String::from(NET_FUNCTIONS);
    for (code, _, test) in STEPS {
        script.push_str(&format!("{test} || exit {code}\n"));
    }
    script.push_str("exit 0\n");
    script
}

/// The line of the table a failed step belongs to, from the notes of the check ("… ended with exit N.").
fn why(notes: &[String]) -> String {
    let code = notes.iter().find_map(|note| {
        note.strip_prefix("The project's check ended with exit ")
            .and_then(|rest| rest.strip_suffix('.'))
            .and_then(|n| n.parse::<i32>().ok())
    });
    match code {
        Some(code) => match STEPS.iter().find(|(c, _, _)| *c == code) {
            Some((c, what, _)) => format!("step {c} - {what}"),
            None => format!("exit {code}, not a step of the table"),
        },
        None => "no exit code was said".to_owned(),
    }
}

fn files(script: &str) -> [(&str, &str); 2] {
    [("marker.txt", "from-the-archive"), ("run-tests.sh", script)]
}

struct Lab {
    dir: PathBuf,
    real: RealDocker,
    wrapped: RealDocker,
    instance: String,
    nonce: String,
    base_id: String,
    tag: String,
    /// Whether the build had to take the base by a local tag (so that the tag is ours to remove).
    tag_made: bool,
    project_image: String,
    n: u32,
}

impl Lab {
    fn new() -> Lab {
        assert_eq!(
            need("HORNHOOF_DOCKER_E2E"),
            "1",
            "HORNHOOF_DOCKER_E2E must be 1"
        );
        let reference = need("HORNHOOF_E2E_IMAGE");
        let real = RealDocker::find().unwrap();
        let base_id = docker_says(
            &real,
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
        let instance = format!("hornhoof-e2echeck{nonce}");
        let dir = std::env::temp_dir().join(format!("hornhoof-check-e2e-{nonce}"));
        std::fs::create_dir_all(dir.join("ctx")).unwrap();
        let wrapper = dir.join("docker-wrap");
        std::fs::write(
            &wrapper,
            WRAP.replace("@D@", dir.to_str().unwrap())
                .replace("@INSTANCE@", &instance)
                .replace("@REAL@", real.path.to_str().unwrap()),
        )
        .unwrap();
        std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut lab = Lab {
            dir,
            wrapped: RealDocker { path: wrapper },
            real,
            instance,
            tag: format!("hornhoof-e2e-base:{nonce}"),
            nonce,
            base_id,
            tag_made: false,
            project_image: String::new(),
            n: 0,
        };
        lab.project_image = lab.build();
        lab
    }

    /// The image of the test project, from the base by its ID; if the builder cannot take a bare ID, from a tag
    /// of the same local image (`docker tag` pulls nothing).
    fn build(&mut self) -> String {
        let ctx = self.dir.join("ctx");
        std::fs::write(
            ctx.join("Dockerfile"),
            include_str!("../tests/data/check-image/Dockerfile"),
        )
        .unwrap();
        let docker = self.real.path.clone();
        let build = |base: &str| {
            Command::new(&docker)
                .args([
                    "build",
                    "--pull=false",
                    "--network=none",
                    "-q",
                    "--build-arg",
                    &format!("BASE={base}"),
                ])
                .arg(&ctx)
                .output()
                .unwrap()
        };
        let mut out = build(&self.base_id);
        if !out.status.success() {
            docker_says(&self.real, &["tag", &self.base_id, &self.tag]);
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

    /// One check of a test project: its files, its command, its time, its image; what came of it and the line
    /// the server was handed.
    fn check(
        &mut self,
        files: &[(&str, &str)],
        argv: &[&str],
        timeout: u32,
        image: &str,
    ) -> (Done, String) {
        self.n += 1;
        let project = self.dir.join(format!("project-{}", self.n));
        std::fs::create_dir_all(&project).unwrap();
        for (name, text) in files {
            std::fs::write(project.join(name), text).unwrap();
        }
        let tar = self.dir.join(format!("project-{}.tar", self.n));
        let names: Vec<&str> = files.iter().map(|f| f.0).collect();
        let made = Command::new("tar")
            .arg("-cf")
            .arg(&tar)
            .arg("-C")
            .arg(&project)
            .args(&names)
            .status()
            .unwrap();
        assert!(made.success());
        let run = format!("{}{:024x}", self.nonce, self.n);
        let head = serde_json::json!({
            "run": run,
            "commit": "b2".repeat(20),
            "image": image,
            "argv": argv,
            "timeout": timeout
        });
        let mut start = format!("{head}\n").into_bytes();
        start.extend(std::fs::read(&tar).unwrap());
        std::fs::write(self.dir.join("start.out"), start).unwrap();
        let _ = std::fs::remove_file(self.dir.join("finish.log"));
        let clock = Real::new();
        let with = Check {
            d: &self.wrapped,
            instance: &self.instance,
            image_id: &self.base_id,
            clock: &clock,
            hold_wait: Duration::from_secs(120),
            archive_cap: 256 * 1024 * 1024,
        };
        let done = run_check(&with);
        let finish = std::fs::read_to_string(self.dir.join("finish.log")).unwrap_or_default();
        assert_eq!(finish.lines().count(), 1, "finish exactly once: {finish:?}");
        self.assert_clean();
        (done, finish.trim().to_owned())
    }

    /// Nothing of this instance's is left: no container, no volume.
    fn assert_clean(&self) {
        let mine = format!("label=app.hornhoof.instance={}", self.instance);
        let containers = docker_says(
            &self.real,
            &["ps", "-a", "-q", "--no-trunc", "--filter", &mine],
        );
        assert_eq!(containers, "", "containers left");
        let volumes = docker_says(&self.real, &["volume", "ls", "-q", "--filter", &mine]);
        assert_eq!(volumes, "", "volumes left");
    }
}

fn run_check(with: &Check) -> Done {
    super::run(with, "t1").expect("a run was issued")
}

impl Lab {
    /// Takes away what the test made in the image store: the project's image and, if there was one, the tag of
    /// the base (an untagging: the base image itself, the one given, is never touched). `false` when something
    /// of ours is left.
    fn remove_images(&mut self) -> bool {
        let mut gone = true;
        let mut names = Vec::new();
        if !self.project_image.is_empty() {
            names.push(std::mem::take(&mut self.project_image));
        }
        if self.tag_made {
            self.tag_made = false;
            names.push(self.tag.clone());
        }
        for image in names {
            let removed = Command::new(&self.real.path)
                .args(["image", "rm", &image])
                .output()
                .is_ok_and(|out| out.status.success());
            gone &= removed;
        }
        let left = docker_says(
            &self.real,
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
}

impl Drop for Lab {
    /// On the way out, even of a failed test: what an earlier check left, and the images.
    fn drop(&mut self) {
        let clock = Real::new();
        let with = Check {
            d: &self.wrapped,
            instance: &self.instance,
            image_id: &self.base_id,
            clock: &clock,
            hold_wait: Duration::from_secs(1),
            archive_cap: 1,
        };
        let _ = sweep(&with);
        let _ = self.remove_images();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The network steps of the project, over the table alone (no docker): nothing is looked at by the name of an
/// interface (the kernel of Docker Desktop makes tunnel devices in every new network space, which no wall of ours
/// forbids), what is looked at is what is UP, what has an address or a route, and what can be reached; the one
/// address in the script that is not loopback is TEST-NET (192.0.2.1), which no real host has.
#[test]
fn the_network_steps_are_about_what_is_up_and_reachable_and_name_no_interface() {
    let script = sees_everything();
    assert!(
        !script.contains("ls /sys/class/net"),
        "no step compares the names of the interfaces"
    );
    let codes: Vec<i32> = STEPS.iter().map(|step| step.0).collect();
    let mut once = codes.clone();
    once.sort_unstable();
    once.dedup();
    assert_eq!(once.len(), codes.len(), "a code is used once: {codes:?}");
    let step = |code: i32| {
        STEPS
            .iter()
            .find(|step| step.0 == code)
            .unwrap_or_else(|| panic!("no step {code}"))
    };
    assert!(
        step(19).1.contains("nothing is up but lo"),
        "{}",
        step(19).1
    );
    for (code, word) in [
        (26, "address"),
        (27, "route"),
        (28, "loopback"),
        (29, "TEST-NET"),
    ] {
        assert!(step(code).1.contains(word), "{code}: {}", step(code).1);
    }
    // The steps that were there keep their codes: none is reused for the new ones.
    for (code, word) in [
        (20, "docker socket"),
        (21, "/etc"),
        (22, "/usr"),
        (23, "/tmp"),
        (24, "/src"),
        (25, "twenty megabytes"),
    ] {
        assert!(step(code).1.contains(word), "{code}: {}", step(code).1);
    }
    // Every dotted address the script names: loopback and TEST-NET, nothing else (no real host, no DNS name).
    let mut named: Vec<&str> = script
        .split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .filter(|word| word.split('.').count() == 4 && word.split('.').all(|part| !part.is_empty()))
        .collect();
    named.sort_unstable();
    named.dedup();
    assert_eq!(named, ["127.0.0.1", "192.0.2.1"]);
    // And the launcher's side stays: the check's container has no network at all.
    let head = crate::check_head::Head {
        run: "a1".repeat(16),
        commit: "b2".repeat(20),
        image: format!("sha256:{}", "c3".repeat(32)),
        argv: vec!["sh".into(), "run-tests.sh".into()],
        timeout: 60,
    };
    let list = crate::check_box::run_args(&head, "hornhoof-e2echeck1").unwrap();
    assert!(
        list.windows(2).any(|pair| pair == ["--network", "none"]),
        "{list:?}"
    );
}

#[test]
#[ignore = "needs Docker: HORNHOOF_DOCKER_E2E=1 HORNHOOF_E2E_IMAGE=<local image> cargo test -p hornhoof-launcher check_e2e -- --ignored --nocapture"]
fn check_e2e() {
    let mut lab = Lab::new();
    let image = lab.project_image.clone();
    let sh = ["sh", "run-tests.sh"];
    let ends = |line: &str, result: &str| {
        line.ends_with(&format!(" {result}")) && line.contains("check-project finish t1 ")
    };

    // The project sees its files, is 65532 with no capability, has no network, no socket, no write but /src and
    // /tmp, and may print twenty megabytes that nobody reads: passed.
    let (done, line) = lab.check(&files(&sees_everything()), &sh, 120, &image);
    assert_eq!(
        (done.result, done.handed),
        ("passed", true),
        "{} ({:?})",
        why(&done.notes),
        done.notes
    );
    assert!(ends(&line, "passed"), "{line}");

    // Its own failure is a failure.
    let (done, line) = lab.check(&files("exit 3"), &sh, 120, &image);
    assert_eq!(done.result, "failed");
    assert!(ends(&line, "failed"), "{line}");

    // A check that goes on is killed at its time, removed, and its volume with it.
    let started = std::time::Instant::now();
    let (done, line) = lab.check(&files("sleep 600"), &sh, 3, &image);
    assert_eq!(done.result, "timeout");
    assert!(ends(&line, "timeout"), "{line}");
    assert!(started.elapsed() < Duration::from_secs(120));

    // A program that is not there is an error and not a failure.
    let (done, line) = lab.check(&files(""), &["/no/such/program"], 30, &image);
    assert_eq!(done.result, "error");
    assert!(ends(&line, "error"), "{line}");

    // An image that is not there (and is never pulled) is an error.
    let absent = format!("sha256:{}", "e1".repeat(32));
    let (done, line) = lab.check(&files(""), &sh, 30, &absent);
    assert_eq!(done.result, "error");
    assert!(ends(&line, "error"), "{line}");

    // What an earlier check left is taken away by the sweep, by ID and by name, and nothing else is.
    let run = format!("{}{:024x}", lab.nonce, 999);
    let labels = [
        format!("app.hornhoof.check-hold={run}"),
        format!("app.hornhoof.instance={}", lab.instance),
    ];
    let volume = format!("hornhoof-check-{run}");
    docker_says(
        &lab.real,
        &[
            "volume",
            "create",
            "--label",
            &labels[0].replace("-hold", ""),
            "--label",
            &labels[1],
            &volume,
        ],
    );
    docker_says(
        &lab.real,
        &[
            "create",
            "--pull",
            "never",
            "--label",
            &labels[0],
            "--label",
            &labels[1],
            &lab.base_id,
            "sleep",
            "1",
        ],
    );
    let clock = Real::new();
    let with = Check {
        d: &lab.wrapped,
        instance: &lab.instance,
        image_id: &lab.base_id,
        clock: &clock,
        hold_wait: Duration::from_secs(1),
        archive_cap: 1,
    };
    assert_eq!(sweep(&with), Vec::<String>::new());
    lab.assert_clean();

    // Nothing of the test stays in the image store (the base image, which is the given one, is not ours).
    assert!(lab.remove_images(), "an image of the test is left");
}
