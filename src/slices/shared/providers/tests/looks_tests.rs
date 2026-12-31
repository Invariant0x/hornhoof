use super::super::fake_core::{Stand, alone};
use super::*;

fn available(percent: u64) -> Value {
    let reset = app_core::clock::now_secs() + 9000;
    json!({"status":"available","windows":[{"used_percent":percent,"minutes":300,"reset_at":reset}]})
}

fn age(looks: &Looks, id: &str, by: u64) {
    looks.kept(|all| {
        all.get_mut(&key(Of::Limits, id)).unwrap().at -= by;
        ((), true)
    });
}

/// Waits for the asking behind.
async fn settled(looks: &Looks, id: &str) {
    let flight = looks.flight(Of::Limits, id);
    while !looks.read(Of::Limits, id).is_some_and(|look| look.fresh()) {
        drop(flight.lock().await);
        tokio::task::yield_now().await;
    }
}

#[tokio::test]
async fn a_subscription_is_asked_once_an_hour_and_its_last_figures_are_answered_after_a_restart() {
    if !alone() {
        return;
    }
    let stand = Stand::default();
    stand.set().limits = available(10);
    let looks = Looks::new(stand.core());
    assert_eq!(looks.limits("pa1").await["windows"][0]["percent"], 10);
    assert_eq!(looks.limits("pa1").await["windows"][0]["percent"], 10);
    // A restart reads the file.
    let looks = Looks::new(stand.core());
    assert_eq!(looks.limits("pa1").await["windows"][0]["percent"], 10);
    assert_eq!(stand.bodies("subscription.limits").len(), 1);

    age(&looks, "pa1", AGE);
    stand.set().limits = available(20);
    let old = looks.limits("pa1").await;
    assert_eq!((&old["status"], &old["windows"][0]["percent"]), (&json!("refreshing"), &json!(10)));
    settled(&looks, "pa1").await;
    assert_eq!(looks.limits("pa1").await["windows"][0]["percent"], 20);

    // A failed asking keeps the figures and counts as an asking, for a short time.
    age(&looks, "pa1", AGE);
    stand.set().limits = json!({"status":"unavailable","windows":[]});
    looks.limits("pa1").await;
    settled(&looks, "pa1").await;
    let kept = looks.limits("pa1").await;
    assert_eq!((&kept["status"], &kept["windows"][0]["percent"]), (&json!("kept"), &json!(20)));
    assert_eq!(stand.bodies("subscription.limits").len(), 3);
    age(&looks, "pa1", FAILED_AGE);
    stand.set().limits = available(30);
    looks.limits("pa1").await;
    settled(&looks, "pa1").await;
    assert_eq!(looks.limits("pa1").await["windows"][0]["percent"], 30);
}

#[tokio::test]
async fn an_ended_sign_in_shows_nothing_of_its_old_figures() {
    if !alone() {
        return;
    }
    let stand = Stand::default();
    stand.set().limits = available(10);
    let looks = Looks::new(stand.core());
    looks.limits("pa1").await;
    age(&looks, "pa1", AGE);
    stand.set().limits = json!({"status":"disconnected","windows":[]});
    looks.limits("pa1").await;
    let flight = looks.flight(Of::Limits, "pa1");
    while looks.read(Of::Limits, "pa1").is_some() {
        drop(flight.lock().await);
        tokio::task::yield_now().await;
    }
    assert_eq!(looks.limits("pa1").await["status"], "signed_out");
    assert!(looks.last_limits("pa1").is_null());
}

#[tokio::test]
async fn models_come_from_the_core_and_none_known_is_said_so() {
    if !alone() {
        return;
    }
    let stand = Stand::default();
    let looks = Looks::new(stand.core());
    stand.set().models = json!({"status":"unknown","models":[]});
    assert_eq!(looks.models("pa1").await, json!({"models":[],"available":false}));
    stand.set().models = json!({"status":"available","models":[{"id":"m","name":"M","efforts":["low"]}]});
    assert_eq!(looks.models("pa2").await["models"][0]["id"], "m");
}
