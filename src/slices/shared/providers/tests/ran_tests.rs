// F91: the model of exactly one turn of a member for a task, kept in this slice's store and read by the
// platform's fact `ran_model`; another subscription, another task, an earlier turn or nothing kept is None.
use super::*;
use app_platform::storage::Store;
use serde_json::json;

/// A test's own store of this slice, in the slice's temporary space (removed when dropped).
fn store(name: &str) -> (super::super::super::TempDir, SliceStore) {
    let dir = super::super::super::resources()
        .temp(&format!("ran-{name}"))
        .unwrap();
    let store = Store::new(dir.path().to_path_buf(), 1 << 20)
        .for_slice("shared/providers")
        .unwrap();
    (dir, store)
}

/// mira works on profile p1 (Claude), kai on p2 (Codex).
fn crew() -> Value {
    json!({
        "members": [
            {"id": "mira", "kind": "agent", "subscriptionId": "s1"},
            {"id": "kai", "kind": "agent", "subscriptionId": "s2"}
        ],
        "subscriptions": [
            {"id": "s1", "profileId": "p1", "provider": "Claude"},
            {"id": "s2", "profileId": "p2", "provider": "Codex"}
        ]
    })
}

fn query(agent: &str, subscription: &str, task: &str, since: u64) -> RanQuery {
    RanQuery {
        agent_id: agent.into(),
        subscription_id: subscription.into(),
        task_id: task.into(),
        since,
    }
}

fn reported(model: &str, via: Via) -> RuntimeFacts {
    RuntimeFacts::reported(Some(model.into()), None, via)
}

/// What a turn of `agent` on `profile` for `task` keeps, as the chat writes it.
fn turn(store: &SliceStore, agent: &str, profile: &str, task: &str, facts: &RuntimeFacts, at: u64) {
    let ran =
        of_turn(Some(task), &crew(), profile, agent, facts, at).expect("a turn with its task");
    keep(store, ran).unwrap();
}

fn answer(provider: &str, model: &str, source: &str, at: u64) -> Option<RanModel> {
    Some(RanModel {
        provider: provider.into(),
        model: model.into(),
        source: source.into(),
        at,
    })
}

#[test]
fn the_model_of_this_turn_is_answered_from_the_protocol_and_from_the_status_line() {
    let (_dir, s) = store("this");
    turn(
        &s,
        "kai",
        "p2",
        "t1",
        &reported("gpt-5-codex", Via::Protocol),
        100,
    );
    assert_eq!(
        read(&s, &query("kai", "s2", "t1", 50)),
        answer("Codex", "gpt-5-codex", "protocol", 100)
    );
    turn(
        &s,
        "mira",
        "p1",
        "t1",
        &reported("gemini-3-pro", Via::StatusLine),
        120,
    );
    assert_eq!(
        read(&s, &query("mira", "s1", "t1", 120)),
        answer("Claude", "gemini-3-pro", "status-line", 120)
    );
    // Declared to the platform: assignments reads it through the facts, never by calling this slice.
    assert!(super::super::super::FACTS.ran_model.is_some());
}

#[test]
fn a_turn_under_another_subscription_than_the_members_now_is_not_answered() {
    let (_dir, s) = store("subscription");
    turn(
        &s,
        "kai",
        "p2",
        "t1",
        &reported("gpt-5-codex", Via::Protocol),
        100,
    );
    assert_eq!(read(&s, &query("kai", "s9", "t1", 0)), None);
}

#[test]
fn a_turn_for_another_task_is_not_answered() {
    let (_dir, s) = store("task");
    turn(
        &s,
        "kai",
        "p2",
        "t1",
        &reported("gpt-5-codex", Via::Protocol),
        100,
    );
    assert_eq!(read(&s, &query("kai", "s2", "t2", 0)), None);
    assert_eq!(read(&s, &query("mira", "s1", "t1", 0)), None);
}

#[test]
fn a_turn_before_since_is_not_this_turn() {
    let (_dir, s) = store("since");
    turn(
        &s,
        "kai",
        "p2",
        "t1",
        &reported("gpt-5-codex", Via::Protocol),
        100,
    );
    assert_eq!(read(&s, &query("kai", "s2", "t1", 101)), None);
    assert!(read(&s, &query("kai", "s2", "t1", 100)).is_some());
}

#[test]
fn nothing_kept_is_nothing_answered() {
    let (_dir, s) = store("none");
    assert_eq!(read(&s, &query("kai", "s2", "t1", 0)), None);
}

#[test]
fn turns_of_one_agent_on_two_tasks_keep_both_and_a_later_turn_replaces_its_own() {
    let (_dir, s) = store("two");
    turn(
        &s,
        "kai",
        "p2",
        "t1",
        &reported("gpt-5-codex", Via::Protocol),
        100,
    );
    turn(
        &s,
        "kai",
        "p2",
        "t2",
        &reported("gpt-5-mini", Via::Protocol),
        200,
    );
    assert_eq!(
        read(&s, &query("kai", "s2", "t1", 0)),
        answer("Codex", "gpt-5-codex", "protocol", 100)
    );
    assert_eq!(
        read(&s, &query("kai", "s2", "t2", 0)),
        answer("Codex", "gpt-5-mini", "protocol", 200)
    );
    turn(
        &s,
        "kai",
        "p2",
        "t1",
        &reported("gpt-5.1-codex", Via::Protocol),
        300,
    );
    assert_eq!(
        read(&s, &query("kai", "s2", "t1", 0)),
        answer("Codex", "gpt-5.1-codex", "protocol", 300)
    );
    let kept: Vec<Value> = s.read_json(FILE).unwrap().unwrap();
    assert_eq!(kept.len(), 2);
    // Only the model, its provider and source, the subscription and the time: no path, file or text.
    let mut keys: Vec<&str> = kept[0]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "agent",
            "at",
            "model",
            "provider",
            "source",
            "subscriptionId",
            "task"
        ]
    );
}

#[test]
fn past_the_limit_the_oldest_turn_goes() {
    let (_dir, s) = store("limit");
    for i in 0..=MAX_ENTRIES as u64 {
        turn(
            &s,
            "kai",
            "p2",
            &format!("t{i}"),
            &reported("gpt-5", Via::Protocol),
            1000 + i,
        );
    }
    assert_eq!(read(&s, &query("kai", "s2", "t0", 0)), None);
    assert!(read(&s, &query("kai", "s2", "t1", 0)).is_some());
    assert!(read(&s, &query("kai", "s2", &format!("t{MAX_ENTRIES}"), 0)).is_some());
}

#[test]
fn a_reviewers_turn_on_a_task_keeps_its_fact_and_is_no_turn_in_the_copy() {
    let (_dir, s) = store("review");
    let body = super::super::validate_chat(&json!({
        "message": "Review the branch", "agentId": "kai", "taskId": "t1", "taskTurn": "review"
    }))
    .unwrap();
    let (task, turn) = super::super::task_turn(&body).expect("a turn on a task");
    // Not the executor's work: the author's copy is neither asked for nor opened (task-copies gates on it).
    assert_eq!(turn, super::super::TaskTurn::Review);
    let facts = reported("gpt-5-codex", Via::Protocol);
    keep(
        &s,
        of_turn(Some(task), &crew(), "p2", "kai", &facts, 100).expect("kept"),
    )
    .unwrap();
    assert_eq!(
        read(&s, &query("kai", "s2", "t1", 0)),
        answer("Codex", "gpt-5-codex", "protocol", 100)
    );
}

#[test]
fn only_a_turn_with_its_task_and_a_model_reported_in_it_is_kept() {
    let c = crew();
    let live = reported("gpt-5-codex", Via::Protocol);
    // No task named: nothing is kept.
    assert_eq!(of_turn(None, &c, "p2", "kai", &live, 1), None);
    assert_eq!(of_turn(Some(""), &c, "p2", "kai", &live, 1), None);
    // A setting, or what was reported earlier, is not this turn's model.
    for source in [Source::Setting, Source::CliCached] {
        let not_now = RuntimeFacts {
            model_source: Some(source),
            ..live.clone()
        };
        assert_eq!(of_turn(Some("t1"), &c, "p2", "kai", &not_now, 1), None);
    }
    assert_eq!(
        of_turn(Some("t1"), &c, "p2", "kai", &RuntimeFacts::default(), 1),
        None
    );
    // A profile that is not the member's subscription, or a member the crew does not know.
    assert_eq!(of_turn(Some("t1"), &c, "p1", "kai", &live, 1), None);
    assert_eq!(of_turn(Some("t1"), &c, "p2", "ghost", &live, 1), None);
}

/// A record that cannot be read is not written over with this turn alone.
#[test]
fn an_unread_record_is_left_as_it_is() {
    let (_dir, s) = store("unread");
    s.write_json(FILE, &"cut").unwrap();
    let ran = of_turn(
        Some("t1"),
        &crew(),
        "p2",
        "kai",
        &reported("gpt-5-codex", Via::Protocol),
        100,
    )
    .unwrap();
    assert!(keep(&s, ran).is_err());
    assert_eq!(s.read_json::<String>(FILE).unwrap().as_deref(), Some("cut"));
}

/// F91: OpenCode's answer names the model itself; our alias of the provider is not part of the name, and an answer
/// without a model keeps nothing.
#[test]
fn an_opencode_answer_is_a_fact_only_with_the_model_it_names() {
    let named = json!({"providerID": "project", "modelID": "anthropic/claude-opus-4"});
    let turn = |info: &Value| {
        let facts = RuntimeFacts::reported(opencode_model(info), None, Via::Protocol);
        of_turn(Some("t1"), &crew(), "p2", "kai", &facts, 100)
    };
    assert_eq!(turn(&named).unwrap().model, "anthropic/claude-opus-4");
    assert_eq!(turn(&json!({"providerID": "project"})), None);
    assert_eq!(turn(&json!({"modelID": " "})), None);
}
