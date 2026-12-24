//! F06 P4: the first officer's "clarify and draft plan" block asks for the minimal crew by areas of work (the crew's
//! profiles, the `area` of a plan task) and roles, in every language.
use super::*;

#[test]
fn the_plan_block_asks_for_areas_of_work_and_roles_in_every_language() {
    let text = find_block("act-clarify-and-propose-plan")
        .expect("the plan block")
        .instruction;
    assert!(text.en.contains("areas of work and roles"), "{}", text.en);
    assert!(text.ru.contains("области работы и роли"), "{}", text.ru);
    assert!(
        text.pt_br.contains("áreas de trabalho e papéis"),
        "{}",
        text.pt_br
    );
}
