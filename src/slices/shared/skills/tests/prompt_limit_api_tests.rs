// F06: one agent, one request on the real routes. A save over the limit on one agent's skill blocks is refused whole,
// and the page's `/prompt` and the server's own compile (schedules, inbox) answer the same text, or the same refusal.
fn body(name: &str, agent: &str, revision: u64, blocks: usize) -> Value {
    let blocks: Vec<Value> = (0..blocks)
        .map(|i| json!({ "id": format!("b{i}"), "title": format!("Rule {i}"), "text": "x".repeat(4000), "enabled": true }))
        .collect();
    json!({
        "expectedRevision": revision,
        "skill": {
            "name": name,
            "agentId": agent,
            "enabled": true,
            "signal": { "blockId": "sig-task-blocked", "enabled": true },
            "condition": { "blockId": "cond-always", "enabled": true },
            "action": { "blockId": "act-escalate-blocker", "enabled": true },
            "constraints": [{ "blockId": "cst-captain-approval", "enabled": true }],
            "instructionBlocks": blocks,
        }
    })
}

async fn send(
    app: &Router,
    method: &str,
    uri: &str,
    payload: Option<Value>,
) -> (StatusCode, Value) {
    let (kind, bytes) = payload.map_or(("text/plain", String::new()), |v| {
        ("application/json", v.to_string())
    });
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", kind)
        .body(Body::from(bytes))
        .unwrap();
    req.extensions_mut().insert(access(true, true));
    let resp = app.clone().oneshot(req).await.unwrap();
    (resp.status(), read_json(resp).await)
}

#[tokio::test]
async fn a_save_over_the_agents_limit_is_refused_whole_and_other_agents_are_free() {
    let dir = TempDir::new("limit");
    let app = test_router(&dir, Arc::new(AtomicBool::new(false)));

    let (status, first) = send(&app, "POST", "/skills", Some(body("First", "mira", 0, 2))).await;
    assert_eq!(status, StatusCode::CREATED, "{first}");

    let (status, refused) = send(&app, "POST", "/skills", Some(body("Second", "mira", 1, 2))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
    let (_, state) = send(&app, "GET", "/", None).await;
    assert_eq!(state["revision"], 1);
    assert_eq!(state["skills"].as_array().unwrap().len(), 1);

    let (status, free) = send(&app, "POST", "/skills", Some(body("Third", "tech", 1, 2))).await;
    assert_eq!(status, StatusCode::CREATED, "{free}");
    let third = free["skill"]["id"].as_str().unwrap().to_string();

    // Moving that skill to the full agent is a save too.
    let (status, moved) = send(
        &app,
        "PUT",
        &format!("/skills/{third}"),
        Some(body("Third", "mira", 2, 2)),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{moved}");

    for lang in ["en", "ru", "pt-BR"] {
        let (status, prompt) = send(
            &app,
            "GET",
            &format!("/prompt?agentId=mira&lang={lang}"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{lang}");
        let text = prompt["compiledText"].as_str().unwrap();
        assert!(
            text.encode_utf16().count() <= model::MAX_AGENT_PROMPT_UNITS,
            "{lang}"
        );
    }
}

#[tokio::test]
async fn a_store_over_the_limit_is_refused_by_the_prompt_route_as_by_the_server_compile() {
    let dir = TempDir::new("limit-legacy");
    let app = test_router(&dir, Arc::new(AtomicBool::new(false)));
    let (status, _) = send(&app, "POST", "/skills", Some(body("First", "mira", 0, 2))).await;
    assert_eq!(status, StatusCode::CREATED);

    // A store written before the limit: a second skill of the same agent that the save route would refuse today.
    let store = dir.store();
    let mut saved = load_store(&store).unwrap();
    let mut second = saved.skills[0].clone();
    second.id = "sk-legacy".into();
    saved.skills.push(second);
    save_store(&store, &saved).unwrap();

    let (status, refused) = send(&app, "GET", "/prompt?agentId=mira&lang=en", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
    assert!(refused["error"].as_str().unwrap().contains("не помещаются"));
    let (status, _) = send(&app, "GET", "/prompt?agentId=tech&lang=en", None).await;
    assert_eq!(status, StatusCode::OK, "another agent is not touched");
}

#[tokio::test]
async fn the_page_gets_the_text_the_server_compiles_for_the_same_agent_and_language() {
    let dir = TempDir::new("same-text");
    let app = test_router(&dir, Arc::new(AtomicBool::new(false)));
    let mut first = body("First", "mira", 0, 1);
    first["skill"]["customInstruction"] = json!("Keep it short.");
    let (status, _) = send(&app, "POST", "/skills", Some(first)).await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = send(&app, "POST", "/skills", Some(body("Second", "tech", 1, 1))).await;
    assert_eq!(status, StatusCode::CREATED);

    // The server's own compile (`instructions.rs`) is this same function on this same store, in its own test.
    let saved = load_store(&dir.store()).unwrap();
    for (agent, lang) in [
        ("mira", "en"),
        ("mira", "ru"),
        ("mira", "pt-BR"),
        ("tech", "ru"),
        ("nobody", "en"),
    ] {
        let (_, prompt) = send(
            &app,
            "GET",
            &format!("/prompt?agentId={agent}&lang={lang}"),
            None,
        )
        .await;
        let server = compile_prompt_checked(&saved.skills, agent, Lang::parse(Some(lang))).unwrap();
        assert_eq!(
            prompt["compiledText"].as_str().unwrap(),
            server.compiled_text,
            "{agent} {lang}"
        );
    }
    let (_, mira) = send(&app, "GET", "/prompt?agentId=mira&lang=ru", None).await;
    assert!(
        mira["compiledText"]
            .as_str()
            .unwrap()
            .contains("Собственная инструкция: Keep it short.")
    );
}
