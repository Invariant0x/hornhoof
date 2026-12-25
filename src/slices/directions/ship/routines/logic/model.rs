//! The world aboard. It knows where everybody and everything is, what is built and what is physically
//! possible; what to do is each person's own decision, and the world carries it out. No I/O and no system
//! clock: the caller passes the context and the second to go on to.

#[path = "biography.rs"]
pub mod biography;
#[path = "character.rs"]
pub mod character;
#[path = "crew.rs"]
pub mod crew;
#[path = "decision.rs"]
pub mod decision;
#[path = "find.rs"]
pub mod find;
#[path = "hands.rs"]
mod hands;
#[path = "moments.rs"]
pub mod moments;
#[path = "old.rs"]
pub mod old;
#[path = "places.rs"]
pub mod places;
#[path = "progression.rs"]
pub mod progression;
#[path = "rearrange.rs"]
mod rearrange;
#[path = "scene.rs"]
pub mod scene;
#[path = "snapshot.rs"]
pub mod snapshot;
#[path = "state.rs"]
pub mod state;
#[path = "steps.rs"]
pub mod steps;

pub use character::{fnv, mix};
pub use crew::{Context, Member, Work};
pub use moments::Effect;
pub use places::{Catalog, Placement};
pub use state::{Alarm, Person, State, Thing, Traits, Undo};

/// Brings the world in step with the ship, then lets every step run up to `until`.
pub fn run(st: &mut State, cx: &Context, until: f64) -> Vec<Effect> {
    if crew::sync(st, cx) {
        st.revision += 1;
    }
    if let Some(board) = &cx.board {
        let t = st.t;
        progression::sync_board(st, board, t);
    }
    steps::advance(st, cx, until)
}

#[cfg(test)]
#[path = "../tests/world_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "../tests/profile_tests.rs"]
mod profile_tests;
