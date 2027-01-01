use super::*;

#[test]
fn codes_are_short_snake_case_ids() {
    for good in ["revision_conflict", "a", "lease_expired_2"] {
        assert!(valid_refusal_code(good), "{good}");
    }
    for bad in [
        "",
        "Revision",
        "2fast",
        "with-dash",
        "с кириллицей",
        &"x".repeat(65),
    ] {
        assert!(!valid_refusal_code(bad), "{bad}");
    }
}
