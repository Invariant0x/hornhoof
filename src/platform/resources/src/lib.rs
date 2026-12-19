//! Container limits and interactive resource selection for Hornhoof.

pub mod limits;
pub mod wizard;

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
