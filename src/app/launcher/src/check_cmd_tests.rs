//! F07 10b: what the owner is told, and that the launcher has the command.
use super::*;

fn done(result: &'static str, handed: bool) -> Done {
    Done {
        result,
        handed,
        notes: Vec::new(),
    }
}

#[test]
fn each_result_has_a_line_of_its_own_with_the_task_and_nothing_else_of_the_run() {
    let mut lines = Vec::new();
    for result in ["passed", "failed", "timeout", "error"] {
        let said = line("t-1", &done(result, true));
        assert!(said.contains("t-1") && said.contains(result), "{said}");
        assert!(said.ends_with('.') && !said.contains('\n'), "{said}");
        lines.push(said);
    }
    lines.sort();
    lines.dedup();
    assert_eq!(lines.len(), 4);
}

#[test]
fn a_result_the_server_did_not_take_is_said_so() {
    let said = line("t-1", &done("passed", false));
    assert!(said.contains("not") && said.contains("t-1"), "{said}");
    assert_ne!(said, line("t-1", &done("passed", true)));
}

#[test]
fn the_usage_names_the_command() {
    assert!(
        crate::USAGE.contains("| check <TASK> |"),
        "{}",
        crate::USAGE
    );
}
