//! A test again in a process of its own.
use std::path::{Path, PathBuf};

/// Runs `command` (this test binary, in the environment it was given) on the calling test alone: what it
/// printed, once that one test ran there and passed.
fn passed_alone(command: &mut std::process::Command) -> String {
    let current = std::thread::current().name().unwrap().to_string();
    let output = command
        .args(["--exact", &current, "--test-threads=1", "--nocapture"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let printed = format!(
        "stdout:\n{stdout}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "{printed}"
    );
    printed
}

/// The calling test again in a process of its own with a cleared environment, in which `marker`, `HOME`,
/// `TMPDIR`, `APP_DATA_DIR` and `HORNHOOF_PRIVATE_DIR` name `dir`; `vars` are set after them. Returns what
/// it printed, once it passed there.
pub(super) fn clean_child(marker: &str, dir: &Path, vars: &[(&str, PathBuf)]) -> String {
    let own = [
        marker,
        "HOME",
        "TMPDIR",
        "APP_DATA_DIR",
        "HORNHOOF_PRIVATE_DIR",
    ];
    passed_alone(
        std::process::Command::new(std::env::current_exe().unwrap())
            .env_clear()
            .envs(own.map(|name| (name, dir)))
            .envs(vars.iter().map(|(name, value)| (name, value))),
    )
}
