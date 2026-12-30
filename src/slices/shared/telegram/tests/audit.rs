//! Regression tests for audit findings in shared/telegram.

use super::*;
use axum::http::Method;
use serde_json::json;

#[tokio::test]
async fn disconnect_resets_lacking_and_still_in() {
    let w = world();
    *w.engine.lacking.lock().unwrap() = Some("no_supergroup");
    *w.engine.still_in.lock().unwrap() = vec!["eve".into()];
    let app = routes(Arc::clone(&w.engine));
    let (code, body) = call(&app, Method::DELETE, "/bot", None, "cap", true).await;
    assert_eq!(code, 200, "{body}");
    assert_eq!(*w.engine.lacking.lock().unwrap(), None);
    assert!(w.engine.still_in.lock().unwrap().is_empty());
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
    let clock = Arc::clone(&w.clock);
    let paused = Arc::clone(&w.paused);
    let engine = Engine::new(Parts {
        keep: w.keep.clone(),
        core: w.core.way(),
        directory: dir,
        receive: w.media.receive(),
        carry: w.media.carry(),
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
    // (a) Demoted former owner is removed via remove_chat_member when not the group creator.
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
        w.bot.of("remove_chat_member"),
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
    w.bot.fail("remove_chat_member", Some(500));
    press(&w).await;
    assert_eq!(*w.engine.still_in.lock().unwrap(), ["eve"]);
    w.dir.no_person.store(true, Ordering::SeqCst);
    press(&w).await;
    assert_eq!(*w.engine.still_in.lock().unwrap(), ["eve"]);

    // (c) Account telegram_id change during remove_chat_member prevents marking the new link out.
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
    w.bot.meanwhile("remove_chat_member", move || {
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
    assert_eq!(press(&w).await, Value::Null);
    let state = w.state();
    assert!(!state.groups["-100"].topics.contains_key("group:old"));
}
