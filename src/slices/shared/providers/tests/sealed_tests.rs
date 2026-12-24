//! What a live ship holds sealed was written before the sealing moved into the platform: it still opens.
use super::{open, seal};

/// `seal(&[7; 32], b"scope-a", …)` as the code of be7b9bda wrote it.
const OLD: &str = "484852310fbde47412db612f383d6e53579a5eb476fad748a7c37f45d45af5fd355a4151cd96b1858a6c17d7a92e288a9c444332c304";

#[test]
fn bytes_sealed_by_the_old_code_still_open() {
    let old: Vec<u8> = (0..OLD.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&OLD[at..at + 2], 16).unwrap())
        .collect();
    let said = b"sealed by the old code";
    assert_eq!(open(&[7; 32], b"scope-a", &old).unwrap(), said);
    assert!(open(&[7; 32], b"scope-b", &old).is_err());
    // And what is sealed now has the same shape.
    let new = seal(&[7; 32], b"scope-a", said).unwrap();
    assert_eq!((&new[..4], new.len()), (&old[..4], old.len()));
}
