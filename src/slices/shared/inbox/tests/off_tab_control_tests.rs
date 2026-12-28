//! F72 delivery controls: ownerAction cooldown, profile shift, pause/lease, isolation, DispatchRunner.

use super::*;

#[tokio::test]
async fn off_tab_owner_action_keeps_open_preserves_waiting_and_cools_down() {
    for (kind, code) in [
        (Some("trust"), "owner_action_trust"),
        (Some("login"), "owner_action_login"),
        (Some("terms"), "owner_action_terms"),
        (Some("other"), "owner_action_required"),
        (None, "owner_action_required"),
    ] {
        let mut fx = TestFixture::new("owner-action");
        let l1 = fx.send_plain("mira", "oa-1", "Ping", binding_a()).await;
        let k = kind.map(str::to_owned);
        let fail_oa = Arc::new(AtomicBool::new(true));
        let foa = fail_oa.clone();
        let runner = MockRunner::new(&[("mira", binding_a())], move |_, _| {
            let (k, foa) = (k.clone(), foa.clone());
            Box::pin(async move {
                if foa.load(Ordering::SeqCst) {
                    Err(DeliveryError::OwnerAction(k))
                } else {
                    Ok("ok".into())
                }
            })
        });
        run_tick(&fx, runner.clone()).await;
        let page = fx.page("mira", "").await;
        assert_eq!(page["status"], "open");
        assert_eq!(page["waitingReasonCode"], code);
        assert!(fx.letter("mira", &l1).await["error"].is_null());
        run_tick(&fx, runner.clone()).await;
        assert_eq!(runner.count(), 1);
        fx.advance(60_000);
        let (st, c) = fx.claim("mira", binding_a(), "tab").await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(fx.page("mira", "").await["waitingReasonCode"], code);
        let done = json!({ "claimId": c["batch"]["claimId"], "responseText": "done", "binding": binding_a() });
        assert_eq!(
            fx.call(
                Method::POST,
                "/mira/complete",
                Some(owner_access()),
                Some(done)
            )
            .await
            .0,
            StatusCode::OK
        );
        assert!(fx.page("mira", "").await.get("waitingReasonCode").is_none());
        fail_oa.store(false, Ordering::SeqCst);
        fx.send_plain("mira", "oa-2", "Retry", binding_a()).await;
        // The minute of the agent is kept in memory only.
        fx.restart();
        run_tick(&fx, runner.clone()).await;
        assert_eq!(runner.count(), 2);
    }
}

#[tokio::test]
async fn off_tab_refuses_profile_shift_before_the_run() {
    let fx = TestFixture::new("shift");
    let l1 = fx.send_plain("mira", "r1", "Hello", binding_a()).await;
    let wrong = MockRunner::new(&[("mira", binding_b())], |_, _| {
        Box::pin(async { Ok("no".into()) })
    });
    run_tick(&fx, wrong.clone()).await;
    assert_eq!(wrong.count(), 0);
    let st = fx.letter("mira", &l1).await;
    assert_eq!(st["deliveryState"], "pending");
    assert_eq!(st["agentReceipt"], false);
}

#[tokio::test]
async fn off_tab_respects_pause_parks_reply_and_shares_lease() {
    let fx = TestFixture::new("pause-lease");
    let l1 = fx.send_plain("mira", "r1", "Hold", binding_a()).await;
    fx.pause_epoch.store(1, Ordering::SeqCst);
    let (started, release) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let (s, r) = (started.clone(), release.clone());
    let runner = MockRunner::new(&[("mira", binding_a())], move |_, _| {
        let (s, r) = (s.clone(), r.clone());
        Box::pin(async move {
            s.notify_one();
            r.notified().await;
            Ok("Parked reply".into())
        })
    });
    run_tick(&fx, runner.clone()).await;
    assert_eq!(runner.count(), 0);
    fx.pause_epoch.store(2, Ordering::SeqCst);
    let handles = off_tab_worker::tick_once(&fx.state, runner.clone()).await;
    started.notified().await;
    assert_eq!(
        fx.claim("mira", binding_a(), "tab-1").await.1["code"],
        "busy"
    );
    fx.pause_epoch.store(3, Ordering::SeqCst);
    release.notify_one();
    for h in handles {
        h.await.unwrap();
    }
    assert_eq!(fx.page("mira", "").await["status"], "busy");
    fx.pause_epoch.store(4, Ordering::SeqCst);
    run_tick(&fx, runner.clone()).await;
    assert_eq!(runner.count(), 1);
    assert_eq!(fx.letter("mira", &l1).await["responseText"], "Parked reply");
    let l2 = fx.send_plain("mira", "r2", "Tab owns", binding_a()).await;
    assert_eq!(
        fx.claim("mira", binding_a(), "tab-2").await.0,
        StatusCode::OK
    );
    run_tick(&fx, runner.clone()).await;
    assert_eq!(runner.count(), 1);
    assert_eq!(fx.letter("mira", &l2).await["deliveryState"], "claimed");
}

/// "Stop everything" and "Continue": a turn whose client recorded the interrupt goes again by itself, as the
/// second attempt; with no such record nothing proves that it stopped.
#[tokio::test]
async fn a_turn_cut_by_a_pause_goes_again_only_with_its_clients_record() {
    for (tag, outcome, turns, state) in [
        ("pause-recorded", "interrupted", 2, "completed"),
        ("pause-unrecorded", "unknown", 1, "abandoned"),
    ] {
        let mut fx = TestFixture::new(tag);
        fx.state.outcomes = Arc::new(move |_, _| Some(json!({ "outcome": outcome })));
        let letter = fx.send_plain("mira", "cut-1", "Ping", binding_a()).await;
        let (started, release) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
        let (s, r) = (started.clone(), release.clone());
        let runner = MockRunner::new(&[("mira", binding_a())], move |_, _| {
            let (s, r) = (s.clone(), r.clone());
            Box::pin(async move {
                s.notify_one();
                r.notified().await;
                Err(DeliveryError::Interrupted)
            })
        });
        let handles = off_tab_worker::tick_once(&fx.state, runner.clone()).await;
        started.notified().await;
        fx.pause_epoch.store(1, Ordering::SeqCst);
        release.notify_one();
        for h in handles {
            h.await.unwrap();
        }
        fx.pause_epoch.store(2, Ordering::SeqCst);
        let again = answering_runner(binding_a());
        run_tick(&fx, again).await;
        assert_eq!(runner.count(), 1, "{outcome}");
        let found = fx.letter("mira", &letter).await;
        assert_eq!(found["deliveryState"], state, "{found}");
        let doc = fx.state.load_doc("mira").await.unwrap();
        let attempts: Vec<_> = doc.records.values().map(|r| r.attempts().len()).collect();
        assert_eq!(attempts, [turns], "{outcome}");
    }
}

#[tokio::test]
async fn a_box_with_nothing_due_is_not_read_again_until_something_changes() {
    let fx = TestFixture::new("not-due");
    let runner = MockRunner::new(&[("mira", binding_a())], |_, _| {
        Box::pin(async { Err(DeliveryError::Status(StatusCode::TOO_MANY_REQUESTS)) })
    });
    let due = |fx: &TestFixture, epoch| {
        let stamp = (epoch, 0, parse_binding(&binding_a()));
        !fx.state.off_tab.too_early("mira", fx.state.now(), &stamp)
    };
    fx.send_plain("mira", "due-1", "Ping", binding_a()).await;
    run_tick(&fx, runner.clone()).await;
    fx.state.off_tab.forget_cooldown("mira");
    run_tick(&fx, runner.clone()).await;
    assert!(!due(&fx, 0));
    assert!(due(&fx, 2), "a pause that ended");
    fx.send_plain("mira", "due-2", "Again", binding_a()).await;
    assert!(due(&fx, 0), "a new letter");
}

#[tokio::test]
async fn a_long_talk_tells_a_model_only_its_latest_turns() {
    let fx = TestFixture::new("long-talk");
    let runner = MockRunner::new(&[("mira", binding_a())], |_, _| {
        Box::pin(async { Ok("ok".into()) })
    });
    for n in 0..12 {
        fx.send_plain("mira", &format!("long-{n}"), "Ping", binding_a())
            .await;
        run_tick(&fx, runner.clone()).await;
    }
    assert_eq!(runner.rec().last().unwrap().1.len(), MAX_MODEL_HISTORY);
}

#[tokio::test]
async fn off_tab_isolates_recipients_without_auto_retry() {
    // Giving a letter up reads the catalog.
    super::super::super::ensure_catalog();
    let fx = TestFixture::new("isolate");
    let bad = fx
        .send_plain("first-officer", "f1", "Fail me", binding_a())
        .await;
    let ok = fx.send_plain("nav", "n1", "Run me", binding_a()).await;
    let runner = MockRunner::new(
        &[("first-officer", binding_a()), ("nav", binding_a())],
        |a, _| {
            Box::pin(async move {
                if a == "first-officer" {
                    Err(DeliveryError::Status(StatusCode::GATEWAY_TIMEOUT))
                } else {
                    Ok(format!("ok-{a}"))
                }
            })
        },
    );
    run_tick(&fx, runner.clone()).await;
    run_tick(&fx, runner.clone()).await;
    assert_eq!(runner.count(), 2);
    assert_eq!(
        fx.letter("first-officer", &bad).await["deliveryState"],
        "abandoned"
    );
    assert_eq!(fx.letter("nav", &ok).await["responseText"], "ok-nav");
}

#[tokio::test]
async fn dispatch_runner_matches_bindings_and_rejects_missing_crew_without_router_call() {
    let rid = "b".repeat(64);
    let b = |s: &str, p: &str, m: Option<&str>| Binding {
        subscription_id: s.into(),
        profile_id: Some(p.into()),
        machine_id: m.map(str::to_owned),
    };
    let lb = binding_from_agent(&AgentBinding {
        binding: "a".repeat(64),
        subscription_id: "sub-l".into(),
        profile_id: "p-l".into(),
        machine_id: None,
    });
    let rb = binding_from_agent(&AgentBinding {
        binding: "c".repeat(64),
        subscription_id: "sub-r".into(),
        profile_id: "p-r".into(),
        machine_id: Some(rid.clone()),
    });
    assert_eq!(
        (&lb, &rb),
        (&b("sub-l", "p-l", None), &b("sub-r", "p-r", Some(&rid)))
    );
    for (g, tgt, want) in [
        (b("sub-l", "p-l", Some("local")), &lb, true),
        (b("sub-l", "p-l", None), &lb, true),
        (b("sub-l", "other", Some("local")), &lb, false),
        (b("sub-r", "p-r", Some(&rid)), &lb, false),
        (b("sub-r", "p-r", Some(&rid)), &rb, true),
        (b("sub-l", "p-l", Some("local")), &rb, false),
    ] {
        assert_eq!(bindings_match(&g, tgt), want);
    }
    let tmp = TempDir::new("dispatch-runner");
    let hits = Arc::new(AtomicUsize::new(0));
    let h = hits.clone();
    let app = Router::new().fallback(move || {
        let h = h.clone();
        async move {
            h.fetch_add(1, Ordering::SeqCst);
            StatusCode::OK
        }
    });
    super::super::super::ensure_catalog();
    let d = Dispatch::for_test(app, Store::new(tmp.0.clone(), 1024 * 1024));
    assert_eq!(
        DispatchRunner::new(d)
            .deliver(
                "ghost",
                &lb,
                "Hi",
                &[],
                "r1",
                "",
                app_platform::work::Line::Talk
            )
            .await
            .unwrap_err(),
        DeliveryError::Status(StatusCode::CONFLICT)
    );
    assert_eq!(hits.load(Ordering::SeqCst), 0);
}

/// F45: a turn refused at a limit reached no model: the letter waits and goes out by itself.
#[tokio::test]
async fn off_tab_limit_refusal_keeps_the_letter_waiting_and_delivers_it_later() {
    let mut fx = TestFixture::new("limit");
    let letter = fx.send_plain("mira", "limit-1", "Ping", binding_a()).await;
    let limited = Arc::new(AtomicBool::new(true));
    let now = limited.clone();
    let runner = MockRunner::new(&[("mira", binding_a())], move |_, _| {
        let limited = now.load(Ordering::SeqCst);
        Box::pin(async move {
            if limited {
                Err(DeliveryError::Status(StatusCode::TOO_MANY_REQUESTS))
            } else {
                Ok("ok".into())
            }
        })
    });
    run_tick(&fx, runner.clone()).await;
    let held = fx.letter("mira", &letter).await;
    assert_eq!(held["deliveryState"], "pending", "{held}");
    // Within the cooldown it is not asked again.
    run_tick(&fx, runner.clone()).await;
    assert_eq!(runner.count(), 1);

    limited.store(false, Ordering::SeqCst);
    // The minute passes: for the letter by the clock, for the agent with its memory.
    fx.advance(60_000);
    fx.restart();
    run_tick(&fx, runner.clone()).await;
    assert_eq!(runner.count(), 2);
    let done = fx.letter("mira", &letter).await;
    assert_eq!(done["deliveryState"], "completed", "{done}");
}

/// A line at another turn, or no room for one more: both answer busy, and neither asks the model.
#[tokio::test]
async fn a_busy_line_that_frees_gives_the_letter_within_seconds() {
    let fx = TestFixture::new("busy-line");
    let letter = fx.send_plain("mira", "busy-1", "Hello", binding_a()).await;
    let refusals = Arc::new(AtomicUsize::new(2));
    let left = refusals.clone();
    let runner = MockRunner::new(&[("mira", binding_a())], move |_, _| {
        let busy = left
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            .is_ok();
        Box::pin(async move {
            if busy {
                Err(DeliveryError::Busy)
            } else {
                Ok("ok".into())
            }
        })
    });
    run_tick(&fx, runner.clone()).await;
    run_tick(&fx, runner.clone()).await;
    assert_eq!(runner.count(), 1, "not asked again at once");
    for _ in 0..2 {
        fx.advance(5_000);
        run_tick(&fx, runner.clone()).await;
    }
    assert_eq!(runner.count(), 3);
    let done = fx.letter("mira", &letter).await;
    assert_eq!(done["deliveryState"], "completed", "{done}");
}

/// A letter written while the first waits for a busy line waits with it: they go together, in their order.
#[tokio::test]
async fn a_letter_after_one_told_busy_does_not_overtake_it() {
    let fx = TestFixture::new("busy-order");
    fx.send_plain("mira", "busy-1", "First", binding_a()).await;
    let refused = AtomicUsize::new(0);
    let runner = MockRunner::new(&[("mira", binding_a())], move |_, _| {
        let busy = refused.fetch_add(1, Ordering::SeqCst) == 0;
        Box::pin(async move {
            if busy {
                Err(DeliveryError::Busy)
            } else {
                Ok("ok".into())
            }
        })
    });
    run_tick(&fx, runner.clone()).await;
    fx.advance(1_000);
    fx.send_plain("mira", "busy-2", "Second", binding_a()).await;
    run_tick(&fx, runner.clone()).await;
    assert_eq!(runner.count(), 1, "the second went alone");
    fx.advance(4_000);
    run_tick(&fx, runner.clone()).await;
    assert_eq!(runner.count(), 2);
    assert!(runner.request(1).starts_with("batch-"));
}

/// Mira at home on `main`, or moved by the crew to `spare` with her permissions still bound to `main`.
fn set_seat(fx: &mut TestFixture, moved: bool) {
    let mut member = json!({"id":"mira","kind":"agent","subscriptionId":"main"});
    if moved {
        member["subscriptionId"] = json!("spare");
        member["boundSubscriptionId"] = json!("main");
    }
    let subscriptions = vec![
        json!({"id":"main","profileId":"p-main"}),
        json!({"id":"spare","profileId":"p-spare"}),
    ];
    fx.set_crew(vec![member], subscriptions);
}

/// F45: the queue is kept under the home binding (what the platform answers for the agent on
/// either side of the move), so neither the move to the reserve nor the return splits it.
#[tokio::test]
async fn letters_hold_on_the_reserve_and_after_the_return() {
    let mut fx = TestFixture::new("reserve");
    let home = json!({"subscriptionId":"main","profileId":"p-main"});
    let reserve = json!({"subscriptionId":"spare","profileId":"p-spare"});
    let runner = MockRunner::new(&[("mira", home.clone())], |_, _| {
        Box::pin(async { Ok("done".to_owned()) })
    });

    // Queued at home; then the agent is moved and a sender of the server names the reserve.
    set_seat(&mut fx, false);
    let before = fx.send_plain("mira", "r1", "At home", home.clone()).await;
    set_seat(&mut fx, true);
    let after = fx.send_plain("mira", "r2", "Moved", reserve).await;
    run_tick(&fx, runner.clone()).await;
    for id in [&before, &after] {
        assert_eq!(
            fx.letter("mira", id).await["binding"]["subscriptionId"],
            "main"
        );
        assert_eq!(fx.letter("mira", id).await["deliveryState"], "completed");
    }

    // Queued on the reserve, delivered after the return.
    let queued = fx.send_plain("mira", "r3", "Before the return", home).await;
    set_seat(&mut fx, false);
    run_tick(&fx, runner).await;
    assert_eq!(
        fx.letter("mira", &queued).await["deliveryState"],
        "completed"
    );
}

/// F96: a computer of an earlier version refuses the turn (409): the letter waits, and goes once after the update.
#[tokio::test]
async fn off_tab_a_computer_that_needs_the_update_keeps_the_letter_and_takes_it_once_after() {
    let mut fx = TestFixture::new("outdated");
    let letter = fx
        .send_plain("mira", "outdated-1", "Ping", binding_a())
        .await;
    let old = Arc::new(AtomicBool::new(true));
    let now = old.clone();
    let runner = MockRunner::new(&[("mira", binding_a())], move |_, _| {
        let old = now.load(Ordering::SeqCst);
        Box::pin(async move {
            if old {
                Err(DeliveryError::Status(StatusCode::CONFLICT))
            } else {
                Ok("ok".into())
            }
        })
    });
    run_tick(&fx, runner.clone()).await;
    let held = fx.letter("mira", &letter).await;
    assert_eq!(held["deliveryState"], "pending", "{held}");
    old.store(false, Ordering::SeqCst);
    fx.advance(60_000);
    fx.restart();
    run_tick(&fx, runner.clone()).await;
    run_tick(&fx, runner.clone()).await;
    assert_eq!(runner.count(), 2);
    let done = fx.letter("mira", &letter).await;
    assert_eq!(done["deliveryState"], "completed", "{done}");
}

#[tokio::test]
async fn a_page_held_after_a_count_is_answered_when_a_box_is_written() {
    let fx = TestFixture::new("held-page");
    let seen = fx.page("mira", "").await["revision"].as_u64().unwrap();
    let after = format!("?after={seen}");
    let held = fx.page("mira", &after);
    tokio::pin!(held);
    let moment = std::time::Duration::from_millis(100);
    assert!(tokio::time::timeout(moment, &mut held).await.is_err());
    fx.send_plain("first-officer", "r1", "Hello", binding_a())
        .await;
    let soon = std::time::Duration::from_secs(5);
    let page = tokio::time::timeout(soon, held).await.unwrap();
    assert!(page["revision"].as_u64().unwrap() > seen);
}
