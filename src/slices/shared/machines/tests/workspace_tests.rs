// ---- F69 step 4C.5b: a call that carries a task: the package comes down, the copy is made, the chat runs, what was made goes up, then the reply ----

const HEAD: &str = "cdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcd";

/// What a session made, as the operation that makes the bundle says it: the bundle and the head commit of the task's branch in it.
fn made(pack: &[u8], commit: &str) -> Option<machine::Made> {
    Some(machine::Made {
        bundle: pack.to_vec(),
        commit: commit.to_owned(),
    })
}
/// The copies a machine made: the session, the task and the bundle of each.
type MadeCopies = Arc<Mutex<Vec<(String, String, Vec<u8>)>>>;
/// The copies of a machine: what it was asked is written in the log, what it made is `made`, and what it gives back is set.
struct FakeWorkspace {
    log: Arc<Mutex<Vec<String>>>,
    made: MadeCopies,
    ready: bool,
    make: std::result::Result<(), machine::WorkspaceError>,
    bundle: std::result::Result<Option<machine::Made>, machine::WorkspaceError>,
}
impl machine::Workspace for FakeWorkspace {
    fn ready(&self) -> bool {
        self.log.lock().unwrap().push("ready".into());
        self.ready
    }
    fn make(
        &self,
        session: &str,
        task: &str,
        bundle: Vec<u8>,
    ) -> std::result::Result<(), machine::WorkspaceError> {
        self.log.lock().unwrap().push("make".into());
        self.made
            .lock()
            .unwrap()
            .push((session.to_owned(), task.to_owned(), bundle));
        self.make
    }
    fn bundle(
        &self,
        session: &str,
    ) -> std::result::Result<Option<machine::Made>, machine::WorkspaceError> {
        self.log.lock().unwrap().push(format!("bundle:{session}"));
        self.bundle.clone()
    }
}
struct Copies {
    made: MadeCopies,
}
fn workspace_giving(
    ready: bool,
    make: std::result::Result<(), machine::WorkspaceError>,
    bundle: std::result::Result<Option<machine::Made>, machine::WorkspaceError>,
    log: &Arc<Mutex<Vec<String>>>,
) -> (FakeWorkspace, Copies) {
    let made = Arc::new(Mutex::new(Vec::new()));
    (
        FakeWorkspace {
            log: log.clone(),
            made: made.clone(),
            ready,
            make,
            bundle,
        },
        Copies { made },
    )
}
fn log_without_session(log: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
    log.lock()
        .unwrap()
        .iter()
        .map(|line| line.split(':').next().unwrap().to_owned())
        .collect()
}
/// A server that has the bundle of the task and a keeper that takes what comes up; a machine with a copy of its own. The log is shared with the line.
struct Task {
    af: Afleet,
    log: Arc<Mutex<Vec<String>>>,
    copies: Copies,
    asked: Seen,
    record: Record,
    wired: Wired,
}
async fn task_fleet(
    status: u16,
    server_bytes: std::result::Result<Vec<u8>, copies::CopiesError>,
    keeper: FakeKeeper,
    record: Record,
    workspace: impl FnOnce(&Arc<Mutex<Vec<String>>>) -> (FakeWorkspace, Copies),
) -> Task {
    let log = Arc::new(Mutex::new(Vec::new()));
    let wired = lane_runtime_line(Line::Notes {
        log: log.clone(),
        status,
    });
    let af = afleet(Some(wired.port.clone())).await;
    let (source, asked) = source_giving(server_bytes);
    af.server.set_bundles(source);
    af.server.set_keeper(Arc::new(keeper));
    let (fake, copies) = workspace(&log);
    af.machine.set_workspace(Arc::new(fake));
    Task {
        af,
        log,
        copies,
        asked,
        record,
        wired,
    }
}
fn ops_of(task: &Task) -> Vec<String> {
    sent_ops(&task.af)
}

#[tokio::test]
async fn a_call_with_a_task_comes_down_whole_is_made_into_a_copy_runs_and_goes_up_as_a_package_before_the_reply()
 {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let down = bundle_of(600_000);
    let made_by_agent = bundle_of(300_000);
    let (keeper, record) = good_keeper();
    let log_for_workspace = made(&made_by_agent, HEAD);
    let task = task_fleet(200, Ok(down.clone()), keeper, record, |log| {
        workspace_giving(true, Ok(()), Ok(log_for_workspace.clone()), log)
    })
    .await;
    let _rounds = up(&task.af).await;
    let (status, told) = chat_through(&task.af, chat_for_task("t-1", None)).await;
    assert_eq!((status, told), (StatusCode::OK, json!({"reply": "done"})));
    // The copy was made from exactly what the server sent, for the session of the call; the chat ran after it, the hand-in after the chat.
    let fetch = sent_with(&task.af, "fetch");
    let session = fetch[0]["session"].as_str().unwrap().to_owned();
    assert_eq!(fetch.len(), 3, "{:?}", ops_of(&task));
    assert_eq!(
        task.copies.made.lock().unwrap().clone(),
        [(session.clone(), "t-1".to_owned(), down)]
    );
    assert_eq!(
        *task.log.lock().unwrap(),
        [
            "ready".to_owned(),
            "make".into(),
            "chat".into(),
            format!("bundle:{session}")
        ]
    );
    // The body of the chat has the runtime with the session inside it (providers reads it nowhere else), the task in its root, and never a path or a
    // folder.
    let body = task.wired.told.lock().unwrap()[0].clone();
    assert_eq!(body["runtime"]["session"], session);
    assert!(body.get("session").is_none(), "{body}");
    assert_eq!(body["taskId"], "t-1");
    let mut without = body.clone();
    without.as_object_mut().unwrap().remove("runtime");
    assert_eq!(without, chat_for_task("t-1", None));
    // What the agent made went up in order, was kept and accepted for the agent at the commit its bundle names; then the reply, last of all.
    let steps = steps_of(&task.record);
    let slot = package::slot_id(&session);
    assert_eq!(
        steps.first(),
        Some(&Step::Open(
            app_platform::documents::crew_principal("machines", "Machines").id,
            "t-1".into(),
            slot.clone()
        ))
    );
    assert_eq!(*task.record.bytes.lock().unwrap(), made_by_agent);
    assert_eq!(
        steps[steps.len() - 2..],
        [
            Step::Keep("t-1".into(), slot.clone()),
            Step::Accept("t-1".into(), slot, "a1".into(), HEAD.into())
        ]
    );
    let mut ops = ops_of(&task);
    // The rounds of the machine go on after the answer, so only the commands of the work are kept: the reply last means that the machine
    // sends nothing more of this call after it.
    ops.retain(|op| op != "hello" && op != "poll");
    assert_eq!(
        ops.iter().filter(|op| *op == "package").count(),
        5,
        "{ops:?}"
    );
    assert_eq!(ops.last().map(String::as_str), Some("reply"), "{ops:?}");
    assert!(ops.iter().rposition(|op| op == "package") < ops.iter().rposition(|op| op == "reply"));
    assert_eq!(sent_with(&task.af, "reply")[0]["status"], "ok");
    // The server was asked for the bundle once, for this task and agent.
    assert_eq!(task.asked.lock().unwrap().asked.len(), 1);
    assert_eq!(held(&task.af.server), (0, 0, 0));
}

#[tokio::test]
async fn nothing_made_is_nothing_handed_in_and_a_commit_that_is_not_one_is_refused() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    for (made, outcome) in [
        (Ok(None), (200, None)),
        (Ok(made(b"", HEAD)), (200, None)),
        (
            Ok(made(b"pack", "not-a-commit")),
            (502, Some("bad-package")),
        ),
        (
            Ok(made(b"pack", &HEAD.to_uppercase())),
            (502, Some("bad-package")),
        ),
        (Ok(made(b"pack", &HEAD[..39])), (502, Some("bad-package"))),
        (Ok(made(b"pack", "")), (502, Some("bad-package"))),
    ] {
        let (keeper, record) = good_keeper();
        let task = task_fleet(200, Ok(bundle_of(10)), keeper, record, |log| {
            workspace_giving(true, Ok(()), made.clone(), log)
        })
        .await;
        let _rounds = up(&task.af).await;
        let (status, told) = chat_through(&task.af, chat_for_task("t-1", None)).await;
        assert_eq!((status.as_u16(), word(&told)), outcome, "{told}");
        assert!(
            steps_of(&task.record).is_empty(),
            "{:?}",
            steps_of(&task.record)
        );
        assert!(!ops_of(&task).iter().any(|op| op == "package"));
    }
}

#[tokio::test]
async fn a_call_that_cannot_get_its_package_or_make_its_copy_is_refused_before_the_chat_runs() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    // The server cannot give the package: its word goes to the caller, no copy is made, no chat runs.
    let (keeper, record) = good_keeper();
    let task = task_fleet(
        200,
        Err(copies::CopiesError::NotConnected),
        keeper,
        record,
        |log| workspace_giving(true, Ok(()), Ok(None), log),
    )
    .await;
    let _rounds = up(&task.af).await;
    let (status, told) = chat_through(&task.af, chat_for_task("t-1", None)).await;
    assert_eq!(
        (status.as_u16(), word(&told)),
        (503, Some("copies-not-connected")),
        "{told}"
    );
    assert_eq!(log_without_session(&task.log), ["ready"]);
    assert!(task.wired.told.lock().unwrap().is_empty());
    drop(_rounds);
    // The copy cannot be made: the chat does not run, nothing is handed in.
    let (keeper, record) = good_keeper();
    let task = task_fleet(200, Ok(bundle_of(10)), keeper, record, |log| {
        let make = Err(machine::WorkspaceError::NotReady);
        workspace_giving(true, make, Ok(None), log)
    })
    .await;
    let _rounds = up(&task.af).await;
    let (status, told) = chat_through(&task.af, chat_for_task("t-1", None)).await;
    assert_eq!(
        (status.as_u16(), word(&told)),
        (503, Some("workspace-not-ready")),
        "{told}"
    );
    assert_eq!(log_without_session(&task.log), ["ready", "make"]);
    assert!(task.wired.told.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_chat_that_failed_hands_in_nothing_and_a_hand_in_that_is_refused_fails_the_call_with_the_word_of_task_copies()
 {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let made = made(b"pack", HEAD);
    let (keeper, record) = good_keeper();
    let task = task_fleet(409, Ok(bundle_of(10)), keeper, record, |log| {
        workspace_giving(true, Ok(()), Ok(made.clone()), log)
    })
    .await;
    let _rounds = up(&task.af).await;
    let (status, told) = chat_through(&task.af, chat_for_task("t-1", None)).await;
    assert_eq!(
        (status.as_u16(), word(&told)),
        (409, Some("line-failed")),
        "{told}"
    );
    assert_eq!(
        log_without_session(&task.log),
        ["ready", "make", "chat"],
        "the copy is not asked for"
    );
    assert!(steps_of(&task.record).is_empty());
    drop(_rounds);
    // The chat is fine, task-copies refuses to take the work: the caller is told, with its word.
    let (keeper, record) = keeper_with(
        Ok(()),
        Ok(()),
        Err(copies::CopiesError::Rejected("no_room")),
    );
    let task = task_fleet(200, Ok(bundle_of(10)), keeper, record, |log| {
        workspace_giving(true, Ok(()), Ok(made.clone()), log)
    })
    .await;
    let _rounds = up(&task.af).await;
    let (status, told) = chat_through(&task.af, chat_for_task("t-1", None)).await;
    assert_eq!(
        (status.as_u16(), word(&told)),
        (409, Some("no_room")),
        "{told}"
    );
    assert_eq!(sent_with(&task.af, "reply")[0]["status"], "refused");
}

#[tokio::test]
async fn a_call_the_server_has_dropped_hands_in_nothing_and_asks_task_copies_for_nothing_more() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let (started, release) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let log = Arc::new(Mutex::new(Vec::new()));
    let wired = lane_runtime_line(Line::Waits {
        started: started.clone(),
        release: release.clone(),
    });
    let af = afleet(Some(wired.port.clone())).await;
    let (source, _) = source_giving(Ok(bundle_of(10)));
    af.server.set_bundles(source);
    let (keeper, record) = good_keeper();
    af.server.set_keeper(Arc::new(keeper));
    let (fake, copies) = workspace_giving(true, Ok(()), Ok(made(b"pack", HEAD)), &log);
    af.machine.set_workspace(Arc::new(fake));
    af.server
        .set_call_wait(std::time::Duration::from_millis(300));
    let _rounds = up(&af).await;
    let call = chat_through(&af, chat_for_task("t-1", None));
    let after = async {
        soon(started.notified()).await;
        // The server gives the call up (504) while the line still works; then the line finishes.
        tokio::time::sleep(std::time::Duration::from_millis(600)).await;
        release.notify_one();
    };
    let ((status, _), ()) = tokio::join!(call, after);
    assert_eq!(status, StatusCode::GATEWAY_TIMEOUT);
    // The machine goes on to hand in what it made; the server no longer knows the call: it is refused, and nothing reaches task-copies.
    for _ in 0..100 {
        if sent_with(&af, "reply").len() == 1 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(steps_of(&record).is_empty(), "{:?}", steps_of(&record));
    assert!(copies.made.lock().unwrap().len() == 1);
    assert_eq!(held(&af.server), (0, 0, 0));
}

// ---- F91: a task on an agent of the computer's own subscription ----

/// The folders of the received task on the computer, and what was dropped.
static RECEIVED: std::sync::OnceLock<Fixture> = std::sync::OnceLock::new();
static DROPPED: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn received_scene() -> &'static Fixture {
    RECEIVED.get_or_init(Fixture::new)
}

#[tokio::test]
async fn a_task_on_the_computers_own_subscription_takes_its_package_and_hands_the_work_up() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let wired = lane_runtime_line(Line::Says(200, json!({"reply": "done"})));
    let af = afleet(Some(wired.port.clone())).await;
    let (source, asked) = source_giving(Ok(bundle_of(600_000)));
    af.server.set_bundles(source);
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
    let (full, _) = keeper_with(Ok(()), Ok(()), refused);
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
        leave: |_| true,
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
