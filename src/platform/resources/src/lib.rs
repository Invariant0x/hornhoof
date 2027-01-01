//! Container limits and interactive resource selection for Hornhoof.

pub mod limits;
pub mod wizard;

/// Fails when this test binary was built from another tree than the one under check (`app_core::tree`).
#[cfg(test)]
#[test]
fn built_from_the_tree_under_check() {
    app_core::tree::assert_built_in_checked_tree(env!("CARGO_MANIFEST_DIR"));
}

/// Resources available to Docker.
pub mod docker {
    use serde::{Deserialize, Serialize};

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct HostInfo {
        pub cpus: u32,
        pub memory: u64,
    }
}

pub use docker::HostInfo;

/// A result with a user-facing error message.
pub type Result<T> = std::result::Result<T, String>;
