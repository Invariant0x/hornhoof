use super::*;
use std::{
    os::unix::fs::{PermissionsExt, symlink},
    sync::mpsc,
    time::Duration,
};

#[test]
fn a_second_hold_of_the_same_file_would_block_until_the_first_is_dropped() {
    let (_world, own) = world_and_own();
    let first = own.lock("work.lock").unwrap();
    let second = own.try_lock("work.lock");
    assert_eq!(
        second.err().map(|e| e.kind()),
        Some(io::ErrorKind::WouldBlock)
    );
    // Another descriptor of the same folder is as another process: it waits as well.
    let other = own.try_clone().unwrap();
    assert_eq!(
        other.try_lock("work.lock").err().map(|e| e.kind()),
        Some(io::ErrorKind::WouldBlock)
    );
    // A file of another name is another lock.
    let _apart = own.try_lock("other.lock").unwrap();
    drop(first);
    let _again = own.try_lock("work.lock").unwrap();
}

#[test]
fn lock_waits_while_another_descriptor_holds_the_file_and_goes_on_when_it_lets_go() {
    let (_world, own) = world_and_own();
    let held = own.lock("work.lock").unwrap();
    let other = own.try_clone().unwrap();
    let (tx, rx) = mpsc::channel();
    let waiter = std::thread::spawn(move || {
        let lock = other.lock("work.lock");
        tx.send(lock.is_ok()).unwrap();
    });
    assert!(
        rx.recv_timeout(Duration::from_millis(300)).is_err(),
        "it waits while the file is held"
    );
    drop(held);
    assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(true));
    waiter.join().unwrap();
}

#[test]
fn the_file_is_made_with_mode_0600_and_the_lock_does_not_change_what_is_in_it() {
    let (_world, own) = world_and_own();
    let made = own.lock("work.lock").unwrap();
    let mode = std::fs::metadata(own.path().join("work.lock"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    drop(made);
    own.write("kept.lock", b"stays", 0o600).unwrap();
    let _held = own.lock("kept.lock").unwrap();
    assert_eq!(own.read("kept.lock").unwrap(), b"stays");
}

#[test]
fn a_link_at_the_name_is_refused_and_what_it_points_to_is_not_made_or_changed() {
    let (_world, outside, own) = outside_and_own();
    symlink(outside.join("secret.txt"), own.path().join("work.lock")).unwrap();
    refused(own.lock("work.lock"));
    refused(own.try_lock("work.lock"));
    secret_is_intact(&outside);
    let missing = outside.join("not-there.lock");
    symlink(&missing, own.path().join("dangling.lock")).unwrap();
    refused(own.lock("dangling.lock"));
    refused(own.try_lock("dangling.lock"));
    assert!(!missing.exists(), "a link is not followed to make the file");
}

#[test]
fn names_that_leave_the_folder_and_folders_are_refused() {
    let (_world, outside, own) = outside_and_own();
    for rel in ["..", "../outside/secret.txt", "/etc/passwd", "a/\0b"] {
        refused(own.lock(rel));
        refused(own.try_lock(rel));
    }
    own.create_dir_all("d", 0o700).unwrap();
    assert!(own.lock("d").is_err());
    assert!(own.try_lock("d").is_err());
    secret_is_intact(&outside);
}

/// Git is started all the time, and a child holds what its parent held open until it execs.
#[test]
fn a_dropped_lock_is_free_while_a_copy_of_its_descriptor_lives_on() {
    let (_world, own) = world_and_own();
    let first = own.lock("work.lock").unwrap();
    let copy = first.copy_as_a_child_has_it();
    drop(first);
    assert!(own.try_lock("work.lock").is_ok());
    drop(copy);
}
