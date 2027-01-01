use super::super::super::fake_core::{Stand, alone, signins};
use serde_json::{Value, json};

fn put() -> Value {
    json!({"action":"put","id":"pb1","name":"Team","kind":"claude","package":{"secret":"PACKAGE-SECRET"}})
}

fn take(last: bool) -> Value {
    json!({"action":"take","id":"pb1","last":last})
}

#[tokio::test]
async fn a_sign_in_that_arrives_takes_its_place_and_is_handed_out_again() {
    if !alone() {
        return;
    }
    let stand = Stand::default();
    let signins = signins(&stand);
    for _ in 0..2 {
        signins.change(&put(), true).await.unwrap();
    }
    let listed = signins.list().await.unwrap();
    let rows = listed["profiles"].as_array().unwrap();
    assert_eq!(rows.iter().filter(|p| p["id"] == "pb1").count(), 1);
    assert!(!listed.to_string().contains("PACKAGE-SECRET"));
    assert_eq!(stand.bodies("profiles.import")[0]["package"]["secret"], "PACKAGE-SECRET");

    // Nobody stays: a turn under way, a question to the person too, is finished first, then the terminals go.
    stand.set().agents = vec![("mira", "pb1".to_owned())];
    for turn in ["busy", "blocked"] {
        stand.set().frame = turn;
        let waits = signins.change(&take(true), true).await.unwrap_err();
        assert_eq!(waits.code, Some("busy"), "{turn}");
    }
    assert!(stand.bodies("profiles.export").is_empty());

    stand.set().frame = "ready";
    let given = signins.change(&take(true), true).await.unwrap();
    assert_eq!(given["package"]["secret"], "PACKAGE-SECRET");
    assert_eq!(given["kind"], "claude");
    assert_eq!(stand.bodies("terminal.stop").len(), 1);

    stand.set().refuse = Some(("profiles.export", "login_stays"));
    let stays = signins.change(&take(false), true).await.unwrap_err();
    assert_eq!(stays.code, Some("sign-in-stays"));
    assert_eq!(stand.bodies("terminal.stop").len(), 1);
}

#[tokio::test]
async fn a_sign_in_the_core_does_not_take_leaves_no_profile() {
    if !alone() {
        return;
    }
    let stand = Stand::default();
    let signins = signins(&stand);
    stand.set().refuse = Some(("profiles.import", "authentication_failed"));
    signins.change(&put(), true).await.unwrap_err();
    assert_eq!(stand.bodies("profiles.remove").len(), 1);
    assert!(!signins.list().await.unwrap().to_string().contains("pb1"));
}
