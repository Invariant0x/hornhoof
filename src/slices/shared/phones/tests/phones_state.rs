//! The state of the machines as they tell it (`fleet_state`, contract v2, part 2): the whole picture each time under a
//! number that grows, good for 15 seconds; what moved is followed by the worker. Every key, name and machine is made up.
use super::super::joint::at_once;
use super::super::line;
use super::super::phones_agent::done;
use super::super::phones_rig::*;
use super::super::phones_seam::ORDERED;
use super::{Joint, joint};
use app_platform::operations::OperationError;
use serde_json::{Value, json};
use std::time::Duration;

/// A machine of the snapshot that reports the phone of the joint, or nothing.
fn machine(id: &str, state: &str, owner: Option<&str>, has_it: bool) -> Value {
    let phone = json!({"hardwareKey": key_of_first(), "model": "Usb One", "transport": "usb", "status": "device"});
    let phones = has_it.then(|| vec![phone]);
    json!({"id": id, "owner": owner, "state": state, "phones": phones})
}
impl Joint {
    fn told(&self, seq: u64, machines: &[Value]) -> Result<Value, OperationError> {
        let input = json!({"seq": seq, "machines": machines});
        at_once(&self.bridge, "fleet_state", input)
    }
    /// The snapshot gets older by this many seconds.
    fn later(&self, seconds: u64) {
        let linked = self.bridge.linked.as_ref().unwrap();
        linked.age(Duration::from_secs(seconds));
    }
}

#[tokio::test]
async fn a_snapshot_no_newer_than_the_last_is_skipped_and_one_older_than_fifteen_seconds_says_nothing()
 {
    let j = joint().await;
    // The phone is on its machine: the adb of this computer does not list it.
    j.rig.stand.show(NO_PHONE);
    let owned = || j.bridge.owned_by("mate");
    let online = [machine("m1", "online", Some("mate"), true)];
    let revoked = [machine("m1", "revoked", Some("mate"), true)];
    assert_eq!(j.told(100, &revoked), Ok(json!({})));
    assert!(owned().is_empty());
    for old in [99, 100] {
        assert_eq!(j.told(old, &online), Ok(json!({})));
        assert!(owned().is_empty(), "seq {old}: it does not come back");
    }
    j.told(101, &online).unwrap();
    assert_eq!(owned(), ["m1"]);
    assert_eq!(j.shown().await, [Some("ready".into()), None]);
    j.later(14);
    assert_eq!(owned(), ["m1"]);
    j.later(2);
    assert!(owned().is_empty());
    assert_eq!(j.shown().await, [Some("computer_offline".into()), None]);
    assert!(!done(&j.taps(1).await));
    assert_eq!(j.scene.count(ORDERED), 0);
    // A phone of this computer does not depend on the machines.
    j.rig.stand.show(TWO);
    let added = add_phone(&j.bridge, captain(), "Wifi Two", "Hall phone").await;
    assert_eq!(added.0, 201);
}

#[tokio::test]
async fn a_machine_not_in_the_snapshot_is_not_there_the_worker_follows_a_moved_phone_and_a_bad_snapshot_changes_nothing()
 {
    let j = joint().await;
    // The phone is on its machine: the adb of this computer does not list it.
    j.rig.stand.show(NO_PHONE);
    j.told(100, &[machine("m1", "online", Some("mate"), true)])
        .unwrap();
    let asleep = machine("m1", "asleep", None, false);
    for bad in [
        json!({"machines": []}),
        json!({"seq": 101}),
        json!({"seq": 101, "machines": [], "more": 1}),
        json!({"seq": 101, "machines": [asleep]}),
    ] {
        let said = at_once(&j.bridge, "fleet_state", bad.clone());
        assert!(matches!(said, Err(OperationError::Invalid(_))), "{bad}");
    }
    assert_eq!(j.bridge.owned_by("mate"), ["m1"]);
    j.told(102, &[machine("m2", "online", None, false)])
        .unwrap();
    assert!(j.bridge.owned_by("mate").is_empty());
    assert_eq!(j.shown().await, [Some("computer_offline".into()), None]);
    j.told(103, &[machine("m2", "online", None, true)]).unwrap();
    let followed = line::operate(&j.bridge, "fleet_moved", json!({})).await;
    assert_eq!(followed, Ok(json!({})));
    let phone = j.lending.registry.get(&j.phone).unwrap();
    assert_eq!(phone.machine.as_deref(), Some("m2"));
    // After a restart a machine says nothing of its phones (null) until its first Poll: the record stays as it is,
    // and the same phone is there again when the list is, without being added again.
    j.told(104, &[machine("m2", "online", None, false)])
        .unwrap();
    let followed = line::operate(&j.bridge, "fleet_moved", json!({})).await;
    assert_eq!(followed, Ok(json!({})));
    let kept = j.lending.registry.list().unwrap();
    let kept: Vec<_> = kept.iter().map(|p| (&p.id, p.machine.as_deref())).collect();
    assert_eq!(kept, [(&j.phone, Some("m2"))]);
    let away = [Some("not_connected".into()), Some("not_listed".into())];
    assert_eq!(j.shown().await, away);
    j.told(105, &[machine("m2", "online", None, true)]).unwrap();
    assert_eq!(j.shown().await, [Some("ready".into()), None]);
}
