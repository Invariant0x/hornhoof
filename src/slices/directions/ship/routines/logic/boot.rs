//! The bridge polls keep a single crew simulation awake. With no viewer,
//! only membership and accepted work need occasional synchronisation.

use std::time::Instant;

use super::api::{self, DECOR, Shared, model::Effect};
use app_core::pause;

const KEYS: [&str; 3] = ["shared/crew", "shared/assignments", DECOR];

pub(super) fn start(_worker: app_platform::work::Dispatch) {
    let shared = api::shared();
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
    let Ok((visible, catalog)) = shared
        .lock()
        .map(|s| (s.watch.visible(Instant::now()), s.catalog()))
    else {
        return;
    };
    let keys = if visible { &KEYS[..] } else { &KEYS[..2] };
    let ctx = if pause::paused_since(epoch) {
        None
    } else {
        app_platform::documents::read_records(keys).map(|records| {
            app_core::character::set_decisions(
                records
                    .values
                    .get("shared/crew")
                    .is_some_and(|crew| crew["characterDecisions"] == true),
            );
            let mut ctx = api::context_from(
                &|key| records.values.get(key).cloned(),
                records.modules,
                catalog,
            );
            ctx.alarm = api::current_alarm();
            ctx
        })
    };
    let effects = {
        let Ok(mut service) = shared.lock() else {
            return;
        };
        let now = Instant::now();
        if !visible && service.watch.visible(now) {
            // A poll raced our metadata-only read. Its wake permit requests
            // a complete read before we make any decision about furniture.
            return;
        }
        let effects = service.poll(ctx, now, epoch, pause::paused_since(epoch));
        if let Some(crew) = service.characters_changed() {
            app_core::character::publish(crew);
        }
        effects
    };
    for effect in effects {
        dispatch(shared, effect, epoch);
    }
}

pub(super) fn dispatch(shared: &Shared, effect: Effect, epoch: u64) {
    let Effect::Furniture {
        initiative_id,
        by,
        by_name,
        code,
        to,
        ..
    } = effect;
    let decor = {
        let Ok(mut service) = shared.lock() else {
            return;
        };
        if !service.watch.visible(Instant::now())
            || pause::paused_since(epoch)
            || !service.state.initiative
        {
            service.discard(&initiative_id);
            return;
        }
        service.decor()
    };
    let result = api::crew_move(
        &decor,
        &app_platform::documents::crew_principal(&by, &by_name),
        code,
        &to,
    );
    if let Ok(mut service) = shared.lock() {
        service.apply(&initiative_id, result);
    }
}
