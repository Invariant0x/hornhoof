//! Common contracts independent of transport, game and persistence.

/// The reasoning levels a person may choose for an agent, from the lowest.
pub const EFFORTS: [&str; 4] = ["low", "medium", "high", "xhigh"];

/// The reasoning level of the first officer's role: the server that sends a turn to another computer
/// names it in the order, as the slice that runs turns does at home.
pub const OFFICER_EFFORT: &str = "xhigh";

pub mod aboard;
pub mod access;
pub mod activity;
pub mod alarm;
pub mod canon;
pub mod character;
pub mod clock;
pub mod crew_words;
pub mod deadlines;
pub mod exclusion;
pub mod file_words;
pub mod fold;
pub mod git_ref;
pub mod living;
pub mod pause;
pub mod phone_words;
pub mod protocol;
pub mod relay;
pub mod returns;
pub mod secrets;
pub mod ship_crew;
pub mod slug;
pub mod standing;
pub mod storage_pressure;
pub mod tree;
pub mod vault_words;

/// Fails when this test binary was built from another tree than the one under check (see `tree`).
#[cfg(test)]
#[test]
fn built_from_the_tree_under_check() {
    tree::assert_built_in_checked_tree(env!("CARGO_MANIFEST_DIR"));
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeatureId(String);

impl FeatureId {
    pub const COMMON: &'static str = "shared";
    pub const DIRECTIONS: &'static str = "directions";

    /// Storage keeps its existing names when a public scope changes.
    pub fn storage_prefix(&self) -> String {
        self.0
            .split_once('/')
            .expect("validated id")
            .1
            .replace('/', "-")
    }

    pub fn parse(value: &str) -> Option<Self> {
        let parts: Vec<_> = value.split('/').collect();
        match parts.as_slice() {
            [Self::COMMON, name] if slug(name) => {}
            [Self::DIRECTIONS, direction, name] if slug(direction) && slug(name) => {}
            _ => return None,
        }
        Some(Self(value.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn endpoint(&self) -> String {
        format!("/api/{}", self.0)
    }
}

fn slug(s: &str) -> bool {
    s.len() <= 48
        && s.starts_with(|c: char| c.is_ascii_lowercase())
        && s.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directions_and_common_have_disjoint_names() {
        for id in ["shared/a-2", "directions/a-2/a-2"] {
            assert_eq!(
                FeatureId::parse(id).unwrap().endpoint(),
                format!("/api/{id}")
            );
        }
    }

    #[test]
    fn rejects_ambiguous_names() {
        for id in [
            "",
            "shared/",
            "shared/../x",
            "directions/a",
            "directions/A/b",
            "shared/1a",
            "shared/a--b",
            "shared/x-",
            "shared/%2f",
        ] {
            assert!(FeatureId::parse(id).is_none(), "{id}");
        }
    }
}
