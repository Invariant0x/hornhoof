//! The way to adb as a real process: `Adb::run` with a stand-in adb, a shell script this test writes into its own
//! temporary folder. Nothing leaves this machine: the "server" is a listener of this test on 127.0.0.1 that nobody
//! talks to, the script opens no socket, and every serial and model is made up. The script notes each launch, its
//! arguments (one per line), its environment, its pid and what it read on stdin.
use super::super::TempDir;
use super::server::Platform;
use super::tests::{access, json_body, request};
use super::*;
use super::{keys::Keys, phones_rig};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::Value;
use std::{net::TcpListener, path::PathBuf, process::Command as Std, time::Duration};
use tower::ServiceExt;

/// A script written a moment ago can be refused with "text file busy" while another test forks: one at a time.
static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
const SALT: [u8; 32] = [7; 32];
const PNG: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
const DEVICES: &str =
    "List of devices attached\nFAKE0001 device usb:1-1 model:Test_Phone transport_id:7\n\n";
/// How the command that types a text begins.
const TYPE: &str = "f=/data/local/tmp/hornhoof-type-$$.dex; ";
// What this slice never asks of ADB: it borrows a server, it never starts, opens, stops or reroutes one.
const FORBIDDEN: [&str; 8] = [
    "start-server",
    "kill-server",
    "connect",
    "tcpip",
    "forward",
    "reverse",
    "-a",
    "--all",
];
// What a shell puts into its own environment (and so into an adb run with nothing handed to it).
const OWN: [&str; 4] = ["PWD", "SHLVL", "_", "OLDPWD"];

/// What every stand-in does first.
const HEAD: &str = r##"#!/bin/sh
D="${0%/*}"
echo x >> "$D/runs"
echo $$ > "$D/pid"
/usr/bin/env > "$D/env"
for a in "$@"; do printf '%s\n' "$a" >> "$D/args"; done
printf '%s\n' '--' >> "$D/args"
/bin/cat >> "$D/stdin"
"##;
/// Answers a list, and the identity, the picture and nothing else for a phone.
const ANSWERS: &str = r##"shift 4
if [ "$1" = "-t" ]; then shift 2; fi
case "$1" in
  devices) /bin/cat "$D/devices" ;;
  exec-out) /bin/cat "$D/frame.png" ;;
  shell) case "$3" in getprop*) /bin/cat "$D/identity" ;; esac ;;
esac
"##;
const FAILS: &str = "/bin/cat \"$D/devices\"\nexit 1\n";
const ENDLESS: &str = "exec /bin/sleep 30\n";
const BIG: &str = "/bin/cat \"$D/big\"\n";

struct Rig {
    folder: TempDir,
    binary: PathBuf,
}

fn rig(body: &str) -> Rig {
    let folder = super::super::resources().temp("adb-proc").unwrap();
    folder
        .write_new("adb", format!("{HEAD}{body}").as_bytes(), 0o700)
        .unwrap();
    let binary = folder.join("adb").unwrap();
    let rig = Rig { folder, binary };
    rig.put("devices", DEVICES.as_bytes());
    rig.put("identity", b"FAKE0001\nBrand\n\n0\n");
    rig.put("frame.png", &STANDARD.decode(PNG).unwrap());
    rig
}

impl Rig {
    fn put(&self, name: &str, bytes: &[u8]) {
        self.folder.write_new(name, bytes, 0o600).unwrap();
    }
    fn at(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }
    /// How often the stand-in was started.
    fn launches(&self) -> usize {
        std::fs::read_to_string(self.at("runs")).map_or(0, |s| s.lines().count())
    }
    /// The arguments of every launch.
    fn runs(&self) -> Vec<Vec<String>> {
        let noted = std::fs::read_to_string(self.at("args")).unwrap_or_default();
        let mut runs = vec![Vec::new()];
        for line in noted.lines() {
            if line == "--" {
                runs.push(Vec::new());
            } else {
                runs.last_mut().unwrap().push(line.to_owned());
            }
        }
        runs.pop();
        runs
    }
    fn environment(&self) -> Vec<String> {
        let noted = std::fs::read_to_string(self.at("env")).unwrap_or_default();
        noted
            .lines()
            .filter_map(|l| l.split_once('='))
            .map(|(name, _)| name.to_owned())
            .collect()
    }
    fn stdin(&self) -> Vec<u8> {
        std::fs::read(self.at("stdin")).unwrap_or_default()
    }
    fn pid(&self) -> u32 {
        std::fs::read_to_string(self.at("pid"))
            .unwrap()
            .trim()
            .parse()
            .unwrap()
    }
    /// The adb of the slice, with this stand-in as its program and `server` as the place the server would be.
    fn adb(&self, platform: Platform, server: std::net::SocketAddr) -> adb::Adb {
        adb::Adb {
            platform: Some(platform),
            program: Some(self.binary.clone()),
            probe: server,
            ..adb::Adb::default()
        }
    }
}

/// An address on which nothing listens: a freed port may go to a test beside this one, the first is given to nobody.
fn closed() -> std::net::SocketAddr {
    ([127, 0, 0, 1], 1).into()
}

fn alive(pid: u32) -> bool {
    let probe = Std::new("/bin/sh")
        .args(["-c", &format!("kill -0 {pid}")])
        .output();
    probe.is_ok_and(|o| o.status.success())
}

async fn until(what: &str, mut ok: impl FnMut() -> bool) {
    for _ in 0..500 {
        if ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("timed out waiting for {what}");
}

fn words(runs: &[Vec<String>]) -> Vec<Vec<&str>> {
    runs.iter()
        .map(|r| r.iter().map(String::as_str).collect())
        .collect()
}

#[tokio::test]
async fn without_a_listening_server_adb_is_not_even_started() {
    let _one = SERIAL.lock().await;
    for platform in [Platform::LinuxNative, Platform::MacOs] {
        let rig = rig(ANSWERS);
        let adb = rig.adb(platform, closed());
        assert_eq!(adb.list(&SALT).await.err(), Some(Error::Unavailable));
        assert_eq!(rig.launches(), 0, "no daemon is started when none listens");
    }
}

#[tokio::test]
async fn a_listening_server_is_asked_once_with_fixed_arguments_and_an_empty_environment() {
    let _one = SERIAL.lock().await;
    for platform in [Platform::LinuxNative, Platform::MacOs] {
        let rig = rig(ANSWERS);
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let adb = rig.adb(platform, server.local_addr().unwrap());
        let devices = adb.list(&SALT).await.expect("the list");
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].model.as_deref(), Some("Test Phone"));
        assert_eq!(
            (devices[0].status, devices[0].transport, devices[0].wireless),
            ("device", 7, false)
        );
        let runs = rig.runs();
        assert_eq!(
            words(&runs),
            [["-H", "127.0.0.1", "-P", "5037", "devices", "-l"]]
        );
        let environment = rig.environment();
        assert!(
            environment.iter().all(|n| OWN.contains(&n.as_str())),
            "nothing but the shell's own: {environment:?}"
        );
        assert!(
            runs.iter()
                .flatten()
                .all(|a| !FORBIDDEN.contains(&a.as_str()))
        );
        drop(server);
    }
}

#[tokio::test]
async fn in_docker_the_hosts_server_is_asked_without_a_probe() {
    let _one = SERIAL.lock().await;
    let rig = rig(ANSWERS);
    let adb = rig.adb(Platform::LinuxDocker, closed());
    let devices = adb.list(&SALT).await.expect("the list");
    assert_eq!(devices.len(), 1);
    assert_eq!(
        words(&rig.runs()),
        [["-H", "host.docker.internal", "-P", "5037", "devices", "-l"]]
    );
    assert!(rig.environment().iter().all(|n| OWN.contains(&n.as_str())));
}

#[tokio::test]
async fn too_long_an_answer_and_a_failing_adb_are_unavailable() {
    let _one = SERIAL.lock().await;
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let rig = rig(BIG);
    rig.put("big", &vec![b'x'; 200_000]);
    let adb = rig.adb(Platform::LinuxNative, server.local_addr().unwrap());
    assert_eq!(
        adb.list(&SALT).await.err(),
        Some(Error::Unavailable),
        "an answer over the limit"
    );
    let rig = self::rig(FAILS);
    let adb = rig.adb(Platform::LinuxNative, server.local_addr().unwrap());
    assert_eq!(
        adb.list(&SALT).await.err(),
        Some(Error::Unavailable),
        "a good list but a failing exit"
    );
}

#[tokio::test]
async fn an_adb_that_hangs_times_out_and_is_killed() {
    let _one = SERIAL.lock().await;
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let rig = rig(ENDLESS);
    let mut adb = rig.adb(Platform::LinuxNative, server.local_addr().unwrap());
    adb.list_timeout = Some(Duration::from_millis(300));
    assert_eq!(adb.list(&SALT).await.err(), Some(Error::Timeout));
    let pid = rig.pid();
    until("the hanging adb to die", || !alive(pid)).await;
}

#[tokio::test]
async fn typed_text_reaches_adb_as_the_bytes_of_stdin_and_nothing_else_is_asked() {
    let _one = SERIAL.lock().await;
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let rig = rig(ANSWERS);
    let adb = rig.adb(Platform::LinuxNative, server.local_addr().unwrap());
    let bridge = Bridge::with_pause(adb, session::PauseGate::isolated());
    let app = routes(bridge).layer(Extension(access(true, false)));
    let ask =
        |method: Method, path: &str, data: Value| app.clone().oneshot(request(method, path, data));
    let listing = json_body(ask(Method::GET, "/", Value::Null).await.unwrap()).await;
    let devices = listing["devices"].as_array().unwrap();
    assert!(
        devices.len() == 1 && devices[0]["model"] == "Test Phone",
        "the stand-in list"
    );
    let opened = ask(Method::POST, "/open", json!({"device": devices[0]["id"]}))
        .await
        .unwrap();
    assert_eq!(opened.status(), 200);
    let session = json_body(opened).await["session"].clone();
    assert_eq!(
        ask(Method::POST, "/frame", json!({"session": session}))
            .await
            .unwrap()
            .status(),
        200
    );
    let text = json!({"session": session, "operation": {"kind": "text", "text": "hello world"}});
    assert_eq!(
        ask(Method::POST, "/action", text).await.unwrap().status(),
        204
    );
    let typed = [
        include_bytes!("../logic/type.dex").as_slice(),
        b"hello world",
    ]
    .concat();
    assert_eq!(
        rig.stdin(),
        typed,
        "what adb read is the program and the text"
    );
    let runs = rig.runs();
    let typing = runs
        .iter()
        .find(|r| r.last().is_some_and(|c| c.starts_with(TYPE)));
    let typing = typing.expect("the typing command was run");
    assert_eq!(
        typing[..8],
        ["-H", "127.0.0.1", "-P", "5037", "-t", "7", "shell", "-T"]
    );
    assert!(
        runs.iter()
            .flatten()
            .all(|a| !FORBIDDEN.contains(&a.as_str()))
    );
    assert!(rig.environment().iter().all(|n| OWN.contains(&n.as_str())));
    drop(server);
}

#[tokio::test]
async fn a_container_with_no_name_for_its_computer_starts_an_adb_server_of_its_own() {
    let _one = SERIAL.lock().await;
    let rig = rig("exit 0\n");
    let mut adb = adb::Adb::new(true);
    adb.platform = Some(Platform::LinuxDocker);
    adb.program = Some(rig.binary.clone());
    // Nothing listens here, before or after: the stand-in opens no socket.
    let gone = TcpListener::bind("127.0.0.1:0").unwrap();
    adb.probe = gone.local_addr().unwrap();
    drop(gone);
    adb.own = Some(rig.folder.path().to_owned());
    assert!(adb.list(&SALT).await.is_err());
    assert_eq!(rig.runs(), [["-P", "5037", "start-server"]]);
    assert!(rig.environment().contains(&"HOME".to_owned()));
}

/// A phone added to the project that this stand-in lists, its adb a real process.
fn lent(rig: &Rig, server: &TcpListener) -> (phones_rig::Rig, Bridge, lending::Lending, String) {
    let stand = phones_rig::rig();
    let lending = stand.lending(registry::LOCAL);
    let found = registry::Found {
        machine: None,
        serial: "FAKE0001".to_owned(),
        hardware_key: phones_rig::Made.key("brand", "FAKE0001").unwrap(),
    };
    let captain = phones_rig::principal("captain", true);
    let added = lending.registry.register(&captain, found, "Kitchen");
    let phone = added.unwrap().id;
    let mut bridge = stand.bridge_on(&lending);
    bridge.adb = rig.adb(Platform::LinuxNative, server.local_addr().unwrap());
    (stand, bridge, lending, phone)
}

/// Lists and says who the phone is; a command or a picture hangs, with the mark `hung` once it has started.
const HANGS: &str = r##"shift 4
if [ "$1" = "-t" ]; then shift 2; fi
case "$1" in
  devices) /bin/cat "$D/devices" ;;
  shell) case "$3" in getprop*) /bin/cat "$D/identity" ;; *) : > "$D/hung"; exec /bin/sleep 30 ;; esac ;;
  exec-out) : > "$D/hung"; exec /bin/sleep 30 ;;
esac
"##;

#[tokio::test]
async fn a_command_that_is_running_is_cut_short_by_stop_release_and_pause() {
    let _one = SERIAL.lock().await;
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    for (verb, ends, refusal) in [
        ("shell", "stop", "outcome_unknown"),
        ("shell", "release", "outcome_unknown"),
        ("shell", "pause", "outcome_unknown"),
        ("screen", "stop", "phone_stopped"),
        ("screen", "release", "phone_session_gone"),
        ("screen", "pause", "unavailable"),
    ] {
        let rig = rig(HANGS);
        let (_stand, bridge, lending, phone) = lent(&rig, &server);
        let mut body = json!({ "do": verb, "phone": phone });
        if verb == "shell" {
            body["command"] = "input tap 1 2".into();
        }
        let asked = lines::say(&bridge, "a1", body);
        let then = async {
            until("the command to reach the phone", || rig.at("hung").exists()).await;
            match ends {
                // As the person's Stop does: the record first, then nobody holds it.
                "stop" => {
                    lending.registry.set_lending(&phone, false).unwrap();
                    lending.stop(&phone);
                }
                "release" => lending.release(&phone, "a1"),
                _ => bridge.pause.set(true),
            }
        };
        let (answer, ()) = tokio::join!(tokio::time::timeout(Duration::from_secs(5), asked), then);
        let Ok(answer) = answer else {
            panic!("{verb} goes on after {ends}");
        };
        assert_eq!(
            answer.err().map(|no| no.code),
            Some(refusal),
            "{verb}, {ends}"
        );
        let pid = rig.pid();
        until("the adb of the command to die", || !alive(pid)).await;
    }
}

/// The package manager of the phone refuses: the command line runs in a shell, as on the phone.
const REFUSES: &str = r##"shift 4
if [ "$1" = "-t" ]; then shift 2; fi
case "$1" in
  devices) /bin/cat "$D/devices" ;;
  shell) case "$3" in
    getprop*) /bin/cat "$D/identity" ;;
    *) cmd() { echo 'Failure [INSTALL_FAILED_OLDER_SDK]' >&2; return 1; }; eval "$3" ;;
  esac ;;
esac
"##;

/// A stand-in script without `HEAD`'s stdin drain, for tests that feed stdin to the command or provoke `BrokenPipe`.
fn raw_rig(script: &str) -> Rig {
    let folder = super::super::resources().temp("adb-proc").unwrap();
    folder.write_new("adb", script.as_bytes(), 0o700).unwrap();
    let binary = folder.join("adb").unwrap();
    let rig = Rig { folder, binary };
    rig.put("devices", DEVICES.as_bytes());
    rig.put("identity", b"FAKE0001\nBrand\n\n0\n");
    rig.put("frame.png", &STANDARD.decode(PNG).unwrap());
    rig
}

const POSIX_SHELL: &str = r##"#!/bin/sh
D="${0%/*}"
shift 4
if [ "$1" = "-t" ]; then shift 2; fi
case "$1" in
  devices) /bin/cat "$D/devices" ;;
  shell) case "$3" in
    getprop*) /bin/cat "$D/identity" ;;
    *) /bin/sh -c "$3" ;;
  esac ;;
esac
"##;

#[tokio::test]
async fn agent_shell_runs_in_posix_sh_with_exit_code_and_output_limit() {
    let _one = SERIAL.lock().await;
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let rig = raw_rig(POSIX_SHELL);
    let adb = rig.adb(Platform::LinuxNative, server.local_addr().unwrap());

    let mixed = adb
        .agent_shell(7, "echo out; echo err >&2; exit 7")
        .await
        .unwrap();
    assert!(mixed.contains("out") && mixed.contains("err"), "{mixed:?}");
    assert!(mixed.trim_end().ends_with("exit 7"), "{mixed:?}");

    let ok = adb.agent_shell(7, "echo ok").await.unwrap();
    assert!(ok.contains("ok"), "{ok:?}");
    assert!(ok.trim_end().ends_with("exit 0"), "{ok:?}");

    let big = adb
        .agent_shell(7, "yes a | head -c 50000; exit 0")
        .await
        .unwrap();
    assert!(big.len() <= 40_020, "unexpected length {}", big.len());
    assert!(
        big.trim_end().ends_with("exit 0"),
        "tail {:?}",
        &big[big.len().saturating_sub(32)..]
    );
}

const REFUSES_UNREAD: &str = r##"#!/bin/sh
D="${0%/*}"
shift 4
if [ "$1" = "-t" ]; then shift 2; fi
case "$1" in
  devices) /bin/cat "$D/devices" ;;
  shell) case "$3" in
    getprop*) /bin/cat "$D/identity" ;;
    *) echo 'Failure [INSTALL_FAILED_OLDER_SDK]'; exit 0 ;;
  esac ;;
esac
"##;

#[tokio::test]
async fn large_apk_install_refusal_survives_broken_pipe() {
    let _one = SERIAL.lock().await;
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let rig = raw_rig(REFUSES_UNREAD);
    let (_stand, bridge, _, phone) = lent(&rig, &server);
    let apk = driver::Verb::Install(axum::body::Bytes::from(vec![b'a'; 256 * 1024]));
    match driver::serve(&bridge, "a1", &phone, apk).await {
        Ok(driver::Reached::Output(said)) => {
            assert!(said.contains("INSTALL_FAILED_OLDER_SDK"), "{said}");
        }
        other => panic!("the reason is told, got {:?}", other.err()),
    }
}

#[tokio::test]
async fn why_the_package_manager_refused_an_apk_reaches_the_agent() {
    let _one = SERIAL.lock().await;
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let rig = rig(REFUSES);
    let (_stand, bridge, _, phone) = lent(&rig, &server);
    let apk = driver::Verb::Install(axum::body::Bytes::from_static(b"apk"));
    match driver::serve(&bridge, "a1", &phone, apk).await {
        Ok(driver::Reached::Output(said)) => {
            assert!(said.contains("INSTALL_FAILED_OLDER_SDK"), "{said}");
        }
        other => panic!("the reason is told, got {:?}", other.err()),
    }
}
