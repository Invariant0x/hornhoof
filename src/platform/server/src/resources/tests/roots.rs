use super::*;
use std::os::unix::net::UnixListener;

static HOMES: &[Grant] = &[
    Grant {
        name: "mine",
        root: Root::Own,
        sub: "",
        write: true,
        only: &[],
        fallback: None,
    },
    Grant {
        name: "secret",
        root: Root::OwnPrivate,
        sub: "keys",
        write: true,
        only: &[],
        fallback: None,
    },
    Grant {
        name: "secret-view",
        root: Root::OwnPrivate,
        sub: "",
        write: false,
        only: &[],
        fallback: None,
    },
];

fn homes() -> Resources {
    Resources::new("shared/probe-home", &[], HOMES).with_lookup(lookup)
}

/// A world with a private folder configured, and a folder of somebody else's it may be pointed at.
fn world_with_private() -> (World, PathBuf, PathBuf) {
    let world = World::new();
    let private = world.root.join("private");
    std::fs::create_dir_all(&private).unwrap();
    set("HORNHOOF_PRIVATE_DIR", &private);
    let outside = world.outside();
    (world, private, outside)
}

#[test]
fn a_link_where_the_own_private_folder_should_stand_is_refused_and_its_target_is_left() {
    let (_world, private, outside) = world_with_private();
    symlink(&outside, private.join("probe-home")).unwrap();
    for name in ["secret", "secret-view"] {
        refused(homes().dir(name));
    }
    assert!(!outside.join("keys").exists());
    secret_is_intact(&outside);
}

#[test]
fn a_link_where_the_own_data_folder_should_stand_is_refused_and_its_target_is_left() {
    let world = World::new();
    let outside = world.outside();
    symlink(&outside, world.data("probe-home")).unwrap();
    refused(homes().dir("mine"));
    assert!(std::fs::read_dir(&outside).unwrap().count() == 1);
    secret_is_intact(&outside);
}

#[test]
fn a_real_own_folder_works_as_before_and_is_made_private_when_missing() {
    let (_world, private, _outside) = world_with_private();
    let secret = homes().dir("secret").unwrap();
    assert_eq!(secret.path(), private.join("probe-home/keys"));
    assert_eq!(secret.stat("").unwrap().mode, 0o700);
    secret.write("k", b"1", 0o600).unwrap();
    assert_eq!(
        homes().dir("secret-view").unwrap().read("keys/k").unwrap(),
        b"1"
    );
    let mine = homes().dir("mine").unwrap();
    assert_eq!(mine.path(), mine.join("").unwrap());
    assert_eq!(mine.stat("").unwrap().mode, 0o700);
}

#[test]
fn a_relative_private_folder_is_refused_not_taken_from_where_the_process_stands() {
    let _world = World::new();
    set("HORNHOOF_PRIVATE_DIR", "rel/dir");
    refused(homes().dir("secret"));
    let falling = Resources::new("shared/probe-fall", &[], FALLING).with_lookup(lookup);
    refused(falling.dir("agent"));
    assert!(!Path::new("rel/dir").exists());
}

#[test]
fn a_socket_is_a_socket_in_a_listing_and_a_stat() {
    let folder = Resources::new("shared/probe-kind", &[], &[])
        .with_lookup(lookup)
        .scratch_short("kind")
        .unwrap();
    let _gone = Gone(folder.path().to_owned());
    let _listener = UnixListener::bind(folder.join("a.sock").unwrap()).unwrap();
    assert_eq!(folder.stat("a.sock").unwrap().kind, Kind::Socket);
    let listed = folder.list("").unwrap();
    assert!(listed.iter().any(|e| e.kind == Kind::Socket));
    assert_ne!(Kind::Socket, Kind::Other);
}
