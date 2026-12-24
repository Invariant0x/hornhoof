const T0: i64 = 1_700_000_000_000;
const MIN: i64 = 60_000;

fn staff() -> Vec<WorkerInfo> {
    vec![WorkerInfo {
        id: "dev-1".to_owned(),
        name: "Dev".to_owned(),
        role: "developer".to_owned(),
        binding: "bind-1".to_owned(),
    }]
}

/// A store with one plan that runs every `minutes`.
fn store_with(minutes: u32) -> (SchedulesStore, Plan) {
    let mut store = SchedulesStore::default();
    let input = CreatePlanInput {
        agent_id: "dev-1".to_owned(),
        order: "Check the inbox".to_owned(),
        request_id: None,
        minutes: Some(minutes),
        at: None,
        time_zone: None,
        created_by_actor: None,
    };
    let plan = create_task_plan(&mut store, &staff(), input, T0).unwrap().0;
    (store, plan)
}

#[test]
fn f74_the_resume_after_a_pause_puts_an_interval_on_its_next_slot() {
    let (mut store, plan) = store_with(10);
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

/// Anybody aboard plans for another, as a person in the crew would.
#[test]
fn an_agent_plans_for_another_whatever_its_role() {
    let intent = IntentInput {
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
        ..team[0].clone()
    });
    let mut store = SchedulesStore::default();
    assert!(apply_schedule_intent(&mut store, &team, intent, T0).is_ok());
}
