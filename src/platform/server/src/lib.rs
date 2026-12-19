//! Platform services of the server: documents, sessions, storage, work dispatch, the owner link
//! and the in-process ports. Slices reach them by this crate's path; the platform reaches slices
//! only through the [`catalog::Catalog`] the application installs at start.
pub mod catalog;
pub mod documents;
pub mod facts;
pub mod operations;
pub mod owner_link;
pub mod ports;
pub mod runtime;
pub mod sessions;
pub mod storage;
pub mod system;
pub mod work;
