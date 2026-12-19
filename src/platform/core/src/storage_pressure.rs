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
