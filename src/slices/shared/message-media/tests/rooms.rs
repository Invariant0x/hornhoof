//! MEDIA delivery 3: who receives the file of a department's group or of a meeting, and when.
use super::super::operations::{attach, confirm, delivered, export};
use super::letters::person;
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
async fn a_meeting_file_goes_only_to_the_agent_whose_own_reply_the_letter_answers() {
    let room = room();
    let id = picture_in(&room, "meeting:project").await;
    let id = id.as_str();
    // Lev is no longer in the meeting; a reply of Lev for Mira; no such reply; a letter that is no meeting letter.
    room.world.borrow_mut().members[0].1 = vec!["mira"];
    assert!(refused_as(
        &m_attach(&room, "project", 0x12, "lev", id),
        "invalid_thread"
    ));
    room.world.borrow_mut().members[0].1 = vec!["mira", "lev"];
    assert!(refused_as(
        &m_attach(&room, "project", 0x12, "mira", id),
        "invalid_thread"
    ));
    assert!(refused_as(
        &m_attach(&room, "project", 0x99, "mira", id),
        "invalid_thread"
    ));
    let plain = json!({ "thread": "meeting:project", "letter": hex(0x11), "recipient": "mira", "files": file(id) });
    assert!(refused_as(
        &run(attach, &room, &captain(), plain),
        "invalid_thread"
    ));
    let nobody = json!({ "thread": "meeting:project", "letter": format!("meeting_{}", hex(0x11)), "files": file(id) });
    assert!(refused_as(
        &run(attach, &room, &captain(), nobody),
        "invalid_thread"
    ));
    assert!(
        record(&room, "meeting-project", id)
            .get("attachedTo")
            .is_none()
    );
    let ok = m_attach(&room, "project", 0x11, "mira", id);
    assert_eq!(ok["outcome"], "attached");
    assert_eq!(ok["files"][0]["name"], "фото.png");
    // Team-log is asked as the signed-in owner, with the scope and the reply and nothing else.
    let world = room.world.borrow();
    let lines = world.asked_of("meeting_line");
    assert!(lines.len() >= 3);
    for (who, owner, _, input) in lines {
        assert_eq!(
            (who.as_str(), owner.as_str()),
            ("captain", "shared/team-log")
        );
        let mut keys: Vec<&str> = input
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(keys, ["reply", "scope"]);
    }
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
        assert!(refused_as(&got(&room, agent, id), "not_yours"), "{agent}");
    }
    // The letter to Mira was written, the one to Lev was not: Mira gets the bytes, Lev nothing.
    assert_eq!(g_confirm(&room, "g1-mira", "mira", id)["ids"], json!([id]));
    let out = got(&room, "mira", id);
    assert!(gets_it(&out));
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(out["data"].as_str().unwrap())
        .unwrap();
    assert_eq!(bytes, PNG);
    assert!(refused_as(&got(&room, "lev", id), "not_yours"));
    assert_eq!(g_release(&room, "g1-lev", "lev", id)["ids"], json!([id]));
    // Lev's letter let go; the file stays sent (not a draft, not swept), and a late confirm for Lev changes nothing.
    assert_eq!(
        delete_draft(&room, "group:ops", id).await,
        StatusCode::CONFLICT
    );
    assert_eq!(store::sweep_now(&room.rig.store, u64::MAX), 0);
    assert_eq!(g_confirm(&room, "g1-lev", "lev", id)["ids"], json!([]));
    assert!(refused_as(&got(&room, "lev", id), "not_yours"));
    assert!(gets_it(&got(&room, "mira", id)));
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
async fn a_meeting_file_stops_with_the_letter_that_was_not_written() {
    let room = room();
    let id = picture_in(&room, "meeting:project").await;
    let id = id.as_str();
    assert_eq!(
        m_attach(&room, "project", 0x11, "mira", id)["outcome"],
        "attached"
    );
    assert_eq!(
        m_attach(&room, "project", 0x12, "lev", id)["outcome"],
        "attached"
    );
    assert!(refused_as(&got(&room, "mira", id), "not_yours"));
    assert_eq!(
        m_confirm(&room, "project", 0x11, "mira", id)["ids"],
        json!([id])
    );
    assert_eq!(
        m_release(&room, "project", 0x12, "lev", id)["ids"],
        json!([id])
    );
    assert!(gets_it(&got(&room, "mira", id)));
    assert!(refused_as(&got(&room, "lev", id), "not_yours"));
    assert_eq!(
        delete_draft(&room, "meeting:project", id).await,
        StatusCode::CONFLICT
    );
    // The letter of one reply does not confirm the file for another reply of the same agent.
    assert_eq!(
        m_confirm(&room, "project", 0x13, "mira", id)["ids"],
        json!([])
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
        assert!(gets_it(&got(&room, agent, id)), "{agent}");
    }
    room.world.borrow_mut().roster[0].1 = vec!["mira"];
    assert!(refused_as(&got(&room, "lev", id), "not_yours"));
    assert!(gets_it(&got(&room, "mira", id)));
    // Who is in the department decides now, as asked of the agent: back in, the same file is his again.
    room.world.borrow_mut().roster[0].1 = vec!["mira", "lev"];
    assert!(gets_it(&got(&room, "lev", id)));
    room.world.borrow_mut().roster.clear();
    assert!(refused_as(&got(&room, "mira", id), "not_yours"));
    let world = room.world.borrow();
    let asked_as_agent = world.asked_of("roster").iter().any(|a| a.0 == "crew:lev");
    assert!(asked_as_agent);
}

#[tokio::test]
async fn an_agent_excluded_from_a_meeting_after_the_letter_gets_nothing_more_and_the_others_still_do()
 {
    let room = room();
    let id = picture_in(&room, "meeting:project").await;
    let id = id.as_str();
    for (agent, reply) in [("mira", 0x11), ("lev", 0x12)] {
        m_attach(&room, "project", reply, agent, id);
        m_confirm(&room, "project", reply, agent, id);
        assert!(gets_it(&got(&room, agent, id)), "{agent}");
    }
    // Team-log was asked as the agent, for the agent's own reply of this scope, and nothing else.
    {
        let world = room.world.borrow();
        let asked = world.asked_of("meeting_line");
        let mine = asked
            .iter()
            .find(|a| a.0 == "crew:lev")
            .expect("asked as lev");
        assert_eq!(mine.3, json!({ "scope": "project", "reply": hex(0x12) }));
    }
    room.world.borrow_mut().members[0].1 = vec!["mira"];
    assert!(refused_as(&got(&room, "lev", id), "not_yours"));
    assert!(gets_it(&got(&room, "mira", id)));
}

#[tokio::test]
async fn a_meeting_file_is_refused_when_the_reply_is_no_longer_the_agents_answer_to_the_captains_line()
 {
    let room = room();
    let id = picture_in(&room, "meeting:project").await;
    let id = id.as_str();
    m_attach(&room, "project", 0x11, "mira", id);
    m_confirm(&room, "project", 0x11, "mira", id);
    assert!(gets_it(&got(&room, "mira", id)));
    // The reply now answers another line of the captain: it is not the line the file was sent with.
    room.world.borrow_mut().replies[0].parent = hex(0xa2);
    assert!(refused_as(&got(&room, "mira", id), "not_yours"));
    room.world.borrow_mut().replies[0].parent = hex(0xa1);
    assert!(gets_it(&got(&room, "mira", id)));
    // The letter is another agent's, or the reply is gone from the journal.
    room.world.borrow_mut().replies[0].author = "lev".into();
    assert!(refused_as(&got(&room, "mira", id), "not_yours"));
    room.world.borrow_mut().replies[0].author = "mira".into();
    let gone = room.world.borrow_mut().replies.remove(0);
    assert!(refused_as(&got(&room, "mira", id), "not_yours"));
    room.world.borrow_mut().replies.insert(0, gone);
    assert!(gets_it(&got(&room, "mira", id)));
}

#[tokio::test]
async fn a_draft_of_another_conversation_is_never_taken_into_a_group_or_a_meeting() {
    let room = room();
    let in_task = picture_in(&room, "meeting:task%2Fb").await;
    let in_dev = picture_in(&room, "group:dev").await;
    let in_ops = picture_in(&room, "group:ops").await;
    let in_project = picture_in(&room, "meeting:project").await;
    let in_direct = picture_in(&room, "direct:mira").await;
    assert!(refused_as(
        &m_attach(&room, "project", 0x11, "mira", &in_task),
        "media_not_found"
    ));
    assert!(refused_as(
        &g_attach(&room, "L1", "g1", "mira", &in_dev),
        "media_not_found"
    ));
    assert!(refused_as(
        &g_attach(&room, "L1", "g1", "mira", &in_direct),
        "media_not_found"
    ));
    assert!(refused_as(
        &m_attach(&room, "project", 0x11, "mira", &in_ops),
        "media_not_found"
    ));
    let direct = |id: &str| json!({ "thread": "direct:mira", "letter": "d1", "files": file(id) });
    for id in [&in_ops, &in_project, &in_task] {
        assert!(refused_as(
            &run(attach, &room, &captain(), direct(id)),
            "media_not_found"
        ));
    }
    // A meeting of another task is its own conversation: the drafts there are for its own members.
    assert!(refused_as(
        &m_attach(&room, "task/b", 0x21, "ada", &in_project),
        "media_not_found"
    ));
    assert_eq!(
        m_attach(&room, "task/b", 0x21, "ada", &in_task)["outcome"],
        "attached"
    );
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
    assert!(gets_it(&got(&room, "ada", &in_dev)));
    // Another agent's file of another group; the owner; a person named like the agent.
    assert!(refused_as(&got(&room, "mira", &in_dev), "not_yours"));
    assert!(refused_as(&got(&room, "ada", &in_ops), "not_yours"));
    let input = json!({ "thread": "direct:mira", "id": in_ops });
    for who in [captain(), person("mira", false)] {
        assert_ne!(
            run(export, &room, &who, input.clone())["outcome"],
            "exported",
            "{}",
            who.id
        );
    }
    // A room is not asked for by its own address: the agent's line asks as before, in its direct thread.
    for thread in ["group:ops", "meeting:project"] {
        let out = run(
            export,
            &room,
            &crew("mira"),
            json!({ "thread": thread, "id": in_ops }),
        );
        assert!(refused_as(&out, "invalid_thread"), "{thread}");
    }
}

#[tokio::test]
async fn one_file_belongs_to_one_line_of_the_group_and_one_line_of_the_meeting() {
    let room = room();
    let id = picture_in(&room, "group:ops").await;
    assert_eq!(
        g_attach(&room, "L1", "g1", "mira", &id)["outcome"],
        "attached"
    );
    let other_line = g_attach(&room, "L2", "g2", "lev", &id);
    assert_eq!(other_line["reason"], "already_attached");
    let in_meeting = picture_in(&room, "meeting:project").await;
    assert_eq!(
        m_attach(&room, "project", 0x11, "mira", &in_meeting)["outcome"],
        "attached"
    );
    // Reply 13 answers the captain's other line: the same file cannot be sent with it.
    let other = m_attach(&room, "project", 0x13, "mira", &in_meeting);
    assert_eq!(other["reason"], "already_attached");
    // Reply 12 answers the same line as 11: the same file goes to Lev too.
    assert_eq!(
        m_attach(&room, "project", 0x12, "lev", &in_meeting)["outcome"],
        "attached"
    );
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
    assert!(gets_it(&got(&room, "mira", id)) && gets_it(&got(&room, "lev", id)));
    // The same for a meeting.
    let m = picture_in(&room, "meeting:project").await;
    let m = m.as_str();
    for _ in 0..2 {
        m_attach(&room, "project", 0x11, "mira", m);
        m_confirm(&room, "project", 0x11, "mira", m);
    }
    let rec = record(&room, "meeting-project", m);
    assert_eq!(rec["recipients"].as_array().map(Vec::len), Some(1));
    assert_eq!(rec["confirmed"].as_array().map(Vec::len), Some(1));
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
    assert!(gets_it(&got(&room, "mira", &picture)));
    let out = got(&room, "mira", &voice);
    assert_eq!(out["outcome"], "exported");
    assert_eq!(out["type"], "audio/ogg");
    assert_ne!(got(&room, "lev", &picture)["outcome"], "exported");
    let told =
        json!({ "thread": "direct:mira", "id": picture, "cli": "claude", "outcome": "received" });
    assert_eq!(
        run(delivered, &room, &crew("mira"), told)["outcome"],
        "recorded"
    );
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
        assert!(!gets_it(&got(&room, "lev", &id)));
        let commit =
            json!({ "thread": thread, "letter": "result-1", "recipient": "lev", "ids": [&id] });
        assert_eq!(run(confirm, &room, &sender, commit)["ids"], json!([&id]));
        assert!(gets_it(&got(&room, "lev", &id)));
        assert!(!gets_it(&got(&room, "ada", &id)));
    }
}
