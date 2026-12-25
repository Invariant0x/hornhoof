//! A free id made from a name: the one rule behind the slices' generated ids. The slice gives its
//! prefix, length and fallback word, and says which ids are taken.

/// How a slice makes ids from names.
#[derive(Clone, Copy, Debug)]
pub struct Slug<'a> {
    /// Put before every id (may be empty).
    pub prefix: &'a str,
    /// The stem stops growing once it reaches this many bytes.
    pub max: usize,
    /// The stem when the name has no ASCII letter or digit.
    pub fallback: &'a str,
}

impl Slug<'_> {
    /// `prefix` + the name's stem, or with `-2`, `-3`… after the stem while `taken` says so. The
    /// stem is the name's ASCII letters and digits in lower case; every other run of characters
    /// is one `-`, never leading; the length is checked after each character; outer `-` go.
    pub fn free_id(&self, name: &str, taken: impl Fn(&str) -> bool) -> String {
        let mut stem = String::new();
        for ch in name.chars() {
            if ch.is_ascii_alphanumeric() {
                stem.push(ch.to_ascii_lowercase());
            } else if !stem.is_empty() && !stem.ends_with('-') {
                stem.push('-');
            }
            if stem.len() >= self.max {
                break;
            }
        }
        let stem = match stem.trim_matches('-') {
            "" => self.fallback,
            stem => stem,
        };
        let prefix = self.prefix;
        let mut id = format!("{prefix}{stem}");
        let mut n = 2_usize;
        while taken(&id) {
            id = format!("{prefix}{stem}-{n}");
            n += 1;
        }
        id
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOOL: Slug<'static> = Slug {
        prefix: "",
        max: 28,
        fallback: "tool",
    };
    const SKILL: Slug<'static> = Slug {
        prefix: "sk-",
        max: 32,
        fallback: "skill",
    };

    fn taken<'a>(ids: &'a [&'a str]) -> impl Fn(&str) -> bool + 'a {
        move |id| ids.contains(&id)
    }

    /// A3: a name of 30 letters is cut at 28 for one slice and kept whole for the other, and each
    /// counts its own taken ids from 2 on its own stem.
    #[test]
    fn the_length_is_the_slices_own_and_the_suffix_follows_the_cut_stem() {
        let name = "Abcdefghij Klmnopqrst Uvwxyz12";
        let short = "abcdefghij-klmnopqrst-uvwxyz";
        let whole = "sk-abcdefghij-klmnopqrst-uvwxyz12";
        assert_eq!(TOOL.free_id(name, |_| false), short);
        assert_eq!(SKILL.free_id(name, |_| false), whole);
        let ids = [short, "abcdefghij-klmnopqrst-uvwxyz-2", whole];
        assert_eq!(
            TOOL.free_id(name, taken(&ids)),
            "abcdefghij-klmnopqrst-uvwxyz-3"
        );
        assert_eq!(
            SKILL.free_id(name, taken(&ids)),
            "sk-abcdefghij-klmnopqrst-uvwxyz12-2"
        );
    }

    /// A3: a name with no ASCII letter or digit, or none at all, takes the slice's own fallback
    /// word; when it is taken, the suffix goes after the fallback, with the prefix kept.
    #[test]
    fn an_empty_or_non_ascii_name_takes_the_slices_fallback_word() {
        for name in ["", "日本 — ü", "  --  "] {
            assert_eq!(TOOL.free_id(name, |_| false), "tool", "{name:?}");
            assert_eq!(SKILL.free_id(name, |_| false), "sk-skill", "{name:?}");
        }
        let ids = ["tool", "sk-skill", "sk-skill-2"];
        assert_eq!(TOOL.free_id("日本", taken(&ids)), "tool-2");
        assert_eq!(SKILL.free_id("日本", taken(&ids)), "sk-skill-3");
    }

    /// A3: separators collapse to one `-` and never lead or trail; non-ASCII letters count as
    /// separators; the cut comes after the character that reaches the length.
    #[test]
    fn separators_collapse_and_the_cut_is_checked_after_each_character() {
        assert_eq!(
            TOOL.free_id("  Weekly  Report!!", |_| false),
            "weekly-report"
        );
        assert_eq!(TOOL.free_id("Café au lait", |_| false), "caf-au-lait");
        let cut = Slug {
            prefix: "",
            max: 4,
            fallback: "x",
        };
        assert_eq!(cut.free_id("abc def", |_| false), "abc");
        assert_eq!(cut.free_id("abcd efg", |_| false), "abcd");
    }
}
