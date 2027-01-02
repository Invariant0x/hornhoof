//! What an agent is declared as, when it is sent, and when it is not.
use super::super::stand_in::{self, FAR, Ship, crew, ship};
use super::*;
use app_platform::{documents::CrewSnapshot, operations::OperationError};
use std::{
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

fn declared(ship: &Ship) -> Vec<Value> {
    declare(&ship.ways, "mira").unwrap();
    ship.core.lock().unwrap().of("agent.ensure")
}

fn first(crew: CrewSnapshot) -> Value {
    declared(&ship(crew)).remove(0)
}

/// The code an agent is refused with.
fn refused(ways: &Ways, agent: &str) -> Value {
    declare(ways, agent).unwrap_err()["code"].clone()
}

/// The declared agent has a terminal in this state.
fn running(ship: &Ship, state: &str) {
    let frame = json!({ "session_id": "p1", "state": state, "program": "claude", "reason": null });
    ship.core.lock().unwrap().frames.insert("mira".into(), frame);
}

fn renamed(ship: &mut Ship, key: &'static str, value: &'static str) {
    ship.ways.crew = Box::new(move || {
        let mut crew = crew();
        crew.members[0][key] = json!(value);
        Some((crew, Some("mira".into())))
    });
}

#[test]
fn a_change_of_the_game_mode_declares_every_agent_anew() {
    let ship = ship(crew());
    let sent = || ship.core.lock().unwrap().of("agent.ensure").len();
    let (on, off) = (json!({ "gameMode": true }), json!({ "gameMode": false }));
    redeclare(&ship.ways, &json!({}), &on);
    redeclare(&ship.ways, &off, &json!({ "gameMode": false, "locale": "ru" }));
    assert_eq!(sent(), 0);
    redeclare(&ship.ways, &json!({}), &off);
    assert!(sent() > 0);
    assert!(ship.followed.lock().unwrap().contains(&"mira".to_owned()));
}

#[test]
fn an_agent_given_another_subscription_or_model_is_declared_at_once_and_no_other() {
    let now = json!({ "members": crew().members });
    for (key, before) in [("subscriptionId", "gone"), ("model", "haiku"), ("effort", "low")] {
        let ship = ship(crew());
        redeclare(&ship.ways, &now, &now);
        // One just hired is declared at its first letter.
        redeclare(&ship.ways, &json!({ "members": [] }), &now);
        assert!(ship.core.lock().unwrap().of("agent.ensure").is_empty());
        let mut was = now.clone();
        was["members"][0][key] = json!(before);
        redeclare(&ship.ways, &was, &now);
        let sent = ship.core.lock().unwrap().of("agent.ensure");
        assert_eq!(sent.len(), 1, "{key}");
        assert_eq!(sent[0]["agent_id"], "mira");
    }
}

#[test]
fn an_agent_is_declared_in_full_and_watched() {
    let ship = ship(crew());
    let body = declared(&ship).remove(0);
    let expected = [
        ("agent_id", json!("mira")),
        ("product", json!("Hornhoof")),
        ("revision", json!(1)),
        ("timezone", json!("America/Sao_Paulo")),
        ("language", json!("auto")),
        ("program", json!("claude")),
        ("subscription_ref", json!("profile-own")),
        ("model", json!("opus")),
        ("effort", json!("high")),
    ];
    for (key, value) in expected {
        assert_eq!(body[key], value, "{key}");
    }
    assert_eq!(body["profile"]["character"], "Pilot");
    assert_eq!(
        body["profile"]["biography"],
        "Mira is the Pilot on the crew of a Hornhoof ship."
    );
    let text = body["system"]["replace"].as_str().unwrap();
    assert!(text.starts_with("You are Mira, Pilot,"));
    assert!(text.is_ascii(), "our text is English");
    // A new name would begin a new talk; it is in the text instead.
    assert_eq!(body.get("name"), None);
    let core = ship.core.lock().unwrap();
    let tools = &core.of("catalog.replace")[0]["functions"];
    assert_eq!(
        *tools,
        json!([{ "name": "say", "description": "Says.", "input": { "type": "object" }, "output": {}, "secret": false }])
    );
    assert_eq!(*ship.followed.lock().unwrap(), ["mira"]);
}

#[test]
fn what_the_core_has_is_not_sent_again_and_the_tools_only_when_they_change() {
    let mut ship = ship(crew());
    declared(&ship);
    assert_eq!(declared(&ship).len(), 1);
    assert_eq!(ship.core.lock().unwrap().of("catalog.replace").len(), 1);
    ship.ways.tools = Box::new(|_| Vec::new());
    declared(&ship);
    assert_eq!(ship.core.lock().unwrap().of("catalog.replace").len(), 2);
    // A core that came up has none of them.
    ship.ways.published.lock().unwrap().clear();
    declared(&ship);
    assert_eq!(ship.core.lock().unwrap().of("catalog.replace").len(), 3);
}

#[test]
fn the_list_of_published_tools_is_free_while_the_core_is_asked() {
    let mut ship = ship(crew());
    let free = Arc::new(Mutex::new(None));
    let (ways, seen): (Arc<OnceLock<&'static Ways>>, _) = (Arc::default(), free.clone());
    let (core, later) = (ship.core.clone(), ways.clone());
    ship.ways.core = Box::new(move |op, body| {
        if op == "catalog.replace" {
            let published = &later.get().unwrap().published;
            *seen.lock().unwrap() = Some(published.try_lock().is_ok());
        }
        core.lock().unwrap().ask(op, body)
    });
    let leaked: &'static Ways = Box::leak(Box::new(ship.ways));
    let _ = ways.set(leaked);
    declare(leaked, "mira").unwrap();
    assert_eq!(*free.lock().unwrap(), Some(true));
}

#[test]
fn of_two_changes_at_once_the_later_one_stays() {
    let mut ship = ship(crew());
    let model = Arc::new(Mutex::new("haiku"));
    let now = model.clone();
    ship.ways.crew = Box::new(move || {
        let mut crew = crew();
        crew.members[0]["model"] = json!(*now.lock().unwrap());
        Some((crew, Some("mira".into())))
    });
    let ways: Arc<OnceLock<&'static Ways>> = Arc::default();
    let (core, later) = (ship.core.clone(), ways.clone());
    let first = AtomicBool::new(true);
    ship.ways.core = Box::new(move |op, body| {
        // The first has read the record and has not sent it yet.
        if op == "agent.get" && first.swap(false, Relaxed) {
            *model.lock().unwrap() = "opus";
            let ways = *later.get().unwrap();
            let (done, sent) = mpsc::channel();
            thread::spawn(move || done.send(declare(ways, "mira")));
            let _ = sent.recv_timeout(Duration::from_millis(200));
        }
        core.lock().unwrap().ask(op, body)
    });
    let leaked: &'static Ways = Box::leak(Box::new(ship.ways));
    let _ = ways.set(leaked);
    declare(leaked, "mira").unwrap();
    let sent = || ship.core.lock().unwrap().of("agent.ensure");
    let until = Instant::now() + Duration::from_secs(5);
    while sent().len() < 2 && Instant::now() < until {
        thread::yield_now();
    }
    assert_eq!(sent().last().unwrap()["model"], "opus");
}

#[test]
fn a_changed_record_goes_with_the_next_revision_and_the_captains_time_zone() {
    let mut ship = ship(crew());
    declared(&ship);
    renamed(&mut ship, "role", "Cook");
    ship.ways.time_zone = Box::new(|| Some("Europe/Paris".into()));
    let sent = declared(&ship);
    assert_eq!(sent[1]["revision"], 2);
    assert_eq!(sent[1]["profile"]["character"], "Cook");
    assert_eq!(sent[1]["timezone"], "Europe/Paris");
    // A record that names none leaves the agent's own.
    ship.ways.time_zone = Box::new(|| None);
    renamed(&mut ship, "role", "Baker");
    assert_eq!(declared(&ship)[2]["timezone"], "Europe/Paris");
}

#[test]
fn an_agent_answers_in_the_language_it_is_written_to_whatever_the_screen_is_in() {
    let mut told = crew();
    told.locale = Some("pt-BR".into());
    assert_eq!(first(told)["language"], "auto");
}

#[test]
fn without_a_time_zone_in_the_record_it_is_utc() {
    let mut ship = ship(crew());
    ship.ways.time_zone = Box::new(|| None);
    assert_eq!(declared(&ship)[0]["timezone"], "UTC");
}

#[test]
fn a_change_that_starts_the_client_waits_while_the_agent_is_at_work() {
    for state in ["busy", "starting", "unknown"] {
        let mut ship = ship(crew());
        declared(&ship);
        renamed(&mut ship, "model", "sonnet");
        running(&ship, state);
        assert_eq!(declared(&ship).len(), 1, "{state}");
        assert!(ship.core.lock().unwrap().of("terminal.sleep").is_empty());
    }
}

#[test]
fn a_change_waits_while_the_agent_asks_the_person_something() {
    for reason in ["input_needed", "permission_prompt"] {
        let mut ship = ship(crew());
        declared(&ship);
        renamed(&mut ship, "model", "sonnet");
        held(&ship, reason);
        assert_eq!(declared(&ship).len(), 1, "{reason}");
        assert!(ship.core.lock().unwrap().of("terminal.stop").is_empty(), "{reason}");
    }
}

#[test]
fn a_ready_agent_is_put_to_sleep_and_a_held_one_is_the_cores_to_end() {
    for state in ["ready", "blocked"] {
        let mut ship = ship(crew());
        declared(&ship);
        renamed(&mut ship, "effort", "low");
        running(&ship, state);
        assert_eq!(declared(&ship)[1]["effort"], "low", "{state}");
        let slept = usize::from(state == "ready");
        assert_eq!(ship.core.lock().unwrap().of("terminal.sleep").len(), slept, "{state}");
        assert!(ship.core.lock().unwrap().of("terminal.stop").is_empty(), "{state}");
    }
}

#[test]
fn a_change_that_starts_nothing_goes_at_once_and_busy_is_no_refusal() {
    let mut ship = ship(crew());
    declared(&ship);
    running(&ship, "busy");
    renamed(&mut ship, "role", "Cook");
    // The text names the role, so it starts the client: nothing goes.
    assert_eq!(declared(&ship).len(), 1);
    renamed(&mut ship, "role", "Pilot");
    // What an earlier version told of the language.
    ship.core.lock().unwrap().agents.get_mut("mira").unwrap()["language"] = json!("en");
    assert_eq!(declared(&ship)[1]["language"], "auto");
    ship.core.lock().unwrap().refusing.insert("agent.ensure", "busy");
    ship.ways.time_zone = Box::new(|| None);
    renamed(&mut ship, "name", "Nova");
    ship.core.lock().unwrap().frames.remove("mira");
    declare(&ship.ways, "mira").unwrap();
}

#[test]
fn a_prompt_over_the_bound_is_refused_before_a_place_is_asked() {
    let mut crew = crew();
    crew.members[0]["prompt"] = json!("p".repeat(8001));
    let member = crew.members[0].clone();
    let mut ship = ship(crew);
    // The bound is the crew's, tested there: a ship of this slice alone has none.
    if standing_instructions(&member).is_ok() {
        return;
    }
    ship.ways.place = Box::new(|_, _| panic!("a place was asked"));
    assert_eq!(refused(&ship.ways, "mira"), "instructions");
}

#[test]
fn an_agent_that_cannot_work_is_refused_with_a_code_and_the_core_is_not_asked() {
    let mut ship = ship(crew());
    // One that has left is not among the active crew, and a person is no agent.
    for gone in ["left", "owner"] {
        assert_eq!(refused(&ship.ways, gone), "excluded");
    }
    assert_eq!(refused(&ship.ways, "idle"), "no_subscription");
    let limit = json!({ "code": "limit", "why": "used up", "until": 1_800_000_000_000_u64 });
    let said = limit.clone();
    ship.ways.place = Box::new(move |_, _| Ok(json!({ "refused": said })));
    assert_eq!(declare(&ship.ways, "mira").unwrap_err(), limit);
    ship.ways.place = Box::new(|_, _| Err(OperationError::Internal));
    assert_eq!(refused(&ship.ways, "mira"), "subscription");
    assert!(ship.core.lock().unwrap().asked.is_empty());
}

#[test]
fn an_agent_on_a_joined_computer_is_declared_there_and_told_its_tools_from_the_ship() {
    let ship = ship(crew());
    declare(&ship.ways, FAR).unwrap();
    let core = ship.core.lock().unwrap();
    let asked: Vec<&str> = core.asked.iter().map(|(op, _)| op.as_str()).collect();
    assert_eq!(asked, ["agent.declare", "catalog.replace"]);
    let seat = &core.of("agent.declare")[0];
    assert_eq!(seat["agent_id"], FAR);
    assert_eq!(seat["about"]["profile"], "profile-there");
    assert_eq!(seat["zone"], "America/Sao_Paulo");
    // The subscription is named, nothing of it is carried: no key leaves the ship.
    let keys: Vec<&String> = seat["about"].as_object().unwrap().keys().collect();
    assert_eq!(keys, ["cap", "effort", "leads", "model", "profile", "text"]);
    assert_eq!(*ship.followed.lock().unwrap(), [FAR]);
    drop(core);
    // What that computer is told is all its terminals need: the same declaration, under its own name.
    let mut asked = seat_of(&ship, FAR);
    asked["agent_id"] = json!("peer_1_far");
    let there = stand_in::ship(crew());
    assert_eq!(here(&there.ways, &asked), json!({ "program": "claude" }));
    let body = there.core.lock().unwrap().of("agent.ensure").remove(0);
    assert_eq!(body["agent_id"], "peer_1_far");
    assert_eq!(body["subscription_ref"], "profile-there");
    assert_eq!(body["timezone"], "America/Sao_Paulo");
}

/// What the ship last asked a computer to declare for this agent.
fn seat_of(ship: &Ship, agent: &str) -> Value {
    let asked = ship.core.lock().unwrap().of("agent.declare");
    asked.into_iter().find(|seat| seat["agent_id"] == agent).unwrap()
}

#[test]
fn a_computer_that_does_not_take_the_agent_is_told_with_its_code() {
    let ship = ship(crew());
    ship.core.lock().unwrap().refusing.insert("agent.declare", "away");
    assert_eq!(refused(&ship.ways, FAR), "away");
    assert!(ship.followed.lock().unwrap().is_empty());
    let older = here(&ship.ways, &json!({ "agent_id": "x" }));
    assert_eq!(older["refused"]["code"], "outdated");
}

#[test]
fn what_the_core_refuses_is_told_with_its_code() {
    let ship = ship(crew());
    ship.core.lock().unwrap().refusing.insert("agent.ensure", "too_large");
    assert_eq!(refused(&ship.ways, "mira"), "too_large");
}

/// The terminal of the agent is held by the core for this reason.
fn held(ship: &Ship, reason: &str) {
    running(ship, "blocked");
    ship.core.lock().unwrap().frames.get_mut("mira").unwrap()["reason"] = json!(reason);
}

#[test]
fn a_limit_the_client_has_just_met_is_told_to_the_subscription() {
    let mut ship = ship(crew());
    ship.ways.standing = Box::new(|_| {
        Some(app_platform::aicore::Standing {
            state: "blocked".into(),
            reason: Some("rate_limit".into()),
            since: 7_000,
            session: None,
        })
    });
    let asked = Arc::new(Mutex::new(Value::Null));
    let seen = asked.clone();
    ship.ways.place = Box::new(move |_, about| {
        *seen.lock().unwrap() = about.clone();
        Ok(stand_in::place(&about))
    });
    declare(&ship.ways, "mira").unwrap();
    assert_eq!(asked.lock().unwrap()["refusedAt"], 7);
}

#[test]
fn what_was_changed_at_work_is_taken_when_the_agent_comes_to_a_stop() {
    let mut ship = ship(crew());
    declared(&ship);
    renamed(&mut ship, "model", "sonnet");
    for (state, sent) in [("busy", 1), ("blocked", 2), ("blocked", 2)] {
        held(&ship, "rate_limit");
        ship.ways.standing = Box::new(move |_| {
            Some(app_platform::aicore::Standing {
                state: state.into(),
                reason: None,
                since: 0,
                session: None,
            })
        });
        stopped(&ship.ways, "mira");
        assert_eq!(ship.core.lock().unwrap().of("agent.ensure").len(), sent, "{state}");
    }
}

#[test]
fn the_variables_are_declared_and_a_change_of_them_starts_the_client_anew() {
    let mut ship = ship(crew());
    ship.ways.env = Box::new(|agent| json!({ "GIT_AUTHOR_NAME": agent }));
    assert_eq!(declared(&ship)[0]["env"], json!({ "GIT_AUTHOR_NAME": "mira" }));
    ship.ways.env = Box::new(|_| json!({ "GIT_AUTHOR_NAME": "other" }));
    running(&ship, "busy");
    assert_eq!(declared(&ship).len(), 1, "it waits while the agent is at work");
    running(&ship, "ready");
    assert_eq!(declared(&ship)[1]["env"], json!({ "GIT_AUTHOR_NAME": "other" }));
    assert_eq!(ship.core.lock().unwrap().of("terminal.sleep").len(), 1);
}

#[test]
fn an_agent_moved_to_another_computer_has_its_tools_sent_to_the_core_there() {
    let mut ship = ship(crew());
    declared(&ship);
    ship.ways.crew = Box::new(|| {
        let mut crew = crew();
        crew.members[0]["subscriptionId"] = json!("there");
        Some((crew, Some("mira".into())))
    });
    declare(&ship.ways, "mira").unwrap();
    declare(&ship.ways, "mira").unwrap();
    assert_eq!(ship.core.lock().unwrap().of("catalog.replace").len(), 2);
}
