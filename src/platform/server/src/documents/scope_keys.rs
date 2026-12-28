//! Storage boundary for projects created before full-path IDs. Public requests
//! use only current IDs. We never inspect the contents of a user's document.
use super::{Failure, Project, StatusCode, fail};
use app_core::FeatureId;
use std::collections::BTreeMap;

const OLD: [(&str, &str); 2] = [
    ("workspace", FeatureId::COMMON),
    ("worlds", FeatureId::DIRECTIONS),
];

fn upgrade(map: &mut BTreeMap<String, impl Sized>) -> Result<(), Failure> {
    for (previous, public) in OLD {
        let prefix = format!("{previous}/");
        let names = map
            .range(prefix.clone()..)
            .take_while(|(id, _)| id.starts_with(&prefix))
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>();
        for old in names {
            let current = format!("{public}/{}", &old[prefix.len()..]);
            if FeatureId::parse(&current).is_none() || map.contains_key(&current) {
                return Err(fail(
                    StatusCode::CONFLICT,
                    "Conflicting ids in the saved project",
                ));
            }
            if let Some(value) = map.remove(&old) {
                map.insert(current, value);
            }
        }
    }
    Ok(())
}

/// Read-only until the next normal atomic commit. A collision aborts the
/// whole read before anything is published, including the private-record view.
pub(super) fn current(mut project: Project) -> Result<Project, Failure> {
    upgrade(&mut project.records)?;
    Ok(project)
}
