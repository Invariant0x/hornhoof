use super::*;

const HAS_LINUX_SYSCALLS: bool = cfg!(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
));
use std::net::{TcpListener, TcpStream};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::process::{Command, Output, Stdio};

/// A test that must confine a process runs again in a child of the test binary, so the test process
/// itself is never limited.
const CHILD: &str = "HORNHOOF_CONFINE_TEST_CHILD";

fn is_child(mode: &str) -> bool {
    std::env::var_os(CHILD).is_some_and(|v| v == mode)
}

/// Runs test `name` of this module again as a child in `mode`; it must find exactly that test.
fn again(mode: &str, name: &str, env: &[(&str, String)]) -> Output {
    let module = module_path!().split_once("::").map_or("", |(_, m)| m);
    let test = format!("{module}::{name}");
    let exe = std::env::current_exe().expect("test binary");
    let mut c = Command::new(exe);
    c.args([test.as_str(), "--exact", "--nocapture", "--test-threads=1"])
        .env(CHILD, mode)
        .stdin(Stdio::null());
    for (k, v) in env {
        c.env(k, v);
    }
    let out = c.output().expect("child runs");
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("running 1 test"),
        "the child must run {test}: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    out
}

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("hh-confine-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("scratch");
    d
}

fn os(v: &[&str]) -> Vec<OsString> {
    v.iter().map(OsString::from).collect()
}

#[test]
fn the_plan_is_read_whole_and_the_command_kept_as_given() {
    let plan = parse(&os(&[
        "--copy",
        "/l/a/work",
        "--home",
        "/p/home-a",
        "--ro",
        "/usr",
        "--ro",
        "/etc",
        "--tcp",
        "443",
        "--",
        "/bin/cli",
        "--tcp",
        "x; rm -rf /",
        "--",
    ]))
    .expect("plan");
    assert_eq!(plan.copy, PathBuf::from("/l/a/work"));
    assert_eq!(plan.home, PathBuf::from("/p/home-a"));
    assert_eq!(
        plan.read_only,
        vec![PathBuf::from("/usr"), PathBuf::from("/etc")]
    );
    assert_eq!(plan.tcp, vec![443]);
    assert_eq!(
        plan.command,
        os(&["/bin/cli", "--tcp", "x; rm -rf /", "--"])
    );
}

#[test]
fn a_plan_without_a_command_or_with_a_relative_or_root_folder_is_refused() {
    assert!(parse(&os(&["--copy", "/w", "--home", "/h"])).is_err());
    assert!(parse(&os(&["--copy", "w", "--home", "/h", "--", "/bin/true"])).is_err());
    assert!(
        parse(&os(&[
            "--copy",
            "/w",
            "--home",
            "/h",
            "--ro",
            "/",
            "--",
            "/bin/true"
        ]))
        .is_err()
    );
    assert!(
        parse(&os(&[
            "--copy",
            "/w",
            "--home",
            "/h",
            "--tcp",
            "x",
            "--",
            "/bin/true"
        ]))
        .is_err()
    );
    assert!(
        parse(&os(&[
            "--copy",
            "/w",
            "--home",
            "/h",
            "--what",
            "--",
            "/bin/true"
        ]))
        .is_err()
    );
}

#[test]
fn the_system_call_path_works_on_this_machine() {
    // PR_GET_NO_NEW_PRIVS answers 0 or 1; the Landlock version query answers a version or nothing.
    if !HAS_LINUX_SYSCALLS {
        assert_eq!(no_new_privs(), Err(ENOSYS));
        assert_eq!(abi(), 0);
        return;
    }
    assert!(no_new_privs().is_ok());
    let found = abi();
    eprintln!("landlock ABI here: {found}");
}

#[test]
fn the_filter_refuses_unix_sockets_and_io_uring_and_allows_the_rest() {
    let p = program();
    assert_eq!(p.len(), 10);
    assert_eq!((p[1].code, p[1].k), (JEQ_K, arch::AUDIT));
    assert_eq!((p[4].code, p[4].k), (JEQ_K, arch::SOCKET));
    assert_eq!((p[5].code, p[5].k), (JEQ_K, SYS_IO_URING_SETUP));
    assert_eq!((p[7].code, p[7].k), (JEQ_K, AF_UNIX));
    assert_eq!((p[8].code, p[8].k), (RET_K, RET_ERRNO_EACCES));
    assert_eq!((p[9].code, p[9].k), (RET_K, RET_ALLOW));
    // Every jump lands inside the program.
    for (i, f) in p.iter().enumerate().filter(|(_, f)| f.code & 0x07 == 0x05) {
        assert!(i + 1 + usize::from(f.jt) < p.len() && i + 1 + usize::from(f.jf) < p.len());
    }
}

#[test]
fn seccomp_refuses_a_named_unix_socket_but_not_a_pair_or_tcp() {
    if !HAS_LINUX_SYSCALLS {
        let error = refuse_unix_sockets().expect_err("a missing kernel filter cannot be accepted");
        assert_eq!(error, format!("no_new_privs: errno {ENOSYS}"));
        return;
    }
    if is_child("seccomp") {
        let dir = PathBuf::from(std::env::var("HORNHOOF_CONFINE_DIR").expect("dir"));
        refuse_unix_sockets().expect("filter set");
        assert_eq!(no_new_privs(), Ok(true));
        let named = UnixListener::bind(dir.join("sock"));
        assert_eq!(named.err().and_then(|e| e.raw_os_error()), Some(13));
        let reach = UnixStream::connect(dir.join("other"));
        assert_eq!(reach.err().and_then(|e| e.raw_os_error()), Some(13));
        assert!(UnixStream::pair().is_ok(), "socketpair stays");
        assert!(TcpListener::bind("127.0.0.1:0").is_ok(), "inet stays");
        return;
    }
    let dir = scratch("seccomp");
    // A named socket the confined child must not reach (like another lane's tmux).
    let _other = UnixListener::bind(dir.join("other")).expect("other socket");
    let out = again(
        "seccomp",
        "seccomp_refuses_a_named_unix_socket_but_not_a_pair_or_tcp",
        &[("HORNHOOF_CONFINE_DIR", dir.to_string_lossy().into_owned())],
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn without_landlock_the_start_stops_with_its_reason_and_the_cli_does_not_run() {
    if abi() >= MIN_ABI {
        eprintln!("skipped: Landlock is available here");
        return;
    }
    if is_child("refuse") {
        let dir = std::env::var("HORNHOOF_CONFINE_DIR").expect("dir");
        let copy = format!("{dir}/copy");
        std::process::exit(run(os(&[
            "--copy",
            &copy,
            "--home",
            &dir,
            "--",
            "/bin/sh",
            "-c",
            "echo ran > ran.txt",
        ])));
    }
    let dir = scratch("refuse");
    std::fs::create_dir_all(dir.join("copy")).expect("copy");
    let out = again(
        "refuse",
        "without_landlock_the_start_stops_with_its_reason_and_the_cli_does_not_run",
        &[("HORNHOOF_CONFINE_DIR", dir.to_string_lossy().into_owned())],
    );
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    let ran = dir.join("copy").join("ran.txt").exists();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(out.status.code(), Some(REFUSED), "{err}");
    assert!(err.contains("boundary_unavailable: landlock"), "{err}");
    assert!(!ran);
}

#[test]
fn landlock_keeps_the_cli_in_its_copy_home_and_allowed_ports() {
    if abi() < MIN_ABI {
        eprintln!("skipped: Landlock ABI {} here, need {MIN_ABI}", abi());
        return;
    }
    if is_child("landlock") {
        let dir = PathBuf::from(std::env::var("HORNHOOF_CONFINE_DIR").expect("dir"));
        let allowed: u16 = std::env::var("HORNHOOF_CONFINE_ALLOWED")
            .expect("port")
            .parse()
            .expect("port");
        let other: u16 = std::env::var("HORNHOOF_CONFINE_OTHER")
            .expect("port")
            .parse()
            .expect("port");
        let exe = std::env::current_exe().expect("exe");
        let mut read_only: Vec<PathBuf> = ["/usr", "/lib", "/lib64", "/bin", "/etc"]
            .iter()
            .map(PathBuf::from)
            .collect();
        read_only.extend(exe.parent().map(Path::to_path_buf));
        let plan = Plan {
            copy: dir.join("copy"),
            home: dir.join("home"),
            read_only,
            tcp: vec![allowed],
            command: os(&["/bin/true"]),
        };
        restrict(&plan).expect("confined");
        std::fs::write(dir.join("copy").join("made"), "ok").expect("writes its copy");
        assert_eq!(
            std::fs::read_to_string(dir.join("copy").join("made")).expect("reads"),
            "ok"
        );
        std::fs::write(dir.join("home").join("made"), "ok").expect("writes its home");
        let denied = |r: std::io::Result<String>| r.err().map(|e| e.kind());
        let pd = Some(std::io::ErrorKind::PermissionDenied);
        assert_eq!(
            denied(std::fs::read_to_string(dir.join("secret").join("flag"))),
            pd
        );
        assert_eq!(
            denied(std::fs::read_to_string(
                dir.join("neighbour").join("marker")
            )),
            pd
        );
        assert!(std::fs::write(dir.join("neighbour").join("x"), "x").is_err());
        assert!(std::fs::write(std::env::temp_dir().join("hh-confine-out"), "x").is_err());
        assert_eq!(denied(std::fs::read_to_string("/proc/1/environ")), pd);
        assert!(
            std::fs::read_to_string("/etc/passwd").is_ok(),
            "system folders stay readable"
        );
        assert!(TcpStream::connect(("127.0.0.1", allowed)).is_ok());
        assert!(
            TcpStream::connect(("127.0.0.1", other)).is_err(),
            "the server's port stays shut"
        );
        assert!(TcpListener::bind("127.0.0.1:0").is_err(), "no listening");
        assert!(UnixStream::pair().is_ok());
        return;
    }
    let dir = scratch("landlock");
    for d in ["copy", "home", "secret", "neighbour"] {
        std::fs::create_dir_all(dir.join(d)).expect("rig");
    }
    std::fs::write(dir.join("secret").join("flag"), "OWNER-SECRET-MARK").expect("secret");
    std::fs::write(dir.join("neighbour").join("marker"), "B-COPY-MARK").expect("marker");
    let allowed = TcpListener::bind("127.0.0.1:0").expect("listener");
    let other = TcpListener::bind("127.0.0.1:0").expect("listener");
    let port = |l: &TcpListener| l.local_addr().expect("addr").port().to_string();
    let out = again(
        "landlock",
        "landlock_keeps_the_cli_in_its_copy_home_and_allowed_ports",
        &[
            ("HORNHOOF_CONFINE_DIR", dir.to_string_lossy().into_owned()),
            ("HORNHOOF_CONFINE_ALLOWED", port(&allowed)),
            ("HORNHOOF_CONFINE_OTHER", port(&other)),
        ],
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn the_probe_says_the_version_and_whether_it_is_enough() {
    let code = run(os(&["--probe"]));
    assert_eq!(code == 0, abi() >= MIN_ABI);
}
