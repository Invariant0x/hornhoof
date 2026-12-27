//! What the world asks of others: furniture and a compartment a person decided on, and the letter of a moment
//! of their own. The calls are made outside the world's lock.

use super::{Context, State, places::Placement};

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Move {
        who: String,
        name: String,
        /// Where the piece stood, `None` for its own place.
        from: Option<Placement>,
        to: Placement,
    },
    Build {
        who: String,
        name: String,
        room: u8,
        beside: Option<u8>,
    },
    Send {
        who: String,
        id: String,
    },
    Check {
        who: String,
        id: String,
    },
}

/// Seconds of the ship's time until the next moment of somebody who did not say when.
pub const LATER: f64 = 30.0 * 60.0;

/// Who gets a letter now, and whose letter to look after. A moment comes when there is no work, the time they
/// asked for has passed or something happened to them, and only once the ship has its goal.
pub fn moments(st: &mut State, cx: &Context, ask: bool) -> Vec<Effect> {
    let free = st.alive && st.alarm.is_none() && !cx.aimless;
    let mut out = vec![];
    for p in &mut st.people {
        if let Some(id) = &p.letter {
            if ask {
                out.push(Effect::Check {
                    who: p.id.clone(),
                    id: id.clone(),
                });
            }
            continue;
        }
        let due = p.nudged || p.until.is_some_and(|until| until <= st.t);
        let busy = p.hold
            || p.absent_since.is_some()
            || p.step.is_some()
            || !p.steps.is_empty()
            || cx.work.contains_key(&p.id);
        if free && due && !busy {
            let id = format!("aboard-{}-{}", st.seed % 100_000, st.next_id);
            st.next_id += 1;
            (p.letter, p.until, p.nudged) = (Some(id.clone()), None, false);
            st.revision += 1;
            out.push(Effect::Send {
                who: p.id.clone(),
                id,
            });
        }
    }
    out
}
