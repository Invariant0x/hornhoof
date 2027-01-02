//! Files laid at an agent's disk and taken from there.
use super::super::stand_in::{Ship, crew, ship};
use super::*;

const LINE: &str = "[[hh-file:0123456789abcdef0123456789abcdef:2:text%2Fplain:note.txt]]";

fn who() -> Principal {
    Principal {
        id: "captain".into(),
        name: "Captain".into(),
        email: String::new(),
        owner: true,
    }
}

fn with_draft() -> Ship {
    let mut ship = ship(crew());
    ship.ways.carry = Box::new(|person, agent, id| {
        (person.id == "captain" && agent == "mira" && id.starts_with("0123"))
            .then(|| ("a/b:c.txt".into(), b"hi".to_vec()))
    });
    ship
}

#[test]
fn a_file_is_laid_under_a_name_the_core_takes_and_its_path_comes_back() {
    let ship = with_draft();
    assert_eq!(
        dropped(&ship.ways, &who(), "mira", LINE).unwrap(),
        "imports/x/a_b_c.txt"
    );
    let sent = ship.core.lock().unwrap().of("workspace.write");
    assert_eq!(
        sent,
        [json!({ "agent_id": "mira", "name": "a_b_c.txt", "data_base64": "aGk=" })]
    );
}

#[test]
fn a_name_is_made_safe() {
    for (name, expected) in [
        ("..", "file"),
        ("", "file"),
        ("AICORE_START.md", "_AICORE_START.md"),
        ("a\nb\\c", "a_b_c"),
    ] {
        assert_eq!(plain(name), expected);
    }
    assert_eq!(plain(&"ю".repeat(300)).chars().count(), 100);
}

#[test]
fn a_file_is_taken_by_the_path_the_agent_names() {
    let ship = with_draft();
    let got = fetch(&ship.ways, "mira", "./out/report.pdf").unwrap();
    assert_eq!(got, ("report.pdf".to_owned(), b"hi".to_vec()));
    let read = ship.core.lock().unwrap().of("workspace.read");
    assert_eq!(
        read,
        [json!({ "agent_id": "mira", "path": "out/report.pdf" })]
    );
    ship.core
        .lock()
        .unwrap()
        .refusing
        .insert("workspace.read", "invalid_request");
    assert!(
        fetch(&ship.ways, "mira", "/etc/passwd")
            .unwrap_err()
            .contains("no file")
    );
    ship.core
        .lock()
        .unwrap()
        .refusing
        .insert("workspace.read", "too_large");
    assert!(
        fetch(&ship.ways, "mira", "app.apk")
            .unwrap_err()
            .contains("20 MB")
    );
    ship.core.lock().unwrap().refusing.insert("workspace.read", "away");
    assert!(fetch(&ship.ways, "mira", "app.apk").unwrap_err().contains("now"));
}

#[test]
fn a_file_that_cannot_go_is_told_and_an_agent_elsewhere_gets_it_by_the_same_calls() {
    let ship = with_draft();
    assert_eq!(
        dropped(&ship.ways, &who(), "mira", "words").unwrap_err()["code"],
        "file"
    );
    assert!(ship.core.lock().unwrap().asked.is_empty());
    assert_eq!(
        lay(&ship.ways, "far", "a", b"x").as_deref(),
        Ok("imports/x/a")
    );
    assert_eq!(fetch(&ship.ways, "far", "a").unwrap().1, b"hi");
    ship.core
        .lock()
        .unwrap()
        .refusing
        .insert("workspace.write", "too_large");
    assert_eq!(
        dropped(&ship.ways, &who(), "mira", LINE).unwrap_err()["code"],
        "too_large"
    );
    assert!(
        lay(&ship.ways, "mira", "a", b"x")
            .unwrap_err()
            .contains("20 MB")
    );
}
