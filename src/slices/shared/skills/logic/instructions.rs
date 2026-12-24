//! Compiles enabled F06 composable skill blocks for a specific agent during
//! server-side dispatches via the `instructions.rs` build convention.
//! Uses the exact same store loader and defaults as `api.rs`.

use serde_json::Value;

use super::api::load_for_compile;
use super::api::model::{Lang, compile_prompt_checked};
use app_platform::storage::Store;

pub(super) fn compile(member: &Value, lang: &str) -> Result<String, &'static str> {
    if member["kind"].as_str() != Some("agent") {
        return Ok(String::new());
    }
    let Some(agent_id) = member
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return Ok(String::new());
    };

    let saved = load_for_compile(&Store::current())?;
    let projection = compile_prompt_checked(&saved.skills, agent_id, Lang::parse(Some(lang)))
        .map_err(|_| "agent skill blocks exceed the size limit")?;
    Ok(projection.compiled_text.trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
    };

    static SEQ: AtomicU64 = AtomicU64::new(0);

    fn temp_store() -> (PathBuf, Store) {
        let dir = std::env::temp_dir().join(format!(
            "hornhoof-skills-inst-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        let store = Store::new(dir.clone(), 16 * 1024 * 1024);
        (dir, store)
    }

    #[test]
    fn compiles_enabled_blocks_for_target_agent_and_skips_disabled_unassigned_or_other_agents() {
        let (dir, store) = temp_store();
        store
            .for_slice("shared/skills")
            .unwrap()
            .write_json(
                "state/skills.json",
                &json!({
                    "version": 1,
                    "revision": 2,
                    "skills": [
                        {
                            "id": "sk-mira",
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
                                { "id": "b1", "title": "Active rule", "text": "INCLUDE_ME_77", "enabled": true },
                                { "id": "b2", "title": "Off rule", "text": "EXCLUDE_ME_88", "enabled": false }
                            ],
                            "customInstruction": "",
                            "updatedAt": 1,
                            "updatedBy": "captain"
                        },
                        {
                            "id": "sk-unassigned",
                            "gameId": "hornhoof-ship",
                            "name": "Unassigned template",
                            "description": "",
                            "agentId": null,
                            "enabled": true,
                            "builtIn": false,
                            "signal": { "blockId": "sig-task-blocked", "gameId": "hornhoof-ship", "enabled": true },
                            "condition": { "blockId": "cond-always", "gameId": "hornhoof-ship", "enabled": true },
                            "action": { "blockId": "act-escalate-blocker", "gameId": "hornhoof-ship", "enabled": true },
                            "constraints": [{ "blockId": "cst-captain-approval", "gameId": "hornhoof-ship", "enabled": true }],
                            "instructionBlocks": [
                                { "id": "b0", "title": "Draft", "text": "DRAFT_NEVER_LEAKS", "enabled": true }
                            ],
                            "customInstruction": "",
                            "updatedAt": 1,
                            "updatedBy": "captain"
                        },
                        {
                            "id": "sk-other",
                            "gameId": "hornhoof-ship",
                            "name": "Other Agent Skill",
                            "description": "",
                            "agentId": "tech",
                            "enabled": true,
                            "builtIn": false,
                            "signal": { "blockId": "sig-task-blocked", "gameId": "hornhoof-ship", "enabled": true },
                            "condition": { "blockId": "cond-always", "gameId": "hornhoof-ship", "enabled": true },
                            "action": { "blockId": "act-escalate-blocker", "gameId": "hornhoof-ship", "enabled": true },
                            "constraints": [{ "blockId": "cst-captain-approval", "gameId": "hornhoof-ship", "enabled": true }],
                            "instructionBlocks": [
                                { "id": "b3", "title": "Tech rule", "text": "TECH_ONLY_99", "enabled": true }
                            ],
                            "customInstruction": "",
                            "updatedAt": 1,
                            "updatedBy": "captain"
                        }
                    ]
                }),
            )
            .unwrap();

        let compiled = store
            .scoped(|| compile(&json!({ "id": "mira", "kind": "agent" }), "en"))
            .unwrap();
        assert!(compiled.contains("INCLUDE_ME_77"));
        assert!(!compiled.contains("EXCLUDE_ME_88"));
        assert!(!compiled.contains("DRAFT_NEVER_LEAKS"));
        assert!(!compiled.contains("TECH_ONLY_99"));

        let human = store
            .scoped(|| compile(&json!({ "id": "captain", "kind": "human" }), "en"))
            .unwrap();
        assert_eq!(human, "");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_text_over_the_agents_limit_is_refused_as_the_prompt_route_refuses_it() {
        let (dir, store) = temp_store();
        let blocks: Vec<_> = (0..3)
            .map(|i| json!({ "id": format!("b{i}"), "title": "Rule", "text": "x".repeat(4000), "enabled": true }))
            .collect();
        store
            .for_slice("shared/skills")
            .unwrap()
            .write_json(
                "state/skills.json",
                &json!({ "version": 1, "revision": 1, "skills": [{
                    "id": "sk-big", "gameId": "hornhoof-ship", "name": "Big", "description": "", "agentId": "mira",
                    "enabled": true, "builtIn": false,
                    "signal": { "blockId": "sig-task-blocked", "gameId": "hornhoof-ship", "enabled": true },
                    "condition": { "blockId": "cond-always", "gameId": "hornhoof-ship", "enabled": true },
                    "action": { "blockId": "act-escalate-blocker", "gameId": "hornhoof-ship", "enabled": true },
                    "constraints": [{ "blockId": "cst-captain-approval", "gameId": "hornhoof-ship", "enabled": true }],
                    "instructionBlocks": blocks, "customInstruction": "", "updatedAt": 1, "updatedBy": "captain"
                }] }),
            )
            .unwrap();
        let over = store.scoped(|| compile(&json!({ "id": "mira", "kind": "agent" }), "en"));
        assert_eq!(over, Err("agent skill blocks exceed the size limit"));
        let other = store.scoped(|| compile(&json!({ "id": "tech", "kind": "agent" }), "en"));
        assert_eq!(other, Ok(String::new()));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_server_compile_is_the_checked_projection_the_page_gets_in_every_language() {
        let (dir, store) = temp_store();
        let value = json!({ "version": 1, "revision": 1, "skills": [{
            "id": "sk-a", "gameId": "hornhoof-ship", "name": "Docking", "description": "", "agentId": "mira",
            "enabled": true, "builtIn": false,
            "signal": { "blockId": "sig-task-blocked", "gameId": "hornhoof-ship", "enabled": true },
            "condition": { "blockId": "cond-always", "gameId": "hornhoof-ship", "enabled": true },
            "action": { "blockId": "act-escalate-blocker", "gameId": "hornhoof-ship", "enabled": true },
            "constraints": [{ "blockId": "cst-captain-approval", "gameId": "hornhoof-ship", "enabled": true }],
            "instructionBlocks": [{ "id": "b1", "title": "Evidence", "text": "Cite the task.", "enabled": true }],
            "customInstruction": "Keep it short.", "updatedAt": 1, "updatedBy": "captain"
        }] });
        store
            .for_slice("shared/skills")
            .unwrap()
            .write_json("state/skills.json", &value)
            .unwrap();
        let saved = load_for_compile(&store).unwrap();
        for lang in ["en", "ru", "pt-BR"] {
            let served =
                compile_prompt_checked(&saved.skills, "mira", Lang::parse(Some(lang))).unwrap();
            let compiled =
                store.scoped(|| compile(&json!({ "id": " mira ", "kind": "agent" }), lang));
            assert_eq!(
                compiled.as_deref(),
                Ok(served.compiled_text.trim()),
                "{lang}"
            );
        }
        let _ = fs::remove_dir_all(&dir);
    }
}
