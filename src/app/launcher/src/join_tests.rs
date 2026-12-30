//! Joining a server: the form of the line, and that the code goes only to the standard input of the installation,
//! after the share of the computer is made. A stand-in answers for docker.
use super::*;
use std::os::unix::process::ExitStatusExt;
use std::process::{ExitStatus, Output};
use std::sync::Mutex;

const SERVER: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const PRINT: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";
const CODE: &str = "Zm9yLXRoZS10ZXN0LW9ubHktbm90LWEtcmVhbC1jb2Rl";
const ORIGIN: &str = "http://10.0.0.5:47100";

fn words(fingerprint: Option<&str>) -> Vec<&str> {
    let mut words = vec![ORIGIN, SERVER, CODE];
    words.extend(fingerprint);
    words.extend(["50", "40"]);
    words
}

fn output(code: i32, stderr: &str) -> Output {
    Output {
        status: ExitStatus::from_raw(code << 8),
        stdout: Vec::new(),
        stderr: stderr.as_bytes().to_vec(),
    }
}

/// A docker that takes the installation's command and records what it was given.
struct Fake {
    code: i32,
    stderr: String,
    calls: Mutex<Vec<(Vec<String>, String)>>,
}

impl Fake {
    fn new(code: i32, stderr: &str) -> Self {
        Self {
            code,
            stderr: stderr.to_owned(),
            calls: Mutex::new(Vec::new()),
        }
    }

    fn calls(&self) -> Vec<(Vec<String>, String)> {
        self.calls.lock().unwrap().clone()
    }
}

impl Docker for Fake {
    fn run(&self, args: &[&str]) -> std::io::Result<Output> {
        self.calls.lock().unwrap().push((
            args.iter().map(|s| (*s).to_owned()).collect(),
            "ran without input".to_owned(),
        ));
        Ok(output(1, ""))
    }

    fn run_with_input(&self, args: &[&str], input: &[u8]) -> std::io::Result<Output> {
        self.calls.lock().unwrap().push((
            args.iter().map(|s| (*s).to_owned()).collect(),
            String::from_utf8_lossy(input).into_owned(),
        ));
        Ok(output(self.code, &self.stderr))
    }
}

fn request() -> Request {
    parse(&words(Some(PRINT))).unwrap()
}

#[test]
fn a_line_with_or_without_a_fingerprint_is_read() {
    let with = request();
    assert_eq!(
        (
            with.origin.as_str(),
            with.server.as_str(),
            with.code.as_str()
        ),
        (ORIGIN, SERVER, CODE)
    );
    assert_eq!(with.fingerprint.as_deref(), Some(PRINT));
    assert_eq!((with.cpu_pct, with.ram_pct), (50, 40));
    let without = parse(&words(None)).unwrap();
    assert_eq!(without.fingerprint, None);
    assert_eq!((without.cpu_pct, without.ram_pct), (50, 40));
}

#[test]
fn a_line_of_a_wrong_form_is_refused() {
    let short_server = &SERVER[..63];
    let bad_print = &PRINT[..62];
    for bad in [
        vec![ORIGIN, SERVER, CODE, "50"],
        vec![ORIGIN, SERVER, CODE, PRINT, "50", "40", "x"],
        vec![ORIGIN, short_server, CODE, "50", "40"],
        vec![ORIGIN, "zz".repeat(32).as_str(), CODE, "50", "40"],
        vec![ORIGIN, SERVER, CODE, bad_print, "50", "40"],
        vec![ORIGIN, SERVER, "", "50", "40"],
        vec![ORIGIN, SERVER, "a b", "50", "40"],
        vec!["", SERVER, CODE, "50", "40"],
        vec![ORIGIN, SERVER, CODE, "many", "40"],
        vec![ORIGIN, SERVER, CODE, "50", "300"],
    ] {
        assert!(parse(&bad).is_err(), "{bad:?}");
    }
}

#[test]
fn the_installation_gets_the_data_on_its_standard_input_and_not_in_the_arguments() {
    let d = Fake::new(0, "");
    run(&d, "hornhoof-trading", &request(), &mut || Ok(())).unwrap();
    let calls = d.calls();
    assert_eq!(calls.len(), 1);
    let (args, input) = &calls[0];
    assert_eq!(
        args,
        &[
            "exec",
            "-i",
            "hornhoof-trading",
            "/app/app-server",
            "machines",
            "join"
        ]
    );
    assert!(
        args.iter()
            .all(|a| !a.contains(CODE) && !a.contains(SERVER))
    );
    let sent: serde_json::Value = serde_json::from_str(input).unwrap();
    assert_eq!(sent["code"], CODE);
    assert_eq!(sent["server"], SERVER);
    assert_eq!(sent["origin"], ORIGIN);
    assert_eq!(sent["fingerprint"], PRINT);
    assert!(
        sent.get("cpu").is_none() && sent.get("ram").is_none(),
        "the share is not in it"
    );
}

#[test]
fn a_line_without_a_fingerprint_gives_null() {
    let d = Fake::new(0, "");
    let request = parse(&words(None)).unwrap();
    run(&d, "hornhoof-trading", &request, &mut || Ok(())).unwrap();
    let sent: serde_json::Value = serde_json::from_str(&d.calls()[0].1).unwrap();
    assert!(sent["fingerprint"].is_null());
}

#[test]
fn the_data_are_given_after_the_share_is_made_and_not_at_all_when_it_fails() {
    let d = Fake::new(0, "");
    let mut seen_before = None;
    run(&d, "hornhoof-trading", &request(), &mut || {
        seen_before = Some(d.calls().len());
        Ok(())
    })
    .unwrap();
    assert_eq!(
        seen_before,
        Some(0),
        "nothing was given yet when the share was made"
    );
    assert_eq!(d.calls().len(), 1);

    let failing = Fake::new(0, "");
    let err = run(&failing, "hornhoof-trading", &request(), &mut || {
        Err("Docker is not ready.".to_owned())
    })
    .unwrap_err();
    assert_eq!(err, "Docker is not ready.");
    assert!(failing.calls().is_empty());
}

#[test]
fn an_installation_that_cannot_join_or_refuses_is_told_in_one_line_without_the_code() {
    let old = Fake::new(69, "");
    let err = run(&old, "hornhoof-trading", &request(), &mut || Ok(())).unwrap_err();
    assert!(err.contains("cannot join a server"), "{err}");

    let refused = Fake::new(65, "The server refused the join.\nmore of it\n");
    let err = run(&refused, "hornhoof-trading", &request(), &mut || Ok(())).unwrap_err();
    assert_eq!(err, "The server refused the join.");

    let leaks = Fake::new(65, &format!("bad code {CODE}\n"));
    let err = run(&leaks, "hornhoof-trading", &request(), &mut || Ok(())).unwrap_err();
    assert!(!err.contains(CODE) && !err.is_empty(), "{err}");

    let silent = Fake::new(73, "");
    assert!(run(&silent, "hornhoof-trading", &request(), &mut || Ok(())).is_err());
}

#[test]
fn the_share_of_the_line_is_made_with_the_disk_the_installation_has() {
    let limits = request().limits(30);
    assert_eq!(
        (limits.cpu_pct, limits.ram_pct, limits.disk_gib),
        (50, 40, 30)
    );
}

#[test]
fn the_installation_is_made_again_only_when_there_is_none_or_its_share_is_another() {
    let same = Limits {
        cpu_pct: 50,
        ram_pct: 40,
        disk_gib: 20,
    };
    assert!(request().differs_from(None));
    assert!(
        !request().differs_from(Some(&same)),
        "the disk is not a part of the share of a line"
    );
    for other in [
        Limits {
            cpu_pct: 60,
            ..same
        },
        Limits {
            ram_pct: 50,
            ..same
        },
    ] {
        assert!(request().differs_from(Some(&other)));
    }
}
