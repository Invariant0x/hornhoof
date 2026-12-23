const T0: i64 = 1_700_000_000_000;
const MIN: i64 = 60_000;

fn staff() -> Vec<WorkerInfo> {
    vec![WorkerInfo {
        id: "dev-1".to_owned(),
        name: "Dev".to_owned(),
        role: "developer".to_owned(),
        binding: "bind-1".to_owned(),
        skills: Vec::new(),
        officer: false,
    }]
}

/// A store with one plan: an interval (`minutes`) or a daily time (`at` and `zone`).
fn store_with(
    minutes: Option<u32>,
    at: Option<&str>,
    zone: Option<&str>,
) -> (SchedulesStore, Plan) {
    let mut store = SchedulesStore::default();
    let input = CreatePlanInput {
        agent_id: "dev-1".to_owned(),
        order: "Check the inbox".to_owned(),
        request_id: None,
        minutes,
        at: at.map(str::to_owned),
        time_zone: zone.map(str::to_owned),
        created_by_actor: None,
    };
    let plan = create_task_plan(&mut store, &staff(), input, T0).unwrap().0;
    (store, plan)
}

/// A PATCH of the schedule of the plan, one second after its creation.
fn patch(
    store: &mut SchedulesStore,
    minutes: Option<u32>,
    at: Option<&str>,
    zone: Option<&str>,
) -> Result<Plan, ModelError> {
    let patch = UpdatePlanInput {
        minutes,
        at: at.map(str::to_owned),
        time_zone: zone.map(str::to_owned),
        ..Default::default()
    };
    let id = store.plans[0].id.clone();
    update_plan(store, &staff(), &id, patch, T0 + 1_000)
}

fn daily(plan: &Plan) -> (&str, &str) {
    match &plan.schedule {
        ScheduleSpec::Daily { at, time_zone } => (at, time_zone),
        other => panic!("not a daily plan: {other:?}"),
    }
}

#[test]
fn f74_a_new_time_zone_alone_moves_a_daily_plan_to_it() {
    let (mut store, plan) = store_with(None, Some("09:00"), Some("UTC"));
    let moved =
        patch(&mut store, None, None, Some("Asia/Tokyo")).expect("a zone change is accepted");
    assert_eq!(daily(&moved), ("09:00", "Asia/Tokyo"));
    assert_eq!(
        moved.next_due_at_ms,
        next_due_after(&moved.schedule, T0 + 1_000).unwrap()
    );
    assert_ne!(
        moved.next_due_at_ms, plan.next_due_at_ms,
        "the slot follows the zone"
    );
}

#[test]
fn f74_a_new_time_of_day_alone_keeps_the_zone_of_the_plan() {
    let (mut store, _) = store_with(None, Some("09:00"), Some("Europe/Moscow"));
    let moved = patch(&mut store, None, Some("21:30"), None).expect("the zone is the plan's own");
    assert_eq!(daily(&moved), ("21:30", "Europe/Moscow"));
}

#[test]
fn f74_a_zone_is_refused_not_dropped_where_there_is_no_time_of_day() {
    // A zone alone, or with an interval, for a plan that runs every 30 minutes; and for a daily plan
    // that is asked to become an interval.
    for (minutes, zone) in [(None, "Asia/Tokyo"), (Some(15), "Asia/Tokyo")] {
        let (mut store, plan) = store_with(Some(30), None, None);
        let err =
            patch(&mut store, minutes, None, Some(zone)).expect_err("an interval has no zone");
        assert!(matches!(err, ModelError::Invalid(_)), "{err:?}");
        assert_eq!(store.plans[0].schedule, plan.schedule);
    }
    let (mut store, plan) = store_with(None, Some("09:00"), Some("UTC"));
    assert!(patch(&mut store, Some(15), None, Some("Asia/Tokyo")).is_err());
    assert_eq!(store.plans[0].schedule, plan.schedule);
}

#[test]
fn f74_a_bad_time_zone_is_refused_and_changes_nothing() {
    let (mut store, plan) = store_with(None, Some("09:00"), Some("UTC"));
    let err = patch(&mut store, None, None, Some("Mars/Base")).expect_err("an unknown zone");
    assert!(matches!(err, ModelError::Invalid(_)), "{err:?}");
    assert_eq!(store.plans[0].schedule, plan.schedule);
    assert_eq!(store.plans[0].next_due_at_ms, plan.next_due_at_ms);
}

#[test]
fn f74_the_resume_after_a_pause_puts_an_interval_on_its_next_slot() {
    let (mut store, plan) = store_with(Some(10), None, None);
    let slot = plan.next_due_at_ms;
    // The slot fell due during the pause; the company is resumed 3 minutes after it.
    assert!(skip_overdue_after_pause(&mut store, slot + 3 * MIN));
    assert_eq!(
        store.plans[0].next_due_at_ms,
        slot + 10 * MIN,
        "no catch-up, no shift of the grid"
    );
}

#[test]
fn f74_a_slot_of_the_grid_is_the_first_one_strictly_after_the_moment() {
    let spec = ScheduleSpec::Interval { minutes: 10 };
    let grid = T0 + 10 * MIN;
    assert_eq!(
        next_slot_from(&spec, grid, T0).unwrap(),
        grid,
        "a slot still ahead stays"
    );
    assert_eq!(
        next_slot_from(&spec, grid, grid).unwrap(),
        grid + 10 * MIN,
        "the moment itself is taken"
    );
    assert_eq!(
        next_slot_from(&spec, grid, grid + 30 * MIN + 1).unwrap(),
        grid + 40 * MIN,
        "missed slots are skipped, the grid is kept"
    );
}

/// The first officer's part comes from crew: the role itself lets nobody plan for another.
#[test]
fn the_officer_named_by_crew_plans_for_another() {
    let intent = || IntentInput {
        request_id: "r1".to_owned(),
        actor_id: "kai".to_owned(),
        target_agent_id: Some("dev-1".to_owned()),
        user_instruction: "Every hour".to_owned(),
        order: "Check the inbox".to_owned(),
        minutes: Some(60),
        at: None,
        time_zone: None,
    };
    let mut team = staff();
    team.push(WorkerInfo {
        id: "kai".to_owned(),
        role: "coordinator".to_owned(),
        ..team[0].clone()
    });
    let mut store = SchedulesStore::default();
    assert!(apply_schedule_intent(&mut store, &team, intent(), T0).is_err());
    team[1].officer = true;
    assert!(apply_schedule_intent(&mut store, &team, intent(), T0).is_ok());
}
