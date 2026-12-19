//! Common contracts independent of transport, game and persistence.

pub mod aboard;
pub mod access;
pub mod activity;
pub mod alarm;
pub mod character;
pub mod deadlines;
pub mod exclusion;
pub mod pause;
pub mod protocol;
pub mod ship_crew;
pub mod storage_pressure;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeatureId(String);

impl FeatureId {
    pub fn parse(value: &str) -> Option<Self> {
        let parts: Vec<_> = value.split('/').collect();
        match parts.as_slice() {
            ["workspace", name] if slug(name) => {}
            ["worlds", world, name] if slug(world) && slug(name) => {}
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
    fn worlds_and_workspace_have_disjoint_names() {
        for id in ["workspace/a-2", "worlds/a-2/a-2"] {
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
            "workspace/",
            "workspace/../x",
            "worlds/a",
            "worlds/A/b",
            "workspace/1a",
            "workspace/a--b",
            "workspace/x-",
            "workspace/%2f",
        ] {
            assert!(FeatureId::parse(id).is_none(), "{id}");
        }
    }
}
