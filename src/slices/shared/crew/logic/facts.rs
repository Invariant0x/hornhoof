//! What this slice tells the platform: its instruction compiler is the agent's own, the part of the
//! operational view that comes from the crew, and the crew bindings that workers run on.
#[path = "seat.rs"]
mod seat;

use app_platform::{
    documents::CrewSnapshot,
    facts::{Facts, View, rows},
};
use serde_json::{Map, Value, json};

fn explicit_locale(value: &Value) -> Option<String> {
    value
        .get("locale")
        .or_else(|| value.get("language"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| {
            !s.is_empty()
                && s.len() <= 32
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        })
        .map(str::to_owned)
}

// History keeps former members. Workers and the machines they run on share only the active roster.
fn active_members(crew: &Value, keys: &[&str]) -> Vec<Value> {
    let members = &crew["members"];
    rows(members, keys)
        .into_iter()
        .zip(members.as_array().into_iter().flatten())
        .filter_map(|(row, member)| (!member["excluded"].is_object()).then_some(row))
        .collect()
}

fn working_set(view: &View) -> Option<Value> {
    let crew = view.get("shared/crew")?;
    Some(json!({
        "members": active_members(crew, &["id", "kind", "managerId", "subscriptionId", "skills"]),
        "subscriptions": rows(&crew["subscriptions"], &["id", "enabled", "machineId"]),
        "machines": rows(&crew["machines"], &["id", "online"]),
    }))
}

/// F45: while an agent sits on the reserve its owner chose for its own subscription (the server marked it
/// `homeSubscriptionId`, and that subscription still names the current one as its `reserveId`), what it was
/// permitted stays bound to who it is at home: choosing the reserve is the consent. These are the fields
/// the platform then binds by; none when the agent is bound by what it is on. The web applies the same
/// rule to the raw record (`contract/reserve-binding.cases.json` holds the cases of both).
fn bound_at_home(member: &Value, subscriptions: &Value) -> Map<String, Value> {
    let mut bound = Map::new();
    let home = &member["homeSubscriptionId"];
    let chosen = subscriptions.as_array().into_iter().flatten().any(|sub| {
        home.is_string() && sub["id"] == *home && sub["reserveId"] == member["subscriptionId"]
    });
    if !chosen || !member["subscriptionId"].is_string() {
        return bound;
    }
    bound.insert("boundSubscriptionId".into(), home.clone());
    for (aside, own, field) in [
        ("homeModel", "model", "boundModel"),
        ("homeEffort", "effort", "boundEffort"),
    ] {
        if let Some(value) = member.get(aside).or_else(|| member.get(own)) {
            bound.insert(field.into(), value.clone());
        }
    }
    bound
}

fn crew_view(view: &View) -> Option<CrewSnapshot> {
    let crew = view.get("shared/crew")?;
    // The language of the crew itself wins; the company settings are the fallback.
    let locale =
        explicit_locale(crew).or_else(|| view.get("shared/settings").and_then(explicit_locale));
    let mut members = active_members(
        crew,
        &[
            "id",
            "name",
            "role",
            "kind",
            "subscriptionId",
            "machineId",
            "model",
            "effort",
            "prompt",
            "profiles",
            "skills",
            "customSkills",
            "locale",
            "language",
        ],
    );
    let stored = || crew["members"].as_array().into_iter().flatten();
    for member in &mut members {
        let bound = stored()
            .find(|m| m["id"] == member["id"])
            .map(|m| bound_at_home(m, &crew["subscriptions"]));
        if let (Some(bound), Some(member)) = (bound, member.as_object_mut()) {
            member.extend(bound);
        }
    }
    Some(CrewSnapshot {
        members,
        subscriptions: rows(
            &crew["subscriptions"],
            &[
                "id",
                "profileId",
                "provider",
                "ownerId",
                "machineId",
                "enabled",
            ],
        ),
        locale,
    })
}

/// The crew record as it is read: with its first officer named and no computer pinned to an agent of this installation.
fn as_read(crew: &mut Value) {
    super::document::unpin(crew);
    super::document::officer::mark(crew);
}

pub(super) const FACTS: Facts = Facts {
    primary_instructions: true,
    working_set: Some(working_set),
    derived: Some(as_read),
    crew_view: Some(crew_view),
    seat: Some(seat::seat),
    ..Facts::NONE
};

#[test]
fn a_removed_agent_keeps_history_but_no_machine_or_work_assignment() {
    let crew = json!({"members": [
        {"id":"captain", "kind":"human"},
        {"id":"active", "kind":"agent", "machineId":"local"},
        {"id":"gone", "kind":"agent", "machineId":"local", "excluded":{"by":"captain","at":12}}
    ]});
    let view = View::new([("shared/crew", &crew)]);
    let snapshot = crew_view(&view).unwrap();
    let work = working_set(&view).unwrap();
    for members in [&snapshot.members, work["members"].as_array().unwrap()] {
        assert_eq!(members.len(), 2);
        assert_eq!(members[0]["id"], "captain");
        assert_eq!(members[1]["id"], "active");
    }
    assert_eq!(crew["members"][2]["id"], "gone");
}

// F06: a turn the server runs compiles the instructions from this view, not from the whole record.
#[test]
fn a_server_run_keeps_the_agents_profiles() {
    let crew = json!({"members": [
        {"id":"a", "name":"A", "role":"R", "kind":"agent", "profiles":["software"]}
    ]});
    let snapshot = crew_view(&View::new([("shared/crew", &crew)])).unwrap();
    let text = super::instructions::compile(&snapshot.members[0], "en").unwrap();
    assert!(text.starts_with("Software development\n"), "{text}");
}

// F45: the same cases are read by the web's test of its own copy of the rule.
#[test]
fn a_stay_on_a_reserve_is_bound_as_the_cases_say() {
    let cases: Value =
        serde_json::from_str(include_str!("../contract/reserve-binding.cases.json")).unwrap();
    for case in cases["cases"].as_array().unwrap() {
        let crew = json!({"members": [case["member"]], "subscriptions": case["subscriptions"]});
        let snapshot = crew_view(&View::new([("shared/crew", &crew)])).unwrap();
        let member = &snapshot.members[0];
        let held = member["boundSubscriptionId"].is_string();
        let read = |bound: &str, own: &str| member[if held { bound } else { own }].clone();
        let id = read("boundSubscriptionId", "subscriptionId");
        let sub = snapshot.subscriptions.iter().find(|s| s["id"] == id);
        let expect = &case["expect"];
        let name = &case["name"];
        assert_eq!(id, expect["subscriptionId"], "{name}");
        assert_eq!(sub.unwrap()["profileId"], expect["profileId"], "{name}");
        assert_eq!(read("boundModel", "model"), expect["model"], "{name}");
        assert_eq!(read("boundEffort", "effort"), expect["effort"], "{name}");
    }
}

#[test]
fn a_computer_pinned_to_an_agent_of_this_installation_names_no_place() {
    let far = "a".repeat(64);
    let mut crew = json!({
        "subscriptions": [{"id":"s", "machineId":"local"}, {"id":"far", "machineId":far}],
        "members": [
            {"id":"here", "kind":"agent", "subscriptionId":"s", "machineId":far},
            {"id":"there", "kind":"agent", "subscriptionId":"far", "machineId":far}
        ]
    });
    as_read(&mut crew);
    assert_eq!(crew["members"][0].get("machineId"), None);
    assert_eq!(crew["members"][1]["machineId"], json!(far));
}
