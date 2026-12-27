//! F06 P2: each chosen profile adds one short instruction, after the prompt and before the skills, as agentPrompt.
use super::*;
use serde_json::json;

fn agent(extra: Value) -> Value {
    let mut member = json!({"id":"a","name":"A","role":"R","kind":"agent"});
    for (k, v) in extra.as_object().into_iter().flatten() {
        member[k] = v.clone();
    }
    member
}

#[test]
fn each_profile_adds_one_short_instruction_after_the_prompt_and_before_the_skills() {
    let member = agent(json!({
        "prompt":"Hi","profiles":["software","software","no-such"],"skills":["ops-work-planning"]
    }));
    let text = compile(&member, "en").unwrap();
    let parts: Vec<&str> = text.split("\n\n").collect();
    assert_eq!(parts[0], "Hi");
    assert!(
        parts[1].starts_with("Software development\nTo change a feature, follow the user's path")
    );
    assert!(parts[1].ends_with("checked on this version."));
    assert!(parts[2].starts_with("Work planning\n"));
    assert_eq!(
        parts.len(),
        3,
        "one instruction per profile, an unknown id adds nothing"
    );
    // The profile's skills are not copied in.
    assert!(!text.contains("Code review"));
    let ru = compile(&member, "ru").unwrap();
    assert!(ru.contains("Разработка ПО\nДля изменения функции пройди путь пользователя"));
}
