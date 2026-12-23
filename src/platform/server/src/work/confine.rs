//! F07/F45/F66: `app-server confine`, the boundary a lane's CLI works in on its own when the owner
//! granted it and unprivileged namespaces are refused (the captain's Docker refuses `unshare --user`).
//!
//! Before the CLI runs, this process limits itself and everything it starts:
//! - Landlock (ABI ≥ [`MIN_ABI`]): read-write only the lane's copy and its CLI home, read-only the
//!   given system and CLI folders, a few character devices; nothing else (no data, private, lanes
//!   folders, no `/tmp`, no `/proc`). TCP: connect only to the given ports, bind none. Abstract unix
//!   sockets and signals only within the domain. ptrace and `/proc/<pid>` of processes outside the
//!   domain are refused by Landlock itself.
//! - seccomp: `socket(AF_UNIX)` and `io_uring_setup` are refused. Landlock ABI 6 does not govern
//!   connecting to a named unix socket (another lane's tmux, an app-server socket); a connected pair
//!   (`socketpair`, what node and shells use for children) still works.
//! - descriptors beyond 0/1/2 are closed at exec, `no_new_privs`, then `restrict_self` and exec.
//!
//! Any step failing stops the start with [`REFUSED`] before the CLI runs; the lane keeps `plan`.
//! The only `unsafe` is [`raw`], one system call: no crate in the lock file wraps Landlock or seccomp.
use std::ffi::OsString;
use std::fs::File;
use std::os::unix::io::AsRawFd;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;

/// The subcommand of the server binary.
pub const ARG: &str = "confine";
/// Landlock ABI 6 (Linux 6.12) scopes abstract unix sockets and signals; below it a CLI could signal
/// the server or reach other lanes' abstract sockets, so the boundary is not offered.
pub const MIN_ABI: u32 = 6;
/// Exit status when the boundary could not be set; the CLI did not run.
pub const REFUSED: i32 = 124;

const EXECUTE: u64 = 1;
const WRITE_FILE: u64 = 1 << 1;
const READ_FILE: u64 = 1 << 2;
const READ_DIR: u64 = 1 << 3;
const TRUNCATE: u64 = 1 << 14;
const IOCTL_DEV: u64 = 1 << 15;
/// Every file system right up to ABI 6.
const FS_ALL: u64 = (1 << 16) - 1;
const READ_ONLY: u64 = EXECUTE | READ_FILE | READ_DIR;
const DEVICE: u64 = READ_FILE | WRITE_FILE | TRUNCATE | IOCTL_DEV;
const NET_BIND_TCP: u64 = 1;
const NET_CONNECT_TCP: u64 = 1 << 1;
const SCOPE_ABSTRACT_UNIX_SOCKET: u64 = 1;
const SCOPE_SIGNAL: u64 = 1 << 1;
const RULE_PATH_BENEATH: usize = 1;
const RULE_NET_PORT: usize = 2;
const CREATE_RULESET_VERSION: usize = 1;

const SYS_CLOSE_RANGE: usize = 436;
const SYS_IO_URING_SETUP: u32 = 425;
const SYS_LANDLOCK_CREATE_RULESET: usize = 444;
const SYS_LANDLOCK_ADD_RULE: usize = 445;
const SYS_LANDLOCK_RESTRICT_SELF: usize = 446;
const CLOSE_RANGE_CLOEXEC: usize = 4;
const PR_SET_SECCOMP: usize = 22;
const PR_SET_NO_NEW_PRIVS: usize = 38;
const PR_GET_NO_NEW_PRIVS: usize = 39;
const SECCOMP_MODE_FILTER: usize = 2;
const ENOSYS: i32 = 38;

#[cfg(target_arch = "x86_64")]
mod arch {
    pub const PRCTL: usize = 157;
    pub const SOCKET: u32 = 41;
    pub const AUDIT: u32 = 0xC000_003E;
}
#[cfg(target_arch = "aarch64")]
mod arch {
    pub const PRCTL: usize = 167;
    pub const SOCKET: u32 = 198;
    pub const AUDIT: u32 = 0xC000_00B7;
}
#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
mod arch {
    pub const PRCTL: usize = 0;
    pub const SOCKET: u32 = 0;
    pub const AUDIT: u32 = 0;
}

/// One system call; `Err(errno)` on failure. Elsewhere than Linux on x86_64/aarch64: `ENOSYS`.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn raw(nr: usize, a: [usize; 5]) -> Result<usize, i32> {
    let ret: usize;
    // SAFETY: a plain `syscall` instruction with the kernel's register convention; rcx and r11 are
    // declared clobbered, no stack is used. Pointer arguments point to values that live across the call.
    unsafe {
        core::arch::asm!(
            "syscall",
            inlateout("rax") nr => ret,
            in("rdi") a[0], in("rsi") a[1], in("rdx") a[2], in("r10") a[3], in("r8") a[4],
            lateout("rcx") _, lateout("r11") _,
            options(nostack)
        );
    }
    errno(ret)
}

#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
fn raw(nr: usize, a: [usize; 5]) -> Result<usize, i32> {
    let ret: usize;
    // SAFETY: a plain `svc 0` with the kernel's register convention (x8 number, x0..x4 arguments, x0
    // result), no stack is used. Pointer arguments point to values that live across the call.
    unsafe {
        core::arch::asm!(
            "svc 0",
            in("x8") nr,
            inlateout("x0") a[0] => ret,
            in("x1") a[1], in("x2") a[2], in("x3") a[3], in("x4") a[4],
            options(nostack)
        );
    }
    errno(ret)
}

#[cfg(not(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
)))]
fn raw(_nr: usize, _a: [usize; 5]) -> Result<usize, i32> {
    Err(ENOSYS)
}

#[cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
fn errno(ret: usize) -> Result<usize, i32> {
    // The kernel returns -errno, i.e. the top 4095 values.
    if ret > usize::MAX - 4095 {
        Err(i32::try_from(0usize.wrapping_sub(ret)).unwrap_or(ENOSYS))
    } else {
        Ok(ret)
    }
}

fn addr<T>(v: &T) -> usize {
    std::ptr::from_ref(v).addr()
}

/// The Landlock ABI of this kernel; 0 when there is none (ENOSYS, or disabled: EOPNOTSUPP).
pub fn abi() -> u32 {
    raw(
        SYS_LANDLOCK_CREATE_RULESET,
        [0, 0, CREATE_RULESET_VERSION, 0, 0],
    )
    .ok()
    .and_then(|v| u32::try_from(v).ok())
    .unwrap_or(0)
}

/// Whether this thread already has `no_new_privs`; proves the system call path on this machine.
pub fn no_new_privs() -> Result<bool, i32> {
    raw(arch::PRCTL, [PR_GET_NO_NEW_PRIVS, 0, 0, 0, 0]).map(|v| v == 1)
}

/// What to confine and what to run.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub copy: PathBuf,
    pub home: PathBuf,
    pub read_only: Vec<PathBuf>,
    pub tcp: Vec<u16>,
    pub command: Vec<OsString>,
}

/// `--copy C --home H [--ro P]... [--tcp N]... -- BIN ARGS...`
pub fn parse(args: &[OsString]) -> Result<Plan, String> {
    let mut plan = Plan::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.to_str() {
            Some("--copy") => plan.copy = value(&mut it, a)?.into(),
            Some("--home") => plan.home = value(&mut it, a)?.into(),
            Some("--ro") => plan.read_only.push(value(&mut it, a)?.into()),
            Some("--tcp") => plan.tcp.push(
                value(&mut it, a)?
                    .to_str()
                    .and_then(|p| p.parse().ok())
                    .ok_or("--tcp needs a port")?,
            ),
            Some("--") => {
                plan.command = it.cloned().collect();
                break;
            }
            _ => return Err(format!("unknown argument {}", a.to_string_lossy())),
        }
    }
    let absolute = |p: &PathBuf| p.is_absolute() && p.parent().is_some();
    if !absolute(&plan.copy) || !absolute(&plan.home) || !plan.read_only.iter().all(absolute) {
        return Err("copy, home and read-only folders must be absolute and not /".into());
    }
    if plan.command.is_empty() {
        return Err("no command after --".into());
    }
    Ok(plan)
}

fn value(it: &mut std::slice::Iter<'_, OsString>, flag: &OsString) -> Result<OsString, String> {
    it.next()
        .cloned()
        .ok_or_else(|| format!("{} needs a value", flag.to_string_lossy()))
}

// The kernel reads these; Rust never does.
#[allow(dead_code)]
#[repr(C)]
struct RulesetAttr {
    handled_fs: u64,
    handled_net: u64,
    scoped: u64,
}

#[allow(dead_code)]
#[repr(C, packed)]
struct PathBeneath {
    allowed: u64,
    parent_fd: i32,
}

#[allow(dead_code)]
#[repr(C, packed)]
struct NetPort {
    allowed: u64,
    port: u64,
}

#[allow(dead_code)]
#[repr(C)]
struct SockFilter {
    code: u16,
    jt: u8,
    jf: u8,
    k: u32,
}

#[allow(dead_code)]
#[repr(C)]
struct SockFprog {
    len: u16,
    filter: *const SockFilter,
}

const LD_W_ABS: u16 = 0x20;
const JEQ_K: u16 = 0x15;
const JGE_K: u16 = 0x35;
const RET_K: u16 = 0x06;
const RET_ERRNO_EACCES: u32 = 0x0005_0000 | 13;
const RET_ALLOW: u32 = 0x7fff_0000;
const X32_BIT: u32 = 0x4000_0000;
const AF_UNIX: u32 = 1;

/// The seccomp program: another architecture or x32 → refused; `socket(AF_UNIX, …)` and
/// `io_uring_setup` → EACCES; everything else allowed.
fn program() -> [SockFilter; 10] {
    let f = |code, jt, jf, k| SockFilter { code, jt, jf, k };
    [
        f(LD_W_ABS, 0, 0, 4),               // 0: arch
        f(JEQ_K, 0, 6, arch::AUDIT),        // 1: native → 2, else → 8
        f(LD_W_ABS, 0, 0, 0),               // 2: nr
        f(JGE_K, 4, 0, X32_BIT),            // 3: x32 → 8
        f(JEQ_K, 1, 0, arch::SOCKET),       // 4: socket → 6
        f(JEQ_K, 2, 3, SYS_IO_URING_SETUP), // 5: io_uring_setup → 8, else → 9
        f(LD_W_ABS, 0, 0, 16),              // 6: args[0], low word
        f(JEQ_K, 0, 1, AF_UNIX),            // 7: AF_UNIX → 8, else → 9
        f(RET_K, 0, 0, RET_ERRNO_EACCES),   // 8
        f(RET_K, 0, 0, RET_ALLOW),          // 9
    ]
}

/// Sets `no_new_privs` and the seccomp program on this thread (and what it execs).
pub fn refuse_unix_sockets() -> Result<(), String> {
    raw(arch::PRCTL, [PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0])
        .map_err(|e| format!("no_new_privs: errno {e}"))?;
    let filter = program();
    let prog = SockFprog {
        len: u16::try_from(filter.len()).unwrap_or(0),
        filter: filter.as_ptr(),
    };
    raw(
        arch::PRCTL,
        [PR_SET_SECCOMP, SECCOMP_MODE_FILTER, addr(&prog), 0, 0],
    )
    .map_err(|e| format!("seccomp: errno {e}"))?;
    Ok(())
}

const DEVICES: [&str; 6] = [
    "/dev/null",
    "/dev/zero",
    "/dev/full",
    "/dev/random",
    "/dev/urandom",
    "/dev/tty",
];

fn add_path(ruleset: usize, path: &std::path::Path, allowed: u64) -> Result<(), String> {
    // A missing system folder (no /lib64 here) is simply not granted.
    let Ok(file) = File::open(path) else {
        return Ok(());
    };
    let is_dir = file.metadata().map(|m| m.is_dir()).unwrap_or(false);
    let allowed = if is_dir {
        allowed
    } else {
        allowed & (EXECUTE | WRITE_FILE | READ_FILE | TRUNCATE | IOCTL_DEV)
    };
    let rule = PathBeneath {
        allowed,
        parent_fd: file.as_raw_fd(),
    };
    raw(
        SYS_LANDLOCK_ADD_RULE,
        [ruleset, RULE_PATH_BENEATH, addr(&rule), 0, 0],
    )
    .map(drop)
    .map_err(|e| format!("rule for {}: errno {e}", path.display()))
}

/// Limits this thread (and what it execs) by Landlock as `plan` says. The ruleset descriptor is
/// close-on-exec.
pub fn restrict(plan: &Plan) -> Result<(), String> {
    let found = abi();
    if found < MIN_ABI {
        return Err(format!("landlock ABI {found}, need {MIN_ABI}"));
    }
    let attr = RulesetAttr {
        handled_fs: FS_ALL,
        handled_net: NET_BIND_TCP | NET_CONNECT_TCP,
        scoped: SCOPE_ABSTRACT_UNIX_SOCKET | SCOPE_SIGNAL,
    };
    let ruleset = raw(
        SYS_LANDLOCK_CREATE_RULESET,
        [addr(&attr), std::mem::size_of::<RulesetAttr>(), 0, 0, 0],
    )
    .map_err(|e| format!("ruleset: errno {e}"))?;
    add_path(ruleset, &plan.copy, FS_ALL)?;
    add_path(ruleset, &plan.home, FS_ALL)?;
    for p in &plan.read_only {
        add_path(ruleset, p, READ_ONLY)?;
    }
    for d in DEVICES {
        add_path(ruleset, std::path::Path::new(d), DEVICE)?;
    }
    for port in &plan.tcp {
        let rule = NetPort {
            allowed: NET_CONNECT_TCP,
            port: u64::from(*port),
        };
        raw(
            SYS_LANDLOCK_ADD_RULE,
            [ruleset, RULE_NET_PORT, addr(&rule), 0, 0],
        )
        .map_err(|e| format!("rule for port {port}: errno {e}"))?;
    }
    refuse_unix_sockets()?;
    raw(SYS_LANDLOCK_RESTRICT_SELF, [ruleset, 0, 0, 0, 0])
        .map_err(|e| format!("restrict_self: errno {e}"))?;
    Ok(())
}

/// The subcommand: `--probe` prints the ABI; otherwise confine and exec. Returns only on failure.
pub fn run(args: Vec<OsString>) -> i32 {
    if args.first().and_then(|a| a.to_str()) == Some("--probe") {
        let found = abi();
        let verdict = if found >= MIN_ABI {
            "ok"
        } else {
            "unavailable"
        };
        println!("landlock_abi={found} need={MIN_ABI} {verdict}");
        return if found >= MIN_ABI { 0 } else { REFUSED };
    }
    let fail = |why: String| {
        eprintln!("boundary_unavailable: landlock: {why}");
        REFUSED
    };
    let plan = match parse(&args) {
        Ok(p) => p,
        Err(e) => return fail(e),
    };
    let tmp = plan.copy.join(".tmp");
    if let Err(e) = std::fs::create_dir_all(&tmp) {
        return fail(format!("temp folder: {e}"));
    }
    // Every inherited descriptor beyond 0/1/2 closes at exec.
    if let Err(e) = raw(SYS_CLOSE_RANGE, [3, 0xFFFF_FFFF, CLOSE_RANGE_CLOEXEC, 0, 0]) {
        return fail(format!("close_range: errno {e}"));
    }
    if let Err(e) = restrict(&plan) {
        return fail(e);
    }
    let (bin, rest) = plan.command.split_at(1);
    let err = std::process::Command::new(&bin[0])
        .args(rest)
        .current_dir(&plan.copy)
        .env("TMPDIR", &tmp)
        .exec();
    eprintln!("confine: exec {}: {err}", bin[0].to_string_lossy());
    127
}

#[cfg(test)]
#[path = "confine_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "confine_attack_tests.rs"]
mod attack;
