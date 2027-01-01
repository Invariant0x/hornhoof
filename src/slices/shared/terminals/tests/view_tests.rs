//! The one mirror of an agent: what a looker sees, when the watch begins and ends, and when a view is gone.
use super::super::stand_in::{Core, Ship, crew, ship};
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use std::sync::{MutexGuard, OnceLock, mpsc};

fn core(ship: &Ship) -> MutexGuard<'_, Core> {
    ship.core.lock().unwrap()
}

/// A ship whose agent is at work in a terminal that shows `screen`.
fn running(screen: &str) -> Ship {
    let ship = ship(crew());
    let frame = json!({ "session_id": "p1", "state": "busy", "program": "claude", "reason": null });
    core(&ship).frames.insert("mira".into(), frame);
    core(&ship).screen = STANDARD.encode(screen);
    ship
}

fn update(ship: &Ship, seq: u64, bytes: &[u8], reset: bool) {
    ship.ways.lookers.update(&json!({ "agent_id": "mira", "watch_id": "w1", "seq": seq, "session_id": "p1",
        "state": "ready", "reason": null, "reset": reset, "data_base64": STANDARD.encode(bytes) }));
}

async fn seen(ship: &Ship, view: &str, after: u64) -> Option<Value> {
    let lookers = &ship.ways.lookers;
    lookers.read("mira", view, after, Duration::ZERO).await
}

#[tokio::test]
async fn a_new_looker_starts_with_a_whole_screen_and_one_watch_serves_all() {
    let ship = running("hello");
    let (first, _) = attach(&ship.ways, "mira").unwrap();
    update(&ship, 1, b" world", false);
    let (second, _) = attach(&ship.ways, "mira").unwrap();
    for view in [&first, &second] {
        let said = seen(&ship, view, 0).await.unwrap();
        assert_eq!(said["data"], "\x1bchello world");
        assert_eq!(said["n"], 2);
        assert_eq!(said["agent"]["state"], "at_rest");
    }
    assert_eq!(seen(&ship, &first, 1).await.unwrap()["data"], " world");
    assert_eq!(core(&ship).of("terminal.watch").len(), 1);
}

#[tokio::test]
async fn a_read_waits_for_what_comes() {
    let ship = running("a");
    let (view, _) = attach(&ship.ways, "mira").unwrap();
    let wait = Duration::from_secs(20);
    let read = ship.ways.lookers.read("mira", &view, 1, wait);
    let (said, ()) = tokio::join!(read, async { update(&ship, 1, b"b", false) });
    assert_eq!(said.unwrap()["data"], "b");
}

#[tokio::test]
async fn a_character_that_is_not_complete_waits_for_the_rest() {
    let ship = running("");
    let (view, _) = attach(&ship.ways, "mira").unwrap();
    let bytes = "ю".as_bytes();
    update(&ship, 1, &bytes[..1], false);
    assert_eq!(seen(&ship, &view, 1).await.unwrap().get("data"), None);
    update(&ship, 2, &bytes[1..], false);
    assert_eq!(seen(&ship, &view, 2).await.unwrap()["data"], "ю");
    update(&ship, 3, b"\xffx", false);
    assert_eq!(seen(&ship, &view, 3).await.unwrap()["data"], "\u{fffd}x");
}

#[tokio::test]
async fn a_new_whole_screen_replaces_what_was_kept_and_an_empty_end_keeps_it() {
    let ship = running("old");
    let (view, _) = attach(&ship.ways, "mira").unwrap();
    update(&ship, 1, b"new", true);
    assert_eq!(seen(&ship, &view, 1).await.unwrap()["data"], "\x1bcnew");
    assert_eq!(seen(&ship, &view, 0).await.unwrap()["data"], "\x1bcnew");
    ship.ways.lookers.update(&json!({ "agent_id": "mira", "watch_id": "w1", "seq": 2, "session_id": null,
        "state": "sleeping", "reason": null, "reset": true, "data_base64": "" }));
    let said = seen(&ship, &view, 0).await.unwrap();
    assert_eq!((said["data"].as_str(), said["agent"]["state"].as_str()), (Some("\x1bcnew"), Some("shut")));
}

#[tokio::test]
async fn a_missed_update_or_a_new_core_ends_the_views() {
    let ship = running("a");
    let (view, _) = attach(&ship.ways, "mira").unwrap();
    // The watch of how it stands and an old number change nothing.
    ship.ways.lookers.update(&json!({ "agent_id": "mira", "watch_id": "states", "seq": 9 }));
    update(&ship, 0, b"again", false);
    assert!(seen(&ship, &view, 0).await.is_some());
    update(&ship, 2, b"c", false);
    assert!(seen(&ship, &view, 0).await.is_none());
    let (view, _) = attach(&ship.ways, "mira").unwrap();
    ship.ways.lookers.clear();
    assert!(seen(&ship, &view, 0).await.is_none());
    assert_eq!(core(&ship).of("terminal.watch").len(), 2);
}

#[tokio::test]
async fn an_update_of_another_session_ends_the_views() {
    let ship = running("a");
    let (view, _) = attach(&ship.ways, "mira").unwrap();
    // The client was put to sleep: what it showed stays.
    ship.ways.lookers.update(&json!({ "agent_id": "mira", "watch_id": "w1", "seq": 1, "session_id": null,
        "state": "sleeping", "reason": null, "reset": true, "data_base64": "" }));
    assert!(seen(&ship, &view, 0).await.is_some());
    // And started anew: it has not the size the lookers gave the one before.
    update(&ship, 2, b"new", true);
    assert!(seen(&ship, &view, 0).await.is_none());
}

#[test]
fn what_comes_while_the_watch_is_asked_waits_and_is_taken() {
    let Ship { mut ways, core, .. } = ship(crew());
    let frame = json!({ "session_id": "p1", "state": "busy", "program": "claude", "reason": null });
    core.lock().unwrap().frames.insert("mira".into(), frame);
    let later: Arc<OnceLock<&'static Ways>> = Arc::default();
    let asking = later.clone();
    ways.core = Box::new(move |op, body| {
        if op == "terminal.watch" {
            let ways = *asking.get().unwrap();
            let (told, done) = mpsc::channel();
            // The core's news come on a thread of the server, which must not wait for this answer.
            std::thread::spawn(move || {
                for (watch, seq, data) in [("states", 7, "no"), ("w1", 1, "b")] {
                    ways.lookers.update(&json!({ "agent_id": "mira", "watch_id": watch, "seq": seq,
                        "session_id": "p1", "state": "ready", "reason": null, "reset": false,
                        "data_base64": STANDARD.encode(data) }));
                }
                let _ = told.send(());
            });
            done.recv_timeout(Duration::from_secs(5)).expect("an update waits for the watch");
        }
        core.lock().unwrap().ask(op, body)
    });
    let ways: &'static Ways = Box::leak(Box::new(ways));
    assert!(later.set(ways).is_ok());
    let (_, mirror) = attach(ways, "mira").unwrap();
    let said = lock(&mirror.screen).seen(0);
    assert_eq!((&said["n"], said["data"].as_str()), (&json!(2), Some("\x1bcb")));
}

#[tokio::test]
async fn a_view_of_one_agent_shows_nothing_of_another() {
    let ship = running("a");
    let (view, _) = attach(&ship.ways, "mira").unwrap();
    assert!(ship.ways.lookers.mirror("other", &view).is_none());
    detach(&ship.ways, "other", &view);
    assert!(seen(&ship, &view, 0).await.is_some());
}

#[test]
fn the_watch_ends_with_the_last_view_and_a_view_nobody_asked_about_is_gone() {
    let ship = running("a");
    let (first, _) = attach(&ship.ways, "mira").unwrap();
    let (second, _) = attach(&ship.ways, "mira").unwrap();
    detach(&ship.ways, "mira", &first);
    assert!(core(&ship).of("terminal.unwatch").is_empty());
    sweep(&ship.ways, Instant::now());
    assert!(ship.ways.lookers.mirror("mira", &second).is_some());
    sweep(&ship.ways, Instant::now() + IDLE);
    assert!(ship.ways.lookers.mirror("mira", &second).is_none());
    let unwatched = core(&ship).of("terminal.unwatch");
    assert_eq!(unwatched, [json!({ "agent_id": "mira", "watch_id": "w1" })]);
}

#[test]
fn a_watch_the_core_refuses_leaves_no_view() {
    let ship = running("a");
    core(&ship).refusing.insert("terminal.watch", "unavailable");
    assert_eq!(attach(&ship.ways, "mira").err().unwrap()["code"], "unavailable");
    core(&ship).refusing.clear();
    assert!(attach(&ship.ways, "mira").is_ok());
    assert_eq!(core(&ship).of("terminal.watch").len(), 2);
}

#[test]
fn a_dropped_mirror_unwatches_its_replaced_watch() {
    let first = running("a");
    let _ = attach(&first.ways, "mira").unwrap();
    let frame = |seq| {
        json!({ "agent_id": "mira", "watch_id": "w1", "seq": seq, "session_id": "p1",
            "state": "ready", "reason": null, "reset": false, "data_base64": "" })
    };
    assert!(first.ways.lookers.update(&frame(1)).is_none());
    let dropped = first.ways.lookers.update(&frame(3)).expect("gap drops the mirror");
    assert!(first.ways.lookers.update(&frame(4)).is_none());
    unwatch(&first.ways, "mira", &dropped);
    assert_eq!(
        core(&first).of("terminal.unwatch"),
        [json!({ "agent_id": "mira", "watch_id": "w1" })]
    );

    // An early frame that fails while terminal.watch is in flight unwatches w1 directly.
    let Ship { mut ways, core, .. } = ship(crew());
    let busy = json!({ "session_id": "p1", "state": "busy", "program": "claude", "reason": null });
    core.lock().unwrap().frames.insert("mira".into(), busy);
    let later: Arc<OnceLock<&'static Ways>> = Arc::default();
    let asking = later.clone();
    let recorded = core.clone();
    ways.core = Box::new(move |op, body| {
        if op == "terminal.watch" {
            let ways = *asking.get().unwrap();
            let (told, done) = mpsc::channel();
            std::thread::spawn(move || {
                ways.lookers.update(&json!({ "agent_id": "mira", "watch_id": "w1", "seq": 2,
                    "session_id": "p1", "state": "ready", "reason": null, "reset": false,
                    "data_base64": "" }));
                let _ = told.send(());
            });
            done.recv_timeout(Duration::from_secs(5)).expect("early frame waits");
        }
        recorded.lock().unwrap().ask(op, body)
    });
    let ways: &'static Ways = Box::leak(Box::new(ways));
    assert!(later.set(ways).is_ok());
    let _ = attach(ways, "mira").unwrap();
    assert_eq!(
        core.lock().unwrap().of("terminal.unwatch"),
        [json!({ "agent_id": "mira", "watch_id": "w1" })]
    );
}

#[test]
fn the_page_has_its_own_words_for_the_states() {
    for (state, reason, expected) in [
        ("ready", None, ("at_rest", None)),
        ("busy", None, ("at_work", None)),
        ("starting", None, ("opening", None)),
        // A person has touched the live terminal: they may go on typing.
        ("unknown", None, ("at_rest", None)),
        ("sleeping", None, ("shut", None)),
        ("stopped", None, ("shut", None)),
        ("blocked", Some("authentication_required"), ("at_rest", Some("sign_in"))),
        ("blocked", Some("authentication_failed"), ("at_rest", Some("sign_in"))),
        ("blocked", Some("account_blocked"), ("at_rest", Some("account"))),
        ("blocked", Some("input_needed"), ("at_rest", Some("question"))),
        ("blocked", Some("permission_prompt"), ("at_rest", Some("question"))),
        ("blocked", Some("rate_limit"), ("at_rest", Some("limit"))),
        ("blocked", Some("turn_failed"), ("at_rest", Some("client"))),
        ("blocked", None, ("at_rest", Some("client"))),
    ] {
        assert_eq!(words(state, reason), expected, "{state} {reason:?}");
    }
}
