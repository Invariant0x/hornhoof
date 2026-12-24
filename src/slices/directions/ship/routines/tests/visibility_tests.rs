use super::super::super::boot;
use super::*;

#[tokio::test]
async fn only_authorized_snapshot_get_wakes_the_bridge_including_204() {
    let _pause = app_platform::work::pause_test_guard().await;
    let dir = Dir::new();
    let shared = running(&dir, 1);
    let app = routes(shared.clone());
    let rev = shared.lock().unwrap().state.revision;
    let wake = shared.lock().unwrap().watch.wake.clone();
    let owner = || Some(access(true, false));
    let mut head = get("/", owner());
    *head.method_mut() = Method::HEAD;
    let mut cross = get("/", owner());
    cross
        .headers_mut()
        .insert("sec-fetch-site", HeaderValue::from_static("cross-site"));
    assert_eq!(send(&app, get("/", None)).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(send(&app, cross).await.0, StatusCode::FORBIDDEN);
    assert_eq!(
        send(&app, get("/?since=bad", owner())).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(send(&app, head).await.0, StatusCode::OK);
    assert_eq!(
        send(&app, get("/character/m1", owner())).await.0,
        StatusCode::OK
    );
    assert!(!shared.lock().unwrap().watch.visible(Instant::now()));

    let query = format!("/?since={rev}");
    assert_eq!(
        send(&app, get(&query, Some(access(false, false)))).await.0,
        StatusCode::NO_CONTENT
    );
    assert!(shared.lock().unwrap().watch.visible(Instant::now()));
    // A poll received before the worker starts sleeping still wakes it.
    tokio::select! {
        biased;
        _ = wake.notified() => {}
        _ = std::future::ready(()) => panic!("wake permit was lost"),
    }
    assert_eq!(send(&app, get("/", owner())).await.0, StatusCode::OK);
    tokio::select! {
        biased;
        _ = wake.notified() => panic!("another viewer started another cycle"),
        _ = std::future::ready(()) => {}
    }
}

#[test]
fn last_reader_extends_one_clock_and_idle_reads_drop_to_three_per_minute() {
    let mut watch = visibility::Watch::default();
    let now = Instant::now();
    let at = |millis| now + Duration::from_millis(millis);
    assert_eq!(watch.sample(now, 0, false), None);
    assert_eq!(watch.delay(now) * 3, Duration::from_secs(60));
    watch.visit(at(1000), 0, false);
    assert_eq!(watch.take_gap(), 1.);
    assert_eq!(watch.delay(at(1000)), Duration::from_millis(500));
    watch.visit(at(1200), 0, false);
    assert_eq!(watch.sample(at(1500), 0, false), Some(0.5));
    watch.visit(at(2700), 0, false);
    // Tab one left. Tab two keeps the same lease even after one lost poll.
    assert!(watch.visible(at(5600)));
    assert!(!watch.visible(at(6700)));
    assert_eq!(watch.sample(at(6700), 0, false), None);
    assert_eq!(watch.delay(at(6700)), visibility::IDLE);
}

#[test]
fn unseen_days_do_not_walk_plan_save_or_replay_the_night() {
    let dir = Dir::new();
    let shared = running(&dir, 31);
    let mut s = shared.lock().unwrap();
    let now = Instant::now();
    let ctx = s.ctx.clone();
    assert!(s.poll(Some(ctx.clone()), now, 0, false).is_empty());
    let before = s.state.clone();
    let saved = s.last_save;
    let elapsed = 30 * 86400;
    for gap in [20, 40, elapsed] {
        assert!(
            s.poll(Some(ctx.clone()), now + Duration::from_secs(gap), 0, false)
                .is_empty()
        );
    }
    assert_eq!(model::to_persisted(&s.state), model::to_persisted(&before));
    assert_eq!(s.last_save, saved);

    let back = now + Duration::from_secs(elapsed);
    s.observe(back, 0, false);
    assert_eq!(s.state.t, before.t + elapsed as f64);
    assert_eq!(s.state.revision, before.revision + 1);
    assert_eq!(s.state.events, before.events);
    assert_eq!(s.state.items, before.items);
    assert_eq!(s.state.rng, before.rng);
    assert!(s.state.next_decay > s.state.t && s.state.next_refill > s.state.t);
    for (person, old) in s.state.people.iter().zip(&before.people) {
        assert_eq!(person.pos, old.pos);
        assert_eq!(person.plan, old.plan);
        assert_eq!(person.needs, old.needs);
        let step = person.step.as_ref().unwrap();
        let previous = old.step.as_ref().unwrap();
        assert!(((step.until - s.state.t) - (previous.until - before.t)).abs() < 1e-8);
    }
    s.observe(back, 0, false);
    assert!(s.poll(Some(ctx), back, 0, false).is_empty());
    assert_eq!(s.state.revision, before.revision + 1);
    assert_eq!(s.state.events, before.events);
}

#[test]
fn stop_and_fast_resume_never_contribute_to_the_recovered_time() {
    let dir = Dir::new();
    let shared = running(&dir, 1);
    let mut s = shared.lock().unwrap();
    let now = Instant::now();
    let at = |seconds| now + Duration::from_secs(seconds);
    let t = s.state.t;
    let ctx = s.ctx.clone();
    s.poll(Some(ctx.clone()), now, 0, false);
    s.poll(Some(ctx.clone()), at(20), 0, false);
    s.poll(None, at(21), 1, true);
    s.observe(at(1000), 1, true);
    assert!(s.paused);
    assert_eq!(s.state.t, t);
    s.observe(at(1300), 2, false);
    assert_eq!(s.state.t, t + 20.);
    s.poll(Some(ctx.clone()), at(1301), 4, false);
    assert_eq!(s.state.t, t + 20.);
    s.poll(Some(ctx), at(1302), 4, false);
    assert_eq!(s.state.t, t + 21.);
}

#[tokio::test]
async fn unseen_or_interrupted_furniture_move_does_not_reach_decor() {
    let _pause = app_platform::work::pause_test_guard().await;
    let dir = Dir::new();
    let (record, commit) = fake_decor(json!({"rooms":[1],"items":[]}));
    let shared = service(&dir, commit);
    let dispatch = |epoch| {
        let to = serde_json::from_value::<Placement>(crew_group(Some("m0"))).unwrap();
        shared.lock().unwrap().state.pending.push(model::Pending {
            id: "i".into(),
            by: "m0".into(),
            code: 2,
            reason: "route".into(),
            from: None,
            to: to.clone(),
            gain: 1.,
        });
        boot::dispatch(
            &shared,
            Effect::Furniture {
                initiative_id: "i".into(),
                by: "m0".into(),
                by_name: "A".into(),
                code: 2,
                from: None,
                to,
            },
            epoch,
        );
        assert!(shared.lock().unwrap().state.pending.is_empty());
    };
    let epoch = app_core::pause::epoch();
    dispatch(epoch);
    shared.lock().unwrap().observe(Instant::now(), epoch, false);
    app_core::pause::set(true);
    dispatch(epoch);
    app_core::pause::set(false);
    dispatch(epoch);
    assert!(
        record.lock().unwrap()["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    dispatch(app_core::pause::epoch());
    assert_eq!(record.lock().unwrap()["items"][0]["code"], 2);
}

#[test]
fn idle_agents_get_character_and_accepted_xp_once_without_starting_a_plan() {
    let dir = Dir::new();
    let (_, commit) = fake_decor(json!({"items":[]}));
    let shared = service(&dir, commit.clone());
    let now = Instant::now();
    let mut s = shared.lock().unwrap();
    let done = super::super::progression_api_tests::accepted_work(s.catalog());
    let mut hired = done.clone();
    hired.board = None;
    s.poll(Some(hired), now, 0, false);
    let id = &s.characters_changed().unwrap()[0].id;
    assert_eq!(id, "a1");
    let traits = s.state.people[0].traits.clone();
    let pos = s.state.people[0].pos;
    let later = now + visibility::IDLE;
    s.poll(Some(done.clone()), later, 1, true);
    assert_eq!(s.state.people[0].progress.xp, 0);
    s.poll(Some(done.clone()), later + visibility::IDLE, 2, false);
    assert_eq!(s.state.people[0].progress.xp, 150);
    assert_eq!(s.state.people[0].pos, pos);
    assert!(s.state.people[0].step.is_none());
    assert!(s.state.events.is_empty() && s.state.pending.is_empty());
    drop(s);
    let restart = service(&dir, commit);
    let mut restored = restart.lock().unwrap();
    let now = Instant::now();
    assert!(!restored.watch.visible(now));
    restored.poll(Some(done.clone()), now, 0, false);
    assert_eq!(restored.state.people[0].traits, traits);
    assert_eq!(restored.state.people[0].progress.xp, 150);
    restored.observe(now, 0, false);
    restored.poll(Some(done), now, 0, false);
    assert_eq!(restored.state.people[0].progress.xp, 150);
    assert!(restored.state.people[0].step.is_some());
}
