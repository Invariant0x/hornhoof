// ---- F69 step 4C.5: a machine of the fleet does the calls it is given: the chat through its port with a runtime, its relay, the reply ----

use tokio::sync::Notify;

/// What the line of the machine does when providers runs the chat on it.
#[derive(Clone)]
enum Line {
    /// Asks the relay of the runtime for the model, and replies with what the relay said.
    Speaks,
    /// Replies at once with this status and body.
    Says(u16, Value),
    /// Writes "chat" in this log (the order of the steps of a call is read from it) and replies with this status: 200 `{reply: done}`, else an error.
    Notes {
        log: Arc<Mutex<Vec<String>>>,
        status: u16,
    },
    /// Waits (the test works on the relay meanwhile) until released.
    Waits {
        started: Arc<Notify>,
        release: Arc<Notify>,
    },
}
/// What providers on the machine received as the chat (`told`), and what the relay answered to the line (`heard`: status and text).
struct Wired {
    port: Port,
    told: Kept,
    heard: Kept,
}
fn lane_runtime_line(line: Line) -> Wired {
    let (told, heard) = (Kept::default(), Kept::default());
    let (seen, listened) = (told.clone(), heard.clone());
    let router = Router::new().fallback(move |request: Request| {
        let (line, seen, listened) = (line.clone(), seen.clone(), listened.clone());
        async move {
            let (parts, data) = request.into_parts();
            assert!(
                parts
                    .extensions
                    .get::<app_core::access::Delegated>()
                    .is_some()
            );
            assert!(parts.uri.path().ends_with("/chat"), "{}", parts.uri);
            let input: Value =
                serde_json::from_slice(&to_bytes(data, 1 << 20).await.unwrap()).unwrap();
            seen.lock().unwrap().push(input.clone());
            match line {
                Line::Says(code, body) => {
                    (StatusCode::from_u16(code).unwrap(), Json(body)).into_response()
                }
                Line::Notes { log, status } => {
                    log.lock().unwrap().push("chat".into());
                    let body = if status == 200 {
                        json!({"reply": "done"})
                    } else {
                        json!({"error": "line-failed"})
                    };
                    (StatusCode::from_u16(status).unwrap(), Json(body)).into_response()
                }
                Line::Waits { started, release } => {
                    started.notify_one();
                    release.notified().await;
                    Json(json!({"reply": "late"})).into_response()
                }
                Line::Speaks => {
                    let ask = json!({"messages": [{"role": "user", "content": "Hi"}]});
                    let (code, text) = ask_relay(
                        &input["runtime"],
                        Some(input["runtime"]["token"].as_str().unwrap()),
                        None,
                        ask.to_string().into_bytes(),
                    )
                    .await
                    .unwrap();
                    listened
                        .lock()
                        .unwrap()
                        .push(json!({"status": code, "text": text}));
                    Json(json!({"reply": text})).into_response()
                }
            }
        }
    });
    Wired {
        port: Port::unchecked(router),
        told,
        heard,
    }
}
/// A request of the line to the relay named in the runtime: with this token (or none), this Host (or the real one), this body.
async fn ask_relay(
    runtime: &Value,
    token: Option<&str>,
    host: Option<&str>,
    body: Vec<u8>,
) -> std::result::Result<(u16, String), reqwest::Error> {
    let mut asked = reqwest::Client::new()
        .post(format!(
            "{}/chat/completions",
            runtime["endpoint"].as_str().unwrap()
        ))
        .header("content-type", "application/json")
        .header("x-line-secret", "line-header-value")
        .header("cookie", "sid=line-cookie");
    if let Some(token) = token {
        asked = asked.header("authorization", format!("Bearer {token}"));
    }
    if let Some(host) = host {
        asked = asked.header("host", host);
    }
    let answer = asked.body(body).send().await?;
    Ok((answer.status().as_u16(), answer.text().await?))
}

/// A request to the relay written by hand on a socket: these head lines (the length, or chunked) and these body bytes, however few; the status of
/// the answer. A relay that waits for a body it will refuse is a failure of its own (no answer in 5 s).
async fn raw_to_relay(runtime: &Value, token: &str, head: &str, body: &[u8]) -> u16 {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let address = runtime["endpoint"]
        .as_str()
        .unwrap()
        .strip_prefix("http://")
        .unwrap()
        .split('/')
        .next()
        .unwrap()
        .to_owned();
    let mut stream = tokio::net::TcpStream::connect(&address).await.unwrap();
    let request = format!(
        "POST /chat/completions HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {token}\r\n\
         Content-Type: application/json\r\nConnection: close\r\n{head}\r\n"
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    // The answer may come before the body is all sent (and the relay may close on it): what cannot be written is not the test's failure.
    let _ = stream.write_all(body).await;
    let mut answer = Vec::new();
    let read = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        let mut buffer = [0u8; 1024];
        loop {
            match stream.read(&mut buffer).await {
                Ok(0) | Err(_) => break,
                Ok(n) => answer.extend_from_slice(&buffer[..n]),
            }
            if answer.windows(2).any(|pair| pair == b"\r\n") {
                break;
            }
        }
    })
    .await;
    assert!(read.is_ok(), "no answer");
    String::from_utf8_lossy(&answer)
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .expect("a status line")
}

/// A server, a machine joined to it by the line (its transport is the server's `receive`), an agent the crew binds to it, and an app.
struct Afleet {
    server: Shared,
    app: Router,
    machine: Shared,
    sent: Kept,
    id: String,
    _roots: (Fixture, Fixture),
}
async fn afleet(port: Option<Port>) -> Afleet {
    let (server_root, server) = fleet_server();
    let (root, sent) = (Fixture::new(), Kept::default());
    let machine = joining_computer(&root, &server, &sent);
    let code = code_for(&server, "alice");
    client::begin(
        &machine,
        &source_of(Some(line_for(&server, &code)), &reads()),
    )
    .await;
    if let Some(port) = port {
        machine.set_port(port);
    }
    let id = machine.identity.id.clone();
    let crew = crew_source(&[("a1", Some(id.as_str()))]);
    server.set_crew(crew.clone());
    server.set_call_wait(std::time::Duration::from_secs(5));
    let app = routes(Some(server.clone()))
        .layer(Extension(providers().0))
        .layer(Extension(Publication::new(443, Some(ORIGIN.into()))))
        .layer(Extension(crew))
        .layer(Extension(lane_of(Ok(Some(lane())))));
    Afleet {
        server,
        app,
        machine,
        sent,
        id,
        _roots: (server_root, root),
    }
}
/// The machine's rounds, as its life does them, until this is dropped.
struct Rounds(tokio::task::JoinHandle<()>);
impl Drop for Rounds {
    fn drop(&mut self) {
        self.0.abort();
    }
}
fn rounds(af: &Afleet) -> Rounds {
    let machine = af.machine.clone();
    Rounds(tokio::spawn(async move {
        loop {
            let _ = machine.client_round().await;
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    }))
}
async fn chat_through(af: &Afleet, body: Value) -> (StatusCode, Value) {
    send(
        &af.app,
        access(true, false),
        &format!("/{}/providers/chat", af.id),
        Some(body),
    )
    .await
}
/// The commands the machine sent to the server, as the server read them.
fn sent_ops(af: &Afleet) -> Vec<String> {
    commands(&af.sent)
}
fn sent_with(af: &Afleet, op: &str) -> Vec<Value> {
    af.sent
        .lock()
        .unwrap()
        .iter()
        .map(|packet| packet["command"].clone())
        .filter(|command| command["op"] == op)
        .collect()
}
/// The request a `model` command of one part carried.
fn sent_request(command: &Value) -> Value {
    let bytes = STANDARD.decode(command["data"].as_str().unwrap()).unwrap();
    serde_json::from_slice(&bytes).unwrap()
}
/// The machine says hello once (the server sees it online), then its rounds go on in the background.
async fn up(af: &Afleet) -> Rounds {
    assert_eq!(af.machine.client_round().await.unwrap(), 0);
    rounds(af)
}

#[tokio::test]
async fn a_call_without_a_task_is_run_through_the_port_with_a_runtime_and_the_relay_and_answered_whole()
 {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let wired = lane_runtime_line(Line::Speaks);
    let af = afleet(Some(wired.port.clone())).await;
    let (relay, asked) = relay_saying(Ok(model_ok()));
    af.server.set_relay(relay);
    let _rounds = up(&af).await;
    let (status, told) = chat_through(&af, chat_body()).await;
    assert_eq!(status, StatusCode::OK, "{told}");
    // What the model said came through the relay to the line, and the line's reply is the answer of the call.
    assert_eq!(told["reply"], model_ok()["body"]);
    // Providers got the body of the call as it was queued, with a runtime: the lane the server named (kind, protocol, model), the address of a loopback
    // endpoint with no path, a token of its own; no session, which only a call with a task has.
    let bodies = wired.told.lock().unwrap().clone();
    assert_eq!(bodies.len(), 1, "{bodies:?}");
    let runtime = bodies[0]["runtime"].clone();
    let mut without = bodies[0].clone();
    without.as_object_mut().unwrap().remove("runtime");
    assert_eq!(without, chat_body());
    let mut fields: Vec<&str> = runtime
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    fields.sort_unstable();
    assert_eq!(fields, ["endpoint", "kind", "model", "protocol", "token"]);
    assert_eq!(
        (
            runtime["kind"].as_str(),
            runtime["protocol"].as_str(),
            runtime["model"].as_str()
        ),
        (Some("api"), Some("openai"), Some("m-1"))
    );
    let port = runtime["endpoint"]
        .as_str()
        .unwrap()
        .strip_prefix("http://127.0.0.1:")
        .unwrap();
    assert!(port.parse::<u16>().is_ok_and(|port| port > 0), "{runtime}");
    let local = runtime["token"].as_str().unwrap().to_owned();
    assert!(local.len() >= 32);
    // One Model, one Reply; the Model carries the session and the order's token and the line's body, nothing else of the line.
    let models = sent_with(&af, "model");
    assert_eq!(models.len(), 1, "{:?}", sent_ops(&af));
    assert_eq!(
        sent_request(&models[0]),
        json!({"messages": [{"role": "user", "content": "Hi"}]})
    );
    let order_token = models[0]["token"].as_str().unwrap().to_owned();
    assert!(
        !bodies[0].to_string().contains(&order_token),
        "the token of the call never goes to providers"
    );
    let everything = serde_json::to_string(&*af.sent.lock().unwrap()).unwrap();
    assert!(
        !everything.contains(&local),
        "the local token never goes to the server"
    );
    assert!(!everything.contains("line-header-value") && !everything.contains("line-cookie"));
    assert_eq!(asked.lock().unwrap().len(), 1);
    let replies = sent_with(&af, "reply");
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0]["status"], "ok");
    assert_eq!(replies[0]["data"]["status"], 200);
    assert!(!journal_has(&af.machine, &local) && !journal_has(&af.machine, &order_token));
    assert_eq!(held(&af.server), (0, 0, 0));
}

#[tokio::test]
async fn the_relay_takes_only_the_line_with_the_token_in_bounds_from_loopback_sends_only_the_body_and_ends_with_the_call()
 {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let (started, release) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let wired = lane_runtime_line(Line::Waits {
        started: started.clone(),
        release: release.clone(),
    });
    let af = afleet(Some(wired.port.clone())).await;
    let (relay, asked) = relay_saying(Ok(model_ok()));
    af.server.set_relay(relay);
    let _rounds = up(&af).await;
    let call = chat_through(&af, chat_body());
    let line = async {
        soon(started.notified()).await;
        let runtime = wired.told.lock().unwrap()[0]["runtime"].clone();
        let token = runtime["token"].as_str().unwrap().to_owned();
        let body = json!({"messages": [{"role": "user", "content": "line-body-text"}]})
            .to_string()
            .into_bytes();
        // No token, a wrong one, one that is only like it, a Host that is not loopback's: refused, and nothing goes out.
        let like = format!("{}~", &token[..token.len() - 1]);
        for (given, host, said) in [
            (None, None, 401),
            (Some("wrong"), None, 401),
            (Some(like.as_str()), None, 401),
            (Some(""), None, 401),
            (Some(token.as_str()), Some("evil.example"), 403),
        ] {
            let (code, _) = ask_relay(&runtime, given, host, body.clone())
                .await
                .unwrap();
            assert_eq!(code, said, "{given:?} {host:?}");
        }
        // Too much, as the length says it before a byte of the body is sent (the answer must come without it), and as a body that has no
        // length and grows past the limit; and what is not JSON.
        let too_long = format!("Content-Length: {}\r\n", machine::MAX_LINE_BODY + 1);
        assert_eq!(raw_to_relay(&runtime, &token, &too_long, &[]).await, 413);
        let mut chunked = format!("{:x}\r\n", machine::MAX_LINE_BODY + 1).into_bytes();
        chunked.extend(vec![b' '; machine::MAX_LINE_BODY + 1]);
        chunked.extend(b"\r\n0\r\n\r\n");
        assert_eq!(
            raw_to_relay(&runtime, &token, "Transfer-Encoding: chunked\r\n", &chunked).await,
            413
        );
        let (code, _) = ask_relay(&runtime, Some(&token), None, b"not json".to_vec())
            .await
            .unwrap();
        assert_eq!(code, 400);
        let get = reqwest::Client::new()
            .get(format!(
                "{}/chat/completions",
                runtime["endpoint"].as_str().unwrap()
            ))
            .header("authorization", format!("Bearer {token}"))
            .send()
            .await
            .unwrap();
        assert_eq!(get.status().as_u16(), 405);
        assert!(
            asked.lock().unwrap().is_empty(),
            "nothing of that went to the model"
        );
        assert!(sent_with(&af, "model").is_empty(), "nor to the server");
        // The one with the token: only its body goes up, whatever its headers say.
        let (code, text) = ask_relay(&runtime, Some(&token), None, body.clone())
            .await
            .unwrap();
        assert_eq!(code, 200, "{text}");
        assert_eq!(asked.lock().unwrap().len(), 1);
        let models = sent_with(&af, "model");
        assert_eq!(models.len(), 1);
        assert_eq!(
            sent_request(&models[0]),
            serde_json::from_slice::<Value>(&body).unwrap()
        );
        let everything = serde_json::to_string(&*af.sent.lock().unwrap()).unwrap();
        assert!(
            !everything.contains("line-header-value")
                && !everything.contains("line-cookie")
                && !everything.contains(&token)
        );
        // Neither the token nor what the line said is in the journal.
        assert!(!journal_has(&af.machine, &token) && !journal_has(&af.machine, "line-body-text"));
        release.notify_one();
        runtime
    };
    let ((status, told), runtime) = tokio::join!(call, line);
    assert_eq!(status, StatusCode::OK, "{told}");
    // The call is over: the relay is gone, and a request after the end is refused at the door.
    let mut refused = false;
    for _ in 0..100 {
        let token = runtime["token"].as_str().unwrap();
        if ask_relay(&runtime, Some(token), None, b"{}".to_vec())
            .await
            .is_err()
        {
            refused = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(refused, "the relay still answers after the call ended");
    assert_eq!(asked.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn only_a_whole_call_for_this_machine_is_accepted() {
    let order = |change: &dyn Fn(&mut Value)| {
        let mut order = json!({"op": "call", "order": "o-1", "machineId": "m-1", "agent": "a1", "task": null,
            "session": "s-1", "token": "t-1", "lane": {"kind": "api", "protocol": "openai", "model": "m-1"},
            "request": {"message": "Hi"}});
        change(&mut order);
        order
    };
    let got = machine::accepted(&order(&|_| {}), "m-1").unwrap();
    assert_eq!(
        (
            got.order.as_str(),
            got.session.as_str(),
            got.token.as_str(),
            got.agent.as_str(),
            got.task.clone()
        ),
        ("o-1", "s-1", "t-1", "a1", None)
    );
    assert_eq!(
        got.lane,
        fleet::Lane {
            kind: "api".into(),
            protocol: "openai".into(),
            model: Some("m-1".into())
        }
    );
    assert_eq!(got.request, json!({"message": "Hi"}));
    let with_task = machine::accepted(&order(&|o| o["task"] = json!("t-9")), "m-1").unwrap();
    assert_eq!(with_task.task.as_deref(), Some("t-9"));
    let no_model = machine::accepted(&order(&|o| o["lane"]["model"] = json!(null)), "m-1").unwrap();
    assert_eq!(no_model.lane.model, None);
    // For another machine; not a call; a field missing, empty, of the wrong kind or too long.
    assert!(machine::accepted(&order(&|_| {}), "m-2").is_none());
    assert!(machine::accepted(&order(&|o| o["op"] = json!("boxStart")), "m-1").is_none());
    for key in [
        "order",
        "session",
        "token",
        "agent",
        "lane",
        "request",
        "machineId",
    ] {
        assert!(
            machine::accepted(
                &order(&|o| {
                    o.as_object_mut().unwrap().remove(key);
                }),
                "m-1"
            )
            .is_none(),
            "{key} missing"
        );
    }
    for (key, bad) in [
        ("order", json!("")),
        ("order", json!("x".repeat(101))),
        ("session", json!("")),
        ("token", json!("")),
        ("agent", json!("")),
        ("task", json!(7)),
        ("task", json!("")),
        (
            "lane",
            json!({"kind": "", "protocol": "openai", "model": null}),
        ),
        ("lane", json!({"protocol": "openai", "model": "m"})),
        ("lane", json!({"kind": "api", "model": "m"})),
        ("lane", json!({"kind": "api", "protocol": "", "model": "m"})),
        ("lane", json!("api")),
        ("request", json!("Hi")),
        ("request", json!([1])),
    ] {
        assert!(
            machine::accepted(&order(&|o| o[key] = bad.clone()), "m-1").is_none(),
            "{key} {bad}"
        );
    }
}

#[tokio::test]
async fn a_call_with_a_task_is_refused_for_want_of_a_working_copy_and_nothing_of_it_runs() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let wired = lane_runtime_line(Line::Speaks);
    let af = afleet(Some(wired.port.clone())).await;
    let (relay, asked) = relay_saying(Ok(model_ok()));
    af.server.set_relay(relay);
    let _rounds = up(&af).await;
    let (status, told) = chat_through(&af, chat_for_task("t-1", None)).await;
    assert_eq!(
        (status, told["error"].as_str()),
        (StatusCode::SERVICE_UNAVAILABLE, Some("workspace-not-ready")),
        "{told}"
    );
    assert!(
        wired.told.lock().unwrap().is_empty(),
        "providers was not asked"
    );
    assert!(asked.lock().unwrap().is_empty());
    let ops = sent_ops(&af);
    assert!(
        !ops.iter()
            .any(|op| matches!(op.as_str(), "fetch" | "model" | "package")),
        "{ops:?}"
    );
    assert_eq!(sent_with(&af, "reply")[0]["status"], "refused");
    assert_eq!(held(&af.server), (0, 0, 0));
}

#[tokio::test]
async fn a_machine_that_has_no_port_refuses_runtime_not_ready_and_a_line_that_fails_is_passed_on_as_it_said_it()
 {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let af = afleet(None).await;
    let _rounds = up(&af).await;
    let (status, told) = chat_through(&af, chat_body()).await;
    assert_eq!(
        (status, told["error"].as_str()),
        (StatusCode::SERVICE_UNAVAILABLE, Some("runtime-not-ready")),
        "{told}"
    );
    drop(_rounds);
    // A line that fails says what it says: the status and the body go up as they are, as a refused reply.
    let wired = lane_runtime_line(Line::Says(409, json!({"error": "busy-line"})));
    af.machine.set_port(wired.port.clone());
    let _rounds = rounds(&af);
    let (status, told) = chat_through(&af, chat_body()).await;
    assert_eq!(
        (status, told["error"].as_str()),
        (StatusCode::CONFLICT, Some("busy-line")),
        "{told}"
    );
    // More than a reply may carry is said so by the machine itself, and the call ends at once.
    let big = lane_runtime_line(Line::Says(
        200,
        json!({"reply": "x".repeat(super::fleet::MAX_BYTES)}),
    ));
    af.machine.set_port(big.port.clone());
    let (status, told) = chat_through(&af, chat_body()).await;
    assert_eq!(
        (status, told["error"].as_str()),
        (StatusCode::BAD_GATEWAY, Some("reply-too-large")),
        "{told}"
    );
    assert_eq!(held(&af.server), (0, 0, 0));
}

#[tokio::test]
async fn an_answer_of_the_server_that_is_not_a_final_status_is_502_bad_model_answer_to_the_line() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    for status in [101u64, 199] {
        let wired = lane_runtime_line(Line::Speaks);
        let af = afleet(Some(wired.port.clone())).await;
        let (relay, _) = relay_saying(Ok(
            json!({"status": status, "contentType": "application/json", "body": "{}"}),
        ));
        af.server.set_relay(relay);
        let _rounds = up(&af).await;
        let (code, told) = chat_through(&af, chat_body()).await;
        assert_eq!(code, StatusCode::OK, "{told}");
        let heard = wired.heard.lock().unwrap().clone();
        assert_eq!(heard.len(), 1, "{heard:?}");
        assert_eq!(heard[0]["status"], 502, "{status}: {heard:?}");
        assert!(
            heard[0]["text"]
                .as_str()
                .unwrap()
                .contains("bad-model-answer"),
            "{heard:?}"
        );
    }
}

#[tokio::test]
async fn the_relay_takes_the_token_as_a_bearer_or_as_x_api_key_on_both_paths_and_a_wrong_one_in_either_is_401()
 {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let (started, release) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let wired = lane_runtime_line(Line::Waits {
        started: started.clone(),
        release: release.clone(),
    });
    let af = afleet(Some(wired.port.clone())).await;
    let (relay, asked) = relay_saying(Ok(model_ok()));
    af.server.set_relay(relay);
    let _rounds = up(&af).await;
    let call = chat_through(&af, chat_body());
    let line = async {
        soon(started.notified()).await;
        let runtime = wired.told.lock().unwrap()[0]["runtime"].clone();
        let endpoint = runtime["endpoint"].as_str().unwrap().to_owned();
        let token = runtime["token"].as_str().unwrap().to_owned();
        let bearer = format!("Bearer {token}");
        // The openai line posts /chat/completions with a bearer; the anthropic one posts /v1/messages with x-api-key.
        /// The path, the headers and the status they get.
        type Case<'a> = (&'a str, Vec<(&'a str, &'a str)>, u16);
        let cases: [Case; 13] = [
            ("/chat/completions", vec![("authorization", &bearer)], 200),
            ("/v1/messages", vec![("x-api-key", &token)], 200),
            (
                "/v1/messages",
                vec![("authorization", &bearer), ("x-api-key", &token)],
                200,
            ),
            ("/v1/messages", vec![("x-api-key", "wrong")], 401),
            ("/v1/messages", vec![("x-api-key", "")], 401),
            (
                "/chat/completions",
                vec![("authorization", "Bearer wrong")],
                401,
            ),
            ("/chat/completions", vec![("authorization", &token)], 401),
            (
                "/v1/messages",
                vec![("authorization", &bearer), ("x-api-key", "wrong")],
                401,
            ),
            (
                "/v1/messages",
                vec![("authorization", "Bearer wrong"), ("x-api-key", &token)],
                401,
            ),
            ("/v1/messages", vec![], 401),
            // Not a request of the model: the server would count it as one.
            ("/api/show", vec![("authorization", &bearer)], 404),
            (
                "/v1/chat/completions",
                vec![("authorization", &bearer)],
                404,
            ),
            ("/messages", vec![("x-api-key", &token)], 404),
        ];
        for (path, headers, expected) in cases {
            let mut request = reqwest::Client::new()
                .post(format!("{endpoint}{path}"))
                .header("content-type", "application/json");
            for (name, value) in &headers {
                request = request.header(*name, *value);
            }
            let answer = request.body("{}").send().await.unwrap();
            assert_eq!(answer.status().as_u16(), expected, "{path} {headers:?}");
        }
        assert_eq!(asked.lock().unwrap().len(), 3);
        assert_eq!(sent_with(&af, "model").len(), 3);
        release.notify_one();
    };
    let ((status, told), ()) = tokio::join!(call, line);
    assert_eq!(status, StatusCode::OK, "{told}");
}
