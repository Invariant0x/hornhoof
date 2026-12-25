use super::super::visibility;
use super::{Dir, app, context, fake_calls, get_as, send, service};
use axum::http::{HeaderValue, Method, StatusCode};
use serde_json::json;
use std::time::{Duration, Instant};

#[tokio::test]
async fn only_authorized_snapshot_get_wakes_the_bridge_including_204() {
    let _pause = app_platform::work::pause_test_guard().await;
    let dir = Dir::new();
    let shared = service(&dir, fake_calls(json!({})).1);
    shared
        .lock()
        .unwrap()
        .poll(Some(context(2)), Instant::now(), 0, false, vec![]);
    let app = app(shared.clone());
    let rev = shared.lock().unwrap().state.revision;
    let wake = shared.lock().unwrap().watch.wake.clone();
    let owner = || Some(true);
    let mut head = get_as("/", owner());
    *head.method_mut() = Method::HEAD;
    let mut cross = get_as("/", owner());
    cross
        .headers_mut()
        .insert("sec-fetch-site", HeaderValue::from_static("cross-site"));
    assert_eq!(
        send(&app, get_as("/", None)).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(send(&app, cross).await.0, StatusCode::FORBIDDEN);
    assert_eq!(
        send(&app, get_as("/?since=bad", owner())).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(send(&app, head).await.0, StatusCode::OK);
    assert_eq!(
        send(&app, get_as("/character/m1", owner())).await.0,
        StatusCode::OK
    );
    assert!(!shared.lock().unwrap().watch.visible(Instant::now()));

    let query = format!("/?since={rev}");
    assert_eq!(
        send(&app, get_as(&query, Some(false))).await.0,
        StatusCode::NO_CONTENT
    );
    assert!(shared.lock().unwrap().watch.visible(Instant::now()));
    // A poll received before the worker starts sleeping still wakes it.
    tokio::select! {
        biased;
        _ = wake.notified() => {}
        _ = std::future::ready(()) => panic!("wake permit was lost"),
    }
    assert_eq!(send(&app, get_as("/", owner())).await.0, StatusCode::OK);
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
fn nobody_looking_the_clock_waits_and_the_gap_keeps_a_walk_unfinished() {
    let dir = Dir::new();
    let shared = service(&dir, fake_calls(json!({})).1);
    let mut s = shared.lock().unwrap();
    let now = Instant::now();
    s.observe(now, 0, false);
    s.poll(Some(context(1)), now, 0, false, vec![]);
    let decided = vec![app_core::living::Decision {
        who: "m0".into(),
        act: r#"{"steps":[{"go":"helm"}]}"#.into(),
    }];
    s.poll(Some(context(1)), now, 0, false, decided);
    let left = {
        let step = s.state.person("m0").unwrap().step.clone().unwrap();
        step.until - s.state.t
    };
    assert!(left > 0.0);
    let later = now + Duration::from_secs(3600);
    s.observe(later, 0, false);
    let step = s.state.person("m0").unwrap().step.clone().unwrap();
    assert!((step.until - s.state.t - left).abs() < 1e-6);
    assert!(s.state.t >= 3600.0);
}

#[test]
fn stop_and_fast_resume_never_contribute_to_the_recovered_time() {
    let dir = Dir::new();
    let shared = service(&dir, fake_calls(json!({})).1);
    let mut s = shared.lock().unwrap();
    let now = Instant::now();
    let at = |seconds| now + Duration::from_secs(seconds);
    let t = s.state.t;
    let ctx = context(1);
    s.poll(Some(ctx.clone()), now, 0, false, vec![]);
    s.poll(Some(ctx.clone()), at(20), 0, false, vec![]);
    s.poll(None, at(21), 1, true, vec![]);
    s.observe(at(1000), 1, true);
    assert!(s.paused);
    assert_eq!(s.state.t, t);
    s.observe(at(1300), 2, false);
    assert_eq!(s.state.t, t + 20.);
    s.poll(Some(ctx.clone()), at(1301), 4, false, vec![]);
    assert_eq!(s.state.t, t + 20.);
    s.poll(Some(ctx), at(1302), 4, false, vec![]);
    assert_eq!(s.state.t, t + 21.);
}
