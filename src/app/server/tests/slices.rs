//! Tests of slices that run the built server. build.rs takes `tests/binary.rs` of every slice this build has: a
//! build without a slice has neither its command nor its test.
include!(concat!(env!("OUT_DIR"), "/binary_tests.rs"));
