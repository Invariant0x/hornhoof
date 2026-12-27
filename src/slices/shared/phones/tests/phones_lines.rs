//! The line of an agent to the phones: what `curl` of the line reaches. Every name and serial here is made up.
use super::lines::Lines;
use super::phones_found::{found_first, found_second_here};
use super::phones_rig::*;
use super::tests::request;
use super::*;
use axum::body::to_bytes;
use tower::ServiceExt;

/// One lent phone of this computer, two open lines of `a1` and one of `a2`.
fn lines_of() -> (Rig, Bridge, [String; 3]) {
    let rig = rig();
    let lending = rig.lending(registry::LOCAL);
    lending
        .registry
        .register(
            &principal("captain", true),
            found_first("USBPHONE01"),
            "Kitchen",
        )
        .unwrap();
    let mut bridge = rig.bridge_on(&lending);
    bridge.lines = Lines::default();
    let tokens = ["a1", "a1", "a2"].map(|agent| {
        let line = lines::line(&bridge, agent).unwrap();
        line["token"].as_str().unwrap().to_owned()
    });
    (rig, bridge, tokens)
}

async fn post(bridge: &Bridge, line: &str, body: Value) -> (u16, Vec<u8>) {
    let mut request = request(Method::POST, "/", body);
    let bearer = format!("Bearer {line}").parse().unwrap();
    request.headers_mut().insert("authorization", bearer);
    let answer = lines::app(bridge.clone()).oneshot(request).await.unwrap();
    let status = answer.status().as_u16();
    let bytes = to_bytes(answer.into_body(), 1 << 20).await.unwrap();
    (status, bytes.to_vec())
}
fn tap() -> Value {
    json!({ "do": "shell", "phone": "Kitchen", "command": "input tap 1 2" })
}
fn of_phone(verb: &str) -> Value {
    json!({ "do": verb, "phone": "Kitchen" })
}
fn words(answer: &[u8]) -> String {
    let body: Value = serde_json::from_slice(answer).unwrap();
    body["error"].as_str().unwrap_or_default().to_owned()
}

#[tokio::test]
async fn a_line_takes_the_phone_runs_commands_and_sees_the_screen() {
    let (rig, bridge, [chat, _, _]) = lines_of();
    assert_eq!(post(&bridge, &chat, of_phone("take")).await.0, 200);
    assert_eq!(post(&bridge, &chat, tap()).await.0, 200);
    assert_eq!(rig.stand.inputs(), ["input tap 1 2"]);
    let (status, png) = post(&bridge, &chat, of_phone("screen")).await;
    assert_eq!(status, 200);
    assert!(png.starts_with(b"\x89PNG"));
}

#[tokio::test]
async fn the_agent_holds_the_phone_in_all_its_lines_until_it_releases_it() {
    let (rig, bridge, [chat, task, two]) = lines_of();
    assert_eq!(post(&bridge, &chat, tap()).await.0, 200);
    assert_eq!(post(&bridge, &task, tap()).await.0, 200, "the same agent");
    lines::told(&bridge, "line_end", json!({ "token": chat })).unwrap();
    assert_eq!(post(&bridge, &chat, tap()).await.0, 401, "the line is over");
    let (status, answer) = post(&bridge, &two, tap()).await;
    assert_eq!((status, words(&answer).as_str()), (409, "busy, a1 has it"));
    assert_eq!(rig.stand.inputs().len(), 2, "nothing went for the second");
    assert_eq!(post(&bridge, &task, of_phone("release")).await.0, 200);
    assert_eq!(post(&bridge, &two, tap()).await.0, 200);
}

#[tokio::test]
async fn the_first_command_after_a_restart_finds_the_phone() {
    let (rig, mut bridge, [chat, _, _]) = lines_of();
    // Nothing is known of how adb names the phone.
    bridge.lending.registry.names = Default::default();
    bridge.registry = bridge.lending.registry.clone();
    let (status, answer) = post(&bridge, &chat, tap()).await;
    assert_eq!((status, words(&answer).as_str()), (200, ""));
    assert_eq!(rig.stand.inputs(), ["input tap 1 2"]);
}

#[tokio::test]
async fn a_phone_that_was_away_at_the_last_look_is_taken_when_it_is_back() {
    let (rig, bridge, [chat, _, _]) = lines_of();
    views(&bridge, captain()).await;
    rig.stand.show(NO_PHONE);
    views(&bridge, captain()).await;
    rig.stand.show(TWO);
    let (status, answer) = post(&bridge, &chat, of_phone("take")).await;
    assert_eq!((status, words(&answer).as_str()), (200, ""));
}

/// The same stand-in, with something done while the screen is pictured.
fn pictured(bridge: &mut Bridge, then: impl Fn(&mut Vec<u8>) + Send + Sync + 'static) {
    let stand = bridge.adb.mock.take().unwrap();
    bridge.adb.mock = Some(std::sync::Arc::new(move |args: &[&str], stdin: &[u8]| {
        let mut said = stand(args, stdin)?;
        if args.contains(&"screencap") {
            then(&mut said);
        }
        Ok(said)
    }));
}
/// A picture that does not fit one piece.
fn large(png: &mut Vec<u8>) {
    let end = png.len() - 12;
    png.splice(end..end, vec![0; lines::PIECE]);
}
/// What a joined computer is answered for a line of it: the size of the picture it is taking.
async fn size_of(bridge: &Bridge, agent: &str, line: &str, from: usize) -> u64 {
    size_on(bridge, "Kitchen", agent, line, from).await
}
async fn size_on(bridge: &Bridge, phone: &str, agent: &str, line: &str, from: usize) -> u64 {
    let ask = json!({ "do": "screen", "phone": phone, "from": from });
    let input = json!({ "agent": agent, "line": line, "ask": ask });
    let said = lines::of_machine(bridge, input).await.unwrap();
    said["body"]["size"].as_u64().unwrap()
}

#[tokio::test]
async fn another_line_of_the_agent_leaves_the_picture_taken_in_pieces() {
    let (_rig, mut bridge, _) = lines_of();
    pictured(&mut bridge, large);
    let whole = size_of(&bridge, "a1", "one", 0).await;
    assert!(whole > lines::PIECE as u64);
    size_of(&bridge, "a1", "two", 0).await;
    assert_eq!(size_of(&bridge, "a1", "one", lines::PIECE).await, whole);
}

#[tokio::test]
async fn a_line_takes_the_pictures_of_two_phones_at_once() {
    let (rig, mut bridge, _) = lines_of();
    let lending = rig.lending(registry::LOCAL);
    let captain = principal("captain", true);
    let dining = found_second_here("192.0.2.7:5555");
    lending
        .registry
        .register(&captain, dining, "Dining")
        .unwrap();
    pictured(&mut bridge, large);
    let kitchen = size_of(&bridge, "a1", "one", 0).await;
    pictured(&mut bridge, large);
    let dining = size_on(&bridge, "Dining", "a1", "one", 0).await;
    assert_ne!(kitchen, dining);
    assert_eq!(size_of(&bridge, "a1", "one", lines::PIECE).await, kitchen);
}

#[tokio::test]
async fn a_picture_never_taken_to_the_end_is_not_kept_for_ever() {
    let (_rig, mut bridge, [chat, _, _]) = lines_of();
    pictured(&mut bridge, large);
    size_of(&bridge, "a1", "one", 0).await;
    assert_eq!(post(&bridge, &chat, of_phone("release")).await.0, 200);
    tokio::time::pause();
    tokio::time::advance(std::time::Duration::from_secs(600)).await;
    tokio::time::resume();
    size_of(&bridge, "a2", "other", 0).await;
    assert_eq!(size_of(&bridge, "a1", "one", lines::PIECE).await, 0);
}

#[tokio::test]
async fn a_release_by_another_line_is_not_said_to_be_the_persons_stop() {
    let (_rig, mut bridge, [chat, _, _]) = lines_of();
    assert_eq!(post(&bridge, &chat, of_phone("take")).await.0, 200);
    let lending = bridge.lending.clone();
    let phone = lending.registry.list().unwrap()[0].id.clone();
    pictured(&mut bridge, move |_| lending.release(&phone, "a1"));
    let (status, answer) = post(&bridge, &chat, of_phone("screen")).await;
    let lost = "The phone is not yours any more. Take it again.";
    assert_eq!((status, words(&answer).as_str()), (409, lost));
}

#[test]
fn a_command_whose_answer_the_ship_did_not_give_is_not_said_undone() {
    let unsaid = |verb: &str, status: u16| {
        let said = json!({ "error": "The ship does not answer" });
        lines::unsaid(&of_phone(verb), status, &said)
    };
    for verb in ["shell", "type"] {
        let no = unsaid(verb, 503);
        assert_eq!(no.code, "outcome_unknown");
        assert!(no.words.ends_with("look before you repeat it."));
        // The ship's own refusal is an answer: nothing was done.
        assert_eq!(unsaid(verb, 409).words, "The ship does not answer");
    }
    assert_eq!(unsaid("screen", 503).words, "The ship does not answer");
}

#[tokio::test]
async fn take_refuses_when_machine_turns_offline_during_link_check() {
    struct Flip(std::sync::atomic::AtomicUsize);
    impl lending::Work for Flip {
        fn machine(&self, _: &str) -> lending::Machine {
            match self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst) {
                0 => lending::Machine::Online,
                _ => lending::Machine::Offline,
            }
        }
    }
    let rig = rig();
    let work = std::sync::Arc::new(Flip(std::sync::atomic::AtomicUsize::new(0)));
    let lending = rig.lending_over(registry::LOCAL, work);
    let remote = registry::Found {
        machine: Some("m1".to_owned()),
        serial: String::new(),
        hardware_key: "a".repeat(64),
    };
    let phone = lending
        .registry
        .register(&principal("captain", true), remote, "Remote")
        .unwrap();
    let _bridge = rig.bridge_on(&lending);
    assert_eq!(
        lending.take("a1", &phone.id).err(),
        Some(Error::Unavailable)
    );
    assert_eq!(lending.holder(&phone.id), None);
}

#[tokio::test]
async fn oversized_post_root_is_rejected_with_payload_too_large() {
    let (_rig, bridge, [chat, _, _]) = lines_of();
    let oversized = vec![b'x'; 2 * 1024 * 1024 + 1];
    let req = Request::builder()
        .method(Method::POST)
        .uri("/")
        .header("authorization", format!("Bearer {chat}"))
        .header("content-type", "application/json")
        .body(axum::body::Body::from(oversized))
        .unwrap();
    let answer = lines::app(bridge).oneshot(req).await.unwrap();
    assert_eq!(answer.status(), StatusCode::PAYLOAD_TOO_LARGE);
}
