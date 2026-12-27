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

/// F97: a renewed sign-in replaces the old one and leaves what the subscription spent and its journals.
#[test]
fn a_renewed_sign_in_keeps_the_count_and_the_journals_and_not_the_old_sign_in() {
    let private = super::super::super::resources().dir("private").unwrap();
    let kind = Scratch::within(&private).unwrap();
    let target = kind.0.join("profile");
    std::fs::create_dir_all(target.join("projects/work")).unwrap();
    for (file, text) in [
        ("tokens.json", "spent"),
        ("projects/work/s.jsonl", "said"),
        (".credentials.json", "old"),
        ("claude-oauth-token", "old"),
    ] {
        std::fs::write(target.join(file), text).unwrap();
    }
    let fresh = Scratch::create(&kind.0).unwrap();
    std::fs::create_dir(fresh.0.join("home")).unwrap();
    std::fs::write(fresh.0.join("home/claude-oauth-token"), "new").unwrap();
    let renewed = Verified {
        fresh,
        target: target.clone(),
    };
    renewed.publish().unwrap();
    let read = |file: &str| std::fs::read_to_string(target.join(file)).ok();
    assert_eq!(read("tokens.json").as_deref(), Some("spent"));
    assert_eq!(read("projects/work/s.jsonl").as_deref(), Some("said"));
    assert_eq!(read("claude-oauth-token").as_deref(), Some("new"));
    assert_eq!(read(".credentials.json"), None);
}

/// F97: what cannot be moved to the new home is not lost: the old home comes back whole and the sign-in is refused.
/// A folder the sign-in made itself stands in the way of nothing.
#[test]
fn a_renewed_sign_in_that_cannot_take_the_journals_over_changes_nothing() {
    let private = super::super::super::resources().dir("private").unwrap();
    let kind = Scratch::within(&private).unwrap();
    let target = kind.0.join("profile");
    let journal = ".gemini/antigravity-cli/brain/s.jsonl";
    std::fs::create_dir_all(target.join(".gemini/antigravity-cli/brain")).unwrap();
    std::fs::create_dir(target.join("projects")).unwrap();
    for (file, text) in [
        ("tokens.json", "spent"),
        ("projects/s.jsonl", "said"),
        (journal, "said"),
        ("token", "old"),
    ] {
        std::fs::write(target.join(file), text).unwrap();
    }
    let renew = |blocked: bool| {
        let fresh = Scratch::create(&kind.0).unwrap();
        let home = fresh.0.join("home");
        std::fs::create_dir_all(home.join("projects/made")).unwrap();
        std::fs::write(home.join("token"), "new").unwrap();
        if blocked {
            // A file where the folder of the journals belongs.
            std::fs::write(home.join(".gemini"), "").unwrap();
        }
        let target = target.clone();
        Verified { fresh, target }.publish()
    };
    let read = |file: &str| std::fs::read_to_string(target.join(file)).ok();
    for (blocked, token) in [(true, "old"), (false, "new")] {
        assert_eq!(renew(blocked).is_err(), blocked);
        assert_eq!(read("token").as_deref(), Some(token));
        assert_eq!(read("tokens.json").as_deref(), Some("spent"));
        assert_eq!(read("projects/s.jsonl").as_deref(), Some("said"));
        assert_eq!(read(journal).as_deref(), Some("said"));
    }
}

/// A server killed in the middle of a sign-in leaves its folder, maybe with a token: the next one takes it away.
#[test]
fn the_folders_of_broken_off_sign_ins_go_at_the_start() {
    let private = super::super::super::resources().dir("private").unwrap();
    private
        .create_dir_all("antigravity/.hh-claude-left/home", 0o700)
        .unwrap();
    // A profile, and the only copy of one whose replacement was broken off.
    let kept = ["antigravity/p1kept", "antigravity/.hh-claude-kept"];
    private.create_dir_all(kept[0], 0o700).unwrap();
    for half in ["prior", "home"] {
        private
            .create_dir_all(Path::new(kept[1]).join(half), 0o700)
            .unwrap();
    }
    // Killed after the new home was in place: what is left is the old sign-in.
    private
        .create_dir_all("antigravity/.hh-claude-done/prior", 0o700)
        .unwrap();
    sweep();
    assert!(!private.exists("antigravity/.hh-claude-left"));
    assert!(!private.exists("antigravity/.hh-claude-done"));
    for folder in kept {
        assert!(private.exists(folder), "{folder}");
        private.remove_dir_all(folder).unwrap();
    }
}
