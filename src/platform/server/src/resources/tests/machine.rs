use super::*;

fn bare() -> Resources {
    Resources::new("shared/probe-machine", &[], &[]).with_lookup(lookup)
}

#[test]
fn the_container_answer_is_put_in_by_the_test_in_both_ways() {
    assert!(bare().with_container(true).in_container());
    assert!(!bare().with_container(false).in_container());
    let kept = bare().with_container(true);
    assert!(
        kept.in_container(),
        "the answer stays with the value it was put in"
    );
    assert!(
        !bare()
            .with_container(true)
            .with_container(false)
            .in_container()
    );
}

#[test]
fn the_platform_finds_the_container_once_and_every_grant_carries_the_answer() {
    let found = Path::new("/.dockerenv")
        .symlink_metadata()
        .is_ok_and(|m| m.is_file());
    assert_eq!(temp::detect_container(), found);
    assert_eq!(bare().in_container(), found);
    assert_eq!(
        Resources::new("shared/probe-other", &[], OPEN).in_container(),
        found
    );
    assert_eq!(temp::detect_container(), temp::detect_container());
}

#[test]
fn a_slice_without_a_grant_cannot_reach_the_file_the_answer_comes_from() {
    let r = bare();
    for name in ["dockerenv", ".dockerenv", "/.dockerenv", "root"] {
        refused(r.dir(name));
    }
    for name in ["../.dockerenv", "/.dockerenv", ".."] {
        refused(r.scratch(name));
        refused(r.scratch_short(name));
    }
    refused(r.env("DOCKER_HOST"));
    // The folder it could make for itself is its own, and the file is not in it.
    let scratch = r.scratch("machine").unwrap();
    refused(scratch.read("../.dockerenv"));
    refused(scratch.stat("/.dockerenv"));
}
