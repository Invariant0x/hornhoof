use super::*;
use std::{os::unix::net::UnixListener, time::UNIX_EPOCH};

/// A slice that holds nothing but its ID, so only the short folders are tried.
fn named(id: &'static str) -> Resources {
    Resources::new(id, &[], &[]).with_lookup(lookup)
}

fn short_path(id: &'static str, name: &str) -> PathBuf {
    let base = std::fs::canonicalize("/tmp").unwrap();
    let tag = temp::user_tag(id, temp::effective_uid().unwrap());
    base.join(format!("hh{tag}-{name}"))
}

#[test]
fn a_short_folder_is_private_stable_and_short_enough_for_a_socket() {
    let name = "n".repeat(16);
    let _gone = Gone(short_path("shared/probe-short", &name));
    let first = named("shared/probe-short").scratch_short(&name).unwrap();
    let again = named("shared/probe-short").scratch_short(&name).unwrap();
    assert_eq!(first.path(), again.path());
    assert_eq!(first.stat("").unwrap().mode, 0o700);
    assert!(first.path().as_os_str().len() <= 40, "{:?}", first.path());
    let tag = temp::user_tag("shared/probe-short", temp::effective_uid().unwrap());
    assert!(
        first
            .path()
            .to_string_lossy()
            .contains(&format!("hh{tag}-"))
    );
    let sess = named("shared/probe-short").temp_short("12345678").unwrap();
    assert!(sess.path().to_string_lossy().contains(&format!("hh{tag}-")));
    assert!(sess.path().as_os_str().len() <= 40);
    let socket = format!("{}/{}", first.path().display(), "s".repeat(62));
    assert!(socket.len() <= SOCKET_PATH_MAX, "{}", socket.len());
    let _listener = UnixListener::bind(&socket).unwrap();
}

#[test]
fn the_tag_is_eight_hex_digits_of_fnv_1a_of_the_id() {
    assert_eq!(rules::short_tag(""), "811c9dc5");
    assert_eq!(rules::short_tag("a"), "e40c292c");
    let tag = rules::short_tag("shared/probe");
    assert!(tag.len() == 8 && tag.bytes().all(|b| b.is_ascii_hexdigit()));
}

#[test]
fn two_slices_get_two_folders_for_one_name() {
    let _a = Gone(short_path("shared/probe-a", "sock"));
    let _b = Gone(short_path("shared/probe-b", "sock"));
    let a = named("shared/probe-a").scratch_short("sock").unwrap();
    let b = named("shared/probe-b").scratch_short("sock").unwrap();
    assert_ne!(a.path(), b.path());
}

#[test]
fn a_short_name_that_is_too_long_or_not_a_word_is_refused() {
    let r = named("shared/probe-bad");
    for name in [
        "n".repeat(17),
        String::new(),
        "a/b".into(),
        "..".into(),
        ".".into(),
        "a b".into(),
    ] {
        refused(r.scratch_short(&name));
    }
    for prefix in ["p".repeat(9), String::new(), "a/b".into(), "..".into()] {
        refused(r.temp_short(&prefix));
    }
}

#[test]
fn a_link_where_the_short_name_goes_is_refused_and_its_target_is_untouched() {
    let world = World::new();
    let outside = world.outside();
    let place = short_path("shared/probe-link", "door");
    let _gone = Gone(place.clone());
    symlink(&outside, &place).unwrap();
    refused(named("shared/probe-link").scratch_short("door"));
    assert!(std::fs::symlink_metadata(&place).unwrap().is_symlink());
    secret_is_intact(&outside);
    std::fs::remove_file(&place).unwrap();
}

#[test]
fn a_folder_open_to_others_where_the_short_name_goes_is_refused() {
    let place = short_path("shared/probe-open", "wide");
    let _gone = Gone(place.clone());
    std::fs::create_dir(&place).unwrap();
    std::fs::set_permissions(&place, std::fs::Permissions::from_mode(0o755)).unwrap();
    refused(named("shared/probe-open").scratch_short("wide"));
    std::fs::set_permissions(&place, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(named("shared/probe-open").scratch_short("wide").is_ok());
}

#[test]
fn a_file_where_the_short_name_goes_is_refused() {
    let place = short_path("shared/probe-file", "plain");
    let _gone = Gone(place.clone());
    std::fs::write(&place, b"x").unwrap();
    refused(named("shared/probe-file").scratch_short("plain"));
    std::fs::remove_file(&place).unwrap();
}

#[test]
fn the_check_of_an_open_folder_asks_for_a_folder_of_ours_closed_to_others() {
    let folder = named("shared/probe-check").temp("check").unwrap();
    let st = rustix::fs::stat(folder.path()).unwrap();
    let mine = st.st_uid;
    assert!(temp::check_ours(&st, mine).is_ok());
    refused(temp::check_ours(&st, mine + 1));
    let file = World::new();
    std::fs::write(file.root.join("f"), b"x").unwrap();
    refused(temp::check_ours(
        &rustix::fs::stat(file.root.join("f")).unwrap(),
        mine,
    ));
    std::fs::set_permissions(folder.path(), std::fs::Permissions::from_mode(0o750)).unwrap();
    let wide = rustix::fs::stat(folder.path()).unwrap();
    refused(temp::check_ours(&wide, mine));
}

#[test]
fn the_ordinary_scratch_also_refuses_a_folder_open_to_others() {
    let name = unique("wide").replace('.', "");
    let place = canonical_temp().join(format!("hornhoof-shared-probe-open-scratch-{name}"));
    let _gone = Gone(place.clone());
    std::fs::create_dir(&place).unwrap();
    std::fs::set_permissions(&place, std::fs::Permissions::from_mode(0o770)).unwrap();
    refused(named("shared/probe-open-scratch").scratch(&name));
}

#[test]
fn a_short_temporary_folder_is_unique_short_and_gone_when_dropped() {
    let r = named("shared/probe-temp");
    let (first, second) = (r.temp_short("sess").unwrap(), r.temp_short("sess").unwrap());
    assert_ne!(first.path(), second.path());
    let (kept, other) = (first.path().to_owned(), second.path().to_owned());
    assert!(kept.exists() && other.exists());
    assert!(kept.starts_with(std::fs::canonicalize("/tmp").unwrap()));
    assert_eq!(first.stat("").unwrap().mode, 0o700);
    let longest = r.temp_short("12345678").unwrap();
    assert!(
        longest.path().as_os_str().len() <= 40,
        "{:?}",
        longest.path()
    );
    drop(first);
    assert!(!kept.exists() && other.exists());
    drop(second);
    assert!(!other.exists());
}

#[test]
fn a_socket_binds_inside_a_short_temporary_folder() {
    let folder = named("shared/probe-socket").temp_short("tmux").unwrap();
    let socket = folder.join("tmux.sock").unwrap();
    let listener = UnixListener::bind(&socket).unwrap();
    assert!(socket.as_os_str().len() <= SOCKET_PATH_MAX);
    assert!(folder.stat("tmux.sock").is_ok());
    drop(listener);
}

#[test]
fn two_slices_with_one_short_tag_are_refused_by_the_host() {
    // Fixed historical byte strings for the tag collision. They are not registered slice IDs.
    let slices = vec!["workspace/gdtrw".to_owned(), "workspace/yckxa".to_owned()];
    assert_eq!(rules::short_tag(&slices[0]), rules::short_tag(&slices[1]));
    let fail = rules::check_disjoint(&slices, &[], &|id| id.replace('/', "-")).unwrap_err();
    assert!(fail.contains("short folder tag"), "{fail}");
    let fine = vec!["workspace/gdtrw".to_owned(), "workspace/other".to_owned()];
    assert!(rules::check_disjoint(&fine, &[], &|id| id.replace('/', "-")).is_ok());
}

#[test]
fn the_number_of_open_files_follows_the_files_the_process_holds() {
    // The count is of the whole process, and other tests open files meanwhile: one quiet round is enough.
    let world = World::new();
    let r = named("shared/probe-fds");
    let round = || {
        let before = r.open_fds().unwrap();
        let files: Vec<_> = (0..3)
            .map(|n| std::fs::File::create(world.root.join(format!("f{n}"))).unwrap())
            .collect();
        let held = r.open_fds().unwrap();
        drop(files);
        (held == before + 3 && r.open_fds().unwrap() == before) as u8
    };
    assert!(
        (0..200).any(|_| round() == 1),
        "never counted exactly three more"
    );
}

#[test]
fn the_modified_time_keeps_its_nanoseconds_like_the_standard_library() {
    let (_world, own) = world_and_own();
    let second = UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    let times = [("a", 900_000_001), ("b", 100_000_002), ("c", 500_000_003)];
    for (name, nanos) in times {
        own.write(name, b"x", 0o600).unwrap();
        let file = std::fs::File::options()
            .write(true)
            .open(own.join(name).unwrap())
            .unwrap();
        file.set_modified(second + std::time::Duration::from_nanos(nanos))
            .unwrap();
    }
    let seen = |name: &str| own.stat(name).unwrap().modified.unwrap();
    for (name, nanos) in times {
        assert_eq!(seen(name), second + std::time::Duration::from_nanos(nanos));
        let std_time = std::fs::metadata(own.join(name).unwrap())
            .unwrap()
            .modified()
            .unwrap();
        assert_eq!(seen(name), std_time);
    }
    let mut by_time = ["a", "b", "c"];
    by_time.sort_by_key(|name| seen(name));
    assert_eq!(by_time, ["b", "c", "a"]);
}

#[test]
fn a_time_before_1970_is_none() {
    let (_world, own) = world_and_own();
    own.write("old", b"x", 0o600).unwrap();
    let file = std::fs::File::options()
        .write(true)
        .open(own.join("old").unwrap())
        .unwrap();
    let before = UNIX_EPOCH - std::time::Duration::from_secs(86_400);
    if file.set_modified(before).is_ok() {
        assert!(own.stat("old").unwrap().modified.is_none());
    }
}

#[test]
fn the_tag_differs_for_two_users_of_one_slice_and_for_two_slices_of_one_user() {
    let s = "shared/probe";
    assert_ne!(temp::user_tag(s, 501), temp::user_tag(s, 502));
    assert_ne!(temp::user_tag(s, 0), temp::user_tag(s, 1000));
    let ids = [
        "shared/providers",
        "shared/machines",
        "directions/ship/hulls",
        "shared/gdtrw",
        "shared/a",
    ];
    for user in [0, 501, 1000] {
        for (n, a) in ids.iter().enumerate() {
            for b in &ids[n + 1..] {
                assert_ne!(
                    temp::user_tag(a, user),
                    temp::user_tag(b, user),
                    "{a} {b} {user}"
                );
            }
        }
    }
    assert_eq!(
        temp::user_tag(s, 0),
        rules::short_tag(s),
        "user 0 leaves the hash as it is"
    );
}

#[test]
fn a_folder_of_another_user_is_not_a_shared_path() {
    // `check_ours` is the whole decision: a folder of mode 0700 whose owner is somebody else is refused.
    let folder = named("shared/probe-owner").temp_short("own").unwrap();
    let mut st = rustix::fs::stat(folder.path()).unwrap();
    let mine = st.st_uid;
    assert!(temp::check_ours(&st, mine).is_ok());
    st.st_uid = mine.wrapping_add(1);
    let denied = temp::check_ours(&st, mine).unwrap_err();
    assert_eq!(denied.kind(), io::ErrorKind::PermissionDenied);
    st.st_uid = 0;
    assert_eq!(
        temp::check_ours(&st, 1000).unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
}
