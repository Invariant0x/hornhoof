//! Whether a test binary was built from the tree under check.
//!
//! Trees that share one cargo target directory can run a binary another tree built: cargo compares the mtimes of
//! sources by relative path, so a newer build elsewhere looks fresh here, and the tests pass or fail on someone
//! else's code. Every crate of the workspace carries one anchor test at its root,
//! `#[test] fn built_from_the_tree_under_check` calling `assert_built_in_checked_tree(env!("CARGO_MANIFEST_DIR"))`
//! (required by `standard/packages.mjs`), which compares the crate folder the binary was compiled from with
//! - the crate folder cargo runs the test for (`CARGO_MANIFEST_DIR` at run time, set by `cargo test`), so a plain
//!   `cargo test` in a tree that shares its target catches the foreign binary too;
//! - the tree the standard checks (`HORNHOOF_TREE`, set by `standard/check.mjs` for every cargo step).
//!
//! A binary started by hand, with neither variable, has nothing to compare with and passes.

use std::path::{Path, PathBuf};

/// Panics when this binary was built from another tree than the one under check: see [`foreign_build`].
pub fn assert_built_in_checked_tree(manifest_dir: &str) {
    let var = |name| {
        std::env::var_os(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    if let Some(problem) = foreign_build(
        Path::new(manifest_dir),
        var("CARGO_MANIFEST_DIR").as_deref(),
        var("HORNHOOF_TREE").as_deref(),
    ) {
        panic!("{problem}");
    }
}

/// Why a binary compiled in `built` (the crate folder at compile time) does not belong to this run: `running` is the
/// crate folder cargo runs it for, `tree` the tree under check. `None` when it belongs or there is nothing to compare.
pub fn foreign_build(built: &Path, running: Option<&Path>, tree: Option<&Path>) -> Option<String> {
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let built = real(built);
    let hint = "the shared target directory holds another tree's build; touch the sources of this tree and build again";
    if let Some(running) = running.map(real).filter(|running| *running != built) {
        return Some(format!(
            "this test binary was built from {} but cargo runs it for {}: {hint}",
            built.display(),
            running.display(),
        ));
    }
    if let Some(tree) = tree.map(real).filter(|tree| !built.starts_with(tree)) {
        return Some(format!(
            "this test binary was built from {} but the tree under check is {}: {hint}",
            built.display(),
            tree.display(),
        ));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::foreign_build;
    use std::path::Path;

    const BUILT: &str = "/trees/a/src/platform/core";

    #[test]
    fn a_binary_of_the_tree_under_check_belongs() {
        let built = Path::new(BUILT);
        assert_eq!(
            foreign_build(built, Some(built), Some(Path::new("/trees/a"))),
            None
        );
        assert_eq!(
            foreign_build(built, None, None),
            None,
            "nothing to compare with"
        );
    }

    #[test]
    fn a_plain_cargo_test_catches_a_binary_built_in_another_tree() {
        let problem = foreign_build(
            Path::new(BUILT),
            Some(Path::new("/trees/b/src/platform/core")),
            None,
        );
        let problem = problem.expect("another tree's binary");
        assert!(
            problem.contains("but cargo runs it for /trees/b/src/platform/core"),
            "{problem}"
        );
    }

    #[test]
    fn the_standard_catches_a_binary_built_outside_the_tree_it_checks() {
        let problem = foreign_build(Path::new(BUILT), None, Some(Path::new("/trees/b")))
            .expect("outside the tree");
        assert!(
            problem.contains("but the tree under check is /trees/b"),
            "{problem}"
        );
        let sibling = foreign_build(
            Path::new("/trees/ab/src/platform/core"),
            None,
            Some(Path::new("/trees/a")),
        );
        assert!(
            sibling.is_some(),
            "a sibling folder with the same prefix is another tree"
        );
    }
}
