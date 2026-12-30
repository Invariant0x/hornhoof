// The timer from the outside: the HTTP API, the tick, and what reaches the mailbox.

const T0: i64 = 1_700_000_000_000;
const MIN: i64 = 60_000;

fn dev() -> Vec<WorkerInfo> {
    vec![worker("dev-1", "developer", "bind-1")]
}

/// The plan of the first test: `dev-1` is asked to ping every five minutes.
async fn create_ping(h: &Harness, agent: &str) -> Value {
    let body = json!({ "agentId": agent, "order": "Ping", "minutes": 5 });
    let (status, _, plan) = send(h.router(), "POST", "/", owner(), Some(body)).await;
    assert_eq!(status, StatusCode::CREATED);
    plan
}

async fn listed(h: &Harness) -> Value {
    let (status, _, snapshot) = send(h.router(), "GET", "/", owner(), None).await;
    assert_eq!(status, StatusCode::OK);
    snapshot
}

#[tokio::test]
async fn a_due_schedule_puts_one_letter_and_a_second_tick_or_a_restart_adds_none() {
    let h = Harness::new("one-letter", T0, dev());
    let plan = create_ping(&h, "dev-1").await;
    assert_eq!(plan["nextDueAtMs"], T0 + 5 * MIN);
    h.runtime.tick().await;
    assert!(h.mail.sent().is_empty(), "not due yet");

    h.clock.set(T0 + 5 * MIN);
    h.runtime.tick().await;
    h.runtime.tick().await;
    let restarted = h.reopen(T0 + 5 * MIN + 1_000, dev());
    restarted.runtime.tick().await;

    let slot = T0 + 5 * MIN;
    assert_eq!(
        h.mail.sent(),
        [(
            "dev-1".to_owned(),
            format!("sched-1-{slot}"),
            "Ping".to_owned()
        )]
    );
    assert!(restarted.mail.sent().is_empty());
    let snapshot = listed(&h).await;
    assert_eq!(snapshot["plans"][0]["nextDueAtMs"], T0 + 10 * MIN);
    assert_eq!(snapshot["plans"][0]["lastRunAtMs"], slot);
    assert_eq!(snapshot["plans"][0]["lastLetter"], "pending");
}

#[tokio::test]
async fn while_the_old_letter_is_in_the_mailbox_the_run_is_skipped() {
    let h = Harness::new("waiting", T0, dev());
    create_ping(&h, "dev-1").await;
    h.clock.set(T0 + 5 * MIN);
    h.runtime.tick().await;
    h.mail.set_state("pending");
    h.clock.set(T0 + 10 * MIN);
    h.runtime.tick().await;
    assert_eq!(h.mail.sent().len(), 1);
    assert_eq!(listed(&h).await["plans"][0]["lastLetter"], "pending");
    h.mail.set_state("completed");
    h.clock.set(T0 + 15 * MIN);
    h.runtime.tick().await;
    assert_eq!(h.mail.sent().len(), 2);
}

#[tokio::test]
async fn a_pause_and_a_restart_in_it_make_up_no_missed_run() {
    let h = Harness::new("pause", T0, dev());
    create_ping(&h, "dev-1").await;
    h.pause.pause();
    h.clock.set(T0 + 5 * MIN);
    h.runtime.tick().await;

    let later = T0 + 3 * 60 * MIN;
    let restarted = h.reopen(later, dev());
    restarted.pause.pause();
    restarted.runtime.tick().await;
    restarted.pause.resume(later);
    restarted.runtime.tick().await;
    assert!(h.mail.sent().is_empty() && restarted.mail.sent().is_empty());

    let next = restarted.plan(0).next_due_at_ms;
    assert!(next > later && (next - T0) % (5 * MIN) == 0, "on the grid");
    restarted.clock.set(next);
    restarted.runtime.tick().await;
    assert_eq!(restarted.mail.sent().len(), 1);
}

#[tokio::test]
async fn a_pause_shorter_than_a_tick_skips_the_slot_inside_it() {
    let h = Harness::new("short-pause", T0, dev());
    create_ping(&h, "dev-1").await;
    h.pause.resume(T0 + 5 * MIN + 1_000);
    h.clock.set(T0 + 5 * MIN + 2_000);
    h.runtime.tick().await;
    assert!(h.mail.sent().is_empty());
    assert_eq!(h.plan(0).next_due_at_ms, T0 + 10 * MIN);
}

#[tokio::test]
async fn never_another_subscription_until_the_owner_binds_it_anew() {
    let h = Harness::new("binding", T0, dev());
    create_ping(&h, "dev-1").await;
    h.dispatch
        .set_staff(vec![worker("dev-1", "developer", "bind-2")]);
    h.clock.set(T0 + 5 * MIN);
    h.runtime.tick().await;
    assert!(h.mail.sent().is_empty());
    assert_eq!(h.plan(0).hold_reason, Some(HoldReason::ProfileChanged));

    let body = json!({ "rebind": true });
    let (status, _, _) = send(h.router(), "PATCH", "/sched-1", owner(), Some(body)).await;
    assert_eq!(status, StatusCode::OK);
    h.clock.set(h.plan(0).next_due_at_ms);
    h.runtime.tick().await;
    assert_eq!(h.mail.sent().len(), 1);
}

#[tokio::test]
async fn an_absent_or_excluded_member_gets_no_letter() {
    let h = Harness::new("absent", T0, dev());
    create_ping(&h, "dev-1").await;
    h.dispatch.set_staff(Vec::new());
    h.clock.set(T0 + 5 * MIN);
    h.runtime.tick().await;
    assert_eq!(h.plan(0).next_due_at_ms, T0 + 10 * MIN);
    h.dispatch.set_staff(dev());
    assert_eq!(listed(&h).await["plans"][0]["lastLetter"], "not_sent");

    h.excluded.lock().unwrap().push("dev-1".to_owned());
    h.clock.set(T0 + 10 * MIN);
    h.runtime.tick().await;
    assert!(h.mail.sent().is_empty());
    let plan = h.plan(0);
    assert_eq!(
        (plan.enabled, plan.hold_reason),
        (false, Some(HoldReason::AgentExcluded))
    );
}

#[tokio::test]
async fn a_pause_between_the_slot_and_the_send_leaves_no_letter_behind_it() {
    let h = Harness::new("pause-mid", T0, dev());
    create_ping(&h, "dev-1").await;
    create_ping(&h, "dev-1").await;
    *h.mail.pauses.lock().unwrap() = Some(h.pause.clone());
    h.clock.set(T0 + 5 * MIN);
    h.runtime.tick().await;
    assert_eq!(h.mail.sent().len(), 1);
    assert_eq!(h.plan(1).last_letter, None);
}

#[tokio::test]
async fn a_letter_the_mailbox_refuses_is_shown_as_not_sent_and_not_repeated() {
    let h = Harness::new("refused", T0, dev());
    create_ping(&h, "dev-1").await;
    h.mail.refuse();
    h.clock.set(T0 + 5 * MIN);
    h.runtime.tick().await;
    h.runtime.tick().await;
    assert_eq!(h.mail.tries(), 1);
    assert_eq!(listed(&h).await["plans"][0]["lastLetter"], "not_sent");
}

#[tokio::test]
async fn daily_time_survives_the_dst_change_and_downtime_without_a_double_or_a_catch_up() {
    let h = Harness::new("daily", ts("2026-03-07T13:00:00Z"), dev());
    let body = json!({ "agentId": "dev-1", "order": "Standup", "at": "09:00", "timeZone": "America/New_York" });
    let (status, _, _) = send(h.router(), "POST", "/", owner(), Some(body)).await;
    assert_eq!(status, StatusCode::CREATED);
    h.clock.set(ts("2026-03-07T14:00:00Z"));
    h.runtime.tick().await;
    assert_eq!(h.mail.sent().len(), 1);
    // 23 hours later on the clock, 09:00 on the wall.
    assert_eq!(h.plan(0).next_due_at_ms, ts("2026-03-08T13:00:00Z"));

    let h2 = h.reopen(ts("2026-03-20T02:00:00Z"), dev());
    h2.mail.set_state("completed");
    h2.runtime.tick().await;
    assert!(h2.mail.sent().is_empty());
    assert_eq!(h2.plan(0).next_due_at_ms, ts("2026-03-20T13:00:00Z"));
}

#[tokio::test]
async fn the_operations_watch_of_an_old_file_is_dropped_and_not_made_again() {
    let watcher = vec![worker("dev-1", "ops", "bind-1")];
    let h = Harness::new("ops", T0, watcher);
    let mut watch = old_plan(
        "ops-watch:dev-1",
        json!({ "mode": "interval", "minutes": 10 }),
        json!("skill_removed"),
        json!(null),
    );
    watch["kind"] = json!("ops_watch");
    watch["autoManaged"] = json!(true);
    let kept = old_plan(
        "sched-1",
        json!({ "mode": "interval", "minutes": 5 }),
        json!(null),
        json!(null),
    );
    h.write_raw(&json!({ "version": 1, "plans": [watch, kept], "opsWatchOverrides": ["x"] }));

    let snapshot = listed(&h).await;
    assert_eq!(snapshot["plans"].as_array().unwrap().len(), 1);
    assert_eq!(snapshot["plans"][0]["id"], "sched-1");
    h.clock.set(T0 + 5 * MIN);
    h.runtime.tick().await;
    assert_eq!(h.stored().plans.len(), 1);
    assert_eq!(h.mail.sent().len(), 1);
}

#[tokio::test]
async fn a_file_of_the_delivery_engine_opens_and_the_schedules_go_on() {
    let h = Harness::new("old-file", T0, dev());
    let old = json!({
        "version": 1, "nextSeq": 7, "lastPauseEpoch": 2, "opsWatchOverrides": [], "dedupe": [],
        "journal": [{ "id": "run-3", "planId": "sched-1", "agentId": "dev-1", "kind": "task",
            "startedAtMs": T0, "finishedAtMs": T0, "outcome": "succeeded", "ambiguous": false,
            "paidRetryBlocked": false, "summary": "done" }],
        "plans": [
            old_plan("sched-1", json!({ "mode": "interval", "minutes": 5 }), json!(null), json!("succeeded")),
            old_plan("sched-2", json!({ "mode": "daily", "at": "09:00", "timeZone": "UTC" }),
                json!("ambiguous_failure"), json!("unknown_completion")),
            old_plan("sched-3", json!({ "mode": "interval", "minutes": 5 }),
                json!("profile_changed"), json!("profile_changed")),
        ]
    });
    h.write_raw(&old);

    let snapshot = listed(&h).await;
    assert_eq!(snapshot["plans"].as_array().unwrap().len(), 3);
    // An outcome that was never confirmed switches the plan off; the owner switches it on.
    assert_eq!(snapshot["plans"][1]["enabled"], false);
    assert!(snapshot["plans"][1].get("holdReason").is_none());
    assert_eq!(snapshot["plans"][2]["holdReason"], "profile_changed");

    h.clock.set(T0 + 5 * MIN);
    h.runtime.tick().await;
    assert_eq!(h.mail.sent().len(), 1);
    assert_eq!(h.mail.sent()[0].2, "Order of sched-1");
    // A plan written before "once" repeats.
    assert!(h.plan(0).enabled && !h.plan(0).once);
}

/// A plan as the delivery engine wrote it, with a run it still had in the air.
fn old_plan(id: &str, schedule: Value, hold: Value, outcome: Value) -> Value {
    json!({
        "id": id, "agentId": "dev-1", "kind": "task", "binding": "bind-1",
        "order": format!("Order of {id}"), "schedule": schedule, "enabled": true,
        "autoManaged": false, "createdAtMs": T0, "updatedAtMs": T0, "nextDueAtMs": T0 + 5 * MIN,
        "lastRunAtMs": T0, "lastOutcome": outcome, "lastSummary": "old", "holdReason": hold,
        "inProgress": { "runId": "run-4", "startedAtMs": T0, "slotDueAtMs": T0, "pauseEpoch": 2 },
        "createdByActor": null
    })
}

async fn create_once(h: &Harness) {
    let body = json!({ "agentId": "dev-1", "order": "Ping", "minutes": 5, "once": true });
    let (status, _, plan) = send(h.router(), "POST", "/", owner(), Some(body)).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(plan["once"], true);
}

fn once_letter() -> [(String, String, String); 1] {
    let slot = T0 + 5 * MIN;
    [(
        "dev-1".to_owned(),
        format!("sched-1-{slot}"),
        "Ping".to_owned(),
    )]
}

#[tokio::test]
async fn a_one_time_schedule_runs_once_and_is_gone() {
    let h = Harness::new("once", T0, dev());
    create_once(&h).await;
    h.clock.set(T0 + 5 * MIN);
    h.runtime.tick().await;
    assert_eq!(h.mail.sent(), once_letter());
    assert_eq!(listed(&h).await["plans"], json!([]));

    let restarted = h.reopen(T0 + 60 * MIN, dev());
    restarted.runtime.tick().await;
    assert!(restarted.mail.sent().is_empty());
}

#[tokio::test]
async fn a_one_time_letter_not_made_is_put_under_the_same_number_after_a_restart() {
    let h = Harness::new("once-refused", T0, dev());
    create_once(&h).await;
    h.mail.refuse();
    h.clock.set(T0 + 5 * MIN);
    h.runtime.tick().await;

    // The mailbox makes no second letter of a number it has, so a repeat is safe.
    let restarted = h.reopen(T0 + 60 * MIN, dev());
    restarted.runtime.tick().await;
    assert_eq!(restarted.mail.sent(), once_letter());
    assert_eq!(listed(&restarted).await["plans"], json!([]));
}

#[tokio::test]
async fn a_one_time_schedule_that_fell_into_a_pause_runs_after_it() {
    let h = Harness::new("once-pause", T0, dev());
    create_once(&h).await;
    h.pause.pause();
    h.clock.set(T0 + 30 * MIN);
    h.runtime.tick().await;
    assert!(h.mail.sent().is_empty());
    h.pause.resume(T0 + 30 * MIN);
    h.runtime.tick().await;
    assert_eq!(h.mail.sent(), once_letter());
}

#[tokio::test]
async fn an_agent_sets_a_reminder_for_itself_or_for_somebody_of_the_crew() {
    let h = Harness::new("tool", T0, dev());
    let crew = json!({ "members": [{ "id": "dev-1", "name": "Uma" }] });
    let set = |input: Value| set_reminder_in(&h.runtime, &crew, &input);
    let said = set(json!({ "agent": "dev-1", "order": "Ping", "minutes": 5, "for": "@uma" }));
    assert_eq!(said, json!({ "done": "The reminder is set." }));
    h.clock.set(T0 + 5 * MIN);
    h.runtime.tick().await;
    assert_eq!(h.mail.sent()[0].2, "Ping");
    let stranger = set(json!({ "agent": "dev-1", "order": "Ping", "minutes": 5, "for": "Ann" }));
    assert_eq!(
        stranger["refused"],
        "there is nobody of that name in the crew"
    );
    assert!(set(json!({ "agent": "dev-1", "order": "Ping" }))["refused"].is_string());
}

#[tokio::test]
async fn an_agent_drops_what_it_set_and_the_rest_by_the_captains_word() {
    let mut staff = dev();
    staff.push(worker("other", "developer", "bind-2"));
    let h = Harness::new("list-drop", T0, staff);
    let crew = json!({ "members": [{ "id": "dev-1", "name": "Uma" }, { "id": "other", "name": "Lev" }] });
    let set = json!({ "agent": "dev-1", "order": "Ping", "minutes": 5, "for": "Lev" });
    assert_eq!(set_reminder_in(&h.runtime, &crew, &set)["done"], "The reminder is set.");
    let ask = |agent: &str, op: &str, id: &str, word: bool| {
        let input = json!({ "agent": agent, "id": id });
        reminders_in(&h.runtime, op, &input, move || word)
    };
    let id = |agent: &str| {
        let listed = ask(agent, "list_reminders", "", false);
        let listed: Value = serde_json::from_str(listed["done"].as_str().unwrap()).unwrap();
        assert_eq!(listed[0]["order"], "Ping");
        listed[0]["id"].as_str().unwrap().to_owned()
    };
    // Set for a colleague: both see it, the one who set it drops it.
    let first = id("dev-1");
    assert_eq!(id("other"), first);
    assert!(ask("other", "drop_reminder", &first, false)["refused"].is_string());
    let dropped = ask("dev-1", "drop_reminder", &first, false);
    assert_eq!(dropped["done"], "The reminder is dropped.");
    assert_eq!(ask("other", "list_reminders", "", false)["done"], "[]");
    h.clock.set(T0 + MIN);
    set_reminder_in(&h.runtime, &crew, &json!({ "agent": "dev-1", "order": "Ping", "minutes": 6, "for": "Lev" }));
    let second = id("other");
    assert_eq!(
        ask("other", "drop_reminder", &second, true)["done"],
        "The reminder is dropped."
    );
}
