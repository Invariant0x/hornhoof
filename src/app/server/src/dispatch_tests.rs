//! Dispatch against the real compilers of the slices in this build. The platform's own tests use
//! stand-in compilers; what the crew, skills and routines slices put into an order is checked here.
use super::*;
use app_platform::{
    catalog,
    work::{
        DeliveryError, Dispatch, pause_test_guard,
        testing::{TempStore, sample_crew},
    },
};
use axum::{Json, Router, http::StatusCode, routing::post};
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

/// A turn with nothing but its text.
async fn say(
    d: &Dispatch,
    agent: &str,
    binding: &str,
    text: &str,
) -> Result<String, DeliveryError> {
    d.deliver(
        agent,
        binding,
        text,
        &[],
        "r1",
        "",
        app_platform::work::Line::Talk,
    )
    .await
    .map(|reply| reply.text)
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
        say(&dispatch, &worker.id, &worker.binding, "Check status")
            .await
            .unwrap_err(),
        DeliveryError::Status(StatusCode::UNPROCESSABLE_ENTITY)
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
        say(&dispatch, &worker.id, &worker.binding, order)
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
    let work =
        base(&json!({"id": ID, "kind": "agent", "prompt": "Keep the logbook precise."})).unwrap();
    let work = work.trim();
    assert!(work.contains("Keep the logbook precise."));
    let at = |needle: &str| message.find(needle).unwrap();
    // The work instructions arrive whole and first, the character only adds tone after them,
    // and the letter is still the last word.
    assert!(message.contains(work));
    assert!(at(work) < at("Character aboard (manners and tone"));
    assert!(at("Character aboard") < at("Patience 2/5; drinks tea; close to Chen"));
    assert!(at("Patience 2/5") < at(order));
    assert!(message.ends_with(order));
    assert_eq!(message.matches("Character aboard").count(), 1);
    assert!(!message.contains("Характер на борту"));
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
        .scoped(|| routines(&json!({"id": ID, "kind": "human"})))
        .unwrap();
    assert!(!human.contains("Характер на борту") && !human.contains("Терпение"));
}

#[tokio::test]
async fn a_turn_compiles_the_selected_skills_of_the_crew_as_they_are_now() {
    let _guard = pause_test_guard().await;
    install_catalog();
    if !compilers(&["shared/crew"]) {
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

    // Selected skills compiled in neutral English, unselected custom skills omitted.
    say(&dispatch, &local.id, &local.binding, "Сделай план релиза")
        .await
        .unwrap();
    {
        let calls = captured.lock().unwrap();
        let msg = calls[0]["message"].as_str().unwrap();
        assert!(msg.contains("Stay factual."));
        assert!(msg.contains("Work planning\n"));
        assert!(msg.contains("Audit\nVerify all counts."));
        assert!(!msg.contains("NEVER INCLUDE THIS"));
        assert!(msg.ends_with("Сделай план релиза"));
    }

    // Updating skills takes effect without invalidating binding.
    crew["members"][1]["skills"] = json!(["ops-schedule"]);
    tmp.write_crew(crew);
    say(
        &dispatch,
        &local.id,
        &local.binding,
        "Draft a weekly schedule",
    )
    .await
    .unwrap();
    {
        let calls = captured.lock().unwrap();
        let msg = calls[1]["message"].as_str().unwrap();
        assert!(msg.contains("Work schedule\n"));
        assert!(!msg.contains("Расписание работы\n"));
        assert!(!msg.contains("Work planning"));
        assert!(!msg.contains("Verify all counts."));
        assert!(msg.ends_with("Draft a weekly schedule"));
    }
}

/// The server's background turn brings the start in its context: no compiler of a slice writes it again.
#[tokio::test]
async fn a_background_turn_is_told_its_start_once() {
    let _guard = pause_test_guard().await;
    install_catalog();
    if !compilers(&["shared/crew"]) {
        return;
    }
    let tmp = TempStore::new();
    tmp.write_crew(sample_crew(true));
    let (router, captured) = capture();
    let dispatch = Dispatch::for_test(router, tmp.store.clone());
    let worker = dispatch.staff().unwrap()[0].clone();
    dispatch
        .deliver(
            &worker.id,
            &worker.binding,
            "Check status",
            &[],
            "r1",
            "Read when needed",
            app_platform::work::Line::Talk,
        )
        .await
        .unwrap();
    let message = captured.lock().unwrap()[0]["message"].clone();
    let message = message.as_str().unwrap();
    assert_eq!(message.matches("Read when needed").count(), 1, "{message}");
}
