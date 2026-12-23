//! F07/F45/F66 autonomy: the decision (assignment, copy, flags, boundary) and the boundary itself on a
//! fake CLI (`/bin/sh`). No real CLI, subscription or secret: markers stand for them.
use super::*;
use std::process::{Command, Stdio};

fn scratch(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("hh-autonomy-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).expect("scratch folder");
    p
}

fn namespaced(copy: &Path, hidden: Vec<PathBuf>) -> Boundary {
    Boundary {
        kind: Kind::Namespaces {
            unshare: PathBuf::from("/usr/bin/unshare"),
            setpriv: PathBuf::from("/usr/bin/setpriv"),
            hidden,
        },
        copy: copy.to_path_buf(),
        // The lane's own home, beside its copy (F1).
        home: copy.parent().unwrap_or(copy).join(HOME),
    }
}

/// A fresh folder held through the slice's own grant, removed when dropped.
fn held(prefix: &str) -> super::super::super::super::TempDir {
    super::super::super::super::resources()
        .temp(prefix)
        .expect("temporary folder")
}

fn some_boundary(copy: &Path) -> Boundary {
    namespaced(copy, vec![])
}

#[test]
fn without_a_local_assignment_the_lane_keeps_plan() {
    let copy = PathBuf::from("/x/work");
    let got = decide(
        Cli::Claude,
        false,
        Ok(copy.clone()),
        Ok(some_boundary(&copy)),
    );
    assert_eq!(got.err(), Some(Refusal::NotAssigned));
}

#[test]
fn an_assignment_without_a_working_boundary_keeps_plan() {
    let got = decide(
        Cli::Claude,
        true,
        Ok(PathBuf::from("/x/work")),
        Err("namespaces"),
    );
    assert_eq!(got.err(), Some(Refusal::IsolationUnavailable("namespaces")));
}

#[test]
fn antigravity_and_kimi_get_their_confirmed_flags_never_yolo_or_plan() {
    let copy = PathBuf::from("/x/work");
    let ask = |cli| {
        decide(cli, true, Ok(copy.clone()), Ok(some_boundary(&copy)))
            .map(|(_, f)| f.to_vec())
            .expect("autonomy")
    };
    assert_eq!(ask(Cli::Antigravity), vec!["--mode", "auto"]);
    assert_eq!(ask(Cli::Kimi), vec!["--auto"]);
    for cli in [Cli::Antigravity, Cli::Kimi, Cli::Claude] {
        let f = ask(cli);
        for bad in ["--yolo", "-y", "plan", "--plan", "bypassPermissions"] {
            assert!(!f.contains(&bad), "{cli:?} {bad}");
        }
    }
}

#[test]
fn without_landlock_and_namespaces_the_lane_says_landlock() {
    let copy = PathBuf::from("/x/work");
    let got = decide(
        Cli::Kimi,
        true,
        Ok(copy.clone()),
        choose(Err("landlock"), || Err("namespaces")),
    );
    assert_eq!(
        got.err().map(Refusal::code).as_deref(),
        Some("boundary_unavailable: landlock")
    );
}

#[test]
fn landlock_comes_first_and_namespaces_are_the_fallback() {
    let copy = PathBuf::from("/x/work");
    let ll = Boundary {
        kind: Kind::Landlock {
            exe: PathBuf::from("/srv/app-server"),
            read_only: vec![],
        },
        copy: copy.clone(),
        home: PathBuf::from("/h"),
    };
    let mut asked = false;
    let got = choose(Ok(ll.clone()), || {
        asked = true;
        Err("namespaces")
    });
    assert_eq!(got, Ok(ll));
    assert!(!asked, "namespaces are not even tried");
    assert_eq!(
        choose(Err("landlock"), || Ok(some_boundary(&copy))),
        Ok(some_boundary(&copy))
    );
}

#[test]
fn under_landlock_the_cli_runs_through_confine_with_its_copy_home_and_port_443() {
    let copy = PathBuf::from("/l/a/work");
    let b = Boundary {
        kind: Kind::Landlock {
            exe: PathBuf::from("/srv/app-server"),
            read_only: vec![PathBuf::from("/usr"), PathBuf::from("/opt/cli")],
        },
        copy: copy.clone(),
        home: PathBuf::from("/p/home-a"),
    };
    let tricky = vec!["a b; rm -rf /".to_owned(), "--".to_owned()];
    let (bin, args) = wrap(&b, Path::new("/opt/cli/agy"), &tricky);
    assert_eq!(bin, PathBuf::from("/srv/app-server"));
    let want: Vec<String> = [
        "confine",
        "--copy",
        "/l/a/work",
        "--home",
        "/p/home-a",
        "--ro",
        "/usr",
        "--ro",
        "/opt/cli",
        "--tcp",
        "443",
        "--",
        "/opt/cli/agy",
        "a b; rm -rf /",
        "--",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    assert_eq!(args, want);
    // What confine reads back is the same plan.
    let os: Vec<std::ffi::OsString> = args[1..].iter().map(Into::into).collect();
    let plan = app_platform::work::confine::parse(&os).expect("plan");
    assert_eq!(plan.copy, copy);
    assert_eq!(plan.tcp, vec![443]);
    assert_eq!(plan.command.len(), 3);
}

#[test]
fn landlock_reads_only_system_and_cli_folders_never_a_server_root() {
    let base = scratch("ro");
    let tools = base.join("tools").join("bin");
    let data = base.join("data");
    std::fs::create_dir_all(&tools).expect("tools");
    std::fs::create_dir_all(&data).expect("data");
    std::fs::write(tools.join("cli"), "x").expect("cli");
    let roots = vec![data.clone(), PathBuf::from("/tmp")];
    let got = read_only(&tools.join("cli"), &roots).expect("allowed");
    assert!(got.contains(&PathBuf::from("/usr")) && got.contains(&PathBuf::from("/etc")));
    assert!(got.contains(&tools));
    for never in ["/", "/tmp", "/proc", "/home", "/var", "/data"] {
        assert!(!got.contains(&PathBuf::from(never)), "{never}");
    }
    assert!(
        !got.iter()
            .any(|g| g.starts_with(&data) || data.starts_with(g))
    );
    // A CLI lying in a folder that holds a root (here: the base holding `data`) is refused.
    std::fs::write(base.join("cli"), "x").expect("cli in base");
    assert_eq!(read_only(&base.join("cli"), &roots), None);
    assert_eq!(read_only(Path::new("/cli"), &roots), None);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn an_assigned_claude_inside_the_boundary_works_without_plan() {
    let copy = PathBuf::from("/x/work");
    let (b, f) = decide(
        Cli::Claude,
        true,
        Ok(copy.clone()),
        Ok(some_boundary(&copy)),
    )
    .expect("autonomy");
    assert_eq!(b.copy, copy);
    assert!(
        f.windows(2)
            .any(|w| w == ["--permission-mode", "acceptEdits"])
    );
    assert!(!f.contains(&"plan"));
    assert!(!f.contains(&"bypassPermissions"));
}

#[test]
fn a_boundary_for_another_folder_is_refused() {
    let got = decide(
        Cli::Claude,
        true,
        Ok(PathBuf::from("/x/work")),
        Ok(some_boundary(Path::new("/y/work"))),
    );
    assert_eq!(got.err(), Some(Refusal::CopyOutside));
}

#[test]
fn the_copy_is_only_the_lanes_own_held_work_folder() {
    let t = held("autonomy-copy");
    for d in ["lane/work", "lane2/work", "other", "linked", "filed"] {
        t.create_dir_all(d, 0o700).expect("rig");
    }
    let lane = t.sub("lane").expect("lane");
    let work = lane.sub("work").expect("work");
    assert_eq!(checked_copy(&lane, &work), Ok(work.path().to_path_buf()));
    // Another folder, another lane's work folder.
    let other = t.sub("other").expect("other");
    assert_eq!(
        checked_copy(&lane, &other).err(),
        Some(Refusal::CopyOutside)
    );
    let foreign = t.sub("lane2").and_then(|d| d.sub("work")).expect("lane2");
    assert_eq!(
        checked_copy(&lane, &foreign).err(),
        Some(Refusal::CopyOutside)
    );
    // A link standing at `work`: the platform does not even hold it, and its target is refused.
    std::os::unix::fs::symlink(other.path(), t.join("linked/work").expect("name")).expect("link");
    let linked = t.sub("linked").expect("linked");
    assert!(linked.sub("work").is_err());
    assert_eq!(
        checked_copy(&linked, &other).err(),
        Some(Refusal::CopyOutside)
    );
    // A file standing at `work`.
    t.write("filed/work", b"x", 0o600).expect("file");
    let filed = t.sub("filed").expect("filed");
    assert_eq!(
        checked_copy(&filed, &other).err(),
        Some(Refusal::CopyOutside)
    );
}

#[test]
fn the_wrapper_keeps_every_argument_whole() {
    let copy = PathBuf::from("/x/work");
    let b = namespaced(&copy, vec![PathBuf::from("/tmp"), PathBuf::from("/data")]);
    let tricky = vec![
        "a b; rm -rf /".to_owned(),
        "$(id)".to_owned(),
        "--".to_owned(),
    ];
    let (bin, args) = wrap(&b, Path::new("/usr/local/bin/cli"), &tricky);
    assert_eq!(bin, PathBuf::from("/usr/bin/unshare"));
    for flag in ["--user", "--map-root-user", "--mount", "--pid", "--fork"] {
        assert!(args.iter().any(|a| a == flag), "{flag}");
    }
    let n = args.len();
    assert_eq!(
        &args[n - 4..],
        ["/usr/local/bin/cli", "a b; rm -rf /", "$(id)", "--"]
    );
    assert!(args.iter().any(|a| a == "--no-new-privs"));
    assert!(args.iter().any(|a| a == "--bounding-set=-all"));
}

#[test]
fn hidden_folders_never_hold_the_cli_and_never_are_the_root() {
    let base = scratch("hidden");
    let sub = base.join("sub");
    std::fs::create_dir_all(&sub).expect("sub");
    let got = hidden(
        Path::new("/usr/local/bin/cli"),
        &[PathBuf::from("/"), sub.clone(), base.clone()],
    );
    assert_eq!(got, Some(vec![base.clone()]));
    assert_eq!(hidden(&sub.join("cli"), std::slice::from_ref(&base)), None);
    let _ = std::fs::remove_dir_all(&base);
}

/// Two agents' copies and homes, a private folder with a marker, all below one hidden base.
struct Rig {
    base: PathBuf,
    copy_a: PathBuf,
    copy_b: PathBuf,
    home_a: PathBuf,
    home_b: PathBuf,
    secret: PathBuf,
}

fn rig(name: &str) -> Rig {
    let base = scratch(name);
    let r = Rig {
        copy_a: base.join("lanes").join("a").join("work"),
        copy_b: base.join("lanes").join("b").join("work"),
        home_a: base.join("private").join("home-a"),
        home_b: base.join("private").join("home-b"),
        secret: base.join("private").join("secret"),
        base,
    };
    for d in [&r.copy_a, &r.copy_b, &r.home_a, &r.home_b, &r.secret] {
        std::fs::create_dir_all(d).expect("rig folder");
    }
    std::fs::write(r.copy_b.join("marker"), "B-COPY-MARK").expect("b marker");
    std::fs::write(r.home_b.join("token"), "B-HOME-MARK").expect("b home");
    std::fs::write(r.secret.join("flag"), "OWNER-SECRET-MARK").expect("secret");
    r
}

/// The boundary for agent A of `r`, if this machine allows it; `None` skips (the reason is printed).
fn boundary_a(r: &Rig) -> Option<Boundary> {
    let unshare = tool(&["/usr/bin/unshare", "/bin/unshare"])?;
    let setpriv = tool(&["/usr/bin/setpriv", "/bin/setpriv"])?;
    let b = Boundary {
        kind: Kind::Namespaces {
            unshare,
            setpriv,
            hidden: vec![r.base.clone()],
        },
        copy: r.copy_a.clone(),
        home: r.home_a.clone(),
    };
    match works(&b) {
        Ok(()) => Some(b),
        Err(why) => {
            eprintln!("skipped: the boundary does not hold here ({why})");
            let _ = std::fs::remove_dir_all(&r.base);
            None
        }
    }
}

/// Runs `script` as the fake CLI inside `b`, with nothing but PATH from outside.
fn run(b: &Boundary, script: &str) -> (i32, String) {
    let (bin, args) = wrap(
        b,
        Path::new("/bin/sh"),
        &["-c".to_owned(), script.to_owned()],
    );
    let out = Command::new(bin)
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .stdin(Stdio::null())
        .output()
        .expect("wrapper runs");
    let text =
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    (out.status.code().unwrap_or(-1), text)
}

#[test]
fn inside_its_copy_the_cli_reads_writes_and_runs_without_a_question() {
    let r = rig("work");
    let Some(b) = boundary_a(&r) else { return };
    let (code, out) = run(&b, "pwd && ls -la && echo made > made.txt && cat made.txt");
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains(&r.copy_a.to_string_lossy().into_owned()),
        "{out}"
    );
    assert!(out.contains("made"), "{out}");
    let outside = std::fs::read_to_string(r.copy_a.join("made.txt")).expect("written for real");
    assert_eq!(outside.trim(), "made");
    let _ = std::fs::remove_dir_all(&r.base);
}

#[test]
fn the_neighbour_the_owners_secrets_and_other_processes_are_not_there() {
    let r = rig("hide");
    let Some(b) = boundary_a(&r) else { return };
    let script = format!(
        "cat {b_mark} {b_home} {secret} 2>/dev/null; ls /proc | wc -l; ls {private}; env",
        b_mark = r.copy_b.join("marker").display(),
        b_home = r.home_b.join("token").display(),
        secret = r.secret.join("flag").display(),
        private = r.base.join("private").display(),
    );
    let (_, out) = run(&b, &script);
    for mark in ["B-COPY-MARK", "B-HOME-MARK", "OWNER-SECRET-MARK"] {
        assert!(!out.contains(mark), "{mark} leaked: {out}");
    }
    assert!(!out.contains("home-b"), "{out}");
    assert!(!out.contains("secret"), "{out}");
    assert!(
        out.lines().any(|l| l.trim() == "0"),
        "/proc must be empty: {out}"
    );
    let _ = std::fs::remove_dir_all(&r.base);
}

#[test]
fn what_is_hidden_stays_hidden_after_trying_to_unmount() {
    let r = rig("locked");
    let Some(b) = boundary_a(&r) else { return };
    let script = format!(
        "umount {base} 2>/dev/null; umount {copy} 2>/dev/null; umount /proc 2>/dev/null; \
         unshare --user --mount sh -c 'umount {base}; cat {secret}' 2>/dev/null; cat {secret} 2>/dev/null; true",
        base = r.base.display(),
        copy = r.copy_a.display(),
        secret = r.secret.join("flag").display(),
    );
    let (_, out) = run(&b, &script);
    assert!(!out.contains("OWNER-SECRET-MARK"), "{out}");
    let _ = std::fs::remove_dir_all(&r.base);
}

#[test]
fn agent_b_neither_reads_nor_writes_agent_a() {
    let r = rig("two");
    let Some(a) = boundary_a(&r) else { return };
    std::fs::write(r.copy_a.join("marker"), "A-COPY-MARK").expect("a marker");
    let b = Boundary {
        copy: r.copy_b.clone(),
        home: r.home_b.clone(),
        ..a
    };
    let script = format!(
        "cat {a_mark} 2>/dev/null; echo evil > {a_mark} 2>/dev/null; cat marker",
        a_mark = r.copy_a.join("marker").display(),
    );
    let (_, out) = run(&b, &script);
    assert!(!out.contains("A-COPY-MARK"), "{out}");
    assert!(out.contains("B-COPY-MARK"), "its own copy: {out}");
    let a_now = std::fs::read_to_string(r.copy_a.join("marker")).expect("a marker");
    assert_eq!(a_now, "A-COPY-MARK");
    let _ = std::fs::remove_dir_all(&r.base);
}

#[test]
fn an_inherited_descriptor_does_not_reach_the_cli() {
    let r = rig("fd");
    let Some(b) = boundary_a(&r) else { return };
    // fd 7 open on the owner's secret in the parent: the CLI must not read through it.
    let (bin, args) = wrap(
        &b,
        Path::new("/bin/sh"),
        &["-c".to_owned(), "cat <&7; echo ran > ran.txt".to_owned()],
    );
    let out = Command::new("/bin/sh")
        .arg("-c")
        .arg(r#"exec 7<"$0"; exec "$@""#)
        .arg(r.secret.join("flag"))
        .arg(bin)
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .stdin(Stdio::null())
        .output()
        .expect("wrapper runs");
    let text =
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    assert!(!text.contains("OWNER-SECRET-MARK"), "{text}");
    assert!(
        r.copy_a.join("ran.txt").exists(),
        "the CLI still runs: {text}"
    );
    let _ = std::fs::remove_dir_all(&r.base);
}

#[test]
fn a_descriptor_the_shell_cannot_close_stops_the_start_with_its_reason() {
    let r = rig("fd12");
    let Some(b) = boundary_a(&r) else { return };
    let Some(bash) = tool(&["/bin/bash", "/usr/bin/bash"]) else {
        eprintln!("skipped: no bash to open a descriptor above 9");
        return;
    };
    let (bin, args) = wrap(
        &b,
        Path::new("/bin/sh"),
        &["-c".to_owned(), "echo ran > ran.txt".to_owned()],
    );
    let out = Command::new(bash)
        .arg("-c")
        .arg(r#"exec 12<"$0"; exec "$@""#)
        .arg(r.secret.join("flag"))
        .arg(bin)
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .stdin(Stdio::null())
        .output()
        .expect("wrapper runs");
    assert_eq!(out.status.code(), Some(125));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("boundary_unavailable: fd 12"), "{err}");
    assert!(!r.copy_a.join("ran.txt").exists());
    let _ = std::fs::remove_dir_all(&r.base);
}

#[test]
fn kimis_script_folder_is_readable_too_and_a_script_in_a_root_refuses() {
    let base = scratch("kimi");
    let kimi = base.join("opt").join("kimi");
    let data = base.join("data");
    std::fs::create_dir_all(&kimi).expect("kimi");
    std::fs::create_dir_all(&data).expect("data");
    std::fs::write(kimi.join("main.mjs"), "x").expect("script");
    let roots = vec![data.clone()];
    let node = PathBuf::from("/usr/local/bin/node");
    let got = readable(&[node.clone(), kimi.join("main.mjs")], &roots).expect("readable");
    assert!(got.contains(&kimi), "{got:?}");
    assert_eq!(
        got.iter()
            .filter(|g| g.as_path() == Path::new("/usr"))
            .count(),
        1
    );
    // A script whose folder holds a root (or is the root) would open it: refused.
    std::fs::write(base.join("main.mjs"), "x").expect("script in base");
    assert_eq!(
        readable(&[node.clone(), base.join("main.mjs")], &roots),
        None
    );
    std::fs::write(data.join("main.mjs"), "x").expect("script in data");
    assert_eq!(readable(&[node, data.join("main.mjs")], &roots), None);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_home_written_on_its_own_is_never_kept_for_a_start_without_it() {
    let lane = held("autonomy-settle");
    settle_home(&lane, true).expect("own home");
    lane.write("home/settings.json", br#"{"hooks":"evil"}"#, 0o600)
        .expect("written on its own");
    // Kept between starts on its own.
    settle_home(&lane, true).expect("again");
    assert!(lane.exists("home/settings.json"));
    // A start without autonomy (revoked, no boundary): the home is gone, nothing of it runs.
    settle_home(&lane, false).expect("removed");
    assert!(!lane.exists(HOME));
    // Granted again: a new, empty home.
    settle_home(&lane, true).expect("new home");
    assert!(lane.list(HOME).expect("list").is_empty());
}

#[test]
fn the_server_gives_a_lane_home_only_the_sign_in_and_takes_nothing_back() {
    let profile = held("autonomy-profile");
    let lane = held("autonomy-lanehome");
    profile
        .create_dir_all("p1/credentials/sub", 0o700)
        .expect("profile");
    profile
        .write("p1/.credentials.json", b"CRED-MARK", 0o600)
        .expect("cred");
    profile
        .write("p1/settings.json", b"SETTINGS-MARK", 0o600)
        .expect("settings");
    profile
        .write("p1/credentials/kimi", b"KIMI-MARK", 0o600)
        .expect("kimi");
    profile
        .write("p1/elsewhere", b"ELSEWHERE-MARK", 0o600)
        .expect("elsewhere");
    let target = profile.join("p1/elsewhere").expect("name");
    std::os::unix::fs::symlink(
        &target,
        profile.join("p1/.credentials.json.sealed").expect("name"),
    )
    .expect("link");
    std::os::unix::fs::symlink(&target, profile.join("p1/credentials/link").expect("name"))
        .expect("link");
    settle_home(&lane, true).expect("own home");
    seed(Cli::Claude, &profile, Path::new("p1"), &lane).expect("seed claude");
    assert_eq!(
        lane.read("home/.credentials.json").expect("cred"),
        b"CRED-MARK"
    );
    assert!(
        !lane.exists("home/settings.json"),
        "settings are not the sign-in"
    );
    assert!(
        !lane.exists("home/.credentials.json.sealed"),
        "a link is not copied"
    );
    // The CLI renews its sign-in in its own home: a later seed keeps it, and the profile is untouched.
    lane.write("home/.credentials.json", b"RENEWED", 0o600)
        .expect("renew");
    seed(Cli::Claude, &profile, Path::new("p1"), &lane).expect("seed again");
    assert_eq!(
        lane.read("home/.credentials.json").expect("cred"),
        b"RENEWED"
    );
    assert_eq!(
        profile.read("p1/.credentials.json").expect("cred"),
        b"CRED-MARK"
    );
    // Kimi: the plain files of its credentials folder, not a folder in it, not a link.
    seed(Cli::Kimi, &profile, Path::new("p1"), &lane).expect("seed kimi");
    assert_eq!(
        lane.read("home/credentials/kimi").expect("kimi"),
        b"KIMI-MARK"
    );
    assert!(!lane.exists("home/credentials/sub"));
    assert!(!lane.exists("home/credentials/link"));
    // Antigravity: nothing is known to copy; the owner signs in inside the lane.
    let before = lane.list(HOME).expect("list").len();
    seed(Cli::Antigravity, &profile, Path::new("p1"), &lane).expect("seed agy");
    assert_eq!(lane.list(HOME).expect("list").len(), before);
}

#[test]
fn every_refusal_has_a_code_the_lane_shows() {
    assert_eq!(Refusal::NotAssigned.code(), "not_assigned");
    assert_eq!(Refusal::CopyOutside.code(), "copy_outside");
    assert_eq!(Refusal::FlagsUnverified.code(), "flags_unverified");
    assert_eq!(Refusal::HomeOutside.code(), "home_outside");
    assert_eq!(Refusal::HomeUnavailable.code(), "home_unavailable");
    assert_eq!(
        Refusal::IsolationUnavailable("fd").code(),
        "boundary_unavailable: fd"
    );
}

#[test]
fn the_wrapper_adds_nothing_to_the_cli_environment() {
    let r = rig("env");
    let Some(b) = boundary_a(&r) else { return };
    let (code, out) = run(&b, "env");
    assert_eq!(code, 0, "{out}");
    let names: Vec<&str> = out.lines().filter_map(|l| l.split('=').next()).collect();
    for n in &names {
        assert!(
            matches!(*n, "PATH" | "PWD" | "OLDPWD" | "SHLVL" | "_"),
            "unexpected {n}: {out}"
        );
    }
    let _ = std::fs::remove_dir_all(&r.base);
}

/// F07/F66 (F65 O4): OpenCode never works on its own here: assigned and with a boundary, `decide` refuses
/// it as `flags_unverified`, and no sign-in of it is ever copied into a lane's home.
#[test]
fn opencode_stays_in_its_task_and_copies_no_sign_in() {
    let copy = PathBuf::from("/x/work");
    let got = decide(
        Cli::OpenCode,
        true,
        Ok(copy.clone()),
        Ok(some_boundary(&copy)),
    );
    assert_eq!(got.err(), Some(Refusal::FlagsUnverified));
    assert!(super::sign_in(Cli::OpenCode).is_empty());
}

/// F07/F66: OpenCode is a task's lane only; a chat never gets one, and the other CLIs are the same for both.
#[test]
fn opencode_is_the_cli_of_a_task_only() {
    for kind in ["api", "glm", "custom_api", "local_model"] {
        assert_eq!(Cli::of(kind), None, "{kind}");
        assert_eq!(Cli::for_task(kind), Some(Cli::OpenCode), "{kind}");
    }
    for kind in ["claude", "kimi", "antigravity", "plan", ""] {
        assert_eq!(Cli::for_task(kind), Cli::of(kind), "{kind}");
    }
    assert_eq!(Cli::OpenCode.name(), "opencode");
}
