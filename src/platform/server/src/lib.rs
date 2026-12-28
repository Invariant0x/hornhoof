//! Platform services of the server: documents, sessions, storage, work dispatch, the owner link
//! and the in-process ports. Slices reach them by this crate's path; the platform reaches slices
//! only through the [`catalog::Catalog`] the application installs at start.
/// The longest text of a letter or of an answer, in bytes: a technical size only, so that the answer of a
/// paid turn is not lost.
pub const TEXT_BYTES: usize = 1 << 20;
/// The most a JSON body that carries answers is, on every way of theirs: one of [`TEXT_BYTES`] escaped, with
/// what goes around it. No slice sets a smaller limit of its own on such a way.
pub const BODY_BYTES: usize = 8 * TEXT_BYTES;

pub mod access;
pub mod activity;
pub mod aicore;
pub mod blocks;
pub mod catalog;
pub mod documents;
pub mod download;
pub mod errors;
pub mod facts;
pub mod git_address;
mod machine_door;
pub mod memory;
#[cfg(test)]
mod open_rule;
pub mod operations;
pub mod origin;
pub mod owner_command;
pub mod owner_link;
pub mod ports;
pub mod processes;
pub mod public_tls;
pub mod resources;
pub mod sessions;
pub mod speech;
pub mod storage;
pub mod system;
pub mod turn_rules;
pub mod update;
pub mod words;
pub mod work;

/// Fails when this test binary was built from another tree than the one under check (`app_core::tree`).
#[cfg(test)]
#[test]
fn built_from_the_tree_under_check() {
    app_core::tree::assert_built_in_checked_tree(env!("CARGO_MANIFEST_DIR"));
}
