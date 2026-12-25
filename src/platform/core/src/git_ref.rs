//! The branch names the project accepts as a repository's base: plain names a git ref can carry,
//! never an option, a path out of the repository or something a shell or ref syntax would read.

const MAX_BRANCH: usize = 120;

/// The name and address the project's own commits carry while no account is known.
pub const NOBODY: (&str, &str) = ("Hornhoof", "hornhoof@localhost");

/// A plain branch name: 1..=120 bytes, not `HEAD`, no leading `-`, `/` or `.`, no trailing `/` or `.`,
/// no `..`, `//`, `@{`, `/.`, no whitespace or control character, none of `~^:?*[\`, and no `.lock`
/// at the end of any `/`-separated segment (git refuses such a ref).
pub fn valid_branch(name: &str) -> bool {
    !(name.is_empty()
        || name.len() > MAX_BRANCH
        || name == "HEAD"
        || name.starts_with(['-', '/', '.'])
        || name.ends_with(['/', '.'])
        || name.split('/').any(|segment| segment.ends_with(".lock"))
        || name.contains("..")
        || name.contains("//")
        || name.contains("@{")
        || name.contains("/.")
        || name
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || "~^:?*[\\".contains(c)))
}

#[cfg(test)]
mod tests {
    use super::valid_branch;

    #[test]
    fn every_old_prohibition_still_refuses() {
        let too_long = "a".repeat(121);
        for bad in [
            "HEAD",
            "-x",
            "/x",
            ".x",
            "x/",
            "x.",
            "x.lock",
            "a..b",
            "a//b",
            "a@{b",
            "a/.b",
            "a b",
            "a\tb",
            "a~b",
            "a^b",
            "a:b",
            "a?b",
            "a*b",
            "a[b",
            "a\\b",
            too_long.as_str(),
        ] {
            assert!(!valid_branch(bad), "{bad:?} must be refused");
        }
    }

    #[test]
    fn plain_names_pass_up_to_one_hundred_and_twenty_bytes() {
        let longest = "a".repeat(120);
        for good in ["main", "feature/x-1", "release/2.0", longest.as_str()] {
            assert!(valid_branch(good), "{good:?} must pass");
        }
    }

    #[test]
    fn an_empty_name_is_not_a_branch() {
        assert!(!valid_branch(""));
    }

    #[test]
    fn a_lock_ending_of_any_segment_is_refused_but_not_a_mere_substring() {
        assert!(!valid_branch("a.lock/b"));
        assert!(!valid_branch("x/y.lock/z"));
        assert!(valid_branch("a.locked/b"));
        assert!(valid_branch("lock/b"));
    }
}
