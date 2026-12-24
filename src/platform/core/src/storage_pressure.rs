//! Shared quota-pressure thresholds and overflow-safe classification.

/// Warning threshold as a percentage of quota.
pub const WARNING_PERCENT: u128 = 85;
/// Critical threshold as a percentage of quota.
pub const CRITICAL_PERCENT: u128 = 95;

pub const LEVEL_OK: &str = "ok";
pub const LEVEL_WARNING: &str = "warning";
pub const LEVEL_CRITICAL: &str = "critical";

/// Overflow-safe usage classification (uses `u128` multiplication).
pub fn classify_usage(quota_bytes: u64, used_bytes: u64) -> &'static str {
    if quota_bytes == 0 {
        return LEVEL_CRITICAL;
    }
    let used = u128::from(used_bytes) * 100;
    let quota = u128::from(quota_bytes);
    if used_bytes >= quota_bytes || used >= quota * CRITICAL_PERCENT {
        LEVEL_CRITICAL
    } else if used >= quota * WARNING_PERCENT {
        LEVEL_WARNING
    } else {
        LEVEL_OK
    }
}

/// The bytes to free before the usage is `ok` again: what is used beyond the last byte below the warning
/// threshold. With a zero quota that is everything.
pub fn bytes_over_ok(quota_bytes: u64, used_bytes: u64) -> u64 {
    // The first byte of `warning` is the warning share of the quota, rounded up; it never exceeds the quota.
    let warning = (u128::from(quota_bytes) * WARNING_PERCENT).div_ceil(100) as u64;
    used_bytes.saturating_sub(warning.saturating_sub(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_thresholds_zero_quota_and_over_quota() {
        assert_eq!(WARNING_PERCENT, 85);
        assert_eq!(CRITICAL_PERCENT, 95);

        assert_eq!(classify_usage(0, 0), LEVEL_CRITICAL);
        assert_eq!(classify_usage(0, 10), LEVEL_CRITICAL);

        assert_eq!(classify_usage(100, 0), LEVEL_OK);
        assert_eq!(classify_usage(100, 84), LEVEL_OK);
        assert_eq!(classify_usage(100, 85), LEVEL_WARNING);
        assert_eq!(classify_usage(100, 94), LEVEL_WARNING);
        assert_eq!(classify_usage(100, 95), LEVEL_CRITICAL);
        assert_eq!(classify_usage(100, 100), LEVEL_CRITICAL);
        assert_eq!(classify_usage(100, 150), LEVEL_CRITICAL);
    }

    #[test]
    fn avoids_overflow_near_u64_max() {
        assert_eq!(classify_usage(u64::MAX, 0), LEVEL_OK);
        assert_eq!(classify_usage(u64::MAX, u64::MAX), LEVEL_CRITICAL);

        let warn_exact = (u128::from(u64::MAX) * WARNING_PERCENT).div_ceil(100) as u64;
        assert_eq!(classify_usage(u64::MAX, warn_exact - 1), LEVEL_OK);
        assert_eq!(classify_usage(u64::MAX, warn_exact), LEVEL_WARNING);

        let crit_exact = (u128::from(u64::MAX) * CRITICAL_PERCENT).div_ceil(100) as u64;
        assert_eq!(classify_usage(u64::MAX, crit_exact - 1), LEVEL_WARNING);
        assert_eq!(classify_usage(u64::MAX, crit_exact), LEVEL_CRITICAL);
    }

    #[test]
    fn freeing_the_bytes_over_ok_reaches_ok_and_one_less_does_not() {
        assert_eq!(bytes_over_ok(100, 0), 0);
        assert_eq!(bytes_over_ok(100, 84), 0);
        assert_eq!(bytes_over_ok(100, 85), 1);
        assert_eq!(bytes_over_ok(100, 95), 11);
        assert_eq!(bytes_over_ok(100, 100), 16);
        assert_eq!(bytes_over_ok(0, 0), 0);
        assert_eq!(bytes_over_ok(0, 10), 10);
        for (quota, used) in [(100, 85), (100, 100), (1, 1), (7, 9), (u64::MAX, u64::MAX)] {
            let over = bytes_over_ok(quota, used);
            assert_eq!(
                classify_usage(quota, used - over),
                LEVEL_OK,
                "{quota} {used}"
            );
            assert_ne!(
                classify_usage(quota, used - over + 1),
                LEVEL_OK,
                "{quota} {used}"
            );
        }
    }
}
