//! What the processes of this user stand on.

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
