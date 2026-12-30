//! The canon of new projects, laid out where the rules of work name it.

use crate::crew_words::CANON_DIR;

/// Unpacks the canon unless it lies there. It is packed beside the web client, so a downloaded version brings its own.
pub fn lay_canon() {
    let to = std::path::Path::new(CANON_DIR);
    let dist = std::env::var_os("APP_DIST").map_or_else(|| "dist".into(), std::path::PathBuf::from);
    let packed = dist.join("canon.tgz");
    if to.join("canon-for-projects.md").is_file() || !packed.is_file() {
        return;
    }
    let laid = std::fs::create_dir_all(to).is_ok()
        && std::process::Command::new("tar")
            .arg("-xzf")
            .arg(packed)
            .arg("-C")
            .arg(to)
            .status()
            .is_ok_and(|s| s.success());
    if !laid {
        eprintln!("app-server: the project canon was not laid out in {CANON_DIR}");
    }
}
