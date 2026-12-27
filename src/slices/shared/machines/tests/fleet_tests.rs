use super::super::protocol::{Transport, digest, now};
use super::*;
use app_platform::documents::CrewSnapshot;
use axum::http::StatusCode;
use serde_json::json;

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
            left: Default::default(),
            phones: None,
            seen: now(),
            version: None,
        },
    );
    id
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
fn error_of<T>(result: Result<T>) -> StatusCode {
    result.err().expect("a refusal").0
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
    let machine = fleet.join(&alice.code, join('a', 50, 50)).unwrap().machine;
    assert_eq!(machine.id, machine_id('a'));
    assert_eq!(machine.owner_id, "alice");
    assert_eq!((machine.cpu_percent, machine.ram_percent), (50, 50));
    assert!(!machine.revoked);
    assert_eq!(fleet.machines[&machine_id('a')].owner_id, "alice");
    // Once: the same code again, a code that was never issued.
    assert_eq!(
        error_of(fleet.join(&alice.code, join('b', 50, 50))),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        error_of(fleet.join("never-issued", join('b', 50, 50))),
        StatusCode::FORBIDDEN
    );
    assert_eq!(fleet.machines.len(), 1);
    assert_eq!(fleet.pending(&who("alice", false)), None);
    // The same computer again while it is there: a conflict, and that code is still good.
    let second = fleet.issue_code("alice", ORIGIN).unwrap();
    assert_eq!(
        error_of(fleet.join(&second.code, join('a', 50, 50))),
        StatusCode::CONFLICT
    );
    assert!(fleet.join(&second.code, join('b', 50, 50)).is_ok());
    // The code of another person gives that person's machine.
    let other = fleet.join(&bob.code, join('c', 100, 100)).unwrap();
    assert_eq!(other.machine.owner_id, "bob");
}

#[test]
fn the_end_of_a_code_is_exact_it_is_refused_at_its_second_and_after_and_taken_two_seconds_before() {
    for (shift, accepted) in [(0_i64, false), (-1, false), (2, true)] {
        let mut fleet = Fleet::default();
        let issued = fleet.issue_code("alice", ORIGIN).unwrap();
        fleet.codes.get_mut("alice").unwrap().expires = now().checked_add_signed(shift).unwrap();
        let result = fleet.join(&issued.code, join('a', 50, 50));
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
        error_of(fleet.join(&first.code, join('a', 50, 50))),
        StatusCode::FORBIDDEN
    );
    assert!(fleet.join(&second.code, join('a', 50, 50)).is_ok());
    assert!(fleet.join(&bob.code, join('b', 50, 50)).is_ok());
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
        let result = fleet.join(&issued.code, join('a', cpu, ram));
        assert_eq!(result.is_ok(), accepted, "cpu {cpu}, ram {ram}");
        if accepted {
            let machine = result.unwrap().machine;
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
    let kept: Book = serde_json::from_str(&serde_json::to_string(&book).unwrap()).unwrap();
    assert_eq!(kept.fleet.machines[&machine_id('a')].owner_id, "alice");
    assert_eq!(kept.fleet.codes["alice"].expires, 7);
    assert!(
        !serde_json::to_string(&book.fleet)
            .unwrap()
            .contains("assignments"),
        "the fleet keeps no assignment: where an agent runs is in the crew"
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
            error_of(fleet.join(&issued.code, asked)),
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
            error_of(fleet.join(&issued.code, asked)),
            StatusCode::FORBIDDEN
        );
    }
    assert!(fleet.join(&issued.code, join('a', 50, 50)).is_ok());
    // A code needs an address to be issued for.
    assert_eq!(
        error_of(fleet.issue_code("alice", "")),
        StatusCode::BAD_REQUEST
    );
}

#[test]
fn a_revoke_ends_that_machine_alone() {
    let mut fleet = Fleet::default();
    let (bobs, alices) = (add(&mut fleet, "bob", 'b'), add(&mut fleet, "alice", 'a'));
    fleet.revoke(&bobs).unwrap();
    fleet.revoke(&bobs).unwrap();
    assert!(fleet.machines[&bobs].revoked);
    assert!(!fleet.machines[&alices].revoked);
    assert!(fleet.revoke(&machine_id('d')).is_err());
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
/// A call of the agent `a1`, queued for its machine.
fn queue_a1(fleet: &mut Fleet, crew: &CrewSnapshot, machine: &str) -> String {
    let lane = Lane {
        kind: "api".into(),
        protocol: "openai".into(),
        model: None,
    };
    fleet
        .queue_call(crew, machine, "a1", lane, json!({}))
        .unwrap()
}
#[test]
fn a_key_taken_in_a_turn_on_a_task_names_the_task_for_the_log() {
    let mut fleet = Fleet::default();
    let machine = add(&mut fleet, "alice", 'a');
    let crew = crew(&[("a1", Some(&machine)), ("a2", Some(&machine))]);
    let body = json!({"agentId": "a1", "taskId": "t-1"});
    fleet
        .queue_provider(&machine, "chat", body, Some("t-1".into()))
        .unwrap();
    fleet.poll(&machine, None).unwrap();
    let task_of = |agent: &str| {
        let (found, task) = fleet.vault_ask(&crew, "ship", &machine, agent).unwrap();
        assert_eq!(found, agent);
        task
    };
    assert_eq!(task_of("a1").as_deref(), Some("t-1"));
    assert_eq!(task_of("a2"), None);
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
    fleet.revoke(&first).unwrap();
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
    queue_a1(&mut fleet, &crew, &first);
    fleet.revoke(&first).unwrap();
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
    let order = queue_a1(&mut fleet, &crew, &first);
    fleet.leave(&first).unwrap();
    assert!(fleet.machines[&first].revoked);
    assert!(!fleet.machines[&second].revoked);
    assert_eq!(fleet.call_state(&order), CallState::Gone);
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
    fleet.revoke(&a).unwrap();
    assert_eq!(
        error_of(fleet.poll(&a, Some(&[phone('9', "Late")]))),
        StatusCode::FORBIDDEN
    );
    assert_eq!(fleet.phones_of(&a), Some(good));
}

/// A computer joined before the ship recorded tasks: its work is heard once it is disconnected, for no agent.
#[test]
fn a_disconnected_machine_is_heard_on_a_task_with_no_record() {
    let mut fleet = Fleet::default();
    let a = add(&mut fleet, "alice", 'a');
    assert!(fleet.left(&a, "t1").is_err());
    fleet.revoke(&a).unwrap();
    assert!(fleet.left(&a, "t1").unwrap().agent.is_empty());
    fleet.took(&a, "t1", "abc");
    assert_eq!(fleet.left(&a, "t1").unwrap().taken.as_deref(), Some("abc"));
}
