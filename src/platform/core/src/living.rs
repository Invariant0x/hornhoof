//! What a person aboard sees and what they decide. The world publishes the one and takes the other, the turns of the
//! agents show the one and hand over the other, and neither knows the other. With no world nothing is said.

use std::collections::BTreeMap;
use std::sync::{Mutex, RwLock};

/// The world in words for the model.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scene {
    /// How a person acts aboard: the same from letter to letter.
    pub how: String,
    /// Where they are now, what is around, what came of their last decision.
    pub now: String,
}

/// One decision of a person, the JSON as the model wrote it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decision {
    pub who: String,
    pub act: String,
}

static SCENES: RwLock<BTreeMap<String, Scene>> = RwLock::new(BTreeMap::new());
static DECISIONS: Mutex<Vec<Decision>> = Mutex::new(Vec::new());

/// Replaces what everybody aboard sees.
pub fn publish(scenes: BTreeMap<String, Scene>) {
    if let Ok(mut slot) = SCENES.write() {
        *slot = scenes;
    }
}

pub fn scene(id: &str) -> Option<Scene> {
    SCENES.read().ok()?.get(id).cloned()
}

/// Of a person nobody published there is nothing to decide.
pub fn decide(who: &str, act: String) {
    if scene(who).is_none() {
        return;
    }
    if let Ok(mut list) = DECISIONS.lock() {
        list.push(Decision {
            who: who.to_owned(),
            act,
        });
    }
}

/// Everything decided since the last call, in order.
pub fn decided() -> Vec<Decision> {
    DECISIONS
        .lock()
        .map(|mut list| std::mem::take(&mut *list))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_decision_reaches_the_world_once_and_only_from_somebody_aboard() {
        let scene = Scene {
            how: "how".into(),
            now: "by the window".into(),
        };
        publish(BTreeMap::from([("mira".to_owned(), scene.clone())]));
        assert_eq!(super::scene("mira"), Some(scene));
        decide("mira", "{}".into());
        decide("ghost", "{}".into());
        let told = decided();
        assert_eq!(told.len(), 1);
        assert_eq!(told[0].who, "mira");
        assert!(decided().is_empty());
        publish(BTreeMap::new());
        assert_eq!(super::scene("mira"), None);
    }
}
