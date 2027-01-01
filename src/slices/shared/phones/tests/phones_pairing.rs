//! Connecting over Wi-Fi on a stand-in adb: by the code, by the QR's name, and what is seen near before that. Every
//! serial, address and code here is made up.
use super::fleet::{Reported, Standing, Transport};
use super::phones_fleet::usb;
use super::phones_rig::*;
use super::phones_seam::Scene;
use super::registry::{self, Phone};
use super::*;
use serde_json::{Value, json};

const SHOWS_CODE: &str = "adb-NET-abc\t_adb-tls-pairing._tcp\t192.168.1.9:40000\n";
const CONNECTED: &str = "List of devices attached\nadb-NET-abc._adb-tls-connect._tcp device product:x model:Net_One transport_id:7\n\n";

async fn pairs(bridge: &Bridge, body: Value) -> (u16, Value) {
    call(bridge, captain(), Method::POST, "/phones/pair", body).await
}
fn records(rig: &Rig) -> Vec<Phone> {
    rig.registry(registry::LOCAL).list().unwrap()
}

#[tokio::test]
async fn the_code_pairs_the_phone_that_shows_it_and_puts_it_into_the_project() {
    let rig = rig();
    let bridge = rig.local();
    rig.stand.show(NO_PHONE);
    rig.stand.announce(SHOWS_CODE);
    rig.stand.takes("123456", CONNECTED);
    let (status, added) = pairs(&bridge, json!({"code": "123456"})).await;
    assert_eq!(status, 200, "{added}");
    assert_eq!(added["name"], "Net One");
    assert_eq!(added["lending"], true);
    assert_eq!(records(&rig).len(), 1);
    assert!(!rig.stored().contains("123456"), "the code is kept nowhere");
}

#[tokio::test(start_paused = true)]
async fn a_wrong_code_and_a_phone_that_is_not_seen_add_nothing() {
    let rig = rig();
    let bridge = rig.local();
    rig.stand.show(NO_PHONE);
    rig.stand.takes("123456", CONNECTED);
    let unseen = pairs(&bridge, json!({"code": "123456"})).await;
    assert_eq!(unseen, (409, json!({"error": "not_seen"})));
    rig.stand.announce(SHOWS_CODE);
    let wrong = pairs(&bridge, json!({"code": "000000"})).await;
    assert_eq!(wrong, (409, json!({"error": "code"})));
    // A code typed by hand is not tried on a phone that scanned a QR, and the other way round.
    let other = pairs(&bridge, json!({"code": "123456", "service": "hornhoof-ff"})).await;
    assert_eq!(other, (409, json!({"error": "not_seen"})));
    assert!(records(&rig).is_empty());
}

#[tokio::test(start_paused = true)]
async fn an_address_that_does_not_answer_is_a_phone_not_seen_and_not_a_wrong_code_or_no_adb() {
    let rig = rig();
    let bridge = rig.local();
    rig.stand.show(NO_PHONE);
    rig.stand.takes("123456", CONNECTED);
    let body = json!({"code": "123456", "address": "192.168.1.66:40000"});
    for said in ["", "Failed: Unable to start pairing client."] {
        rig.stand.deaf("192.168.1.66:40000", said);
        let unseen = pairs(&bridge, body.clone()).await;
        assert_eq!(unseen, (409, json!({"error": "not_seen"})), "{said:?}");
    }
    let only = pairs(&bridge, json!({"address": "192.168.1.66:40000"})).await;
    assert_eq!(only, (409, json!({"error": "not_seen"})), "only connecting");
    assert!(records(&rig).is_empty());
    // A silent one among those that announce a code does not keep the next from being tried.
    let silent = "adb-OLD\t_adb-tls-pairing._tcp\t192.168.1.66:40000\n";
    rig.stand.announce(&format!("{silent}{SHOWS_CODE}"));
    let (status, added) = pairs(&bridge, json!({"code": "123456"})).await;
    assert_eq!(status, 200, "{added}");
}

#[tokio::test(start_paused = true)]
async fn a_pairing_the_adb_server_leaves_unanswered_is_given_up_within_ten_seconds() {
    let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut adb = super::adb::Adb::new(false);
    adb.probe = server.local_addr().unwrap();
    adb.platform = Some(super::server::Platform::MacOs);
    let since = tokio::time::Instant::now();
    let phone = "192.168.1.66:40000".parse().unwrap();
    assert_eq!(adb.pair(phone, "123456").await, Err(Error::NotSeen));
    assert!(since.elapsed() <= std::time::Duration::from_secs(10));
}

#[tokio::test(start_paused = true)]
async fn a_typed_address_is_connected_and_said_when_nothing_appears_there() {
    let rig = rig();
    let bridge = rig.local();
    rig.stand.show(NO_PHONE);
    let unseen = pairs(&bridge, json!({"address": "192.168.1.9:40001"})).await;
    assert_eq!(unseen, (409, json!({"error": "paired_unseen"})));
    assert_eq!(rig.stand.connected(), ["192.168.1.9:40001"]);
    let odd = pairs(&bridge, json!({"address": "not an address"})).await;
    assert_eq!(odd.0, 400);
}

#[tokio::test]
async fn an_adb_that_does_not_answer_is_said_and_not_a_phone_that_is_not_seen() {
    let rig = rig();
    let bridge = rig.local();
    rig.stand.server_down(true);
    let (status, said) = pairs(&bridge, json!({"code": "123456"})).await;
    assert_eq!((status, &said["error"]), (503, &json!("phone_adb_down")));
}

#[tokio::test]
async fn a_phone_is_called_what_it_calls_itself_and_the_second_one_gets_a_number() {
    let rig = rig();
    let bridge = rig.local();
    rig.stand.show("List of devices attached\nUSBPHONE21 device model:SM_S926B transport_id:21\nUSBPHONE22 device model:SM_S926B transport_id:22\n\n");
    let (_, near) = call(
        &bridge,
        captain(),
        Method::GET,
        "/phones/reported",
        Value::Null,
    )
    .await;
    for found in near.as_array().unwrap() {
        assert_eq!(found["model"], "Galaxy S24+", "{near}");
        let body = json!({"device": found["ref"], "name": found["model"]});
        let added = call(&bridge, captain(), Method::POST, "/phones", body).await;
        assert_eq!(added.0, 201, "{added:?}");
    }
    let names: Vec<String> = records(&rig).into_iter().map(|p| p.name).collect();
    assert_eq!(names, ["Galaxy S24+", "Galaxy S24+ \u{b7} 2"]);
}

#[tokio::test]
async fn a_phone_of_the_project_that_is_off_line_and_announces_is_not_offered_again() {
    let rig = rig();
    let bridge = rig.local();
    add_phone(&bridge, captain(), "Usb One", "Kitchen phone").await;
    let reported = |bridge: Bridge| async move {
        call(
            &bridge,
            captain(),
            Method::GET,
            "/phones/reported",
            Value::Null,
        )
        .await
        .1
    };
    // Seen connected once, its serial is marked; then it goes and announces itself over Wi-Fi.
    reported(bridge.clone()).await;
    rig.stand.show(NO_PHONE);
    rig.stand
        .announce("adb-PHONEAAA1-x1\t_adb-tls-connect._tcp\t192.168.1.7:37215\n");
    let near = reported(bridge.clone()).await;
    assert_eq!(near, json!([]), "{near}");
    assert_eq!(rig.stand.connected(), ["192.168.1.7:37215"]);
}

#[tokio::test]
async fn an_adb_that_cannot_pair_takes_no_code_and_never_calls_it_wrong() {
    let rig = rig();
    let bridge = rig.local();
    rig.stand.show(NO_PHONE);
    rig.stand.announce("old adb");
    let said = pairs(
        &bridge,
        json!({"code": "123456", "address": "192.168.1.9:40000"}),
    )
    .await;
    assert_eq!(said, (503, json!({"error": "unavailable"})));
}

#[tokio::test]
async fn the_words_of_pairing_go_to_the_adb_server_on_its_socket_and_its_answers_are_read() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut adb = super::adb::Adb::new(false);
    adb.probe = server.local_addr().unwrap();
    adb.platform = Some(super::server::Platform::MacOs);
    let heard = tokio::spawn(async move {
        let mut heard = Vec::new();
        for said in ["OKAY0000", "OKAYFAIL0006Failed", "FAIL0007unknown"] {
            let (mut line, _) = server.accept().await.unwrap();
            let mut word = vec![0; 4];
            line.read_exact(&mut word).await.unwrap();
            let length = usize::from_str_radix(std::str::from_utf8(&word).unwrap(), 16);
            word = vec![0; length.unwrap()];
            line.read_exact(&mut word).await.unwrap();
            line.write_all(said.as_bytes()).await.unwrap();
            heard.push(String::from_utf8(word).unwrap());
        }
        heard
    });
    assert!(adb.mdns().await.unwrap().is_empty());
    let phone = "192.168.1.9:40000".parse().unwrap();
    assert_eq!(
        adb.pair(phone, "123456").await.unwrap(),
        None,
        "a wrong code"
    );
    assert!(adb.mdns().await.is_err(), "a word the server does not know");
    let words = heard.await.unwrap();
    assert_eq!(words[0], "host:mdns:services");
    assert_eq!(words[1], "host:pair:123456:192.168.1.9:40000");
}

#[tokio::test]
async fn a_server_of_our_own_with_no_other_computer_takes_no_qr_but_takes_the_digits() {
    let rig = rig();
    let mut bridge = rig.local();
    bridge.adb.own = Some("/nowhere".into());
    rig.stand.show(NO_PHONE);
    let scanned = pairs(&bridge, json!({"code": "ab12", "service": "hornhoof-ff"})).await;
    assert_eq!(scanned, (409, json!({"error": "no_qr"})));
    let typed = pairs(&bridge, json!({"code": "123456"})).await;
    assert_eq!(typed, (409, json!({"error": "not_seen"})));
}

#[tokio::test]
async fn a_phone_connected_by_its_name_and_then_by_an_address_is_one_phone() {
    let rig = rig();
    let bridge = rig.local();
    // Transports 7 and 8 answer as the same phone.
    let by_name = "adb-PHONEAAA1-x1._adb-tls-connect._tcp device model:One transport_id:7\n";
    rig.stand
        .show(&format!("List of devices attached\n{by_name}\n"));
    let (_, added) = add_phone(&bridge, captain(), "One", "Kitchen phone").await;
    let by_address = "192.168.1.9:40001 device model:One transport_id:8\n";
    rig.stand.show(&format!(
        "List of devices attached\n{by_name}{by_address}\n"
    ));
    let (status, again) = pairs(&bridge, json!({"address": "192.168.1.9:40001"})).await;
    assert_eq!((status, &again["id"]), (200, &added["id"]), "{again}");
    assert_eq!(records(&rig).len(), 1);
    assert_eq!(views(&bridge, captain()).await.len(), 1);
    let near = call(
        &bridge,
        captain(),
        Method::GET,
        "/phones/reported",
        Value::Null,
    )
    .await;
    assert_eq!(near.1, json!([]));
}

#[tokio::test]
async fn near_are_the_phones_the_project_does_not_have_each_once() {
    let rig = rig();
    let bridge = rig.local();
    add_phone(&bridge, captain(), "Usb One", "Kitchen phone").await;
    rig.stand
        .announce("adb-OTHER-x\t_adb-tls-connect._tcp\t192.168.1.7:37215\n");
    let (status, near) = call(
        &bridge,
        captain(),
        Method::GET,
        "/phones/reported",
        Value::Null,
    )
    .await;
    assert_eq!(status, 200);
    let near = near.as_array().unwrap();
    assert!(near.iter().all(|p| p["model"] != "Usb One"), "{near:?}");
    let unpaired: Vec<&Value> = near.iter().filter(|p| p["state"] == "unpaired").collect();
    assert_eq!(unpaired.len(), 1, "{near:?}");
    assert_eq!(unpaired[0]["address"], "192.168.1.7:37215");
}

/// A project on this computer (no phone here) with another computer `m1` on line that reports `phones`.
fn beside(rig: &Rig, phones: Vec<Reported>) -> (std::sync::Arc<Scene>, Bridge) {
    let scene = Scene::new();
    scene.machine("m1", "online");
    scene.reports("m1", Some(phones));
    let linked = scene.linked();
    let lending = rig.lending_over(registry::LOCAL, std::sync::Arc::new(linked.clone()));
    let mut bridge = rig.bridge_on(&lending);
    bridge.join(linked);
    scene.serve(&bridge);
    rig.stand.show(NO_PHONE);
    (scene, bridge)
}

#[tokio::test(start_paused = true)]
async fn the_computer_that_sees_the_phone_pairs_it_and_its_wrong_code_is_not_hidden() {
    let rig = rig();
    let (scene, bridge) = beside(&rig, Vec::new());
    scene.orders_say(json!({"status": "done", "output": "code"}));
    let wrong = pairs(&bridge, json!({"code": "000000"})).await;
    assert_eq!(wrong, (409, json!({"error": "code"})));
    let key = "a".repeat(64);
    scene.orders_say(json!({"status": "done", "output": format!("{key} Net One")}));
    let (status, added) = pairs(&bridge, json!({"code": "123456"})).await;
    assert_eq!(status, 200, "{added}");
    assert_eq!(added["name"], "Net One");
    let kept = records(&rig);
    assert_eq!(kept[0].machine.as_deref(), Some("m1"));
    assert_eq!(
        (kept[0].hardware_key.as_str(), kept[0].lending),
        (key.as_str(), true)
    );
    assert!(!rig.stored().contains("123456"), "the code is kept nowhere");
}

#[tokio::test]
async fn near_another_computer_are_shown_once_and_not_when_one_is_connected_there() {
    let rig = rig();
    let seen = |key: &str, standing| Reported {
        standing,
        transport: Transport::Wifi,
        ..usb(key.repeat(64))
    };
    let phones = vec![
        seen("1", Standing::Unauthorized),
        seen("2", Standing::Unpaired),
        seen("3", Standing::Offline),
    ];
    let (scene, bridge) = beside(&rig, phones);
    scene.machine("m2", "online");
    let again = vec![seen("2", Standing::Unpaired), seen("3", Standing::Unpaired)];
    scene.reports("m2", Some(again));
    let (_, near) = call(
        &bridge,
        captain(),
        Method::GET,
        "/phones/reported",
        Value::Null,
    )
    .await;
    let states: Vec<&Value> = near
        .as_array()
        .unwrap()
        .iter()
        .map(|p| &p["state"])
        .collect();
    assert_eq!(states, ["unauthorized", "unpaired"], "{near}");
}

#[tokio::test]
async fn paused_or_offline_machine_takes_no_pair_order() {
    for offline in [false, true] {
        let rig = rig();
        let (scene, bridge) = beside(&rig, Vec::new());
        scene.hold();
        rig.stand.announce("old adb");
        let task = tokio::spawn({
            let bridge = bridge.clone();
            async move { pairs(&bridge, json!({"code": "123456"})).await }
        });
        let linked = bridge.linked.as_ref().unwrap();
        let wait = async {
            while linked.waiting() == 0 {
                tokio::time::sleep(std::time::Duration::from_millis(2)).await;
            }
        };
        tokio::time::timeout(std::time::Duration::from_secs(2), wait)
            .await
            .expect("pair order queued");
        if offline {
            scene.machine("m1", "offline");
        } else {
            bridge.pause.set(true);
        }
        let taken = joint::at_once(&bridge, "take_order", json!({"machine": "m1"})).unwrap();
        assert!(taken.is_null(), "offline={offline}, got {taken}");
        let (status, _) = task.await.unwrap();
        assert_ne!(status, 200, "offline={offline}");
        assert!(records(&rig).is_empty(), "offline={offline}");
    }
}

#[tokio::test]
async fn offline_machine_does_not_hide_unpaired_phone_of_online_machine() {
    let rig = rig();
    let key = "3".repeat(64);
    let seen = |standing| Reported {
        standing,
        transport: Transport::Wifi,
        ..usb(key.clone())
    };
    let (scene, bridge) = beside(&rig, vec![seen(Standing::Offline)]);
    scene.machine("m1", "offline");
    scene.machine("m2", "online");
    scene.reports("m2", Some(vec![seen(Standing::Unpaired)]));
    let (_, near) = call(
        &bridge,
        captain(),
        Method::GET,
        "/phones/reported",
        Value::Null,
    )
    .await;
    let list = near.as_array().unwrap();
    assert_eq!(list.len(), 1, "{near}");
    assert_eq!(
        (&list[0]["machine"], &list[0]["state"]),
        (&json!("m2"), &json!("unpaired"))
    );
}

#[tokio::test]
async fn registered_phone_that_becomes_unauthorized_after_restart_is_not_duplicated_nearby() {
    let rig = rig();
    let bridge = rig.local();
    // Use the hardware serial returned by `identity_of("7")` so the saved `serial_mark` matches the unauthorized entry.
    rig.stand.show(
        "List of devices attached\nPHONEAAA1 device usb:1-1 model:Usb_One transport_id:7\n\n",
    );
    add_phone(&bridge, captain(), "Usb One", "Kitchen phone").await;
    let (_, before) = call(
        &bridge,
        captain(),
        Method::GET,
        "/phones/reported",
        Value::Null,
    )
    .await;
    assert_eq!(before, json!([]));
    bridge.registry.names.forget_all();
    rig.stand
        .show(&UNAUTHORIZED.replace("USBPHONE01", "PHONEAAA1"));
    let (_, near) = call(
        &bridge,
        captain(),
        Method::GET,
        "/phones/reported",
        Value::Null,
    )
    .await;
    assert_eq!(near, json!([]));
}

/// The tool `phone` of an agent: the same three acts as the page's routes.
async fn told(bridge: &Bridge, ask: Value) -> Value {
    super::people::tool(bridge, "mira", &ask).await
}

#[tokio::test(start_paused = true)]
async fn an_agent_pairs_by_address_and_code_as_the_page_does() {
    let rig = rig();
    let bridge = rig.local();
    rig.stand.show(NO_PHONE);
    rig.stand.announce(SHOWS_CODE);
    rig.stand.takes("123456", CONNECTED);
    let wrong = told(&bridge, json!({"do": "pair", "code": "000000"})).await;
    assert_eq!(
        wrong["refused"],
        "The phone did not take this code: read it from the phone's screen again."
    );
    let bad = told(
        &bridge,
        json!({"do": "pair", "address": "kitchen", "code": "123456"}),
    )
    .await;
    assert!(
        bad["refused"].as_str().unwrap().starts_with("Not accepted"),
        "{bad}"
    );
    assert!(records(&rig).is_empty());
    let done = told(&bridge, json!({"do": "pair", "code": "123456"})).await;
    assert_eq!(done["done"], "Net One is paired and in the project.");
    assert_eq!(records(&rig).len(), 1);
    assert!(!rig.stored().contains("123456"), "the code is kept nowhere");
}

#[tokio::test]
async fn an_agent_adds_what_it_found() {
    let rig = rig();
    let bridge = rig.local();
    rig.stand
        .show("List of devices attached\nUSBPHONE21 device model:SM_S926B transport_id:21\n\n");
    let found = told(&bridge, json!({"do": "found"})).await;
    let found: Value = serde_json::from_str(found["done"].as_str().unwrap()).unwrap();
    let ask = json!({"do": "add", "phone": found[0]["ref"], "name": "Kitchen"});
    let done = told(&bridge, ask).await;
    assert_eq!(done["done"], "Kitchen is in the project.");
    assert_eq!(records(&rig)[0].name, "Kitchen");
    let nameless = told(&bridge, json!({"do": "add", "phone": "x"})).await;
    assert!(nameless["refused"].is_string(), "{nameless}");
}

/// The call carries the pairing code: the core keeps it out of its journal only when the tool is marked.
#[test]
fn the_phone_tool_is_marked_as_carrying_a_secret() {
    let contract: serde_json::Value =
        serde_json::from_str(include_str!("../contract/operations.json")).unwrap();
    assert_eq!(contract["phone"]["tool"]["secret"], true);
}
