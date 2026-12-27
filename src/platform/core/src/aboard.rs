//! Process-wide list of the people who belong to the installed project.
//!
//! Only `shared/membership` publishes it, after it reads or writes its own
//! accounts. World workers (for example the crew life simulation) and the fleet
//! read it to know which human members are aboard without importing membership
//! or reading its private records. Emails, login links and sessions never enter
//! this list: only stable ids, display names and the owner flag.

use std::sync::RwLock;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Person {
    pub id: String,
    pub name: String,
    pub owner: bool,
}

static PEOPLE: RwLock<Option<Vec<Person>>> = RwLock::new(None);

/// Replaces the published list. Called by the membership slice only.
pub fn publish(people: Vec<Person>) {
    if let Ok(mut slot) = PEOPLE.write() {
        *slot = Some(people);
    }
}

/// The last published list, or `None` before membership has loaded.
pub fn people() -> Option<Vec<Person>> {
    PEOPLE.read().ok().and_then(|slot| slot.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publish_replaces_the_whole_list() {
        let first = vec![Person {
            id: "captain".into(),
            name: "Ana".into(),
            owner: true,
        }];
        publish(first.clone());
        assert_eq!(people(), Some(first));
        publish(Vec::new());
        assert_eq!(people(), Some(Vec::new()));
    }
}
