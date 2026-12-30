//! The folders where work of this server is done, which outlive a restart.
use super::super::Dir;

/// Where a hand-in and a task's package work: `run` on the private volume. `/tmp` of a ship is small and held in
/// memory, agents fill it, and a full one must not stop a hand-in. A test's data folder is too long for a socket
/// path, and each test process needs a folder of its own.
fn run_dir() -> std::io::Result<Dir> {
    #[cfg(not(test))]
    {
        let runtime = super::super::resources().dir("runtime")?;
        // Made when missing, no link followed, closed to others.
        runtime.create_dir_all("run", 0o700)?;
        let stat = runtime.stat("run")?;
        if !stat.is_dir() {
            return Err(std::io::Error::other("Could not prepare the provider's folder"));
        }
        if stat.mode & 0o777 != 0o700 {
            runtime.set_mode("run", 0o700)?;
        }
        runtime.sub("run")
    }
    #[cfg(test)]
    return super::super::resources().scratch_short(&format!("t{}", std::process::id()));
}

const LANES: &str = "lanes";

pub(super) fn lanes_root() -> std::io::Result<Dir> {
    let run = run_dir()?;
    run.create_dir_all(LANES, 0o700)?;
    run.sub(LANES)
}
