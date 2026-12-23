//! F06: the request holds what a person wrote for the agent (instruction blocks and the own instruction) in the
//! language asked; the game's rules stay in the game view, and a store of an earlier shape reads whole.
use super::*;

const GAME_RULES: [&str; 5] = [
    "sig-task-blocked",
    "cond-blocked-count-gte",
    "act-escalate-blocker",
    "cst-captain-approval",
    "cst-respect-pause",
];

fn written(lang: Lang) -> PromptProjection {
    let draft = SkillDraft {
        game_id: Some(GAME_ID.into()),
        name: "Docking".into(),
        description: String::new(),
        agent_id: Some("mira".into()),
        enabled: true,
        signal: BlockRef {
            block_id: "sig-task-blocked".into(),
            game_id: None,
            enabled: true,
            threshold: None,
            note: None,
        },
        condition: BlockRef {
            block_id: "cond-blocked-count-gte".into(),
            game_id: None,
            enabled: true,
            threshold: Some(2),
            note: None,
        },
        action: BlockRef {
            block_id: "act-escalate-blocker".into(),
            game_id: None,
            enabled: true,
            threshold: None,
            note: Some("NOTE_NOT_SENT".into()),
        },
        constraints: ["cst-captain-approval", "cst-respect-pause"]
            .map(|id| BlockRef {
                block_id: id.into(),
                game_id: None,
                enabled: true,
                threshold: None,
                note: None,
            })
            .to_vec(),
        instruction_blocks: vec![InstructionBlock {
            id: "b1".into(),
            title: "Evidence".into(),
            text: "Cite the task.".into(),
            enabled: true,
        }],
        custom_instruction: "Keep it short.".into(),
    };
    let skill = validate_draft(&draft, "sk-d".into(), false, 1, "captain").unwrap();
    compile_prompt(&[skill], "mira", lang)
}

#[test]
fn the_request_holds_the_written_text_in_every_language_and_no_game_rule() {
    let own = [
        (Lang::En, "Custom instruction"),
        (Lang::Ru, "Собственная инструкция"),
        (Lang::PtBr, "Instrução personalizada"),
    ];
    for (lang, title) in own {
        let text = written(lang).compiled_text;
        assert_eq!(
            text,
            format!("## Docking\n- Evidence: Cite the task.\n- {title}: Keep it short.")
        );
        assert!(!text.contains("NOTE_NOT_SENT"));
        for rule in GAME_RULES {
            let titles = find_block(rule).unwrap().title;
            for shown in [&titles.en, &titles.ru, &titles.pt_br] {
                assert!(!text.contains(shown.as_str()), "{rule}: {shown}");
            }
        }
    }
}

#[test]
fn a_store_of_an_earlier_shape_reads_whole_and_sends_only_the_written_blocks() {
    // Version 1 as it was kept before the screen left the card: no instruction fields on one skill, a rule block the
    // catalog no longer has on another, the skills assigned to an agent.
    let old = r#"{
      "version": 1, "revision": 4,
      "skills": [
        { "id": "sk-bare", "gameId": "hornhoof-ship", "name": "Bare", "agentId": "mira", "enabled": true,
          "signal": { "blockId": "sig-task-blocked", "enabled": true },
          "condition": { "blockId": "cond-always", "enabled": true },
          "action": { "blockId": "act-escalate-blocker", "enabled": true },
          "constraints": [{ "blockId": "cst-captain-approval", "enabled": true }],
          "updatedAt": 1, "updatedBy": "captain" },
        { "id": "sk-gone", "gameId": "hornhoof-ship", "name": "Gone rule", "agentId": "mira", "enabled": true,
          "signal": { "blockId": "sig-removed-long-ago", "enabled": true },
          "condition": { "blockId": "cond-always", "enabled": true },
          "action": { "blockId": "act-removed-long-ago", "enabled": true },
          "constraints": [],
          "instructionBlocks": [{ "id": "b1", "title": "Kept", "text": "KEPT_TEXT", "enabled": true }],
          "customInstruction": "", "updatedAt": 1, "updatedBy": "captain" }
      ] }"#;
    let saved: SkillsStore = serde_json::from_str(old).unwrap();
    let projection = compile_prompt_checked(&saved.skills, "mira", Lang::Ru).unwrap();
    assert_eq!(projection.compiled_text, "## Gone rule\n- Kept: KEPT_TEXT");
    assert_eq!(projection.included.len(), 1);
}
