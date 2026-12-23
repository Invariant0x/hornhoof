//! Dispatch against the real compilers of the slices in this build. The platform's own tests use
//! stand-in compilers; what the crew, skills and routines slices put into an order is checked here.
use super::*;
use app_platform::{
    catalog,
    work::{
        Dispatch, pause_test_guard,
        testing::{TempStore, sample_crew},
    },
};
use axum::{Json, Router, routing::post};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

/// Whether the build has the instruction compilers a check needs. A selective build (APP_SLICE) may leave out a slice
/// it did not select: the check is skipped and says so. A slice that is built (every slice in the full build, the
/// selected ones in a selective build) and lost its compiler fails: a silent pass would hide the loss.
fn compilers(ids: &[&str]) -> bool {
    let selected = |id: &str| {
        option_env!("APP_SLICE").is_none_or(|selection| selection.split(',').any(|s| s == id))
    };
    let missing: Vec<&str> = ids
        .iter()
        .copied()
        .filter(|id| catalog::get().instruction_compiler(id).is_none())
        .collect();
    for id in &missing {
        assert!(
            !selected(id),
            "the build of {id} lost its instruction compiler"
        );
    }
    if !missing.is_empty() {
        eprintln!("skipped: {missing:?} are not in this selective build");
    }
    missing.is_empty()
}

fn capture() -> (Router, Arc<Mutex<Vec<Value>>>) {
    let captured = Arc::new(Mutex::new(Vec::<Value>::new()));
    let cap = captured.clone();
    let router = Router::new().route(
        "/api/shared/providers/chat",
        post(move |Json(body): Json<Value>| {
            let cap = cap.clone();
            async move {
                cap.lock().unwrap().push(body);
                Json(json!({ "reply": "ok" }))
            }
        }),
    );
    (router, captured)
}

#[test]
fn compilers_are_listed_workspace_before_worlds() {
    // The order of the catalog is the order the platform composes an order in: a world's character
    // follows the workspace skills.
    install_catalog();
    let ids: Vec<&str> = catalog::get()
        .instruction_compilers()
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    let mut sorted = ids.clone();
    sorted.sort_by_key(|id| (id.starts_with("directions/"), *id));
    assert_eq!(ids, sorted);
    compilers(&["shared/crew"]);
}

#[tokio::test]
async fn a_crew_prompt_over_the_bound_fails_before_charging() {
    let _guard = pause_test_guard().await;
    install_catalog();
    if !compilers(&["shared/crew"]) {
        return;
    }
    let tmp = TempStore::new();
    let mut over = sample_crew(true);
    over["members"][1]["prompt"] = json!("p".repeat(8001));
    tmp.write_crew(over);
    let (router, captured) = capture();
    let dispatch = Dispatch::for_test(router, tmp.store.clone());
    let worker = dispatch.staff().unwrap()[0].clone();
    assert_eq!(
        dispatch
            .ask(&worker.id, &worker.binding, "Check status")
            .await
            .unwrap_err(),
        axum::http::StatusCode::UNPROCESSABLE_ENTITY
    );
    assert!(captured.lock().unwrap().is_empty());
}

#[tokio::test]
async fn the_published_character_follows_the_work_instructions_and_never_reaches_humans() {
    use app_core::character::{Character, publish};
    const ID: &str = "agent-f31-dispatch";
    let _guard = pause_test_guard().await;
    install_catalog();
    if !compilers(&["shared/crew", "directions/ship/routines"]) {
        return;
    }
    let lines = [
        "Patience 2/5; drinks tea; close to Chen".to_owned(),
        "Терпение 2/5; пьёт чай; дружит с Chen".to_owned(),
        "Paciência 2/5; bebe chá; próximo de Chen".to_owned(),
    ];
    let order = "Проложи курс к Церере.";
    let tmp = TempStore::new();
    let mut crew = sample_crew(false);
    crew["members"][1]["id"] = json!(ID);
    crew["members"][1]["prompt"] = json!("Keep the logbook precise.");
    crew["members"][1]["locale"] = json!("ru");
    tmp.write_crew(crew);
    let (router, captured) = capture();
    let dispatch = Dispatch::for_test(router, tmp.store.clone());
    let worker = dispatch
        .staff()
        .unwrap()
        .into_iter()
        .find(|w| w.id == ID)
        .unwrap();
    // The character registry is process-wide and other tests publish too:
    // publish until this dispatch reads our own entry.
    let mut message = None;
    for _ in 0..500 {
        publish(vec![Character {
            id: ID.into(),
            lines: lines.clone(),
        }]);
        let before = captured.lock().unwrap().len();
        dispatch
            .ask(&worker.id, &worker.binding, order)
            .await
            .unwrap();
        let body = captured.lock().unwrap()[before].clone();
        let m = body["message"].as_str().unwrap().to_owned();
        if m.contains("Patience 2/5") {
            message = Some(m);
            break;
        }
    }
    let message = message.expect("the routines compiler must add the published character");
    let base = catalog::get().instruction_compiler("shared/crew").unwrap();
    let work = base(
        &json!({"id": ID, "kind": "agent", "prompt": "Keep the logbook precise."}),
        "en",
    )
    .unwrap();
    let work = work.trim();
    assert!(work.contains("Keep the logbook precise."));
    let at = |needle: &str| message.find(needle).unwrap();
    // The work instructions arrive whole and first, the character only adds tone after them,
    // and the task order is still the last word.
    assert!(message.contains(work));
    assert!(at(work) < at("Character aboard (manners and tone only"));
    assert!(at("Character aboard") < at("Patience 2/5; drinks tea; close to Chen"));
    assert!(at("Patience 2/5") < at("Task order:\n"));
    assert!(message.ends_with(&format!("Task order:\n{order}")));
    assert_eq!(message.matches("Character aboard").count(), 1);
    assert!(!message.contains("Характер на борту"));
    assert!(message.contains("use locale ru."));
    // A human gets no character: the routines compiler returns nothing for a human member.
    let routines = catalog::get()
        .instruction_compiler("directions/ship/routines")
        .unwrap();
    publish(vec![Character {
        id: ID.into(),
        lines: lines.clone(),
    }]);
    let human = tmp
        .store
        .scoped(|| routines(&json!({"id": ID, "kind": "human"}), "ru"))
        .unwrap();
    assert!(!human.contains("Характер на борту") && !human.contains("Терпение"));
}

#[tokio::test]
async fn ask_compiles_selected_skills_and_honors_order_language_with_optional_locale() {
    let _guard = pause_test_guard().await;
    install_catalog();
    if !compilers(&["shared/crew", "shared/skills"]) {
        return;
    }

    let tmp = TempStore::new();
    let mut crew = sample_crew(true);
    crew["members"][1]["prompt"] = json!("Stay factual.");
    crew["members"][1]["skills"] = json!(["ops-work-planning", "custom-audit"]);
    crew["members"][1]["customSkills"] = json!([
        {"id": "custom-audit", "label": "Audit", "instruction": "Verify all counts."},
        {"id": "custom-off", "label": "Off", "instruction": "NEVER INCLUDE THIS"}
    ]);
    tmp.write_crew(crew.clone());

    let captured = Arc::new(Mutex::new(Vec::<Value>::new()));
    let cap = captured.clone();
    let router = Router::new().route(
        "/api/shared/providers/chat",
        post(move |Json(body): Json<Value>| {
            let cap = cap.clone();
            async move {
                cap.lock().unwrap().push(body);
                Json(json!({ "reply": "ok" }))
            }
        }),
    );

    let dispatch = Dispatch::for_test(router, tmp.store.clone());
    let local = dispatch.staff().unwrap()[0].clone();

    // No explicit locale: English-neutral system control, selected skills compiled in neutral English,
    // unselected custom skills omitted, order language honored.
    dispatch
        .ask(&local.id, &local.binding, "Сделай план релиза")
        .await
        .unwrap();
    {
        let calls = captured.lock().unwrap();
        let msg = calls[0]["message"].as_str().unwrap();
        assert!(msg.contains("You are Mira, First Officer."));
        assert!(msg.contains("Respond in the language of the task order below"));
        assert!(!msg.contains("use locale"));
        assert!(!msg.contains("Системное задание"));
        assert!(msg.contains("Stay factual."));
        assert!(msg.contains("Work planning\nDraft a step-by-step plan"));
        assert!(msg.contains("Audit\nVerify all counts."));
        assert!(!msg.contains("NEVER INCLUDE THIS"));
        assert!(msg.ends_with("Task order:\nСделай план релиза"));
    }

    // Updating skills & adding explicit locale takes effect without invalidating binding.
    crew["members"][1]["skills"] = json!(["ops-schedule"]);
    crew["members"][1]["locale"] = json!("ru");
    tmp.write_crew(crew);
    dispatch
        .ask(&local.id, &local.binding, "Draft a weekly schedule")
        .await
        .unwrap();
    {
        let calls = captured.lock().unwrap();
        let msg = calls[1]["message"].as_str().unwrap();
        assert!(msg.contains("use locale ru."));
        assert!(msg.contains("Work schedule\n"));
        assert!(!msg.contains("Расписание работы\n"));
        assert!(!msg.contains("Work planning"));
        assert!(!msg.contains("Verify all counts."));
        assert!(msg.ends_with("Task order:\nDraft a weekly schedule"));
    }
}

#[tokio::test]
async fn ask_includes_enabled_skill_blocks_and_excludes_disabled_blocks() {
    let _guard = pause_test_guard().await;
    install_catalog();
    if !compilers(&["shared/crew", "shared/skills"]) {
        return;
    }
    let tmp = TempStore::new();
    let mut crew = sample_crew(false);
    crew["members"][1]["id"] = json!("mira");
    crew["members"][1]["skills"] = json!([
        "mission-dialogue",
        "mission-scope",
        "mission-research",
        "mission-team",
        "mission-display"
    ]);
    tmp.write_crew(crew.clone());

    let make_skills = |enabled: bool| {
        json!({
            "version": 1,
            "revision": 1,
            "skills": [
                {
                    "id": "sk-mira-guard",
                    "gameId": "hornhoof-ship",
                    "name": "Mira Guard",
                    "description": "",
                    "agentId": "mira",
                    "enabled": true,
                    "builtIn": false,
                    "signal": { "blockId": "sig-task-blocked", "gameId": "hornhoof-ship", "enabled": true },
                    "condition": { "blockId": "cond-always", "gameId": "hornhoof-ship", "enabled": true },
                    "action": { "blockId": "act-escalate-blocker", "gameId": "hornhoof-ship", "enabled": true },
                    "constraints": [{ "blockId": "cst-captain-approval", "gameId": "hornhoof-ship", "enabled": true }],
                    "instructionBlocks": [
                        { "id": "b-toggle", "title": "Toggleable rule", "text": "SKILL_BLOCK_LIVE_991", "enabled": enabled },
                        { "id": "b-off", "title": "Off rule", "text": "SKILL_BLOCK_OFF_002", "enabled": false }
                    ],
                    "customInstruction": "",
                    "updatedAt": 1,
                    "updatedBy": "captain"
                },
                {
                    "id": "sk-unassigned-template",
                    "gameId": "hornhoof-ship",
                    "name": "Draft Template",
                    "description": "",
                    "agentId": null,
                    "enabled": true,
                    "builtIn": false,
                    "signal": { "blockId": "sig-task-blocked", "gameId": "hornhoof-ship", "enabled": true },
                    "condition": { "blockId": "cond-always", "gameId": "hornhoof-ship", "enabled": true },
                    "action": { "blockId": "act-escalate-blocker", "gameId": "hornhoof-ship", "enabled": true },
                    "constraints": [{ "blockId": "cst-captain-approval", "gameId": "hornhoof-ship", "enabled": true }],
                    "instructionBlocks": [
                        { "id": "b-tpl", "title": "Template rule", "text": "UNASSIGNED_TEMPLATE_303", "enabled": true }
                    ],
                    "customInstruction": "",
                    "updatedAt": 1,
                    "updatedBy": "captain"
                },
                {
                    "id": "sk-other-agent",
                    "gameId": "hornhoof-ship",
                    "name": "Remote Only",
                    "description": "",
                    "agentId": "agent-remote",
                    "enabled": true,
                    "builtIn": false,
                    "signal": { "blockId": "sig-task-blocked", "gameId": "hornhoof-ship", "enabled": true },
                    "condition": { "blockId": "cond-always", "gameId": "hornhoof-ship", "enabled": true },
                    "action": { "blockId": "act-escalate-blocker", "gameId": "hornhoof-ship", "enabled": true },
                    "constraints": [{ "blockId": "cst-captain-approval", "gameId": "hornhoof-ship", "enabled": true }],
                    "instructionBlocks": [
                        { "id": "b-remote", "title": "Remote rule", "text": "REMOTE_ONLY_BLOCK_404", "enabled": true }
                    ],
                    "customInstruction": "",
                    "updatedAt": 1,
                    "updatedBy": "captain"
                }
            ]
        })
    };
    tmp.store
        .for_slice("shared/skills")
        .unwrap()
        .write_json("state/skills.json", &make_skills(true))
        .unwrap();

    let captured = Arc::new(Mutex::new(Vec::<Value>::new()));
    let cap = captured.clone();
    let router = Router::new().route(
        "/api/shared/providers/chat",
        post(move |Json(body): Json<Value>| {
            let cap = cap.clone();
            async move {
                cap.lock().unwrap().push(body);
                Json(json!({ "reply": "ok" }))
            }
        }),
    );

    let dispatch = Dispatch::for_test(router, tmp.store.clone());
    let mira = dispatch
        .staff()
        .unwrap()
        .into_iter()
        .find(|w| w.id == "mira")
        .unwrap();

    // 1. Standard 5 First Officer blocks appear once (no duplication) + enabled F06 block enters call;
    //    disabled, unassigned template, and other-agent blocks are excluded.
    dispatch
        .ask(&mira.id, &mira.binding, "Inspect docking")
        .await
        .unwrap();
    let first_msg = captured.lock().unwrap()[0]["message"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(first_msg.matches("Goal discovery").count(), 1);
    assert_eq!(first_msg.matches("Ambition and milestones").count(), 1);
    assert_eq!(first_msg.matches("Review supplied materials").count(), 1);
    assert_eq!(first_msg.matches("Team design").count(), 1);
    assert_eq!(first_msg.matches("Project dashboard").count(), 1);
    assert!(first_msg.contains("SKILL_BLOCK_LIVE_991"));
    assert!(!first_msg.contains("SKILL_BLOCK_OFF_002"));
    assert!(!first_msg.contains("UNASSIGNED_TEMPLATE_303"));
    assert!(!first_msg.contains("REMOTE_ONLY_BLOCK_404"));

    // 2. Disabling one standard block (mission-scope) and the F06 block removes both immediately.
    crew["members"][1]["skills"] = json!([
        "mission-dialogue",
        "mission-research",
        "mission-team",
        "mission-display"
    ]);
    tmp.write_crew(crew);
    tmp.store
        .for_slice("shared/skills")
        .unwrap()
        .write_json("state/skills.json", &make_skills(false))
        .unwrap();
    dispatch
        .ask(&mira.id, &mira.binding, "Inspect docking again")
        .await
        .unwrap();
    let second_msg = captured.lock().unwrap()[1]["message"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(!second_msg.contains("Ambition and milestones"));
    assert!(!second_msg.contains("SKILL_BLOCK_LIVE_991"));
    assert_eq!(second_msg.matches("Goal discovery").count(), 1);
}
