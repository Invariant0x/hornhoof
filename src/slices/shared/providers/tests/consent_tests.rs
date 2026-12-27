// F54/F45 contract 2 on a stand-in Antigravity TUI in tmux: after sign-in it stops on the consent
// screen until a person presses Enter on [Done]. No real CLI, account or network is involved.
// The screen text is the captain's report of the real one (key lines only).
use super::super::{
    Bridge, Shared, chat_answer, console,
    lane::{Cli, Lanes, NativeLane, Spec},
    mirror,
    profiles::Target,
    runtime::terminal,
};
use super::*;
use app_core::activity::{self, State};
use axum::{body::to_bytes, http::StatusCode};
use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf, sync::Arc};

const STAND_IN_TERMS: &str = r#"#!/usr/bin/python3
import os, json, time, tty
home = os.environ["HOME"]
def put(s): os.write(1, s.encode())
tty.setraw(0)
put("\x1b[?1049h\x1b[?2004h\x1b[H\x1b[2J")
if not os.path.exists(home + "/consented"):
    put("  Terms of Service & Data Use\r\n\r\n")
    put("  By continuing you agree to the Google Terms of Service.\r\n")
    put("  [x] Allow Google to use my data to help improve Google products\r\n\r\n")
    put("                                  [Previous]  [Done]\r\n\r\n")
    put("  plan · Gemini Neon · high\r\n")  # the status line stays at the bottom (fork-f02 reads it)
    seen = b""
    while b"\r" not in seen:
        seen += os.read(0, 65536)
    # Whatever pressed Enter here made the choice: recorded for the test to see who it was.
    open(home + "/consented", "w").write(seen.decode(errors="replace"))
    put("\x1b[H\x1b[2J")
put("\x1b[34mAntigravity (stand-in)\x1b[0m\r\n> ")
#AGY_JOURNAL#
buf = b""
count = 0
while True:
    data = os.read(0, 65536)
    if not data:
        break
    buf += data
    if b"\x1b[201~" in buf:
        os.write(1, b"\r\n[Pasted %s]" % os.urandom(3).hex().encode())
    while b"\x1b[200~" in buf and b"\x1b[201~" in buf and b"\r" in buf.split(b"\x1b[201~", 1)[1]:
        _, rest = buf.split(b"\x1b[200~", 1)
        body, tail = rest.split(b"\x1b[201~", 1)
        buf = tail.split(b"\r", 1)[1]
        count += 1
        open(home + "/requests", "w").write(str(count))
        agy_turn(body.decode().replace("\r", "\n"), "agy #%d" % count)
"#;

struct Rig {
    root: PathBuf,
    target: Target,
}
impl Rig {
    fn new(tag: &str) -> Self {
        // The lane asks the stored crew when it starts: the catalog must be installed in a test run alone.
        super::super::super::ensure_catalog();
        // A stand-in home the lane reaches only through a held folder (`session::grant_of`).
        let root = super::super::session::rig_root(&format!("{tag}-{}", std::process::id()));
        fs::create_dir_all(root.join("home")).unwrap();
        let bin = root.join("agy");
        let journal = super::super::lane::tests::AGY_JOURNAL;
        fs::write(&bin, STAND_IN_TERMS.replace("#AGY_JOURNAL#", journal)).unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        let target = Target {
            // A real profile id: ^p[0-9a-f]{1,39}$ (filters::runtime_profile_id); a rig's own, so two run at once.
            id: match tag {
                "consent" => "pf54c0",
                "consent-duty" => "pf54c2",
                _ => "pf54c1",
            }
            .into(),
            kind: "antigravity".into(),
            home: root.join("home"),
        };
        Rig { root, target }
    }
    fn spec(&self) -> Spec {
        Spec {
            cli: Cli::Antigravity,
            bin: self.root.join("agy"),
            lead: vec![],
            model: Some("gemini-3-pro".into()),
            effort: None,
        }
    }
    fn file(&self, name: &str) -> Option<String> {
        fs::read_to_string(self.target.home.join(name)).ok()
    }
}
impl Drop for Rig {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

async fn attach(app: &Shared, rig: &Rig) -> Value {
    let v = json!({"agentId":"mira","action":"attach","cols":100,"rows":30,"takeover":true,
        "expectedProfile": rig.target.id});
    mirror::handle_for(app, &rig.target, v).await.unwrap()
}

fn signal(agent: &str) -> Option<State> {
    activity::snapshot()
        .into_iter()
        .find(|s| s.agent == agent)
        .map(|s| s.state)
}

async fn press_enter_as_the_owner(lane: &NativeLane) {
    // What the owner's key in the real terminal (F66 input) does: one Enter on [Done].
    terminal::keys(lane, b"\r").await.unwrap();
}

#[tokio::test]
async fn the_consent_screen_waits_for_the_owner_and_the_line_comes_back_live_without_a_new_sign_in()
{
    let rig = Rig::new("consent");
    let app: Shared = Arc::new(Bridge {
        crew: mirror::test_crew(&rig.target.id, &["mira"]),
        ..Bridge::default()
    });
    let lanes: &Lanes = &app.lanes;
    // The lane starts: the CLI runs and is signed in; only the owner's decision is due.
    let (lane, fresh) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    assert!(fresh);
    let pid = lane.pid().await.unwrap();

    // Work is not pasted into the consent screen and nothing presses Enter on it.
    assert_eq!(
        lane.ask("привет").await.err().as_deref(),
        Some(OWNER_ACTION)
    );
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert_eq!(
        rig.file("consented"),
        None,
        "the server answered the owner's screen"
    );
    assert_eq!(rig.file("requests"), None);

    // The mirror tells the owner's action and keeps profile, agent and model.
    let a = attach(&app, &rig).await;
    assert_eq!(a["state"], "owner-action", "{a}");
    assert_eq!(
        a["ownerAction"],
        json!({"kind":"terms","provider":"antigravity"})
    );
    assert_eq!(
        (&a["profileId"], &a["agentId"], &a["kind"]),
        (&json!(rig.target.id), &json!("mira"), &json!("antigravity"))
    );

    // chat answers 409 owner_action_required, and the agent is waiting, not failed.
    let hub = console::Hub::default();
    let turn = hub.reserve(&rig.target.id, "consent-agent", None).unwrap();
    let error = lane.ask("ещё").await.unwrap_err();
    let reply = chat_answer(Err(error), &turn, "consent-agent", false, None);
    assert_eq!(reply.status(), StatusCode::CONFLICT);
    let body = to_bytes(reply.into_body(), 1024).await.unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap(),
        json!({"error":"owner_action_required","kind":"terms"})
    );
    assert_eq!(signal("consent-agent"), Some(State::Waiting));

    // The owner answers in the terminal; the screen goes and the line is live again.
    press_enter_as_the_owner(&lane).await;
    let mut live = Value::Null;
    for _ in 0..40 {
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        live = attach(&app, &rig).await;
        if live["state"] == "live" {
            break;
        }
    }
    assert_eq!(live["state"], "live", "{live}");
    assert!(live.get("ownerAction").is_none(), "{live}");
    assert_eq!(rig.file("consented").as_deref(), Some("\r"));

    // The same lane, process and session do the work: no new sign-in, no new lane.
    assert_eq!(lane.ask("привет").await.unwrap(), "agy #1");
    let (again, fresh) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    assert!(!fresh && Arc::ptr_eq(&again, &lane));
    assert_eq!(lane.pid().await, Some(pid));
    lanes.revoke_profile(&rig.target.id).await;
}

/// F45: at the project's threshold the CLI's own question is still answered; a prompt is not sent.
#[tokio::test]
async fn at_the_threshold_enter_still_answers_the_owners_screen() {
    let rig = Rig::new("consent-cap");
    let crew = json!({
        "members": [{"id": "mira", "kind": "agent", "subscriptionId": "s1"}],
        "subscriptions": [{"id": "s1", "machineId": "local", "profileId": rig.target.id, "cap": 50}]
    });
    let app: Shared = Arc::new(Bridge {
        crew: mirror::Crew(Arc::new(move || Some(crew.clone()))),
        ..Bridge::default()
    });
    let spent = json!({"available": true, "groups": [
        {"name": "Gemini models", "windows": [{"minutes": 300, "percent": 60.0, "reset": null}]}
    ]});
    app.limits.read(&rig.target.id, || async { spent }).await;
    let (lane, _) = app
        .lanes
        .ensure(&rig.target, "mira", rig.spec())
        .await
        .unwrap();
    assert_eq!(
        lane.ask("привет").await.err().as_deref(),
        Some(OWNER_ACTION)
    );
    let view = attach(&app, &rig).await;
    let enter = |seq: i64| {
        json!({"agentId": "mira", "action": "input", "connection": view["connection"], "seq": seq,
            "data": "\r", "expectedProfile": rig.target.id})
    };
    let typed = |v: Value| mirror::input_for(&app, &rig.target, v, mirror::Caller::Owner);

    typed(enter(1)).await.unwrap();
    for _ in 0..40 {
        if rig.file("consented").as_deref() == Some("\r") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert_eq!(rig.file("consented").as_deref(), Some("\r"));

    // The question is answered: the next Enter would send a prompt.
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    let refused = typed(enter(2)).await.unwrap_err();
    assert_eq!(refused.1, "subscription_cap");
    app.lanes.revoke_profile(&rig.target.id).await;
}

/// F73: the duty engineer reads the owner's screen and presses a key with no view of its own, so the view the
/// captain has open stays. Nothing but a single key goes this way.
#[tokio::test]
async fn the_duty_reads_the_screen_and_presses_a_key_without_a_view() {
    let rig = Rig::new("consent-duty");
    let app: Shared = Arc::new(Bridge {
        crew: mirror::test_crew(&rig.target.id, &["mira"]),
        ..Bridge::default()
    });
    let (lane, _) = app
        .lanes
        .ensure(&rig.target, "mira", rig.spec())
        .await
        .unwrap();
    assert_eq!(
        lane.ask("привет").await.err().as_deref(),
        Some(OWNER_ACTION)
    );
    let view = attach(&app, &rig).await;

    let ask = json!({"agentId": "mira", "action": "screen", "expectedProfile": rig.target.id});
    let seen = mirror::handle_for(&app, &rig.target, ask).await.unwrap();
    assert_eq!(seen["question"], "terms", "{seen}");
    assert!(
        seen["screen"]
            .as_str()
            .unwrap()
            .contains("Terms of Service"),
        "{seen}"
    );

    let press = |data: &str| json!({"agentId": "mira", "action": "press", "data": data, "expectedProfile": rig.target.id});
    let typed = |v: Value| mirror::input_for(&app, &rig.target, v, mirror::Caller::Owner);
    assert_eq!(typed(press("yes\r")).await.unwrap_err().1, "invalid_input");
    typed(press("\r")).await.unwrap();
    for _ in 0..40 {
        if rig.file("consented").as_deref() == Some("\r") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert_eq!(rig.file("consented").as_deref(), Some("\r"));
    let read = json!({"agentId": "mira", "action": "read", "connection": view["connection"],
        "cursor": 0, "expectedProfile": rig.target.id});
    mirror::handle_for(&app, &rig.target, read).await.unwrap();
    app.lanes.revoke_profile(&rig.target.id).await;
}

/// What the duty engineer sees of `mira`.
async fn look(app: &Shared, target: &Target) -> Value {
    let ask = json!({"agentId": "mira", "action": "screen", "expectedProfile": target.id});
    mirror::handle_for(app, target, ask).await.unwrap()
}

/// Whether the look comes to show `words`.
async fn shows(app: &Shared, target: &Target, words: &str) -> bool {
    for _ in 0..100 {
        let seen = look(app, target).await;
        if seen["screen"].as_str().is_some_and(|s| s.contains(words)) {
            return true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    false
}

/// F73: a task's line at work is the one the duty engineer sees and presses; a talk at work comes first. An open
/// terminal of the talk and the facts of the card stay with the talk.
#[tokio::test]
async fn the_duty_sees_and_answers_a_task_line_at_work() {
    use super::super::lane::tests::{Rig, lent_copy};
    let rig = Rig::new("task-screen");
    let app: Shared = Arc::new(Bridge {
        crew: mirror::test_crew(&rig.target.id, &["mira"]),
        ..Bridge::default()
    });
    assert_eq!(
        look(&app, &rig.target).await["screen"],
        Value::Null,
        "no line"
    );

    let (talk, _) = app
        .lanes
        .ensure(&rig.target, "mira", rig.spec())
        .await
        .unwrap();
    talk.ask("разговор").await.unwrap();
    let ask = |action: &str| json!({"agentId": "mira", "action": action, "expectedProfile": rig.target.id});
    let view = json!({"agentId": "mira", "action": "attach", "cols": 100, "rows": 30, "takeover": true,
        "expectedProfile": rig.target.id});
    let view = mirror::handle_for(&app, &rig.target, view).await.unwrap();
    let facts = mirror::handle_for(&app, &rig.target, ask("facts"))
        .await
        .unwrap();
    let (scene, _copy) = lent_copy();
    let work = super::super::lane::TaskWork {
        task: "t1".into(),
        dir: scene.lend("copy").unwrap(),
        token: "0".repeat(32),
    };
    let (task, _) = app
        .lanes
        .ensure_in(
            &rig.target,
            "mira",
            Spec {
                cli: Cli::Claude,
                model: Some("opus".into()),
                ..rig.spec()
            },
            Some(work),
        )
        .await
        .unwrap();
    let running = task.clone();
    tokio::spawn(async move { running.ask("HANGS задача").await });
    assert!(
        shows(&app, &rig.target, "HANGS задача").await,
        "the task's line is not seen"
    );

    let now = mirror::handle_for(&app, &rig.target, ask("facts"))
        .await
        .unwrap();
    assert_eq!(now["model"], facts["model"], "{now}");
    let typed = json!({"agentId": "mira", "action": "input", "data": "x", "seq": 1,
        "connection": view["connection"], "expectedProfile": rig.target.id});
    mirror::input_for(&app, &rig.target, typed, mirror::Caller::Owner)
        .await
        .expect("the open terminal of the talk takes keys");

    // The stand-in's picker: it takes nothing but Esc.
    std::fs::write(rig.target.home.join("menu"), "").unwrap();
    let press = json!({"agentId": "mira", "action": "press", "data": "\u{1b}", "expectedProfile": rig.target.id});
    mirror::input_for(&app, &rig.target, press, mirror::Caller::Owner)
        .await
        .unwrap();
    assert!(
        shows(&app, &rig.target, "(closed)").await,
        "the key went elsewhere than the look"
    );

    tokio::spawn(async move { talk.ask("HANGS разговор").await });
    assert!(
        shows(&app, &rig.target, "HANGS разговор").await,
        "a talk at work comes first"
    );
    app.lanes.revoke_profile(&rig.target.id).await;
}

/// The screen of a sign-in holds its address and code: it is told as a sign-in and never read out.
#[test]
fn a_sign_in_screen_is_never_read_out() {
    let screen = "Select login method:\nhttps://example.test/code=ABCD";
    assert_eq!(
        mirror::shot(
            Some("login"),
            screen,
            &super::super::runtime::filters::Redactor::new(&[])
        ),
        json!({ "question": "login" })
    );
    let shown = mirror::shot(
        Some("trust"),
        "one\n\ntwo\n\n",
        &super::super::runtime::filters::Redactor::new(&[]),
    );
    assert_eq!(
        shown,
        json!({ "question": "trust", "screen": "one\n\ntwo" })
    );
}
