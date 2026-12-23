//! Whether a phone is there (V1 presence.ts) and what an agent is told when it is not: connection ready / not_connected
//! / computer_offline with the problem adb_down / unauthorized / offline / not_listed, a refusal at once with the
//! reason and the words of V1 instead of a place in the line, and a visible reason when the phone's person stopped
//! lending it. adb is a stand-in that lists what the test says; the machines are the owners' stand-in. Nothing here
//! identifies a real phone.
use super::phones_fleet::*;
use super::phones_line::*;
use super::phones_rig::*;
use super::presence::Problem;
use super::queue::Status;
use super::registry;
use super::tests::json_body;
use super::work::{Machine, Turn};
use super::*;
use serde_json::Value;

async fn first_view(bridge: &Bridge) -> Value {
    views(bridge, captain()).await.remove(0)
}
fn link_of(v: &Value) -> (&str, Option<&str>) {
    (v["connection"].as_str().unwrap(), v["problem"].as_str())
}

#[tokio::test]
async fn a_phone_adb_lists_ready_is_connected_and_one_it_does_not_says_why() {
    let l = line();
    let bridge = l.rig.bridge_on(&l.queue);
    assert_eq!(link_of(&first_view(&bridge).await), ("ready", None));
    for (list, problem) in [
        (NO_PHONE, "not_listed"),
        (UNAUTHORIZED, "unauthorized"),
        (OFFLINE, "offline"),
    ] {
        l.rig.stand.show(list);
        let seen = first_view(&bridge).await;
        assert_eq!(
            link_of(&seen),
            ("not_connected", Some(problem)),
            "{problem}"
        );
        assert_eq!(seen["state"], "offline", "{problem}: the old state stays");
    }
    l.rig.stand.show(TWO);
    assert_eq!(link_of(&first_view(&bridge).await), ("ready", None));
}

#[tokio::test]
async fn an_adb_server_that_does_not_answer_is_adb_down_for_every_phone_and_they_come_back() {
    let l = line();
    l.queue
        .registry
        .register(
            &principal("captain", true),
            found_second_here("192.0.2.7:5555"),
            "Second",
        )
        .unwrap();
    let bridge = l.rig.bridge_on(&l.queue);
    l.rig.stand.server_down(true);
    for seen in views(&bridge, captain()).await {
        assert_eq!(link_of(&seen), ("not_connected", Some("adb_down")));
    }
    l.rig.stand.server_down(false);
    for seen in views(&bridge, captain()).await {
        assert_eq!(link_of(&seen), ("ready", None));
    }
}

#[tokio::test]
async fn a_phone_of_another_machine_follows_its_machine_not_the_adb_of_this_computer() {
    let p = pair();
    let (l, bridge) = (&p.l, &p.bridge);
    l.rig.stand.show(NO_PHONE);
    let first = |views: Vec<Value>| views.into_iter().find(|v| v["id"] == l.phone.as_str());
    for (machine, expected) in [
        (Machine::Online, ("ready", None)),
        (Machine::Offline, ("computer_offline", None)),
        (Machine::Revoked, ("computer_offline", None)),
    ] {
        l.rig.facts.machine("m1", machine);
        let seen = first(views(bridge, captain()).await).unwrap();
        assert_eq!(link_of(&seen), expected, "{machine:?}");
    }
}

#[tokio::test]
async fn an_agent_is_refused_at_once_with_the_reason_and_does_not_wait_for_a_phone_that_is_not_there()
 {
    let l = line();
    let bridge = l.rig.bridge_on(&l.queue);
    let a1 = l.works("a1");
    for (list, down, problem) in [
        (NO_PHONE, false, Problem::NotListed),
        (UNAUTHORIZED, false, Problem::Unauthorized),
        (OFFLINE, false, Problem::Offline),
        (TWO, true, Problem::AdbDown),
    ] {
        l.rig.stand.show(list);
        l.rig.stand.server_down(down);
        first_view(&bridge).await; // the look of the panel is what the queue knows
        assert_eq!(
            l.queue.acquire(&a1, &l.phone, None).unwrap_err(),
            Error::NotThere(problem),
            "{problem:?}"
        );
        assert_eq!((l.held(), l.waiting()), (false, 0), "{problem:?}: no place");
    }
    assert_eq!(l.rig.stand.reached(), 0);
    l.rig.stand.show(TWO);
    l.rig.stand.server_down(false);
    first_view(&bridge).await;
    let got = l.queue.acquire(&a1, &l.phone, None).unwrap();
    assert_eq!(state(&got), (Status::Active, 0, None), "it came back");
}

#[tokio::test]
async fn the_refusal_says_in_the_words_of_v1_what_is_wrong_and_what_to_do() {
    for (problem, code, words) in [
        (
            Problem::AdbDown,
            "phone_adb_down",
            "The phone's computer does not answer on its adb server right now. It looks for it again by itself, and the phone comes back once it answers. Try again in a moment.",
        ),
        (
            Problem::Unauthorized,
            "phone_unauthorized",
            "The phone asks its owner to allow USB debugging. The owner needs to unlock the phone and tap Allow on its screen; it comes back by itself after that.",
        ),
        (
            Problem::Offline,
            "phone_adb_offline",
            "The computer lists the phone but it does not answer, and trying to reconnect it did not help. The owner needs to plug it in again and unlock it.",
        ),
        (
            Problem::NotListed,
            "phone_not_connected",
            "The phone is not connected to its computer: adb there does not list it. Plug it in by USB, or turn on Wireless debugging on it and add it again with its address.",
        ),
    ] {
        let response = Error::NotThere(problem).into_response();
        assert_eq!(response.status(), 503, "{problem:?}");
        assert_eq!(
            json_body(response).await,
            json!({"error": code, "message": words}),
            "{problem:?}"
        );
    }
}

#[tokio::test]
async fn a_phone_its_person_stopped_is_refused_as_stopped_and_not_as_a_gone_session() {
    let l = line();
    let a1 = l.works("a1");
    l.queue
        .registry
        .set_lending(&principal("captain", true), &l.phone, false)
        .unwrap();
    assert_eq!(
        l.queue.acquire(&a1, &l.phone, None).unwrap_err(),
        Error::Stopped
    );
    let response = Error::Stopped.into_response();
    assert_eq!(response.status(), 409);
    assert_eq!(
        json_body(response).await,
        json!({"error": "phone_stopped", "message": "The phone's person has stopped lending it."})
    );
    assert_eq!((l.held(), l.waiting()), (false, 0));
}

#[tokio::test]
async fn a_session_the_person_ended_by_stopping_says_stopped_to_the_holder_and_to_the_line() {
    let l = line();
    let bridge = l.rig.bridge_on(&l.queue);
    let (a1, a2, a3) = (l.works("a1"), l.works("a2"), l.works("a3"));
    let (first, second) = (l.take(&a1), l.take(&a2));
    let stop = format!("/phones/{}/stop", l.phone);
    assert_eq!(
        call(&bridge, captain(), Method::POST, &stop, json!({}))
            .await
            .0,
        200
    );
    for (who, receipt) in [(&a1, &first), (&a2, &second)] {
        assert_eq!(
            reach(&l, who, &receipt.id, "tap").await.unwrap_err(),
            Error::Stopped
        );
    }
    assert_eq!(l.rig.stand.reached(), 0, "nothing went to adb");
    // A session that ended for another reason is still only gone.
    l.queue
        .registry
        .set_lending(&principal("captain", true), &l.phone, true)
        .unwrap();
    let third = l.take(&a3);
    l.turn_ends("a3", Turn::Over);
    assert_eq!(
        reach(&l, &a3, &third.id, "tap").await.unwrap_err(),
        Error::SessionGone
    );
}

#[tokio::test]
async fn a_look_sends_nothing_to_a_phone_and_adding_asks_it_and_names_it_for_this_process() {
    let rig = rig();
    let first = rig.local();
    let usb = add_phone(&first, captain(), "Usb One", "Kitchen phone")
        .await
        .1;
    add_phone(&first, captain(), "Wifi Two", "Hall phone").await;
    // A process that has just started knows nothing of how adb names the phones: they are away because adb lists
    // devices it cannot tell from the records (unrecognized), and no look asks a phone.
    let bridge = rig.bridge(rig.cold(registry::LOCAL));
    let before = rig.stand.reached();
    for _ in 0..2 {
        for seen in views(&bridge, captain()).await {
            assert_eq!(link_of(&seen), ("not_connected", Some("unrecognized")));
        }
    }
    // The USB phone is plugged in again, a new transport: still nothing is asked.
    rig.stand
        .show(&TWO.replace("transport_id:7", "transport_id:8"));
    views(&bridge, captain()).await;
    assert_eq!(
        rig.stand.reached(),
        before,
        "a look sends nothing to a phone"
    );
    // The person adds it again: the phone is asked who it is (to bind it and to check the binding), the same record,
    // and it is there; the other one is still unrecognized.
    let (status, again) = add_phone(&bridge, captain(), "Usb One", "Kitchen phone").await;
    assert_eq!((status, &again["id"]), (201, &usb["id"]));
    assert_eq!(
        rig.stand.reached() - before,
        2,
        "bind and verify of the added phone only"
    );
    let after = rig.stand.reached();
    let seen = views(&bridge, captain()).await;
    assert_eq!(rig.stand.reached(), after);
    assert_eq!(
        seen.iter().filter(|p| p["connection"] == "ready").count(),
        1,
        "the one that was added"
    );
    // A device that adb does not list ready is not there, and nothing is asked.
    rig.stand.show(UNAUTHORIZED);
    let waiting = views(&bridge, captain()).await;
    assert_eq!(rig.stand.reached(), after);
    assert_eq!(
        link_of(&waiting[0]),
        ("not_connected", Some("unauthorized"))
    );
}

#[tokio::test]
async fn without_the_operation_of_machines_the_list_answers_and_the_phones_are_offline_until_it_is_there()
 {
    let rig = rig();
    add_phone(&rig.local(), captain(), "Usb One", "Kitchen phone").await;
    let mut bridge = rig.bridge(rig.cold(registry::LOCAL));
    bridge.keys = Bridge::new(rig.stand.adb()).keys.clone();
    let before = rig.stand.reached();
    let seen = views(&bridge, captain()).await; // 200, never a 503
    assert_eq!(seen[0]["online"], false);
    assert_eq!(seen[0]["state"], "offline");
    let asked = rig.stand.reached();
    views(&bridge, captain()).await;
    assert_eq!(rig.stand.reached(), asked, "no key: not asked again");
    assert_eq!(asked, before, "a look asks no phone");
}
