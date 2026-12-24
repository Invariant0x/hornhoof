use super::*;
use serde_json::json;

const PREFIX: &str = "Cryo-awakened crew member (";

fn agent(id: &str, name: &str, pod: &str) -> Value {
    json!({"id": id, "name": name, "kind": "agent", "role": "Botanist", "avatar": 3,
           "prompt": format!("{PREFIX}level 1, pod {pod}, fresh memory)"), "skills": []})
}

fn spec(member: &Value) -> Enrollment<'_> {
    Enrollment {
        member,
        name_suffix: "POD-01",
        origin_prefix: PREFIX,
        origin_contains: "pod POD-01,",
    }
}

fn run(old: &Value, member: &Value) -> (Option<Value>, Option<Enrolled>) {
    let seen = RefCell::new(None);
    let next = enroll(old, &spec(member), &seen);
    (next, seen.into_inner())
}

#[test]
fn an_agent_joins_once_and_a_repeat_changes_nothing() {
    let old = json!({"members": [{"id": "h", "name": "Ada", "kind": "human"}]});
    let member = agent("cryo-01", "Nadia", "POD-01");
    let (next, seen) = run(&old, &member);
    assert_eq!(seen, Some(Enrolled::Added("Nadia".into())));
    let next = next.unwrap();
    assert_eq!(next["members"].as_array().unwrap().len(), 2);
    assert_eq!(next["members"][1]["prompt"], member["prompt"]);
    let (again, seen) = run(&next, &member);
    assert!(again.is_none());
    assert_eq!(seen, Some(Enrolled::Exists));
}

#[test]
fn an_id_held_by_someone_else_is_a_collision() {
    let old = json!({"members": [{"id": "cryo-01", "name": "Nadia", "kind": "human"}]});
    let (next, seen) = run(&old, &agent("cryo-01", "Nadia", "POD-01"));
    assert!(next.is_none());
    assert_eq!(seen, Some(Enrolled::Collision));
    // An agent of another origin or another pod does not count as the same one either.
    let other = json!({"members": [agent("cryo-01", "Nadia", "POD-07")]});
    assert_eq!(
        run(&other, &agent("cryo-01", "Nadia", "POD-01")).1,
        Some(Enrolled::Collision)
    );
    let hired =
        json!({"members": [{"id": "cryo-01", "name": "N", "kind": "agent", "prompt": "Hired"}]});
    assert_eq!(
        run(&hired, &agent("cryo-01", "Nadia", "POD-01")).1,
        Some(Enrolled::Collision)
    );
}

#[test]
fn a_taken_name_gets_the_pod_suffix_ignoring_case_and_spaces() {
    let old = json!({"members": [{"id": "h", "name": "  nadia ", "kind": "human"}]});
    let (next, seen) = run(&old, &agent("cryo-01", "Nadia", "POD-01"));
    assert_eq!(seen, Some(Enrolled::Added("Nadia (POD-01)".into())));
    assert_eq!(next.unwrap()["members"][1]["name"], "Nadia (POD-01)");
}

#[test]
fn an_unusable_record_is_left_alone() {
    let member = agent("cryo-01", "Nadia", "POD-01");
    assert_eq!(run(&Value::Null, &member), (None, None));
    assert_eq!(run(&json!({"members": "junk"}), &member), (None, None));
}

#[test]
fn only_an_unsubscribed_agent_of_that_origin_leaves_and_its_reports_lose_the_manager() {
    let mut report = json!({"id": "r", "name": "R", "kind": "agent", "managerId": "cryo-01"});
    report["prompt"] = "x".into();
    let old = json!({"members": [
        agent("cryo-01", "Nadia", "POD-01"),
        report,
        {"id": "cryo-02", "name": "Bo", "kind": "agent", "prompt": format!("{PREFIX}level 1, pod POD-02)"), "subscriptionId": "sub-1"},
        {"id": "h", "name": "Ada", "kind": "human", "prompt": format!("{PREFIX}x")},
        {"id": "hired", "name": "H", "kind": "agent", "prompt": "Hired"}
    ]});
    let next = remove_agent(&old, "cryo-01", PREFIX).unwrap();
    let ids: Vec<&str> = next["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["r", "cryo-02", "h", "hired"]);
    assert!(next["members"][0].get("managerId").is_none());
    for keep in ["cryo-02", "h", "hired", "nobody"] {
        assert!(
            remove_agent(&old, keep, PREFIX).is_none(),
            "{keep} must not be removable"
        );
    }
    assert!(remove_agent(&Value::Null, "cryo-01", PREFIX).is_none());
}
