use super::*;

// ---- environment ----------------------------------------------------------------------------------------------

#[test]
fn only_granted_variables_can_be_read_and_the_rest_is_refused_not_unset() {
    let _world = World::new();
    set("HORNHOOF_A", "a");
    set("SECRET", "no");
    let r = slice(&["HORNHOOF_A", "HORNHOOF_UNSET"]);
    assert_eq!(r.env("HORNHOOF_A").unwrap().as_deref(), Some("a"));
    assert_eq!(r.env("HORNHOOF_UNSET").unwrap(), None);
    for name in [
        "SECRET",
        "HORNHOOF_AB",
        "HORNHOOF_CX",
        "hornhoof_a",
        "",
        "APP_DATA_DIR",
        "PATH",
    ] {
        assert_eq!(
            r.env(name).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied,
            "{name:?}"
        );
        assert!(r.env_os(name).is_err());
        assert!(r.env_path(name).is_err());
    }
    set("HORNHOOF_A", "");
    assert_eq!(r.env_path("HORNHOOF_A").unwrap(), None);
    assert_eq!(
        slice(&[]).env("HORNHOOF_A").unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
}

#[test]
#[should_panic(expected = "bad environment rule")]
fn a_malformed_environment_rule_is_refused_by_the_host() {
    Resources::new("shared/probe", &["lower"], &[]);
}

#[test]
fn the_host_may_not_grant_a_pattern_a_base_key_or_a_test_switch() {
    for bad in [
        "*",
        "HORNHOOF_*",
        "HORNHOOF_CX_A*",
        "",
        "Lower",
        "A B",
        "APP_DATA_DIR",
        "APP_SYSTEM_DIR",
        "HORNHOOF_PRIVATE_DIR",
        "HORNHOOF_HULLS_DIR",
        "PATH",
        "HOME",
        "HORNHOOF_LINK_TEST_API",
        "HORNHOOF_MACHINE_TEST_CA",
        "HORNHOOF_CX_MOCK",
        "HORNHOOF_ENGINE_TEST",
    ] {
        assert!(rules::check_env_rule(bad).is_err(), "{bad:?}");
    }
    for good in [
        "HORNHOOF_FRPC_PATH",
        "APP_DATA_QUOTA_BYTES",
        "HORNHOOF_INSTANCE",
        "A1",
    ] {
        assert!(rules::check_env_rule(good).is_ok(), "{good:?}");
    }
}

#[test]
#[should_panic(expected = "test switch")]
fn resources_new_refuses_a_test_switch_too() {
    Resources::new("shared/probe", &["HORNHOOF_LINK_TEST_API"], &[]);
}

// ---- grants -----------------------------------------------------------------------------------------------------

#[test]
fn a_folder_that_was_not_granted_is_refused_and_a_granted_one_is_made_on_first_use() {
    let world = World::new();
    let r = slice(&[]);
    refused(r.dir("data"));
    refused(r.dir(""));
    refused(r.dir("../owned"));
    let own = r.dir("own").unwrap();
    assert!(own.is_writable());
    assert_eq!(own.path(), world.root.join("data/owned"));
    own.write("a/b.txt", b"x", 0o600).unwrap();
    assert_eq!(own.read("a/b.txt").unwrap(), b"x");
}

#[test]
fn a_read_only_grant_reads_but_never_changes_anything() {
    let world = World::new();
    std::fs::create_dir_all(world.root.join("data/viewed/d")).unwrap();
    std::fs::write(world.root.join("data/viewed/f.txt"), b"seen").unwrap();
    let view = slice(&[]).dir("view").unwrap();
    assert!(!view.is_writable());
    assert_eq!(view.read("f.txt").unwrap(), b"seen");
    assert_eq!(view.list("").unwrap().len(), 2);
    refused(view.write("f.txt", b"no", 0o600));
    refused(view.write_new("g.txt", b"no", 0o600));
    refused(view.append("f.txt", b"no", 0o600));
    refused(view.create_dir_all("e", 0o700));
    refused(view.remove_file("f.txt"));
    refused(view.remove_dir("d"));
    refused(view.remove_dir_all("d"));
    refused(view.rename("f.txt", "h.txt"));
    refused(view.set_mode("f.txt", 0o777));
    assert_eq!(
        std::fs::read(world.root.join("data/viewed/f.txt")).unwrap(),
        b"seen"
    );
    // A smaller folder keeps the right it came from.
    assert!(!view.sub("d").unwrap().is_writable());
    // A read-only grant does not make its folder.
    std::fs::remove_dir_all(world.root.join("data/viewed")).unwrap();
    assert_eq!(
        slice(&[]).dir("view").unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
}

#[test]
fn a_name_limit_keeps_the_slice_to_its_own_files_in_a_shared_root() {
    let world = World::new();
    let shared = world.data("");
    for (name, content) in [("other-slice.key", "not yours"), ("identity.pk8", "mine")] {
        std::fs::write(shared.join(name), content).unwrap();
    }
    set("HORNHOOF_PRIVATE_DIR", &shared);
    let private = slice(&[]).dir("private").unwrap();
    assert_eq!(private.read("identity.pk8").unwrap(), b"mine");
    private.write("run/cfg", b"c", 0o600).unwrap();
    for rel in [
        "other-slice.key",
        "./other-slice.key",
        "x/../other-slice.key",
    ] {
        refused(private.read(rel));
        refused(private.write(rel, b"x", 0o600));
        refused(private.remove_file(rel));
        refused(private.stat(rel));
        refused(private.join(rel));
    }
    let names: Vec<_> = private
        .list("")
        .unwrap()
        .into_iter()
        .map(|e| e.name)
        .collect();
    assert!(names.contains(&OsString::from("identity.pk8")));
    assert!(
        !names.contains(&OsString::from("other-slice.key")),
        "{names:?}"
    );
    assert_eq!(
        std::fs::read(shared.join("other-slice.key")).unwrap(),
        b"not yours"
    );
}

#[test]
fn an_unconfigured_root_is_not_found_and_a_secret_root_never_falls_back_to_the_data_by_itself() {
    let world = World::new();
    let r = slice(&[]);
    assert_eq!(r.dir("hulls").unwrap_err().kind(), io::ErrorKind::NotFound);
    assert_eq!(r.dir("system").unwrap_err().kind(), io::ErrorKind::NotFound);
    assert_eq!(
        r.dir("private").unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
    assert!(!world.root.join("data/identity.pk8").exists());
    let private = world.root.join("private");
    set("HORNHOOF_PRIVATE_DIR", &private);
    set("HORNHOOF_HULLS_DIR", world.outside());
    std::fs::create_dir_all(world.root.join("system")).unwrap();
    set("APP_SYSTEM_DIR", world.root.join("system"));
    let granted = r.dir("private").unwrap();
    assert_eq!(granted.path(), std::fs::canonicalize(&private).unwrap());
    assert_eq!(
        r.dir("hulls").unwrap().read("secret.txt").unwrap(),
        b"secret"
    );
    assert_eq!(
        r.dir("system").unwrap().path(),
        world.root.join("system/canon")
    );
}

#[test]
fn a_private_grant_goes_to_the_data_folder_only_when_it_says_so() {
    let world = World::new();
    let r = Resources::new("shared/probe-fall", &[], FALLING).with_lookup(lookup);
    let at_data = r.dir("agent").unwrap();
    assert_eq!(at_data.path(), world.root.join("data/agent-runtime"));
    assert_eq!(r.dir("none").unwrap_err().kind(), io::ErrorKind::NotFound);
    set("HORNHOOF_PRIVATE_DIR", world.root.join("private"));
    assert_eq!(
        r.dir("agent").unwrap().path(),
        world.root.join("private/agent-runtime")
    );
}

#[test]
#[should_panic(expected = "may fall back")]
fn only_a_private_sub_folder_may_fall_back_and_only_to_the_data() {
    static BAD: &[Grant] = &[Grant {
        name: "x",
        root: Root::OwnPrivate,
        sub: "k",
        write: true,
        only: &[],
        fallback: Some(Root::Data),
    }];
    Resources::new("shared/probe", &[], BAD);
}

#[test]
#[should_panic(expected = "bad sub-folder")]
fn a_grant_that_climbs_out_of_its_root_is_refused_by_the_host() {
    static BAD: &[Grant] = &[Grant {
        name: "x",
        root: Root::Data,
        sub: "../x",
        write: true,
        only: &[],
        fallback: None,
    }];
    Resources::new("shared/probe", &[], BAD);
}

#[test]
#[should_panic(expected = "never granted")]
fn the_whole_data_folder_is_never_granted() {
    static BAD: &[Grant] = &[Grant {
        name: "x",
        root: Root::Data,
        sub: "",
        write: true,
        only: &[],
        fallback: None,
    }];
    Resources::new("shared/probe", &[], BAD);
}

#[test]
#[should_panic(expected = "granted twice")]
fn a_folder_name_is_granted_once() {
    static BAD: &[Grant] = &[
        Grant {
            name: "x",
            root: Root::Data,
            sub: "a",
            write: true,
            only: &[],
            fallback: None,
        },
        Grant {
            name: "x",
            root: Root::Data,
            sub: "b",
            write: true,
            only: &[],
            fallback: None,
        },
    ];
    Resources::new("shared/probe", &[], BAD);
}
