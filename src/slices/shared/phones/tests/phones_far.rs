//! A capture of a phone of another machine (F69): the machine that takes it answers with the picture, which is kept for the next
//! turn of the agent as one of this computer is. The machines are the scene of phones_seam.rs; the picture is made up.
use super::super::agent::{self, Who};
use super::super::phones_agent::{crew_with, done};
use super::super::phones_found::screen_png;
use super::super::phones_seam::ORDERED;
use super::{Joint, joint};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

/// What becomes of a capture: done, with the picture in base64.
fn pictured(mime: &str, picture: &[u8]) -> Value {
    let frame = json!({"mime": mime, "base64": STANDARD.encode(picture)});
    json!({"status": "done", "frame": frame})
}
impl Joint {
    /// The picture given to the next turn of the agent `a<n>` on the same task.
    pub(super) async fn next_turn_takes(&self, n: u32) -> Option<Vec<u8>> {
        let agent = format!("a{n}");
        let token = format!("turn-{agent}-next");
        self.rig.facts.run(&agent, &token, Some("task-1"));
        let crew = crew_with(&[(agent.as_str(), "agent", "")]);
        let task = "task-1".into();
        let who = Who { agent, task, token };
        agent::take(&self.bridge, Some(&crew), &who).await
    }
}

#[tokio::test]
async fn a_capture_of_a_phone_of_another_machine_is_ordered_and_its_picture_goes_to_the_next_turn()
{
    let j = joint().await;
    j.scene.orders_say(pictured("image/png", &screen_png()));
    assert!(done(&j.asks(1, "capture", json!({})).await));
    let calls = j.scene.calls();
    let orders = calls.iter().filter(|c| c.op == ORDERED);
    let sent: Vec<_> = orders.map(|c| c.input["order"].clone()).collect();
    assert_eq!(sent, [json!({"capture": {}})]);
    assert_eq!(j.next_turn_takes(1).await, Some(screen_png()));
    assert_eq!(j.next_turn_takes(1).await, None, "once");
    assert_eq!(j.rig.stand.pictures(), 0, "no picture of this computer");
}

#[tokio::test]
async fn an_answer_to_a_capture_without_a_png_of_at_most_eight_mib_keeps_no_picture() {
    let j = joint().await;
    let mut huge = screen_png();
    let end = huge.len() - 12;
    huge.splice(end..end, vec![0; 8 * 1024 * 1024]);
    let answers = [
        json!({"status": "done"}),
        pictured("image/jpeg", &screen_png()),
        pictured("image/png", b"not a picture"),
        pictured("image/png", &huge),
    ];
    for (n, answer) in (1..).zip(answers) {
        j.scene.orders_say(answer);
        let outcome = j.asks(n, "capture", json!({})).await;
        assert!(!done(&outcome), "answer {n}");
        assert_eq!(j.next_turn_takes(n).await, None, "answer {n}");
    }
}
