// ---- F69: a repeat of a numbered letter to an agent of a machine of the fleet is not run twice ----

const BUSY_TEXT: &str = "An operation is already running, try again later";

/// A letter of `a1` with a number.
fn numbered(id: &str) -> Value {
    let mut body = chat_body();
    body["requestId"] = json!(id);
    body
}
fn number(id: &str) -> Option<fleet::LetterId> {
    Some(fleet::LetterId {
        id: id.to_owned(),
        task: None,
    })
}
/// What `fleet_done` is told of a letter with this number and no reply.
fn no_reply(agent: &str, id: &str) -> Value {
    json!({"agent": agent, "request": {"id": id}})
}
/// Who the work slice was asked about a lane, with the number of the letter.
type LaneAsked = (String, Option<fleet::LetterId>);
/// The work slice as these tests need it: who it was asked about a lane, what it was told of the end of a letter, and the replies it keeps.
#[derive(Clone, Default)]
struct Slice {
    asked: Arc<Mutex<Vec<LaneAsked>>>,
    /// Each with the calls in the book and the numbers held at the moment it was told.
    told: Arc<Mutex<Vec<(Value, usize, usize)>>>,
    kept: Arc<Mutex<std::collections::BTreeMap<String, String>>>,
}
impl Slice {
    /// `fleet_lane`: the kept reply of the number, or the lane.
    fn lanes(&self) -> fleet::LaneOf {
        let slice = self.clone();
        fleet::LaneOf(Arc::new(move |_, agent, _, letter| {
            let asked = (agent.to_owned(), letter.cloned());
            slice.asked.lock().unwrap().push(asked);
            let kept = letter.and_then(|l| slice.kept.lock().unwrap().get(&l.id).cloned());
            match kept {
                Some(reply) => lane_of_answer(&json!({"reply": reply})),
                None => Ok(Some(in_lane(lane()))),
            }
        }))
    }
    /// `fleet_done`, which answers this.
    fn done(
        &self,
        server: &Shared,
        answer: std::result::Result<Value, fleet::NoRuntime>,
    ) -> fleet::LetterDone {
        let (slice, server) = (self.clone(), Arc::downgrade(server));
        fleet::LetterDone(Arc::new(move |_, input| {
            let server = server.upgrade().unwrap();
            // The book is free to be read while the work slice is told.
            let calls = server.read(|book| book.fleet.calls.len()).unwrap();
            let held = server.letters.lock().unwrap().len();
            if let (Some(id), Some(reply)) =
                (input["request"]["id"].as_str(), input["reply"].as_str())
            {
                let mut kept = slice.kept.lock().unwrap();
                kept.insert(id.to_owned(), reply.to_owned());
            }
            slice.told.lock().unwrap().push((input, calls, held));
            answer.clone()
        }))
    }
    fn inputs(&self) -> Vec<Value> {
        let told = self.told.lock().unwrap();
        told.iter().map(|(input, _, _)| input.clone()).collect()
    }
    fn asked(&self) -> usize {
        self.asked.lock().unwrap().len()
    }
}
/// A machine of the fleet and a work slice that keeps what it is told.
async fn numbering() -> (Work, Slice) {
    let slice = Slice::default();
    let w = work(slice.lanes()).await;
    w.server
        .set_done(slice.done(&w.server, Ok(json!({"kept": true}))));
    (w, slice)
}
fn numbers_held(server: &Shared) -> usize {
    server.letters.lock().unwrap().len()
}
/// The machine takes its order and answers it with this.
async fn answers(w: &Work, data: Value) {
    let order = next_order(&w.server, &w.machine).await;
    let id = order["order"].as_str().unwrap();
    let (status, told) = reply_to(&w.server, &w.machine, id, "ok", data).await;
    assert_eq!(status, 200, "{told}");
}
/// A chat made as the proxy makes it, of this agent.
async fn as_the_proxy(w: &Work, lanes: fleet::LaneOf, agent: &str, body: Value) -> DataResult {
    let through = FleetThrough {
        id: &w.id,
        live: app_platform::work::Liveness::Online,
        path: "chat",
        agent: Some(agent),
        body: Some(body),
        crew: Some(crew_source(&[(agent, Some(w.id.as_str()))])),
        call: FleetCall {
            lane: Some(lanes),
            files: None,
            user: access(true, false).user,
            judge: None,
            officer: None,
        },
    };
    through_the_fleet(&w.server, through).await
}
/// Long enough for a call to be queued and to wait; the caller then stops waiting for it without it being over.
const A_WHILE: std::time::Duration = std::time::Duration::from_millis(200);

#[tokio::test]
async fn a_repeat_of_an_answered_letter_gets_the_same_reply_and_no_order() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let (w, slice) = numbering().await;
    let ((status, told), ()) = tokio::join!(
        chat_with(&w, numbered("l-1")),
        answers(&w, ok_reply("done"))
    );
    assert_eq!((status, told), (StatusCode::OK, json!({"reply": "done"})));
    w.server
        .set_call_wait(std::time::Duration::from_millis(500));
    let (status, told) = chat_with(&w, numbered("l-1")).await;
    assert_eq!((status, told), (StatusCode::OK, json!({"reply": "done"})));
    assert_eq!(held(&w.server), (0, 0, 0));
    assert_eq!((slice.asked(), slice.inputs().len()), (2, 1));
    assert_eq!(numbers_held(&w.server), 0);
}

#[tokio::test]
async fn the_work_slice_is_told_the_reply_once_with_the_task_while_the_number_is_still_held() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let (w, slice) = numbering().await;
    let mut letter = numbered("l-1");
    letter["taskId"] = json!("t-1");
    let ((status, _), ()) = tokio::join!(chat_with(&w, letter), answers(&w, ok_reply("done")));
    assert_eq!(status, StatusCode::OK);
    let told = json!({"agent": "a1", "request": {"id": "l-1", "task": "t-1"}, "reply": "done"});
    assert_eq!(*slice.told.lock().unwrap(), [(told, 0, 1)]);
    let asked = fleet::LetterId {
        id: "l-1".into(),
        task: Some("t-1".into()),
    };
    assert_eq!(*slice.asked.lock().unwrap(), [("a1".into(), Some(asked))]);
    assert_eq!(numbers_held(&w.server), 0);
}

#[tokio::test]
async fn a_second_of_the_same_letter_while_the_first_is_under_way_is_busy_and_asks_nothing() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let (w, slice) = numbering().await;
    let ((status, _), ()) = tokio::join!(chat_with(&w, numbered("l-1")), async {
        let order = next_order(&w.server, &w.machine).await;
        let (status, told) = chat_with(&w, numbered("l-1")).await;
        assert_eq!(
            (status, told),
            (
                StatusCode::CONFLICT,
                json!({"error": BUSY_TEXT, "code": "busy"})
            )
        );
        assert_eq!((slice.asked(), held(&w.server)), (1, (0, 1, 1)));
        let id = order["order"].as_str().unwrap();
        reply_to(&w.server, &w.machine, id, "ok", ok_reply("done")).await;
    });
    assert_eq!(status, StatusCode::OK);
    // The one refused as busy took nothing from the first: it is told once, and the number is free.
    assert_eq!((slice.inputs().len(), numbers_held(&w.server)), (1, 0));
}

#[tokio::test]
async fn the_same_number_of_another_agent_is_not_in_the_way() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let (w, slice) = numbering().await;
    let ((status, _), ()) = tokio::join!(chat_with(&w, numbered("l-1")), async {
        let order = next_order(&w.server, &w.machine).await;
        assert_eq!(numbers_held(&w.server), 1);
        w.server
            .set_call_wait(std::time::Duration::from_millis(300));
        let mut letter = numbered("l-1");
        letter["agentId"] = json!("a2");
        let other = as_the_proxy(&w, slice.lanes(), "a2", letter).await;
        assert_eq!((other.err(), slice.asked()), (Some(Error::TIMEOUT), 2));
        let id = order["order"].as_str().unwrap();
        reply_to(&w.server, &w.machine, id, "ok", ok_reply("done")).await;
    });
    assert_eq!(status, StatusCode::OK);
    let told = slice.inputs();
    assert_eq!(told.len(), 2);
    assert_eq!(told[0], no_reply("a2", "l-1"));
    assert_eq!(told[1]["agent"], "a1");
}

#[tokio::test]
async fn an_answer_the_caller_did_not_wait_for_is_still_told() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let (w, slice) = numbering().await;
    let mut call = Box::pin(chat_with(&w, numbered("l-1")));
    assert!(tokio::time::timeout(A_WHILE, &mut call).await.is_err());
    answers(&w, ok_reply("done")).await;
    drop(call);
    let told = json!({"agent": "a1", "request": {"id": "l-1"}, "reply": "done"});
    assert_eq!(*slice.told.lock().unwrap(), [(told, 0, 1)]);
    assert_eq!((held(&w.server), numbers_held(&w.server)), ((0, 0, 0), 0));
}

#[tokio::test]
async fn a_machine_that_refused_or_answered_what_is_no_reply_is_told_without_one() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let (w, slice) = numbering().await;
    let cases = [
        (json!({"status": 500, "body": {"error": "x"}}), 500),
        (json!({"status": 200, "body": {}}), 200),
        (json!({"status": 200, "body": {"reply": ""}}), 200),
        (json!({"status": 200, "body": {"reply": "  "}}), 200),
        (json!({"status": 200, "body": {"reply": 7}}), 200),
        (json!({"status": 302, "body": {"reply": "no"}}), 502),
    ];
    let mut expected = Vec::new();
    for (n, (data, status)) in cases.into_iter().enumerate() {
        let id = format!("l-{n}");
        let ((got, _), ()) = tokio::join!(chat_with(&w, numbered(&id)), answers(&w, data));
        assert_eq!(got.as_u16(), status);
        expected.push(no_reply("a1", &id));
    }
    // A refusal the server itself wrote into the slot of the call.
    let ((got, _), ()) = tokio::join!(chat_with(&w, numbered("l-own")), async {
        let order = next_order(&w.server, &w.machine).await;
        let id = order["order"].as_str().unwrap();
        w.server
            .update(|book| book.fleet.refuse_call(&w.id, id, 413, "reply-too-large"))
            .unwrap();
    });
    assert_eq!(got.as_u16(), 413);
    expected.push(no_reply("a1", "l-own"));
    assert_eq!(slice.inputs(), expected);
    assert_eq!(numbers_held(&w.server), 0);
}

#[tokio::test]
async fn an_order_that_was_not_queued_after_the_lane_is_told_without_a_reply() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let (w, slice) = numbering().await;
    let mut letter = numbered("l-1");
    // Each field within its bound, together more than one answer of the transport carries.
    letter["message"] = json!("\"".repeat(app_platform::TEXT_BYTES));
    letter["displayMessage"] = json!("😀".repeat(app_platform::TEXT_BYTES));
    let got = as_the_proxy(&w, slice.lanes(), "a1", letter).await;
    assert_eq!(got.err(), Some(Error::TOO_LARGE));
    assert_eq!(slice.inputs(), [no_reply("a1", "l-1")]);
    assert_eq!((held(&w.server), numbers_held(&w.server)), ((0, 0, 0), 0));
}

#[tokio::test]
async fn a_call_that_ends_with_its_order_still_queued_is_told_without_a_reply() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let (w, slice) = numbering().await;
    // The caller goes away.
    let mut call = Box::pin(chat_with(&w, numbered("l-1")));
    assert!(tokio::time::timeout(A_WHILE, &mut call).await.is_err());
    assert_eq!(held(&w.server), (1, 0, 1));
    drop(call);
    assert_eq!(*slice.told.lock().unwrap(), [(no_reply("a1", "l-1"), 0, 1)]);
    // The time runs out.
    w.server
        .set_call_wait(std::time::Duration::from_millis(300));
    let (status, _) = chat_with(&w, numbered("l-2")).await;
    assert_eq!(status, StatusCode::GATEWAY_TIMEOUT);
    assert_eq!(
        slice.inputs(),
        [no_reply("a1", "l-1"), no_reply("a1", "l-2")]
    );
    assert_eq!((held(&w.server), numbers_held(&w.server)), ((0, 0, 0), 0));
}

#[tokio::test]
async fn an_order_put_back_for_a_phone_order_is_told_of_and_the_one_that_went_is_not() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let (w, slice) = numbering().await;
    // An id this long only makes the order of the phone large: a small order goes in one answer with it, a large one does not.
    let long = "p".repeat(protocol::orders_room() - 256 * 1024);
    phones_with(&w.server, vec![tap(&long, 5_000)], &yes());
    let mut large = numbered("l-2");
    large["message"] = json!("x".repeat(512 * 1024));
    let mut gone = Box::pin(as_the_proxy(&w, slice.lanes(), "a1", numbered("l-1")));
    assert!(tokio::time::timeout(A_WHILE, &mut gone).await.is_err());
    let mut put_back = Box::pin(as_the_proxy(&w, slice.lanes(), "a1", large));
    assert!(tokio::time::timeout(A_WHILE, &mut put_back).await.is_err());
    // Both are taken by the poll, and the second is put back for the phone order.
    let came = answered_within_limit(&w.server, &w.machine).await;
    assert_eq!(came.len(), 2);
    assert_eq!(came[0]["request"]["requestId"], "l-1");
    assert_eq!(came[1]["op"], "phone");
    assert_eq!(held(&w.server), (1, 2, 2));
    drop(put_back);
    assert_eq!(slice.inputs(), [no_reply("a1", "l-2")]);
    drop(gone);
    assert_eq!(slice.inputs(), [no_reply("a1", "l-2")]);
    // What is left is the phone order.
    assert_eq!((held(&w.server), numbers_held(&w.server)), ((0, 1, 0), 0));
}

#[tokio::test]
async fn a_call_that_ends_with_its_order_given_and_no_answer_tells_nothing() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let (w, slice) = numbering().await;
    // The caller goes away.
    let mut call = Box::pin(chat_with(&w, numbered("l-1")));
    assert!(tokio::time::timeout(A_WHILE, &mut call).await.is_err());
    next_order(&w.server, &w.machine).await;
    drop(call);
    assert_eq!((held(&w.server), numbers_held(&w.server)), ((0, 0, 0), 0));
    // The time runs out.
    w.server.set_call_wait(std::time::Duration::from_secs(1));
    let ((status, _), _) = tokio::join!(chat_with(&w, numbered("l-1")), async {
        next_order(&w.server, &w.machine).await
    });
    assert_eq!(status, StatusCode::GATEWAY_TIMEOUT);
    assert_eq!((slice.asked(), slice.inputs()), (2, Vec::new()));
    assert_eq!(numbers_held(&w.server), 0);
}

#[tokio::test]
async fn a_call_whose_machine_was_started_again_tells_nothing() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let (w, slice) = numbering().await;
    let ((status, _), ()) = tokio::join!(chat_with(&w, numbered("l-1")), async {
        next_order(&w.server, &w.machine).await;
        w.server
            .update(|book| {
                book.fleet.lose_unheld(&w.id, &[]);
                Ok(())
            })
            .unwrap();
    });
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!((slice.asked(), slice.inputs()), (1, Vec::new()));
    assert_eq!(numbers_held(&w.server), 0);
}

#[tokio::test]
async fn a_call_of_a_machine_that_was_ended_tells_nothing() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let (w, slice) = numbering().await;
    let mut call = Box::pin(chat_with(&w, numbered("l-1")));
    assert!(tokio::time::timeout(A_WHILE, &mut call).await.is_err());
    assert_eq!(ask(&w.server, &w.machine, Command::Leave).await.0, 200);
    let (status, _) = call.await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!((slice.asked(), slice.inputs()), (1, Vec::new()));
    assert_eq!(numbers_held(&w.server), 0);
}

#[tokio::test]
async fn a_work_slice_that_does_not_keep_the_reply_does_not_keep_it_from_the_person() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let (w, slice) = numbering().await;
    for (n, answer) in [Err(fleet::NoRuntime), Ok(json!({"kept": false}))]
        .into_iter()
        .enumerate()
    {
        w.server.set_done(slice.done(&w.server, answer));
        let ((status, told), ()) = tokio::join!(
            chat_with(&w, numbered(&format!("l-{n}"))),
            answers(&w, ok_reply("done"))
        );
        assert_eq!((status, told), (StatusCode::OK, json!({"reply": "done"})));
        assert_eq!(slice.inputs().len(), n + 1);
    }
}

#[tokio::test]
async fn a_letter_without_a_number_is_as_before() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let (w, slice) = numbering().await;
    let ((status, _), ()) = tokio::join!(chat(&w), answers(&w, ok_reply("done")));
    assert_eq!(status, StatusCode::OK);
    assert_eq!(*slice.asked.lock().unwrap(), [("a1".into(), None)]);
    assert_eq!((slice.inputs(), numbers_held(&w.server)), (Vec::new(), 0));
}

/// The answer of a letter `l-1` when `fleet_lane` answers this: nothing is queued, nothing is told, and the number is free.
async fn refused_by_the_lane(
    answer: Value,
) -> (u16, Value, Vec<(String, Option<fleet::LetterId>)>) {
    let slice = Slice::default();
    let seen = slice.asked.clone();
    let lanes = fleet::LaneOf(Arc::new(move |_, agent, _, letter| {
        let asked = (agent.to_owned(), letter.cloned());
        seen.lock().unwrap().push(asked);
        lane_of_answer(&answer)
    }));
    let w = work(lanes).await;
    w.server
        .set_done(slice.done(&w.server, Ok(json!({"kept": true}))));
    let (status, told) = chat_with(&w, numbered("l-1")).await;
    assert_eq!(held(&w.server), (0, 0, 0));
    assert_eq!((slice.inputs(), numbers_held(&w.server)), (Vec::new(), 0));
    let asked = slice.asked.lock().unwrap().clone();
    (status.as_u16(), told, asked)
}

#[tokio::test]
async fn a_lane_that_is_not_given_leaves_nothing_to_tell() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    for (answer, status, error) in [
        (json!({"refused": {"code": "limit"}}), 429, "limit"),
        (json!({"lane": null}), 409, "sign-in-profile"),
        (json!({"odd": true}), 503, "runtime-not-ready"),
    ] {
        let (got, told, asked) = refused_by_the_lane(answer).await;
        assert_eq!((got, told), (status, json!({"error": error})));
        assert_eq!(asked.len(), 1);
    }
}

#[tokio::test]
async fn the_refusals_of_a_repeat_are_told_in_the_work_slices_words() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    for code in ["request_mismatch", "outcome_unknown"] {
        let answer = json!({"refused": {"code": code, "error": "the words"}});
        let (status, told, asked) = refused_by_the_lane(answer).await;
        // Nothing else in it: with a `reason` the screen of providers would take another way.
        assert_eq!(
            (status, told),
            (409, json!({"error": "the words", "code": code}))
        );
        assert_eq!(asked, [("a1".into(), number("l-1"))]);
    }
    let answer = json!({"refused": {"code": "unavailable"}});
    let (status, told, _) = refused_by_the_lane(answer).await;
    assert_eq!((status, told), (503, json!({"error": "unavailable"})));
}

#[test]
fn a_kept_reply_and_the_refusals_of_a_repeat_are_read_in_one_form_only() {
    assert_eq!(
        lane_of_answer(&json!({"reply": "text"})),
        Ok(Some(fleet::Told::Reply("text".into())))
    );
    let refused = |code: &str| json!({"refused": {"code": code, "error": "words"}});
    assert_eq!(
        lane_of_answer(&refused("request_mismatch")),
        Err(fleet::NoLane::Mismatch("words".into()))
    );
    assert_eq!(
        lane_of_answer(&refused("outcome_unknown")),
        Err(fleet::NoLane::Unknown("words".into()))
    );
    assert_eq!(
        lane_of_answer(&json!({"refused": {"code": "unavailable"}})),
        Err(fleet::NoLane::Unavailable)
    );
    let odd = [
        json!({"reply": 7}),
        json!({"reply": null}),
        json!({"reply": "text", "refused": {"code": "limit"}}),
        json!({"reply": "text", "lane": {"kind": "api", "protocol": "openai", "model": null}}),
        json!({"refused": {"code": "request_mismatch"}}),
        json!({"refused": {"code": "request_mismatch", "error": ""}}),
        json!({"refused": {"code": "outcome_unknown", "error": 7}}),
    ];
    for answer in odd {
        assert_eq!(
            lane_of_answer(&answer),
            Err(fleet::NoLane::Runtime),
            "{answer}"
        );
    }
}

#[test]
fn the_input_of_fleet_lane_has_the_number_only_when_there_is_one() {
    assert_eq!(
        lane_input("a1", Some("hi"), number("l-1").as_ref()),
        json!({"agent": "a1", "message": "hi", "request": {"id": "l-1"}})
    );
    let letter = fleet::LetterId {
        id: "l-1".into(),
        task: Some("t-1".into()),
    };
    assert_eq!(
        lane_input("a1", None, Some(&letter)),
        json!({"agent": "a1", "request": {"id": "l-1", "task": "t-1"}})
    );
    assert_eq!(lane_input("a1", None, None), json!({"agent": "a1"}));
}
