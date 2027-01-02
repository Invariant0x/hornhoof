//! S3–S4: a person links a Slack account with a one-time code and confirms it in the app; the link is
//! taken back at once, by the owner or by the person.

use super::stand::*;
use app_core::relay::Gate;
use serde_json::{Value, json};

// ---------- S3: linking ----------

#[tokio::test]
async fn a_code_works_once_for_ten_minutes_and_never_by_name_or_mail() {
    let stand = Stand::new();
    stand.connect_app();
    stand.people.add("anna", true, false);
    let secret = code_for(&stand, "anna").await;
    assert!(secret.len() >= 20);
    assert!(
        !stand.memory.saved_text().contains(&secret),
        "only a digest of the code is kept"
    );
    // The name or the mail of the person is no code.
    for guess in ["anna", "anna@example.test", "Anna"] {
        assert_eq!(
            send_code(&stand, guess, "U1", "D1"),
            Err("code_invalid"),
            "{guess}"
        );
    }
    assert!(state_of(&stand).links.is_empty() && state_of(&stand).pending.is_empty());
    // The code once: the first use asks for the person's confirmation, the second finds nothing.
    assert_eq!(
        send_code(&stand, &secret, "U1", "D1"),
        Ok("anna".to_owned())
    );
    assert_eq!(send_code(&stand, &secret, "U2", "D2"), Err("code_invalid"));
    assert!(
        state_of(&stand).links.is_empty(),
        "nothing is linked before the person confirms"
    );
    // After ten minutes a code is gone.
    let late = code_for(&stand, "anna").await;
    stand.advance(10 * 60 * 1000 + 1);
    assert_eq!(send_code(&stand, &late, "U1", "D1"), Err("code_invalid"));
}

#[tokio::test]
async fn guessing_codes_is_limited_and_a_true_code_still_works_for_others() {
    let stand = Stand::new();
    stand.connect_app();
    stand.people.add("anna", true, false);
    let code = code_for(&stand, "anna").await;
    for n in 0..5 {
        assert_eq!(
            send_code(&stand, &format!("wrong-{n}"), "U9", "D9"),
            Err("code_invalid")
        );
    }
    // The sixth try of the same account is not even looked at, the true code included.
    assert_eq!(
        send_code(&stand, &code, "U9", "D9"),
        Err("too_many_attempts")
    );
    // Another account is not locked out by it.
    assert_eq!(send_code(&stand, &code, "U1", "D1"), Ok("anna".to_owned()));
}

#[tokio::test]
async fn only_the_same_person_confirms_in_the_app_the_account_that_asked() {
    let stand = Stand::new();
    stand.connect_app();
    stand.people.add("anna", true, false);
    stand.people.add("bob", true, false);
    let code = code_for(&stand, "anna").await;
    let (status, none) = confirm_as(&stand, "anna", "U1").await;
    assert_eq!(
        (status, &none["error"]),
        (409, &json!("no_request")),
        "nothing asked yet"
    );
    assert_eq!(send_code(&stand, &code, "U1", "D1"), Ok("anna".to_owned()));
    // Another person, or another account, does not confirm it.
    for (who_, slack) in [("bob", "U1"), ("anna", "U2")] {
        let (status, e) = confirm_as(&stand, who_, slack).await;
        assert_eq!(
            (status, &e["error"]),
            (409, &json!("no_request")),
            "{who_} {slack}"
        );
    }
    assert!(state_of(&stand).links.is_empty());
    let (status, ok) = confirm_as(&stand, "anna", "U1").await;
    assert_eq!(status, 200, "{ok}");
    let (_, shown) = call(&stand, "GET", "/", Value::Null, member("anna")).await;
    assert_eq!(shown["link"]["state"], "linked");
    assert_eq!(state_of(&stand).links["anna"].slack_id, "U1");
    assert!(
        shown.get("admin").is_none(),
        "a member does not see the owner's panel"
    );
}

#[tokio::test]
async fn one_slack_account_belongs_to_one_profile() {
    let stand = Stand::new();
    stand.connect_app();
    stand.people.add("bob", true, false);
    stand.link("anna", "U1", "D1", false);
    let bob = code_for(&stand, "bob").await;
    assert_eq!(send_code(&stand, &bob, "U1", "D1"), Err("slack_taken"));
}

// ---------- S4: taking the link back at once ----------

#[tokio::test]
async fn only_the_owner_revokes_a_link_of_another() {
    let stand = Stand::new();
    stand.connect_app();
    stand.link("anna", "U1", "D1", false);
    let (code, _) = call(&stand, "DELETE", "/links/anna", Value::Null, member("anna")).await;
    assert_eq!(code, 403, "a member does not revoke");
    let (code, _) = call(&stand, "DELETE", "/links/anna", Value::Null, captain()).await;
    assert_eq!(code, 200);
    let state = state_of(&stand);
    assert!(state.links.is_empty());
    let (code, e) = call(&stand, "DELETE", "/links/anna", Value::Null, captain()).await;
    assert_eq!((code, &e["error"]), (404, &json!("not_found")));
}

#[tokio::test]
async fn a_code_seen_outside_a_direct_channel_is_spent() {
    let stand = Stand::new();
    stand.people.add("anna", true, false);
    stand.connect_app();
    let code = code_for(&stand, "anna").await;
    let now = stand.engine.now();
    assert_eq!(stand.engine.change(|s| s.burn_code(&code, now)), Ok(true));
    assert_eq!(send_code(&stand, &code, "U1", "D1"), Err("code_invalid"));
}

#[tokio::test]
async fn many_wrong_codes_from_many_accounts_stop_being_answered() {
    let stand = Stand::new();
    for n in 0..50 {
        assert_eq!(stand.engine.read(|s| s.quiet()), Ok(false), "{n}");
        let _ = send_code(&stand, "wrong", &format!("U{n}"), "D1");
    }
    assert_eq!(stand.engine.read(|s| s.quiet()), Ok(true));
}

#[tokio::test]
async fn a_sender_is_served_only_while_linked_and_active() {
    let stand = Stand::new();
    stand.link("anna", "U1", "D1", false);
    let served = stand.engine.served("U1").map(|(member, ..)| member);
    assert!(served.is_ok_and(|member| member == "anna"));
    assert!(matches!(stand.engine.served("U2"), Err(Gate::NotLinked)));
    stand.people.add("anna", false, false);
    assert!(matches!(stand.engine.served("U1"), Err(Gate::Revoked)));
}
