//! What the dispatcher sees of a terminal and types into it.
use super::super::stand_in::{Ship, crew, ship};
use super::*;
use app_platform::work::{pause_test_guard, pause_test_reader};

fn running() -> Ship {
    let ship = ship(crew());
    let frame = json!({ "session_id": "p1", "screen_id": 4, "screen": "line\n> ", "state": "blocked",
        "reason": "input_needed", "program": "claude" });
    ship.core.lock().unwrap().frames.insert("mira".into(), frame);
    ship
}

#[test]
fn the_screen_is_told_in_the_words_of_the_page() {
    let ship = running();
    let seen = screen(&ship.ways, "mira").unwrap();
    assert_eq!(
        seen,
        json!({ "text": "line\n> ", "state": "at_rest", "since": 0, "why": "question" })
    );
    let shut = super::super::stand_in::ship(crew());
    let seen = screen(&shut.ways, "mira").unwrap();
    assert_eq!(seen, json!({ "state": "shut", "since": 0 }));
    shut.core.lock().unwrap().refusing.insert("terminal.inspect", "not_found");
    assert_eq!(screen(&shut.ways, "mira").unwrap()["state"], "shut");
}

#[test]
fn words_then_the_key_go_against_the_present_screen() {
    let _running = pause_test_reader();
    let ship = running();
    let input = json!({ "text": "yes", "key": "Enter" });
    let said = typed(&ship.ways, "mira", &input).unwrap();
    assert_eq!(said["screen"]["state"], "at_rest");
    let sent = ship.core.lock().unwrap().of("terminal.input");
    let at = json!({ "agent_id": "mira", "session_id": "p1", "screen_id": 4 });
    let mut words = at.clone();
    words["text"] = json!("yes");
    let mut enter = at;
    enter["key"] = json!("enter");
    assert_eq!(sent, [words, enter]);
}

#[test]
fn every_key_of_the_tool_is_one_the_core_takes() {
    let _running = pause_test_reader();
    for (key, expected) in [
        ("Esc", ("key", "escape")),
        ("Ctrl+C", ("key", "ctrl_c")),
        ("Left", ("key", "left")),
        ("Space", ("text", " ")),
        ("7", ("text", "7")),
    ] {
        assert_eq!(pressed(key), Some((expected.0, expected.1.to_owned())), "{key}");
    }
    assert_eq!(pressed("F1"), None);
    assert_eq!(typed(&running().ways, "mira", &json!({ "key": "F1" })).unwrap_err()["code"], "key");
}

#[test]
fn a_screen_that_moved_is_looked_at_again_and_a_shut_one_takes_nothing() {
    let _running = pause_test_reader();
    let ship = running();
    ship.core.lock().unwrap().refusing.insert("terminal.input", "stale_screen");
    let refused = typed(&ship.ways, "mira", &json!({ "key": "Esc" })).unwrap_err();
    assert_eq!(refused["code"], "stale_screen");
    let core = ship.core.lock().unwrap();
    assert_eq!(core.of("terminal.input").len(), 20);
    // Looked at anew before each try.
    assert!(core.of("terminal.inspect").len() > 20);
    drop(core);
    let shut = super::super::stand_in::ship(crew());
    let refused = typed(&shut.ways, "mira", &json!({ "text": "x" })).unwrap_err();
    assert_eq!(refused["code"], "shut");
}

#[test]
fn an_agent_elsewhere_or_not_aboard_is_not_looked_at() {
    let _running = pause_test_reader();
    let ship = running();
    // The core of its computer is asked, and does not answer.
    ship.core.lock().unwrap().refusing.insert("terminal.inspect", "away");
    for (agent, code) in [("far", "away"), ("left", "excluded")] {
        assert_eq!(screen(&ship.ways, agent).unwrap_err()["code"], code);
        let refused = typed(&ship.ways, agent, &json!({ "key": "Esc" })).unwrap_err();
        assert_eq!(refused["code"], code);
    }
    let core = ship.core.lock().unwrap();
    assert!(core.asked.iter().all(|(_, body)| body["agent_id"] == "far"));
}

#[tokio::test]
async fn nothing_is_typed_while_the_work_is_paused() {
    let _alone = pause_test_guard().await;
    let ship = running();
    app_core::pause::set(true);
    let refused = typed(&ship.ways, "mira", &json!({ "text": "y" })).unwrap_err();
    assert_eq!(refused["code"], "paused");
    assert!(ship.core.lock().unwrap().of("terminal.input").is_empty());
}
