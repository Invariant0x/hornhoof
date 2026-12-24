//! The rule that binds an agent and names its machine, through the functions of the platform that ask it.
use app_platform::{
    documents,
    work::{
        Dispatch, Liveness, MachineOfMember, Refusal, machine_of_member, run_allowed,
        testing::TempStore, written_machine,
    },
};
use axum::Router;
use serde_json::{Value, json};
use std::cell::Cell;

/// The rule is asked through the catalog of the application.
fn catalog() {
    super::super::super::ensure_catalog();
}

fn hex(c: char) -> String {
    c.to_string().repeat(64)
}
fn member(id: &str, subscription: &str, machine: Option<Value>) -> Value {
    let mut value =
        json!({"id":id,"name":"Mira","role":"Scout","kind":"agent","subscriptionId":subscription});
    if let Some(machine) = machine {
        value["machineId"] = machine;
    }
    value
}
fn subscription(id: &str, machine: Option<Value>) -> Value {
    let mut value =
        json!({"id":id,"profileId":"prof-1","provider":"Codex","ownerId":"owner-1","enabled":true});
    if let Some(machine) = machine {
        value["machineId"] = machine;
    }
    value
}
fn crew_of(crew: &Value) -> documents::CrewSnapshot {
    catalog();
    documents::CrewSnapshot {
        members: crew["members"].as_array().unwrap().clone(),
        subscriptions: crew["subscriptions"].as_array().unwrap().clone(),
        locale: None,
    }
}
fn one(member: Value, subscription: Value) -> Value {
    json!({"members":[member],"subscriptions":[subscription]})
}
/// What the agent `agent-t` is bound to in each crew: the machine rule first, then what else a binding needs.
fn scenarios() -> Vec<(String, Value, MachineOfMember)> {
    let (a, b) = (hex('a'), hex('b'));
    let machine = |id: &str| MachineOfMember::Machine(id.into());
    let named = |own: Option<Value>, sub: Option<Value>| {
        one(member("agent-t", "sub-t", own), subscription("sub-t", sub))
    };
    let mut out = Vec::new();
    let mut add = |what: &str, crew: Value, expected: MachineOfMember| {
        out.push((what.to_owned(), crew, expected))
    };
    // The machine the agent and its subscription name.
    for (what, own, sub, expected) in [
        ("none", None, None, MachineOfMember::Local),
        (
            "null",
            Some(json!(null)),
            Some(json!(null)),
            MachineOfMember::Local,
        ),
        ("empty", Some(json!("")), None, MachineOfMember::Local),
        (
            "local twice",
            Some(json!("local")),
            Some(json!(" local ")),
            MachineOfMember::Local,
        ),
        ("the agent names one", Some(json!(a)), None, machine(&a)),
        (
            "the subscription names one",
            None,
            Some(json!(a)),
            machine(&a),
        ),
        (
            "both name the same",
            Some(json!(a)),
            Some(json!(a)),
            machine(&a),
        ),
        (
            "spaces around",
            Some(json!(format!(" {a} "))),
            None,
            machine(&a),
        ),
        (
            "the subscription is local",
            Some(json!(a)),
            Some(json!("local")),
            MachineOfMember::Local,
        ),
        (
            "the agent is local",
            Some(json!("local")),
            Some(json!(a)),
            machine(&a),
        ),
        (
            "they differ",
            Some(json!(a)),
            Some(json!(b)),
            MachineOfMember::Unbound,
        ),
        (
            "not a machine id",
            Some(json!("not-a-machine")),
            None,
            MachineOfMember::Unbound,
        ),
        (
            "63 digits",
            Some(json!(&a[..63])),
            None,
            MachineOfMember::Unbound,
        ),
        ("a number", Some(json!(5)), None, MachineOfMember::Unbound),
        ("a list", Some(json!(["a"])), None, MachineOfMember::Unbound),
        (
            "the subscription is not a machine id",
            None,
            Some(json!("not-a-machine")),
            MachineOfMember::Unbound,
        ),
        (
            "the subscription is a number",
            Some(json!(a)),
            Some(json!(7)),
            MachineOfMember::Unbound,
        ),
    ] {
        add(what, named(own, sub), expected);
    }
    // What else a binding needs.
    let mut disabled = subscription("sub-t", None);
    disabled["enabled"] = json!(false);
    add(
        "disabled subscription",
        one(member("agent-t", "sub-t", None), disabled),
        MachineOfMember::Unbound,
    );
    let mut no_flag = subscription("sub-t", None);
    no_flag.as_object_mut().unwrap().remove("enabled");
    add(
        "subscription without the flag",
        one(member("agent-t", "sub-t", None), no_flag),
        MachineOfMember::Unbound,
    );
    for profile in [json!(null), json!(""), json!("two words"), json!(5)] {
        let mut sub = subscription("sub-t", None);
        sub["profileId"] = profile.clone();
        add(
            &format!("profile {profile}"),
            one(member("agent-t", "sub-t", None), sub),
            MachineOfMember::Unbound,
        );
    }
    add(
        "an unknown subscription",
        one(
            member("agent-t", "sub-other", None),
            subscription("sub-t", None),
        ),
        MachineOfMember::Unbound,
    );
    let mut human = member("agent-t", "sub-t", None);
    human["kind"] = json!("human");
    add(
        "a human",
        one(human, subscription("sub-t", None)),
        MachineOfMember::NotAnAgent,
    );
    for field in ["name", "role"] {
        let mut nameless = member("agent-t", "sub-t", None);
        nameless[field] = json!("  ");
        add(
            &format!("no {field}"),
            one(nameless, subscription("sub-t", None)),
            MachineOfMember::Unbound,
        );
    }
    add(
        "another member only",
        one(
            member("agent-x", "sub-t", None),
            subscription("sub-t", None),
        ),
        MachineOfMember::Unbound,
    );
    // Twice the same id: the first one that can be a subscription, the first agent.
    let mut off = subscription("sub-t", Some(json!(b)));
    off["enabled"] = json!(false);
    add(
        "the first enabled subscription of an id wins",
        json!({"members":[member("agent-t","sub-t",None)],"subscriptions":[off,subscription("sub-t",Some(json!(a))),subscription("sub-t",Some(json!(b)))]}),
        machine(&a),
    );
    add(
        "the first agent of an id wins",
        json!({"members":[member("agent-t","sub-t",Some(json!(a))),member("agent-t","sub-t",Some(json!(b)))],"subscriptions":[subscription("sub-t",None)]}),
        machine(&a),
    );
    let mut nameless = member("agent-t", "sub-t", Some(json!(a)));
    nameless["name"] = json!("");
    add(
        "an agent of that id that cannot be bound takes the id",
        json!({"members":[nameless,member("agent-t","sub-t",Some(json!(b)))],"subscriptions":[subscription("sub-t",None)]}),
        MachineOfMember::Unbound,
    );
    out
}

#[test]
fn the_machine_of_an_agent_follows_the_one_rule_for_every_crew() {
    for (what, crew, expected) in scenarios() {
        assert_eq!(
            machine_of_member(&crew_of(&crew), "agent-t"),
            expected,
            "{what}"
        );
    }
}

#[test]
fn a_letter_of_a_seated_agent_is_kept_under_the_computer_the_rule_names() {
    let (a, b) = (hex('a'), hex('b'));
    for (own, sub) in [
        (None, Some(a.clone())),
        (Some(b), Some("local".to_owned())),
        (Some(a.clone()), None),
        (None, None),
    ] {
        let crew = crew_of(&one(
            member("agent-t", "sub-t", own.map(Value::from)),
            subscription("sub-t", sub.map(Value::from)),
        ));
        let written = written_machine(&crew.subscriptions[0], &crew.members[0]);
        let named = match written.filter(|m| m != "local") {
            Some(id) => MachineOfMember::Machine(id),
            None => MachineOfMember::Local,
        };
        assert_eq!(machine_of_member(&crew, "agent-t"), named);
    }
}

#[test]
fn work_binds_the_agents_the_contract_binds_to_the_machine_it_names() {
    catalog();
    for (what, crew, expected) in scenarios() {
        let tmp = TempStore::new();
        tmp.write_crew(crew);
        let dispatch = Dispatch::for_test(Router::new(), tmp.store.clone());
        let snapshot = documents::crew_snapshot(&tmp.store).unwrap().unwrap();
        assert_eq!(machine_of_member(&snapshot, "agent-t"), expected, "{what}");
        let bound = dispatch.bound_agent("agent-t").unwrap();
        match expected {
            MachineOfMember::Unbound | MachineOfMember::NotAnAgent => {
                assert_eq!(bound, None, "{what}")
            }
            MachineOfMember::Local | MachineOfMember::Machine(_) => {
                let agent = bound.expect(&what);
                let named = match &expected {
                    MachineOfMember::Machine(id) => Some(id.clone()),
                    _ => None,
                };
                assert_eq!(agent.machine_id, named, "{what}");
            }
        }
    }
}

fn crew_on(machine: Option<String>) -> documents::CrewSnapshot {
    crew_of(&one(
        member("agent-t", "sub-t", machine.map(Value::from)),
        subscription("sub-t", None),
    ))
}
fn live_of(calls: &Cell<usize>, state: Liveness) -> impl Fn(&str) -> Liveness + '_ {
    move |_| {
        calls.set(calls.get() + 1);
        state
    }
}

#[test]
fn a_run_starts_on_the_machine_of_the_agent_and_nowhere_else() {
    let (x, y, z) = (hex('a'), hex('b'), hex('c'));
    let calls = Cell::new(0);
    // The crew document as the crew slice keeps it: the agent and its subscription belong to `p1`, whose machines are X and Z;
    // Y is `p2`'s. The rule does not look at who owns a machine: a second machine of the same person is not the agent's.
    let tmp = TempStore::new();
    let mut owned = subscription("sub-t", None);
    owned["ownerId"] = json!("p1");
    tmp.write_crew(json!({
        "members": [member("agent-t", "sub-t", Some(json!(x)))],
        "subscriptions": [owned],
        "machines": [
            {"id": x, "ownerId": "p1"},
            {"id": z, "ownerId": "p1"},
            {"id": y, "ownerId": "p2"}
        ]
    }));
    let on_x = documents::crew_snapshot(&tmp.store).unwrap().unwrap();
    let run = |crew: &documents::CrewSnapshot, here: MachineOfMember| {
        run_allowed(crew, "agent-t", &here, live_of(&calls, Liveness::Online))
    };
    assert_eq!(run(&on_x, MachineOfMember::Machine(x.clone())), Ok(()));
    assert_eq!(calls.get(), 1, "the machine is asked once");
    // Another machine, a second one of the same person, this installation, nowhere: all foreign; nobody is asked.
    for here in [
        MachineOfMember::Machine(y.clone()),
        MachineOfMember::Machine(z.clone()),
        MachineOfMember::Local,
        MachineOfMember::Unbound,
    ] {
        calls.set(0);
        assert_eq!(run(&on_x, here.clone()), Err(Refusal::Foreign), "{here:?}");
        assert_eq!(calls.get(), 0, "{here:?}");
    }
    // An agent of this installation runs here, always, without asking; not on a machine.
    calls.set(0);
    let local = crew_on(None);
    assert_eq!(run(&local, MachineOfMember::Local), Ok(()));
    assert_eq!(
        run(&local, MachineOfMember::Machine(x)),
        Err(Refusal::Foreign)
    );
    assert_eq!(calls.get(), 0);
}

#[test]
fn a_machine_that_is_offline_or_revoked_takes_no_run() {
    let x = hex('a');
    let crew = crew_on(Some(x.clone()));
    let asked = Cell::new(0);
    let here = MachineOfMember::Machine(x.clone());
    for (state, refusal) in [
        (Liveness::Offline, Refusal::Offline),
        (Liveness::Revoked, Refusal::Revoked),
    ] {
        let live = |id: &str| {
            assert_eq!(id, x);
            asked.set(asked.get() + 1);
            state
        };
        assert_eq!(run_allowed(&crew, "agent-t", &here, live), Err(refusal));
    }
    assert_eq!(asked.get(), 2);
    assert_eq!(
        run_allowed(&crew, "agent-t", &here, |_| Liveness::Online),
        Ok(())
    );
}

#[test]
fn an_agent_that_is_not_bound_has_no_run_anywhere_and_nobody_is_asked() {
    let calls = Cell::new(0);
    let x = hex('a');
    let unbound = crew_of(&one(
        member("agent-t", "sub-t", Some(json!("not-a-machine"))),
        subscription("sub-t", None),
    ));
    for here in [
        MachineOfMember::Local,
        MachineOfMember::Machine(x.clone()),
        MachineOfMember::Unbound,
    ] {
        for (crew, id) in [(&unbound, "agent-t"), (&crew_on(Some(x.clone())), "nobody")] {
            let result = run_allowed(crew, id, &here, live_of(&calls, Liveness::Online));
            assert_eq!(result, Err(Refusal::Unbound), "{here:?} {id}");
        }
    }
    assert_eq!(calls.get(), 0);
}

fn person(id: &str, kind: Option<&str>) -> Value {
    let mut value = json!({"id":id,"name":"Captain","role":"Owner","subscriptionId":"sub-t"});
    if let Some(kind) = kind {
        value["kind"] = json!(kind);
    }
    value
}

#[test]
fn a_member_that_is_not_an_agent_is_told_apart_from_one_that_is_not_there_or_not_bound() {
    let crew = |members: Vec<Value>| {
        crew_of(&json!({"members":members,"subscriptions":[subscription("sub-t", None)]}))
    };
    let with_people = crew(vec![
        person("human-1", Some("human")),
        person("robot-1", Some("robot")),
        person("kindless", None),
        person(" spaced ", Some("human")),
        member("agent-t", "sub-t", None),
        member("agent-off", "sub-none", None),
    ]);
    for id in ["human-1", "robot-1", "kindless", "spaced"] {
        assert_eq!(
            machine_of_member(&with_people, id),
            MachineOfMember::NotAnAgent,
            "{id}"
        );
    }
    // Nobody with this id, an agent that is not bound, an id that is not an id: not found, not «not an agent».
    for id in ["nobody", "agent-off", "", "  "] {
        assert_eq!(
            machine_of_member(&with_people, id),
            MachineOfMember::Unbound,
            "{id:?}"
        );
    }
    assert_eq!(
        machine_of_member(&with_people, "agent-t"),
        MachineOfMember::Local
    );
    assert_eq!(
        machine_of_member(&crew(Vec::new()), "human-1"),
        MachineOfMember::Unbound
    );
}

#[test]
fn nothing_runs_for_a_member_that_is_not_an_agent_and_nobody_is_asked() {
    let calls = Cell::new(0);
    let crew = crew_of(&json!({
        "members": [person("human-1", Some("human")), member("agent-t", "sub-t", Some(json!(hex('a'))))],
        "subscriptions": [subscription("sub-t", None)]
    }));
    for here in [
        MachineOfMember::Local,
        MachineOfMember::Machine(hex('a')),
        MachineOfMember::Unbound,
        MachineOfMember::NotAnAgent,
    ] {
        let result = run_allowed(&crew, "human-1", &here, live_of(&calls, Liveness::Online));
        assert_eq!(result, Err(Refusal::NotAnAgent), "{here:?}");
    }
    assert_eq!(calls.get(), 0);
    // An id nobody has is still «not bound», not «not an agent».
    let unknown = run_allowed(
        &crew,
        "nobody",
        &MachineOfMember::Local,
        live_of(&calls, Liveness::Online),
    );
    assert_eq!(unknown, Err(Refusal::Unbound));
}

#[test]
fn when_a_person_and_an_agent_share_an_id_the_agent_is_the_one_work_binds_and_the_contract_finds() {
    for people_first in [true, false] {
        let mut members = vec![member("shared", "sub-t", Some(json!(hex('a'))))];
        let human = person("shared", Some("human"));
        if people_first {
            members.insert(0, human);
        } else {
            members.push(human);
        }
        let crew = json!({"members":members,"subscriptions":[subscription("sub-t", None)]});
        assert_eq!(
            machine_of_member(&crew_of(&crew), "shared"),
            MachineOfMember::Machine(hex('a')),
            "people first: {people_first}"
        );
        let tmp = TempStore::new();
        tmp.write_crew(crew);
        let dispatch = Dispatch::for_test(Router::new(), tmp.store.clone());
        let staff = dispatch.staff().unwrap();
        assert_eq!(staff.len(), 1, "the person is not bound, the agent is once");
        let bound = dispatch.bound_agent("shared").unwrap().unwrap();
        assert_eq!(bound.machine_id, Some(hex('a')));
    }
}

#[test]
fn the_subscription_the_permissions_are_bound_to_need_not_be_enabled_and_is_named_only_when_it_is_there()
 {
    catalog();
    let mut off = subscription("sub-other", None);
    off["enabled"] = json!(false);
    for (named, bound) in [("sub-other", Some("sub-other")), ("sub-gone", None)] {
        let mut agent = member("agent-t", "sub-t", None);
        agent["boundSubscriptionId"] = json!(named);
        let crew = crew_of(&json!({
            "members": [agent],
            "subscriptions": [subscription("sub-t", None), off.clone()]
        }));
        let seat = super::seat(&crew, &crew.members[0]).unwrap();
        assert_eq!(seat.subscription.id, "sub-t");
        assert_eq!(seat.bound.map(|s| s.id).as_deref(), bound, "{named}");
    }
}
