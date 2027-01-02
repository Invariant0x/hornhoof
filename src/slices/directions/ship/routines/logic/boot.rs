//! The bridge polls keep the world awake. With no viewer only membership, accepted work and what people
//! decided in their turns are taken in.

use std::time::Instant;

use super::api::{DECOR, aboard, service, service::Shared, ship};
use app_core::pause;

const KEYS: [&str; 4] = ["shared/crew", "shared/assignments", "shared/goals", DECOR];

pub(super) fn start(_worker: app_platform::work::Dispatch) {
    if aboard::enabled() {
        aboard::start();
    }
    let shared = service::shared();
    tokio::spawn(async move {
        let Ok(wake) = shared.lock().map(|s| s.watch.wake.clone()) else {
            return;
        };
        loop {
            let worker = shared.clone();
            let _ = tokio::task::spawn_blocking(move || step(&worker)).await;
            let Ok(delay) = shared.lock().map(|s| s.watch.delay(Instant::now())) else {
                return;
            };
            tokio::select! {
                _ = tokio::time::sleep(delay) => {}
                _ = wake.notified() => {}
            }
        }
    });
}

fn step(shared: &Shared) {
    let epoch = pause::epoch();
    let Ok(catalog) = shared.lock().map(|s| s.ctx.catalog.clone()) else {
        return;
    };
    let ctx = if pause::paused_since(epoch) {
        None
    } else {
        app_platform::documents::read_records(&KEYS).map(|records| {
            app_core::character::set_decisions(
                records
                    .values
                    .get("shared/crew")
                    .is_some_and(|crew| crew["characterDecisions"] == true),
            );
            ship::context_from(
                &|key| records.values.get(key).cloned(),
                records.modules,
                catalog,
            )
        })
    };
    let ctx = ctx.map(|mut ctx| {
        ctx.mounted = aboard::enabled();
        if ctx.mounted {
            return ctx;
        }
        let asked = shared.lock().map(|s| {
            let rooms = s.state.people.iter().map(|p| p.room).collect();
            (s.calls.clone(), rooms)
        });
        if let Ok((calls, rooms)) = asked {
            ship::surroundings(&calls, &mut ctx, rooms);
        }
        ctx
    });
    let effects = {
        let Ok(mut service) = shared.lock() else {
            return;
        };
        let still = app_core::character::still(pause::paused_since(epoch));
        let effects = service.poll(ctx, Instant::now(), epoch, still);
        if let Some(crew) = service.characters_changed() {
            app_core::character::publish(crew);
        }
        effects
    };
    service::dispatch(shared, effects);
}
