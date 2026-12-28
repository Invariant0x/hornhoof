use super::*;
use disjoint::{disjoint, real_world, rule};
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
        .temp_short("sock")
        .unwrap();
    let _listener = UnixListener::bind(folder.join("a.sock").unwrap()).unwrap();
    assert_eq!(folder.stat("a.sock").unwrap().kind, Kind::Socket);
    let listed = folder.list("").unwrap();
    assert!(listed.iter().any(|e| e.kind == Kind::Socket));
    assert_ne!(Kind::Socket, Kind::Other);
}

// ---- a folder of the same user in the temporary directory -----------------------------------------------------------

static DAEMON: &[Grant] = &[Grant {
    name: "daemon",
    root: Root::UserTemp,
    sub: "hhtest-daemon-a",
    write: false,
    only: &[],
    fallback: None,
}];

fn user_place(sub: &str) -> PathBuf {
    let uid = temp::effective_uid().unwrap();
    std::fs::canonicalize("/tmp")
        .unwrap()
        .join(format!("{sub}-{uid}"))
}

/// The tests of the one shared place in `/tmp` take turns.
fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    TURN.lock().unwrap_or_else(|e| e.into_inner())
}

/// The shared place made fresh for one test: this test's turn, the place, and a guard that removes it. With
/// `Some(mode)` the folder is made with that mode.
fn fresh_place(mode: Option<u32>) -> (std::sync::MutexGuard<'static, ()>, Gone, PathBuf) {
    let turn = one_at_a_time();
    let place = user_place("hhtest-daemon-a");
    let gone = Gone(place.clone());
    std::fs::remove_dir_all(&place).ok();
    if let Some(mode) = mode {
        std::fs::create_dir(&place).unwrap();
        std::fs::set_permissions(&place, std::fs::Permissions::from_mode(mode)).unwrap();
    }
    (turn, gone, place)
}

/// [`fresh_place`] with a folder outside it that holds a secret: what the place and the secret need to live.
fn fresh_with_outside(mode: u32) -> (impl Sized, PathBuf, PathBuf) {
    let (turn, gone, place) = fresh_place(Some(mode));
    let world = World::new();
    let outside = world.outside();
    // The turn goes last: the fields of a tuple are dropped in order, and the next test must not start before the folder is gone.
    ((gone, world, turn), place, outside)
}

fn daemon() -> Resources {
    Resources::new("shared/probe-daemon", &[], DAEMON).with_lookup(lookup)
}

#[test]
fn a_user_folder_is_not_made_and_is_not_found_when_missing() {
    let (_turn, _gone, place) = fresh_place(None);
    assert_eq!(
        daemon().dir("daemon").unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
    assert!(!place.exists());
}

#[test]
fn a_user_folder_of_ours_is_read_through_and_never_written() {
    let (_turn, _gone, place) = fresh_place(Some(0o700));
    let _listener = UnixListener::bind(place.join("a".repeat(64))).unwrap();
    let dir = daemon().dir("daemon").unwrap();
    assert_eq!(dir.path(), place);
    assert!(!dir.is_writable());
    let seen = dir.stat("a".repeat(64)).unwrap();
    assert_eq!(seen.kind, Kind::Socket);
    assert_eq!(seen.uid, temp::effective_uid().unwrap());
    assert!(dir.join("x").unwrap().starts_with(&place));
    refused(dir.write("x", b"1", 0o600));
    refused(dir.create_dir_all("d", 0o700));
    refused(dir.remove_file("a".repeat(64)));
}

#[test]
fn a_user_folder_open_to_others_or_standing_as_a_link_is_refused() {
    let (_held, place, outside) = fresh_with_outside(0o755);
    refused(daemon().dir("daemon"));
    std::fs::remove_dir(&place).unwrap();
    symlink(&outside, &place).unwrap();
    refused(daemon().dir("daemon"));
    secret_is_intact(&outside);
}

#[test]
fn a_user_folder_cannot_be_left_by_dots_or_by_a_link_inside() {
    let (_held, place, outside) = fresh_with_outside(0o700);
    symlink(&outside, place.join("door")).unwrap();
    let dir = daemon().dir("daemon").unwrap();
    for rel in ["..", "../x", "door/secret.txt", "/etc/passwd"] {
        refused(dir.read(rel));
        refused(dir.stat(rel));
    }
    refused(dir.sub("door"));
    secret_is_intact(&outside);
}

#[test]
fn the_rules_refuse_a_writable_user_folder_a_bad_name_and_two_slices_with_one() {
    let check = |sub: &str, write: bool| {
        rules::check_grant(&rule("s", Root::UserTemp, sub, write, &[], None))
    };
    assert!(check("codex-daemon", false).is_ok());
    assert!(check("codex-daemon", true).is_err());
    for bad in ["", "a/b", "..", "a b", "a-.b"] {
        assert!(check(bad, false).is_err(), "{bad:?}");
    }
    let mut world = real_world();
    world.push(rule(
        "shared/providers",
        Root::UserTemp,
        "codex-daemon",
        false,
        &[],
        None,
    ));
    disjoint(&world).unwrap();
    world.push(rule(
        "shared/settings",
        Root::UserTemp,
        "codex-daemon",
        false,
        &[],
        None,
    ));
    assert!(disjoint(&world).unwrap_err().contains("same place"));
    world.pop();
    world.push(rule(
        "shared/settings",
        Root::UserTemp,
        "other-daemon",
        false,
        &[],
        None,
    ));
    disjoint(&world).unwrap();
    assert_eq!(rules::Root::parse("user-temp"), Some(Root::UserTemp));
}

#[test]
#[should_panic(expected = "read-only")]
fn resources_new_refuses_a_writable_user_folder() {
    static BAD: &[Grant] = &[Grant {
        name: "d",
        root: Root::UserTemp,
        sub: "x",
        write: true,
        only: &[],
        fallback: None,
    }];
    Resources::new("shared/probe", &[], BAD);
}
