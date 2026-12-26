//! `meeting_line`: the one thing message-media asks of the journal. The journal is never named by the input: the
//! owner reads his own, an agent reads only its own replies in the journal of the owner whose authenticated
//! `members` write made it a member (the slice's own index, written by nothing else).
use super::super::operations::meeting_line;
use super::tests::{agent, user};
use super::*;
use axum::body::{Body, to_bytes};
use model::Meeting;
use rand_core::RngCore;
use serde_json::Value;
use std::sync::Arc;
use tower::ServiceExt;

struct Rig {
    dir: std::path::PathBuf,
    store: SliceStore,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn rig() -> Rig {
    let dir = std::env::temp_dir().join(format!(
        "team-log-line-{}-{}",
        std::process::id(),
        rand_core::OsRng.next_u64()
    ));
    let store = Store::new(dir.clone(), 8 * 1024 * 1024)
        .for_slice(SLICE_ID)
        .unwrap();
    Rig { dir, store }
}

fn access(owner_id: &str, owner: bool) -> Access {
    Access {
        user: Some(Principal {
            owner,
            ..user(owner_id)
        }),
        external: false,
        begin: Arc::new(|_| None),
        end: Arc::new(String::new),
    }
}

/// An update as the signed-in `who` posts it: the status and, when it went through, the meeting.
async fn post_as(
    rig: &Rig,
    who: Access,
    scope: &str,
    version: u64,
    event: Value,
) -> (u16, Option<Meeting>) {
    let body = json!({ "scope": scope, "version": version, "event": event });
    let request = Request::post("/")
        .header("host", "localhost:3000")
        .header("origin", "http://localhost:3000")
        .header("x-hornhoof", "bridge")
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let response = routes(rig.store.clone())
        .layer(Extension(who))
        .oneshot(request)
        .await
        .unwrap();
    let status = response.status().as_u16();
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    (status, serde_json::from_slice(&bytes).ok())
}

async fn write(rig: &Rig, owner: &str, scope: &str, version: u64, event: Value) -> Meeting {
    let (status, meeting) = post_as(rig, access(owner, true), scope, version, event).await;
    assert_eq!(status, 200, "{owner} {scope} v{version}");
    meeting.unwrap()
}

fn members_of(ids: &[&str]) -> Value {
    json!({ "type": "members", "members": ids.iter().map(|id| agent(id)).collect::<Vec<_>>() })
}

/// `owner` seats `ids` in `scope` and sends one line to all of them: the meeting, whose lines are the captain's line
/// and then one reply for each of `ids`, in order.
async fn meeting(rig: &Rig, owner: &str, scope: &str, ids: &[&str]) -> Meeting {
    write(rig, owner, scope, 0, members_of(ids)).await;
    let to: Vec<&str> = ids.to_vec();
    let send = json!({ "type": "send", "to": to, "text": "Any ideas?", "mode": "chat" });
    write(rig, owner, scope, 1, send).await
}

fn crew(id: &str) -> Principal {
    app_platform::documents::crew_principal(id, id)
}

fn ask(rig: &Rig, who: &Principal, input: Value) -> Value {
    meeting_line(&rig.store, who, &input).unwrap_or_else(|e| json!({ "error": format!("{e:?}") }))
}

fn line_of(rig: &Rig, who: &Principal, scope: &str, reply: &str) -> Value {
    ask(rig, who, json!({ "scope": scope, "reply": reply }))
}

fn not_found(out: &Value) -> bool {
    out["outcome"] == "refused" && out["reason"] == "not_found"
}

#[tokio::test]
async fn the_owner_is_told_who_a_reply_is_for_which_line_it_answers_and_who_is_in_the_meeting_now()
{
    let rig = rig();
    let m = meeting(&rig, "captain", "project", &["mira", "ada"]).await;
    let captain = Principal {
        owner: true,
        ..user("captain")
    };
    let out = line_of(&rig, &captain, "project", &m.lines[1].id);
    assert_eq!(out["outcome"], "found");
    assert_eq!(out["parent"], m.lines[0].id.as_str());
    assert_eq!(out["author"], "mira");
    assert_eq!(out["members"], json!(["mira", "ada"]));
    // Nothing but those four fields: no text, no names, no history.
    assert_eq!(out.as_object().map(|o| o.len()), Some(4));
    // Ada leaves: her reply still answers, with the members as they are now.
    write(&rig, "captain", "project", 2, members_of(&["mira"])).await;
    let late = line_of(&rig, &captain, "project", &m.lines[2].id);
    assert_eq!(late["outcome"], "found");
    assert_eq!(late["author"], "ada");
    assert_eq!(late["members"], json!(["mira"]));
    // The captain's own line is no reply.
    assert!(not_found(&line_of(
        &rig,
        &captain,
        "project",
        &m.lines[0].id
    )));
}

#[tokio::test]
async fn the_input_never_names_the_journal_and_nothing_but_scope_and_reply_is_taken() {
    let rig = rig();
    let m = meeting(&rig, "captain", "project", &["mira"]).await;
    let captain = Principal {
        owner: true,
        ..user("captain")
    };
    let reply = m.lines[1].id.as_str();
    let invalid = |out: Value| out["outcome"] == "refused" && out["reason"] == "invalid";
    for input in [
        json!({ "scope": "project", "reply": reply, "owner": "captain" }),
        json!({ "scope": "project", "reply": reply, "owner": "someone-else" }),
        json!({ "scope": "project", "reply": reply, "journal": "x" }),
        json!({ "scope": "project" }),
        json!({ "reply": reply }),
        json!({ "scope": "group:ops", "reply": reply }),
        json!({ "scope": "task/", "reply": reply }),
        json!({ "scope": "project", "reply": 7 }),
        json!({ "scope": "project", "reply": "" }),
    ] {
        assert!(invalid(ask(&rig, &captain, input.clone())), "{input}");
        assert!(invalid(ask(&rig, &crew("mira"), input.clone())), "{input}");
    }
    assert_eq!(
        line_of(&rig, &captain, "project", reply)["outcome"],
        "found"
    );
}

#[tokio::test]
async fn another_owner_or_another_kind_of_subject_is_told_nothing() {
    let rig = rig();
    let m = meeting(&rig, "captain", "project", &["mira"]).await;
    let reply = m.lines[1].id.as_str();
    // Another owner has a journal of his own: the reply is not in it.
    meeting(&rig, "other", "project", &["ada"]).await;
    let other = Principal {
        owner: true,
        ..user("other")
    };
    assert!(not_found(&line_of(&rig, &other, "project", reply)));
    // Neither a person who is not an owner nor a subject without an id gets an answer.
    let guest = Principal {
        owner: false,
        ..user("captain")
    };
    assert_eq!(
        line_of(&rig, &guest, "project", reply)["error"],
        "Forbidden"
    );
    let nobody = Principal {
        id: String::new(),
        ..guest
    };
    assert_eq!(
        line_of(&rig, &nobody, "project", reply)["error"],
        "Forbidden"
    );
}

#[tokio::test]
async fn an_agent_is_told_only_about_its_own_replies_in_the_scope_they_were_made_in() {
    let rig = rig();
    let m = meeting(&rig, "captain", "project", &["mira", "ada"]).await;
    let own = m.lines[1].id.as_str();
    let ada = m.lines[2].id.as_str();
    let out = line_of(&rig, &crew("mira"), "project", own);
    assert_eq!(out["outcome"], "found");
    assert_eq!(out["author"], "mira");
    assert_eq!(out["parent"], m.lines[0].id.as_str());
    assert_eq!(out["members"], json!(["mira", "ada"]));
    // Another agent's reply, the captain's line, a reply of another scope, an agent nobody seated.
    assert!(not_found(&line_of(&rig, &crew("mira"), "project", ada)));
    assert!(not_found(&line_of(
        &rig,
        &crew("mira"),
        "project",
        &m.lines[0].id
    )));
    assert!(not_found(&line_of(&rig, &crew("mira"), "task/a", own)));
    assert!(not_found(&line_of(&rig, &crew("lev"), "project", own)));
    let other_scope = meeting(&rig, "captain", "task/a", &["mira"]).await;
    let task_reply = other_scope.lines[1].id.as_str();
    assert_eq!(
        line_of(&rig, &crew("mira"), "task/a", task_reply)["outcome"],
        "found"
    );
    assert!(not_found(&line_of(
        &rig,
        &crew("mira"),
        "project",
        task_reply
    )));
}

#[tokio::test]
async fn an_agent_removed_from_every_meeting_of_the_owner_is_no_longer_known_and_comes_back_with_a_write()
 {
    let rig = rig();
    let m = meeting(&rig, "captain", "project", &["mira", "ada"]).await;
    let task = meeting(&rig, "captain", "task/a", &["mira"]).await;
    let (own, in_task) = (m.lines[1].id.as_str(), task.lines[1].id.as_str());
    // Out of one meeting only: still in the other, so still known; the answer says who is in the meeting now.
    write(&rig, "captain", "project", 2, members_of(&["ada"])).await;
    let still = line_of(&rig, &crew("mira"), "project", own);
    assert_eq!(still["outcome"], "found");
    assert_eq!(still["members"], json!(["ada"]));
    assert_eq!(
        line_of(&rig, &crew("mira"), "task/a", in_task)["outcome"],
        "found"
    );
    // Out of the last one: no longer known at all, whichever reply is asked; the others are not touched.
    write(&rig, "captain", "task/a", 2, members_of(&["ada"])).await;
    assert!(not_found(&line_of(&rig, &crew("mira"), "project", own)));
    assert!(not_found(&line_of(&rig, &crew("mira"), "task/a", in_task)));
    assert_eq!(
        line_of(&rig, &crew("ada"), "project", m.lines[2].id.as_str())["outcome"],
        "found"
    );
    // Seated again by the owner's write: known again.
    write(&rig, "captain", "project", 3, members_of(&["ada", "mira"])).await;
    assert_eq!(
        line_of(&rig, &crew("mira"), "project", own)["outcome"],
        "found"
    );
}

#[tokio::test]
async fn an_agent_seated_by_two_owners_is_told_about_the_journal_of_each_while_it_is_still_seated_there()
 {
    let rig = rig();
    let first = meeting(&rig, "captain", "project", &["mira"]).await;
    let second = meeting(&rig, "other", "project", &["mira"]).await;
    let (a, b) = (first.lines[1].id.as_str(), second.lines[1].id.as_str());
    let mira = crew("mira");
    assert_eq!(line_of(&rig, &mira, "project", a)["outcome"], "found");
    assert_eq!(line_of(&rig, &mira, "project", b)["outcome"], "found");
    // The first owner removes her: his journal is no longer hers; the second's still is.
    write(&rig, "captain", "project", 2, members_of(&["ada"])).await;
    assert!(not_found(&line_of(&rig, &mira, "project", a)));
    assert_eq!(line_of(&rig, &mira, "project", b)["outcome"], "found");
    // The second owner removes her too: she is in no journal.
    write(&rig, "other", "project", 2, members_of(&["ada"])).await;
    assert!(not_found(&line_of(&rig, &mira, "project", a)));
    assert!(not_found(&line_of(&rig, &mira, "project", b)));
    // Seated by the first owner again: his journal and only his.
    write(&rig, "captain", "project", 3, members_of(&["ada", "mira"])).await;
    assert_eq!(line_of(&rig, &mira, "project", a)["outcome"], "found");
    assert!(not_found(&line_of(&rig, &mira, "project", b)));
}

#[tokio::test]
async fn an_agent_is_never_told_about_a_journal_that_never_seated_it() {
    let rig = rig();
    let held = meeting(&rig, "captain", "project", &["mira", "ada"]).await;
    let stranger = meeting(&rig, "stranger", "project", &["ada"]).await;
    let mira = crew("mira");
    // Ada's replies, in the journal that seated Mira and in one that never did, are not Mira's to ask about.
    assert!(not_found(&line_of(
        &rig,
        &mira,
        "project",
        &held.lines[2].id
    )));
    assert!(not_found(&line_of(
        &rig,
        &mira,
        "project",
        &stranger.lines[1].id
    )));
    // Nor does the stranger's journal answer for a reply id of Mira's journal, whoever asks.
    assert_eq!(
        line_of(&rig, &crew("ada"), "project", &stranger.lines[1].id)["outcome"],
        "found"
    );
    assert!(not_found(&line_of(
        &rig,
        &crew("ada"),
        "project",
        &held.lines[1].id
    )));
}

#[tokio::test]
async fn only_a_members_write_the_owner_made_seats_an_agent_in_the_index() {
    let rig = rig();
    let m = meeting(&rig, "captain", "project", &["mira"]).await;
    let own = m.lines[1].id.as_str();
    let members = members_of(&["mira", "ada"]);
    // Refused writes move nothing: not an owner, an unknown field in the event, a stale version.
    let (denied, _) = post_as(
        &rig,
        access("intruder", false),
        "project",
        0,
        members.clone(),
    )
    .await;
    assert_eq!(denied, 403);
    let unknown = json!({ "type": "members", "members": [agent("mira")], "prompt": "x" });
    let (bad, _) = post_as(&rig, access("intruder", true), "project", 0, unknown).await;
    assert_eq!(bad, 422);
    meeting(&rig, "other", "project", &["ada"]).await;
    let (stale, _) = post_as(&rig, access("other", true), "project", 0, members).await;
    assert_eq!(stale, 409);
    assert_eq!(
        line_of(&rig, &crew("mira"), "project", own)["outcome"],
        "found"
    );
    // The journal that holds an agent knows it; a journal that does not hold it does not.
    assert!(not_found(&line_of(&rig, &crew("ada"), "project", own)));
}

#[tokio::test]
async fn the_index_only_speeds_up_the_search_an_agent_the_journal_no_longer_holds_is_told_nothing()
{
    let rig = rig();
    let m = meeting(&rig, "captain", "project", &["mira", "ada"]).await;
    let own = m.lines[1].id.as_str();
    assert_eq!(
        line_of(&rig, &crew("mira"), "project", own)["outcome"],
        "found"
    );
    write(&rig, "captain", "project", 2, members_of(&["ada"])).await;
    assert!(not_found(&line_of(&rig, &crew("mira"), "project", own)));
    // An entry left behind (a failed removal, a hand-made file) names the journal again: nothing is opened by it,
    // because the journal itself is asked whether the agent is a member of some meeting now.
    let owner = format!("{:x}", Sha256::digest(b"captain"));
    let entry = format!("team-log/index/{:x}.json", Sha256::digest(b"mira"));
    rig.store
        .write_json(&entry, &json!({ "owners": [owner] }))
        .unwrap();
    assert!(not_found(&line_of(&rig, &crew("mira"), "project", own)));
    // A member of any meeting of the journal is enough, whichever meeting the reply is in.
    let other = meeting(&rig, "captain", "task/a", &["mira"]).await;
    assert_eq!(
        line_of(&rig, &crew("mira"), "task/a", &other.lines[1].id)["outcome"],
        "found"
    );
    assert_eq!(
        line_of(&rig, &crew("mira"), "project", own)["outcome"],
        "found"
    );
}
