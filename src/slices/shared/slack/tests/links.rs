//! S3–S4: a person links a Slack account with a one-time code and confirms it in the app; the link is
//! taken back at once, by the owner or by the person.

use super::stand::*;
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
    assert_eq!((status, &ok["state"]), (200, &json!("linked")), "{ok}");
    let (_, shown) = call(&stand, "GET", "/", Value::Null, member("anna")).await;
    assert_eq!(
        (&shown["link"]["state"], &shown["link"]["slackId"]),
        (&json!("linked"), &json!("U1"))
    );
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
async fn revoking_a_link_drops_what_waits_for_the_person_at_once() {
    let stand = Stand::new();
    stand.connect_app();
    stand.link("anna", "U1", "D1", false);
    queue_answer(&stand, "a-1", "answer");
    let _ = stand.engine.change(|s| {
        s.awaiting.push(super::super::model::Awaiting {
            request_id: "slack-1".into(),
            agent_id: "mira".into(),
            member_id: "anna".into(),
            channel: "D1".into(),
            thread_ts: None,
        });
    });
    let (code, _) = call(&stand, "DELETE", "/links/anna", Value::Null, member("anna")).await;
    assert_eq!(code, 403, "a member does not revoke");
    let (code, _) = call(&stand, "DELETE", "/links/anna", Value::Null, captain()).await;
    assert_eq!(code, 200);
    let state = state_of(&stand);
    assert!(state.links.is_empty() && state.outgoing.is_empty() && state.awaiting.is_empty());
    let (code, e) = call(&stand, "DELETE", "/links/anna", Value::Null, captain()).await;
    assert_eq!((code, &e["error"]), (404, &json!("not_found")));
}

#[tokio::test]
async fn after_a_revoke_the_next_message_is_not_delivered_and_nothing_goes_out() {
    let stand = Stand::new();
    stand.anna_with_mira();
    stand.consent(true);
    stand.anna_says_hello();
    // Anna takes her own link back, then writes.
    let (code, _) = call(&stand, "DELETE", "/link", Value::Null, member("anna")).await;
    assert_eq!(code, 200);
    round(&stand).await;
    assert_eq!(
        stand.inbox.sends(),
        0,
        "no letter for a person who is not linked"
    );
    assert!(state_of(&stand).awaiting.is_empty());
    // At most one hint with a code goes back to the account; never an answer.
    let posted = stand.posted();
    assert!(posted.len() <= 1, "{posted:?}");
    assert!(
        posted.iter().all(|p| p["text"]
            .as_str()
            .is_some_and(|t| t.contains("I do not know you"))),
        "{posted:?}"
    );
    assert_eq!(stand.fake.unexpected(), 0);
}

#[tokio::test]
async fn a_person_who_is_no_longer_active_gets_nothing_delivered_either() {
    let stand = Stand::new();
    stand.anna_with_mira();
    stand.consent(true);
    stand.people.add("anna", false, false);
    stand.in_thread(&[]);
    stand.anna_says_hello();
    round(&stand).await;
    assert_eq!(stand.inbox.sends(), 0);
    let posted = stand.posted();
    let told = |t: &str| {
        t == "Your access to the team is not active; messages are not delivered."
            || t == "You may not write to this agent."
    };
    assert!(
        posted.iter().all(|p| p["text"].as_str().is_some_and(told)),
        "{posted:?}"
    );
}

#[tokio::test]
async fn the_bot_answers_in_the_language_the_owner_moved_the_centre_in() {
    let stand = Stand::new();
    stand.anna_with_mira();
    stand.anna_says_hello();
    let (code, _) = call(
        &stand,
        "POST",
        "/repeat",
        json!({ "language": "ru" }),
        captain(),
    )
    .await;
    assert_eq!(code, 200);
    stand.fake.set(
        "conversations.history#D1",
        Ok(json!({ "ok": true, "messages": [{ "ts": "1700000002.000100", "user": "U1", "text": "link WRONG" }] })),
    );
    round(&stand).await;
    round(&stand).await;
    let expected = json!(
        "Код не подошёл или истёк. Получите новый в приложении и пришлите сюда так: link &lt;код&gt;."
    );
    let posted = stand.posted();
    assert!(posted.iter().any(|p| p["text"] == expected), "{posted:?}");
}

#[tokio::test]
async fn an_excluded_person_holds_the_slack_account_no_longer() {
    let stand = Stand::new();
    stand.anna_with_mira();
    stand.anna_says_hello();
    stand.people.add("anna", false, false);
    stand.people.add("bo", true, false);
    let code = code_for(&stand, "bo").await;
    stand.fake.set(
        "conversations.history#D1",
        Ok(json!({ "ok": true, "messages": [{ "ts": "1700000002.000100", "user": "U1", "text": format!("link {code}") }] })),
    );
    round(&stand).await;
    round(&stand).await;
    let state = state_of(&stand);
    assert!(state.links.is_empty(), "{:?}", state.links.keys());
    assert_eq!(state.pending.keys().collect::<Vec<_>>(), ["bo"]);
}
