// ---- F91: a task on an agent of the computer's own subscription ----

const HEAD: &str = "cdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcd";

/// The folders of the received task on the computer, and what was dropped.
static RECEIVED: std::sync::OnceLock<Fixture> = std::sync::OnceLock::new();
static STEPS: std::sync::Mutex<Vec<&str>> = std::sync::Mutex::new(Vec::new());
static DROPPED: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn received_scene() -> &'static Fixture {
    RECEIVED.get_or_init(Fixture::new)
}

#[tokio::test]
async fn a_task_on_the_computers_own_subscription_takes_its_package_and_hands_the_work_up() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let wired = lane_runtime_line(Line::Says(200, json!({"reply": "done"})));
    let af = afleet(Some(wired.port.clone())).await;
    let (keeper, record) = good_keeper();
    af.server.set_keeper(Arc::new(keeper));
    af.server.set_tasks(received::Tasks {
        ready: |_, _| Ok(()),
        ..Default::default()
    });
    // The copy stands there from before and names what it has; the mail holds what the turn leaves.
    let scene = &received_scene().0;
    for part in ["copy/.git", "mail"] {
        scene.sub_create(part, 0o700).unwrap();
    }
    let have = "ab".repeat(20);
    let copy = scene.lend("copy").unwrap();
    copy.write(".git/ship-head", have.as_bytes(), 0o600)
        .unwrap();
    let mail = scene.lend("mail").unwrap();
    mail.write("bundle", b"work", 0o600).unwrap();
    mail.write("head", HEAD.as_bytes(), 0o600).unwrap();
    mail.write("clean", b"", 0o600).unwrap();
    af.machine.set_tasks(received::Tasks {
        ready: |_, _| panic!("the computer has no board to ask"),
        folder: |_, part| {
            received_scene()
                .0
                .lend(part)
                .map_err(|_| app_platform::operations::OperationError::Internal)
        },
        drop: |task| DROPPED.lock().unwrap().push(task.to_owned()),
        ..Default::default()
    });
    let _rounds = up(&af).await;
    let snapshot = app_platform::documents::CrewSnapshot {
        members: vec![
            json!({"id":"a1","name":"Mira","role":"Scout","kind":"agent",
            "subscriptionId":"sub","machineId":af.id}),
        ],
        subscriptions: vec![json!({"id":"sub","profileId":"main","provider":"Codex",
            "ownerId":"alice","machineId":af.id,"enabled":true})],
        locale: None,
    };
    let crew = CrewSource(Arc::new(move || Some(snapshot.clone())));
    af.server.set_crew(crew.clone());
    let body = json!({"expectedProfile":"main","agentId":"a1","message":"hello","taskId":"t-1"});
    let ask = || {
        let call = FleetCall {
            lane: None,
            files: None,
            user: access(true, false).user,
            judge: None,
            officer: None,
        };
        proxy(
            af.server.clone(),
            af.id.clone(),
            "chat".into(),
            Some(body.clone()),
            Some(crew.clone()),
            call,
        )
    };
    // Without the package the turn does not run.
    let (none, _) = source_giving(Err(copies::CopiesError::NotConnected));
    af.server.set_bundles(none);
    let (status, told) = ask().await.unwrap();
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(told.0, json!({"error": "copies-not-connected"}));
    assert!(wired.told.lock().unwrap().is_empty());

    let (source, asked) = source_giving(Ok(bundle_of(600_000)));
    af.server.set_bundles(source);
    let (status, told) = ask().await.unwrap();
    assert_eq!((status, told.0), (StatusCode::OK, json!({"reply": "done"})));

    let fetch = sent_with(&af, "fetch");
    assert_eq!(fetch[0]["have"], have.as_str());
    assert_eq!(asked.lock().unwrap().asked[0].1, "t-1");
    let ran = wired.told.lock().unwrap()[0].clone();
    assert_eq!(ran["taskId"], "t-1");
    assert_eq!(ran["received"], true);
    assert_ne!(
        ran["agentId"], "a1",
        "the computer's own name for the agent"
    );
    let steps = format!("{:?}", steps_of(&record));
    assert!(steps.contains("Accept") && steps.contains(HEAD), "{steps}");
    assert_eq!(*DROPPED.lock().unwrap(), ["t-1"]);
    assert!(!mail.exists("package"));

    // Work the ship does not take costs no answer: it says so, and the copy stays.
    let refused = Err(copies::CopiesError::Rejected("out-of-order"));
    let (full, _) = keeper_with(Ok(()), refused);
    af.server.set_keeper(Arc::new(full));
    let (status, told) = ask().await.unwrap();
    let hand_in = json!({"outcome": "refused", "reason": "out_of_order"});
    assert_eq!(status, StatusCode::OK);
    assert_eq!(told.0, json!({"reply": "done", "handIn": hand_in}));
    assert_eq!(*DROPPED.lock().unwrap(), ["t-1"]);
    let (keeper, record) = good_keeper();
    af.server.set_keeper(Arc::new(keeper));

    // The computer is put out: what its copy still has goes up, and only then are the copy and the rest gone.
    mail.write("bundle", b"left", 0o600).unwrap();
    mail.write("clean", b"", 0o600).unwrap();
    af.machine.set_tasks(received::Tasks {
        held: || Ok(vec!["t-1".into()]),
        stop: |captain| {
            if !captain {
                STEPS.lock().unwrap().push("stop");
            }
        },
        leave: |_| {
            STEPS.lock().unwrap().push("leave");
            true
        },
        folder: |_, part| {
            received_scene()
                .0
                .lend(part)
                .map_err(|_| app_platform::operations::OperationError::Internal)
        },
        drop: |task| DROPPED.lock().unwrap().push(task.to_owned()),
        captain: || false,
        clear: |_| true,
        ..Default::default()
    });
    let id = af.id.clone();
    af.server.update(|book| book.fleet.revoke(&id)).unwrap();
    for _ in 0..200 {
        if matches!(af.machine.client(), Ok(None)) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert!(
        matches!(af.machine.client(), Ok(None)),
        "{:?}",
        steps_of(&record)
    );
    assert_eq!(*DROPPED.lock().unwrap(), ["t-1", "t-1"]);
    assert_eq!(STEPS.lock().unwrap()[..2], ["stop", "leave"]);
    assert_eq!(sent_with(&af, "farewell")[0]["done"], HEAD);
}

/// F101: a computer the ship put out empties what the ship put there, and on the ship's signed word alone: a
/// lost link gives no answer at all, and no other refusal does it. One with a captain of its own stays whole.
#[tokio::test]
async fn only_the_ships_word_that_the_computer_is_put_out_empties_it() {
    static CLEARED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let cleared = || CLEARED.load(std::sync::atomic::Ordering::SeqCst);
    let wired = lane_runtime_line(Line::Says(200, json!({"reply": "done"})));
    let af = afleet(Some(wired.port.clone())).await;
    let own = |captain: fn() -> bool| {
        af.machine.set_tasks(received::Tasks {
            captain,
            held: || Ok(Vec::new()),
            clear: |copies| {
                assert!(copies, "no work was left");
                CLEARED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                DONE.load(std::sync::atomic::Ordering::SeqCst)
            },
            ..Default::default()
        });
    };
    own(|| false);
    let client = af.machine.client().unwrap().unwrap();
    let told = |status, data| Receipt {
        to: String::new(),
        nonce: String::new(),
        status,
        data,
    };
    for other in [
        told(200, json!({"orders": []})),
        told(403, json!({"error": "denied"})),
        told(429, json!({"error": "limit"})),
        told(500, json!({"error": "storage"})),
    ] {
        af.machine.ended_by_server(&client, &other).await;
    }
    assert_eq!(cleared(), 0);
    let revoked = told(403, json!({"error": "revoked"}));
    let joined = || matches!(af.machine.client(), Ok(Some(_)));
    let _ = up(&af).await;
    af.machine.ended_by_server(&client, &revoked).await;
    assert_eq!(cleared(), 1);
    assert!(joined(), "not all is gone: it is asked again");
    DONE.store(true, std::sync::atomic::Ordering::SeqCst);
    af.machine.ended_by_server(&client, &revoked).await;
    assert_eq!(cleared(), 2);
    assert!(!joined());
    own(|| true);
    af.machine.ended_by_server(&client, &revoked).await;
    assert_eq!(cleared(), 2);
}

/// F101: work that cannot be sent keeps its copy, never the ship's sign-ins; a computer with a captain of its own
/// lets go of the ship all the same, the copy stays on its disk.
#[tokio::test]
async fn work_that_stays_keeps_no_sign_in_and_binds_no_captain() {
    static KEPT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let kept = || KEPT.load(std::sync::atomic::Ordering::SeqCst);
    let wired = lane_runtime_line(Line::Says(200, json!({"reply": "done"})));
    let af = afleet(Some(wired.port.clone())).await;
    let own = |captain: fn() -> bool| {
        af.machine.set_tasks(received::Tasks {
            captain,
            held: || Ok(vec!["t-1".into()]),
            leave: |_| false,
            drop: |_| panic!("the copy holds unsent work"),
            clear: |copies| {
                assert!(!copies, "a copy with unsent work stays");
                KEPT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                true
            },
            ..Default::default()
        });
    };
    let _ = up(&af).await;
    let client = af.machine.client().unwrap().unwrap();
    let revoked = Receipt {
        to: String::new(),
        nonce: String::new(),
        status: 403,
        data: json!({"error": "revoked"}),
    };
    own(|| false);
    af.machine.ended_by_server(&client, &revoked).await;
    assert_eq!(kept(), 1);
    assert!(matches!(af.machine.client(), Ok(Some(_))), "asked again");
    own(|| true);
    af.machine.ended_by_server(&client, &revoked).await;
    assert_eq!(kept(), 1);
    assert!(matches!(af.machine.client(), Ok(None)));
}
