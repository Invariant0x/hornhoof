//! The server finishes every order by its own clock, the bridge open or closed. Only running time counts: nothing
//! moves during a pause, and time the server was down is not made up for.
use super::api::{RECORD, Ship};
use super::document::CLOCK;
use app_platform::documents;
use serde_json::Value;
use std::time::Duration;

const TICK: Duration = Duration::from_secs(2);

pub(super) fn start(_worker: app_platform::work::Dispatch) {
    tokio::spawn(async {
        let mut ticker = tokio::time::interval(TICK);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        // The first tick of an interval comes at once, before any time has run.
        ticker.tick().await;
        loop {
            ticker.tick().await;
            let _ = tokio::task::spawn_blocking(step).await;
        }
    });
}

fn step() {
    if app_core::pause::is_paused() {
        return;
    }
    let clock = documents::crew_principal(CLOCK, "Shipyard");
    if let Err((_, message)) = documents::commit_as(RECORD, &clock, |old| advance(old, TICK)) {
        eprintln!("shipyard: the order did not move on: {message}");
    }
}

/// The record one step later, with the compartment installed once its time is up. `None` with no order.
pub(super) fn advance(old: &Value, step: Duration) -> Option<Value> {
    let mut ship = Ship::stored(old).ok()?;
    let mut job = ship.job.take()?;
    job.elapsed += step.as_millis() as f64;
    if job.elapsed < job.duration as f64 {
        ship.job = Some(job);
    } else {
        ship.ids.push(job.id);
        ship.joints.push(job.joint);
    }
    serde_json::to_value(ship).ok()
}
