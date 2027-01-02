//! MEDIA delivery 3: who receives the file of a department's group, and when.
use super::super::operations::{attach, confirm};
use super::letters::{gets, person};
use super::rooms_world::*;
use super::*;
use serde_json::json;

#[tokio::test]
async fn a_group_file_goes_only_to_an_agent_who_is_in_that_department_now() {
    let room = room();
    let id = picture_in(&room, "group:ops").await;
    let id = id.as_str();
    // Not in the department, no one named, not the owner: nothing is bound.
    assert!(refused_as(
        &g_attach(&room, "L1", "g1", "ada", id),
        "invalid_thread"
    ));
    let nobody = json!({ "thread": "group:ops", "letter": "g1", "line": "L1", "files": file(id) });
    assert!(refused_as(
        &run(attach, &room, &captain(), nobody),
        "invalid_thread"
    ));
    let agent = json!({ "thread": "group:ops", "letter": "g1", "line": "L1", "recipient": "mira", "files": file(id) });
    assert_eq!(
        run(attach, &room, &crew("mira"), agent)["error"],
        "Forbidden"
    );
    // The department is gone from the roster: the same call is refused.
    let kept = room.world.borrow().roster.clone();
    room.world.borrow_mut().roster.clear();
    assert!(refused_as(
        &g_attach(&room, "L1", "g1", "mira", id),
        "invalid_thread"
    ));
    room.world.borrow_mut().roster = kept;
    // None of that bound it: it is still a draft, and the roster was asked as the owner.
    assert!(record(&room, "group-ops", id).get("attachedTo").is_none());
    assert_eq!(
        delete_draft(&room, "group:ops", id).await,
        StatusCode::NO_CONTENT
    );
    let again = picture_in(&room, "group:ops").await;
    assert_eq!(
        g_attach(&room, "L1", "g1", "mira", &again)["outcome"],
        "attached"
    );
    let world = room.world.borrow();
    let rosters = world.asked_of("roster");
    assert!(
        !rosters.is_empty()
            && rosters
                .iter()
                .all(|a| a.0 == "captain" && a.1 == "shared/departments")
    );
}

#[tokio::test]
async fn a_group_file_is_sent_only_to_those_whose_letter_was_written_and_a_file_nobody_got_is_a_draft_again()
 {
    let room = room();
    let id = picture_in(&room, "group:ops").await;
    let id = id.as_str();
    assert_eq!(
        g_attach(&room, "L1", "g1-mira", "mira", id)["outcome"],
        "attached"
    );
    assert_eq!(
        g_attach(&room, "L1", "g1-lev", "lev", id)["outcome"],
        "attached"
    );
    // Nothing is sent before a letter is written.
    for agent in ["mira", "lev"] {
        assert!(!gets(&room.rig, agent, id), "{agent}");
    }
    // The letter to Mira was written, the one to Lev was not: Mira gets the file, Lev nothing.
    assert_eq!(g_confirm(&room, "g1-mira", "mira", id)["ids"], json!([id]));
    assert!(gets(&room.rig, "mira", id));
    assert!(!gets(&room.rig, "lev", id));
    assert_eq!(g_release(&room, "g1-lev", "lev", id)["ids"], json!([id]));
    // Lev's letter let go; the file stays sent (not a draft, not swept), and a late confirm for Lev changes nothing.
    assert_eq!(
        delete_draft(&room, "group:ops", id).await,
        StatusCode::CONFLICT
    );
    assert_eq!(store::sweep_now(&room.rig.store, u64::MAX), 0);
    assert_eq!(g_confirm(&room, "g1-lev", "lev", id)["ids"], json!([]));
    assert!(!gets(&room.rig, "lev", id));
    assert!(gets(&room.rig, "mira", id));
    // A file whose every letter let go is a draft again.
    let other = picture_in(&room, "group:ops").await;
    assert_eq!(
        g_attach(&room, "L2", "g2-mira", "mira", &other)["outcome"],
        "attached"
    );
    assert_eq!(
        g_release(&room, "g2-mira", "mira", &other)["ids"],
        json!([other])
    );
    assert_eq!(
        delete_draft(&room, "group:ops", &other).await,
        StatusCode::NO_CONTENT
    );
}

#[tokio::test]
async fn a_group_agent_who_left_the_department_gets_nothing_more_and_the_others_still_do() {
    let room = room();
    let id = picture_in(&room, "group:ops").await;
    let id = id.as_str();
    for agent in ["mira", "lev"] {
        g_attach(&room, "L1", &format!("g1-{agent}"), agent, id);
        g_confirm(&room, &format!("g1-{agent}"), agent, id);
        assert!(gets(&room.rig, agent, id), "{agent}");
    }
    room.world.borrow_mut().roster[0].1 = vec!["mira"];
    assert!(!gets(&room.rig, "lev", id));
    assert!(gets(&room.rig, "mira", id));
    // Who is in the department decides now, as asked of the agent: back in, the same file is his again.
    room.world.borrow_mut().roster[0].1 = vec!["mira", "lev"];
    assert!(gets(&room.rig, "lev", id));
    room.world.borrow_mut().roster.clear();
    assert!(!gets(&room.rig, "mira", id));
    let world = room.world.borrow();
    let asked_as_agent = world.asked_of("roster").iter().any(|a| a.0 == "crew:lev");
    assert!(asked_as_agent);
}

#[tokio::test]
async fn a_draft_of_another_conversation_is_never_taken_into_a_group() {
    let room = room();
    let in_task = picture_in(&room, "meeting:task%2Fb").await;
    let in_dev = picture_in(&room, "group:dev").await;
    let in_ops = picture_in(&room, "group:ops").await;
    let in_direct = picture_in(&room, "direct:mira").await;
    for id in [&in_dev, &in_direct, &in_task] {
        assert!(refused_as(
            &g_attach(&room, "L1", "g1", "mira", id),
            "media_not_found"
        ));
    }
    let direct = |id: &str| json!({ "thread": "direct:mira", "letter": "d1", "files": file(id) });
    for id in [&in_ops, &in_task] {
        assert!(refused_as(
            &run(attach, &room, &captain(), direct(id)),
            "media_not_found"
        ));
    }
}

#[tokio::test]
async fn a_sent_file_reaches_nobody_outside_its_own_conversation() {
    let room = room();
    let in_ops = picture_in(&room, "group:ops").await;
    let in_dev = picture_in(&room, "group:dev").await;
    g_attach(&room, "L1", "g1", "mira", &in_ops);
    g_confirm(&room, "g1", "mira", &in_ops);
    let dev = json!({ "thread": "group:dev", "letter": "g9", "line": "L9", "recipient": "ada", "files": file(&in_dev) });
    run(attach, &room, &captain(), dev);
    let dev =
        json!({ "thread": "group:dev", "letter": "g9", "recipient": "ada", "ids": [&in_dev] });
    run(confirm, &room, &captain(), dev);
    assert!(gets(&room.rig, "ada", &in_dev));
    // Another agent's file of another group.
    assert!(!gets(&room.rig, "mira", &in_dev));
    assert!(!gets(&room.rig, "ada", &in_ops));
}

#[tokio::test]
async fn one_file_belongs_to_one_line_of_the_group() {
    let room = room();
    let id = picture_in(&room, "group:ops").await;
    assert_eq!(
        g_attach(&room, "L1", "g1", "mira", &id)["outcome"],
        "attached"
    );
    let other_line = g_attach(&room, "L2", "g2", "lev", &id);
    assert_eq!(other_line["reason"], "already_attached");
}

#[tokio::test]
async fn a_repeated_letter_is_the_same_answer_without_a_second_recipient_or_confirmation() {
    let room = room();
    let id = picture_in(&room, "group:ops").await;
    let id = id.as_str();
    let first = g_attach(&room, "L1", "g1", "mira", id);
    let again = g_attach(&room, "L1", "g1", "mira", id);
    assert_eq!(again["files"], first["files"]);
    assert_eq!(again["taken"], json!([]));
    assert_eq!(g_confirm(&room, "g1", "mira", id)["ids"], json!([id]));
    assert_eq!(g_confirm(&room, "g1", "mira", id)["ids"], json!([id]));
    let rec = record(&room, "group-ops", id);
    assert_eq!(rec["recipients"].as_array().map(Vec::len), Some(1));
    assert_eq!(rec["confirmed"].as_array().map(Vec::len), Some(1));
    // Another agent of the same line is one more, once.
    g_attach(&room, "L1", "g1-lev", "lev", id);
    g_attach(&room, "L1", "g1-lev", "lev", id);
    g_confirm(&room, "g1-lev", "lev", id);
    g_confirm(&room, "g1-lev", "lev", id);
    let rec = record(&room, "group-ops", id);
    assert_eq!(rec["recipients"].as_array().map(Vec::len), Some(2));
    assert_eq!(rec["confirmed"].as_array().map(Vec::len), Some(2));
    assert!(gets(&room.rig, "mira", id) && gets(&room.rig, "lev", id));
}

#[tokio::test]
async fn personal_dialogue_media_and_voice_work_as_before_and_ask_no_other_slice() {
    let room = room();
    let picture = picture_in(&room, "direct:mira").await;
    let voice = draft_in(
        &room,
        "direct:mira",
        "%D0%B3%D0%BE%D0%BB%D0%BE%D1%81.ogg",
        OGG,
        "audio/ogg",
    )
    .await;
    for (id, size) in [(&picture, PNG.len()), (&voice, OGG.len())] {
        let input = json!({ "thread": "direct:mira", "letter": "d1", "files": [{ "id": id, "size": size }] });
        assert_eq!(run(attach, &room, &captain(), input)["outcome"], "attached");
    }
    let both = json!({ "thread": "direct:mira", "letter": "d1", "ids": [&picture, &voice] });
    assert_eq!(
        run(confirm, &room, &captain(), both)["ids"],
        json!([picture, voice])
    );
    assert!(gets(&room.rig, "mira", &picture));
    assert!(gets(&room.rig, "mira", &voice));
    assert!(!gets(&room.rig, "lev", &picture));
    // A direct thread takes no recipient and no line; nobody else is asked about the conversation.
    assert!(room.world.borrow().asked.is_empty());
}

#[tokio::test]
async fn crew_and_custom_files_are_read_only_by_confirmed_recipients() {
    let room = room();
    for (thread, sender) in [
        ("group:crew", crew("mira")),
        ("group:crew", person("anna", false)),
        ("group:room-a", person("anna", false)),
    ] {
        let id = picture_in(&room, thread).await;
        let bind = json!({ "thread": thread, "letter": "result-1", "line": "g-1", "recipient": "lev", "files": file(&id) });
        assert_eq!(run(attach, &room, &sender, bind)["outcome"], "attached");
        assert!(!gets(&room.rig, "lev", &id));
        let commit =
            json!({ "thread": thread, "letter": "result-1", "recipient": "lev", "ids": [&id] });
        assert_eq!(run(confirm, &room, &sender, commit)["ids"], json!([&id]));
        assert!(gets(&room.rig, "lev", &id));
        assert!(!gets(&room.rig, "ada", &id));
    }
}

#[tokio::test]
async fn a_group_without_agents_keeps_the_file_of_its_letter() {
    let room = room();
    let id = picture_in(&room, "group:ops").await;
    let id = id.as_str();
    let nobody = json!({ "thread": "group:ops", "letter": "g1", "files": file(id) });
    assert_eq!(run(attach, &room, &captain(), nobody)["outcome"], "attached");
    let written = json!({ "thread": "group:ops", "letter": "g1", "ids": [id] });
    assert_eq!(run(confirm, &room, &captain(), written)["ids"], json!([id]));
    let rec = record(&room, "group-ops", id);
    assert_eq!(rec["attachedTo"], "g1");
    assert!(rec["pendingSinceMs"].is_null());
}
