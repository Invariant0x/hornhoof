//! What this slice tells the platform: which ship modules are built, from its own record.
use app_platform::facts::{Facts, View};
use std::collections::BTreeSet;

fn modules(view: &View) -> BTreeSet<u8> {
    view.get("directions/ship/shipyard")
        .and_then(|record| record["ids"].as_array())
        .map(|ids| {
            ids.iter()
                .filter_map(|id| u8::try_from(id.as_u64()?).ok())
                .collect()
        })
        .unwrap_or_else(|| BTreeSet::from([1]))
}

pub(super) const FACTS: Facts = Facts {
    ship_modules: Some(modules),
    ..Facts::NONE
};
