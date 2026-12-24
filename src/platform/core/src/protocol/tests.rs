use super::*;

#[test]
fn identifiers_accept_clean_ascii_and_reject_traversal_or_noise() {
    for ok in ["a", "sess-1", "cmd_01.ok", "A9-z_0"] {
        assert_eq!(CommandId::parse(ok).unwrap().as_str(), ok);
    }
    let too_long = "a".repeat(MAX_TOKEN_LEN + 1);
    for bad in [
        "",
        ".",
        "..",
        "../escape",
        "a..b",
        "-lead",
        "trail-",
        ".dot",
        "dot.",
        "has space",
        "slash/id",
        "кириллица",
        &too_long,
    ] {
        assert!(CommandId::parse(bad).is_none(), "{bad}");
    }
}

#[test]
fn schema_version_parsing_and_compatibility_matrix() {
    let v1_0 = SchemaVersion::parse("1.0").unwrap();
    let v1_2 = SchemaVersion::parse("1.2").unwrap();
    let v1_3 = SchemaVersion::parse("1.3").unwrap();
    let v2_0 = SchemaVersion::parse("2.0").unwrap();
    assert_eq!(v1_2.to_string(), "1.2");
    assert!(v1_0 < v1_2 && v1_2 < v2_0);

    for bad in [
        "", "0.0", "0.1", "01.0", "00.1", "1.00", "1.01", "1", "1.0.0", "v1.0", "1. 0", "-1.0",
        "65536.0",
    ] {
        assert!(SchemaVersion::parse(bad).is_none(), "{bad}");
    }
    assert_eq!(SchemaVersion::parse("1.10").unwrap().to_string(), "1.10");

    let policy = VersionPolicy::range(1, 1, 2).unwrap();
    assert_eq!(policy.check(v1_2), Ok(Compatibility::Exact));
    assert_eq!(
        policy.check(SchemaVersion::new(1, 1).unwrap()),
        Ok(Compatibility::CompatibleUpgrade {
            from: SchemaVersion::new(1, 1).unwrap(),
            to: v1_2,
        })
    );
    assert!(matches!(
        policy.check(v1_0),
        Err(VersionError::UnsupportedMinor {
            min_minor: 1,
            max_minor: 2,
            ..
        })
    ));
    assert!(matches!(
        policy.check(v1_3),
        Err(VersionError::UnsupportedMinor {
            min_minor: 1,
            max_minor: 2,
            ..
        })
    ));
    assert!(matches!(
        policy.check(v2_0),
        Err(VersionError::UnknownMajor { .. })
    ));
}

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
