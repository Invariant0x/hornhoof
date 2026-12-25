//! How much memory this installation can still take.

/// Bytes still free: what the container may use less what is really held in it (its programs' own memory,
/// swapped out or not), or what the machine has available when that is less: beside a neighbour the machine's
/// number decides. `None`: not told (not Linux).
pub fn free() -> Option<u64> {
    let read = |path: &str| std::fs::read_to_string(path).unwrap_or_default();
    free_of(
        &read("/proc/meminfo"),
        &read("/sys/fs/cgroup/memory.max"),
        &read("/sys/fs/cgroup/memory.stat"),
        &read("/sys/fs/cgroup/memory.swap.current"),
    )
}

fn free_of(meminfo: &str, max: &str, stat: &str, swap: &str) -> Option<u64> {
    let field = |text: &str, name: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(name))
            .and_then(|rest| rest.split_whitespace().next())
            .and_then(|number| number.parse::<u64>().ok())
    };
    let machine = field(meminfo, "MemAvailable:").map(|kb| kb * 1024);
    // "max": no limit of the container's own.
    let container = max.trim().parse::<u64>().ok().map(|max| {
        let held = field(stat, "anon ").unwrap_or(0) + swap.trim().parse::<u64>().unwrap_or(0);
        max.saturating_sub(held)
    });
    machine.into_iter().chain(container).min()
}

#[cfg(test)]
mod tests {
    use super::free_of;

    const MACHINE: &str = "MemTotal: 8000000 kB\nMemAvailable:    3000 kB\n";

    #[test]
    fn the_smaller_of_the_container_and_the_machine_is_free() {
        let stat = "file 999999\nanon 600000\n";
        assert_eq!(free_of(MACHINE, "max\n", stat, ""), Some(3000 * 1024));
        assert_eq!(
            free_of(MACHINE, "1000000\n", stat, "100000\n"),
            Some(300_000)
        );
        assert_eq!(
            free_of(MACHINE, "900000000\n", stat, "0"),
            Some(3000 * 1024)
        );
        assert_eq!(free_of(MACHINE, "500000\n", stat, "0"), Some(0));
        assert_eq!(free_of("", "", "", ""), None);
    }
}
