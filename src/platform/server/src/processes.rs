//! What a client of an agent starts may leave its process tree and its terminal session, so neither says whose
//! it is. It inherits its line's mark in the environment, and is found by that.

use rustix::process::{Pid, Signal, kill_process};
use std::time::Duration;

/// The environment variable that carries the mark.
pub const MARK: &str = "HORNHOOF_LINE";

/// Where the programs of an agent's line are looked for: where the ship's image says it to the server, so that
/// a line's shell finds all the image has, `node` and `npm` in `/usr/local/bin` with them.
pub fn search_path() -> String {
    std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into())
}

/// Now, as `stat` counts the start of a process: ticks since the boot, 100 a second on Linux, which is what the
/// two decimals of `uptime` give. 0 where it cannot be read.
pub fn now() -> u64 {
    let uptime = std::fs::read_to_string("/proc/uptime").unwrap_or_default();
    let first = uptime.split_whitespace().next().unwrap_or_default();
    first.replace('.', "").parse().unwrap_or(0)
}

/// Ends every process started at `since` or later (0: whenever) whose mark `pick` takes, except those of the
/// terminal session `spare` (a client that stays). Read from `/proc`: a ship and a joined computer are Linux. It looks again until a look finds none,
/// so that a process forked meanwhile goes too.
pub fn end_marked(since: u64, spare: Option<i32>, pick: impl Fn(&str) -> bool) {
    for _ in 0..20 {
        let mut found = false;
        for entry in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
            let pid = entry.file_name().to_str().and_then(|n| n.parse().ok());
            let Some(pid) = pid else { continue };
            // A zombie and another user's process give nothing to read.
            let Ok(env) = std::fs::read(entry.path().join("environ")) else {
                continue;
            };
            let mark = env.split(|byte| *byte == 0).find_map(|var| {
                let value = var.strip_prefix(MARK.as_bytes())?.strip_prefix(b"=")?;
                std::str::from_utf8(value).ok()
            });
            if !mark.is_some_and(&pick) {
                continue;
            }
            let Some((session, start)) = stat(pid) else {
                continue;
            };
            if start < since || spare == Some(session) {
                continue;
            }
            if let Some(pid) = Pid::from_raw(pid) {
                found |= kill_process(pid, Signal::KILL).is_ok();
            }
        }
        if !found {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Every path a process of this user stands on: its folder, its program, its open files and the files its command
/// names (a script is read once and stays open nowhere).
pub fn held() -> Vec<std::path::PathBuf> {
    let mut held = Vec::new();
    for process in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let at = process.path();
        let links = ["cwd", "exe"].map(|name| at.join(name)).into_iter();
        let open = std::fs::read_dir(at.join("fd"))
            .into_iter()
            .flatten()
            .flatten();
        let links = links.chain(open.map(|file| file.path()));
        held.extend(links.filter_map(|link| std::fs::read_link(link).ok()));
        let command = std::fs::read(at.join("cmdline")).unwrap_or_default();
        let words = command.split(|byte| *byte == 0);
        let paths = words.filter_map(|word| std::str::from_utf8(word).ok());
        held.extend(paths.filter(|word| word.starts_with('/')).map(Into::into));
    }
    held
}

/// Marks a line's program as what the kernel takes first when memory runs out, before any server; what it
/// starts from then on inherits it. Raising the number needs no rights.
pub fn expendable(pid: u32) {
    let _ = std::fs::write(format!("/proc/{pid}/oom_score_adj"), "500");
}

/// The terminal session of a process and when it started: the 4th and the 20th field after its name in `stat`.
fn stat(pid: i32) -> Option<(i32, u64)> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let mut fields = stat.rsplit_once(')')?.1.split_whitespace();
    let session = fields.nth(3)?.parse().ok()?;
    Some((session, fields.nth(15)?.parse().ok()?))
}
