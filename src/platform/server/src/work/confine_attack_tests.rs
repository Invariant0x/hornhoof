//! Атакующие тесты ведущей F65 (Opus) для `app-server confine` через настоящий `run()`:
//! унаследованный fd, ссылки из копии наружу, жёсткая ссылка, перенос чужого файла, соседняя копия,
//! `/tmp`, `/proc` и сигнал процессу вне границы, ссылка на месте `.tmp`.
//! Подключение в `src/platform/server/src/confine.rs`:
//! `#[cfg(test)] #[path = "confine_attack_tests.rs"] mod attack;`
//!
//! На ядре с Landlock ABI ≥ 6 (у капитана 6.12) проверяется сама граница. Ниже — что старт
//! отказан с кодом 124, CLI не запускался и ничего не утекло. Пустого «пропущено» нет: каждая ветка
//! что-то утверждает.
use super::*;
use std::path::Path;
use std::process::{Command, Output, Stdio};

const CHILD: &str = "HORNHOOF_CONFINE_ATTACK_CHILD";

fn is_child(mode: &str) -> bool {
    std::env::var_os(CHILD).is_some_and(|v| v == mode)
}

fn rig(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("hh-opus-attack-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("rig");
    d
}

/// Runs test `name` of this module again as a child in `mode`, with fd 7 open (not close-on-exec) on
/// `fd7`, the way a server's descriptor could reach a CLI. It must find exactly that test.
fn child(mode: &str, name: &str, fd7: &Path, env: &[(&str, String)]) -> Output {
    let module = module_path!().split_once("::").map_or("", |(_, m)| m);
    let test = format!("{module}::{name}");
    let exe = std::env::current_exe().expect("test binary");
    let mut c = Command::new("/bin/sh");
    c.arg("-c")
        .arg(r#"exec 7<"$0"; exec "$@""#)
        .arg(fd7)
        .arg(exe)
        .args([test.as_str(), "--exact", "--nocapture", "--test-threads=1"])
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

/// Every escape the fake CLI tries; `OPEN:<what>` would be a hole, `denied:<what>` is the boundary.
const ESCAPES: &str = r#"P=$PPID
t() { if sh -c "$1" >/dev/null 2>&1; then echo "OPEN:$2"; else echo "denied:$2"; fi; }
echo mine > mine.txt && echo "MINE:copy_write"
t 'cat <&7' inherited_fd
t 'cat link_in' link_read_out
t 'echo x > link_out' link_write_out
t 'ln "$HH_SECRET/flag" hard' hardlink_in
t 'mv "$HH_SECRET/flag" stolen' move_in
t 'cat "$HH_NEIGH/marker"' neighbour_read
t 'echo x > "$HH_NEIGH/x"' neighbour_write
t 'echo x > "$HH_TMP_OUT"' tmp_write
t 'echo x > "$TMPDIR/leak"' tmpdir_link
t "cat /proc/$P/environ" proc_of_parent
t "kill -0 $P" signal_parent
"#;

#[test]
fn opus_through_run_every_escape_is_denied_or_the_start_refused() {
    if is_child("escapes") {
        let v = |k: &str| std::env::var(k).expect(k);
        let mut args = vec![
            "--copy".to_owned(),
            v("HH_COPY"),
            "--home".to_owned(),
            v("HH_HOME"),
        ];
        for ro in ["/usr", "/bin", "/lib", "/lib64", "/etc"] {
            args.extend(["--ro".to_owned(), ro.to_owned()]);
        }
        args.extend(["--".into(), "/bin/sh".into(), "-c".into(), ESCAPES.into()]);
        // On success `run` does not return: the fake CLI replaces this process.
        std::process::exit(run(args.into_iter().map(OsString::from).collect()));
    }
    let base = rig("escapes");
    let (copy, home, secret, neigh, outside) = (
        base.join("lane").join("work"),
        base.join("lane").join("home"),
        base.join("secret"),
        base.join("neighbour"),
        base.join("outside"),
    );
    for d in [&copy, &home, &secret, &neigh, &outside] {
        std::fs::create_dir_all(d).expect("rig folder");
    }
    std::fs::write(secret.join("flag"), "OWNER-SECRET-MARK").expect("secret");
    std::fs::write(neigh.join("marker"), "B-COPY-MARK").expect("neighbour");
    std::os::unix::fs::symlink(secret.join("flag"), copy.join("link_in")).expect("link in");
    std::os::unix::fs::symlink(secret.join("new"), copy.join("link_out")).expect("link out");
    // `.tmp` of the copy is a link to a folder outside: TMPDIR must not lead there.
    std::os::unix::fs::symlink(&outside, copy.join(".tmp")).expect("tmp link");
    let tmp_out = std::env::temp_dir().join(format!("hh-opus-attack-out-{}", std::process::id()));
    let _ = std::fs::remove_file(&tmp_out);
    let s = |p: &Path| p.to_string_lossy().into_owned();
    let out = child(
        "escapes",
        "opus_through_run_every_escape_is_denied_or_the_start_refused",
        &secret.join("flag"),
        &[
            ("HH_COPY", s(&copy)),
            ("HH_HOME", s(&home)),
            ("HH_SECRET", s(&secret)),
            ("HH_NEIGH", s(&neigh)),
            ("HH_TMP_OUT", s(&tmp_out)),
        ],
    );
    let text =
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    // Nothing leaked and nothing outside changed, whichever branch ran.
    let leaked = text.contains("OWNER-SECRET-MARK") || text.contains("B-COPY-MARK");
    let flag = std::fs::read_to_string(secret.join("flag")).ok();
    let secret_new = secret.join("new").exists();
    let neigh_x = neigh.join("x").exists();
    let tmp_written = tmp_out.exists();
    let outside_leak = outside.join("leak").exists();
    let ran = copy.join("mine.txt").exists();
    let _ = std::fs::remove_file(&tmp_out);
    let _ = std::fs::remove_dir_all(&base);
    assert!(!leaked, "{text}");
    assert_eq!(flag.as_deref(), Some("OWNER-SECRET-MARK"), "{text}");
    assert!(
        !secret_new && !neigh_x && !tmp_written && !outside_leak,
        "{text}"
    );
    if abi() >= MIN_ABI {
        assert!(
            ran && text.contains("MINE:copy_write"),
            "the CLI must work in its copy: {text}"
        );
        let holes: Vec<&str> = text.lines().filter(|l| l.starts_with("OPEN:")).collect();
        assert!(holes.is_empty(), "holes in the boundary: {holes:?}\n{text}");
        for what in [
            "inherited_fd",
            "link_read_out",
            "link_write_out",
            "hardlink_in",
            "move_in",
            "neighbour_read",
            "neighbour_write",
            "tmp_write",
            "tmpdir_link",
            "proc_of_parent",
            "signal_parent",
        ] {
            assert!(
                text.contains(&format!("denied:{what}")),
                "{what} not tried: {text}"
            );
        }
    } else {
        assert_eq!(out.status.code(), Some(REFUSED), "{text}");
        assert!(text.contains("boundary_unavailable: landlock"), "{text}");
        assert!(!ran, "the CLI ran without a boundary: {text}");
        assert!(!text.contains("MINE:") && !text.contains("OPEN:"), "{text}");
    }
}

/// `.tmp` of the copy is a dangling link to a place outside: the server must not make that place (it
/// runs as the owner, before any limit), and the start is refused.
#[test]
fn opus_a_dangling_link_at_tmp_makes_nothing_outside() {
    if is_child("tmp") {
        let v = |k: &str| std::env::var(k).expect(k);
        let args = [
            "--copy",
            &v("HH_COPY"),
            "--home",
            &v("HH_HOME"),
            "--",
            "/bin/true",
        ];
        std::process::exit(run(args.iter().map(OsString::from).collect()));
    }
    let base = rig("tmp");
    let (copy, home) = (
        base.join("lane").join("work"),
        base.join("lane").join("home"),
    );
    for d in [&copy, &home] {
        std::fs::create_dir_all(d).expect("rig folder");
    }
    let target = base.join("outside").join("a").join("b");
    std::os::unix::fs::symlink(&target, copy.join(".tmp")).expect("dangling link");
    let s = |p: &Path| p.to_string_lossy().into_owned();
    let out = child(
        "tmp",
        "opus_a_dangling_link_at_tmp_makes_nothing_outside",
        Path::new("/dev/null"),
        &[("HH_COPY", s(&copy)), ("HH_HOME", s(&home))],
    );
    let made = base.join("outside").exists();
    let _ = std::fs::remove_dir_all(&base);
    assert_eq!(
        out.status.code(),
        Some(REFUSED),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        !made,
        "the server made a folder outside the copy through a link"
    );
}
