//! Access facts for shared/departments (F55): local-only management by owner,
//! read access for signed-in local members, closed on the published external address.
use app_platform::facts::{Facts, Methods, Route, Sub, Who};

// The roster of a department's group (agentIds, personIds) is set only by the owner's POST above; other
// slices read it through the in-process operation `roster` (contract/operations.json), not a route.
pub(super) const FACTS: Facts = Facts {
    access: &[
        Route::new(Sub::Slice, Methods::NotGet)
            .who(Who::Owner)
            .closed(),
        Route::new(Sub::Slice, Methods::Any).closed(),
    ],
    ..Facts::NONE
};
