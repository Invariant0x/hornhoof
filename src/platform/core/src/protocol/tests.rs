use super::*;

#[test]
fn identifiers_accept_clean_ascii_and_reject_traversal_or_noise() {
    for ok in ["a", "sess-1", "cmd_01.ok", "A9-z_0"] {
        assert_eq!(SessionId::parse(ok).unwrap().as_str(), ok);
        assert_eq!(CommandId::parse(ok).unwrap().as_str(), ok);
        assert_eq!(EventId::parse(ok).unwrap().as_str(), ok);
        assert_eq!(EntityId::parse(ok).unwrap().as_str(), ok);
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
        assert!(SessionId::parse(bad).is_none(), "{bad}");
        assert!(CommandId::parse(bad).is_none(), "{bad}");
        assert!(EventId::parse(bad).is_none(), "{bad}");
        assert!(EntityId::parse(bad).is_none(), "{bad}");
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
        "", "0.0", "0.1", "1", "1.0.0", "v1.0", "1. 0", "-1.0", "65536.0",
    ] {
        assert!(SchemaVersion::parse(bad).is_none(), "{bad}");
    }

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
fn unknown_version_is_rejected_without_mutating_saved_state() {
    let v1 = SchemaVersion::new(1, 0).unwrap();
    let policy = VersionPolicy::exact(v1);
    let mut save = SaveEnvelope::new(v1, vec!["initial".to_owned()]);
    let snapshot = save.clone();

    let mut called = false;
    let err_future = save.try_apply(SchemaVersion::new(9, 0).unwrap(), policy, |state| {
        called = true;
        state.push("corrupted".to_owned());
        Ok::<(), ()>(())
    });
    assert!(matches!(
        err_future,
        Err(UpdateError::Version(VersionError::UnknownMajor { .. }))
    ));
    assert!(!called);
    assert_eq!(save, snapshot);

    let err_bad_raw = save.try_apply_raw("99.unknown", policy, |state| {
        called = true;
        state.push("corrupted".to_owned());
        Ok::<(), ()>(())
    });
    assert!(matches!(
        err_bad_raw,
        Err(UpdateError::Version(VersionError::InvalidFormat(_)))
    ));
    assert!(!called);
    assert_eq!(save, snapshot);

    let ok = save.try_apply_raw("1.0", policy, |state| {
        state.push("applied".to_owned());
        Ok::<(), ()>(())
    });
    assert_eq!(ok, Ok(Compatibility::Exact));
    assert_eq!(save.revision(), 1);
    assert_eq!(
        save.state(),
        &vec!["initial".to_owned(), "applied".to_owned()]
    );
}

#[test]
fn command_and_event_envelopes_carry_no_required_domain_fields() {
    let v1 = SchemaVersion::new(1, 0).unwrap();
    let cmd = Command::new(
        CommandId::parse("cmd-1").unwrap(),
        SessionId::parse("sess-1").unwrap(),
        FeatureId::parse("workspace/alpha").unwrap(),
        v1,
        "record.save",
        Some(0),
        1_700_000_000_000,
        (),
    )
    .unwrap();
    assert_eq!(cmd.kind, "record.save");
    assert_eq!(cmd.expected_revision, Some(0));

    let ev = Event::new(
        EventId::parse("ev-1").unwrap(),
        1,
        cmd.session.clone(),
        cmd.target.clone(),
        Some(cmd.id.clone()),
        v1,
        "record.saved",
        1_700_000_000_050,
        "opaque-payload",
    )
    .unwrap();
    assert_eq!(ev.seq, 1);
    assert_eq!(ev.payload, "opaque-payload");

    assert!(matches!(
        Command::new(
            CommandId::parse("cmd-2").unwrap(),
            SessionId::parse("sess-1").unwrap(),
            FeatureId::parse("workspace/alpha").unwrap(),
            v1,
            "Bad Kind!",
            None,
            0,
            (),
        ),
        Err(ProtocolError::InvalidKind(_))
    ));
}
