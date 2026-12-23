//! F07/F45/F66: a lane's CLI works on its own (reads, writes, runs commands, builds and tests without a
//! question per action) only inside its own work copy, behind an execution boundary that Hornhoof
//! holds, the same for every CLI (handoff20/WORKSPACE.md). Fail closed: without a
//! checked copy, a working boundary and confirmed flags the lane keeps today's `plan` arguments.
//!
//! Two boundaries, the first that works here is used. **Landlock** (`app-server confine`, platform
//! `confine.rs`): the server binary limits itself by Landlock ABI ≥ 6 and seccomp, then execs the CLI;
//! it needs no privilege, which is why it comes first (the captain's Docker refuses `unshare --user`).
//! **Namespaces**, plain util-linux, no new dependency: `unshare` gives the CLI its own user, mount and
//! pid namespaces. Inside, tmpfs hides `/tmp`, the lanes, the data and the private folders, only the
//! lane's own copy and its CLI home are bound back, `/proc` is hidden (no other process, no
//! `/proc/<pid>/root`), and `setpriv` drops every capability before the CLI runs, so nothing mounted
//! can be undone. Inherited descriptors 3–9 are closed; one above 9 (the shell cannot close it) stops
//! the start with `boundary_unavailable: fd`. Every refusal has a code the lane writes and logs.
use super::{Cli, Dir};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Why a lane keeps `plan`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Refusal {
    /// No enabled local assignment to this profile.
    NotAssigned,
    /// The work copy is not the folder the server made for this lane.
    CopyOutside,
    /// The boundary does not hold here; the code says why (`landlock`, `tools`, `namespaces`, `fd`,
    /// `cli_hidden`).
    IsolationUnavailable(&'static str),
    /// This CLI's flags for working without questions are not confirmed for its installed version.
    FlagsUnverified,
    /// The CLI's home is not the lane's own (`<lane dir>/home`): a home that other runs read (the
    /// profile's) must never be written by a CLI on its own.
    HomeOutside,
    /// The lane's own home could not be made or given its sign-in.
    HomeUnavailable,
}

impl Refusal {
    /// The reason as the lane shows and logs it.
    pub(super) fn code(self) -> String {
        match self {
            Refusal::NotAssigned => "not_assigned".into(),
            Refusal::CopyOutside => "copy_outside".into(),
            Refusal::IsolationUnavailable(why) => format!("boundary_unavailable: {why}"),
            Refusal::FlagsUnverified => "flags_unverified".into(),
            Refusal::HomeOutside => "home_outside".into(),
            Refusal::HomeUnavailable => "home_unavailable".into(),
        }
    }
}

/// What a lane runs inside when autonomy holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Boundary {
    pub kind: Kind,
    pub copy: PathBuf,
    pub home: PathBuf,
}

/// How the boundary is held.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// `exe confine …`: Landlock and seccomp; `read_only` are the system and CLI folders.
    Landlock {
        exe: PathBuf,
        read_only: Vec<PathBuf>,
    },
    /// `unshare … setpriv …`: what is `hidden` is covered by tmpfs.
    Namespaces {
        unshare: PathBuf,
        setpriv: PathBuf,
        hidden: Vec<PathBuf>,
    },
}

/// The only TCP port a CLI on its own may connect to: its provider's HTTPS API. Never the server's port.
pub(super) const PORTS: [u16; 1] = [443];

/// The folders every CLI reads and runs from. Not `/tmp`, `/proc`, `/home`, `/data`, `/var`.
const SYSTEM: [&str; 6] = ["/usr", "/lib", "/lib64", "/bin", "/sbin", "/etc"];

/// The arguments that let a CLI work without a question per action. Only inside [`Boundary`]: the
/// boundary, not the CLI's questions, keeps it within its copy. From the installed versions' `--help`
/// on the captain's machine: Kimi 2.10.0 `--auto` (never ask; not `--yolo`). Antigravity 1.5.28
/// `--mode auto` ("auto-approve edits and safe commands, prompt on irreversible actions", from its
/// binary): on Linux its Auto mode needs its own terminal sandbox, which needs unprivileged user
/// namespaces; where they are refused (the captain's Docker) the CLI falls back to asking before
/// commands. It never gets more than that here: its `--dangerously-skip-permissions` is the captain's
/// decision (handoff20/WORKSPACE.md §3.3).
pub(super) fn flags(cli: Cli) -> Option<&'static [&'static str]> {
    match cli {
        Cli::Claude => Some(&[
            "--permission-mode",
            "acceptEdits",
            "--tools",
            "Bash,Read,Edit,Write,Glob,Grep",
            "--allowedTools",
            "Bash,Read,Edit,Write,Glob,Grep",
        ]),
        Cli::Antigravity => Some(&["--mode", "auto"]),
        Cli::Kimi => Some(&["--auto"]),
        // F07/F66 (F65 O4): OpenCode never works on its own here; no flags are confirmed for it.
        Cli::OpenCode => None,
    }
}

/// The lane's copy, if `work` is exactly the folder `work` of the lane's held folder: both are held
/// folders of the slice (the platform opened every step without following a link, so their paths are
/// real), and `work` stands there as a folder, not a link.
pub(super) fn checked_copy(lane: &Dir, work: &Dir) -> Result<PathBuf, Refusal> {
    let expected = lane.join("work").map_err(|_| Refusal::CopyOutside)?;
    let stat = lane.stat("work").map_err(|_| Refusal::CopyOutside)?;
    if !stat.is_dir() || stat.is_symlink() || work.path() != expected {
        return Err(Refusal::CopyOutside);
    }
    Ok(expected)
}

/// Decides whether a lane starts on its own, and with which boundary.
pub(super) fn decide(
    cli: Cli,
    assigned: bool,
    copy: Result<PathBuf, Refusal>,
    boundary: Result<Boundary, &'static str>,
) -> Result<(Boundary, &'static [&'static str]), Refusal> {
    if !assigned {
        return Err(Refusal::NotAssigned);
    }
    let copy = copy?;
    let flags = flags(cli).ok_or(Refusal::FlagsUnverified)?;
    let boundary = boundary.map_err(Refusal::IsolationUnavailable)?;
    if boundary.copy != copy {
        return Err(Refusal::CopyOutside);
    }
    // F1 (F65): the home of a lane on its own is its own, `<lane dir>/home`; never the profile's
    // home, another lane's, the lane folder itself or anything above it.
    if copy.parent().map(|lane| lane.join(HOME)) != Some(boundary.home.clone()) {
        return Err(Refusal::HomeOutside);
    }
    Ok((boundary, flags))
}

/// The home of a lane on its own, inside its lane folder: `<lane dir>/home`. Only this lane, and
/// only on its own, ever runs with it.
pub(super) const HOME: &str = "home";

/// The CLI's sign-in in its home: what the server copies into a lane's own home, and nothing else (no
/// settings, hooks, plugins, history). Claude keeps it in `.credentials.json` (or `.sealed`, from its
/// binary), Kimi in `credentials/` (what the sign-in check looks for). Antigravity: none known, its
/// sign-in may sit in a keyring; the owner signs in inside the lane (the login screen is the owner's
/// action, F54).
pub(super) fn sign_in(cli: Cli) -> &'static [&'static str] {
    match cli {
        Cli::Claude => &[".credentials.json", ".credentials.json.sealed"],
        Cli::Kimi => &["credentials"],
        Cli::Antigravity => &[],
        // No sign-in of OpenCode is ever copied: its lane reaches the gateway with a token of its own.
        Cli::OpenCode => &[],
    }
}

/// Copies the CLI's sign-in from the profile's home (`from`, the home's name `rel` in it) into the
/// lane's own home, once: a name already there is kept (the CLI may have renewed it). Plain files only,
/// and the plain files of a folder; a link is neither followed nor copied. Nothing ever goes back.
pub(super) fn seed(cli: Cli, from: &Dir, rel: &Path, lane: &Dir) -> std::io::Result<()> {
    let home = Path::new(HOME);
    for name in sign_in(cli) {
        let (src, dst) = (rel.join(name), home.join(name));
        if lane.exists(&dst) {
            continue;
        }
        let Ok(stat) = from.stat(&src) else {
            continue;
        };
        if stat.is_file() {
            lane.write(&dst, &from.read(&src)?, 0o600)?;
        } else if stat.is_dir() {
            lane.create_dir_all(&dst, 0o700)?;
            for entry in from.list(&src)? {
                let file = src.join(&entry.name);
                if from.stat(&file).is_ok_and(|m| m.is_file()) {
                    lane.write(dst.join(&entry.name), &from.read(&file)?, 0o600)?;
                }
            }
        }
    }
    Ok(())
}

/// The lane's own home after the decision. On its own: made (private) when missing and kept between
/// its starts. Otherwise removed: a home a CLI wrote on its own is never run outside the boundary, and
/// a new assignment starts from an empty home.
pub(super) fn settle_home(lane: &Dir, on_its_own: bool) -> std::io::Result<()> {
    if on_its_own {
        lane.create_dir_all(HOME, 0o700)
    } else if lane.exists(HOME) {
        lane.remove_dir_all(HOME)
    } else {
        Ok(())
    }
}

/// Runs in the new namespaces as their root, then hands the CLI over without capabilities.
/// Paths arrive as arguments, never inside the script text.
const SCRIPT: &str = r#"set -eu
exec 3<&- 4<&- 5<&- 6<&- 7<&- 8<&- 9<&-
for f in /proc/self/fd/*; do
  n=${f##*/}
  case $n in 0|1|2) ;; *) if [ -e "$f" ]; then echo "boundary_unavailable: fd $n" >&2; exit 125; fi ;; esac
done
copy=$1; home=$2; shift 2
exec 3<"$copy" 4<"$home"
while [ "$#" -gt 0 ] && [ "$1" != "--" ]; do
  mount -t tmpfs -o mode=0755,nosuid,nodev hornhoof-hidden "$1"
  shift
done
shift
mkdir -p "$copy" "$home"
mount --no-canonicalize --bind /proc/self/fd/3 "$copy"
mount --no-canonicalize --bind /proc/self/fd/4 "$home"
exec 3<&- 4<&-
mount -t tmpfs -o mode=0555,nosuid,nodev,noexec hornhoof-proc /proc
cd "$copy"
exec "$@"
"#;

/// The command line of `bin args` inside `b`.
pub(super) fn wrap(b: &Boundary, bin: &Path, args: &[String]) -> (PathBuf, Vec<String>) {
    match &b.kind {
        Kind::Landlock { exe, read_only } => {
            let mut a: Vec<String> = vec![app_platform::work::confine::ARG.into()];
            let path = |p: &Path| p.to_string_lossy().into_owned();
            a.extend([
                "--copy".into(),
                path(&b.copy),
                "--home".into(),
                path(&b.home),
            ]);
            for r in read_only {
                a.extend(["--ro".into(), path(r)]);
            }
            for port in PORTS {
                a.extend(["--tcp".into(), port.to_string()]);
            }
            a.push("--".into());
            a.push(path(bin));
            a.extend(args.iter().cloned());
            (exe.clone(), a)
        }
        Kind::Namespaces {
            unshare,
            setpriv,
            hidden,
        } => namespaces(unshare, setpriv, hidden, b, bin, args),
    }
}

fn namespaces(
    unshare: &Path,
    setpriv: &Path,
    hidden: &[PathBuf],
    b: &Boundary,
    bin: &Path,
    args: &[String],
) -> (PathBuf, Vec<String>) {
    let mut a: Vec<String> = [
        "--user",
        "--map-root-user",
        "--mount",
        "--pid",
        "--fork",
        "--kill-child",
        "/bin/sh",
        "-c",
        SCRIPT,
        "hornhoof-boundary",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    a.push(b.copy.to_string_lossy().into_owned());
    a.push(b.home.to_string_lossy().into_owned());
    a.extend(hidden.iter().map(|h| h.to_string_lossy().into_owned()));
    a.push("--".into());
    a.push(setpriv.to_string_lossy().into_owned());
    for x in [
        "--inh-caps=-all",
        "--ambient-caps=-all",
        "--bounding-set=-all",
        "--no-new-privs",
    ] {
        a.push(x.into());
    }
    a.push(bin.to_string_lossy().into_owned());
    a.extend(args.iter().cloned());
    (unshare.to_path_buf(), a)
}

fn tool(names: &[&str]) -> Option<PathBuf> {
    names.iter().map(PathBuf::from).find(|p| p.is_file())
}

/// The folders a CLI must not see, by what this server keeps there: all of `/tmp` (sockets, other
/// lanes), the temp folder, the data and the private folders. Never `/`, never a folder that holds
/// the CLI itself.
pub(super) fn hidden(bin: &Path, roots: &[PathBuf]) -> Option<Vec<PathBuf>> {
    let mut out: Vec<PathBuf> = Vec::new();
    for r in roots {
        if !r.is_absolute() || r.parent().is_none() || !r.is_dir() {
            continue;
        }
        if bin.starts_with(r) {
            return None;
        }
        if !out.iter().any(|o| r.starts_with(o)) {
            out.retain(|o| !o.starts_with(r));
            out.push(r.clone());
        }
    }
    Some(out)
}

/// What a CLI may read and run under Landlock: the system folders and the folders of its binary (as
/// given and as resolved). `None` when a CLI folder is `/` or holds one of the server's roots (it would
/// open the data, private or lanes folders to it).
pub(super) fn read_only(bin: &Path, roots: &[PathBuf]) -> Option<Vec<PathBuf>> {
    let mut out: Vec<PathBuf> = SYSTEM.iter().map(PathBuf::from).collect();
    let real = bin.canonicalize().ok();
    for dir in [bin.parent(), real.as_deref().and_then(Path::parent)]
        .into_iter()
        .flatten()
    {
        if dir.parent().is_none() || roots.iter().any(|r| r.starts_with(dir)) {
            return None;
        }
        if !out.iter().any(|o| dir.starts_with(o)) {
            out.push(dir.to_path_buf());
        }
    }
    Some(out)
}

/// [`read_only`] for every file the CLI runs, without repeats.
pub(super) fn readable(files: &[PathBuf], roots: &[PathBuf]) -> Option<Vec<PathBuf>> {
    let mut out: Vec<PathBuf> = Vec::new();
    for f in files {
        for d in read_only(f, roots)? {
            if !out.contains(&d) {
                out.push(d);
            }
        }
    }
    Some(out)
}

/// The first boundary that works: Landlock, else namespaces. When neither does, the Landlock reason
/// is the one shown: it is the boundary meant for this kind of machine.
pub(super) fn choose(
    landlock: Result<Boundary, &'static str>,
    namespaces: impl FnOnce() -> Result<Boundary, &'static str>,
) -> Result<Boundary, &'static str> {
    landlock.or_else(|why| namespaces().map_err(|_| why))
}

/// The boundary for a lane, if it works here. `files` are what the CLI runs: its binary and the script
/// it is given (Kimi: node and `main.mjs`); their folders are readable, none may lie in a hidden root.: the tools exist and a trial run of `/bin/true` inside
/// it (same script) ends well. The trial runs once per process; its reason stays.
pub(super) fn boundary(
    files: &[PathBuf],
    copy: &Path,
    home: &Path,
    roots: &[PathBuf],
) -> Result<Boundary, &'static str> {
    choose(landlock(files, copy, home, roots), || {
        namespaced(files, copy, home, roots)
    })
}

fn landlock(
    files: &[PathBuf],
    copy: &Path,
    home: &Path,
    roots: &[PathBuf],
) -> Result<Boundary, &'static str> {
    if app_platform::work::confine::abi() < app_platform::work::confine::MIN_ABI {
        return Err("landlock");
    }
    let exe = std::env::current_exe().map_err(|_| "landlock")?;
    let read = readable(files, roots).ok_or("cli_hidden")?;
    let b = Boundary {
        kind: Kind::Landlock {
            exe,
            read_only: read,
        },
        copy: copy.to_path_buf(),
        home: home.to_path_buf(),
    };
    static TRIAL: OnceLock<Result<(), &'static str>> = OnceLock::new();
    (*TRIAL.get_or_init(|| works(&b).map_err(|_| "landlock"))).map(|()| b)
}

fn namespaced(
    files: &[PathBuf],
    copy: &Path,
    home: &Path,
    roots: &[PathBuf],
) -> Result<Boundary, &'static str> {
    let unshare = tool(&["/usr/bin/unshare", "/bin/unshare"]).ok_or("tools")?;
    let setpriv = tool(&["/usr/bin/setpriv", "/bin/setpriv"]).ok_or("tools")?;
    let mut hide = None;
    for f in files {
        hide = Some(hidden(f, roots).ok_or("cli_hidden")?);
    }
    let hidden = hide.ok_or("cli_hidden")?;
    let b = Boundary {
        kind: Kind::Namespaces {
            unshare,
            setpriv,
            hidden,
        },
        copy: copy.to_path_buf(),
        home: home.to_path_buf(),
    };
    static TRIAL: OnceLock<Result<(), &'static str>> = OnceLock::new();
    (*TRIAL.get_or_init(|| works(&b))).map(|()| b)
}

/// One trial of the boundary with a scratch copy and home and a shell that answers a token: only
/// the real boundary prints it (a binary that is not the server, a test harness, prints something
/// else). `fd` when it refused an inherited descriptor, `namespaces` for any other failure.
pub(super) fn works(b: &Boundary) -> Result<(), &'static str> {
    // A fresh folder of the slice's own per trial (trials may run side by side), removed when dropped.
    let base = super::super::super::resources()
        .temp("autonomy-trial")
        .map_err(|_| "namespaces")?;
    for d in ["copy", "home"] {
        base.create_dir_all(d, 0o700).map_err(|_| "namespaces")?;
    }
    let copy = base.join("copy").map_err(|_| "namespaces")?;
    let home = base.join("home").map_err(|_| "namespaces")?;
    let kind = match &b.kind {
        Kind::Namespaces {
            unshare, setpriv, ..
        } => Kind::Namespaces {
            unshare: unshare.clone(),
            setpriv: setpriv.clone(),
            hidden: vec![base.path().to_path_buf()],
        },
        landlock => landlock.clone(),
    };
    let trial = Boundary { kind, copy, home };
    let args = ["-c".to_owned(), "printf hornhoof-bounded".to_owned()];
    let (bin, args) = wrap(&trial, Path::new("/bin/sh"), &args);
    let out = std::process::Command::new(bin)
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output();
    drop(base);
    match out {
        Ok(o) if o.status.success() && o.stdout == b"hornhoof-bounded" => Ok(()),
        Ok(o) if o.status.code() == Some(125) => Err("fd"),
        _ => Err("namespaces"),
    }
}

#[cfg(test)]
#[path = "../tests/autonomy_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "../tests/autonomy_attack_tests.rs"]
mod attack;
