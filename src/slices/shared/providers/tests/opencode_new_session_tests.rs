//! F45 (K14): an OpenCode line sends only what its session has not seen (the hub's marks). When the session is
//! opened again with no checkpoint to restore, it has seen nothing, and the turn must carry the whole history.
use super::*;
use std::sync::Mutex as StdMutex;

/// Removes every sealed checkpoint under `dir` (the files of the `archives` folders).
fn forget_checkpoints(dir: &Path, below_archives: bool) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let archives = below_archives || entry.file_name() == "archives";
            forget_checkpoints(&path, archives);
        } else if below_archives {
            fs::remove_file(&path).unwrap();
        }
    }
}

#[tokio::test]
async fn a_session_opened_new_gets_the_whole_history_and_the_next_turn_only_what_is_new() {
    let Some(root) = own_process("HORNHOOF_OPENCODE_NEW_SESSION") else {
        return;
    };
    let last = Arc::new(StdMutex::new(String::new()));
    let seen = last.clone();
    let app: Shared = Arc::new(Bridge::with_runtime(runtime::Runtime::with_test_mock(
        Arc::new(move |req| {
            let seen = seen.clone();
            Box::pin(async move {
                let body = String::from_utf8_lossy(&req.body).to_string();
                if !body.contains("Reply OK.") {
                    *seen.lock().unwrap() = body;
                }
                Some(runtime::gateway::MockRes {
                    status: 200,
                    content_type: "application/json".into(),
                    chunks: vec![
                        json!({"choices":[{"message":{"content": "OpenCode answered"}}]})
                            .to_string()
                            .into_bytes(),
                    ],
                })
            })
        }),
    )));
    let id = add(
        &app,
        json!({"action":"add","kind":"api","key":"test","name":"Fixture"}),
    )
    .await;
    let say = |message: &str, history: Value| {
        let (app, id) = (app.clone(), id.clone());
        let req = json!({
            "expectedProfile": id, "agentId": "hugo", "message": message, "history": history,
        });
        async move {
            decoded(chat_reply(State(app), Body::from(req.to_string())).await).await["reply"]
                .as_str()
                .unwrap()
                .to_owned()
        }
    };
    let sent = || last.lock().unwrap().clone();

    // Turn 1 says the control word; the session answers. Its file line reaches the session as a note.
    let first = format!(
        "Control word ALBATROSS-42\n\n[[hh-file:{}:5:image/png:a.png]]",
        "a".repeat(32)
    );
    let r1 = say(&first, json!([])).await;
    let h1 = json!([
        {"role": "user", "text": first},
        {"role": "assistant", "text": r1},
    ]);
    // The same session goes on: only what is new is sent (the hub has seen turn 1).
    let r2 = say("Second", h1).await;
    assert!(!sent().contains("ALBATROSS-42"), "{}", sent());

    // The line is closed and its checkpoint is gone: the next session starts empty.
    app.runtime.forget_agent("hugo").await;
    forget_checkpoints(&root.join("private"), false);
    let h2 = json!([
        {"role": "user", "text": "Control word ALBATROSS-42"},
        {"role": "assistant", "text": r1},
        {"role": "user", "text": "Second"},
        {"role": "assistant", "text": r2},
    ]);
    let r3 = say("Third", h2.clone()).await;
    let body = sent();
    assert!(body.contains("Third"), "{body}");
    assert!(
        body.contains("ALBATROSS-42"),
        "a session opened new was sent only the last turn: {body}"
    );

    // And the one after it, in the same session, only what is new again.
    let mut h3 = h2.as_array().unwrap().clone();
    h3.push(json!({"role": "user", "text": "Third"}));
    h3.push(json!({"role": "assistant", "text": r3}));
    let r4 = say("Fourth", json!(h3.clone())).await;
    let body = sent();
    assert!(body.contains("Fourth"), "{body}");
    assert!(!body.contains("ALBATROSS-42"), "{body}");

    // The line opened (its terminal, or a first turn cut off) and closed before any message: it still has
    // seen nothing.
    app.runtime.forget_agent("hugo").await;
    forget_checkpoints(&root.join("private"), false);
    let target = profiles::target(Some(&id)).unwrap();
    app.runtime
        .call(&target, "hugo", "open", json!({}))
        .await
        .unwrap();
    app.runtime.shutdown().await;
    h3.push(json!({"role": "user", "text": "Fourth"}));
    h3.push(json!({"role": "assistant", "text": r4}));
    say("Fifth", json!(h3)).await;
    let body = sent();
    assert!(body.contains("Fifth"), "{body}");
    assert!(body.contains("ALBATROSS-42"), "{body}");
}
