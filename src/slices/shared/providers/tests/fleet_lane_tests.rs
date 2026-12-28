//! F69 P1: `fleet_lane` tells a fleet machine whether an agent's line may run there and with what model, from the
//! crew of this server alone. A profile that signs in has no lane (its sign-in files stay on this server); a sealed
//! point of the runtime has one, and nothing of its address or key is in the answer.
use super::*;

const KEY: &str = "sk-fleet-key-12345";

/// A bridge whose model is the test's: a profile added with a key is checked there, not over the network.
fn bridge() -> Shared {
    Arc::new(Bridge::with_runtime(runtime::Runtime::with_test_mock(
        Arc::new(|_| {
            Box::pin(async {
                Some(runtime::gateway::MockRes {
                    status: 200,
                    content_type: "application/json".into(),
                    chunks: vec![
                        json!({"choices":[{"message":{"content": "OK"}}]})
                            .to_string()
                            .into_bytes(),
                    ],
                })
            })
        }),
    )))
}

#[tokio::test]
async fn a_sealed_profile_has_a_lane_with_its_model_and_one_that_signs_in_has_none() {
    if own_process("HORNHOOF_FLEET_LANE").is_none() {
        return;
    }
    let app = bridge();
    let sealed = add(
        &app,
        json!({"action":"add","kind":"api","key":KEY,"name":"Fixture"}),
    )
    .await;
    // The agent's subscription names a fleet machine: where the line runs is not what is asked here.
    let far = "cd".repeat(32);
    let crew = json!({
        "members": [
            {"id": "mira", "kind": "agent", "subscriptionId": "s1"},
            {"id": "lev", "kind": "agent", "subscriptionId": "s2"},
            {"id": "gone", "kind": "agent", "subscriptionId": "s1", "excluded": "2026-01-01"},
            {"id": "nobody", "kind": "agent"},
        ],
        "subscriptions": [
            {"id": "s1", "provider": "OpenAI", "machineId": far, "profileId": sealed, "enabled": true},
            {"id": "s2", "provider": "OpenAI", "machineId": far, "profileId": "main", "enabled": true},
        ]
    });
    let ask = |agent: &str| fleet::lane(&crew, agent, None, None, &runtime::Runtime::default());

    let answer = ask("mira");
    let lane = &answer["lane"];
    assert_eq!(lane["kind"], "api", "{answer}");
    assert_eq!(lane["protocol"], "openai", "{answer}");
    assert!(
        lane["model"].as_str().is_some_and(|m| !m.is_empty()),
        "{answer}"
    );
    let mut keys: Vec<_> = lane.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    assert_eq!(keys, ["kind", "model", "protocol"], "{answer}");
    let text = answer.to_string();
    assert!(!text.contains(KEY) && !text.contains("http"), "{text}");

    // A profile that signs in, an excluded agent, an agent with no subscription and one the crew lacks: none.
    for agent in ["lev", "gone", "nobody", "stranger"] {
        assert_eq!(ask(agent), json!({ "lane": null }), "{agent}");
    }
}

/// F69: the letter for a fleet machine names its files with the command that takes each (`attachments::taken`):
/// `{lane, message}`. A file the agent may not have refuses it:
/// `{refused: {code: "attachments_unsupported", error}}`. With no file line the answer is as before; an agent with
/// no lane is told `lane: null` and no file is read; a `message` that is no string is bad input.
#[tokio::test]
async fn a_fleet_lane_tells_how_a_letters_files_are_taken() {
    if own_process("HORNHOOF_FLEET_LANE_FILES").is_none() {
        return;
    }
    attachments::tests::stand_in_with(attachments::tests::fleet_media);
    let asked = || attachments::tests::ASKED.load(std::sync::atomic::Ordering::SeqCst);
    let app = bridge();
    let sealed = add(
        &app,
        json!({"action":"add","kind":"api","key":KEY,"name":"Fixture"}),
    )
    .await;
    let crew = json!({
        "members": [{"id": "mira", "kind": "agent", "subscriptionId": "s1"}],
        "subscriptions": [
            {"id": "s1", "provider": "OpenAI", "machineId": "cd".repeat(32), "profileId": sealed, "enabled": true},
        ]
    });
    let ask =
        |agent: &str, message: Option<&str>| fleet::lane(&crew, agent, message, None, &app.runtime);
    let line = |id: &str| format!("[[hh-file:{id}:12:text/plain:notes.txt]]");
    let file = line(attachments::tests::FOREIGN);
    let letter = format!("Посмотри файл\n{file}");

    assert_eq!(
        ask("mira", Some(&letter)),
        json!({"refused": {"code": "attachments_unsupported", "error": attachments::UNAVAILABLE}})
    );
    let before = asked();
    assert_eq!(ask("stranger", Some(&letter)), json!({ "lane": null }));
    assert_eq!(asked(), before, "a file was read for an agent with no lane");

    // A file line that does not end the letter is text, as names_files reads it.
    let quoted = format!("{file}\nчто это за строка?");
    for message in [Some("без файла"), Some(quoted.as_str()), None] {
        assert!(
            ask("mira", message)["lane"]["model"].is_string(),
            "{message:?}"
        );
    }
    let plain = ask("mira", Some("без файла"));
    assert_eq!(
        plain.as_object().unwrap().keys().collect::<Vec<_>>(),
        ["lane"]
    );

    let id = attachments::tests::NOTES;
    let answer = ask("mira", Some(&format!("Посмотри\n{}", line(id))));
    assert!(answer["lane"]["model"].is_string(), "{answer}");
    let message = answer["message"].as_str().unwrap();
    assert!(
        message.starts_with("Посмотри\n\nAttached file \"заметки.txt\""),
        "{message}"
    );
    assert!(message.contains(&format!("/get?id={id}")), "{message}");
    // A machine on its own profile is given the same text.
    let shown = format!("Посмотри\n{}", line(id));
    let told = attachments::for_machine("mira", &shown, Some(&shown));
    assert_eq!(told["message"], answer["message"]);
    assert_eq!(told["displayMessage"], "Посмотри");
    assert_eq!(
        attachments::for_machine("mira", &letter, None),
        json!({"refused": {"error": attachments::UNAVAILABLE}})
    );
    assert_eq!(
        attachments::for_machine("mira", "без файла", None),
        json!({})
    );

    let handle = super::super::super::operations::handle;
    let machines = app_core::access::Principal {
        id: "machines".into(),
        name: String::new(),
        email: String::new(),
        owner: false,
    };
    for bad in [json!(7), Value::Null, json!(["письмо"])] {
        assert!(
            matches!(
                handle(
                    &machines,
                    "fleet_lane",
                    json!({"agent": "mira", "message": bad})
                ),
                Err(app_platform::operations::OperationError::Invalid("message"))
            ),
            "{bad}"
        );
    }
}

// ---- a repeat of a letter (`request: {id}`) is not paid for again -------------------------------

/// The crew of the repeat tests: `mira` and `bo` on the sealed profile, `lev` on "Main", which has no lane.
fn repeat_crew(sealed: &str) -> Value {
    let far = "cd".repeat(32);
    json!({
        "members": [
            {"id": "mira", "kind": "agent", "subscriptionId": "s1"},
            {"id": "bo", "kind": "agent", "subscriptionId": "s1"},
            {"id": "lev", "kind": "agent", "subscriptionId": "s2"},
        ],
        "subscriptions": [
            {"id": "s1", "provider": "OpenAI", "machineId": far, "profileId": sealed, "enabled": true},
            {"id": "s2", "provider": "OpenAI", "machineId": far, "profileId": "main", "enabled": true},
        ]
    })
}

async fn sealed_profile(app: &Shared) -> String {
    add(
        app,
        json!({"action":"add","kind":"api","key":KEY,"name":"Fixture"}),
    )
    .await
}

/// `fleet_lane` of a letter with a request id, kept where `replays` keeps.
fn asked_lane(
    app: &Shared,
    replays: &replay::Replays,
    crew: &Value,
    agent: &str,
    id: &str,
    message: Option<&str>,
) -> Value {
    let asked = fleet::Asked { replays, id };
    fleet::lane(crew, agent, message, Some(asked), &app.runtime)
}

fn done(
    replays: &replay::Replays,
    crew: &Value,
    agent: &str,
    id: &str,
    reply: Option<&str>,
) -> Value {
    fleet::done(crew, agent, &fleet::Asked { replays, id }, reply)
}

fn refused_code(answer: &Value) -> &str {
    answer["refused"]["code"].as_str().unwrap_or_default()
}

#[tokio::test]
async fn a_repeat_of_a_fleet_letter_gets_the_kept_reply_and_is_not_paid_again() {
    if own_process("HORNHOOF_FLEET_REPEAT").is_none() {
        return;
    }
    attachments::tests::stand_in_with(attachments::tests::fleet_media);
    let app = bridge();
    let sealed = sealed_profile(&app).await;
    let crew = repeat_crew(&sealed);
    let kept = replay::Replays::default();
    let one = "r1";
    let ask =
        |agent: &str, request, message| asked_lane(&app, &kept, &crew, agent, request, message);

    assert!(ask("mira", one, None)["lane"]["model"].is_string());
    // Given and not yet answered: the outcome is unknown, also to a server started anew.
    let again = replay::Replays::default();
    let unknown = asked_lane(&app, &again, &crew, "mira", one, None);
    assert_eq!(refused_code(&unknown), "outcome_unknown", "{unknown}");
    assert_eq!(unknown["refused"]["error"], replay::UNKNOWN.1);

    assert_eq!(
        done(&kept, &crew, "mira", one, Some("paid answer")),
        json!({"kept": true})
    );
    // The reply; no file of the letter is looked at.
    let letter = format!(
        "Посмотри\n[[hh-file:{}:12:text/plain:a.txt]]",
        "a".repeat(32)
    );
    for message in [None, Some(letter.as_str())] {
        assert_eq!(ask("mira", one, message), json!({"reply": "paid answer"}));
    }
    assert_eq!(
        attachments::tests::ASKED.load(std::sync::atomic::Ordering::SeqCst),
        0
    );
    // Another agent's request is not that letter.
    assert!(ask("bo", one, None)["lane"].is_object());
    assert!(ask("mira", "r2", None)["lane"].is_object());
    // A call with no reply takes no kept reply away, and a second reply does not replace the first.
    assert_eq!(
        done(&kept, &crew, "mira", one, None),
        json!({"kept": false})
    );
    done(&kept, &crew, "mira", one, Some("another"));
    assert_eq!(ask("mira", one, None), json!({"reply": "paid answer"}));
}

/// The answer of a turn can come after its agent was moved to another profile and computer: it settles the
/// attempt that was sent, under the profile it was sent to.
#[tokio::test]
async fn a_late_reply_of_a_moved_agent_settles_the_attempt_that_was_sent() {
    if own_process("HORNHOOF_FLEET_MOVED").is_none() {
        return;
    }
    let app = bridge();
    let first = sealed_profile(&app).await;
    let second = add(
        &app,
        json!({"action":"add","kind":"api","key":KEY,"name":"Second"}),
    )
    .await;
    let kept = replay::Replays::default();
    let given = asked_lane(&app, &kept, &repeat_crew(&first), "mira", "r1", None);
    assert!(given["lane"].is_object(), "{given}");

    let moved = repeat_crew(&second);
    done(&kept, &moved, "mira", "r1", Some("late answer"));

    let sent = replay::key(&first, "mira", "r1");
    let record = kept.record(&sent, &replay::Letter::default());
    assert!(matches!(record, replay::Record::Reply(reply) if reply == "late answer"));
}

#[tokio::test]
async fn a_fleet_turn_with_no_reply_stays_marked_until_it_is_freed() {
    if own_process("HORNHOOF_FLEET_MARK").is_none() {
        return;
    }
    let app = bridge();
    let sealed = sealed_profile(&app).await;
    let crew = repeat_crew(&sealed);
    let kept = replay::Replays::default();
    let one = "r1";
    let ask = || asked_lane(&app, &kept, &crew, "mira", one, None);

    assert!(ask()["lane"].is_object());
    assert_eq!(refused_code(&ask()), "outcome_unknown");
    assert_eq!(
        done(&kept, &crew, "mira", one, None),
        json!({"kept": false})
    );
    assert!(ask()["lane"].is_object(), "freed");
    // A reply past the bounds of a reply is not kept, and the mark stays.
    let long = "x".repeat(runtime::filters::REPLY_BYTES + 1);
    assert_eq!(
        done(&kept, &crew, "mira", one, Some(&long)),
        json!({"kept": false})
    );
    assert_eq!(refused_code(&ask()), "outcome_unknown");
    // An agent with no profile has nothing to keep.
    assert_eq!(
        done(&kept, &crew, "stranger", one, Some("x")),
        json!({"kept": false})
    );
}

#[tokio::test]
async fn a_refusal_of_a_fleet_lane_leaves_no_mark() {
    if own_process("HORNHOOF_FLEET_UNMARKED").is_none() {
        return;
    }
    attachments::tests::stand_in_with(attachments::tests::fleet_media);
    let app = bridge();
    let sealed = sealed_profile(&app).await;
    let crew = repeat_crew(&sealed);
    let kept = replay::Replays::default();
    let ask = |agent: &str, id: &str, message| asked_lane(&app, &kept, &crew, agent, id, message);
    // No lane at all.
    for _ in 0..2 {
        assert_eq!(ask("lev", "r1", None), json!({ "lane": null }));
    }
    // A file the line does not get.
    let letter = format!(
        "Посмотри\n[[hh-file:{}:12:text/plain:a.txt]]",
        "a".repeat(32)
    );
    for _ in 0..2 {
        assert_eq!(
            refused_code(&ask("mira", "r2", Some(&letter))),
            "attachments_unsupported"
        );
    }
    assert!(ask("mira", "r2", None)["lane"].is_object());
}

#[tokio::test]
async fn a_mark_that_cannot_be_written_gives_no_lane() {
    if own_process("HORNHOOF_FLEET_UNWRITABLE").is_none() {
        return;
    }
    let app = bridge();
    let sealed = sealed_profile(&app).await;
    let crew = repeat_crew(&sealed);
    let folder = super::super::super::resources().temp("fleet-mark").unwrap();
    fs::write(
        folder.path().join("replies"),
        b"a file where the folder should be",
    )
    .unwrap();
    let kept = replay::Replays::in_dir(folder.try_clone().unwrap());
    let answer = asked_lane(&app, &kept, &crew, "mira", "r1", None);
    assert_eq!(refused_code(&answer), "unavailable", "{answer}");
}

/// A chat of this server and a fleet machine keep a letter under one key: the agent may have moved between them.
#[tokio::test]
async fn a_chat_of_the_server_and_a_fleet_machine_share_a_letters_outcome() {
    if own_process("HORNHOOF_FLEET_SHARED").is_none() {
        return;
    }
    let app = bridge();
    let sealed = sealed_profile(&app).await;
    let crew = repeat_crew(&sealed);
    let kept = replay::Replays::default();
    // Answered by a chat, as `begin_replay` keeps it: one of a task's work turn is another letter.
    for (id, task, turn) in [("r1", None, None), ("r3", Some("t1"), Some("work"))] {
        let replay::Begin::Fresh(mut guard) = app.replays.begin_letter(
            replay::key(&sealed, "mira", id),
            replay::Letter::of(task, turn),
        ) else {
            panic!("fresh")
        };
        guard.finish("the chat's reply");
    }
    assert_eq!(
        asked_lane(&app, &kept, &crew, "mira", "r1", None),
        json!({"reply": "the chat's reply"})
    );
    let other = asked_lane(&app, &kept, &crew, "mira", "r3", None);
    assert_eq!(refused_code(&other), "request_mismatch", "{other}");
    assert_eq!(other["refused"]["error"], replay::MISMATCH.1);
    // Given to a machine and not answered: a chat of this server says the same, and asks no model.
    assert!(asked_lane(&app, &kept, &crew, "mira", "r2", None)["lane"].is_object());
    let request = json!({"expectedProfile": sealed, "agentId": "mira", "message": "hello", "requestId": "r2"});
    let response = chat_reply(State(app.clone()), Body::from(request.to_string())).await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let body = axum::body::to_bytes(response.into_body(), MAX_BODY)
        .await
        .unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap(),
        json!({"error": replay::UNKNOWN.1, "code": "outcome_unknown"})
    );
}

#[test]
fn the_operations_take_a_request_id_by_the_rules_of_a_chat() {
    let handle = super::super::super::operations::handle;
    let machines = app_core::access::Principal {
        id: "machines".into(),
        name: String::new(),
        email: String::new(),
        owner: false,
    };
    let bad = [
        json!(null),
        json!("r1"),
        json!({}),
        json!({"id": ""}),
        json!({"id": "a\u{7}"}),
        json!({"id": "a".repeat(81)}),
        json!({"id": "r1", "task": ""}),
        json!({"id": "r1", "task": 7}),
    ];
    for request in bad {
        for op in ["fleet_lane", "fleet_done"] {
            assert!(
                matches!(
                    handle(&machines, op, json!({"agent": "mira", "request": request})),
                    Err(app_platform::operations::OperationError::Invalid("request"))
                ),
                "{op} {request}"
            );
        }
    }
    for (input, field) in [
        (json!({"agent": "mira"}), "request"),
        (
            json!({"agent": "mira", "request": {"id": "r1"}, "reply": 7}),
            "reply",
        ),
    ] {
        assert!(
            matches!(
                handle(&machines, "fleet_done", input),
                Err(app_platform::operations::OperationError::Invalid(name)) if name == field
            ),
            "{field}"
        );
    }
}

/// F69: a call with no reply, as for an order the machine never got, frees its own letter and no other.
#[tokio::test]
async fn a_call_with_no_reply_frees_its_own_letter_only() {
    if own_process("HORNHOOF_FLEET_FREED").is_none() {
        return;
    }
    let app = bridge();
    let sealed = sealed_profile(&app).await;
    let crew = repeat_crew(&sealed);
    let kept = replay::Replays::default();
    let one = "r1";
    let ask = || asked_lane(&app, &kept, &crew, "mira", one, None);
    assert!(ask()["lane"].is_object());
    // Another number is not that letter.
    done(&kept, &crew, "mira", "r2", None);
    assert_eq!(refused_code(&ask()), "outcome_unknown");
    assert_eq!(
        done(&kept, &crew, "mira", one, None),
        json!({"kept": false})
    );
    assert!(ask()["lane"].is_object(), "no mark is left");
}
