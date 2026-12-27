// ---- F69 step 4C.3b: the bundle of the task of a call goes down to the machine in chunks, by the session and the token of the call ----

use base64::{Engine, engine::general_purpose::STANDARD};

struct FakeBundle(Vec<u8>);
impl copies::BundleFile for FakeBundle {
    fn len(&self) -> u64 {
        self.0.len() as u64
    }
    fn read_at(&self, offset: u64, want: usize) -> std::io::Result<Vec<u8>> {
        let from = (offset as usize).min(self.0.len());
        Ok(self.0[from..(from + want).min(self.0.len())].to_vec())
    }
}
/// What the source was asked: as whom, for which task, for which agent; and the bundles it gave (weakly, to see when they are let go).
#[derive(Default)]
struct Exported {
    asked: Vec<(String, String, String)>,
    given: Vec<std::sync::Weak<FakeBundle>>,
}
type Seen = Arc<Mutex<Exported>>;
fn bundle_of(len: usize) -> Vec<u8> {
    (0..len).map(|n| (n % 251) as u8).collect()
}
fn source_giving(
    answer: std::result::Result<Vec<u8>, copies::CopiesError>,
) -> (copies::BundleSource, Seen) {
    let seen = Seen::default();
    let kept = seen.clone();
    let source = copies::BundleSource(Arc::new(move |who, task, agent, _| {
        let mut kept = kept.lock().unwrap();
        kept.asked
            .push((who.id.clone(), task.to_owned(), agent.to_owned()));
        let bytes = answer.clone()?;
        let made = Arc::new(FakeBundle(bytes));
        kept.given.push(Arc::downgrade(&made));
        Ok(made as Arc<dyn copies::BundleFile>)
    }));
    (source, seen)
}
async fn fetch(
    work: &Work,
    from: &Shared,
    order: &Value,
    token: &str,
    offset: u64,
) -> (u16, Value) {
    let command = Command::Fetch {
        session: order["session"].as_str().unwrap().to_owned(),
        token: token.to_owned(),
        offset,
        have: String::new(),
    };
    ask(&work.server, from, command).await
}
/// A call for the task `t-1` that is open while `during` runs on the machine's side.
async fn while_task_open<T, F, Fut>(work: &Work, during: F) -> T
where
    F: FnOnce(Value) -> Fut,
    Fut: std::future::Future<Output = T>,
{
    let machine_side = async {
        let order = next_order(&work.server, &work.machine).await;
        let got = during(order.clone()).await;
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
    let (_, got) = tokio::join!(chat_with(work, chat_for_task("t-1", None)), machine_side);
    got
}

#[tokio::test]
async fn the_bundle_comes_down_in_chunks_by_the_session_and_the_token_and_is_exported_once() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    let w = &work;
    let bytes = bundle_of(600_000);
    let (source, seen) = source_giving(Ok(bytes.clone()));
    work.server.set_bundles(source);
    let got = while_task_open(&work, |order| {
        let token = order["token"].as_str().unwrap().to_owned();
        async move {
            let (mut offset, mut down, mut chunks) = (0u64, Vec::new(), Vec::new());
            loop {
                assert!(chunks.len() < 100, "the answer does not end");
                let (status, told) = fetch(w, &w.machine, &order, &token, offset).await;
                assert_eq!(status, 200, "{told}");
                let data = STANDARD.decode(told["data"].as_str().unwrap()).unwrap();
                assert_eq!(
                    (told["size"].as_u64(), told["offset"].as_u64()),
                    (Some(600_000), Some(offset))
                );
                assert!(
                    data.len() <= 1 << 20 && told["data"].as_str().unwrap().len() < 512 * 1024,
                    "one answer fits the transport"
                );
                offset += data.len() as u64;
                chunks.push(data.len());
                down.extend(data);
                if told["done"] == true {
                    break;
                }
                assert!(
                    *chunks.last().unwrap() > 0,
                    "a chunk that is not the last is not empty"
                );
            }
            (down, chunks)
        }
    })
    .await;
    assert_eq!(got.0, bytes);
    assert!(got.1.len() >= 3, "{:?}", got.1);
    let seen = seen.lock().unwrap();
    // Exported once for the session, as the slice's own service account (task-copies lets that one in: serviceActors), and with the task and the
    // agent of the call as input, never the agent as the caller.
    let service = app_platform::documents::crew_principal("machines", "Machines");
    assert_eq!(
        seen.asked,
        [(service.id, "t-1".to_owned(), "a1".to_owned())]
    );
}

#[tokio::test]
async fn an_offset_at_the_end_is_an_empty_last_chunk_and_one_past_it_is_refused_and_an_earlier_one_can_be_read_again()
 {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    let w = &work;
    let bytes = bundle_of(1000);
    let (source, _) = source_giving(Ok(bytes.clone()));
    work.server.set_bundles(source);
    while_task_open(&work, |order| {
        let token = order["token"].as_str().unwrap().to_owned();
        async move {
            let (status, told) = fetch(w, &w.machine, &order, &token, 990).await;
            assert_eq!(
                (
                    status,
                    STANDARD.decode(told["data"].as_str().unwrap()).unwrap()
                ),
                (200, bytes[990..].to_vec())
            );
            assert_eq!(told["done"], true);
            let (status, told) = fetch(w, &w.machine, &order, &token, 1000).await;
            assert_eq!(
                (status, told["data"].as_str(), told["done"].as_bool()),
                (200, Some(""), Some(true))
            );
            assert_eq!(fetch(w, &w.machine, &order, &token, 1001).await.0, 400);
            assert_eq!(fetch(w, &w.machine, &order, &token, u64::MAX).await.0, 400);
            let (status, told) = fetch(w, &w.machine, &order, &token, 0).await;
            assert_eq!((status, told["offset"].as_u64()), (200, Some(0)));
        }
    })
    .await;
}

#[tokio::test]
async fn a_fetch_is_refused_without_asking_for_a_bundle_unless_it_is_the_open_call_of_this_machine_with_its_token_and_a_task()
 {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    let w = &work;
    let (source, seen) = source_giving(Ok(bundle_of(10)));
    work.server.set_bundles(source);
    let (refused, order) = while_task_open(&work, |order| {
        let token = order["token"].as_str().unwrap().to_owned();
        async move {
            let session = order["session"].as_str().unwrap().to_owned();
            let nobody = json!({"session": "no-such-session"});
            let refused = vec![
                fetch(w, &w.machine, &order, "wrong", 0).await.0,
                fetch(w, &w.machine, &order, "", 0).await.0,
                fetch(w, &w.machine, &order, &session, 0).await.0,
                fetch(w, &w.machine, &nobody, &token, 0).await.0,
                fetch(w, &w.other, &order, &token, 0).await.0,
            ];
            (refused, order)
        }
    })
    .await;
    assert_eq!(refused, [403, 403, 403, 403, 403]);
    // The call is over: its token does not fetch any more.
    let token = order["token"].as_str().unwrap().to_owned();
    assert_eq!(fetch(&work, &work.machine, &order, &token, 0).await.0, 403);
    // A call with no task has no bundle: said so, and nothing is asked of task-copies.
    let machine_side = async {
        let order = next_order(&work.server, &work.machine).await;
        let token = order["token"].as_str().unwrap().to_owned();
        let (status, told) = fetch(w, &w.machine, &order, &token, 0).await;
        reply_to(
            &work.server,
            &work.machine,
            order["order"].as_str().unwrap(),
            "ok",
            ok_reply("done"),
        )
        .await;
        (status, told)
    };
    let (_, (status, told)) = tokio::join!(chat(&work), machine_side);
    assert_eq!(
        (status, told["error"].as_str()),
        (409, Some("no-task")),
        "{told}"
    );
    assert!(
        seen.lock().unwrap().asked.is_empty(),
        "task-copies was not asked"
    );
}

#[tokio::test]
async fn an_agent_the_crew_has_moved_off_the_machine_fetches_nothing() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    let w = &work;
    work.server
        .set_call_wait(std::time::Duration::from_millis(300));
    let (source, seen) = source_giving(Ok(bundle_of(10)));
    work.server.set_bundles(source);
    let status = while_task_open(&work, |order| {
        let token = order["token"].as_str().unwrap().to_owned();
        async move {
            let other = w.other.identity.id.clone();
            w.server
                .set_crew(crew_source(&[("a1", Some(other.as_str()))]));
            fetch(w, &w.machine, &order, &token, 0).await.0
        }
    })
    .await;
    assert_eq!(status, 403);
    assert!(seen.lock().unwrap().asked.is_empty());
}

#[tokio::test]
async fn a_source_that_is_not_connected_is_503_and_one_that_refuses_is_409_and_neither_leaves_an_export_so_the_next_fetch_asks_again()
 {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    let w = &work;
    for (error, status, word) in [
        (
            copies::CopiesError::NotConnected,
            503,
            "copies-not-connected",
        ),
        (copies::CopiesError::Refused, 409, "copy-refused"),
    ] {
        let (source, seen) = source_giving(Err(error));
        work.server.set_bundles(source);
        let got = while_task_open(&work, |order| {
            let token = order["token"].as_str().unwrap().to_owned();
            async move {
                let first = fetch(w, &w.machine, &order, &token, 0).await;
                let second = fetch(w, &w.machine, &order, &token, 0).await;
                (first, second)
            }
        })
        .await;
        for (got_status, told) in [got.0, got.1] {
            assert_eq!(
                (got_status, told["error"].as_str()),
                (status, Some(word)),
                "{told}"
            );
        }
        assert_eq!(seen.lock().unwrap().asked.len(), 2);
    }
}

#[tokio::test]
async fn an_export_is_held_while_the_call_lives_and_let_go_with_it_and_the_next_call_of_the_task_exports_again()
 {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work(lane_of(Ok(Some(lane())))).await;
    let w = &work;
    let (source, seen) = source_giving(Ok(bundle_of(100)));
    work.server.set_bundles(source);
    let inside = seen.clone();
    let held = while_task_open(&work, |order| {
        let token = order["token"].as_str().unwrap().to_owned();
        async move {
            assert_eq!(fetch(w, &w.machine, &order, &token, 0).await.0, 200);
            // While the call lives, its export is held.
            inside.lock().unwrap().given[0].upgrade().is_some()
        }
    })
    .await;
    assert!(held);
    // The call is over: the export is let go.
    for _ in 0..50 {
        if seen.lock().unwrap().given[0].upgrade().is_none() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(seen.lock().unwrap().given[0].upgrade().is_none());
    // A call that was cut off lets it go too, and the next call of the task exports again.
    let machine_side = async {
        let order = next_order(&work.server, &work.machine).await;
        let token = order["token"].as_str().unwrap().to_owned();
        assert_eq!(fetch(w, &w.machine, &order, &token, 0).await.0, 200);
    };
    work.server
        .set_call_wait(std::time::Duration::from_millis(300));
    let (cut, ()) = tokio::join!(chat_with(&work, chat_for_task("t-1", None)), machine_side);
    assert_eq!(cut.0, StatusCode::GATEWAY_TIMEOUT);
    for _ in 0..50 {
        if seen.lock().unwrap().given[1].upgrade().is_none() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(seen.lock().unwrap().given[1].upgrade().is_none());
    assert_eq!(seen.lock().unwrap().asked.len(), 2);
}
