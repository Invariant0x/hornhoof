// PORT: staging folders live only where the slice was granted; a path outside the grants is refused.
use super::*;

fn temp() -> super::super::super::TempDir {
    super::super::super::resources().temp("staging").unwrap()
}

#[test]
fn a_base_outside_the_provider_grants_is_refused_not_moved_elsewhere() {
    let outside = temp();
    let refused = Scratch::create(outside.path()).err();
    assert_eq!(refused.as_deref(), Some(NOT_GRANTED));
    assert!(
        outside.list("").unwrap().is_empty(),
        "nothing was made in the refused place"
    );
    assert_eq!(
        Scratch::create(Path::new("/")).err().as_deref(),
        Some(NOT_GRANTED)
    );
}

#[test]
fn a_folder_within_a_held_folder_is_private_and_gone_when_dropped() {
    let parent = temp();
    let scratch = Scratch::within(&parent).unwrap();
    let name = scratch
        .0
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert!(name.starts_with(".hh-claude-"));
    assert_eq!(scratch.0, parent.join(&name).unwrap());
    let stat = parent.stat(&name).unwrap();
    assert!(stat.is_dir());
    assert_eq!(stat.mode & 0o777, 0o700);
    drop(scratch);
    assert!(!parent.exists(&name));
}
