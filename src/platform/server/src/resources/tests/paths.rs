use super::*;

// ---- writes -----------------------------------------------------------------------------------------------------

#[test]
fn a_write_is_whole_private_and_leaves_no_temporary_file() {
    let (_world, own) = world_and_own();
    own.write("k/value.json", b"one", 0o600).unwrap();
    own.write("k/value.json", b"two-longer", 0o600).unwrap();
    assert_eq!(own.read_to_string("k/value.json").unwrap(), "two-longer");
    let stat = own.stat("k/value.json").unwrap();
    assert_eq!((stat.mode, stat.len), (0o600, 10));
    assert_eq!(own.stat("k").unwrap().mode, 0o700);
    let names: Vec<_> = own.list("k").unwrap().into_iter().map(|e| e.name).collect();
    assert_eq!(names, [OsString::from("value.json")]);
    own.write("open.txt", b"x", 0o644).unwrap();
    assert_eq!(own.stat("open.txt").unwrap().mode, 0o644);
}

#[test]
fn append_adds_to_the_end_and_makes_a_private_file() {
    let (_world, own) = world_and_own();
    own.append("k/part", b"one, ", 0o600).unwrap();
    own.append("k/part", b"two", 0o600).unwrap();
    assert_eq!(own.read("k/part").unwrap(), b"one, two");
    assert_eq!(own.stat("k/part").unwrap().mode, 0o600);
}

#[test]
fn write_new_creates_only_when_the_name_is_free() {
    let (_world, own) = world_and_own();
    own.write_new("once.key", b"first", 0o600).unwrap();
    assert_eq!(
        own.write_new("once.key", b"second", 0o600)
            .unwrap_err()
            .kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(own.read("once.key").unwrap(), b"first");
    assert_eq!(own.list("").unwrap().len(), 1, "no temporary file stays");
}

#[test]
fn a_file_name_that_is_a_folder_is_not_replaced_by_a_write() {
    let (_world, own) = world_and_own();
    own.create_dir_all("d", 0o700).unwrap();
    assert!(own.write("d", b"x", 0o600).is_err());
    assert!(own.stat("d").unwrap().is_dir());
    assert_eq!(own.list("").unwrap().len(), 1);
}

#[test]
fn folders_files_listing_rename_and_removal_work_inside_the_folder() {
    let (_world, own) = world_and_own();
    own.create_dir_all("x/y", 0o700).unwrap();
    own.create_dir_all("x/y", 0o700).unwrap();
    own.write("x/y/f", b"1", 0o600).unwrap();
    own.rename("x/y/f", "x/g").unwrap();
    own.rename("x/g", "moved/deep/h").unwrap();
    let kinds: Vec<_> = own
        .list("")
        .unwrap()
        .into_iter()
        .map(|e| (e.name.to_string_lossy().into_owned(), e.kind))
        .collect();
    assert_eq!(
        kinds,
        [("moved".to_owned(), Kind::Dir), ("x".to_owned(), Kind::Dir)]
    );
    assert_eq!(own.read("moved/deep/h").unwrap(), b"1");
    assert!(own.remove_dir("x").is_err(), "not empty");
    own.remove_dir("x/y").unwrap();
    own.remove_dir("x").unwrap();
    own.remove_file("moved/deep/h").unwrap();
    assert_eq!(
        own.remove_file("moved/deep/h").unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
    own.set_mode("moved", 0o750).unwrap();
    assert_eq!(own.stat("moved").unwrap().mode, 0o750);
    let sub = own.sub_create("made/here", 0o700).unwrap();
    sub.write("q", b"q", 0o600).unwrap();
    assert_eq!(own.read("made/here/q").unwrap(), b"q");
    assert_eq!(own.stat("").unwrap().kind, Kind::Dir);
    assert!(own.stat("nothing").is_err());
    assert!(!own.exists("nothing"));
}

#[test]
fn only_a_regular_file_can_be_read() {
    let (_world, own) = world_and_own();
    own.create_dir_all("d", 0o700).unwrap();
    refused(own.read("d"));
}

// ---- temporary space and programs ------------------------------------------------------------------------------

#[test]
fn scratch_is_private_stable_and_named_by_the_slice() {
    let r = Resources::new("shared/probe-scratch", &[], &[]).with_lookup(lookup);
    let name = unique("sockets").replace('.', "");
    let first = r.scratch(&name).unwrap();
    let second = r.scratch(&name).unwrap();
    assert_eq!(first.path(), second.path());
    assert_eq!(
        first.path(),
        canonical_temp().join(format!("hornhoof-shared-probe-scratch-{name}"))
    );
    assert_eq!(first.stat("").unwrap().mode & 0o077, 0);
    first.write("s", b"1", 0o600).unwrap();
    assert_eq!(second.read("s").unwrap(), b"1");
    let other = Resources::new("shared/probe-other", &[], &[]).with_lookup(lookup);
    assert_ne!(other.scratch(&name).unwrap().path(), first.path());
    for bad in ["", "..", "a/b", "a b", "/tmp", "x\0"] {
        refused(r.scratch(bad));
    }
    first.remove_dir_all("s").unwrap();
    std::fs::remove_dir_all(first.path()).unwrap();
    std::fs::remove_dir_all(other.scratch(&name).unwrap().path()).unwrap();
}

#[test]
fn a_scratch_folder_others_can_enter_is_refused() {
    let r = Resources::new("shared/probe-open", &[], &[]).with_lookup(lookup);
    let name = unique("wide").replace('.', "");
    let path = canonical_temp().join(format!("hornhoof-shared-probe-open-{name}"));
    std::fs::create_dir(&path).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o777)).unwrap();
    let result = r.scratch(&name);
    std::fs::remove_dir_all(&path).unwrap();
    refused(result);
}

#[test]
fn a_temporary_folder_is_unique_and_gone_when_dropped() {
    let r = Resources::new("shared/probe-temp", &[], &[]).with_lookup(lookup);
    let (a, b) = (r.temp("case").unwrap(), r.temp("case").unwrap());
    assert_ne!(a.path(), b.path());
    assert!(a.path().starts_with(canonical_temp()));
    a.write("f", b"1", 0o600).unwrap();
    let gone = a.path().to_owned();
    drop(a);
    assert!(!gone.exists());
    assert!(b.path().exists());
    for bad in ["", "../x", "a/b"] {
        refused(r.temp(bad));
    }
}

fn executable(dir: &Path, name: &str, mode: u32) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, b"#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
    path
}

#[test]
fn a_program_comes_from_a_granted_variable_or_from_path_and_must_be_executable() {
    let world = World::new();
    let bin = world.root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let tool = executable(&bin, "tool", 0o755);
    let plain = executable(&bin, "plain", 0o644);
    set("PATH", &bin);
    let r = slice(&["HORNHOOF_TOOL_BIN"]);
    assert_eq!(r.program(None, &["tool"]).unwrap(), Some(tool.clone()));
    assert_eq!(r.program(None, &["plain"]).unwrap(), None);
    assert_eq!(
        r.program(None, &["absent", "tool"]).unwrap(),
        Some(tool.clone())
    );
    assert_eq!(
        r.program(None, &["../bin/tool", "bin/tool", ""]).unwrap(),
        None,
        "a plain name or an absolute path, never a relative path"
    );
    // The variable decides when it is set, even when PATH would find the name.
    set("HORNHOOF_TOOL_BIN", &plain);
    assert_eq!(
        r.program(Some("HORNHOOF_TOOL_BIN"), &["tool"]).unwrap(),
        None
    );
    set("HORNHOOF_TOOL_BIN", &tool);
    assert_eq!(
        r.program(Some("HORNHOOF_TOOL_BIN"), &["plain"]).unwrap(),
        Some(tool)
    );
    assert_eq!(
        r.program(Some("HORNHOOF_OTHER_BIN"), &["tool"])
            .unwrap_err()
            .kind(),
        io::ErrorKind::PermissionDenied
    );
}

#[test]
fn the_own_folders_come_from_the_slice_id_and_nothing_the_slice_says() {
    let world = World::new();
    static OWN: &[Grant] = &[
        Grant {
            name: "mine",
            root: Root::Own,
            sub: "",
            write: true,
            only: &[],
            fallback: None,
        },
        Grant {
            name: "keep",
            root: Root::OwnPrivate,
            sub: "keys",
            write: true,
            only: &[],
            fallback: None,
        },
    ];
    let private = world.root.join("private");
    set("HORNHOOF_PRIVATE_DIR", &private);
    for (id, prefix) in [
        ("shared/project-tools", "project-tools"),
        ("directions/ship/hulls", "ship-hulls"),
        ("shared/a", "a"),
    ] {
        let r = Resources::new(id, &[], OWN).with_lookup(lookup);
        assert_eq!(
            r.dir("mine").unwrap().path(),
            world.root.join("data").join(prefix)
        );
        assert_eq!(
            r.dir("keep").unwrap().path(),
            private.join(prefix).join("keys")
        );
        refused(r.dir("mine/../other"));
    }
    let a = Resources::new("shared/a", &[], OWN).with_lookup(lookup);
    let b = Resources::new("shared/b", &[], OWN).with_lookup(lookup);
    a.dir("mine").unwrap().write("f", b"a", 0o600).unwrap();
    assert!(!b.dir("mine").unwrap().exists("f"));
    refused(a.dir("mine").unwrap().read("../b/f"));
}

#[test]
fn installed_files_are_seen_only_outside_our_own_ground_and_only_as_an_answer() {
    let world = World::new();
    let r = slice(&[]);
    assert!(r.installed(Path::new("/bin/sh")) || r.installed(Path::new("/usr/bin/env")));
    assert!(!r.installed(Path::new("/definitely/not/here")));
    assert!(!r.installed(Path::new("relative/file")));
    assert!(!r.installed(Path::new("/usr/../etc/passwd")));
    let data_file = world.root.join("data/f");
    std::fs::write(&data_file, b"x").unwrap();
    assert!(
        !r.installed(&data_file),
        "the project's data is not an installed file"
    );
    assert!(!r.installed(&world.root.join("outside/../data/f")));
}

#[test]
fn an_absolute_program_name_is_tried_as_it_stands() {
    let world = World::new();
    let tool = executable(&world.root, "abs-tool", 0o755);
    let r = slice(&[]);
    assert_eq!(
        r.program(None, &["/no/such/tool", tool.to_str().unwrap()])
            .unwrap(),
        Some(tool)
    );
}

#[test]
fn the_prefix_of_a_slice_is_the_one_the_storage_gives_it() {
    for (id, prefix) in [
        ("shared/x", "x"),
        ("shared/project-tools", "project-tools"),
        ("directions/w/x", "w-x"),
        ("directions/ship/hulls", "ship-hulls"),
    ] {
        assert_eq!(prefix_of(id), prefix, "{id}");
        let feature = app_core::FeatureId::parse(id).unwrap();
        assert_eq!(
            prefix_of(id),
            crate::storage::slice_storage_prefix(&feature)
        );
        assert_eq!(
            Resources::new(Box::leak(id.to_owned().into_boxed_str()), &[], &[]).prefix(),
            prefix
        );
    }
}

#[test]
#[should_panic(expected = "is not a feature ID")]
fn a_text_that_is_not_a_feature_id_has_no_prefix() {
    prefix_of("Workspace/BAD id");
}

#[test]
fn a_write_or_removal_takes_the_temporary_files_a_killed_process_left_for_that_name() {
    let (_world, own) = world_and_own();
    let plant = |name: &str, age: u64| {
        own.write(name, b"old secret", 0o600).unwrap();
        let file = std::fs::File::options()
            .write(true)
            .open(own.join(name).unwrap())
            .unwrap();
        let then = std::time::SystemTime::now() - std::time::Duration::from_secs(age);
        file.set_modified(then).unwrap();
    };
    // A long name is cut to 24 characters in the temporary name.
    let name = "k/a-secret-with-a-long-name.json";
    let left = "k/.a-secret-with-a-long-nam.4242.7.123456.tmp";
    let kept = [
        ("k/.a-secret-with-a-long-nam.4242.8.123456.tmp", 0),
        ("k/.another.4242.7.123456.tmp", 3600),
        ("k/.a-secret-with-a-long-nam.tmp", 3600),
    ];
    for (name, age) in kept {
        plant(name, age);
    }

    plant(left, 3600);
    own.write(name, b"new", 0o600).unwrap();
    assert!(own.stat(left).is_err(), "a write of the name takes it");

    plant(left, 3600);
    own.remove_file(name).unwrap();
    assert!(own.stat(left).is_err(), "a removal of the name takes it");

    plant(left, 3600);
    own.write_new(name, b"new", 0o600).unwrap();
    assert!(
        own.stat(left).is_err(),
        "a first write of the name takes it"
    );

    for (name, _) in kept {
        assert!(own.stat(name).is_ok(), "{name}");
    }
}
