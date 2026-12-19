//! Server startup hook: one 500 ms loop that advances the crew-life
//! simulation, reads the public records it depends on and executes the
//! furniture moves the crew decides on through the decor record's own rule.

use std::time::{Duration, Instant};

use super::api::{self, DECOR, Shared, model::Effect};

const TICK: Duration = Duration::from_millis(500);
/// A stalled server must not make the crew live through the stall in one jump.
const MAX_DT: f64 = 5.0;
const KEYS: [&str; 3] = ["workspace/crew", "workspace/assignments", DECOR];

pub(super) fn start(_worker: app_platform::work::Dispatch) {
    let shared = api::shared();
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(TICK);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut last: Option<Instant> = None;
        loop {
            ticker.tick().await;
            let now = Instant::now();
            let paused = app_core::pause::is_paused();
            // Downtime and pauses are never counted: the clock restarts from `now`.
            let dt = match (paused, last) {
                (false, Some(t)) => now.duration_since(t).as_secs_f64().min(MAX_DT),
                _ => 0.0,
            };
            last = Some(now);
            let shared = shared.clone();
            let _ = tokio::task::spawn_blocking(move || step(&shared, dt, paused, now)).await;
        }
    });
}

fn step(shared: &Shared, dt: f64, paused: bool, now: Instant) {
    let Some(records) = app_platform::documents::read_records(&KEYS) else {
        return;
    };
    let effects = {
        let Ok(mut service) = shared.lock() else {
            return;
        };
        let aboard = app_core::aboard::people()
            .map(|list| list.into_iter().map(|p| (p.id, p.name)).collect());
        let mut ctx = api::context_from(
            &|key| records.values.get(key).cloned(),
            aboard,
            records.modules.clone(),
            service.catalog(),
        );
        ctx.alarm = api::current_alarm();
        let effects = service.tick(dt, paused, ctx, now);
        if let Some(crew) = service.characters_changed() {
            app_core::character::publish(crew);
        }
        effects
    };
    for effect in effects {
        let Effect::Furniture {
            initiative_id,
            by,
            by_name,
            code,
            to,
            ..
        } = effect;
        let decor = shared.lock().map(|service| service.decor()).ok();
        let result = match decor {
            Some(decor) => api::crew_move(
                &decor,
                &app_platform::documents::crew_principal(&by, &by_name),
                code,
                &to,
            ),
            None => Err("Перестановка ничего не изменила".to_owned()),
        };
        if let Ok(mut service) = shared.lock() {
            service.apply(&initiative_id, result);
        }
    }
}
