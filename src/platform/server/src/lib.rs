//! Platform services of the server: documents, sessions, storage, work dispatch, the owner link
//! and the in-process ports. Slices reach them by this crate's path; the platform reaches slices
//! only through the [`catalog::Catalog`] the application installs at start.
pub mod access;
pub mod activity;
pub mod catalog;
pub mod documents;
mod errors;
pub mod facts;
mod machine_door;
#[cfg(test)]
mod open_rule;
pub mod operations;
pub mod origin;
pub mod owner_command;
pub mod owner_link;
pub mod ports;
pub mod resources;
pub mod sessions;
pub mod storage;
pub mod system;
pub mod update;
pub mod work;

/// Fails when this test binary was built from another tree than the one under check (`app_core::tree`).
#[cfg(test)]
#[test]
fn built_from_the_tree_under_check() {
    app_core::tree::assert_built_in_checked_tree(env!("CARGO_MANIFEST_DIR"));
}
