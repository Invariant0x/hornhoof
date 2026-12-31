use super::*;

// ---- names, links, traversal -----------------------------------------------------------------------------------

#[test]
fn names_that_leave_the_folder_are_refused_before_anything_happens() {
    let (_world, outside, own) = outside_and_own();
    let absolute = outside.join("secret.txt");
    for rel in [
        absolute.to_str().unwrap(),
        "..",
        "../outside/secret.txt",
        "a/../../outside/secret.txt",
        "/etc/passwd",
        "a/\0b",
    ] {
        refused(own.read(rel));
        refused(own.write(rel, b"x", 0o600));
        refused(own.create_dir_all(rel, 0o700));
        refused(own.remove_file(rel));
        refused(own.remove_dir_all(rel));
        refused(own.stat(rel));
        refused(own.sub(rel));
        refused(own.join(rel));
        refused(own.rename(rel, "z"));
        refused(own.rename("z", rel));
    }
    secret_is_intact(&outside);
    assert_eq!(own.join("./a/./b").unwrap(), own.path().join("a/b"));
}

#[test]
fn a_link_in_the_middle_or_at_the_end_is_never_followed() {
    let (_world, outside, own) = outside_and_own();
    symlink(&outside, own.path().join("door")).unwrap();
    symlink(outside.join("secret.txt"), own.path().join("peek")).unwrap();
    refused(own.read("door/secret.txt"));
    refused(own.read("peek"));
    refused(own.open_read("peek"));
    refused(own.write("door/new.txt", b"x", 0o600));
    refused(own.write_new("door/new.txt", b"x", 0o600));
    refused(own.append("door/new.txt", b"x", 0o600));
    refused(own.create_dir_all("door/deep", 0o700));
    refused(own.sub("door"));
    refused(own.list("door"));
    refused(own.stat("door/secret.txt"));
    refused(own.remove_file("door/secret.txt"));
    refused(own.set_mode("peek", 0o777));
    assert!(!outside.join("new.txt").exists() && !outside.join("deep").exists());
    // The link itself is a name like any other: it can be looked at, read as a link and removed as a link.
    assert!(own.stat("door").unwrap().is_symlink());
    assert_eq!(own.read_link("peek").unwrap(), outside.join("secret.txt"));
    own.remove_file("peek").unwrap();
    secret_is_intact(&outside);
}

#[test]
fn writing_where_a_link_stands_is_refused_and_leaves_the_target() {
    let (_world, outside, own) = outside_and_own();
    symlink(outside.join("secret.txt"), own.path().join("note")).unwrap();
    refused(own.write("note", b"mine", 0o600));
    refused(own.write_with("note", 0o600, |f| f.write_all(b"mine")));
    assert!(own.write_new("note", b"mine", 0o600).is_err());
    assert!(own.append("note", b"mine", 0o600).is_err());
    assert!(own.stat("note").unwrap().is_symlink());
    secret_is_intact(&outside);
    // To replace a link: remove it, then write.
    own.remove_file("note").unwrap();
    own.write("note", b"mine", 0o600).unwrap();
    assert_eq!(own.read("note").unwrap(), b"mine");
}

#[test]
fn write_with_fills_atomically_and_leaves_nothing_when_the_fill_fails() {
    let (_world, own) = world_and_own();
    own.write_with("att/id/file.bin", 0o600, |f| {
        f.write_all(b"part one, ")?;
        f.write_all(b"part two")
    })
    .unwrap();
    assert_eq!(
        own.read_to_string("att/id/file.bin").unwrap(),
        "part one, part two"
    );
    assert_eq!(own.stat("att/id/file.bin").unwrap().mode, 0o600);
    assert_eq!(own.stat("att/id").unwrap().mode, 0o700);
    let failed = own.write_with("att/id/file.bin", 0o600, |f| {
        f.write_all(b"half")?;
        Err(io::Error::other("the source broke"))
    });
    assert_eq!(failed.unwrap_err().to_string(), "the source broke");
    assert_eq!(
        own.read_to_string("att/id/file.bin").unwrap(),
        "part one, part two"
    );
    assert_eq!(own.list("att/id").unwrap().len(), 1, "no .part is left");
    let first = own.write_with("att/id/new.bin", 0o600, |_| Err(io::Error::other("no")));
    assert!(
        first.is_err() && !own.exists("att/id/new.bin") && own.list("att/id").unwrap().len() == 1
    );
}

#[test]
fn removing_a_tree_removes_links_as_links_and_never_walks_through_them() {
    let (_world, outside, own) = outside_and_own();
    own.write("tree/a/one.txt", b"1", 0o600).unwrap();
    symlink(&outside, own.path().join("tree/a/out")).unwrap();
    symlink(
        outside.join("secret.txt"),
        own.path().join("tree/file-link"),
    )
    .unwrap();
    own.remove_dir_all("tree").unwrap();
    assert!(!own.exists("tree"));
    secret_is_intact(&outside);
    // A link as the very name is removed as a link too.
    symlink(&outside, own.path().join("again")).unwrap();
    own.remove_dir_all("again").unwrap();
    assert!(outside.join("secret.txt").exists());
}

/// Go keeps the modules it fetched in folders nobody may write to, and an agent may keep them in its copy.
#[test]
fn a_tree_with_folders_closed_to_writing_goes_whole() {
    let (_world, _outside, own) = outside_and_own();
    own.write("tree/mod/pkg/a.go", b"x", 0o444).unwrap();
    own.set_mode("tree/mod/pkg", 0o555).unwrap();
    own.set_mode("tree/mod", 0o555).unwrap();
    own.remove_dir_all("tree").unwrap();
    assert!(!own.exists("tree"));
}

#[test]
fn a_folder_that_is_a_link_is_refused_as_a_scratch_name_and_as_a_root_step() {
    let world = World::new();
    let outside = world.outside();
    let r = Resources::new("shared/probe-link", &[], OPEN).with_lookup(lookup);
    let name = unique("planted").replace('.', "");
    let planted = canonical_temp().join(format!("hornhoof-shared-probe-link-{name}"));
    symlink(&outside, &planted).unwrap();
    let result = r.scratch(&name);
    std::fs::remove_file(&planted).unwrap();
    refused(result);
    secret_is_intact(&outside);
}

// ---- the root is the real folder --------------------------------------------------------------------------------

#[test]
fn a_root_reached_through_a_link_is_the_real_folder_and_its_names_are_real() {
    let world = World::new();
    let real = world.root.join("data");
    let door = world.root.join("door");
    symlink(&real, &door).unwrap();
    set("APP_DATA_DIR", &door);
    let own = slice(&[]).dir("own").unwrap();
    assert_eq!(own.path(), real.join("owned"));
    assert!(!own.path().to_string_lossy().contains("door"));
    assert_eq!(own.join("a/b").unwrap(), real.join("owned/a/b"));
    own.write("a/b", b"1", 0o600).unwrap();
    assert_eq!(std::fs::read(real.join("owned/a/b")).unwrap(), b"1");
}

#[test]
fn an_existing_granted_folder_keeps_its_permissions_and_a_new_one_is_made_private() {
    let world = World::new();
    let owned = world.data("owned");
    std::fs::create_dir_all(owned.join("deeper")).unwrap();
    std::fs::set_permissions(&owned, std::fs::Permissions::from_mode(0o755)).unwrap();
    let own = slice(&[]).dir("own").unwrap();
    assert_eq!(own.stat("").unwrap().mode, 0o755);
    let r = Resources::new("shared/probe-new", &[], FALLING).with_lookup(lookup);
    let fresh = r.dir("agent").unwrap();
    assert_eq!(fresh.stat("").unwrap().mode, 0o700);
}

#[test]
fn a_link_in_the_sub_folder_of_a_grant_is_not_followed_either() {
    let world = World::new();
    let outside = world.outside();
    symlink(&outside, world.root.join("data/owned")).unwrap();
    refused(slice(&[]).dir("own"));
    secret_is_intact(&outside);
}

#[test]
fn the_grants_of_a_slice_can_be_read_back_by_the_host() {
    assert_eq!(slice(&[]).grants().len(), OPEN.len());
    assert_eq!(slice(&[]).slice(), "shared/probe");
}
