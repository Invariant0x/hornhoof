//! Slots of a schedule: where an interval keeps its grid, and what a PATCH of the schedule means
//! (split from `model.rs`).

use super::model::{
    ModelError, ScheduleSpec, UpdatePlanInput, build_schedule_spec, next_due_after,
};

/// The length of an interval in ms; `None` for a daily time, which has no grid of its own.
fn interval_step_ms(spec: &ScheduleSpec) -> Option<i64> {
    match spec {
        ScheduleSpec::Interval { minutes } => {
            Some(i64::from(*minutes).saturating_mul(60_000).max(1))
        }
        ScheduleSpec::Daily { .. } => None,
    }
}

/// The first slot of the plan's own rhythm strictly after `now_ms`, counted from `grid_ms`, a slot of
/// that rhythm. An interval keeps its grid: a slot still ahead stays, missed ones are skipped and not
/// run. A daily time is the next local time of day.
pub fn next_slot_from(spec: &ScheduleSpec, grid_ms: i64, now_ms: i64) -> Result<i64, ModelError> {
    let Some(step) = interval_step_ms(spec) else {
        return next_due_after(spec, now_ms);
    };
    if grid_ms > now_ms {
        return Ok(grid_ms);
    }
    let behind = now_ms.saturating_sub(grid_ms) / step + 1;
    Ok(grid_ms.saturating_add(behind.saturating_mul(step)))
}

/// The next slot after a run that fell due at `slot_ms` and was taken at `now_ms`. An interval keeps its
/// rhythm from the slot, so the delay of the loop's tick does not add up run after run.
pub fn next_slot_after(spec: &ScheduleSpec, slot_ms: i64, now_ms: i64) -> Result<i64, ModelError> {
    let step = interval_step_ms(spec).unwrap_or(0);
    next_slot_from(spec, slot_ms.saturating_add(step), now_ms)
}

/// The schedule a PATCH asks for, if it names one. A daily plan keeps the part the request leaves out;
/// a zone belongs to a time of day, so it is refused with an interval instead of being dropped.
pub fn patched_schedule(
    current: &ScheduleSpec,
    patch: &UpdatePlanInput,
) -> Result<Option<ScheduleSpec>, ModelError> {
    if (patch.minutes, &patch.at, &patch.time_zone) == (None, &None, &None) {
        return Ok(None);
    }
    let (mut at, mut zone) = (patch.at.clone(), patch.time_zone.clone());
    if let (
        ScheduleSpec::Daily {
            at: kept_at,
            time_zone: kept_zone,
        },
        None,
    ) = (current, patch.minutes)
    {
        at = at.or_else(|| Some(kept_at.clone()));
        zone = zone.or_else(|| Some(kept_zone.clone()));
    } else if zone.is_some() && at.is_none() {
        return Err(ModelError::Invalid(
            "Часовой пояс задаётся только для ежедневного времени дня",
        ));
    }
    build_schedule_spec(patch.minutes, at, zone).map(Some)
}
