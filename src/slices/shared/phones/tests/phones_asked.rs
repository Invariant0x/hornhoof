//! A phone asked itself what it announces, as behind Docker's bridge where the ADB server hears nothing. The phone is a
//! stand-in on UDP of this computer; every serial and port here is made up.
use super::phones_rig::*;
use super::registry;
use super::*;
use serde_json::json;
use tokio::net::UdpSocket;

const SERVICE: [&str; 3] = ["_adb-tls-connect", "_tcp", "local"];
const HERE: &str = "127.0.0.1";

fn name(labels: &[&str]) -> Vec<u8> {
    let mut out = Vec::new();
    for label in labels {
        out.push(label.len() as u8);
        out.extend(label.as_bytes());
    }
    out.push(0);
    out
}
fn record(owner: &[u8], kind: u16, body: &[u8]) -> Vec<u8> {
    let mut out = owner.to_vec();
    out.extend(kind.to_be_bytes());
    out.extend([0, 1, 0, 0, 0, 120]);
    out.extend((body.len() as u16).to_be_bytes());
    out.extend(body);
    out
}
fn header(answers: u16, additional: u16) -> Vec<u8> {
    let mut out = vec![0, 0, 0x84, 0, 0, 1];
    out.extend(answers.to_be_bytes());
    out.extend([0, 0]);
    out.extend(additional.to_be_bytes());
    out
}
fn srv(port: u16) -> Vec<u8> {
    let mut body = vec![0, 0, 0, 0];
    body.extend(port.to_be_bytes());
    body.extend(name(&["Android", "local"]));
    body
}
/// An answer as Android gives it: the question again, a PTR, and the SRV of the service with its names compressed.
fn answer(port: u16) -> Vec<u8> {
    let mut out = header(1, 1);
    out.extend(name(&SERVICE));
    out.extend([0, 12, 0, 1]);
    let service = [0xc0, 12];
    let mut instance = name(&["adb-PHONEAAA1-x1"]);
    instance.pop();
    instance.extend(service);
    let at = out.len() + service.len() + 10;
    out.extend(record(&service, 12, &instance));
    out.extend(record(&[0xc0, at as u8], 33, &srv(port)));
    out
}

/// A phone that answers its questions with these datagrams in turn, and then is silent. Gives its port.
async fn phone(says: Vec<Vec<u8>>) -> u16 {
    let socket = UdpSocket::bind((HERE, 0)).await.unwrap();
    let port = socket.local_addr().unwrap().port();
    tokio::spawn(async move {
        let mut says = says.into_iter();
        let mut asked = [0; 512];
        loop {
            let (length, from) = socket.recv_from(&mut asked).await.unwrap();
            assert!(asked[..length].ends_with(&[&name(&SERVICE)[..], &[0, 12, 0, 1]].concat()));
            if let Some(said) = says.next() {
                socket.send_to(&said, from).await.unwrap();
            }
        }
    });
    port
}
async fn ports(asks: u16) -> Vec<u16> {
    let heard = mdns::ask((std::net::Ipv4Addr::LOCALHOST, asks).into()).await;
    for service in &heard {
        assert_eq!(service.instance, "adb-PHONEAAA1-x1");
        assert_eq!(service.kind, registry::CONNECT_SERVICE);
        assert_eq!(service.address.ip().to_string(), HERE);
    }
    heard.iter().map(|s| s.address.port()).collect()
}

#[tokio::test]
async fn the_port_is_read_from_the_answer_of_the_phone_also_when_the_first_one_is_lost() {
    assert_eq!(ports(phone(vec![answer(37215)]).await).await, [37215]);
    let lost = phone(vec![Vec::new(), answer(40123)]).await;
    assert_eq!(ports(lost).await, [40123]);
}

#[tokio::test]
async fn a_phone_that_does_not_answer_is_given_up_soon() {
    let since = std::time::Instant::now();
    assert!(ports(phone(Vec::new()).await).await.is_empty());
    assert!(since.elapsed() < std::time::Duration::from_secs(3));
}

#[tokio::test]
async fn a_broken_a_looping_and_a_strange_answer_give_nothing() {
    let good = answer(37215);
    let mut looping = header(1, 0);
    looping.extend(name(&SERVICE));
    looping.extend([0, 12, 0, 1]);
    let here = looping.len() as u8;
    // A pointer to itself, and a label followed by a pointer back to it.
    let mut itself = looping.clone();
    itself.extend(record(&[0xc0, here], 33, &srv(1)));
    let mut round = looping.clone();
    round.extend(record(&[1, b'a', 0xc0, here], 33, &srv(1)));
    let mut overlong = good.clone();
    let end = overlong.len();
    overlong[end - srv(1).len() - 1] = 200;
    let other = [
        header(1, 0),
        name(&SERVICE),
        vec![0, 12, 0, 1],
        record(&name(&["x", "_adb-tls-pairing", "_tcp", "local"]), 33, &srv(9)),
    ]
    .concat();
    let mut question = good.clone();
    question[2] = 0;
    let bad = [
        good[..good.len() - 4].to_vec(),
        good[..7].to_vec(),
        itself,
        round,
        overlong,
        other,
        question,
        answer(0),
        vec![0xff; 4096],
    ];
    for said in bad {
        let asks = phone(vec![said.clone(), said.clone(), said.clone()]).await;
        assert!(ports(asks).await.is_empty(), "{said:?}");
    }
}

#[tokio::test]
async fn only_the_address_asked_may_answer() {
    let asked = UdpSocket::bind((HERE, 0)).await.unwrap();
    let port = asked.local_addr().unwrap().port();
    tokio::spawn(async move {
        let other = UdpSocket::bind((HERE, 0)).await.unwrap();
        let mut heard = [0; 512];
        loop {
            let (_, from) = asked.recv_from(&mut heard).await.unwrap();
            other.send_to(&answer(6666), from).await.unwrap();
        }
    });
    assert!(ports(port).await.is_empty());
}

const LISTED: &str =
    "List of devices attached\n127.0.0.1:41000 device model:Net_One transport_id:7\n\n";

/// A ship in Docker: its ADB server is its own and hears no announcement; the phone answers for itself.
async fn bridged(rig: &Rig, registry: registry::Registry, port: u16) -> Bridge {
    let mut bridge = rig.bridge(registry);
    bridge.adb.own = Some("/nowhere".into());
    bridge.adb.asks = phone(vec![answer(port); 20]).await;
    rig.stand.show(NO_PHONE);
    rig.stand.appears(&format!("{HERE}:{port}"), LISTED);
    bridge
}

#[tokio::test]
async fn a_phone_paired_behind_the_bridge_needs_one_address_only() {
    let rig = rig();
    let bridge = bridged(&rig, rig.registry(registry::LOCAL), 41000).await;
    rig.stand.takes("123456", NO_PHONE);
    let body = json!({"code": "123456", "address": "127.0.0.1:39999"});
    let (status, added) = call(&bridge, captain(), Method::POST, "/phones/pair", body).await;
    assert_eq!(status, 200, "{added}");
    assert_eq!(added["online"], true, "{added}");
    assert_eq!(rig.stand.connected(), ["127.0.0.1:41000"]);
}

/// A look asks the phone that is away; a later one shows it.
async fn seen_online(bridge: &Bridge) -> Vec<serde_json::Value> {
    for _ in 0..200 {
        let seen = views(bridge, captain()).await;
        if seen[0]["online"] == true {
            return seen;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the phone did not come back");
}

#[tokio::test]
async fn the_list_does_not_wait_for_a_phone_that_is_off() {
    let rig = rig();
    let mut bridge = bridged(&rig, rig.registry(registry::LOCAL), 41000).await;
    let body = json!({"address": "127.0.0.1:41000"});
    let (status, added) = call(&bridge, captain(), Method::POST, "/phones/pair", body).await;
    assert_eq!(status, 200, "{added}");
    bridge.adb.asks = phone(Vec::new()).await;
    rig.stand.show(NO_PHONE);
    let since = std::time::Instant::now();
    let seen = views(&bridge, captain()).await;
    assert_eq!(seen[0]["online"], false, "{seen:?}");
    assert!(since.elapsed() < std::time::Duration::from_millis(500));
}

#[tokio::test]
async fn a_phone_comes_back_on_its_new_port_after_a_restart_and_after_the_port_changed() {
    let rig = rig();
    let first = bridged(&rig, rig.registry(registry::LOCAL), 41000).await;
    let body = json!({"address": "127.0.0.1:41000"});
    let (status, added) = call(&first, captain(), Method::POST, "/phones/pair", body).await;
    assert_eq!(status, 200, "{added}");
    let stored = rig.stored();
    assert!(stored.contains(HERE) && !stored.contains("41000"), "{stored}");
    // The ship starts again: nothing is listed, and Wi-Fi debugging has another port.
    let again = bridged(&rig, rig.cold(registry::LOCAL), 42000).await;
    rig.stand
        .appears("127.0.0.1:42000", &LISTED.replace("41000", "42000"));
    seen_online(&again).await;
    // The port changes once more while the ship runs; the old one stays listed as off line.
    let mut later = again.clone();
    later.adb.asks = phone(vec![answer(43000); 20]).await;
    let old = "127.0.0.1:42000 offline transport_id:7";
    rig.stand.show(&format!("List of devices attached\n{old}\n\n"));
    let new = "127.0.0.1:43000 device model:Net_One transport_id:8";
    rig.stand.appears(
        "127.0.0.1:43000",
        &format!("List of devices attached\n{old}\n{new}\n\n"),
    );
    seen_online(&later).await;
    assert_eq!(views(&later, captain()).await[0]["online"], true);
    // What the looks before have asked ends.
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    // While it is there nobody asks it again.
    assert_eq!(rig.stand.connected().last().unwrap(), "127.0.0.1:43000");
    let connects = rig.stand.connected().len();
    views(&later, captain()).await;
    assert_eq!(rig.stand.connected().len(), connects);
}
