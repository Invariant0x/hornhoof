//! Storage boundary for projects created before full-path IDs. Public requests
//! use only current IDs. We never inspect the contents of a user's document.
use super::{Failure, Project, StatusCode, fail};
use app_core::FeatureId;
use std::{borrow::Cow, collections::BTreeMap};

// Journal v1 used these scopes in its replay keys. Keep that representation
// private, including for new commands, so a retry across an upgrade stays a retry.
const OLD: [(&str, &str); 2] = [
    ("workspace", FeatureId::COMMON),
    ("worlds", FeatureId::DIRECTIONS),
];

pub(super) fn journal_id(key: &str) -> Cow<'_, str> {
    if let Some((prefix, tail)) = key.split_once('/') {
        for (previous, public) in OLD {
            if prefix == public {
                return Cow::Owned(format!("{previous}/{tail}"));
            }
        }
    }
    Cow::Borrowed(key)
}

pub(super) fn journal_operation(op: &str) -> Cow<'_, str> {
    match op.strip_prefix("put:") {
        Some(id) => Cow::Owned(format!("put:{}", journal_id(id))),
        None => Cow::Borrowed(op),
    }
}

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
                    "Конфликт идентификаторов в сохранённом проекте",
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
    for entry in &mut project.journal {
        upgrade(&mut entry.receipt.revisions)?;
    }
    Ok(project)
}
