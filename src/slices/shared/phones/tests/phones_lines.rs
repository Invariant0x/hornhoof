//! What the tool `phone` says to an agent. Every name and serial here is made up.
use super::lines;
use super::phones_found::{found_first, found_second_here};
use super::phones_rig::*;
use super::*;
use std::sync::{Arc, Mutex};

/// One lent phone of this computer.
fn one_phone() -> (Rig, Bridge) {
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
    let bridge = rig.bridge_on(&lending);
    (rig, bridge)
}

/// What `agent` is told, and what was laid at its computer; its computer holds an apk at every path.
async fn told(bridge: &Bridge, agent: &str, mut ask: Value) -> (Value, Vec<u8>) {
    ask["agent"] = agent.into();
    let laid = Arc::new(Mutex::new(Vec::new()));
    let kept = laid.clone();
    let said = lines::tool(
        bridge,
        ask,
        move |_, name, bytes| {
            kept.lock().unwrap().extend_from_slice(bytes);
            Ok(format!("/work/{name}"))
        },
        |_, _| Ok(("app.apk".to_owned(), b"PK apk".to_vec())),
        // "member" acts on a member's word, every other agent on the captain's.
        |agent| agent != "member",
    )
    .await;
    let laid = laid.lock().unwrap().clone();
    (said, laid)
}
fn tap() -> Value {
    json!({ "do": "shell", "phone": "Kitchen", "command": "input tap 1 2" })
}
fn of_phone(verb: &str) -> Value {
    json!({ "do": verb, "phone": "Kitchen" })
}

#[tokio::test]
async fn an_agent_takes_the_phone_runs_commands_and_gets_the_screen_as_a_file() {
    let (rig, bridge) = one_phone();
    let (list, _) = told(&bridge, "a1", json!({ "do": "list" })).await;
    assert!(list["done"].as_str().unwrap().contains("Kitchen"), "{list}");
    assert_eq!(
        told(&bridge, "a1", of_phone("take")).await.0["done"],
        "Done."
    );
    told(&bridge, "a1", tap()).await;
    assert_eq!(rig.stand.inputs(), ["input tap 1 2"]);
    let (said, png) = told(&bridge, "a1", of_phone("screen")).await;
    assert_eq!(said["done"], "/work/screen.png");
    assert!(png.starts_with(b"\x89PNG"));
}

#[tokio::test]
async fn the_agent_holds_the_phone_until_it_releases_it_and_another_is_refused() {
    let (rig, bridge) = one_phone();
    told(&bridge, "a1", tap()).await;
    for ask in [tap(), of_phone("take")] {
        let (said, _) = told(&bridge, "a2", ask).await;
        assert_eq!(said["refused"], "busy, a1 has it");
    }
    let apk = json!({ "do": "install", "phone": "Kitchen", "file": "/work/app.apk" });
    assert_eq!(
        told(&bridge, "a2", apk).await.0["refused"],
        "busy, a1 has it"
    );
    assert_eq!(rig.stand.inputs().len(), 1, "nothing went for the second");
    told(&bridge, "a1", of_phone("release")).await;
    assert!(told(&bridge, "a2", tap()).await.0["done"].is_string());
}

#[tokio::test]
async fn a_pause_lets_no_apk_through() {
    let (rig, bridge) = one_phone();
    bridge.pause.set(true);
    let before = rig.stand.reached();
    let apk = json!({ "do": "install", "phone": "Kitchen", "file": "/work/app.apk" });
    assert!(told(&bridge, "a1", apk).await.0["refused"].is_string());
    assert_eq!(rig.stand.reached(), before);
}

#[tokio::test]
async fn the_first_command_after_a_restart_finds_the_phone() {
    let (rig, mut bridge) = one_phone();
    // Nothing is known of how adb names the phone.
    bridge.lending.registry.names = Default::default();
    bridge.registry = bridge.lending.registry.clone();
    assert!(told(&bridge, "a1", tap()).await.0["done"].is_string());
    assert_eq!(rig.stand.inputs(), ["input tap 1 2"]);
}

#[tokio::test]
async fn a_phone_that_was_away_at_the_last_look_is_taken_when_it_is_back() {
    let (rig, bridge) = one_phone();
    views(&bridge, captain()).await;
    rig.stand.show(NO_PHONE);
    views(&bridge, captain()).await;
    rig.stand.show(TWO);
    let (said, _) = told(&bridge, "a1", of_phone("take")).await;
    assert_eq!(said["done"], "Done.");
}

#[tokio::test]
async fn an_agent_is_told_why_a_phone_is_not_there() {
    let (rig, bridge) = one_phone();
    for (list, down, problem) in [
        (TWO, true, presence::Problem::AdbDown),
        (NO_PHONE, false, presence::Problem::NotListed),
    ] {
        rig.stand.show(list);
        rig.stand.server_down(down);
        let (said, _) = told(&bridge, "a1", of_phone("take")).await;
        assert_eq!(said["refused"], problem.message());
    }
}

/// The same stand-in, with something done while the screen is pictured.
fn pictured(bridge: &mut Bridge, then: impl Fn() + Send + Sync + 'static) {
    let stand = bridge.adb.mock.take().unwrap();
    bridge.adb.mock = Some(Arc::new(move |args: &[&str], stdin: &[u8]| {
        let said = stand(args, stdin)?;
        if args.contains(&"screencap") {
            then();
        }
        Ok(said)
    }));
}

#[tokio::test]
async fn a_release_in_between_is_not_said_to_be_the_persons_stop() {
    let (_rig, mut bridge) = one_phone();
    told(&bridge, "a1", of_phone("take")).await;
    let lending = bridge.lending.clone();
    let phone = lending.registry.list().unwrap()[0].id.clone();
    pictured(&mut bridge, move || lending.release(&phone, "a1"));
    let (said, _) = told(&bridge, "a1", of_phone("screen")).await;
    assert_eq!(
        said["refused"],
        "The phone is not yours any more. Take it again."
    );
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

async fn names(bridge: &Bridge) -> Vec<String> {
    let seen = views(bridge, captain()).await;
    let name = |v: &Value| v["name"].as_str().unwrap().to_owned();
    seen.iter().map(name).collect()
}

#[tokio::test]
async fn an_agent_renames_a_phone_by_the_rules_of_adding_one() {
    let (rig, bridge) = one_phone();
    rig.lending(registry::LOCAL)
        .registry
        .register(
            &principal("captain", true),
            found_second_here("USBPHONE02"),
            "Desk",
        )
        .unwrap();
    let rename = |phone: &str, name: &str| json!({"do": "rename", "phone": phone, "name": name});
    let (said, _) = told(&bridge, "a1", rename("Kitchen", "  Hall ")).await;
    assert_eq!(said["done"], "Its name is Hall now.", "{said}");
    assert_eq!(names(&bridge).await, ["Hall", "Desk"]);
    let (said, _) = told(&bridge, "a1", rename("Hall", "Hall")).await;
    assert_eq!(
        said["done"], "Its name is Hall now.",
        "its own name is free"
    );
    let (said, _) = told(&bridge, "a1", rename("Desk", "Hall")).await;
    assert_eq!(said["done"], "Its name is Hall \u{b7} 2 now.", "{said}");
    for bad in [rename("Hall", "  "), rename("Hall", &"x".repeat(101))] {
        assert!(told(&bridge, "a1", bad).await.0["refused"].is_string());
    }
    assert_eq!(names(&bridge).await, ["Hall", "Hall \u{b7} 2"]);
}

#[tokio::test]
async fn an_agent_removes_a_phone_that_no_other_agent_has() {
    let (_rig, bridge) = one_phone();
    told(&bridge, "a1", of_phone("take")).await;
    let (said, _) = told(&bridge, "a2", of_phone("remove")).await;
    assert_eq!(said["refused"], "busy, a1 has it");
    assert_eq!(names(&bridge).await, ["Kitchen"]);
    let (said, _) = told(&bridge, "a1", of_phone("remove")).await;
    assert_eq!(said["done"], "Done.", "{said}");
    assert!(names(&bridge).await.is_empty());
    assert!(told(&bridge, "a1", of_phone("remove")).await.0["refused"].is_string());
}

#[tokio::test]
async fn an_agent_stops_and_resumes_a_phone_as_the_page_does() {
    let (rig, bridge) = one_phone();
    told(&bridge, "a1", of_phone("take")).await;
    assert_eq!(
        told(&bridge, "a2", of_phone("stop")).await.0["done"],
        "Done."
    );
    let (said, _) = told(&bridge, "a1", tap()).await;
    assert_eq!(
        said["refused"],
        "The person of the phone stopped lending it."
    );
    assert_eq!(
        told(&bridge, "a2", of_phone("resume")).await.0["done"],
        "Done."
    );
    assert!(told(&bridge, "a2", tap()).await.0["done"].is_string());
    assert_eq!(rig.stand.inputs().len(), 1);
}

#[tokio::test]
async fn on_a_members_word_a_phone_is_neither_renamed_nor_removed() {
    let (_rig, bridge) = one_phone();
    let rename = json!({"do": "rename", "phone": "Kitchen", "name": "Hall"});
    for ask in [rename, of_phone("remove")] {
        let (said, _) = told(&bridge, "member", ask).await;
        assert_eq!(said["refused"], app_platform::tools::NOT_A_MEMBERS);
    }
    assert_eq!(names(&bridge).await, ["Kitchen"]);
    assert_eq!(
        told(&bridge, "member", of_phone("stop")).await.0["done"],
        "Done."
    );
}
