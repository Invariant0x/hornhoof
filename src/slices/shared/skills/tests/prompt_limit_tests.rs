//! F06: one agent's skill blocks have one size limit. The server's own runs (schedules, inbox), the page's runs and
//! every save hold it in every language, so an ordinary run and a scheduled one never meet different instructions.
use super::*;

fn plain(block_id: &str) -> BlockRef {
    BlockRef {
        block_id: block_id.into(),
        game_id: Some(GAME_ID.into()),
        enabled: true,
        threshold: None,
        note: None,
    }
}

fn skill(id: &str, agent: Option<&str>, enabled: bool, lens: &[usize]) -> ComposedSkill {
    let draft = SkillDraft {
        game_id: Some(GAME_ID.into()),
        name: format!("Skill {id}"),
        description: String::new(),
        agent_id: agent.map(Into::into),
        enabled,
        signal: plain("sig-task-blocked"),
        condition: plain("cond-always"),
        action: plain("act-escalate-blocker"),
        constraints: vec![plain("cst-captain-approval")],
        instruction_blocks: lens
            .iter()
            .enumerate()
            .map(|(i, n)| InstructionBlock {
                id: format!("b{i}"),
                title: format!("Rule {i}"),
                text: "x".repeat(*n),
                enabled: true,
            })
            .collect(),
        custom_instruction: String::new(),
    };
    validate_draft(&draft, id.into(), false, 1, "captain").unwrap()
}

fn units(skills: &[ComposedSkill], lang: Lang) -> usize {
    compile_prompt(skills, "mira", lang)
        .compiled_text
        .trim()
        .encode_utf16()
        .count()
}

fn longest(skills: &[ComposedSkill]) -> usize {
    Lang::ALL
        .into_iter()
        .map(|l| units(skills, l))
        .max()
        .unwrap()
}

#[test]
fn the_limit_is_exact_and_counts_the_longest_language() {
    let probe = [skill("sk-a", Some("mira"), true, &[4000, 4000, 1])];
    let fill = MAX_AGENT_PROMPT_UNITS - longest(&probe) + 1;
    assert!((1..4000).contains(&fill), "{fill}");

    let at = [skill("sk-a", Some("mira"), true, &[4000, 4000, fill])];
    assert_eq!(longest(&at), MAX_AGENT_PROMPT_UNITS);
    assert!(check_agent_prompt(&at, Some("mira")).is_ok());

    let over = [skill("sk-a", Some("mira"), true, &[4000, 4000, fill + 1])];
    assert!(matches!(
        check_agent_prompt(&over, Some("mira")),
        Err(ModelError::Validation(_))
    ));
    let long_lang = Lang::ALL
        .into_iter()
        .find(|l| units(&over, *l) > MAX_AGENT_PROMPT_UNITS)
        .expect("one language is over");
    assert!(compile_prompt_checked(&over, "mira", long_lang).is_err());
}

#[test]
fn the_skills_of_one_agent_count_together_and_no_other_text_counts() {
    let big =
        |id: &str, agent: Option<&str>, enabled: bool| skill(id, agent, enabled, &[4000, 4000]);
    let one = [big("sk-a", Some("mira"), true)];
    assert!(check_agent_prompt(&one, Some("mira")).is_ok());

    let two = [one[0].clone(), big("sk-b", Some("mira"), true)];
    assert!(check_agent_prompt(&two, Some("mira")).is_err());

    let other = [one[0].clone(), big("sk-b", Some("tech"), true)];
    assert!(check_agent_prompt(&other, Some("mira")).is_ok());
    assert!(check_agent_prompt(&other, Some("tech")).is_ok());

    let template = [one[0].clone(), big("sk-b", None, true)];
    assert!(check_agent_prompt(&template, Some("mira")).is_ok());
    assert!(check_agent_prompt(&template, None).is_ok());

    let off = [one[0].clone(), big("sk-b", Some("mira"), false)];
    assert!(check_agent_prompt(&off, Some("mira")).is_ok());
}
