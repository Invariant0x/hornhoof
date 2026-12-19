//! The caller must still own the message when the model returns or its timeout fires.

pub const MODEL_SECS: u64 = 240;
pub const UPSTREAM_SECS: u64 = MODEL_SECS - 15;
pub const PEER_SECS: u64 = MODEL_SECS + 15;
pub const JOB_SECS: u64 = PEER_SECS + 15;
pub const LETTER_MS: u64 = (JOB_SECS + 20) * 1000;
/// Прежний лимит владения (lease) сохраняется без изменений.
pub const LEASE_MS: u64 = 300_000;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deadlines_are_strictly_nested_and_fit_lease() {
        let limits = [
            UPSTREAM_SECS * 1000,
            MODEL_SECS * 1000,
            PEER_SECS * 1000,
            JOB_SECS * 1000,
            LETTER_MS,
            LEASE_MS,
        ];
        assert!(limits.windows(2).all(|pair| pair[0] < pair[1]));
        assert_eq!(LEASE_MS, 300_000);
    }
}
