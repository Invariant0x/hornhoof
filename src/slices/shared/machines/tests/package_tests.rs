// ---- F69 step 4C.4: what the machine made goes up in chunks by the session and the token, then it is kept and accepted by task-copies ----

#[derive(Debug, Clone, PartialEq, Eq)]
enum Step {
    Open(String, String, String),
    Write(u64, usize),
    Keep(String, String),
    Accept(String, String, String, String),
    /// The slot was let go by the server (its last holder dropped it): for the real one, the writer's sender is closed.
    Closed,
}
/// A keeper that records what it was asked and holds what was written; each step can be made to fail or to wait.
struct FakeKeeper {
    steps: Arc<Mutex<Vec<Step>>>,
    bytes: Arc<Mutex<Vec<u8>>>,
    open: std::result::Result<(), copies::CopiesError>,
    keep: std::result::Result<(), copies::CopiesError>,
    accept: std::result::Result<package::Outcome, copies::CopiesError>,
    /// The accept waits for this to be sent, and says when it has begun.
    hold_accept: Option<(
        Mutex<std::sync::mpsc::Receiver<()>>,
        std::sync::mpsc::Sender<()>,
    )>,
}
struct FakeSlot {
    steps: Arc<Mutex<Vec<Step>>>,
    bytes: Arc<Mutex<Vec<u8>>>,
}
impl Drop for FakeSlot {
    fn drop(&mut self) {
        self.steps.lock().unwrap().push(Step::Closed);
    }
}
impl package::Slot for FakeSlot {
    fn write(&self, offset: u64, bytes: &[u8]) -> std::io::Result<()> {
        self.steps
            .lock()
            .unwrap()
            .push(Step::Write(offset, bytes.len()));
        let mut held = self.bytes.lock().unwrap();
        assert_eq!(
            held.len() as u64,
            offset,
            "a chunk is written where the last ended"
        );
        held.extend_from_slice(bytes);
        Ok(())
    }
}
impl package::Keeper for FakeKeeper {
    fn open(
        &self,
        who: &Principal,
        task: &str,
        slot: &str,
    ) -> std::result::Result<Arc<dyn package::Slot>, copies::CopiesError> {
        self.steps.lock().unwrap().push(Step::Open(
            who.id.clone(),
            task.to_owned(),
            slot.to_owned(),
        ));
        self.open?;
        // Each hand-in has a slot of its own.
        self.bytes.lock().unwrap().clear();
        Ok(Arc::new(FakeSlot {
            steps: self.steps.clone(),
            bytes: self.bytes.clone(),
        }))
    }
    fn keep(
        &self,
        _: &Principal,
        task: &str,
        slot: &str,
    ) -> std::result::Result<(), copies::CopiesError> {
        let mut steps = self.steps.lock().unwrap();
        // A slot nobody opened holds nothing.
        if !steps.iter().any(|step| matches!(step, Step::Open(..))) {
            return Err(copies::CopiesError::Rejected("no_bundle"));
        }
        steps.push(Step::Keep(task.to_owned(), slot.to_owned()));
        self.keep
    }
    fn accept(
        &self,
        _: &Principal,
        task: &str,
        slot: &str,
        agent: &str,
        commit: &str,
    ) -> std::result::Result<package::Outcome, copies::CopiesError> {
        self.steps.lock().unwrap().push(Step::Accept(
            task.to_owned(),
            slot.to_owned(),
            agent.to_owned(),
            commit.to_owned(),
        ));
        if let Some((wait, began)) = &self.hold_accept {
            began.send(()).unwrap();
            let _ = wait
                .lock()
                .unwrap()
                .recv_timeout(std::time::Duration::from_secs(5));
        }
        self.accept
    }
}
struct Record {
    steps: Arc<Mutex<Vec<Step>>>,
    bytes: Arc<Mutex<Vec<u8>>>,
}
fn keeper_with(
    open: std::result::Result<(), copies::CopiesError>,
    keep: std::result::Result<(), copies::CopiesError>,
    accept: std::result::Result<package::Outcome, copies::CopiesError>,
) -> (FakeKeeper, Record) {
    let (steps, bytes) = (
        Arc::new(Mutex::new(Vec::new())),
        Arc::new(Mutex::new(Vec::new())),
    );
    (
        FakeKeeper {
            steps: steps.clone(),
            bytes: bytes.clone(),
            open,
            keep,
            accept,
            hold_accept: None,
        },
        Record { steps, bytes },
    )
}
fn good_keeper() -> (FakeKeeper, Record) {
    keeper_with(Ok(()), Ok(()), Ok(package::Outcome::Taken))
}
fn commit() -> String {
    "ab".repeat(20)
}
/// What task-copies was asked, not counting the slot being let go.
fn steps_of(kept: &Record) -> Vec<Step> {
    let mut steps = steps_with_closed(kept);
    steps.retain(|step| *step != Step::Closed);
    steps
}
fn steps_with_closed(kept: &Record) -> Vec<Step> {
    kept.steps.lock().unwrap().clone()
}
async fn package_of(
    work: &Work,
    from: &Shared,
    order: &Value,
    token: &str,
    offset: u64,
    bytes: &[u8],
    done: Option<&str>,
) -> (u16, Value) {
    let command = Command::Package {
        session: order["session"].as_str().unwrap().to_owned(),
        token: token.to_owned(),
        offset,
        data: STANDARD.encode(bytes),
        done: done.map(str::to_owned),
    };
    ask(&work.server, from, command).await
}
fn token_of(order: &Value) -> String {
    order["token"].as_str().unwrap().to_owned()
}
/// The error word of an answer.
fn word(told: &Value) -> Option<&str> {
    told["error"].as_str()
}

#[tokio::test]
async fn the_package_goes_up_in_order_and_is_kept_and_accepted_for_the_agent_of_the_call_and_the_slot_is_not_the_session()
 {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    let w = &work;
    let (keeper, kept) = good_keeper();
    work.server.set_keeper(Arc::new(keeper));
    let bytes = bundle_of(600_000);
    let (told, session) = while_task_open(&work, |order| {
        let (token, bytes) = (token_of(&order), bytes.clone());
        async move {
            let mut offset = 0u64;
            let chunks: Vec<&[u8]> = bytes.chunks(protocol::UP_CHUNK).collect();
            for (n, chunk) in chunks.iter().enumerate() {
                let last = n + 1 == chunks.len();
                let done = commit();
                let (status, told) = package_of(
                    w,
                    &w.machine,
                    &order,
                    &token,
                    offset,
                    chunk,
                    last.then_some(done.as_str()),
                )
                .await;
                assert_eq!(status, 200, "{told}");
                offset += chunk.len() as u64;
                if !last {
                    assert_eq!(told["offset"].as_u64(), Some(offset), "{told}");
                } else {
                    return (told, order["session"].as_str().unwrap().to_owned());
                }
            }
            unreachable!()
        }
    })
    .await;
    assert_eq!(
        (told["done"].as_bool(), told["outcome"].as_str()),
        (Some(true), Some("taken")),
        "{told}"
    );
    assert_eq!(*kept.bytes.lock().unwrap(), bytes);
    let steps = steps_of(&kept);
    let service = app_platform::documents::crew_principal("machines", "Machines");
    let slot = package::slot_id(&session);
    assert_ne!(slot, session);
    assert!(
        slot.len() == 32 && slot.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')),
        "{slot}"
    );
    // Opened once, as the service account, before the first write; kept, then accepted for the agent of the call at the commit it named.
    assert_eq!(steps[0], Step::Open(service.id, "t-1".into(), slot.clone()));
    assert_eq!(
        steps.iter().filter(|s| matches!(s, Step::Open(..))).count(),
        1
    );
    let writes: Vec<_> = steps
        .iter()
        .filter_map(|s| {
            if let Step::Write(o, n) = s {
                Some((*o, *n))
            } else {
                None
            }
        })
        .collect();
    let mut expected: Vec<(u64, usize)> = (0..9).map(|n| (n * 65_536, 65_536)).collect();
    expected.push((589_824, 10_176));
    assert_eq!(writes, expected);
    assert_eq!(
        steps[steps.len() - 2..],
        [
            Step::Keep("t-1".into(), slot.clone()),
            Step::Accept("t-1".into(), slot, "a1".into(), commit())
        ]
    );
    // Taken or unchanged is what task-copies said.
    let (keeper, _) = keeper_with(Ok(()), Ok(()), Ok(package::Outcome::Unchanged));
    work.server.set_keeper(Arc::new(keeper));
    let (_, told) = while_task_open(&work, |order| {
        let token = token_of(&order);
        async move { package_of(w, &w.machine, &order, &token, 0, b"x", Some(&commit())).await }
    })
    .await;
    assert_eq!(told["outcome"], "unchanged", "{told}");
    assert_eq!(held(&work.server), (0, 0, 0));
}

#[tokio::test]
async fn a_chunk_from_another_machine_or_session_or_without_the_token_is_403_and_the_slot_is_not_touched()
 {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    let w = &work;
    let (keeper, kept) = good_keeper();
    work.server.set_keeper(Arc::new(keeper));
    let (refused, order) = while_task_open(&work, |order| {
        let token = token_of(&order);
        async move {
            let session = order["session"].as_str().unwrap().to_owned();
            let nobody = json!({"session": "no-such-session"});
            let refused = vec![
                package_of(w, &w.machine, &order, "wrong", 0, b"x", None)
                    .await
                    .0,
                package_of(w, &w.machine, &order, "", 0, b"x", None).await.0,
                package_of(w, &w.machine, &order, &session, 0, b"x", None)
                    .await
                    .0,
                package_of(w, &w.machine, &nobody, &token, 0, b"x", None)
                    .await
                    .0,
                package_of(w, &w.other, &order, &token, 0, b"x", None)
                    .await
                    .0,
            ];
            (refused, order)
        }
    })
    .await;
    assert_eq!(refused, [403; 5]);
    // The call is over: its token does not send any more.
    assert_eq!(
        package_of(
            &work,
            &work.machine,
            &order,
            &token_of(&order),
            0,
            b"x",
            None
        )
        .await
        .0,
        403
    );
    assert!(steps_of(&kept).is_empty(), "{:?}", steps_of(&kept));
    // A call with no task has nowhere to put a package.
    let machine_side = async {
        let order = next_order(&work.server, &work.machine).await;
        let got = package_of(w, &w.machine, &order, &token_of(&order), 0, b"x", None).await;
        reply_to(
            &work.server,
            &work.machine,
            order["order"].as_str().unwrap(),
            "ok",
            ok_reply("done"),
        )
        .await;
        got
    };
    let (_, (status, told)) = tokio::join!(chat(&work), machine_side);
    assert_eq!((status, word(&told)), (403, Some("denied")), "{told}");
    assert!(steps_of(&kept).is_empty());
}

#[tokio::test]
async fn chunks_go_in_order_from_the_start_and_none_comes_after_the_last() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    let w = &work;
    let (keeper, kept) = good_keeper();
    work.server.set_keeper(Arc::new(keeper));
    while_task_open(&work, |order| {
        let token = token_of(&order);
        async move {
            // A first chunk that does not start at 0 opens nothing.
            let (status, told) = package_of(w, &w.machine, &order, &token, 10, b"abc", None).await;
            assert_eq!((status, word(&told)), (409, Some("out-of-order")), "{told}");
            assert!(steps_of(&kept).is_empty());
            assert_eq!(
                package_of(w, &w.machine, &order, &token, 0, b"abc", None)
                    .await
                    .0,
                200
            );
            // The same chunk again, one that skips ahead, and one that goes back: none is written.
            for offset in [0, 5, 2] {
                let (status, told) =
                    package_of(w, &w.machine, &order, &token, offset, b"zz", None).await;
                assert_eq!(
                    (status, word(&told)),
                    (409, Some("out-of-order")),
                    "{offset}: {told}"
                );
            }
            assert_eq!(*kept.bytes.lock().unwrap(), b"abc");
            assert_eq!(
                package_of(w, &w.machine, &order, &token, 3, b"def", Some(&commit()))
                    .await
                    .0,
                200
            );
            let before = steps_of(&kept).len();
            // After the last, nothing more of this session: neither a chunk nor another last one.
            for (offset, done) in [(6, None), (6, Some(commit())), (0, None)] {
                let (status, told) = package_of(
                    w,
                    &w.machine,
                    &order,
                    &token,
                    offset,
                    b"more",
                    done.as_deref(),
                )
                .await;
                assert_eq!((status, word(&told)), (409, Some("package-done")), "{told}");
            }
            assert_eq!(
                steps_of(&kept).len(),
                before,
                "nothing of task-copies was asked again"
            );
            assert_eq!(*kept.bytes.lock().unwrap(), b"abcdef");
        }
    })
    .await;
}

/// A keeper with one slot, as task-copies has it: open to one writer until `keep` lets it go. The opening takes its time.
struct OneSlot(FakeKeeper, Mutex<bool>);
impl package::Keeper for OneSlot {
    fn open(
        &self,
        who: &Principal,
        task: &str,
        slot: &str,
    ) -> std::result::Result<Arc<dyn package::Slot>, copies::CopiesError> {
        if std::mem::replace(&mut *self.1.lock().unwrap(), true) {
            return Err(copies::CopiesError::Rejected("busy"));
        }
        std::thread::sleep(std::time::Duration::from_millis(300));
        self.0.open(who, task, slot)
    }
    fn keep(
        &self,
        who: &Principal,
        task: &str,
        slot: &str,
    ) -> std::result::Result<(), copies::CopiesError> {
        *self.1.lock().unwrap() = false;
        self.0.keep(who, task, slot)
    }
    fn accept(
        &self,
        who: &Principal,
        task: &str,
        slot: &str,
        agent: &str,
        commit: &str,
    ) -> std::result::Result<package::Outcome, copies::CopiesError> {
        self.0.accept(who, task, slot, agent, commit)
    }
}

// F101: the link broke while the ship was opening the slot of a package. The next try has it, of a live call and of what a
// disconnected computer still had.
#[tokio::test]
async fn a_package_whose_link_broke_while_its_slot_was_opening_comes_with_the_next_try() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    let w = &work;
    let one_slot = || {
        let (keeper, kept) = good_keeper();
        w.server
            .set_keeper(Arc::new(OneSlot(keeper, Mutex::new(false))));
        kept
    };
    let cut = std::time::Duration::from_millis(100);
    let head = commit();
    let kept = one_slot();
    let (status, told) = while_task_open(w, |order| {
        let head = head.clone();
        async move {
            let token = token_of(&order);
            let send = || package_of(w, &w.machine, &order, &token, 0, b"live", Some(&head));
            assert!(tokio::time::timeout(cut, send()).await.is_err());
            send().await
        }
    })
    .await;
    assert_eq!((status, &told["outcome"]), (200, &json!("taken")), "{told}");
    assert_eq!(*kept.bytes.lock().unwrap(), b"live");

    let kept = one_slot();
    w.server.update(|book| book.fleet.revoke(&w.id)).unwrap();
    let data = STANDARD.encode(b"left");
    let send = || w.server.take_left(&w.id, "t-1", 0, &data, Some(&head));
    assert!(tokio::time::timeout(cut, send()).await.is_err());
    let told = send().await.map_err(|error| error.1);
    assert_eq!(told, Ok(json!({"done": true, "outcome": "taken"})));
    assert_eq!(*kept.bytes.lock().unwrap(), b"left");
}

#[tokio::test]
async fn what_is_not_a_chunk_or_is_too_much_is_400_before_anything_is_written() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    let w = &work;
    let (keeper, kept) = good_keeper();
    work.server.set_keeper(Arc::new(keeper));
    while_task_open(&work, |order| {
        let token = token_of(&order);
        async move {
            let raw = |data: &str, offset: u64, done: Option<&str>| Command::Package {
                session: order["session"].as_str().unwrap().to_owned(),
                token: token.clone(),
                offset,
                data: data.to_owned(),
                done: done.map(str::to_owned),
            };
            let long = commit();
            let cases = [
                raw("not base64!", 0, None),
                raw(&STANDARD.encode(vec![1u8; protocol::UP_CHUNK + 1]), 0, None),
                // One byte past the 256 MiB of task-copies: refused before anything is written, whatever came before.
                raw(&STANDARD.encode(b"x"), package::MAX_PACKAGE, None),
                raw(&STANDARD.encode(b"x"), u64::MAX, None),
                raw(&STANDARD.encode(b"x"), 0, Some("")),
                raw(&STANDARD.encode(b"x"), 0, Some("ABCDEF")),
                raw(&STANDARD.encode(b"x"), 0, Some(&long.to_uppercase())),
                raw(&STANDARD.encode(b"x"), 0, Some(&format!("{long}0"))),
                raw(&STANDARD.encode(b"x"), 0, Some("zz".repeat(20).as_str())),
            ];
            for (n, command) in cases.into_iter().enumerate() {
                let (status, told) = ask(&w.server, &w.machine, command).await;
                assert_eq!(status, 400, "case {n}: {told}");
            }
            assert!(steps_of(&kept).is_empty(), "{:?}", steps_of(&kept));
            // The most a package may be: the last byte of 256 MiB is the limit itself.
            let (status, _) = ask(
                &w.server,
                &w.machine,
                raw(&STANDARD.encode(b"x"), package::MAX_PACKAGE - 1, None),
            )
            .await;
            assert_eq!(
                status, 409,
                "not 400: it is a length that could be, but not the first chunk"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn task_copies_not_connected_is_503_and_each_refusal_of_it_is_409_with_its_word_and_no_later_step_runs()
 {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let w0 = work(lane_of(Ok(Some(lane())))).await;
    let w = &w0;
    // The slot cannot be opened: nothing is held, and the next first chunk asks again.
    let (keeper, kept) = keeper_with(
        Err(copies::CopiesError::NotConnected),
        Ok(()),
        Ok(package::Outcome::Taken),
    );
    w0.server.set_keeper(Arc::new(keeper));
    while_task_open(&w0, |order| {
        let token = token_of(&order);
        async move {
            for _ in 0..2 {
                let (status, told) =
                    package_of(w, &w.machine, &order, &token, 0, b"abc", None).await;
                assert_eq!(
                    (status, word(&told)),
                    (503, Some("copies-not-connected")),
                    "{told}"
                );
            }
            assert_eq!(
                steps_of(&kept)
                    .iter()
                    .filter(|s| matches!(s, Step::Open(..)))
                    .count(),
                2
            );
        }
    })
    .await;
    // The default of a build that has nothing: the same, with nothing made up.
    let absent = work(lane_of(Ok(Some(lane())))).await;
    absent.server.set_keeper(Arc::new(package::Absent));
    let a = &absent;
    let (status, told) = while_task_open(&absent, |order| {
        let token = token_of(&order);
        async move { package_of(a, &a.machine, &order, &token, 0, b"abc", None).await }
    })
    .await;
    assert_eq!(
        (status, word(&told)),
        (503, Some("copies-not-connected")),
        "{told}"
    );
    // keep refused: the word of task-copies, and accept is not asked. accept refused: its word, and the package is over.
    for (keep, accept, said, steps) in [
        (
            Err(copies::CopiesError::Rejected("invalid_bundle")),
            Ok(package::Outcome::Taken),
            "invalid_bundle",
            3,
        ),
        (
            Err(copies::CopiesError::NotConnected),
            Ok(package::Outcome::Taken),
            "copies-not-connected",
            3,
        ),
        (
            Ok(()),
            Err(copies::CopiesError::Rejected("no_room")),
            "no_room",
            4,
        ),
        (Ok(()), Err(copies::CopiesError::Refused), "copy-refused", 4),
    ] {
        let (keeper, kept) = keeper_with(Ok(()), keep, accept);
        w0.server.set_keeper(Arc::new(keeper));
        let (status, told) = while_task_open(&w0, |order| {
            let token = token_of(&order);
            async move {
                let got =
                    package_of(w, &w.machine, &order, &token, 0, b"abc", Some(&commit())).await;
                // The package is over whatever the end said: no more chunks, and the slot is not kept a second time.
                assert_eq!(
                    package_of(w, &w.machine, &order, &token, 3, b"d", None)
                        .await
                        .0,
                    409
                );
                got
            }
        })
        .await;
        assert!(status == 409 || status == 503, "{status} {told}");
        assert_eq!(word(&told), Some(said), "{told}");
        let seen = steps_of(&kept);
        assert_eq!(seen.len(), steps, "{seen:?}");
        assert_eq!(
            seen.iter().filter(|s| matches!(s, Step::Keep(..))).count(),
            1,
            "{seen:?}"
        );
        assert_eq!(
            seen.iter().any(|s| matches!(s, Step::Accept(..))),
            steps == 4,
            "{seen:?}"
        );
    }
}

#[tokio::test]
async fn a_call_that_ends_with_its_slot_open_keeps_the_session_once_and_one_that_was_kept_is_not_kept_again()
 {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    let w = &work;
    work.server
        .set_call_wait(std::time::Duration::from_millis(300));
    // The machine sends part of a package and never answers: the call is cut off, and its slot is let go through keep_session, not accepted.
    // (`no_bundle` of task-copies is not an error here.)
    let (keeper, kept) = keeper_with(
        Ok(()),
        Err(copies::CopiesError::Rejected("no_bundle")),
        Ok(package::Outcome::Taken),
    );
    work.server.set_keeper(Arc::new(keeper));
    let machine_side = async {
        let order = next_order(&work.server, &work.machine).await;
        assert_eq!(
            package_of(w, &w.machine, &order, &token_of(&order), 0, b"abc", None)
                .await
                .0,
            200
        );
        order["session"].as_str().unwrap().to_owned()
    };
    let (cut, session) = tokio::join!(turn_on(&work, "t-1"), machine_side);
    assert_eq!(cut.0, StatusCode::GATEWAY_TIMEOUT);
    for _ in 0..50 {
        if steps_of(&kept).iter().any(|s| matches!(s, Step::Keep(..))) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let slot = package::slot_id(&session);
    let seen = steps_with_closed(&kept);
    assert_eq!(
        seen.iter()
            .filter(|s| **s == Step::Keep("t-1".into(), slot.clone()))
            .count(),
        1,
        "{seen:?}"
    );
    assert!(
        !seen.iter().any(|s| matches!(s, Step::Accept(..))),
        "{seen:?}"
    );
    // The slot is let go (the writer's sender closed) BEFORE keep_session cleans the slot, or the writer waits on its sender while it is
    // cleaned and the thread that holds the folder outlives the call.
    let closed = seen
        .iter()
        .position(|s| *s == Step::Closed)
        .unwrap_or(usize::MAX);
    let kept_at = seen
        .iter()
        .position(|s| matches!(s, Step::Keep(..)))
        .unwrap();
    assert!(closed < kept_at, "{seen:?}");
    // The task is free again, and what was held for the session is gone: a new call of it starts from 0.
    let (keeper, kept) = good_keeper();
    work.server.set_keeper(Arc::new(keeper));
    work.server.set_call_wait(std::time::Duration::from_secs(5));
    while_task_open(&work, |order| {
        let token = token_of(&order);
        async move {
            assert_eq!(
                package_of(w, &w.machine, &order, &token, 0, b"abc", Some(&commit()))
                    .await
                    .0,
                200
            );
        }
    })
    .await;
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    let seen = steps_of(&kept);
    assert_eq!(
        seen.iter().filter(|s| matches!(s, Step::Keep(..))).count(),
        1,
        "kept by the last chunk, not again by the end of the call: {seen:?}"
    );
    // A call that sent nothing asks nothing of task-copies at its end.
    let (keeper, kept) = good_keeper();
    work.server.set_keeper(Arc::new(keeper));
    while_task_open(&work, |_| async {}).await;
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert!(steps_of(&kept).is_empty(), "{:?}", steps_of(&kept));
}

#[tokio::test]
async fn no_lock_is_held_while_task_copies_takes_the_package() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    let w = &work;
    let (mut keeper, kept) = good_keeper();
    let (release, wait) = std::sync::mpsc::channel();
    let (began_tx, began) = std::sync::mpsc::channel();
    keeper.hold_accept = Some((Mutex::new(wait), began_tx));
    work.server.set_keeper(Arc::new(keeper));
    let (done, others) = while_task_open(&work, |order| {
        let token = token_of(&order);
        async move {
            let commit = commit();
            let last = package_of(w, &w.machine, &order, &token, 0, b"abc", Some(&commit));
            let meanwhile = async {
                // Wait until accept_kept has begun, then ask the server other things: they are answered while it waits.
                for _ in 0..200 {
                    if began.try_recv().is_ok() {
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                }
                let said = tokio::time::timeout(std::time::Duration::from_secs(2), async {
                    let read = w.server.read(|book| book.fleet.machines.len()).unwrap();
                    let poll = ask(&w.server, &w.other, poll(None)).await.0;
                    let late = package_of(w, &w.machine, &order, &token, 3, b"d", None)
                        .await
                        .0;
                    (read, poll, late)
                })
                .await;
                release.send(()).unwrap();
                said
            };
            let (last, said) = tokio::join!(last, meanwhile);
            (last, said)
        }
    })
    .await;
    assert_eq!(done.0, 200, "{:?}", done.1);
    let (read, poll, late) = others.expect("the server answered while accept_kept waited");
    assert_eq!((read, poll, late), (2, 200, 409));
    assert_eq!(
        steps_of(&kept)
            .iter()
            .filter(|s| matches!(s, Step::Accept(..)))
            .count(),
        1
    );
}
