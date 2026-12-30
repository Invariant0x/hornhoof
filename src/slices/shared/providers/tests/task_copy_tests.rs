//! F91: the folder of a task's copy, as shared/task-copies lends it.
use super::*;

/// The copy task-copies lends in these tests: one folder of this process, `copy` in a scene of its own.
fn scene() -> &'static super::super::super::TempDir {
    static SCENE: std::sync::OnceLock<super::super::super::TempDir> = std::sync::OnceLock::new();
    SCENE.get_or_init(|| {
        let scene = super::super::super::resources().temp("lent").unwrap();
        scene.sub_create("copy", 0o700).unwrap();
        scene
    })
}

/// task-copies' `open_copy` as the board of these tests has it: `mira`'s ready copy is lent; a copy that
/// went before the opening is `removed`; an odd refusal is no reason a turn knows.
fn lend(who: &Principal, op: &str, input: Value) -> Result<Lent, OperationError> {
    assert_eq!(op, "open_copy");
    assert!(!who.owner);
    // H2: every opening names its turn's token.
    let token = input["turnToken"].as_str().unwrap_or_default();
    assert!(token.len() == 32 && token.bytes().all(|b| b.is_ascii_hexdigit()));
    // The owner takes only a named turn, and the executor's is `work`.
    if input["taskTurn"] != "work" {
        return Err(OperationError::Invalid("invalid_input"));
    }
    let member = app_platform::documents::crew_actor(who);
    match (member, input["taskId"].as_str().unwrap_or_default()) {
        (Some("mira"), "t-repo") => Ok(scene().lend("copy").unwrap()),
        (Some("mira"), "t-gone") => Err(OperationError::Invalid("removed")),
        (Some("mira"), "t-odd") => Err(OperationError::Invalid("something else")),
        (Some("mira"), "t-down") => Err(OperationError::Internal),
        (Some("mira"), "t-held") => Err(OperationError::Invalid("busy")),
        _ => Err(OperationError::Forbidden),
    }
}

/// A ready copy reaches the lane as the folder task-copies lends, asked as the member who takes the turn;
/// a refusal of `open_copy` stops the turn with its reason, and anything else as `copies_unavailable`.
#[test]
fn a_turn_on_a_task_gets_the_folder_of_its_copy() {
    let ready = |task: &str, agent: &str| Ready {
        task: task.into(),
        agent: agent.into(),
    };
    let lent =
        folder(lend, &ready("t-repo", "mira"), &new_token()).expect("the copy's folder is lent");
    assert_eq!(lent.path(), scene().path().join("copy"));
    assert!(lent.is_writable());
    assert_eq!(
        folder(lend, &ready("t-gone", "mira"), &new_token()).err(),
        Some("removed")
    );
    assert_eq!(
        folder(lend, &ready("t-repo", "lev"), &new_token()).err(),
        Some("forbidden")
    );
    assert_eq!(
        folder(lend, &ready("t-held", "mira"), &new_token()).err(),
        Some("busy")
    );
    for odd in ["t-odd", "t-down"] {
        assert_eq!(
            folder(lend, &ready(odd, "mira"), &new_token()).err(),
            Some("copies_unavailable")
        );
    }
}
