//! Regression tests for audit findings in shared/telegram.

use super::*;
use axum::http::Method;
use serde_json::json;
use std::sync::atomic::Ordering;

#[tokio::test]
async fn disconnect_resets_status_lacking_still_in_and_clears_overflow_and_inflight() {
    let w = world();
    w.engine.set_status("token_revoked");
    *w.engine.lacking.lock().unwrap() = Some("no_supergroup");
    *w.engine.still_in.lock().unwrap() = vec!["eve".into()];
    w.engine
        .change(|s| {
            s.inflight.insert("out-1".into(), (500, 0));
            s.overflow.push(500);
        })
        .unwrap();
    let app = routes(Arc::clone(&w.engine));
    let (code, body) = call(&app, Method::DELETE, "/bot", None, "cap", true).await;
    assert_eq!(code, 200, "{body}");
    assert_eq!(w.engine.status(), "idle");
    assert_eq!(*w.engine.lacking.lock().unwrap(), None);
    assert!(w.engine.still_in.lock().unwrap().is_empty());
    let state = w.state();
    assert!(state.inflight.is_empty());
    assert!(state.overflow.is_empty());
}

#[tokio::test]
async fn nick_returns_503_when_holder_account_lookup_fails() {
    struct FlakyDir(Arc<FakeDir>);
    impl Directory for FlakyDir {
        fn agents(&self) -> Option<Vec<Agent>> {
            self.0.agents()
        }
        fn account(&self, member: &str) -> Option<Option<(String, bool)>> {
            if member == "eve" {
                return None;
            }
            Some(Some((member.to_owned(), member == "cap")))
        }
        fn may_reach(&self, member: &str, agent: &str) -> Option<bool> {
            self.0.may_reach(member, agent)
        }
        fn reachable(&self, member: &str) -> Option<Reach> {
            self.0.reachable(member)
        }
    }
    let w = world();
    let dir = Arc::new(FlakyDir(Arc::clone(&w.dir)));
    let bot = Arc::clone(&w.bot);
    let clock = Arc::clone(&w.clock);
    let paused = Arc::clone(&w.paused);
    let engine = Engine::new(Parts {
        keep: w.keep.clone(),
        bots: Arc::new(move |_| Arc::new(BotRef(Arc::clone(&bot))) as Arc<dyn BotApi>),
        directory: dir,
        receive: attachments(&w.brought),
        carry: files(),
        clock: Arc::new(move || clock.load(Ordering::SeqCst)),
        paused: Arc::new(move || paused.load(Ordering::SeqCst)),
    })
    .unwrap();
    engine
        .change(|s| {
            s.set_bot(BOT, "hornbot");
            s.set_nick(
                "eve",
                Nick {
                    nick: "shared_nick".into(),
                    name: "eve".into(),
                    owner: false,
                },
            );
        })
        .unwrap();
    let app = routes(engine);
    let (code, body) = call(
        &app,
        Method::PUT,
        "/nick/oz",
        Some(json!({"nick": "shared_nick"})),
        "cap",
        true,
    )
    .await;
    assert_eq!(code, 503, "{body}");
    assert_eq!(body["error"], "membership_unavailable");
}

#[tokio::test]
async fn turn_out_uses_live_owner_preserves_still_in_on_transient_errors_and_guards_mark() {
    // (a) Demoted former owner is removed via banChatMember when not the group creator.
    let w = world();
    w.link("cap", 1);
    w.group(-100, "group:eng", &[1]);
    w.engine
        .change(|s| s.groups.get_mut("-100").unwrap().added_by = Some(999))
        .unwrap();
    w.dir
        .people
        .lock()
        .unwrap()
        .insert("cap".into(), person(false, false));
    press(&w).await;
    assert_eq!(
        w.bot.of("banChatMember"),
        [json!({"chat_id": -100, "user_id": 1})]
    );

    // (b) Transient 500 or missing directory lookup preserves existing still_in entries.
    let w = world();
    a_supergroup_of_the_owner(&w);
    w.link("eve", 2);
    w.bot.members.lock().unwrap().extend([1, 2]);
    press(&w).await;
    w.dir
        .people
        .lock()
        .unwrap()
        .insert("eve".into(), person(false, false));
    *w.engine.still_in.lock().unwrap() = vec!["eve".into()];
    w.bot.fail("banChatMember", Some(500), "server error", None);
    press(&w).await;
    assert_eq!(*w.engine.still_in.lock().unwrap(), ["eve"]);
    w.dir.no_person.store(true, Ordering::SeqCst);
    press(&w).await;
    assert_eq!(*w.engine.still_in.lock().unwrap(), ["eve"]);

    // (c) Account telegram_id change during banChatMember prevents marking the new link out.
    let w = world();
    a_supergroup_of_the_owner(&w);
    w.link("eve", 2);
    w.bot.members.lock().unwrap().extend([1, 2]);
    press(&w).await;
    w.dir
        .people
        .lock()
        .unwrap()
        .insert("eve".into(), person(false, false));
    let engine = Arc::clone(&w.engine);
    w.bot.meanwhile("banChatMember", move || {
        let _ = engine.change(|s| {
            s.links.get_mut("eve").unwrap().telegram_id = 3;
        });
    });
    press(&w).await;
    assert!(!w.state().links["eve"].out);
    assert_eq!(w.state().links["eve"].telegram_id, 3);
}

#[tokio::test]
async fn common_chat_prunes_removed_department_topic_with_thread_id() {
    let w = world();
    a_supergroup_of_the_owner(&w);
    w.group(-100, "group:old", &[1]);
    w.group(-100, "group:eng", &[1]);
    w.engine
        .change(|s| {
            s.outgoing.push(super::super::model::Outgoing {
                id: "old-1".into(),
                conversation: "group:old".into(),
                chat_id: -100,
                text: "stale".into(),
                ..Default::default()
            });
            s.carry_line("-100/group:old", "l-old");
        })
        .unwrap();
    assert_eq!(press(&w).await, Value::Null);
    let state = w.state();
    assert!(!state.groups["-100"].topics.contains_key("group:old"));
    assert!(state.outgoing.iter().all(|o| o.conversation != "group:old"));
    assert!(!state.carried.contains_key("-100/group:old"));
    w.run().await;
    assert!(w.company.calls_to("groups/old/feed").is_empty());
}

fn photo_update(update_id: i64, from: i64) -> Value {
    json!({"update_id": update_id, "message": {
        "message_id": update_id, "chat": {"id": from, "type": "private"},
        "from": {"id": from, "is_bot": false, "first_name": "Name"},
        "caption": "look",
        "photo": [{"file_id": "f1", "file_unique_id": "u1", "width": 90, "height": 90}],
    }})
}

#[tokio::test]
async fn compose_rechecks_revocation_and_pause_and_other_chat_continues_on_deferred_file() {
    // Revoked during getFile: not sent to inbox and dropped with notice.
    let w = world();
    w.link("eve", 501);
    let dir = Arc::clone(&w.dir);
    w.bot.meanwhile("getFile", move || {
        dir.people
            .lock()
            .unwrap()
            .insert("eve".into(), person(false, false));
    });
    w.feed(vec![photo_update(1, 501)]).await;
    w.engine.work_once().await;
    assert!(w.company.calls_to("/send").is_empty());
    assert!(w.state().incoming.is_empty());
    assert_eq!(w.bot.sent().len(), 1);

    // Paused during getFile: not sent to inbox and stays queued.
    let w = world();
    w.link("cap", 500);
    let paused = Arc::clone(&w.paused);
    w.bot.meanwhile("getFile", move || {
        paused.store(true, Ordering::SeqCst);
    });
    w.feed(vec![photo_update(1, 500)]).await;
    w.engine.work_once().await;
    assert!(w.company.calls_to("/send").is_empty());
    assert_eq!(w.state().incoming.len(), 1);

    // Deferred file in chat A does not stop chat B in the same round.
    let w = world();
    w.link("eve", 501);
    w.link("oz", 502);
    w.bot.fail("getFile", Some(500), "temp error", None);
    w.feed(vec![photo_update(1, 501), private(2, 502, "hello")])
        .await;
    w.engine.work_once().await;
    assert_eq!(w.company.calls_to("/send").len(), 1);
    assert_eq!(w.state().incoming.len(), 1);
    assert_eq!(w.state().incoming[0].update_id, 1);
}

#[tokio::test]
async fn feed_once_ignores_late_response_after_disconnect_and_reconnect() {
    struct SwappingCompany {
        keep: Arc<MemKeep>,
    }
    impl Company for SwappingCompany {
        fn ask<'a>(
            &'a self,
            _person: Principal,
            _owner: &'static str,
            _method: Method,
            sub: String,
            _body: Option<Value>,
        ) -> Fut<'a, Result<(u16, Value), ()>> {
            Box::pin(async move {
                if sub == "groups/eng/feed" {
                    let _ = self.keep.set_token(None);
                    let _ = self
                        .keep
                        .set_token(Some("654321:NEWdefGHIjklMNOpqrSTUvwxYZ0123456789"));
                    let line = feed_line("l1", "late", app_core::relay::LineAuthor::Agent("ada"));
                    return Ok((200, json!({"messages": [line], "cursor": "c1"})));
                }
                Ok((404, json!({})))
            })
        }
    }
    let keep = Arc::new(MemKeep::default());
    let bot = Arc::new(FakeBot::default());
    let dir = Arc::new(FakeDir::default());
    *dir.agents.lock().unwrap() = vec![agent("mira"), agent("ada")];
    *dir.people.lock().unwrap() = BTreeMap::from([("cap".into(), person(true, true))]);
    let clock = Arc::new(AtomicU64::new(1_000_000));
    let paused = Arc::new(AtomicBool::new(false));
    let b = Arc::clone(&bot);
    let c = Arc::clone(&clock);
    let p = Arc::clone(&paused);
    let engine = Engine::new(Parts {
        keep: keep.clone(),
        bots: Arc::new(move |_| Arc::new(BotRef(Arc::clone(&b))) as Arc<dyn BotApi>),
        directory: dir,
        receive: attachments(&Brought::default()),
        carry: files(),
        clock: Arc::new(move || c.load(Ordering::SeqCst)),
        paused: Arc::new(move || p.load(Ordering::SeqCst)),
    })
    .unwrap();
    keep.set_token(Some(TOKEN)).unwrap();
    engine.attach(Arc::new(SwappingCompany { keep }));
    engine
        .change(|s| {
            s.set_bot(BOT, "hornbot");
            s.set_nick(
                "cap",
                Nick {
                    nick: "n_cap".into(),
                    name: "cap".into(),
                    owner: true,
                },
            );
            s.bind("n_cap", 1, 1_000_000);
            let g = s.groups.entry("-100".into()).or_default();
            let t = g.topics.entry("group:eng".into()).or_default();
            t.thread_id = Some(77);
            t.feed_started = true;
        })
        .unwrap();
    engine.brought.store(1_000_000, Ordering::Relaxed);
    engine.heard_at.store(1_000_000, Ordering::Relaxed);
    engine.work_once().await;
    let state = engine.read(Clone::clone).unwrap();
    assert!(state.outgoing.is_empty());
    assert_eq!(state.groups["-100"].topics["group:eng"].after, None);
}

#[tokio::test]
async fn typing_in_lounge_omits_general_thread_id() {
    let w = world();
    w.link("cap", 1);
    w.group(-100, "group:crew", &[1]);
    w.engine
        .change(|s| {
            s.groups
                .get_mut("-100")
                .unwrap()
                .topics
                .get_mut("group:crew")
                .unwrap()
                .thread_id = Some(1);
        })
        .unwrap();
    w.company.respond(|m, sub, body| {
        if sub == "groups/crew/feed" {
            return Ok((
                200,
                json!({"messages": [], "cursor": "c0", "writing": ["ada"]}),
            ));
        }
        default_company(m, sub, body)
    });
    w.engine.brought.store(w.now(), Ordering::Relaxed);
    w.engine.heard_at.store(w.now(), Ordering::Relaxed);
    w.engine.work_once().await;
    let typed = w.bot.of("sendChatAction");
    assert_eq!(typed.len(), 1, "{typed:?}");
    assert_eq!(typed[0]["chat_id"], -100);
    assert!(typed[0].get("message_thread_id").is_none(), "{typed:?}");
}

#[tokio::test]
async fn greet_does_not_attach_choose_group_button_to_unrelated_message_when_notices_full() {
    let w = world();
    w.link("cap", 1);
    w.engine
        .change(|s| {
            for i in 0..super::super::model::MAX_NOTICES {
                s.outgoing.push(super::super::model::Outgoing {
                    id: format!("n-{i}"),
                    conversation: "notice".into(),
                    chat_id: 1,
                    text: "existing".into(),
                    ..Default::default()
                });
            }
        })
        .unwrap();
    w.feed(vec![private(1, 1, "/start")]).await;
    w.engine.brought.store(w.now(), Ordering::Relaxed);
    w.engine.work_once().await;
    assert!(w.state().outgoing.iter().all(|o| o.button.is_empty()));
    assert!(w.bot.sent().iter().all(|m| m.get("reply_markup").is_none()));
}

#[tokio::test]
async fn reaction_to_second_piece_of_long_answer_strips_author_line() {
    let w = world();
    w.link("cap", 500);
    w.engine
        .change(|s| {
            s.outgoing.push(super::super::model::Outgoing {
                id: "long-1".into(),
                member_id: Some("cap".into()),
                agent_id: Some("mira".into()),
                conversation: "direct:mira".into(),
                chat_id: 500,
                text: format!("Agent mira\n{}", "a".repeat(5000)),
                bold: 10,
                ..Default::default()
            });
        })
        .unwrap();
    w.engine.send_ready().await;
    w.advance(1_000);
    w.engine.send_ready().await;
    assert_eq!(w.bot.sent().len(), 2);
    let replies = w.state().replies;
    assert_eq!(replies.len(), 2);
    assert!(replies[1].signed);
    let second_id = replies[1].message_id;
    let react = json!({"update_id": 2, "message_reaction": {
        "chat": {"id": 500, "type": "private"}, "message_id": second_id,
        "user": {"id": 500, "first_name": "Name"}, "old_reaction": [],
        "new_reaction": [{"type": "emoji", "emoji": "👍"}],
    }});
    w.feed(vec![react]).await;
    let incoming = &w.state().incoming[0].text;
    assert!(incoming.contains("👍"), "{incoming}");
    assert!(!incoming.contains("Agent mira"), "{incoming}");
}

#[tokio::test]
async fn stranger_gets_answered_after_storage_recovers() {
    let w = world();
    w.feed(vec![private(1, 777, "hi")]).await;
    w.keep.broken.store(true, Ordering::SeqCst);
    w.engine.brought.store(w.now(), Ordering::Relaxed);
    w.engine.work_once().await;
    assert_eq!(w.state().incoming.len(), 1);
    w.keep.broken.store(false, Ordering::SeqCst);
    w.run().await;
    assert!(w.state().incoming.is_empty());
    assert_eq!(w.bot.sent().len(), 1);
}

#[test]
fn chat_shared_without_chat_id_is_ignored() {
    let update = json!({
        "update_id": 10,
        "message": {
            "message_id": 1,
            "from": {"id": 1},
            "chat": {"id": 1, "type": "private"},
            "chat_shared": {"request_id": 1, "title": "NoId"},
        }
    });
    assert!(parse_update(&update, BOT).is_none());
}
