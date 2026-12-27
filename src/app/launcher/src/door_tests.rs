//! The door of machines: what is carried to the arguments of `docker run`, and what is refused. No docker
//! and no socket: a stand-in answers for docker, the probe of the port is a function of the test.
use super::*;
use crate::docker::Docker;
use crate::lifecycle::run_args;
use crate::limits::Limits;
use std::os::unix::process::ExitStatusExt;
use std::process::{ExitStatus, Output};
use std::sync::Mutex;

const APP: &str = "/app/app-server";
const ENV_WITH_DOOR: &str = "HORNHOOF_DOOR_ADDR=10.0.0.5\nHORNHOOF_DOOR_PORT=47100";

fn door(addr: &str, port: u16) -> Door {
    Door {
        addr: addr.parse().unwrap(),
        port,
    }
}

fn output(code: i32, stdout: &str) -> Output {
    Output {
        status: ExitStatus::from_raw(code << 8),
        stdout: stdout.as_bytes().to_vec(),
        stderr: Vec::new(),
    }
}

/// A docker that answers three questions and records every one it is asked.
struct Fake {
    info: &'static str,
    env: &'static str,
    said: (i32, &'static str),
    calls: Mutex<Vec<Vec<String>>>,
}

impl Fake {
    fn new(info: &'static str, env: &'static str, said: (i32, &'static str)) -> Self {
        Self {
            info,
            env,
            said,
            calls: Mutex::new(Vec::new()),
        }
    }

    fn calls(&self) -> Vec<Vec<String>> {
        self.calls.lock().unwrap().clone()
    }
}

impl Docker for Fake {
    fn run(&self, args: &[&str]) -> std::io::Result<Output> {
        self.calls
            .lock()
            .unwrap()
            .push(args.iter().map(|s| (*s).to_owned()).collect());
        match args {
            ["info", "--format", _] => Ok(output(0, self.info)),
            ["container", "inspect", "--format", _, _] => Ok(output(0, self.env)),
            ["exec", _, APP, "machines", "door"] => Ok(output(self.said.0, self.said.1)),
            _ => Ok(output(1, "")),
        }
    }
}

/// A docker that answers nothing but a failure.
struct Silent;

impl Docker for Silent {
    fn run(&self, _args: &[&str]) -> std::io::Result<Output> {
        Ok(output(1, ""))
    }
}

fn host() -> HostInfo {
    HostInfo {
        cpus: 4,
        memory: 8_589_934_592,
    }
}

fn limits() -> Limits {
    Limits {
        cpu_pct: 50,
        ram_pct: 50,
        disk_gib: 20,
    }
}

/// The values after every `-p` of the arguments.
fn published(args: &[String]) -> Vec<&str> {
    args.windows(2)
        .filter(|w| w[0] == "-p")
        .map(|w| w[1].as_str())
        .collect()
}

fn has(args: &[String], wanted: &str) -> bool {
    args.iter().any(|a| a == wanted)
}

const LOOPBACK: &str = "127.0.0.1:20123:8080";

// ---------- the answer of the container ----------

#[test]
fn an_open_door_and_a_closed_one_are_read_and_nothing_else_is() {
    let open = r#"{"door":{"addr":"10.0.0.5","port":47100}}"#;
    assert_eq!(
        parse_decision(&format!("{open}\n")),
        Decision::Open(door("10.0.0.5", 47100))
    );
    assert_eq!(parse_decision("{\"door\":null}\n"), Decision::Closed);
    for bad in [
        "",
        "closed",
        "{}",
        r#"{"door":{"addr":"10.0.0.5"}}"#,
        r#"{"door":{"addr":"somewhere","port":47100}}"#,
        r#"{"door":{"addr":"10.0.0.5","port":70000}}"#,
        r#"{"door":null,"more":1}"#,
        "{\"door\":null}\n{\"door\":null}",
    ] {
        assert_eq!(parse_decision(bad), Decision::Unknown, "{bad:?}");
    }
}

// ---------- 1. only a private address, only from the decision ----------

#[test]
fn a_door_on_a_private_address_at_a_free_port_number_is_allowed() {
    assert!(check(&door("10.0.0.5", 47100)).is_ok());
    assert!(check(&door("10.255.0.1", 1024)).is_ok());
    assert!(check(&door("10.0.0.5", 65535)).is_ok());
}

#[test]
fn a_door_on_every_interface_a_public_address_or_a_system_port_is_refused() {
    for addr in ["0.0.0.0", "::", "192.0.2.5", "198.51.100.7", "127.0.0.1"] {
        assert!(check(&door(addr, 47100)).is_err(), "{addr}");
    }
    for port in [0, 80, 1023] {
        assert!(check(&door("10.0.0.5", port)).is_err(), "{port}");
    }
}

#[test]
fn a_run_publishes_one_port_outside_loopback_and_only_on_the_address_of_the_door() {
    let d = Fake::new("Ubuntu 24.04", "", (0, ""));
    let want = Want::Open(door("10.0.0.5", 47100));
    let flags = flags(&d, "hornhoof-trading", &want, &host(), true);
    let args = run_args(&limits(), &flags, "sha256:img", 20123);
    assert_eq!(published(&args), [LOOPBACK, "10.0.0.5:47100:47100"]);
    assert!(has(&args, "/tmp:rw,nosuid,nodev,exec,size=256m"));
    assert!(has(&args, "HORNHOOF_DOOR_ADDR=10.0.0.5"));
    assert!(has(&args, "HORNHOOF_DOOR_PORT=47100"));
    for p in published(&args) {
        assert!(!p.starts_with("0.0.0.0") && !p.starts_with("::"), "{p}");
    }
}

// ---------- 2. management stays on loopback ----------

#[test]
fn management_is_published_on_loopback_only_with_a_door_and_without() {
    let d = Fake::new("Ubuntu 24.04", "", (0, ""));
    for want in [Want::Close, Want::Open(door("10.0.0.5", 47100))] {
        let flags = flags(&d, "hornhoof-trading", &want, &host(), true);
        let args = run_args(&limits(), &flags, "sha256:img", 20123);
        assert_eq!(published(&args)[0], LOOPBACK, "{want:?}");
        assert_eq!(
            published(&args)
                .iter()
                .filter(|p| p.ends_with(":8080"))
                .count(),
            1,
            "{want:?}"
        );
    }
}

// ---------- 3. without a door there is none ----------

#[test]
fn without_a_door_nothing_is_published_but_loopback_and_no_door_variable_is_set() {
    let d = Fake::new("Ubuntu 24.04", ENV_WITH_DOOR, (0, ""));
    let flags = flags(&d, "hornhoof-trading", &Want::Close, &host(), true);
    let args = run_args(&limits(), &flags, "sha256:img", 20123);
    assert_eq!(published(&args), [LOOPBACK]);
    assert!(
        !args.iter().any(|a| a.starts_with("HORNHOOF_DOOR_")),
        "{args:?}"
    );
}

// ---------- 6. the door survives a new container ----------

#[test]
fn a_door_that_is_set_stays_when_the_container_is_made_again_for_new_limits() {
    let d = Fake::new("Ubuntu 24.04", ENV_WITH_DOOR, (0, ""));
    assert_eq!(
        current(&d, "hornhoof-trading"),
        Some(door("10.0.0.5", 47100))
    );
    let flags = flags(&d, "hornhoof-trading", &Want::Keep, &host(), true);
    let args = run_args(&limits(), &flags, "sha256:img", 20123);
    assert_eq!(published(&args), [LOOPBACK, "10.0.0.5:47100:47100"]);
    let none = Fake::new("Ubuntu 24.04", "", (0, ""));
    assert_eq!(current(&none, "hornhoof-trading"), None);
    let flags = super::flags(&none, "hornhoof-trading", &Want::Keep, &host(), true);
    assert_eq!(
        published(&run_args(&limits(), &flags, "sha256:img", 20123)),
        [LOOPBACK]
    );
}

// ---------- 7. the filter of the network follows the engine ----------

#[test]
fn the_filter_is_on_for_a_native_docker_on_linux_and_off_for_docker_desktop() {
    let want = Want::Open(door("10.0.0.5", 47100));
    let filter = |info: &'static str, linux: bool| {
        let d = Fake::new(info, "", (0, ""));
        let flags = flags(&d, "hornhoof-trading", &want, &host(), linux);
        let on = has(&flags, "HORNHOOF_DOOR_FILTER=1");
        let off = has(&flags, "HORNHOOF_DOOR_FILTER=0");
        assert!(on != off, "exactly one of the two: {flags:?}");
        on
    };
    assert!(filter("Ubuntu 24.04.1 LTS", true));
    assert!(!filter("Docker Desktop", true));
    assert!(!filter("Docker Desktop", false));
    assert!(
        !filter("Ubuntu 22.04", false),
        "a Linux machine behind a Mac or Windows host"
    );
}

#[test]
fn on_linux_a_docker_that_does_not_say_what_it_is_keeps_the_filter_on() {
    let d = Silent;
    let want = Want::Open(door("10.0.0.5", 47100));
    let on = flags(&d, "hornhoof-trading", &want, &host(), true);
    assert!(has(&on, "HORNHOOF_DOOR_FILTER=1"), "{on:?}");
    let elsewhere = flags(&d, "hornhoof-trading", &want, &host(), false);
    assert!(has(&elsewhere, "HORNHOOF_DOOR_FILTER=0"), "{elsewhere:?}");
}

// ---------- 10. the size of the docker is carried with and without a door ----------

#[test]
fn the_size_of_the_docker_is_in_the_run_with_a_door_and_without() {
    let d = Fake::new("Ubuntu 24.04", "", (0, ""));
    for want in [Want::Close, Want::Open(door("10.0.0.5", 47100))] {
        let flags = flags(&d, "hornhoof-trading", &want, &host(), true);
        let args = run_args(&limits(), &flags, "sha256:img", 20123);
        assert!(has(&args, "HORNHOOF_HOST_CPUS=4"), "{want:?}");
        assert!(has(&args, "HORNHOOF_HOST_MEMORY=8589934592"), "{want:?}");
    }
}

// ---------- 4 and 5. a refusal or no change leaves the container ----------

/// Runs one look at the decision. Gives what came of it, the wants the container was made with and the doors
/// that were tried on the host.
fn look(d: &Fake, probe: impl Fn(&Door) -> Result<(), String>) -> (Outcome, Vec<Want>, usize) {
    let tried = Mutex::new(0usize);
    let mut made = Vec::new();
    let outcome = sync(
        d,
        "hornhoof-trading",
        &|x| {
            *tried.lock().unwrap() += 1;
            probe(x)
        },
        &mut |want| {
            made.push(want);
            Ok(())
        },
    );
    let tried = *tried.lock().unwrap();
    (outcome, made, tried)
}

const OPEN: &str = r#"{"door":{"addr":"10.0.0.5","port":47100}}"#;

#[test]
fn a_decision_that_is_new_and_allowed_makes_the_container_once() {
    let d = Fake::new("Ubuntu", "", (0, OPEN));
    let (outcome, made, tried) = look(&d, |_| Ok(()));
    assert_eq!(outcome, Outcome::Applied);
    assert_eq!(made, [Want::Open(door("10.0.0.5", 47100))]);
    assert_eq!(tried, 1);
}

#[test]
fn a_door_that_is_refused_does_not_make_the_container_again() {
    for said in [
        r#"{"door":{"addr":"192.0.2.5","port":47100}}"#,
        r#"{"door":{"addr":"0.0.0.0","port":47100}}"#,
        r#"{"door":{"addr":"10.0.0.5","port":80}}"#,
    ] {
        let d = Fake::new("Ubuntu", "", (0, said));
        let (outcome, made, tried) = look(&d, |_| Ok(()));
        assert!(
            matches!(outcome, Outcome::Declined(_)),
            "{said}: {outcome:?}"
        );
        assert!(made.is_empty(), "{said}");
        assert_eq!(
            tried, 0,
            "{said}: the host is not asked for a place that is not allowed"
        );
    }
}

#[test]
fn a_port_that_is_busy_or_an_address_that_is_not_here_leaves_the_container_as_it_is() {
    let d = Fake::new("Ubuntu", "", (0, OPEN));
    let busy = refusal(&door("10.0.0.5", 47100), ErrorKind::AddrInUse);
    let (outcome, made, _) = look(&d, |_| Err(busy.clone()));
    assert_eq!(outcome, Outcome::Declined(busy));
    assert!(made.is_empty());
    for call in d.calls() {
        assert!(
            ["info", "container", "exec"].contains(&call[0].as_str()),
            "{call:?}"
        );
    }
    assert!(refusal(&door("10.0.0.5", 47100), ErrorKind::AddrInUse).contains("busy"));
    let away = refusal(&door("10.0.0.5", 47100), ErrorKind::AddrNotAvailable);
    assert!(away.contains("not on this computer"), "{away}");
}

#[test]
fn a_decision_that_is_what_the_container_has_makes_nothing_and_asks_nothing() {
    let same = Fake::new("Ubuntu", ENV_WITH_DOOR, (0, OPEN));
    let (outcome, made, tried) = look(&same, |_| Err("must not be asked".into()));
    assert_eq!(
        (outcome, made.is_empty(), tried),
        (Outcome::Unchanged, true, 0)
    );
    let closed = Fake::new("Ubuntu", "", (0, r#"{"door":null}"#));
    let (outcome, made, _) = look(&closed, |_| Ok(()));
    assert_eq!((outcome, made.is_empty()), (Outcome::Unchanged, true));
}

#[test]
fn a_door_that_the_owner_closed_is_closed_in_the_container() {
    let d = Fake::new("Ubuntu", ENV_WITH_DOOR, (0, r#"{"door":null}"#));
    let (outcome, made, _) = look(&d, |_| Ok(()));
    assert_eq!((outcome, made), (Outcome::Applied, vec![Want::Close]));
}

#[test]
fn no_answer_that_can_be_read_leaves_the_container_with_one_line_about_it() {
    for said in [(69, ""), (1, OPEN), (0, "garbage"), (0, "")] {
        let d = Fake::new("Ubuntu", ENV_WITH_DOOR, said);
        let (outcome, made, _) = look(&d, |_| Ok(()));
        let Outcome::Declined(line) = outcome else {
            panic!("{said:?}: {outcome:?}");
        };
        assert!(!line.contains('\n') && !line.is_empty(), "{said:?}");
        assert!(made.is_empty(), "{said:?}");
    }
}

// ---------- the ship collects its closed lines ----------

#[test]
fn the_ship_has_an_init_and_room_for_threads_as_the_box_of_a_task_has() {
    let args = run_args(&limits(), &[], "sha256:img", 20123);
    assert!(has(&args, "--init"), "{args:?}");
    let at = args.iter().position(|a| a == "--pids-limit").unwrap();
    assert_eq!(args[at + 1], "4096");
}

#[test]
fn the_ship_has_time_to_stop_by_itself() {
    let args = run_args(&limits(), &[], "sha256:img", 20123);
    let at = args.iter().position(|a| a == "--stop-timeout").unwrap();
    assert_eq!(args[at + 1], "15");
}

#[test]
fn cores_are_counted_by_their_siblings() {
    // Two clusters without threads (2 fast and 6 slow cores): eight cores.
    assert_eq!(cores_of((0..8).map(|n| format!("{n}\n"))), 8);
    // Four cores of two threads each: eight processors, four cores.
    assert_eq!(
        cores_of((0..8).map(|n| format!("{},{}\n", n % 4, n % 4 + 4))),
        4
    );
}
