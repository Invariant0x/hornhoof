//! Access facts for shared/departments (F55): read access for signed-in local members, closed to outsiders at
//! the published address.
use app_platform::facts::{Facts, Methods, Route, Sub, Who};

// Other slices read who is in a department's group through the in-process operation `roster`
// (contract/operations.json), not a route.
pub(super) const FACTS: Facts = Facts {
    access: &[
        Route::new(Sub::Slice, Methods::NotGet)
            .who(Who::Owner)
            .closed(),
        Route::new(Sub::Slice, Methods::Any).closed(),
    ],
    ..Facts::NONE
};
