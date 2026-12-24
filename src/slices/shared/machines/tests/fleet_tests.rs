use super::super::protocol::{Transport, digest, now};
use super::*;
use app_platform::{
    documents::CrewSnapshot,
    work::{MachineOfMember, machine_of_member},
};
use axum::http::StatusCode;
use serde_json::json;
use std::collections::BTreeSet;

const ORIGIN: &str = "https://studio.example";

fn who(id: &str, owner: bool) -> Principal {
    Principal {
        id: id.into(),
        name: id.into(),
        email: String::new(),
        owner,
    }
}
fn machine_id(c: char) -> String {
    c.to_string().repeat(64)
}
fn join(c: char, cpu: u8, ram: u8) -> Join {
    Join {
        machine: machine_id(c),
        name: "Studio".into(),
        cores: 8,
        memory_mb: 16_384,
        cpu_percent: cpu,
        ram_percent: ram,
        origin: ORIGIN.into(),
    }
}
/// A machine of a person, on the fleet, online now; 8 cores and 16 GiB, of which half is given: 4 cores, 8192 MB.
fn add(fleet: &mut Fleet, person: &str, c: char) -> String {
    let id = machine_id(c);
    fleet.machines.insert(
        id.clone(),
        FleetMachine {
            hardware: None,
            id: id.clone(),
            owner_id: person.into(),
            name: format!("{person}-{c}"),
            cores: 8,
            memory_mb: 16_384,
            cpu_percent: 50,
            ram_percent: 50,
            revoked: false,
            phones: None,
            seen: now(),
            version: None,
        },
    );
    id
}
fn agent(id: &str, profile: &str) -> Agent {
    Agent {
        id: id.into(),
        profile_id: profile.into(),
    }
}
fn want(cores: f64, memory_mb: f64) -> Need {
    Need { cores, memory_mb }
}
/// The crew as the platform hands it over: an agent names its machine itself, or none (this installation).
fn crew(agents: &[(&str, Option<&str>)]) -> CrewSnapshot {
    super::super::super::ensure_catalog();
    let members = agents
        .iter()
        .map(|(id, machine)| {
            let mut member =
                json!({"id":id,"name":"Mira","role":"Scout","kind":"agent","subscriptionId":"sub"});
            if let Some(machine) = machine {
                member["machineId"] = json!(machine);
            }
            member
        })
        .collect();
    CrewSnapshot {
        members,
        subscriptions: vec![
            json!({"id":"sub","profileId":"prof-1","provider":"Codex","ownerId":"owner-1","enabled":true}),
        ],
        locale: None,
    }
}
/// The same crew with a person among the members.
fn with_person(mut snapshot: CrewSnapshot, id: &str) -> CrewSnapshot {
    snapshot
        .members
        .push(json!({"id":id,"name":"Captain","role":"Owner","kind":"human"}));
    snapshot
}
fn error_of<T>(result: Result<T>) -> StatusCode {
    result.err().expect("a refusal").0
}
fn runs_on(placement: &Placement) -> Option<&str> {
    match placement {
        Placement::Run { machine_id, .. } => Some(machine_id),
        Placement::Local { .. } | Placement::Wait { .. } => None,
    }
}
fn waits(reason: WaitReason) -> Placement {
    Placement::Wait { reason }
}
/// One person, three machines, an agent of the crew on each (the model the step is accepted on).
fn three_machines() -> (Fleet, [String; 3], CrewSnapshot) {
    let mut fleet = Fleet::default();
    let machines = [
        add(&mut fleet, "alice", 'a'),
        add(&mut fleet, "alice", 'b'),
        add(&mut fleet, "alice", 'c'),
    ];
    let crew = crew(&[
        ("a1", Some(machines[0].as_str())),
        ("a2", Some(machines[1].as_str())),
        ("a3", Some(machines[2].as_str())),
    ]);
    (fleet, machines, crew)
}

#[test]
fn a_person_issues_a_code_for_their_own_computer_and_the_book_keeps_only_its_digest() {
    let mut fleet = Fleet::default();
    let before = now();
    let issued = fleet.issue_code("alice", ORIGIN).unwrap();
    let after = now();
    assert!(!issued.code.is_empty());
    assert!((before + 86_400..=after + 86_400).contains(&issued.expires));
    assert_eq!(fleet.pending(&who("alice", false)), Some(issued.expires));
    let stored = serde_json::to_string(&fleet).unwrap();
    assert!(!stored.contains(&issued.code), "the code is not kept");
    assert!(stored.contains(&digest(issued.code.as_bytes())));
}

#[test]
fn only_the_person_who_issued_a_code_knows_that_one_exists() {
    let mut fleet = Fleet::default();
    let issued = fleet.issue_code("alice", ORIGIN).unwrap();
    assert_eq!(fleet.pending(&who("alice", false)), Some(issued.expires));
    for viewer in [who("bob", false), who("captain", true)] {
        assert_eq!(fleet.pending(&viewer), None, "{}", viewer.id);
    }
}

#[test]
fn a_code_is_used_once_and_gives_the_machine_of_the_person_who_issued_it() {
    let mut fleet = Fleet::default();
    let alice = fleet.issue_code("alice", ORIGIN).unwrap();
    let bob = fleet.issue_code("bob", ORIGIN).unwrap();
    let machine = fleet.redeem(&alice.code, join('a', 50, 50)).unwrap();
    assert_eq!(machine.id, machine_id('a'));
    assert_eq!(machine.owner_id, "alice");
    assert_eq!((machine.cpu_percent, machine.ram_percent), (50, 50));
    assert!(!machine.revoked);
    assert_eq!(fleet.machines[&machine_id('a')].owner_id, "alice");
    // Once: the same code again, a code that was never issued.
    assert_eq!(
        error_of(fleet.redeem(&alice.code, join('b', 50, 50))),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        error_of(fleet.redeem("never-issued", join('b', 50, 50))),
        StatusCode::FORBIDDEN
    );
    assert_eq!(fleet.machines.len(), 1);
    assert_eq!(fleet.pending(&who("alice", false)), None);
    // The code of another person gives that person's machine.
    let other = fleet.redeem(&bob.code, join('c', 100, 100)).unwrap();
    assert_eq!(other.owner_id, "bob");
}

#[test]
fn the_end_of_a_code_is_exact_it_is_refused_at_its_second_and_after_and_taken_two_seconds_before() {
    for (shift, accepted) in [(0_i64, false), (-1, false), (2, true)] {
        let mut fleet = Fleet::default();
        let issued = fleet.issue_code("alice", ORIGIN).unwrap();
        fleet.codes.get_mut("alice").unwrap().expires = now().checked_add_signed(shift).unwrap();
        let result = fleet.redeem(&issued.code, join('a', 50, 50));
        assert_eq!(result.is_ok(), accepted, "the end at now{shift:+}");
        if !accepted {
            assert_eq!(error_of(result), StatusCode::FORBIDDEN);
            assert!(fleet.machines.is_empty());
            assert_eq!(fleet.pending(&who("alice", false)), None);
        }
    }
}

#[test]
fn a_new_code_ends_the_old_one_of_that_person_and_leaves_the_codes_of_others() {
    let mut fleet = Fleet::default();
    let first = fleet.issue_code("alice", ORIGIN).unwrap();
    let bob = fleet.issue_code("bob", ORIGIN).unwrap();
    let second = fleet.issue_code("alice", ORIGIN).unwrap();
    assert_ne!(first.code, second.code);
    assert_eq!(fleet.codes.len(), 2);
    assert_eq!(
        error_of(fleet.redeem(&first.code, join('a', 50, 50))),
        StatusCode::FORBIDDEN
    );
    assert!(fleet.redeem(&second.code, join('a', 50, 50)).is_ok());
    assert!(fleet.redeem(&bob.code, join('b', 50, 50)).is_ok());
}

#[test]
fn the_share_of_a_machine_is_from_ten_to_one_hundred_percent_both_ends_allowed() {
    let cases = [
        (10, 10, true),
        (50, 100, true),
        (100, 50, true),
        (100, 100, true),
        (9, 50, false),
        (50, 9, false),
        (101, 50, false),
        (50, 101, false),
        (0, 0, false),
    ];
    for (cpu, ram, accepted) in cases {
        let mut fleet = Fleet::default();
        let issued = fleet.issue_code("alice", ORIGIN).unwrap();
        let result = fleet.redeem(&issued.code, join('a', cpu, ram));
        assert_eq!(result.is_ok(), accepted, "cpu {cpu}, ram {ram}");
        if accepted {
            let machine = result.unwrap();
            assert_eq!((machine.cpu_percent, machine.ram_percent), (cpu, ram));
        } else {
            assert_eq!(error_of(result), StatusCode::BAD_REQUEST);
            assert!(fleet.machines.is_empty());
        }
    }
}

#[test]
fn the_fleet_lives_in_the_book_and_an_old_book_without_it_still_reads() {
    use super::super::directory::Book;
    // With a pair by a link in it, as such a book was written: read, and the pair is gone with the next write.
    let old: Book = serde_json::from_str(
        r#"{"remotes":{"aa":{"name":"Desk","origin":"https://desk.example","grant":"g"}},
            "peers":{"bb":{"name":"Phone","origin":"https://phone.example","grant":"g","seen":1,"profiles":["main"],"allow_new":false,"replay":{}}}}"#,
    )
    .unwrap();
    let written = serde_json::to_value(&old).unwrap();
    assert!(
        written.get("remotes").is_none() && written.get("peers").is_none(),
        "{written}"
    );
    assert!(old.fleet.machines.is_empty() && old.fleet.codes.is_empty());
    let mut book = Book::default();
    add(&mut book.fleet, "alice", 'a');
    book.fleet.codes.insert(
        "alice".into(),
        JoinCode {
            digest: "d".repeat(64),
            expires: 7,
            origin: ORIGIN.into(),
        },
    );
    book.fleet.boxes.insert(
        "b1".into(),
        Booking {
            machine: machine_id('a'),
            agent: "a1".into(),
            need: want(1.0, 1.0),
        },
    );
    let kept: Book = serde_json::from_str(&serde_json::to_string(&book).unwrap()).unwrap();
    assert_eq!(kept.fleet.machines[&machine_id('a')].owner_id, "alice");
    assert_eq!(kept.fleet.codes["alice"].expires, 7);
    assert!(
        !serde_json::to_string(&book.fleet)
            .unwrap()
            .contains("assignments"),
        "the fleet keeps no assignment: where an agent runs is in the crew"
    );
    assert!(
        kept.fleet.boxes.is_empty(),
        "the boxes do not outlive the process"
    );
    // The machine is written as the screen and the other side read it.
    let written = serde_json::to_value(&book.fleet.machines[&machine_id('a')]).unwrap();
    for key in [
        "id",
        "ownerId",
        "name",
        "cpuPercent",
        "ramPercent",
        "revoked",
    ] {
        assert!(written.get(key).is_some(), "{key}");
    }
}

#[test]
fn the_budget_is_the_share_of_the_cores_and_of_the_memory() {
    let mut fleet = Fleet::default();
    let id = add(&mut fleet, "alice", 'a');
    assert_eq!(
        budget(&fleet.machines[&id]),
        Budget {
            cores: 4.0,
            memory_mb: 8192.0
        }
    );
    let machine = fleet.machines.get_mut(&id).unwrap();
    (machine.cpu_percent, machine.ram_percent) = (100, 25);
    assert_eq!(
        budget(machine),
        Budget {
            cores: 8.0,
            memory_mb: 4096.0
        }
    );
}

#[test]
fn a_code_works_only_for_the_address_it_was_issued_for_and_a_refusal_does_not_burn_it() {
    let mut fleet = Fleet::default();
    let issued = fleet.issue_code("alice", ORIGIN).unwrap();
    assert_eq!(issued.origin, ORIGIN);
    assert_eq!(fleet.codes["alice"].origin, ORIGIN);
    for other in [
        "https://other.example",
        "http://192.168.1.10",
        "https://studio.example:8443",
        "",
    ] {
        let mut asked = join('a', 50, 50);
        asked.origin = other.into();
        assert_eq!(
            error_of(fleet.redeem(&issued.code, asked)),
            StatusCode::FORBIDDEN,
            "{other:?}"
        );
    }
    assert!(fleet.machines.is_empty());
    assert_eq!(fleet.pending(&who("alice", false)), Some(issued.expires));
    // The address a machine is let in by is the one the project is published at now: when the publication is changed or turned
    // off (no address to give) a code issued for the old one does not work, and it is still there for the address it was for.
    for now_published in [
        "https://studio.example:8443",
        "https://studio-2.example",
        "",
    ] {
        let mut asked = join('a', 50, 50);
        asked.origin = now_published.into();
        assert_eq!(
            error_of(fleet.redeem(&issued.code, asked)),
            StatusCode::FORBIDDEN
        );
    }
    assert!(fleet.redeem(&issued.code, join('a', 50, 50)).is_ok());
    // A code needs an address to be issued for.
    assert_eq!(
        error_of(fleet.issue_code("alice", "")),
        StatusCode::BAD_REQUEST
    );
}

#[test]
fn agents_of_one_machine_share_its_budget_and_the_box_that_does_not_fit_waits_there() {
    let mut fleet = Fleet::default();
    let id = add(&mut fleet, "alice", 'a');
    let crew = crew(&[("a1", Some(id.as_str())), ("a2", Some(id.as_str()))]);
    let (one, two) = (agent("a1", "p1"), agent("a2", "p2"));
    assert_eq!(
        runs_on(&fleet.reserve(&crew, "b1", &one, want(3.0, 1024.0))),
        Some(id.as_str())
    );
    // Cores: 3 and 3 are more than 4.
    assert_eq!(
        fleet.reserve(&crew, "b2", &two, want(3.0, 1024.0)),
        waits(WaitReason::Cores)
    );
    // Memory: 1024 and 8000 are more than 8192.
    assert_eq!(
        fleet.reserve(&crew, "b3", &two, want(1.0, 8000.0)),
        waits(WaitReason::Memory)
    );
    assert_eq!(fleet.boxes_on(&id), 1);
    // To the last core and the last megabyte it fits.
    assert_eq!(
        runs_on(&fleet.reserve(&crew, "b4", &two, want(1.0, 7168.0))),
        Some(id.as_str())
    );
    assert_eq!(fleet.boxes_on(&id), 2);
    assert_eq!(
        fleet.reserve(&crew, "b5", &two, want(0.5, 1.0)),
        waits(WaitReason::Cores)
    );
    // A box that stopped gives its room back, and the one that waited takes it on the same machine.
    fleet.release("b1");
    fleet.release("never-booked");
    assert_eq!(fleet.boxes_on(&id), 1);
    assert_eq!(
        runs_on(&fleet.reserve(&crew, "b2", &two, want(3.0, 1024.0))),
        Some(id.as_str())
    );
    assert_eq!(fleet.boxes_on(&id), 2);
}

#[test]
fn where_an_agent_runs_is_read_from_the_crew_alone_and_each_case_has_its_own_answer() {
    let mut fleet = Fleet::default();
    let id = add(&mut fleet, "alice", 'a');
    let old_pair = machine_id('e');
    let crew = with_person(
        crew(&[
            ("bound", Some(id.as_str())),
            ("here", None),
            ("on-a-pair", Some(old_pair.as_str())),
        ]),
        "captain",
    );
    let need = want(1.0, 512.0);
    // No such agent in the crew: not assigned. A person: not an agent.
    assert_eq!(
        fleet.place(&crew, &agent("stranger", "p"), need),
        waits(WaitReason::Unassigned)
    );
    assert_eq!(
        fleet.place(&crew, &agent("captain", "p"), need),
        waits(WaitReason::NotAnAgent)
    );
    // No machine named: this installation, which has no budget of the fleet and books nothing.
    assert_eq!(
        fleet.reserve(&crew, "x", &agent("here", "p-here"), need),
        Placement::Local {
            profile_id: "p-here".into()
        }
    );
    assert_eq!(fleet.boxes.len(), 0);
    // A machine the fleet does not know (an earlier pair): waits, nothing is booked on any machine of the fleet.
    assert_eq!(
        fleet.reserve(&crew, "y", &agent("on-a-pair", "p"), need),
        waits(WaitReason::NotInFleet)
    );
    assert_eq!(fleet.boxes_on(&id), 0);
    // A machine of the fleet: runs there, with the profile of the agent.
    assert_eq!(
        fleet.place(&crew, &agent("bound", "p-bound"), need),
        Placement::Run {
            machine_id: id.clone(),
            profile_id: "p-bound".into()
        }
    );
}

#[test]
fn n1_the_box_of_an_agent_never_goes_to_another_machine_even_a_free_one_of_the_same_owner() {
    let (mut fleet, [first, second, third], crew) = three_machines();
    // A second agent of the first machine fills it.
    let crew = {
        let mut crew = crew;
        crew.members.push(
            json!({"id":"a1b","name":"Mira","role":"Scout","kind":"agent","subscriptionId":"sub","machineId":first}),
        );
        crew
    };
    assert_eq!(
        runs_on(&fleet.reserve(&crew, "fill", &agent("a1b", "p"), want(4.0, 1024.0))),
        Some(first.as_str())
    );
    let a1 = agent("a1", "p1");
    assert_eq!(
        fleet.place(&crew, &a1, want(1.0, 512.0)),
        waits(WaitReason::Cores)
    );
    assert_eq!(
        fleet.reserve(&crew, "x", &a1, want(1.0, 512.0)),
        waits(WaitReason::Cores)
    );
    // The others are free and online, and nothing was sent to them.
    assert_eq!((fleet.boxes_on(&second), fleet.boxes_on(&third)), (0, 0));
    assert_eq!(fleet.boxes_on(&first), 1);
}

#[test]
fn n2_an_offline_machine_makes_its_agent_wait_with_that_reason_and_nothing_takes_its_place() {
    let (mut fleet, [first, second, third], crew) = three_machines();
    fleet.machines.get_mut(&first).unwrap().seen = 0;
    let a1 = agent("a1", "p1");
    assert_eq!(
        fleet.place(&crew, &a1, want(1.0, 512.0)),
        waits(WaitReason::Offline)
    );
    assert_eq!(
        fleet.reserve(&crew, "x", &a1, want(1.0, 512.0)),
        waits(WaitReason::Offline)
    );
    assert_eq!(
        (
            fleet.boxes_on(&first),
            fleet.boxes_on(&second),
            fleet.boxes_on(&third)
        ),
        (0, 0, 0)
    );
    // It is back: the same agent runs on the same machine.
    fleet.machines.get_mut(&first).unwrap().seen = now();
    assert_eq!(
        runs_on(&fleet.place(&crew, &a1, want(1.0, 512.0))),
        Some(first.as_str())
    );
}

#[test]
fn n3_waiting_and_trying_again_never_changes_the_machine() {
    let (mut fleet, [first, second, third], mut crew) = three_machines();
    crew.members.push(
        json!({"id":"a1b","name":"Mira","role":"Scout","kind":"agent","subscriptionId":"sub","machineId":first}),
    );
    fleet.reserve(&crew, "fill", &agent("a1b", "p"), want(4.0, 1024.0));
    let a1 = agent("a1", "p1");
    for _ in 0..3 {
        assert_eq!(
            fleet.reserve(&crew, "again", &a1, want(1.0, 512.0)),
            waits(WaitReason::Cores)
        );
    }
    assert_eq!((fleet.boxes_on(&second), fleet.boxes_on(&third)), (0, 0));
    fleet.release("fill");
    let placement = fleet.reserve(&crew, "again", &a1, want(1.0, 512.0));
    assert_eq!(runs_on(&placement), Some(first.as_str()));
    assert_eq!((fleet.boxes_on(&second), fleet.boxes_on(&third)), (0, 0));
}

#[test]
fn n4_a_revoked_machine_makes_its_agent_wait_with_that_reason_and_the_agent_is_not_moved() {
    let (mut fleet, [first, second, third], crew) = three_machines();
    fleet.machines.get_mut(&first).unwrap().revoked = true;
    let a1 = agent("a1", "p1");
    assert_eq!(
        fleet.place(&crew, &a1, want(1.0, 512.0)),
        waits(WaitReason::Revoked)
    );
    assert_eq!(
        fleet.reserve(&crew, "x", &a1, want(1.0, 512.0)),
        waits(WaitReason::Revoked)
    );
    // The crew still says where it is; the fleet cannot say anything else.
    assert_eq!(
        machine_of_member(&crew, "a1"),
        MachineOfMember::Machine(first.clone())
    );
    assert_eq!(
        (
            fleet.boxes_on(&first),
            fleet.boxes_on(&second),
            fleet.boxes_on(&third)
        ),
        (0, 0, 0)
    );
    // Revoked comes before offline: it is not told as an outage.
    fleet.machines.get_mut(&first).unwrap().seen = 0;
    assert_eq!(
        fleet.place(&crew, &a1, want(1.0, 512.0)),
        waits(WaitReason::Revoked)
    );
}

#[test]
fn n5_an_order_goes_only_to_the_machine_the_crew_names_for_its_agent_and_only_that_machine_accepts_it()
 {
    let (mut fleet, [first, second, _], crew) = three_machines();
    let a1 = agent("a1", "p1");
    assert_eq!(
        runs_on(&fleet.reserve(&crew, "b1", &a1, want(1.0, 512.0))),
        Some(first.as_str())
    );
    let order = fleet.order_for(&crew, &first, "b1").unwrap();
    assert_eq!(
        order,
        Order {
            machine_id: first.clone(),
            box_id: "b1".into(),
            agent_id: "a1".into()
        }
    );
    let me = |id: &str, agents: &[&str]| Me {
        id: id.into(),
        agents: agents
            .iter()
            .map(|a| a.to_string())
            .collect::<BTreeSet<_>>(),
    };
    assert!(accept(&order, &me(first.as_str(), &["a1"])).is_ok());
    // No order for the box on another machine, nor for a box that was never booked.
    assert_eq!(
        error_of(fleet.order_for(&crew, &second, "b1")),
        StatusCode::FORBIDDEN
    );
    assert!(fleet.order_for(&crew, &first, "never-booked").is_err());
    // The other machine refuses the order of this agent, the same order sent to it, and an order it forged for itself.
    assert!(accept(&order, &me(second.as_str(), &["a2"])).is_err());
    let retargeted = Order {
        machine_id: second.clone(),
        ..order.clone()
    };
    assert!(accept(&retargeted, &me(second.as_str(), &["a2"])).is_err());
    assert!(accept(&order, &me(second.as_str(), &["a1", "a2"])).is_err());
    // A machine does not take an order of an agent that is not assigned to it, even addressed to it.
    assert!(accept(&order, &me(first.as_str(), &["a2"])).is_err());
}

#[test]
fn an_order_is_given_only_while_the_crew_still_names_that_machine_for_the_agent() {
    let (mut fleet, [first, second, _], crew) = three_machines();
    let a1 = agent("a1", "p1");
    fleet.reserve(&crew, "b1", &a1, want(1.0, 512.0));
    assert!(fleet.order_for(&crew, &first, "b1").is_ok());
    // The crew moved the agent: the box booked on the first machine gets no order, there or on the new one.
    let moved = crew_moved(&crew, "a1", Some(second.as_str()));
    assert_eq!(
        error_of(fleet.order_for(&moved, &first, "b1")),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        error_of(fleet.order_for(&moved, &second, "b1")),
        StatusCode::FORBIDDEN
    );
    // The agent is now this installation's, or not an agent at all, or gone: no order.
    for crew in [
        crew_moved(&crew, "a1", None),
        with_person(crew_without(&crew, "a1"), "a1"),
        crew_without(&crew, "a1"),
    ] {
        assert_eq!(
            error_of(fleet.order_for(&crew, &first, "b1")),
            StatusCode::FORBIDDEN
        );
    }
}
fn crew_moved(snapshot: &CrewSnapshot, agent: &str, machine: Option<&str>) -> CrewSnapshot {
    let mut moved = snapshot.clone();
    for member in &mut moved.members {
        if member["id"] == agent {
            match machine {
                Some(machine) => member["machineId"] = json!(machine),
                None => {
                    member.as_object_mut().unwrap().remove("machineId");
                }
            }
        }
    }
    moved
}
fn crew_without(snapshot: &CrewSnapshot, agent: &str) -> CrewSnapshot {
    let mut rest = snapshot.clone();
    rest.members.retain(|member| member["id"] != agent);
    rest
}

#[test]
fn n7_after_a_revoke_the_crew_names_another_machine_and_the_agent_runs_there_with_no_release_first()
{
    let mut fleet = Fleet::default();
    let (first, second) = (add(&mut fleet, "alice", 'a'), add(&mut fleet, "bob", 'b'));
    let a1 = agent("a1", "p1");
    let crew = crew(&[("a1", Some(first.as_str()))]);
    fleet.revoke(&who("alice", false), &first).unwrap();
    assert_eq!(
        fleet.place(&crew, &a1, want(1.0, 512.0)),
        waits(WaitReason::Revoked)
    );
    // Nothing moves it by itself: it waits, and no other machine was asked to take a box.
    assert_eq!(
        fleet.reserve(&crew, "x", &a1, want(1.0, 512.0)),
        waits(WaitReason::Revoked)
    );
    assert_eq!((fleet.boxes_on(&first), fleet.boxes_on(&second)), (0, 0));
    // The crew names another machine: it runs there at once.
    let moved = crew_moved(&crew, "a1", Some(second.as_str()));
    assert_eq!(
        runs_on(&fleet.reserve(&moved, "b1", &a1, want(1.0, 512.0))),
        Some(second.as_str())
    );
}

#[test]
fn the_agents_of_each_machine_are_listed_from_the_crew_and_only_agents() {
    let mut fleet = Fleet::default();
    let (first, second) = (add(&mut fleet, "alice", 'a'), add(&mut fleet, "bob", 'b'));
    let crew = with_person(
        crew(&[
            ("a1", Some(first.as_str())),
            ("a2", Some(first.as_str())),
            ("b1", Some(second.as_str())),
            ("local", None),
            ("pair", Some(machine_id('e').as_str())),
        ]),
        "captain",
    );
    let listed = agents_by_machine(&crew);
    let names = |id: &str| -> Vec<&str> {
        listed
            .get(id)
            .map(|set| set.iter().map(String::as_str).collect())
            .unwrap_or_default()
    };
    assert_eq!(names(&first), ["a1", "a2"]);
    assert_eq!(names(&second), ["b1"]);
    assert!(!listed.contains_key(&machine_id('d')));
    // An agent of an earlier pair is under its own machine, which the fleet does not list; a person and the local agent are nowhere.
    assert_eq!(names(&machine_id('e')), ["pair"]);
    assert!(
        listed
            .values()
            .all(|set| !set.contains("captain") && !set.contains("local"))
    );
}

#[test]
fn the_profile_that_pays_is_the_one_of_the_agent_on_any_machine() {
    let mut fleet = Fleet::default();
    let (alices, bobs) = (add(&mut fleet, "alice", 'a'), add(&mut fleet, "bob", 'b'));
    let crew = crew(&[("a1", Some(bobs.as_str())), ("a2", Some(alices.as_str()))]);
    // Bob has profiles of his own; none of them is ever the one that pays for an agent on his machine.
    let (one, two) = (agent("a1", "p-alice"), agent("a2", "p-carol"));
    for (agent, machine, profile) in [(&one, &bobs, "p-alice"), (&two, &alices, "p-carol")] {
        assert_eq!(
            fleet.reserve(&crew, &format!("box-{}", agent.id), agent, want(1.0, 512.0)),
            Placement::Run {
                machine_id: machine.clone(),
                profile_id: profile.into()
            }
        );
    }
}

#[test]
fn a_team_member_revokes_a_machine_and_its_boxes_are_released() {
    let mut fleet = Fleet::default();
    let (bobs, bobs2, alices) = (
        add(&mut fleet, "bob", 'b'),
        add(&mut fleet, "bob", 'c'),
        add(&mut fleet, "alice", 'a'),
    );
    let (alice, bob, captain) = (who("alice", false), who("bob", false), who("captain", true));
    let crew = crew(&[("a1", Some(bobs.as_str()))]);
    assert_eq!(
        runs_on(&fleet.reserve(&crew, "b1", &agent("a1", "p1"), want(1.0, 512.0))),
        Some(bobs.as_str())
    );
    assert_eq!(fleet.boxes_on(&bobs), 1);
    fleet.revoke(&alice, &bobs).unwrap();
    fleet.revoke(&bob, &bobs).unwrap();
    assert!(fleet.machines[&bobs].revoked);
    assert_eq!(fleet.boxes_on(&bobs), 0);
    assert_eq!(
        fleet.place(&crew, &agent("a1", "p1"), want(1.0, 512.0)),
        waits(WaitReason::Revoked)
    );
    // The owner of the project may revoke a machine of anyone.
    fleet.revoke(&captain, &bobs2).unwrap();
    assert!(fleet.machines[&bobs2].revoked);
    assert!(!fleet.machines[&alices].revoked);
    assert!(fleet.revoke(&captain, &machine_id('d')).is_err());
}

// ---- F69 step b: the protocol of the fleet, as the rules of the fleet (the door of the server is in tests.rs) ----

fn share(cpu: u8, ram: u8) -> Share {
    Share {
        cpu_percent: cpu,
        ram_percent: ram,
    }
}
fn host() -> Host {
    Host {
        cpus: 8,
        mem_bytes: 16 << 30,
    }
}
fn fingerprint(c: char) -> String {
    c.to_string().repeat(64)
}
fn phone(c: char, model: &str) -> PhoneReport {
    PhoneReport {
        hardware_key: fingerprint(c),
        model: model.into(),
        transport: Transport::Usb,
        status: "device".into(),
        serial_mark: None,
    }
}
fn spec(token: &str) -> StartSpec {
    StartSpec {
        generation: 1,
        image: "sha256:abc".into(),
        bundle: "bundle-1".into(),
        gateway_token: token.into(),
    }
}
fn keys_of(value: &Value, found: &mut BTreeSet<String>) {
    match value {
        Value::Object(map) => {
            for (key, inner) in map {
                found.insert(key.clone());
                keys_of(inner, found);
            }
        }
        Value::Array(list) => list.iter().for_each(|inner| keys_of(inner, found)),
        _ => {}
    }
}
/// Nothing of the phone's system and nothing that leads to it, in any answer: no serial, no address, no port, no fingerprint.
fn me(id: &str, agents: &[&str]) -> Me {
    Me {
        id: id.into(),
        agents: agents
            .iter()
            .map(|a| a.to_string())
            .collect::<BTreeSet<_>>(),
    }
}

#[test]
fn the_key_of_the_project_is_made_once_and_a_join_is_the_only_one_that_tells_it() {
    let mut fleet = Fleet::default();
    assert!(fleet.project_key.is_empty());
    let first = fleet.ensure_project_key().unwrap();
    assert!(first.len() >= 32);
    assert_eq!(fleet.ensure_project_key().unwrap(), first, "once");
    // It is kept with the book, so that a restart does not change it.
    let kept: Fleet = serde_json::from_str(&serde_json::to_string(&fleet).unwrap()).unwrap();
    assert_eq!(kept.project_key, first);
    let issued = fleet.issue_code("alice", ORIGIN).unwrap();
    let joined = fleet.join(&issued.code, join('a', 50, 50)).unwrap();
    assert_eq!(joined.project_key, first);
    assert_eq!(joined.machine.owner_id, "alice");
    // The machine as the server holds it and shows it carries no key of the project.
    let shown = serde_json::to_string(&joined.machine).unwrap();
    assert!(!shown.contains(&first));
    // A second machine is told the same key; nobody gets another.
    let again = fleet.issue_code("bob", ORIGIN).unwrap();
    assert_eq!(
        fleet
            .join(&again.code, join('b', 50, 50))
            .unwrap()
            .project_key,
        first
    );
}

#[test]
fn a_join_is_for_a_good_code_once_and_a_wrong_share_does_not_burn_the_code() {
    let mut fleet = Fleet::default();
    let alice = fleet.issue_code("alice", ORIGIN).unwrap();
    // A code nobody issued, another address, a share out of range: refused; the last leaves the code to use.
    assert_eq!(
        error_of(fleet.join("never-issued", join('a', 50, 50))),
        StatusCode::FORBIDDEN
    );
    let mut elsewhere = join('a', 50, 50);
    elsewhere.origin = "https://other.example".into();
    assert_eq!(
        error_of(fleet.join(&alice.code, elsewhere)),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        error_of(fleet.join(&alice.code, join('a', 9, 50))),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        error_of(fleet.join(&alice.code, join('a', 50, 101))),
        StatusCode::BAD_REQUEST
    );
    assert!(fleet.machines.is_empty());
    assert_eq!(fleet.pending(&who("alice", false)), Some(alice.expires));
    assert!(fleet.join(&alice.code, join('a', 50, 50)).is_ok());
    // Used: not again, by anybody.
    assert_eq!(
        error_of(fleet.join(&alice.code, join('b', 50, 50))),
        StatusCode::FORBIDDEN
    );
    // The same computer again with a new code: a conflict, and that code is still good.
    let second = fleet.issue_code("alice", ORIGIN).unwrap();
    assert_eq!(
        error_of(fleet.join(&second.code, join('a', 50, 50))),
        StatusCode::CONFLICT
    );
    assert!(fleet.join(&second.code, join('b', 50, 50)).is_ok());
    // Ended: refused.
    let old = fleet.issue_code("carol", ORIGIN).unwrap();
    fleet.codes.get_mut("carol").unwrap().expires = now();
    assert_eq!(
        error_of(fleet.join(&old.code, join('c', 50, 50))),
        StatusCode::FORBIDDEN
    );
}

#[test]
fn a_packet_of_a_machine_of_the_fleet_is_taken_once_in_the_window_and_only_from_a_machine_that_is_not_revoked()
 {
    let mut fleet = Fleet::default();
    let first = add(&mut fleet, "alice", 'a');
    let stamp = now();
    assert!(fleet.admit(&first, "nonce-1", stamp).is_ok());
    assert_eq!(
        error_of(fleet.admit(&first, "nonce-1", stamp)),
        StatusCode::FORBIDDEN,
        "again"
    );
    assert!(fleet.admit(&first, "nonce-2", stamp).is_ok());
    // Another machine may use the same words: the window is of each machine.
    let second = add(&mut fleet, "alice", 'b');
    assert!(fleet.admit(&second, "nonce-1", stamp).is_ok());
    // A key that is not a machine of the fleet.
    assert_eq!(
        error_of(fleet.admit(&machine_id('d'), "nonce-9", stamp)),
        StatusCode::FORBIDDEN
    );
    // The window keeps at most 8192, and a nonce that ended is let go (a new one is taken in its place).
    let mut busy = Fleet::default();
    let third = add(&mut busy, "alice", 'c');
    for n in 0..8192 {
        busy.admit(&third, &format!("n{n}"), stamp).unwrap();
    }
    assert_eq!(
        error_of(busy.admit(&third, "one-more", stamp)),
        StatusCode::TOO_MANY_REQUESTS
    );
    busy.replay
        .get_mut(&third)
        .unwrap()
        .values_mut()
        .for_each(|end| *end = stamp - 1);
    assert!(busy.admit(&third, "one-more", now()).is_ok());
    // Revoked: the answer is «revoked» and nothing is taken.
    fleet.revoke(&who("alice", false), &first).unwrap();
    assert_eq!(
        fleet.admit(&first, "nonce-3", stamp).err(),
        Some(Error::REVOKED)
    );
    assert!(
        !fleet
            .replay
            .get(&first)
            .is_some_and(|w| w.contains_key("nonce-3"))
    );
}

#[test]
fn hello_and_poll_are_for_a_machine_of_the_fleet_that_is_not_revoked_and_nobody_else() {
    let mut fleet = Fleet::default();
    let first = add(&mut fleet, "alice", 'a');
    // A key that is not a machine of the fleet.
    let stranger = machine_id('d');
    assert_eq!(
        error_of(fleet.hello(&stranger, share(50, 50), host())),
        StatusCode::FORBIDDEN
    );
    assert_eq!(error_of(fleet.poll(&stranger, None)), StatusCode::FORBIDDEN);
    // Hello updates when it was seen and what it gives; a share out of range is refused and changes nothing.
    fleet.machines.get_mut(&first).unwrap().seen = 0;
    fleet
        .hello(
            &first,
            share(30, 60),
            Host {
                cpus: 4,
                mem_bytes: 8 << 30,
            },
        )
        .unwrap();
    let machine = &fleet.machines[&first];
    assert!(online(machine.seen));
    assert_eq!(
        (
            machine.cpu_percent,
            machine.ram_percent,
            machine.cores,
            machine.memory_mb
        ),
        (30, 60, 4, 8192)
    );
    assert_eq!(
        error_of(fleet.hello(&first, share(9, 60), host())),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(fleet.machines[&first].cpu_percent, 30);
    // Poll keeps it seen and gives its orders only.
    fleet.machines.get_mut(&first).unwrap().seen = 0;
    assert!(fleet.poll(&first, None).unwrap().is_empty());
    assert!(online(fleet.machines[&first].seen));
    // Revoked: no hello, no poll, nothing seen, whatever was waiting is gone.
    let crew = crew(&[("a1", Some(first.as_str()))]);
    fleet.start_box(&crew, "b1", &agent("a1", "p"), want(1.0, 512.0), spec("t1"));
    fleet.revoke(&who("alice", false), &first).unwrap();
    fleet.machines.get_mut(&first).unwrap().seen = 0;
    assert_eq!(fleet.poll(&first, None).err(), Some(Error::REVOKED));
    assert_eq!(
        fleet.hello(&first, share(50, 50), host()).err(),
        Some(Error::REVOKED)
    );
    assert_eq!(fleet.machines[&first].seen, 0);
    assert!(fleet.queue.get(&first).is_none_or(Vec::is_empty));
}

#[test]
fn a_machine_that_leaves_is_revoked_from_its_own_side() {
    let mut fleet = Fleet::default();
    let (first, second) = (add(&mut fleet, "alice", 'a'), add(&mut fleet, "alice", 'b'));
    let crew = crew(&[("a1", Some(first.as_str()))]);
    fleet.start_box(&crew, "b1", &agent("a1", "p"), want(1.0, 512.0), spec("t1"));
    fleet.leave(&first).unwrap();
    assert!(fleet.machines[&first].revoked);
    assert!(!fleet.machines[&second].revoked);
    assert_eq!(fleet.boxes_on(&first), 0);
    assert_eq!(fleet.poll(&first, None).err(), Some(Error::REVOKED));
    assert_eq!(
        fleet.leave(&machine_id('d')).err().map(|e| e.0),
        Some(StatusCode::FORBIDDEN)
    );
}

#[test]
fn what_a_machine_tells_of_its_phones_is_bounded_and_of_one_shape() {
    let reports = |count: usize| -> Vec<PhoneReport> {
        (0..count)
            .map(|n| PhoneReport {
                hardware_key: format!("{n:064x}"),
                model: format!("P{n}"),
                transport: Transport::Wifi,
                status: "device".into(),
                serial_mark: None,
            })
            .collect()
    };
    assert!(check_phones(&reports(0)).is_ok());
    assert!(check_phones(&reports(32)).is_ok());
    assert_eq!(
        error_of(check_phones(&reports(33))),
        StatusCode::BAD_REQUEST
    );
    // A fingerprint that is not 64 lower-case hex, a name that is empty, too long or has control characters, a status that is not a word.
    let mut bad = Vec::new();
    for key in [
        "short".to_owned(),
        "A".repeat(64),
        "g".repeat(64),
        format!("{}\n", "a".repeat(63)),
    ] {
        bad.push(PhoneReport {
            hardware_key: key,
            ..phone('1', "Pixel")
        });
    }
    for model in ["".to_owned(), "m".repeat(65), "Pi\nxel".to_owned()] {
        bad.push(PhoneReport {
            model,
            ..phone('1', "Pixel")
        });
    }
    for status in [
        "".to_owned(),
        "Ready now".to_owned(),
        "s".repeat(25),
        "conflict".to_owned(),
        "weird".to_owned(),
        "ready".to_owned(),
        "Device".to_owned(),
    ] {
        bad.push(PhoneReport {
            status,
            ..phone('1', "Pixel")
        });
    }
    for report in bad {
        assert_eq!(
            error_of(check_phones(std::slice::from_ref(&report))),
            StatusCode::BAD_REQUEST,
            "{report:?}"
        );
    }
    // A status of the closed set is taken, each; both transports are taken.
    for status in PHONE_STATUSES {
        let said = PhoneReport {
            status: status.into(),
            ..phone('1', "Pixel")
        };
        assert!(check_phones(&[said]).is_ok(), "{status}");
    }
    let by_wifi = PhoneReport {
        transport: Transport::Wifi,
        ..phone('1', "Pixel")
    };
    assert!(check_phones(&[by_wifi]).is_ok());
    // The same fingerprint twice in one list is a list that is wrong.
    let twice = [phone('1', "Pixel"), phone('1', "Pixel")];
    assert_eq!(error_of(check_phones(&twice)), StatusCode::BAD_REQUEST);
    // A poll takes the same form, and keeps nothing of the list.
    let mut fleet = Fleet::default();
    let first = add(&mut fleet, "alice", 'a');
    assert_eq!(
        error_of(fleet.poll(&first, Some(&reports(33)))),
        StatusCode::BAD_REQUEST
    );
    assert!(fleet.poll(&first, Some(&reports(32))).is_ok());
    assert!(
        !serde_json::to_string(&fleet)
            .unwrap()
            .contains(&format!("{:064x}", 1))
    );
}

#[test]
fn an_order_to_start_a_box_goes_only_to_the_machine_the_crew_names_and_only_once() {
    let (mut fleet, [first, second, _], crew) = three_machines();
    let a1 = agent("a1", "p1");
    assert_eq!(
        runs_on(&fleet.start_box(&crew, "b1", &a1, want(1.5, 2048.0), spec("tok-1"))),
        Some(first.as_str())
    );
    // Nobody else is told: the other machines poll and find nothing.
    assert!(fleet.poll(&second, None).unwrap().is_empty());
    let orders = fleet.poll(&first, None).unwrap();
    assert_eq!(orders.len(), 1);
    let WireOrder::BoxStart {
        machine_id,
        box_id,
        agent,
        cpus,
        memory_bytes,
        gateway_token,
        generation,
        image,
        bundle,
        ..
    } = &orders[0]
    else {
        panic!("a start: {:?}", orders[0]);
    };
    assert_eq!(
        (machine_id, box_id, agent.as_str()),
        (&first, &"b1".to_owned(), "a1")
    );
    assert_eq!((*cpus, *memory_bytes), (1.5, 2048 * 1024 * 1024));
    assert_eq!(
        (
            gateway_token.as_str(),
            *generation,
            image.as_str(),
            bundle.as_str()
        ),
        ("tok-1", 1, "sha256:abc", "bundle-1")
    );
    // On the wire it is one object with the names the machine reads.
    let wire = serde_json::to_value(&orders[0]).unwrap();
    let mut keys = BTreeSet::new();
    keys_of(&wire, &mut keys);
    let expected = [
        "op",
        "order",
        "machineId",
        "box",
        "agent",
        "generation",
        "cpus",
        "memoryBytes",
        "image",
        "bundle",
        "gatewayToken",
    ];
    assert_eq!(
        keys,
        expected
            .iter()
            .map(|k| k.to_string())
            .collect::<BTreeSet<_>>()
    );
    assert_eq!(wire["op"], "box.start");
    // Given once.
    assert!(fleet.poll(&first, None).unwrap().is_empty());
    assert_eq!(fleet.boxes_on(&first), 1);
}

#[test]
fn n5_the_machine_of_another_agent_refuses_the_order_and_the_order_is_never_queued_for_it() {
    let (mut fleet, [first, second, _], crew) = three_machines();
    fleet.start_box(
        &crew,
        "b1",
        &agent("a1", "p1"),
        want(1.0, 512.0),
        spec("t1"),
    );
    let orders = fleet.poll(&first, None).unwrap();
    let order = orders[0].order();
    assert_eq!(
        order,
        Order {
            machine_id: first.clone(),
            box_id: "b1".into(),
            agent_id: "a1".into()
        }
    );
    assert!(accept(&order, &me(&first, &["a1"])).is_ok());
    // Machine B has other agents; it refuses this one, even if the order were sent to it.
    assert!(accept(&order, &me(&second, &["a2"])).is_err());
    assert!(
        accept(&order, &me(&second, &["a1", "a2"])).is_err(),
        "addressed to another machine"
    );
    assert!(fleet.queue.get(&second).is_none_or(Vec::is_empty));
}

#[test]
fn no_order_is_queued_for_an_agent_that_waits_runs_here_or_is_not_one() {
    let mut fleet = Fleet::default();
    let (first, gone) = (add(&mut fleet, "alice", 'a'), add(&mut fleet, "alice", 'b'));
    fleet.machines.get_mut(&gone).unwrap().seen = 0;
    let crew = with_person(
        crew(&[
            ("on-a", Some(first.as_str())),
            ("offline", Some(gone.as_str())),
            ("here", None),
            ("pair", Some(machine_id('e').as_str())),
        ]),
        "captain",
    );
    for (agent, expected) in [
        (
            "offline",
            Placement::Wait {
                reason: WaitReason::Offline,
            },
        ),
        (
            "here",
            Placement::Local {
                profile_id: "p".into(),
            },
        ),
        (
            "pair",
            Placement::Wait {
                reason: WaitReason::NotInFleet,
            },
        ),
        (
            "captain",
            Placement::Wait {
                reason: WaitReason::NotAnAgent,
            },
        ),
        (
            "nobody",
            Placement::Wait {
                reason: WaitReason::Unassigned,
            },
        ),
    ] {
        assert_eq!(
            fleet.start_box(
                &crew,
                &format!("b-{agent}"),
                &Agent {
                    id: agent.into(),
                    profile_id: "p".into()
                },
                want(1.0, 1.0),
                spec("t")
            ),
            expected,
            "{agent}"
        );
    }
    assert!(fleet.queue.values().all(Vec::is_empty));
    assert!(fleet.boxes.is_empty());
}

#[test]
fn a_stop_and_a_status_go_to_the_machine_of_the_box_while_the_crew_still_names_it() {
    let (mut fleet, [first, second, _], crew) = three_machines();
    fleet.start_box(
        &crew,
        "b1",
        &agent("a1", "p1"),
        want(1.0, 512.0),
        spec("t1"),
    );
    fleet.poll(&first, None).unwrap();
    let stop = fleet.stop_box(&crew, "b1", "done").unwrap();
    let status = fleet.status_box(&crew, "b1").unwrap();
    assert_ne!(stop, status);
    assert!(fleet.poll(&second, None).unwrap().is_empty());
    let orders = fleet.poll(&first, None).unwrap();
    assert_eq!(
        orders.iter().map(|o| o.id()).collect::<Vec<_>>(),
        [stop.as_str(), status.as_str()]
    );
    let WireOrder::BoxStop {
        reason,
        agent,
        machine_id,
        ..
    } = &orders[0]
    else {
        panic!("a stop")
    };
    assert_eq!(
        (reason.as_str(), agent.as_str(), machine_id),
        ("done", "a1", &first)
    );
    assert_eq!(
        serde_json::to_value(&orders[1]).unwrap()["op"],
        "box.status"
    );
    // A box nobody booked, or one whose agent the crew has put elsewhere (or nowhere): no order, for it or for another machine.
    assert!(fleet.stop_box(&crew, "never-booked", "done").is_err());
    let moved = crew_moved(&crew, "a1", Some(second.as_str()));
    for crew in [
        moved,
        crew_moved(&crew, "a1", None),
        crew_without(&crew, "a1"),
    ] {
        assert_eq!(
            error_of(fleet.stop_box(&crew, "b1", "done")),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            error_of(fleet.status_box(&crew, "b1")),
            StatusCode::FORBIDDEN
        );
    }
    assert!(fleet.poll(&first, None).unwrap().is_empty());
    assert!(fleet.poll(&second, None).unwrap().is_empty());
}

#[test]
fn a_reply_an_output_and_a_model_call_are_for_the_box_of_an_agent_the_crew_binds_to_that_machine_and_refused_before_anything_is_done()
 {
    let (mut fleet, [first, second, _], crew) = three_machines();
    fleet.start_box(
        &crew,
        "b1",
        &agent("a1", "p1"),
        want(1.0, 512.0),
        spec("tok-1"),
    );
    let start = fleet.poll(&first, None).unwrap()[0].id().to_owned();
    let stop = fleet.stop_box(&crew, "b1", "done").unwrap();
    fleet.poll(&first, None).unwrap();
    let ok = Value::Null;
    // Another machine: not its box. The crew moved the agent, or lost it, or it is a person: not this machine's any more. Unknown box.
    let moved = crew_moved(&crew, "a1", Some(second.as_str()));
    let lost = crew_without(&crew, "a1");
    let person = with_person(crew_without(&crew, "a1"), "a1");
    let cases = [
        ("another machine", &crew, second.as_str()),
        ("the crew moved the agent", &moved, first.as_str()),
        ("the agent is gone", &lost, first.as_str()),
        ("not an agent", &person, first.as_str()),
    ];
    for (why, crew, machine) in cases {
        assert_eq!(
            error_of(fleet.output(crew, machine, "b1", "x")),
            StatusCode::FORBIDDEN,
            "output: {why}"
        );
        assert_eq!(
            error_of(fleet.model_gate(crew, machine, "b1", "tok-1")),
            StatusCode::FORBIDDEN,
            "model: {why}"
        );
        assert_eq!(
            error_of(fleet.reply(crew, machine, &stop, "ok", &ok)),
            StatusCode::FORBIDDEN,
            "reply: {why}"
        );
    }
    // A box nobody booked has no machine: refused for the machine that names it.
    assert_eq!(
        error_of(fleet.output(&crew, &first, "never-booked", "x")),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        error_of(fleet.model_gate(&crew, &first, "never-booked", "tok-1")),
        StatusCode::FORBIDDEN
    );
    // Nothing was done by any of them: the box still booked, the order still waiting for its reply.
    assert_eq!(fleet.boxes_on(&first), 1);
    assert!(fleet.given.contains_key(&stop));
    // An order that is not given (never, or to another machine) is not answered.
    assert_eq!(
        error_of(fleet.reply(&crew, &first, "no-such-order", "ok", &ok)),
        StatusCode::FORBIDDEN
    );
    // Its own box, bound: the output is let through (nothing is kept), the model with the box's token and no other, the replies are taken.
    fleet.output(&crew, &first, "b1", "world").unwrap();
    fleet.output(&crew, &first, "b1", "hello ").unwrap();
    assert!(fleet.model_gate(&crew, &first, "b1", "tok-1").is_ok());
    assert_eq!(
        error_of(fleet.model_gate(&crew, &first, "b1", "tok-2")),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        error_of(fleet.model_gate(&crew, &first, "b1", "")),
        StatusCode::FORBIDDEN
    );
    // Too much at once is refused after the box is known to be its own.
    assert_eq!(
        error_of(fleet.output(&crew, &first, "b1", &"x".repeat(MAX_BYTES + 1))),
        StatusCode::BAD_REQUEST
    );
    assert!(
        fleet
            .output(&crew, &first, "b1", &"x".repeat(MAX_BYTES))
            .is_ok()
    );
    assert_eq!(
        error_of(fleet.output(&crew, &second, "b1", &"x".repeat(MAX_BYTES + 1))),
        StatusCode::FORBIDDEN
    );
    fleet.reply(&crew, &first, &start, "ok", &ok).unwrap();
    assert_eq!(fleet.boxes_on(&first), 1, "a started box stays booked");
    fleet.reply(&crew, &first, &stop, "ok", &ok).unwrap();
    assert_eq!(
        fleet.boxes_on(&first),
        0,
        "a stopped box gives its room back"
    );
    assert!(!fleet.given.contains_key(&stop));
    // An order is answered once.
    assert_eq!(
        error_of(fleet.reply(&crew, &first, &stop, "ok", &ok)),
        StatusCode::FORBIDDEN
    );
    // The token goes with the box: after the stop the gateway lets nothing through.
    assert_eq!(
        error_of(fleet.model_gate(&crew, &first, "b1", "tok-1")),
        StatusCode::FORBIDDEN
    );
}

#[test]
fn a_revoke_ends_the_boxes_the_orders_and_the_tokens_of_the_machine() {
    let (mut fleet, [first, second, _], crew) = three_machines();
    fleet.start_box(
        &crew,
        "b1",
        &agent("a1", "p1"),
        want(1.0, 512.0),
        spec("tok-1"),
    );
    fleet.start_box(
        &crew,
        "b2",
        &agent("a2", "p2"),
        want(1.0, 512.0),
        spec("tok-2"),
    );
    fleet.poll(&first, None).unwrap();
    fleet.revoke(&who("alice", false), &first).unwrap();
    assert_eq!(
        error_of(fleet.output(&crew, &first, "b1", "x")),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        error_of(fleet.model_gate(&crew, &first, "b1", "tok-1")),
        StatusCode::FORBIDDEN
    );
    assert!(fleet.given.values().all(
        |order| !matches!(order, WireOrder::BoxStart { machine_id, .. } if *machine_id == first)
    ));
    // The others are not touched.
    assert!(fleet.model_gate(&crew, &second, "b2", "tok-2").is_ok());
    assert_eq!(fleet.poll(&second, None).unwrap().len(), 1);
}

// ---- F69 step 4e-1: the last report of a machine of its phones is kept in the book ----

#[test]
fn the_last_report_of_phones_replaces_the_one_before_and_a_poll_without_one_keeps_it() {
    let mut fleet = Fleet::default();
    let a = add(&mut fleet, "alice", 'a');
    // Nothing reported yet: not the same as «no phones».
    assert_eq!(fleet.phones_of(&a), None);
    fleet.poll(&a, None).unwrap();
    assert_eq!(fleet.phones_of(&a), None);
    let first = vec![phone('1', "Pixel"), phone('2', "Galaxy")];
    fleet.poll(&a, Some(&first)).unwrap();
    assert_eq!(fleet.phones_of(&a), Some(first.clone()));
    // A poll that says nothing of phones leaves what was said.
    fleet.poll(&a, None).unwrap();
    assert_eq!(fleet.phones_of(&a), Some(first));
    // The next report replaces the whole list, an empty one included: it says there are none.
    let second = vec![phone('3', "Moto")];
    fleet.poll(&a, Some(&second)).unwrap();
    assert_eq!(fleet.phones_of(&a), Some(second));
    fleet.poll(&a, Some(&[])).unwrap();
    assert_eq!(fleet.phones_of(&a), Some(vec![]));
    // Another machine's report is its own; a machine that is not of the fleet has none.
    let b = add(&mut fleet, "bob", 'b');
    assert_eq!(fleet.phones_of(&b), None);
    assert_eq!(fleet.phones_of(&machine_id('z')), None);
}

#[test]
fn a_report_that_is_not_of_the_form_is_refused_and_leaves_the_last_one_and_an_ended_machine_reports_nothing()
 {
    let mut fleet = Fleet::default();
    let a = add(&mut fleet, "alice", 'a');
    let good = vec![phone('1', "Pixel")];
    fleet.poll(&a, Some(&good)).unwrap();
    for bad in [
        vec![PhoneReport {
            status: "ready".into(),
            ..phone('2', "Moto")
        }],
        vec![phone('2', "Moto"), phone('2', "Moto")],
        (0..33)
            .map(|n| PhoneReport {
                hardware_key: format!("{n:064x}"),
                ..phone('1', "P")
            })
            .collect(),
    ] {
        assert_eq!(
            error_of(fleet.poll(&a, Some(&bad))),
            StatusCode::BAD_REQUEST
        );
        assert_eq!(fleet.phones_of(&a), Some(good.clone()));
    }
    // Ended: its poll is refused and what it says is not taken.
    fleet.revoke(&who("alice", false), &a).unwrap();
    assert_eq!(
        error_of(fleet.poll(&a, Some(&[phone('9', "Late")]))),
        StatusCode::FORBIDDEN
    );
    assert_eq!(fleet.phones_of(&a), Some(good));
}
