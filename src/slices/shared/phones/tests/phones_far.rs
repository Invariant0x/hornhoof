//! The screen of a phone of another machine (F69): the machine that takes the order answers with the picture, and the
//! line is given it. The machines are the scene of phones_seam.rs; the picture is made up.
use super::super::phones_agent::{Outcome, done};
use super::super::phones_found::screen_png;
use super::super::phones_seam::ORDERED;
use super::joint;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

/// What becomes of a capture: done, with the picture in base64.
fn pictured(mime: &str, picture: &[u8]) -> Value {
    let frame = json!({"mime": mime, "base64": STANDARD.encode(picture)});
    json!({"status": "done", "frame": frame})
}

#[tokio::test]
async fn the_screen_of_a_phone_of_another_machine_is_ordered_and_given_to_the_line() {
    let j = joint().await;
    j.scene.orders_say(pictured("image/png", &screen_png()));
    let shot = j.asks(1, "screen", json!({})).await;
    assert_eq!(shot, Outcome::Png(screen_png()));
    let calls = j.scene.calls();
    let orders = calls.iter().filter(|c| c.op == ORDERED);
    let sent: Vec<_> = orders.map(|c| c.input["order"].clone()).collect();
    assert_eq!(sent, [json!({"capture": {}})]);
    assert_eq!(j.rig.stand.pictures(), 0, "no picture of this computer");
}

#[tokio::test]
async fn an_answer_to_a_capture_without_a_png_of_at_most_eight_mib_gives_no_picture() {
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
        let outcome = j.asks(n, "screen", json!({})).await;
        assert!(
            !done(&outcome) && !matches!(outcome, Outcome::Png(_)),
            "answer {n}"
        );
    }
}
