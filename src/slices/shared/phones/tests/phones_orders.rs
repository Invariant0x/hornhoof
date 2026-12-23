//! The orders to a phone of another machine (contract v2, part 3): the machine takes them (`take_order`, which never
//! waits) and says what became of each (`finish_order`). Here the test is the machine. Every name here is made up.
use super::super::agent;
use super::super::driver::DEADLINE;
use super::super::fleet::Standing;
use super::super::joint::at_once;
use super::super::phones_agent::{code, done};
use super::super::phones_fleet::usb;
use super::super::phones_rig::*;
use super::super::phones_seam::ORDERED;
use super::super::work::Turn;
use super::super::*;
use super::{Joint, joint};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

impl Joint {
    fn take(&self) -> Value {
        let input = json!({"machine": "m1"});
        let said = at_once(&self.bridge, "take_order", input);
        said.expect("take_order is answered")
    }
    /// The machine says `word` of the order it took.
    fn finish(&self, order: &Value, mut word: Value) {
        word["order"] = order["order"].clone();
        assert_eq!(at_once(&self.bridge, "finish_order", word), Ok(json!({})));
    }
    /// Waits until an order is put up and not yet taken.
    async fn up(&self) {
        for _ in 0..400 {
            if self.bridge.linked.as_ref().unwrap().waiting() > 0 {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("no order was put up");
    }
}
fn within(millis: u64) -> Instant {
    Instant::now() + Duration::from_millis(millis)
}

#[tokio::test]
async fn an_order_is_given_once_out_of_time_before_that_it_is_timeout_after_it_outcome_unknown_and_a_late_word_is_nothing()
 {
    let j = joint().await;
    j.scene.hold();
    let outcome = DEADLINE.scope(within(200), j.taps(1)).await;
    assert_eq!(code(&outcome), Some("timeout"), "nobody took it");
    assert_eq!(j.take(), Value::Null, "it is not there to take any more");
    let (outcome, order) = tokio::join!(DEADLINE.scope(within(1000), j.taps(2)), async {
        j.up().await;
        let order = j.take();
        assert_eq!(j.take(), Value::Null, "given once");
        order
    });
    assert_eq!(code(&outcome), Some("outcome_unknown"), "taken, no word");
    j.finish(&order, json!({"status": "done"}));
    let (outcome, order) = tokio::join!(j.taps(3), async {
        j.up().await;
        let order = j.take();
        j.finish(&order, json!({"status": "done"}));
        j.finish(&order, json!({"status": "done"}));
        order
    });
    assert!(done(&outcome));
    assert_eq!(order["hardwareKey"], key_of_first());
    assert_eq!(
        (&order["verb"], &order["args"]),
        (&json!("tap"), &json!({"x": 10, "y": 20}))
    );
    let left = order["limitMs"].as_u64().unwrap_or(0);
    assert!((1..=15_000).contains(&left), "{order}");
}

#[tokio::test]
async fn each_word_of_a_refusal_is_its_own_for_the_agent_and_a_captured_frame_goes_to_the_next_turn()
 {
    let j = joint().await;
    j.scene.hold();
    let words = [
        ("timeout", "timeout"),
        ("timeout_delivered", "outcome_unknown"),
        ("not_connected", "phone_not_connected"),
        ("invalid", "invalid_action"),
        ("not_supported", "invalid_action"),
        ("something_new", "outcome_unknown"),
    ];
    for (n, (said, told)) in (1..).zip(words) {
        let (outcome, ()) = tokio::join!(j.taps(n), async {
            j.up().await;
            let status = json!({"refused": {"code": said}});
            j.finish(&j.take(), json!({ "status": status }));
        });
        assert_eq!(code(&outcome), Some(told), "{said}");
    }
    let (outcome, ()) = tokio::join!(j.asks(7, "capture", json!({})), async {
        j.up().await;
        let order = j.take();
        assert_eq!(order["verb"], "capture");
        let frame = json!({"mime": "image/png", "base64": STANDARD.encode(screen_png())});
        j.finish(&order, json!({"status": "done", "frame": frame}));
    });
    assert!(done(&outcome));
    assert_eq!(j.next_turn_takes(7).await, Some(screen_png()));
}

#[tokio::test]
async fn an_order_is_not_given_when_the_turn_closed_the_server_paused_the_machine_went_or_the_phone_was_stopped()
 {
    let j = joint().await;
    j.scene.hold();
    let stop = format!("/phones/{}/stop", j.phone);
    for (n, what) in (1..).zip(["turn", "pause", "machine", "stop"]) {
        let asked = DEADLINE.scope(within(2000), j.taps(n));
        let (outcome, ()) = tokio::join!(asked, async {
            j.up().await;
            match what {
                "turn" => j.rig.facts.end("a1", "turn-a1", Turn::Over),
                "pause" => j.bridge.pause.set(true),
                "machine" => j.scene.machine("m1", "offline", Some("mate")),
                _ => {
                    let said = call(&j.bridge, captain(), Method::POST, &stop, json!({}));
                    assert_eq!(said.await.0, 200);
                }
            }
            assert_eq!(j.take(), Value::Null, "{what}");
        });
        let refused = code(&outcome);
        assert!(
            refused.is_some_and(|c| c != "timeout"),
            "{what}: {refused:?}"
        );
        j.bridge.pause.set(false);
        j.scene.machine("m1", "online", Some("mate"));
    }
}

#[tokio::test]
async fn an_order_is_not_given_for_a_phone_its_machine_does_not_report_ready() {
    let j = joint().await;
    let reports = |standing| {
        let mut phone = usb(key_of_first());
        phone.standing = standing;
        j.scene.reports("m1", Some(vec![phone]));
    };
    let refused = |outcome: &Option<agent::Outcome>| {
        let refused = code(outcome);
        assert!(refused.is_some_and(|c| c != "timeout"), "{refused:?}");
    };
    // Not ready already when asked: the scene would take an order at once, and there is none.
    for (n, standing) in [(1, Standing::Unauthorized), (2, Standing::Offline)] {
        reports(standing);
        refused(&j.taps(n).await);
    }
    assert_eq!(j.scene.count(ORDERED), 0);
    // Ready when asked, not ready any more when the machine comes for the order.
    j.scene.hold();
    for (n, standing) in [(3, Standing::Unauthorized), (4, Standing::Offline)] {
        reports(Standing::Device);
        let asked = DEADLINE.scope(within(2000), j.taps(n));
        let (outcome, ()) = tokio::join!(asked, async {
            j.up().await;
            reports(standing);
            assert_eq!(j.take(), Value::Null, "{standing:?}");
        });
        refused(&outcome);
    }
}
