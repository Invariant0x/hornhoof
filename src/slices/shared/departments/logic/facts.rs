//! Access facts for shared/departments (F55): local-only management by owner,
//! read access for signed-in local members, closed on the published external address.
//! Starting orders holds on pause at the gateway level.
//! Deliberate boundary: `POST /*/orders/*/reassign` passes the gateway on pause because
//! `facts.rs` does not inspect the JSON body; the handler in `api.rs` enforces pause
//! conditionally (`resume: true` returns `503 paused`, `resume: false` returns `200 OK`).
use app_platform::facts::{Facts, Methods, Pause, Route, Sub, Who};

// The roster of a department's group (agentIds, personIds) changes only through the owner's PUT/POST
// above; other slices read it through the in-process operation `roster` (contract/operations.json),
// which is not a route and needs no rule here.
pub(super) const FACTS: Facts = Facts {
    access: &[
        Route::new(Sub::Pattern("/*/orders/*/start"), Methods::NotGet)
            .who(Who::Owner)
            .closed()
            .pause(Pause::Hold),
        Route::new(Sub::Slice, Methods::NotGet)
            .who(Who::Owner)
            .closed(),
        Route::new(Sub::Slice, Methods::Any).closed(),
    ],
    ..Facts::NONE
};
