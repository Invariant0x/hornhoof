//! READ (F08/F54): a person's read-through cursor per conversation and one summary of what is unread.
//! Only showing the open dialogue up to a given id writes anything off; the agent's queue (delivery) is a
//! different thing and is not touched here.

use super::super::tests::{Harness, TempDir, binding_a, make_access, owner_access};
use super::super::*;
use app_core::access::Principal;
use axum::http::Method;
use std::sync::atomic::{AtomicU64, Ordering};

pub(in super::super) fn member(id: &str) -> Access {
    make_access(
        Some(Principal {
            id: id.into(),
            name: id.into(),
            email: format!("{id}@example.test"),
            owner: false,
        }),
        false,
    )
}

/// A harness whose crew exclusion covers the given ids.
fn harness_without(tag: &str, gone: &'static [&'static str]) -> Harness {
    let tmp = TempDir::new(tag);
    let now = Arc::new(AtomicU64::new(1_000_000));
    let clock_ref = now.clone();
    let state = InboxState::new(
        Store::new(tmp.0.clone(), 64 * 1024 * 1024),
        Arc::new(move || clock_ref.load(Ordering::SeqCst)),
    )
    .with_excluded(Arc::new(move |id| gone.contains(&id)));
    Harness {
        tmp,
        app: router_with_state(state),
        now,
    }
}

async fn post(h: &Harness, access: Access, uri: &str, body: Value) -> (StatusCode, Value) {
    h.call(Method::POST, uri, Some(access), Some(body)).await
}

async fn summary(h: &Harness, access: Access) -> (StatusCode, Value) {
    h.call(Method::GET, "/summary", Some(access), None).await
}

async fn read_through(
    h: &Harness,
    access: Access,
    conversation: &str,
    through: &str,
) -> (StatusCode, Value) {
    let body = json!({ "conversation": conversation, "through": through });
    post(h, access, "/read-through", body).await
}

/// The owner writes to `agent` and the agent answers; the id of the letter the answer belongs to.
async fn exchange(h: &Harness, agent: &str, request: &str, text: &str, reply: &str) -> String {
    let letter = json!({ "id": request, "text": text, "binding": binding_a() });
    let (status, sent) = post(h, owner_access(), &format!("/{agent}/send"), letter).await;
    assert_eq!(status, StatusCode::CREATED, "{sent}");
    let id = sent["letter"]["id"].as_str().unwrap().to_owned();
    answer(h, agent, reply).await;
    id
}

/// The agent claims what is waiting and answers it.
async fn answer(h: &Harness, agent: &str, reply: &str) {
    h.now.fetch_add(1_000, Ordering::SeqCst);
    let claim = json!({ "binding": binding_a() });
    let (_, claimed) = post(h, owner_access(), &format!("/{agent}/claim"), claim).await;
    let claim_id = claimed["batch"]["claimId"].as_str().unwrap().to_owned();
    let done = json!({ "claimId": claim_id, "responseText": reply, "binding": binding_a() });
    let (status, body) = post(h, owner_access(), &format!("/{agent}/complete"), done).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn the_card_the_history_background_work_and_another_chat_write_nothing_off() {
    let h = Harness::new("read-nothing");
    let first = exchange(&h, "nav", "n1", "Heading?", "Heading 045.").await;
    let (status, before) = summary(&h, owner_access()).await;
    assert_eq!(status, StatusCode::OK, "{before}");
    assert_eq!(before["unreadBy"], json!({ "nav": 1 }), "{before}");
    assert_eq!(before["latest"]["agentId"], "nav");
    assert_eq!(before["latest"]["id"], first.as_str());
    assert_eq!(before["latest"]["unread"], true);

    // The card and the loaded history: the page of the conversation.
    let page = h
        .call(
            Method::GET,
            "/nav/page?scope=direct:captain",
            Some(owner_access()),
            None,
        )
        .await;
    assert_eq!(page.0, StatusCode::OK);
    // Background work in another conversation, and that conversation shown and written off.
    let other = exchange(&h, "eng", "e1", "Status?", "All green.").await;
    let (status, shown) = read_through(&h, owner_access(), "direct:eng", &other).await;
    assert_eq!(status, StatusCode::OK, "{shown}");

    let (_, after) = summary(&h, owner_access()).await;
    assert_eq!(
        after["unreadBy"],
        json!({ "nav": 1 }),
        "only nav's answer is still unread: {after}"
    );
    // The latest is the newest answer by time, read or not: eng's, already shown.
    assert_eq!(after["latest"]["agentId"], "eng", "{after}");
    assert_eq!(after["latest"]["unread"], false, "{after}");
}

/// Why something of the officer's did not pass comes in the captain's name and is no word of theirs.
#[tokio::test]
async fn a_hidden_letter_of_the_machinery_leaves_the_last_answer_on_the_bridge() {
    let h = Harness::new("read-repair");
    let shown = exchange(&h, "nav", "n1", "Heading?", "Heading 045.").await;
    h.now.fetch_add(1_000, Ordering::SeqCst);
    let hidden = json!({ "id": "refused-1", "text": "Not taken", "binding": binding_a() });
    let (status, sent) = post(&h, owner_access(), "/nav/send", hidden).await;
    assert_eq!(status, StatusCode::CREATED, "{sent}");
    let (_, now) = summary(&h, owner_access()).await;
    assert_eq!(now["latest"]["id"], shown.as_str(), "{now}");
}

#[tokio::test]
async fn an_answer_that_comes_after_the_shown_id_stays_unread() {
    let h = Harness::new("read-parallel");
    let shown = exchange(&h, "nav", "p1", "Heading?", "Heading 045.").await;
    // Between showing `shown` and the POST, another answer arrives.
    let later = exchange(&h, "nav", "p2", "Speed?", "Twelve knots.").await;
    let (status, body) = read_through(&h, owner_access(), "direct:nav", &shown).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["through"], shown.as_str());
    assert_eq!(body["unread"], 1, "{body}");
    let (_, now) = summary(&h, owner_access()).await;
    assert_eq!(now["unreadBy"], json!({ "nav": 1 }), "{now}");
    assert_eq!(now["latest"]["id"], later.as_str(), "{now}");
    assert_eq!(now["latest"]["unread"], true);
}

#[tokio::test]
async fn nobody_writes_off_for_someone_else() {
    let h = Harness::new("read-foreign");
    let id = exchange(&h, "nav", "f1", "Heading?", "Heading 045.").await;
    // There is no field to name another person: it is refused, nothing changes.
    let foreign = json!({ "conversation": "direct:nav", "through": id, "person": "captain" });
    let (status, body) = post(&h, member("liza"), "/read-through", foreign.clone()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["code"], "bad_request");
    let (status, body) = post(&h, owner_access(), "/read-through", foreign).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    // A member who does not reach the agent cannot write off the owner's conversation either.
    let (status, body) = read_through(&h, member("liza"), "direct:nav", &id).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["code"], "not_member");
    let (_, owner) = summary(&h, owner_access()).await;
    assert_eq!(owner["unreadBy"], json!({ "nav": 1 }), "{owner}");
}

#[tokio::test]
async fn a_member_without_access_to_the_agent_is_refused_and_not_counted() {
    let h = Harness::new("read-reach");
    // Liza's own conversation with nav (her letter, nav's answer).
    let liza = json!({ "kind": "person", "id": "liza", "name": "Liza" });
    let letter = json!({ "id": "l1", "text": "Hello?", "sender": liza, "binding": binding_a() });
    let (status, sent) = post(&h, owner_access(), "/nav/send", letter).await;
    assert_eq!(status, StatusCode::CREATED, "{sent}");
    let id = sent["letter"]["id"].as_str().unwrap().to_owned();
    answer(&h, "nav", "Hi Liza.").await;
    // Nav is not Liza's: the letter the captain put there in their name gives them no talk with it.
    let (status, body) = read_through(&h, member("liza"), "direct:nav", &id).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["code"], "not_member");
    let (status, body) = summary(&h, member("liza")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["unreadBy"], json!({}), "{body}");
    assert!(body.get("latest").is_none(), "{body}");
}

#[tokio::test]
async fn an_excluded_person_has_an_empty_summary_and_cannot_write_off() {
    let h = harness_without("read-excluded", &["captain"]);
    let (status, body) = summary(&h, owner_access()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, json!({ "unreadBy": {} }));
    let (status, body) = read_through(&h, owner_access(), "direct:nav", "ANYTHING").await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["code"], "not_member");
}

#[tokio::test]
async fn a_conversation_with_an_excluded_agent_is_not_counted() {
    let h = harness_without("read-gone-agent", &["eng"]);
    exchange(&h, "nav", "g1", "Heading?", "Heading 045.").await;
    let (_, body) = summary(&h, owner_access()).await;
    assert_eq!(body["unreadBy"], json!({ "nav": 1 }), "{body}");
    let (status, body) = read_through(&h, owner_access(), "direct:eng", "ANYTHING").await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["code"], "unknown_conversation");
}

#[tokio::test]
async fn the_cursor_only_moves_forward_and_a_repeat_changes_nothing() {
    let h = Harness::new("read-forward");
    let first = exchange(&h, "nav", "c1", "Heading?", "Heading 045.").await;
    let second = exchange(&h, "nav", "c2", "Speed?", "Twelve knots.").await;
    let (_, body) = read_through(&h, owner_access(), "direct:nav", &second).await;
    assert_eq!(
        (body["through"].as_str(), body["unread"].as_u64()),
        (Some(second.as_str()), Some(0))
    );
    let (status, body) = read_through(&h, owner_access(), "direct:nav", &first).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["through"],
        second.as_str(),
        "an older id does not move it back: {body}"
    );
    let (_, again) = read_through(&h, owner_access(), "direct:nav", &second).await;
    assert_eq!(again, body);
    let (_, all) = summary(&h, owner_access()).await;
    assert_eq!(all["unreadBy"], json!({}), "{all}");
    assert_eq!(all["latest"]["unread"], false, "{all}");
}

#[tokio::test]
async fn refusals_carry_their_codes() {
    let h = Harness::new("read-codes");
    let id = exchange(&h, "nav", "r1", "Heading?", "Heading 045.").await;
    for (conversation, through, status, code) in [
        (
            "group:deck",
            id.as_str(),
            StatusCode::NOT_FOUND,
            "not_found",
        ),
        (
            "direct:",
            id.as_str(),
            StatusCode::NOT_FOUND,
            "unknown_conversation",
        ),
        (
            "direct:nobody",
            id.as_str(),
            StatusCode::NOT_FOUND,
            "unknown_conversation",
        ),
        (
            "direct:nav",
            "NOT-A-LETTER",
            StatusCode::BAD_REQUEST,
            "bad_through",
        ),
    ] {
        let (got, body) = read_through(&h, owner_access(), conversation, through).await;
        assert_eq!(
            (got, body["code"].as_str()),
            (status, Some(code)),
            "{conversation} {through}: {body}"
        );
    }
    // A letter whose answer has not been shown cannot be the cursor.
    let pending = json!({ "id": "r2", "text": "Waiting?", "binding": binding_a() });
    let (_, sent) = post(&h, owner_access(), "/nav/send", pending).await;
    let waiting = sent["letter"]["id"].as_str().unwrap();
    let (got, body) = read_through(&h, owner_access(), "direct:nav", waiting).await;
    assert_eq!(
        (got, body["code"].as_str()),
        (StatusCode::BAD_REQUEST, Some("bad_through")),
        "{body}"
    );
    // Without a session: 401.
    let (got, _) = h.call(Method::GET, "/summary", None, None).await;
    assert_eq!(got, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn one_summary_counts_every_conversation_and_its_latest_is_the_newest_answer() {
    let h = Harness::new("read-summary");
    // An older unread question and a newer answer without one: no question is raised above it.
    exchange(&h, "eng", "s1", "Pumps?", "Are the pumps to be started?").await;
    let newest = exchange(&h, "nav", "s2", "Heading?", "Heading 045.").await;
    let (status, body) = summary(&h, owner_access()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["unreadBy"], json!({ "eng": 1, "nav": 1 }), "{body}");
    assert_eq!(
        body["latest"]["agentId"], "nav",
        "the newest answer: {body}"
    );
    assert_eq!(body["latest"]["id"], newest.as_str(), "{body}");
    assert_eq!(body["latest"]["body"], "Heading 045.");
    assert_eq!(body["latest"]["unread"], true);
    // Opening one talk takes its mark away and leaves the other's.
    read_through(&h, owner_access(), "direct:nav", &newest).await;
    let (_, body) = summary(&h, owner_access()).await;
    assert_eq!(body["unreadBy"], json!({ "eng": 1 }), "{body}");
}

/// A long answer: `latest.body` is the text of the same line of the history, under the same id. The
/// server does not cut it; the host cleans it (the officer's tool blocks) and shows its beginning.
#[tokio::test]
async fn a_long_answer_is_the_text_of_its_line_in_the_history_under_the_same_id() {
    let h = Harness::new("read-long");
    let reply = format!("Report.\n\n  Line two:{}", " detail".repeat(3000));
    let id = exchange(&h, "nav", "l1", "Report?", &reply).await;
    let (_, body) = summary(&h, owner_access()).await;
    let (_, page) = h
        .call(
            Method::GET,
            "/nav/page?scope=direct:captain",
            Some(owner_access()),
            None,
        )
        .await;
    let line = page["conversation"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["role"] == "assistant")
        .unwrap()
        .clone();
    assert_eq!(line["letterId"], id.as_str(), "{page}");
    assert_eq!(body["latest"]["id"], line["letterId"], "{body}");
    assert_eq!(
        body["latest"]["body"], line["text"],
        "the same text, not cut: {body}"
    );
    assert_eq!(line["text"], reply.as_str());
}

/// The epoch: what was answered by the person before the new code first ran counts as read; an agent's
/// question the person never answered before then stays unread. A real old mailbox, no cursors.
#[tokio::test]
async fn an_old_mailbox_keeps_only_its_unanswered_question_unread() {
    let h = Harness::new("read-epoch");
    let answered = exchange(&h, "nav", "o1", "Heading?", "Heading 045.").await;
    let question = exchange(&h, "nav", "o2", "Course set?", "Shall I set course 045?").await;
    // Make the mailbox old: its letters were written long before this code ran.
    let store = Store::new(h.tmp.0.clone(), 64 * 1024 * 1024)
        .for_slice(SLICE_ID)
        .unwrap();
    let mut doc: Value = store.read_json("inbox/nav.json").unwrap().unwrap();
    let text = doc.to_string().replace(&doc_year(&doc), "2020-");
    doc = serde_json::from_str(&text).unwrap();
    // An older release kept a read bit beside each letter's delivery.
    for meta in doc["meta"].as_object_mut().unwrap().values_mut() {
        meta["humanRead"] = json!(true);
    }
    store.write_json("inbox/nav.json", &doc).unwrap();
    assert!(
        store
            .read_json::<Value>("inbox/read-epoch.json")
            .unwrap()
            .is_none()
    );

    let (status, body) = summary(&h, owner_access()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["unreadBy"], json!({ "nav": 1 }), "{body}");
    assert_eq!(body["latest"]["id"], question.as_str(), "{body}");
    assert!(
        store
            .read_json::<Value>("inbox/read-epoch.json")
            .unwrap()
            .is_some()
    );
    // The answered one is read without any cursor; a mark on it does not hide the question.
    let (_, marked) = read_through(&h, owner_access(), "direct:nav", &answered).await;
    assert_eq!(marked["unread"], 1, "{marked}");
    // Nothing answered is given to the agent again.
    let claim = json!({ "binding": binding_a() });
    let (_, again) = post(&h, owner_access(), "/nav/claim", claim).await;
    assert_eq!(again["claimed"], false, "{again}");
}

/// `"2026-"`: the year prefix of the letters' `receivedAt` in this run.
fn doc_year(doc: &Value) -> String {
    let text = doc.to_string();
    let at = text
        .find("\"receivedAt\":\"")
        .expect("letters keep receivedAt")
        + 14;
    text[at..at + 5].to_owned()
}

/// The words of the captain's talk with nav, as the page lists them.
async fn talk(h: &Harness) -> Vec<String> {
    let uri = "/nav/page?scope=direct:captain";
    let (_, page) = h.call(Method::GET, uri, Some(owner_access()), None).await;
    let lines = page["conversation"].as_array().unwrap();
    let text = |line: &Value| line["text"].as_str().unwrap().to_owned();
    lines.iter().map(text).collect()
}

#[tokio::test]
async fn the_talk_goes_by_time_and_no_mark_hangs_after_reading() {
    let h = Harness::new("read-by-time");
    let clock = |ms: u64| h.now.store(ms, Ordering::SeqCst);
    let start = app_core::clock::now_ms();
    summary(&h, owner_access()).await;
    // The first question's answer is finished a minute later than the agent's own word after it.
    clock(start + 120_000);
    let first = exchange(&h, "nav", "t1", "Heading?", "Heading 045.").await;
    clock(start + 60_000);
    let word = json!({
        "id": "word_1", "text": "Routing label", "deliveryKind": "opening",
        "hasOverride": true, "source": "captain", "scope": "direct:captain", "binding": binding_a()
    });
    let (status, sent) = post(&h, owner_access(), "/nav/send", word).await;
    assert_eq!(status, StatusCode::CREATED, "{sent}");
    answer(&h, "nav", "The tanks are full.").await;
    assert_eq!(
        talk(&h).await,
        ["Heading?", "The tanks are full.", "Heading 045."]
    );
    let (_, shown) = read_through(&h, owner_access(), "direct:nav", &first).await;
    assert_eq!(shown["unread"], 0, "the word above it was shown: {shown}");
    // A second question, asked before the first answer was finished, stands above the answers.
    clock(start + 180_000);
    let second = exchange(&h, "nav", "t2", "Speed?", "Twelve knots.").await;
    assert_eq!(
        talk(&h).await,
        [
            "Heading?",
            "Speed?",
            "The tanks are full.",
            "Heading 045.",
            "Twelve knots."
        ]
    );
    let (_, now) = summary(&h, owner_access()).await;
    assert_eq!(now["unreadBy"], json!({ "nav": 1 }), "{now}");
    let (_, shown) = read_through(&h, owner_access(), "direct:nav", &second).await;
    assert_eq!(shown["unread"], 0, "{shown}");
}

#[tokio::test]
async fn the_captain_outside_reads_as_at_home_and_a_colleague_sees_none_of_it() {
    let h = Harness::new("external-history");
    let mut captain = owner_access();
    let opening = json!({
        "id": "opening_1", "text": "Routing label", "deliveryKind": "opening",
        "hasOverride": true, "source": "captain", "scope": "direct:captain", "binding": binding_a()
    });
    assert_eq!(
        post(&h, captain.clone(), "/nav/send", opening).await.0,
        StatusCode::CREATED
    );
    answer(&h, "nav", "Welcome aboard").await;
    exchange(&h, "nav", "follow_up", "Question", "Answer").await;
    let local = h
        .call(
            Method::GET,
            "/nav/page?scope=direct:captain",
            Some(captain.clone()),
            None,
        )
        .await
        .1;
    captain.external = true;
    let (status, history) = h
        .call(Method::GET, "/nav/recent", Some(captain.clone()), None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(history, local["conversation"]);
    assert_eq!(history[0]["role"], "assistant");
    assert_eq!(history[0]["text"], "Welcome aboard");
    assert_eq!(history[2]["text"], "Answer");
    assert!(!history.to_string().contains("Routing label"));
    assert_eq!(
        h.call(Method::GET, "/nav/page", Some(captain), None)
            .await
            .0,
        StatusCode::OK
    );
    let mut colleague = member("colleague");
    colleague.external = true;
    let (status, other) = h
        .call(
            Method::GET,
            "/nav/recent?scope=direct:captain",
            Some(colleague),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(other, json!([]));
    assert_eq!(
        h.call(Method::GET, "/nav/recent", None, None).await.0,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn history_rejects_excluded_people_and_agents() {
    let h = harness_without("excluded-history", &["gone"]);
    for (id, user) in [("gone", owner_access()), ("nav", member("gone"))] {
        let (status, _) = h
            .call(Method::GET, &format!("/{id}/recent"), Some(user), None)
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }
}

/// A box at a letter of another conversation: the captain's own is not even tried, and after a quarter of
/// a minute that is told. A letter behind one of the same conversation says nothing.
#[tokio::test]
async fn a_letter_behind_another_conversation_is_told_busy() {
    for (tag, scope, told) in [
        ("read-behind-other", "group:crew", json!("busy")),
        ("read-behind-own", "direct:captain", Value::Null),
    ] {
        let h = Harness::new(tag);
        let first = json!({ "id": "a", "text": "One", "scope": scope, "binding": binding_a() });
        post(&h, owner_access(), "/nav/send", first).await;
        let claim = json!({ "binding": binding_a() });
        post(&h, owner_access(), "/nav/claim", claim).await;
        let second = json!({ "id": "b", "text": "Two", "binding": binding_a() });
        post(&h, owner_access(), "/nav/send", second).await;
        assert_eq!(summary(&h, owner_access()).await.1["why"], Value::Null);
        h.now.fetch_add(15_000, Ordering::SeqCst);
        let (_, body) = summary(&h, owner_access()).await;
        assert_eq!(body["why"]["nav"], told, "{body}");
    }
}

#[tokio::test]
async fn an_agent_is_shown_writing_from_the_claim_to_the_answer() {
    let h = Harness::new("read-writing");
    let letter = json!({ "id": "w1", "text": "Heading?", "binding": binding_a() });
    post(&h, owner_access(), "/nav/send", letter).await;
    assert_eq!(summary(&h, owner_access()).await.1["writing"], json!([]));
    let claim = json!({ "binding": binding_a() });
    let (_, claimed) = post(&h, owner_access(), "/nav/claim", claim).await;
    assert_eq!(
        summary(&h, owner_access()).await.1["writing"],
        json!(["nav"])
    );
    let claim_id = claimed["batch"]["claimId"].as_str().unwrap().to_owned();
    let done = json!({ "claimId": claim_id, "responseText": "045.", "binding": binding_a() });
    post(&h, owner_access(), "/nav/complete", done).await;
    assert_eq!(summary(&h, owner_access()).await.1["writing"], json!([]));
}

#[tokio::test]
async fn a_person_writes_to_their_own_agent_and_to_no_other() {
    let tmp = TempDir::new("read-own");
    let mut state = InboxState::new(
        Store::new(tmp.0.clone(), 64 * 1024 * 1024),
        Arc::new(|| 1_000_000),
    );
    // "nav" works on lena's subscription (now on a reserve of the captain's), "eng" on the captain's.
    state.seats = Arc::new(|| {
        Some(app_platform::documents::CrewSnapshot {
            members: vec![
                json!({"id": "nav", "subscriptionId": "spare", "boundSubscriptionId": "lenas"}),
                json!({"id": "eng", "subscriptionId": "spare"}),
            ],
            subscriptions: vec![
                json!({"id": "lenas", "ownerId": "lena"}),
                json!({"id": "spare", "ownerId": "captain"}),
            ],
            locale: None,
        })
    });
    // "nav" is the first officer too: whatever its answer asks of the crew.
    state.officer = Arc::new(|| Some("nav".into()));
    state.hiring = Arc::new(|_| json!({ "tasks": "{}", "text": "", "kept": "Noted." }));
    let kept = state.clone();
    let h = Harness {
        tmp,
        app: router_with_state(state),
        now: Arc::new(AtomicU64::new(1_000_000)),
    };
    let letter = json!({
        "id": "m1", "text": "Heading?", "binding": binding_a(),
        "sender": {"kind": "person", "id": "captain", "name": "Captain"}, "scope": "direct:captain",
    });

    let (status, body) = post(&h, member("lena"), "/eng/send", letter.clone()).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    let (status, sent) = post(&h, member("lena"), "/nav/send", letter).await;
    assert_eq!(status, StatusCode::CREATED, "{sent}");
    // Who wrote and in which conversation is the session's word, not the letter's.
    assert_eq!(sent["letter"]["sender"]["id"], "lena", "{sent}");
    assert_eq!(sent["letter"]["scope"], "direct:lena", "{sent}");

    let get = |who: &str, uri: &'static str| h.call(Method::GET, uri, Some(member(who)), None);
    assert_eq!(get("lena", "/summary").await.1["reach"], json!(["nav"]));
    assert_eq!(get("kai", "/summary").await.1["reach"], json!([]));
    assert_eq!(get("lena", "/nav/letters/m1").await.0, StatusCode::OK);
    assert_eq!(get("kai", "/nav/letters/m1").await.0, StatusCode::FORBIDDEN);
    // Of the box a member sees their own letters and no other: the captain's stays unseen.
    let captains = json!({ "id": "c1", "text": "Secret", "binding": binding_a() });
    post(&h, owner_access(), "/nav/send", captains).await;
    let (status, seen) = get("lena", "/nav/page?scope=direct:captain").await;
    assert_eq!(status, StatusCode::OK, "{seen}");
    assert_eq!(seen["pendingCount"], 1, "{seen}");
    assert_eq!(seen.get("total"), None, "{seen}");
    assert!(!seen.to_string().contains("Secret"), "{seen}");

    // The agent is told who writes, and a member's word changes no board, and a hire
    // on it is theirs alone.
    let claim = json!({ "binding": binding_a() });
    let (_, claimed) = post(&h, owner_access(), "/nav/claim", claim).await;
    let told = claimed["batch"]["crewContext"].as_str().unwrap_or_default();
    assert!(told.contains("a member of the crew"), "{claimed}");
    let done = json!({
        "claimId": claimed["batch"]["claimId"], "responseText": "Hiring.", "binding": binding_a(),
    });
    let (status, body) = post(&h, owner_access(), "/nav/complete", done).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let doc = kept.load_doc("nav").await.unwrap();
    assert_eq!(
        doc.answers_owed[0]["asker"], "lena",
        "{:?}",
        doc.answers_owed
    );

    // A member's word from a messenger stays marked with it, so that it is not sent back to them.
    let messenger = json!({
        "id": "m2", "text": "From the phone.", "binding": binding_a(), "source": "telegram",
    });
    let (status, body) = post(&h, member("lena"), "/nav/send", messenger).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    // The captain's letter still waits before it: each is claimed and answered in turn.
    for _ in 0..2 {
        let claim = json!({ "binding": binding_a() });
        let (_, claimed) = post(&h, owner_access(), "/nav/claim", claim).await;
        let done = json!({
            "claimId": claimed["batch"]["claimId"], "responseText": "Heard.", "binding": binding_a(),
        });
        post(&h, owner_access(), "/nav/complete", done).await;
    }
    let (status, turns) = h
        .call(Method::GET, "/nav/recent", Some(member("lena")), None)
        .await;
    assert_eq!(status, StatusCode::OK, "{turns}");
    let all = turns.as_array().unwrap();
    let phoned = all.iter().find(|turn| turn["text"] == "From the phone.");
    assert_eq!(phoned.unwrap()["source"], "telegram", "{turns}");
}

#[tokio::test]
async fn a_members_letter_keeps_only_the_service_it_came_from() {
    let tmp = TempDir::new("read-own-source");
    let mut state = InboxState::new(
        Store::new(tmp.0.clone(), 64 * 1024 * 1024),
        Arc::new(|| 1_000_000),
    );
    state.seats = Arc::new(|| {
        Some(app_platform::documents::CrewSnapshot {
            members: vec![json!({"id": "nav", "subscriptionId": "lenas"})],
            subscriptions: vec![json!({"id": "lenas", "ownerId": "lena"})],
            locale: None,
        })
    });
    let h = Harness {
        tmp,
        app: router_with_state(state),
        now: Arc::new(AtomicU64::new(1_000_000)),
    };
    for (id, source, kept) in [
        ("t", "telegram", "telegram"),
        ("s", "slack", "slack"),
        ("c", "captain", "direct"),
        ("d", "schedule", "direct"),
    ] {
        let letter = json!({ "id": id, "text": "Hi", "source": source, "binding": binding_a() });
        let (status, sent) = post(&h, member("lena"), "/nav/send", letter).await;
        assert_eq!(status, StatusCode::CREATED, "{sent}");
        assert_eq!(sent["letter"]["source"], kept, "{sent}");
    }
}
