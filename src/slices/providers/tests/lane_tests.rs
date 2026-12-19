// Stand-in CLI only: a small program that behaves like Claude Code's TUI (alternate screen,
// colours, Cyrillic, bracketed paste input, a session journal in the CLI's format and a request
// counter). No real CLI, account or network is involved.
use super::super::runtime::{filters::Redactor, terminal::Viewer};
use super::*;
use std::{fs, os::unix::fs::PermissionsExt};

const STAND_IN: &str = r#"#!/usr/bin/python3
import os, sys, json, time, tty, hashlib
args = sys.argv[1:]
def opt(name):
    return args[args.index(name) + 1] if name in args else None
home = os.environ["CLAUDE_CONFIG_DIR"]
session = opt("--session-id")
assert os.environ["TERM"] == "xterm-256color" and os.environ["LANG"] == "C.UTF-8"
assert os.environ["HOME"] == home and "BROWSER" in os.environ
assert opt("--permission-mode") == "plan" and opt("--tools") == ""
cwd = os.getcwd()
json.dump({"argv": args, "pid": os.getpid(), "cwd": cwd}, open(home + "/standin.json", "w"))
def put(s): os.write(1, s.encode())
trusted = False
try:
    cfg = json.load(open(home + "/.claude.json"))
    trusted = cfg.get("hasCompletedOnboarding") and cfg["projects"][cwd]["hasTrustDialogAccepted"]
except Exception:
    pass
tty.setraw(0)
import os as _o
_h = _o.environ.get("CLAUDE_CONFIG_DIR") or _o.environ.get("KIMI_CODE_HOME") or _o.environ.get("HOME")
if _o.path.exists(_h + "/flood"):
    os.write(1, "".join("история строка %d\r\n" % i for i in range(300)).encode())
put(("" if _o.path.exists(_h + "/flood") else "\x1b[?1049h") + "\x1b[?2004h\x1b[H\x1b[2J")
if not trusted:
    put("Do you trust the files in this folder?\r\n")
    time.sleep(3600)
put("\x1b[36mClaude Code (stand-in)\x1b[0m — Привет\r\n")
put("\x1b[1;31m█\x1b[0m model " + str(opt("--model")) + "\r\n")
folder = home + "/projects/" + "".join(c if c.isalnum() else "-" for c in cwd)
os.makedirs(folder, exist_ok=True)
journal = folder + "/" + session + ".jsonl"
def write(entry):
    entry.update({"sessionId": session, "cwd": cwd, "isSidechain": False})
    with open(journal, "a") as f:
        f.write(json.dumps(entry, ensure_ascii=False) + "\n")
buf = b""
count = 0
while True:
    data = os.read(0, 65536)
    if not data:
        break
    buf += data
    while b"\x1b[200~" in buf and b"\x1b[201~" in buf and b"\r" in buf.split(b"\x1b[201~", 1)[1]:
        head, rest = buf.split(b"\x1b[200~", 1)
        body, tail = rest.split(b"\x1b[201~", 1)
        buf = tail.split(b"\r", 1)[1]
        prompt = body.decode()
        count += 1
        open(home + "/requests", "w").write(str(count))
        with open(home + "/prompts.jsonl", "a") as f:
            f.write(json.dumps(prompt, ensure_ascii=False) + "\n")
        write({"type": "user", "message": {"role": "user", "content": prompt}, "uuid": "u%d" % count})
        put("\r\n\x1b[32m> \x1b[0m" + prompt.split("\n")[0][:60] + "\r\n")
        if "SLOW" in prompt:
            time.sleep(2)
        if "LIMIT" in prompt:
            write({"type": "assistant", "isApiErrorMessage": True, "message": {"id": "e", "role": "assistant", "content": [{"type": "text", "text": "Claude usage limit reached"}], "stop_reason": "stop_sequence"}})
            continue
        write({"type": "assistant", "message": {"id": "m%d" % count, "role": "assistant", "content": [{"type": "thinking", "thinking": "..."}], "stop_reason": None}})
        time.sleep(0.4)
        answer = "ответ #%d: %s" % (count, prompt.split("\n")[0][:30])
        put("\x1b[33m" + answer + "\x1b[0m\r\n")
        write({"type": "assistant", "message": {"id": "m%d" % count, "role": "assistant", "content": [{"type": "text", "text": answer}], "stop_reason": "end_turn"}})
"#;

struct Rig {
    root: PathBuf,
    target: Target,
}
impl Rig {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("hh-lane-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let bin = root.join("claude");
        fs::write(&bin, STAND_IN).unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        let home = root.join("home");
        Rig {
            target: Target {
                id: format!(
                    "p{:x}",
                    name.bytes()
                        .fold(7u64, |h, b| h.wrapping_mul(31).wrapping_add(b as u64))
                        % 0xffff_ffff
                ),
                kind: "claude".into(),
                home,
            },
            root,
        }
    }
    fn spec(&self) -> Spec {
        Spec {
            cli: Cli::Claude,
            bin: self.root.join("claude"),
            lead: vec![],
            model: Some("sonnet".into()),
            effort: Some("high".into()),
        }
    }
    fn count(&self) -> u32 {
        fs::read_to_string(self.target.home.join("requests"))
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0)
    }
    fn standin(&self) -> Value {
        serde_json::from_slice(&fs::read(self.target.home.join("standin.json")).unwrap()).unwrap()
    }
}
impl Drop for Rig {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn rec(v: Value) -> Option<Record> {
    claude_record(&v.to_string())
}

#[test]
fn journal_lines_become_records_and_replies_fold_from_them() {
    let user = rec(serde_json::json!({"type":"user","message":{"role":"user","content":"hi"}}));
    assert_eq!(user, Some(Record::User));
    let blocks = rec(
        serde_json::json!({"type":"user","message":{"role":"user","content":[{"type":"text","text":"hi"}]}}),
    );
    assert_eq!(blocks, Some(Record::User));
    assert_eq!(
        rec(serde_json::json!({"type":"user","isMeta":true,"message":{"content":"x"}})),
        None
    );
    let tool = serde_json::json!({"type":"user","message":{"content":[{"type":"tool_result","content":"x"}]}});
    assert_eq!(rec(tool), None);
    assert_eq!(rec(serde_json::json!({"type":"summary"})), None);
    assert_eq!(
        rec(serde_json::json!({"type":"assistant","isSidechain":true,"message":{}})),
        None
    );
    assert_eq!(claude_record("not json"), None);

    let text = |t: &str, stop: Option<&str>| {
        rec(serde_json::json!({"type":"assistant","message":{"id":"m1","content":[{"type":"text","text":t}],"stop_reason":stop}})).unwrap()
    };
    let thinking = rec(serde_json::json!({"type":"assistant","message":{"id":"m1","content":[{"type":"thinking","thinking":"..."}],"stop_reason":null}})).unwrap();
    assert_eq!(fold(&[]), Progress::Waiting);
    assert_eq!(fold(&[thinking]), Progress::Waiting);
    // Before the message is in the journal nothing counts, after it the reply is built.
    let all = vec![
        Record::User,
        text("часть", None),
        text("часть", None),
        text("конец", Some("end_turn")),
    ];
    assert_eq!(fold(&all), Progress::Done(Ok("часть\n\nконец".into())));
    let open = vec![Record::User, text("пишу", None)];
    assert_eq!(
        fold(&open),
        Progress::Writing {
            text: "пишу".into(),
            tail_is_text: true
        }
    );
    // A tool call is not the end.
    let tool_use = vec![Record::User, text("шаг", Some("tool_use"))];
    assert!(matches!(fold(&tool_use), Progress::Writing { .. }));
    let limit = vec![
        Record::User,
        Record::Assistant {
            text: "Claude usage limit reached".into(),
            message: None,
            stop: None,
            error: true,
        },
    ];
    assert_eq!(fold(&limit), Progress::Done(Err(LIMIT)));
    let other = vec![
        Record::User,
        Record::Assistant {
            text: "Internal error".into(),
            message: None,
            stop: None,
            error: true,
        },
    ];
    assert_eq!(fold(&other), Progress::Done(Err(FAILED)));
}

#[tokio::test]
async fn one_tui_does_the_work_and_answers_from_its_journal() {
    let rig = Rig::new("work");
    let lanes = Lanes::default();
    let (lane, fresh) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    assert!(fresh);
    let pid = lane.pid().await.expect("pane pid");

    let first = lane.ask("Привет, как дела?\nВторая строка").await.unwrap();
    assert_eq!(first, "ответ #1: Привет, как дела?");
    let second = lane.ask("Ещё вопрос").await.unwrap();
    assert_eq!(second, "ответ #2: Ещё вопрос");
    // Exactly the two messages reached the model's CLI, the multi-line one intact.
    assert_eq!(rig.count(), 2);
    let prompts = fs::read_to_string(rig.target.home.join("prompts.jsonl")).unwrap();
    let first_prompt: String = serde_json::from_str(prompts.lines().next().unwrap()).unwrap();
    assert_eq!(first_prompt, "Привет, как дела?\nВторая строка");
    // The same process, started once, with the lane's own session id, model and effort.
    let info = rig.standin();
    assert_eq!(info["pid"].as_u64().unwrap() as u32, pid);
    assert_eq!(lane.pid().await, Some(pid));
    let args: Vec<&str> = info["argv"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let after = |name: &str| args[args.iter().position(|a| *a == name).unwrap() + 1].to_owned();
    assert_eq!(after("--session-id"), lane.session());
    assert_eq!(after("--model"), "sonnet");
    assert_eq!(after("--effort"), "high");
    assert!(!args.contains(&"--print") && !args.contains(&"--no-session-persistence"));
    // The next request finds the same live lane; a different setting does not restart it.
    let mut other = rig.spec();
    other.model = Some("opus".into());
    let (again, fresh) = lanes.ensure(&rig.target, "mira", other).await.unwrap();
    assert!(!fresh && Arc::ptr_eq(&lane, &again));
    assert_eq!(again.model(), Some("sonnet"));
    // Another employee of the same profile has its own lane and process.
    let (hugo, fresh) = lanes.ensure(&rig.target, "hugo", rig.spec()).await.unwrap();
    assert!(fresh && hugo.pid().await != Some(pid));
    lanes.revoke_profile(&rig.target.id).await;
}

#[tokio::test]
async fn viewing_never_asks_the_model_and_closing_the_view_keeps_the_work() {
    let rig = Rig::new("view");
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    assert_eq!(lane.ask("первый").await.unwrap(), "ответ #1: первый");
    let pid = lane.pid().await.unwrap();
    let (_, life) = tokio::sync::watch::channel(false);
    for _ in 0..3 {
        let viewer = Viewer::attach(lane.clone(), 100, 30, lane.redactor(), life.clone())
            .await
            .unwrap();
        let mut screen = String::new();
        let mut cursor = 0;
        for _ in 0..6 {
            let packet = viewer.read(cursor).await.unwrap();
            cursor = packet.cursor;
            screen.push_str(&packet.data);
            if screen.contains("ответ #1") {
                break;
            }
        }
        // Colours, the Cyrillic text and the same session's earlier answer arrive as bytes.
        assert!(screen.contains("Claude Code (stand-in)"), "{screen:?}");
        assert!(screen.contains("\u{1b}[") && screen.contains("Привет"));
        assert!(screen.contains("ответ #1: первый"));
        viewer.close().await;
    }
    // Opening, reconnecting and closing the view asked nothing and left the same process.
    assert_eq!(rig.count(), 1);
    assert_eq!(lane.pid().await, Some(pid));
    assert_eq!(lane.ask("второй").await.unwrap(), "ответ #2: второй");
    assert_eq!(rig.count(), 2);
    lanes.revoke_profile(&rig.target.id).await;
}

#[tokio::test]
async fn a_viewer_never_starts_a_lane_and_a_dead_lane_is_replaced_by_the_next_work() {
    let rig = Rig::new("dead");
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    lane.ask("раз").await.unwrap();
    let old = lane.session().to_owned();
    terminal::kill_server(lane.as_ref()).await;
    let (_, life) = tokio::sync::watch::channel(false);
    let viewer = Viewer::attach(lane.clone(), 100, 30, Redactor::new(&[]), life).await;
    assert!(viewer.is_err(), "viewing must not start the CLI");
    assert_eq!(rig.count(), 1);
    let (fresh_lane, fresh) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    assert!(fresh && fresh_lane.session() != old);
    assert_eq!(fresh_lane.ask("два").await.unwrap(), "ответ #1: два");
    lanes.revoke_profile(&rig.target.id).await;
    assert!(!fresh_lane.alive().await);
}

#[tokio::test]
async fn a_limit_line_in_the_journal_is_reported_and_the_next_message_still_works() {
    let rig = Rig::new("limit");
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    assert_eq!(lane.ask("LIMIT please").await.unwrap_err(), LIMIT);
    assert_eq!(lane.ask("после").await.unwrap(), "ответ #2: после");
    lanes.revoke_profile(&rig.target.id).await;
}

#[tokio::test]
async fn a_reply_that_overlaps_a_new_message_is_waited_for_not_mixed() {
    let rig = Rig::new("overlap");
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    // The caller gives up while the CLI is still writing.
    let abandoned = tokio::time::timeout(Duration::from_millis(900), lane.ask("SLOW первое")).await;
    assert!(abandoned.is_err());
    let answer = lane.ask("второе").await.unwrap();
    assert_eq!(answer, "ответ #2: второе");
    assert_eq!(rig.count(), 2);
    lanes.revoke_profile(&rig.target.id).await;
}

// Stand-ins for the other two CLIs. Their journal shapes are the ones the adapters assume
// (Kimi: from the CLI's own code; Antigravity: unknown, so a guess), not real recordings.
const STAND_IN_KIMI: &str = r#"#!/usr/bin/python3
import os, sys, json, time, tty
home = os.environ["KIMI_CODE_HOME"]
assert os.environ["HOME"] == home and os.environ["TERM"] == "xterm-256color"
def put(s): os.write(1, s.encode())
open(home + "/standin.pid", "w").write(str(os.getpid()))
json.dump(sys.argv[1:], open(home + "/standin.argv", "w"))
tty.setraw(0)
import os as _o
_h = _o.environ.get("CLAUDE_CONFIG_DIR") or _o.environ.get("KIMI_CODE_HOME") or _o.environ.get("HOME")
if _o.path.exists(_h + "/flood"):
    os.write(1, "".join("история строка %d\r\n" % i for i in range(300)).encode())
put(("" if _o.path.exists(_h + "/flood") else "\x1b[?1049h") + "\x1b[?2004h\x1b[H\x1b[2J")
put("Trust this project?\r\n ❯ Trust and continue\r\n Exit\r\n")
while os.read(0, 1) not in (b"\r", b"\n"):
    pass
put("\x1b[H\x1b[2J\x1b[35mKimi Code (stand-in)\x1b[0m Привет\r\n> ")
folder = home + "/sessions/s-2026/agents/main"
os.makedirs(folder, exist_ok=True)
journal = folder + "/wire.jsonl"
def write(r):
    with open(journal, "a") as f:
        f.write(json.dumps(r, ensure_ascii=False) + "\n")
buf = b""
count = 0
while True:
    data = os.read(0, 65536)
    if not data:
        break
    buf += data
    while b"\x1b[200~" in buf and b"\x1b[201~" in buf and b"\r" in buf.split(b"\x1b[201~", 1)[1]:
        _, rest = buf.split(b"\x1b[200~", 1)
        body, tail = rest.split(b"\x1b[201~", 1)
        buf = tail.split(b"\r", 1)[1]
        prompt = body.decode()
        count += 1
        open(home + "/requests", "w").write(str(count))
        write({"type": "context.append_message", "agentId": "main", "message": {"role": "user", "content": [{"type": "text", "text": prompt}]}})
        write({"type": "context.append_loop_event", "agentId": "main", "event": {"type": "step.begin", "uuid": "s%d" % count}})
        write({"type": "context.append_loop_event", "agentId": "main", "event": {"type": "content.part", "stepUuid": "s%d" % count, "part": {"type": "think", "think": "..."}}})
        time.sleep(0.3)
        answer = "кими #%d: %s" % (count, prompt.split("\n")[0][:30])
        put("\r\n" + answer + "\r\n")
        write({"type": "context.append_loop_event", "agentId": "main", "event": {"type": "content.part", "stepUuid": "s%d" % count, "part": {"type": "text", "text": answer}}})
        write({"type": "context.append_loop_event", "agentId": "main", "event": {"type": "step.end", "uuid": "s%d" % count, "finishReason": "end_turn"}})
"#;

const STAND_IN_AGY: &str = r#"#!/usr/bin/python3
import os, sys, json, time, tty
home = os.environ["HOME"]
def put(s): os.write(1, s.encode())
tty.setraw(0)
import os as _o
_h = _o.environ.get("CLAUDE_CONFIG_DIR") or _o.environ.get("KIMI_CODE_HOME") or _o.environ.get("HOME")
if _o.path.exists(_h + "/flood"):
    os.write(1, "".join("история строка %d\r\n" % i for i in range(300)).encode())
put(("" if _o.path.exists(_h + "/flood") else "\x1b[?1049h") + "\x1b[?2004h\x1b[H\x1b[2J")
if not os.path.exists(home + "/signed-in"):
    put("Welcome to the Antigravity CLI. You are currently not signed in.\r\n Select login method:\r\n")
    time.sleep(3600)
put("\x1b[34mAntigravity (stand-in)\x1b[0m\r\n")
folder = home + "/.gemini/antigravity-cli/conversations"
os.makedirs(folder, exist_ok=True)
journal = folder + "/c1.jsonl"
buf = b""
count = 0
while True:
    data = os.read(0, 65536)
    if not data:
        break
    buf += data
    while b"\x1b[200~" in buf and b"\x1b[201~" in buf and b"\r" in buf.split(b"\x1b[201~", 1)[1]:
        _, rest = buf.split(b"\x1b[200~", 1)
        body, tail = rest.split(b"\x1b[201~", 1)
        buf = tail.split(b"\r", 1)[1]
        prompt = body.decode()
        count += 1
        open(home + "/requests", "w").write(str(count))
        with open(journal, "a") as f:
            f.write(json.dumps({"role": "user", "content": prompt}, ensure_ascii=False) + "\n")
        time.sleep(0.2)
        with open(journal, "a") as f:
            f.write(json.dumps({"role": "assistant", "content": "agy #%d" % count, "done": True}) + "\n")
"#;

fn rig_for(name: &str, script: &str, kind: &str) -> Rig {
    let mut rig = Rig::new(name);
    fs::write(rig.root.join("claude"), script).unwrap();
    rig.target.kind = kind.into();
    rig
}

#[tokio::test]
async fn kimi_lane_answers_the_trust_question_and_reads_the_wire_journal() {
    let rig = rig_for("kimi", STAND_IN_KIMI, "kimi");
    let lanes = Lanes::default();
    let mut spec = rig.spec();
    spec.cli = Cli::Kimi;
    spec.effort = None;
    let (lane, fresh) = lanes.ensure(&rig.target, "mira", spec).await.unwrap();
    assert!(fresh);
    let pid = lane.pid().await.unwrap();
    assert_eq!(
        lane.ask("Привет, Кими").await.unwrap(),
        "кими #1: Привет, Кими"
    );
    assert_eq!(lane.ask("ещё").await.unwrap(), "кими #2: ещё");
    assert_eq!(lane.pid().await, Some(pid));
    let argv = fs::read_to_string(rig.target.home.join("standin.argv")).unwrap();
    assert!(argv.contains("--plan") && argv.contains("\"-m\"") && argv.contains("sonnet"));
    assert!(argv.contains("--agent-file") && !argv.contains("--prompt"));
    assert_eq!(rig.count(), 2);
    lanes.revoke_profile(&rig.target.id).await;
}

#[test]
fn kimi_and_antigravity_lines_become_records() {
    let user = r#"{"type":"context.append_message","agentId":"main","message":{"role":"user","content":[]}}"#;
    assert_eq!(kimi_record(user), Some(Record::User));
    let assistant = r#"{"type":"context.append_message","message":{"role":"assistant"}}"#;
    assert_eq!(kimi_record(assistant), None);
    let text = r#"{"type":"context.append_loop_event","event":{"type":"content.part","stepUuid":"s1","part":{"type":"text","text":"да"}}}"#;
    assert_eq!(
        kimi_record(text),
        Some(Record::Assistant {
            text: "да".into(),
            message: Some("s1".into()),
            stop: None,
            error: false
        })
    );
    let think = r#"{"type":"context.append_loop_event","event":{"type":"content.part","part":{"type":"think","think":"x"}}}"#;
    assert_eq!(kimi_record(think), None);
    let tool = r#"{"type":"context.append_loop_event","event":{"type":"step.end","uuid":"s1","finishReason":"tool_use"}}"#;
    assert!(
        matches!(kimi_record(tool), Some(Record::Assistant { stop: Some(s), error: false, .. }) if s == "tool_use")
    );
    let bad = r#"{"type":"context.append_loop_event","event":{"type":"step.end","uuid":"s1","finishReason":"error"}}"#;
    assert!(matches!(
        kimi_record(bad),
        Some(Record::Assistant { error: true, .. })
    ));
    assert_eq!(
        antigravity_record(r#"{"role":"user","content":"x"}"#),
        Some(Record::User)
    );
    let done = antigravity_record(r#"{"role":"model","text":"ок","done":true}"#);
    assert!(
        matches!(done, Some(Record::Assistant { ref text, stop: Some(_), .. }) if text == "ок")
    );
}

#[tokio::test]
async fn antigravity_lane_reads_its_journal_and_a_sign_in_screen_means_unavailable() {
    let rig = rig_for("agy", STAND_IN_AGY, "antigravity");
    let lanes = Lanes::default();
    let mut spec = rig.spec();
    spec.cli = Cli::Antigravity;
    // Not signed in: the CLI shows its login screen, the lane is refused and nothing keeps running.
    assert_eq!(
        lanes
            .ensure(&rig.target, "mira", spec)
            .await
            .err()
            .as_deref(),
        Some(MISSING)
    );
    assert!(
        lanes
            .get(&rig.target.id, "mira", Cli::Antigravity)
            .await
            .is_none()
    );
    fs::write(rig.target.home.join("signed-in"), "1").unwrap();
    let mut spec = rig.spec();
    spec.cli = Cli::Antigravity;
    let (lane, _) = lanes.ensure(&rig.target, "mira", spec).await.unwrap();
    assert_eq!(lane.ask("привет").await.unwrap(), "agy #1");
    assert_eq!(lane.ask("ещё раз").await.unwrap(), "agy #2");
    lanes.revoke_profile(&rig.target.id).await;
}

// Real CLIs of the pinned releases, in clean QA profiles with no sign-in and no model call.
// Run by hand: `source qa.env; cargo test -- --ignored real_`. They prove the lane starts the
// real TUI in tmux (or refuses a CLI that shows its sign-in screen); a signed-in stand is
// needed for the replies, see STAND.md.
fn real_rig(name: &str, kind: &str) -> Option<(Rig, Spec)> {
    let key = match kind {
        "claude" => "HORNHOOF_CLAUDE_BIN",
        "kimi" => "HORNHOOF_KIMI_JS",
        _ => "HORNHOOF_ANTIGRAVITY_BIN",
    };
    std::env::var_os(key)?;
    let rig = Rig::new(name);
    let cli = Cli::of(kind).unwrap();
    let spec = match cli {
        Cli::Claude => Spec {
            cli,
            bin: PathBuf::from(std::env::var_os("HORNHOOF_CLAUDE_BIN")?),
            lead: vec![],
            model: None,
            effort: None,
        },
        _ => super::super::native::lane_spec(cli, &serde_json::json!({})).ok()?,
    };
    let mut rig = rig;
    rig.target.kind = kind.into();
    Some((rig, spec))
}

#[tokio::test]
#[ignore = "needs the real Claude Code binary (HORNHOOF_CLAUDE_BIN)"]
async fn real_claude_starts_its_tui_without_a_dialog() {
    let Some((rig, spec)) = real_rig("real-claude", "claude") else {
        return;
    };
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", spec).await.unwrap();
    let screen = terminal::run(
        lane.as_ref(),
        &["capture-pane", "-p", "-t", terminal::SESSION],
        None,
    )
    .await
    .unwrap();
    let screen = String::from_utf8_lossy(&screen);
    assert!(
        screen.contains("Claude Code") && screen.contains("plan mode"),
        "{screen}"
    );
    assert!(lane.pid().await.is_some());
    // The profile config the lane prepared kept the CLI's own keys and trusts only the empty folder.
    let cfg: Value =
        serde_json::from_slice(&fs::read(rig.target.home.join(".claude.json")).unwrap()).unwrap();
    assert_eq!(cfg["hasCompletedOnboarding"], true);
    lanes.revoke_profile(&rig.target.id).await;
}

#[tokio::test]
#[ignore = "needs the real Kimi CLI (HORNHOOF_KIMI_JS, HORNHOOF_NODE_BIN)"]
async fn real_kimi_trust_is_answered_and_a_profile_without_login_is_unavailable() {
    let Some((rig, spec)) = real_rig("real-kimi", "kimi") else {
        return;
    };
    let lanes = Lanes::default();
    let err = lanes.ensure(&rig.target, "mira", spec).await.err();
    assert_eq!(err.as_deref(), Some(MISSING));
    assert!(
        fs::read_dir(rig.target.home.join("workspace-trust")).is_ok(),
        "the trust question was answered"
    );
}

#[tokio::test]
#[ignore = "needs the real Antigravity CLI (HORNHOOF_ANTIGRAVITY_BIN)"]
async fn real_antigravity_without_login_is_unavailable() {
    let Some((rig, spec)) = real_rig("real-agy", "antigravity") else {
        return;
    };
    let lanes = Lanes::default();
    assert_eq!(
        lanes
            .ensure(&rig.target, "mira", spec)
            .await
            .err()
            .as_deref(),
        Some(MISSING)
    );
}

// ---- the read-only mirror over every kind of native lane -----------------------------------

use super::super::{Bridge, Shared, mirror};
use axum::http::StatusCode;
use serde_json::json;

fn bridge(rig: &Rig) -> Shared {
    std::sync::Arc::new(Bridge {
        crew: mirror::test_crew(&rig.target.id, &["mira"]),
        ..Bridge::default()
    })
}

async fn view(app: &Shared, rig: &Rig, v: Value) -> Result<Value, StatusCode> {
    let mut v = v;
    v["expectedProfile"] = rig.target.id.clone().into();
    mirror::handle_for(app, &rig.target, v).await
}

async fn view_as(app: &Shared, rig: &Rig, v: Value, delegated: bool) -> Result<Value, StatusCode> {
    let mut v = v;
    v["expectedProfile"] = rig.target.id.clone().into();
    mirror::handle_for_as(app, &rig.target, v, delegated).await
}

/// What `machines/delegation.rs:local_id` gives (`peer_` and a SHA-256 hex digest); `n` makes it another pair.
fn alias(n: u8) -> String {
    format!("peer_{n:0>64x}")
}

async fn tmux_size(lane: &NativeLane) -> String {
    let out = terminal::run(
        lane,
        &[
            "display",
            "-p",
            "-t",
            terminal::SESSION,
            "#{window_width}x#{window_height}",
        ],
        None,
    )
    .await
    .unwrap();
    String::from_utf8_lossy(&out).trim().to_owned()
}

async fn read_all(app: &Shared, rig: &Rig, conn: &str, mut cursor: i64) -> (String, i64) {
    let mut text = String::new();
    for _ in 0..6 {
        let r = view(
            app,
            rig,
            json!({"agentId":"mira","action":"read","connection":conn,"cursor":cursor}),
        )
        .await
        .unwrap();
        cursor = r["cursor"].as_i64().unwrap_or(cursor);
        match r["data"].as_str() {
            Some(d) => text.push_str(d),
            None => break,
        }
    }
    (text, cursor)
}

/// Same pid, a request counter that viewing never moves, history, resize, 403, redaction and
/// revocation: the same proof for every kind.
async fn prove_mirror(kind: &str, script: &str, cli: Cli, answer: &str) {
    let rig = rig_for(&format!("mirror-{kind}"), script, kind);
    fs::write(rig.target.home.join("flood"), "").ok();
    fs::create_dir_all(&rig.target.home).unwrap();
    fs::write(rig.target.home.join("flood"), "").unwrap();
    fs::write(rig.target.home.join("signed-in"), "1").unwrap();
    let app = bridge(&rig);
    // No lane yet: said so, and the poll starts nothing and asks nothing.
    let none = view(
        &app,
        &rig,
        json!({"agentId":"mira","action":"attach","cols":100,"rows":30}),
    )
    .await
    .unwrap();
    assert_eq!(none["state"], "no-lane");
    assert_eq!(none["write"], false);
    assert!(app.lanes.get(&rig.target.id, "mira", cli).await.is_none());
    assert_eq!(rig.count(), 0);

    let mut spec = rig.spec();
    spec.cli = cli;
    if cli != Cli::Claude {
        spec.effort = None;
    }
    let (lane, _) = app.lanes.ensure(&rig.target, "mira", spec).await.unwrap();
    let pid = lane.pid().await.unwrap();
    assert_eq!(lane.ask("Привет FLOOD").await.unwrap(), answer);
    assert_eq!(rig.count(), 1);

    // Attach after 300 lines of output: the history is in the answer and in the first frames.
    let a = view(
        &app,
        &rig,
        json!({"agentId":"mira","action":"attach","cols":100,"rows":30}),
    )
    .await
    .unwrap();
    assert_eq!(a["state"], "live");
    assert_eq!(a["kind"], kind);
    assert_eq!(a["write"], false);
    assert_eq!(
        (a["cols"].as_u64(), a["rows"].as_u64()),
        (Some(100), Some(30))
    );
    assert!(a["historyLines"].as_u64().unwrap() + 36 >= 300, "{a}");
    assert!(a["model"].is_string() || cli != Cli::Claude);
    let conn = a["connection"].as_str().unwrap().to_owned();
    // The first frame came with the attach.
    let first = a["data"].as_str().unwrap_or_default().to_owned();
    assert!(
        !first.is_empty() && a["cursor"].as_i64().unwrap() >= 1,
        "no first frame: {a}"
    );
    let (more, cursor) = read_all(&app, &rig, &conn, a["cursor"].as_i64().unwrap()).await;
    let text = format!("{first}{more}");
    // A lost or stale cursor is a reset (200, whole screen, a newer cursor), never a 409.
    let lost = view(
        &app,
        &rig,
        json!({"agentId":"mira","action":"read","connection":conn,"cursor":987654}),
    )
    .await
    .unwrap();
    assert_eq!(lost["state"], "live");
    assert!(
        lost["data"]
            .as_str()
            .unwrap()
            .starts_with("\x1b[H\x1b[2J\x1b[3J"),
        "{lost}"
    );
    assert!(lost["cursor"].as_i64().unwrap() > cursor, "{lost}");
    assert!(
        lost["data"]
            .as_str()
            .unwrap()
            .contains("история строка 299")
    );
    let cursor = lost["cursor"].as_i64().unwrap();
    assert!(
        text.contains("история строка 0") && text.contains("история строка 299"),
        "history missing"
    );
    assert!(text.contains("история строка 150"), "Cyrillic missing");
    // A second viewer is told the lane is busy elsewhere; takeover takes it.
    assert_eq!(
        view(&app, &rig, json!({"agentId":"mira","action":"attach"}))
            .await
            .unwrap_err(),
        StatusCode::CONFLICT
    );
    // Resize is confirmed by the real window size.
    let r = view(
        &app,
        &rig,
        json!({"agentId":"mira","action":"resize","connection":conn,"cols":90,"rows":28}),
    )
    .await
    .unwrap();
    assert_eq!(
        (r["cols"].as_u64(), r["rows"].as_u64()),
        (Some(90), Some(28))
    );
    assert_eq!(tmux_size(&lane).await, "90x28");
    // The legacy field name still works.
    let old = view(
        &app,
        &rig,
        json!({"agentId":"mira","action":"read","connectionId":conn,"cursor":cursor}),
    )
    .await
    .unwrap();
    assert_eq!(old["state"], "live");
    // Not a member, other profile, input: refused.
    assert_eq!(
        view(&app, &rig, json!({"agentId":"stranger","action":"attach"}))
            .await
            .unwrap_err(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        view(
            &app,
            &rig,
            json!({"agentId":"mira","action":"input","connection":conn,"data":"rm -rf"})
        )
        .await
        .unwrap_err(),
        StatusCode::FORBIDDEN
    );
    // Detach and a new viewer: the same process answers, nothing was asked of the model.
    let d = view(
        &app,
        &rig,
        json!({"agentId":"mira","action":"detach","connection":conn}),
    )
    .await
    .unwrap();
    assert_eq!(d["state"], "live");
    let b = view(
        &app,
        &rig,
        json!({"agentId":"mira","action":"attach","cols":100,"rows":30}),
    )
    .await
    .unwrap();
    assert!(b["connection"].is_string());
    assert_eq!(lane.pid().await, Some(pid));
    assert_eq!(
        rig.count(),
        1,
        "viewing, reconnecting and closing never ask the model"
    );
    view(
        &app,
        &rig,
        json!({"agentId":"mira","action":"detach","connection":b["connection"]}),
    )
    .await
    .unwrap();
    assert!(lane.alive().await, "detaching never touches the work");

    // Revocation: the lane is killed and the viewer is told so.
    app.lanes.revoke_profile(&rig.target.id).await;
    assert!(!lane.alive().await);
    let gone = view(&app, &rig, json!({"agentId":"mira","action":"attach"}))
        .await
        .unwrap();
    assert_eq!(gone["state"], "revoked");
    assert_eq!(rig.count(), 1);
    // Leaving the crew takes the lane too.
    let (again, _) = app
        .lanes
        .ensure(&rig.target, "mira", {
            let mut s = rig.spec();
            s.cli = cli;
            s
        })
        .await
        .unwrap();
    let outsider = std::sync::Arc::new(Bridge {
        crew: mirror::test_crew(&rig.target.id, &[]),
        lanes: app.lanes.clone(),
        ..Bridge::default()
    });
    assert_eq!(
        view(&outsider, &rig, json!({"agentId":"mira","action":"attach"}))
            .await
            .unwrap_err(),
        StatusCode::FORBIDDEN
    );
    assert!(!again.alive().await);
}

#[tokio::test]
async fn the_mirror_of_a_claude_lane() {
    prove_mirror("claude", STAND_IN, Cli::Claude, "ответ #1: Привет FLOOD").await;
}

#[tokio::test]
async fn the_mirror_of_a_kimi_lane() {
    prove_mirror("kimi", STAND_IN_KIMI, Cli::Kimi, "кими #1: Привет FLOOD").await;
}

#[tokio::test]
async fn the_mirror_of_an_antigravity_lane() {
    prove_mirror("antigravity", STAND_IN_AGY, Cli::Antigravity, "agy #1").await;
}

#[tokio::test]
async fn secrets_of_the_profile_environment_are_redacted_in_frames() {
    let rig = rig_for("redact", STAND_IN, "claude");
    let app = bridge(&rig);
    let (lane, _) = app
        .lanes
        .ensure(&rig.target, "mira", rig.spec())
        .await
        .unwrap();
    terminal::run(
        &*lane,
        &["send-keys", "-t", terminal::SESSION, "-l", "x"],
        None,
    )
    .await;
    let r = lane.redactor();
    let shown = r.scrub(&format!(
        "home {} token sk-ant-api03-abcdefghijklmnop",
        rig.target.home.display()
    ));
    assert!(
        !shown.contains(&rig.target.home.display().to_string())
            && !shown.contains("abcdefghijklmnop"),
        "{shown}"
    );
    app.lanes.revoke_profile(&rig.target.id).await;
}

/// Pause is process-wide, so this runs in its own process and cannot disturb other tests.
#[tokio::test]
async fn pause_shows_paused_and_resume_shows_the_same_lane_again() {
    const MARK: &str = "HORNHOOF_PAUSE_CHILD";
    if std::env::var_os(MARK).is_none() {
        let name = std::thread::current().name().unwrap().to_owned();
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &name, "--nocapture"])
            .env(MARK, "1")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        return;
    }
    let rig = rig_for("pause", STAND_IN, "claude");
    let app = bridge(&rig);
    let (lane, _) = app
        .lanes
        .ensure(&rig.target, "mira", rig.spec())
        .await
        .unwrap();
    let pid = lane.pid().await.unwrap();
    let live = view(
        &app,
        &rig,
        json!({"agentId":"mira","action":"attach","cols":100,"rows":30}),
    )
    .await
    .unwrap();
    let conn = live["connection"].as_str().unwrap().to_owned();
    app_core::pause::set(true);
    let paused = view(
        &app,
        &rig,
        json!({"agentId":"mira","action":"read","connection":conn,"cursor":0}),
    )
    .await
    .unwrap();
    assert_eq!(paused["state"], "paused");
    assert!(paused.get("data").is_none());
    assert_eq!(
        view(
            &app,
            &rig,
            json!({"agentId":"mira","action":"attach","takeover":true})
        )
        .await
        .unwrap()["state"],
        "paused"
    );
    app_core::pause::set(false);
    let again = view(
        &app,
        &rig,
        json!({"agentId":"mira","action":"attach","cols":100,"rows":30,"takeover":true}),
    )
    .await
    .unwrap();
    assert_eq!(again["state"], "live");
    assert_eq!(lane.pid().await, Some(pid));
    assert_eq!(rig.count(), 0);
    app.lanes.revoke_profile(&rig.target.id).await;
}

// ---- mirror matrix over the real CLIs (no login, no model, no message) ---------------------
// `qa/mirror-matrix.sh` runs this. For each real CLI that qa.env names it starts the CLI's own
// first screen in a private tmux, then compares what the mirror shows with the source pane.

struct Raw {
    dir: PathBuf,
    cwd: PathBuf,
    env: Vec<(String, String)>,
    cmd: (PathBuf, Vec<String>),
}
impl terminal::PaneTarget for Raw {
    fn dir(&self) -> &Path {
        &self.dir
    }
    fn cwd(&self) -> PathBuf {
        self.cwd.clone()
    }
    fn env(&self) -> Vec<(String, String)> {
        self.env.clone()
    }
    fn command(&self) -> (PathBuf, Vec<String>) {
        self.cmd.clone()
    }
    fn mark_tmux_started(&self) {}
    fn term(&self) -> &str {
        "xterm-256color"
    }
    fn viewer_starts(&self) -> bool {
        false
    }
}

fn raw_for(cli: &str, root: &Path, port: u16) -> Option<Raw> {
    let var = |k: &str| std::env::var_os(k).map(PathBuf::from);
    let dir = root.join("pane");
    let home = root.join("home");
    let work = root.join("work");
    for d in [&dir, &home, &work] {
        fs::create_dir_all(d).ok()?;
        fs::set_permissions(d, std::os::unix::fs::PermissionsExt::from_mode(0o700)).ok()?;
    }
    let h = home.to_string_lossy().into_owned();
    let mut env = vec![
        ("HOME".into(), h.clone()),
        ("TMPDIR".into(), work.to_string_lossy().into_owned()),
        ("PATH".into(), "/usr/bin:/bin".into()),
        ("TERM".into(), "xterm-256color".into()),
        ("LANG".into(), "C.UTF-8".into()),
        ("BROWSER".into(), "/usr/bin/false".into()),
    ];
    let cmd = match cli {
        "claude" => {
            prepare_claude_config(&home, &work).ok()?;
            env.push(("CLAUDE_CONFIG_DIR".into(), h));
            env.push(("DISABLE_AUTOUPDATER".into(), "1".into()));
            env.push((
                "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC".into(),
                "1".into(),
            ));
            (
                var("HORNHOOF_CLAUDE_BIN")?,
                vec!["--permission-mode".into(), "plan".into()],
            )
        }
        "codex" => {
            let ch = home.join(".codex");
            fs::create_dir_all(&ch).ok()?;
            env.push(("CODEX_HOME".into(), ch.to_string_lossy().into_owned()));
            (var("HORNHOOF_CODEX_BIN")?, vec![])
        }
        "kimi" => {
            env.push(("KIMI_CODE_HOME".into(), h));
            let node = var("HORNHOOF_NODE_BIN")?;
            if let Some(p) = node.parent() {
                env.retain(|(k, _)| k != "PATH");
                env.push(("PATH".into(), format!("{}:/usr/bin:/bin", p.display())));
            }
            (
                node,
                vec![
                    var("HORNHOOF_KIMI_JS")?.to_string_lossy().into_owned(),
                    "--plan".into(),
                ],
            )
        }
        "antigravity" => {
            env.push(("AGY_CLI_DISABLE_AUTO_UPDATE".into(), "true".into()));
            (
                var("HORNHOOF_ANTIGRAVITY_BIN")?,
                vec!["--mode".into(), "plan".into(), "--sandbox".into()],
            )
        }
        "opencode" => {
            for k in [
                "XDG_CONFIG_HOME",
                "XDG_DATA_HOME",
                "XDG_CACHE_HOME",
                "XDG_STATE_HOME",
            ] {
                env.push((k.into(), h.clone()));
            }
            for k in [
                "OPENCODE_DISABLE_MODELS_FETCH",
                "OPENCODE_DISABLE_AUTOUPDATE",
                "OPENCODE_DISABLE_DEFAULT_PLUGINS",
            ] {
                env.push((k.into(), "1".into()));
            }
            (
                var("HORNHOOF_OPENCODE_BIN")?,
                vec!["attach".into(), format!("http://127.0.0.1:{port}")],
            )
        }
        _ => return None,
    };
    Some(Raw {
        dir,
        cwd: work,
        env,
        cmd,
    })
}

async fn settle_screen(t: &dyn terminal::PaneTarget) -> String {
    let mut last = String::new();
    let mut still = 0;
    for _ in 0..80 {
        tokio::time::sleep(Duration::from_millis(250)).await;
        let now = terminal::run(
            t,
            &["capture-pane", "-p", "-e", "-t", terminal::SESSION],
            None,
        )
        .await
        .map(|o| String::from_utf8_lossy(&o).into_owned())
        .unwrap_or_default();
        if !now.trim().is_empty() && now == last {
            still += 1;
            if still >= 4 {
                return now;
            }
        } else {
            still = 0;
        }
        last = now;
    }
    last
}

#[tokio::test]
#[ignore = "run by qa/mirror-matrix.sh with qa.env and HORNHOOF_MATRIX_DIR"]
async fn real_mirror_matrix() {
    let Some(out) = std::env::var_os("HORNHOOF_MATRIX_DIR").map(PathBuf::from) else {
        return;
    };
    let only = std::env::var("HORNHOOF_MATRIX_ONLY")
        .ok()
        .filter(|s| !s.is_empty());
    let mut failed = vec![];
    for cli in ["claude", "codex", "kimi", "antigravity", "opencode"] {
        if only.as_deref().is_some_and(|o| o != cli) {
            continue;
        }
        let res = out.join(cli);
        let _ = fs::remove_dir_all(&res);
        fs::create_dir_all(&res).unwrap();
        let root = std::env::temp_dir().join(format!("hh-matrix-{}-{cli}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        // Codex's TUI needs its app-server: the real lane starts both and keeps them.
        let mut _keep: Option<Box<dyn std::any::Any>> = None;
        let mut started = false;
        let t: std::sync::Arc<dyn terminal::PaneTarget> = if cli == "codex" {
            match super::super::codex::matrix_pane(&root.join("home")).await {
                Some((pane, keep)) => {
                    _keep = Some(keep);
                    started = true;
                    pane
                }
                None => {
                    fs::write(
                        res.join("summary.txt"),
                        "skipped: codex not named in qa.env or lane did not open\n",
                    )
                    .unwrap();
                    continue;
                }
            }
        } else {
            // OpenCode's TUI attaches to its own `serve`, as the lane does.
            let mut port = 0;
            if cli == "opencode"
                && let Some(bin) = std::env::var_os("HORNHOOF_OPENCODE_BIN")
            {
                port = std::net::TcpListener::bind("127.0.0.1:0")
                    .unwrap()
                    .local_addr()
                    .unwrap()
                    .port();
                if let Some(r) = raw_for(cli, &root, port) {
                    let serve = std::process::Command::new(bin)
                        .args([
                            "serve",
                            "--hostname",
                            "127.0.0.1",
                            "--port",
                            &port.to_string(),
                        ])
                        .current_dir(&r.cwd)
                        .env_clear()
                        .envs(r.env.iter().cloned())
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .spawn()
                        .ok();
                    struct Kill(Option<std::process::Child>);
                    impl Drop for Kill {
                        fn drop(&mut self) {
                            if let Some(c) = self.0.as_mut() {
                                let _ = c.kill();
                                let _ = c.wait();
                            }
                        }
                    }
                    _keep = Some(Box::new(Kill(serve)));
                    tokio::time::sleep(Duration::from_secs(4)).await;
                }
            }
            match raw_for(cli, &root, port) {
                Some(r) => std::sync::Arc::new(r),
                None => {
                    fs::write(
                        res.join("summary.txt"),
                        "skipped: binary not named in qa.env\n",
                    )
                    .unwrap();
                    continue;
                }
            }
        };
        let mut log = String::new();
        macro_rules! say { ($($a:tt)*) => {{ log.push_str(&format!($($a)*)); log.push('\n'); }}; }
        if !started && terminal::start(t.as_ref(), 80, 24).await.is_err() {
            fs::write(res.join("summary.txt"), "FAILED: tmux start\n").unwrap();
            failed.push(cli);
            continue;
        }
        let source = settle_screen(t.as_ref()).await;
        eprintln!(
            "MATRIX {cli} source rows={} alive={}",
            source.lines().count(),
            terminal::run(t.as_ref(), &["has-session", "-t", terminal::SESSION], None)
                .await
                .is_some()
        );
        if terminal::run(t.as_ref(), &["has-session", "-t", terminal::SESSION], None)
            .await
            .is_none()
        {
            fs::write(res.join("summary.txt"), format!("the CLI exited by itself at start (no screen to mirror)\nlast screen:\n{source}\n")).unwrap();
            let _ = fs::remove_dir_all(&root);
            continue;
        }
        let facts0 = terminal::facts(t.as_ref()).await;
        say!(
            "source: {}x{} history={}",
            facts0.map_or(0, |f| f.cols),
            facts0.map_or(0, |f| f.rows),
            facts0.map_or(0, |f| f.history)
        );
        let (life, rx) = tokio::sync::watch::channel(false);
        let redactor = Redactor::with_token_scrub(&[&root.to_string_lossy()]);
        let viewer = Viewer::attach(t.clone(), 80, 24, redactor.clone(), rx)
            .await
            .unwrap();
        let mut data = String::new();
        let mut cursor = 0;
        let mut quiet = 0;
        for _ in 0..60 {
            let p = viewer.read(cursor).await.unwrap();
            cursor = p.cursor;
            if p.data.is_empty() {
                quiet += 1;
                if !data.is_empty() && quiet >= 4 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(150)).await;
            } else {
                quiet = 0;
                data.push_str(&p.data);
            }
        }
        // The source frame is taken now, with the viewer's size applied.
        let source = settle_screen(t.as_ref()).await;
        // Render the mirror's stream in a second private pane of the same size.
        let stream = res.join("view.stream");
        fs::write(&stream, &data).unwrap();
        let shown = {
            let rdir = root.join("render");
            fs::create_dir_all(&rdir).unwrap();
            let r = Raw {
                dir: rdir,
                cwd: root.clone(),
                env: vec![
                    ("PATH".into(), "/usr/bin:/bin".into()),
                    ("TERM".into(), "xterm-256color".into()),
                    ("LANG".into(), "C.UTF-8".into()),
                ],
                cmd: (
                    "/bin/sh".into(),
                    vec!["-c".into(), format!("cat '{}'; sleep 60", stream.display())],
                ),
            };
            terminal::start(&r, 80, 24).await.unwrap();
            let s = settle_screen(&r).await;
            terminal::kill_server(&r).await;
            s
        };
        let expected = redactor.scrub_screen(&source);
        fs::write(res.join("source.txt"), &source).unwrap();
        fs::write(res.join("source.redacted.txt"), &expected).unwrap();
        fs::write(res.join("view.txt"), &shown).unwrap();
        // The cursor row may differ by what the CLI blinks; compare the text rows byte for byte.
        // A render pane answers the CLI's own terminal queries (cursor position report) as text;
        // those echoed answers are not part of the frame.
        let echoed = |s: &str| {
            // The render pane's tty echoes the answer as "^[[24;2R".
            let s = s.replace("^[[", "\x1b[");
            let mut out = String::new();
            let mut rest = s.as_str();
            while let Some(i) = rest.find("\x1b[") {
                let tail = &rest[i + 2..];
                let n = tail
                    .find(|c: char| !(c.is_ascii_digit() || c == ';'))
                    .unwrap_or(tail.len());
                if tail[n..].starts_with('R') && n > 0 {
                    out.push_str(&rest[..i]);
                    rest = &tail[n + 1..];
                } else {
                    out.push_str(&rest[..i + 2]);
                    rest = tail;
                }
            }
            out.push_str(rest);
            out.lines()
                .map(|l| l.trim_end().to_owned())
                .collect::<Vec<_>>()
                .join("\n")
        };
        let (a, b) = (echoed(&expected), echoed(&shown));
        let (a, b) = (a.trim_end(), b.trim_end());
        let same = a == b;
        say!("frame byte-equal after redaction: {same}");
        if !same {
            let diff: Vec<String> = a
                .lines()
                .zip(b.lines())
                .enumerate()
                .filter(|(_, (x, y))| x != y)
                .map(|(i, (x, y))| format!("row {i}\n  src: {x:?}\n  view: {y:?}"))
                .collect();
            fs::write(
                res.join("diff.txt"),
                format!(
                    "rows {} vs {}\n{}\n",
                    a.lines().count(),
                    b.lines().count(),
                    diff.join("\n")
                ),
            )
            .unwrap();
        }
        // Resize steps: confirmed by the real window size.
        for (c, r) in [(120u16, 40u16), (60, 20)] {
            let got = viewer.resize(c, r).await;
            let real = terminal::run(
                t.as_ref(),
                &[
                    "display",
                    "-p",
                    "-t",
                    terminal::SESSION,
                    "#{window_width}x#{window_height}",
                ],
                None,
            )
            .await
            .map(|o| String::from_utf8_lossy(&o).trim().to_owned())
            .unwrap_or_default();
            let ok = got == Ok((c, r)) && real == format!("{c}x{r}");
            say!("resize {c}x{r}: viewer={got:?} tmux={real} ok={ok}");
            if !ok {
                failed.push(cli);
            }
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
        let f = terminal::facts(t.as_ref()).await;
        say!(
            "after: {}x{} history={}",
            f.map_or(0, |f| f.cols),
            f.map_or(0, |f| f.rows),
            f.map_or(0, |f| f.history)
        );
        // Revocation: the lane's life ends, the viewer is closed, the pane is killed.
        life.send_replace(true);
        let mut closed = false;
        for _ in 0..20 {
            if viewer.read(cursor).await.map(|p| p.closed).unwrap_or(true) {
                closed = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
        say!("revoked viewer closed: {closed}");
        terminal::kill_server(t.as_ref()).await;
        let gone = terminal::run(t.as_ref(), &["has-session", "-t", terminal::SESSION], None)
            .await
            .is_none();
        say!("pane killed: {gone}");
        if !closed || !gone {
            failed.push(cli);
        }
        fs::write(res.join("summary.txt"), &log).unwrap();
        let _ = fs::remove_dir_all(&root);
    }
    assert!(failed.is_empty(), "matrix failures: {failed:?}");
}

#[tokio::test]
async fn a_view_whose_member_left_the_crew_is_told_revoked_with_200_and_the_slot_closes() {
    let rig = rig_for("revoked200", STAND_IN, "claude");
    let crew = std::sync::Arc::new(std::sync::Mutex::new(json!({
        "subscriptions": [{"id": "sub", "profileId": rig.target.id}],
        "members": [{"id": "mira", "kind": "agent", "subscriptionId": "sub"}],
    })));
    let shared = crew.clone();
    let app: Shared = std::sync::Arc::new(Bridge {
        crew: mirror::Crew(std::sync::Arc::new(move || {
            Some(shared.lock().unwrap().clone())
        })),
        ..Bridge::default()
    });
    app.lanes
        .ensure(&rig.target, "mira", rig.spec())
        .await
        .unwrap();
    let a = view(
        &app,
        &rig,
        json!({"agentId":"mira","action":"attach","cols":100,"rows":30}),
    )
    .await
    .unwrap();
    let conn = a["connection"].as_str().unwrap().to_owned();
    crew.lock().unwrap()["members"] = json!([]);
    let r = view(
        &app,
        &rig,
        json!({"agentId":"mira","action":"read","connection":conn,"cursor":a["cursor"]}),
    )
    .await
    .unwrap();
    assert_eq!(r["state"], "revoked");
    assert_eq!(r["write"], false);
    assert_eq!(r["kind"], "claude");
    assert!(r.get("data").is_none());
    // A stranger who never had a view is still refused.
    assert_eq!(
        view(&app, &rig, json!({"agentId":"mira","action":"attach"}))
            .await
            .unwrap_err(),
        StatusCode::FORBIDDEN
    );
    assert!(
        app.lanes
            .get(&rig.target.id, "mira", Cli::Claude)
            .await
            .is_none(),
        "the lane went with the seat"
    );
}

#[tokio::test]
async fn an_excluded_member_gets_revoked_on_an_open_view_a_refusal_otherwise_and_loses_the_lane() {
    let rig = rig_for("excluded", STAND_IN, "claude");
    let app: Shared = std::sync::Arc::new(Bridge {
        crew: mirror::test_crew(&rig.target.id, &["zed-out"]),
        ..Bridge::default()
    });
    let (lane, _) = app
        .lanes
        .ensure(&rig.target, "zed-out", rig.spec())
        .await
        .unwrap();
    let a = view(
        &app,
        &rig,
        json!({"agentId":"zed-out","action":"attach","cols":100,"rows":30}),
    )
    .await
    .unwrap();
    let conn = a["connection"].as_str().unwrap().to_owned();
    app_core::exclusion::publish_excluded(["zed-out".to_owned()].into());
    let r = view(
        &app,
        &rig,
        json!({"agentId":"zed-out","action":"read","connection":conn,"cursor":a["cursor"]}),
    )
    .await;
    // Whatever other test shares the process-wide set, restore it before judging.
    app_core::exclusion::publish_excluded(Default::default());
    let r = r.unwrap();
    assert_eq!(r["state"], "revoked");
    assert_eq!(r["write"], false);
    assert!(!lane.alive().await, "the excluded member's lane was killed");
    app_core::exclusion::publish_excluded(["zed-out".to_owned()].into());
    let again = view(&app, &rig, json!({"agentId":"zed-out","action":"attach"})).await;
    app_core::exclusion::publish_excluded(Default::default());
    assert_eq!(again.unwrap_err(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn a_member_moved_to_another_profile_loses_the_native_lane_of_the_old_one_at_once() {
    let rig = rig_for("moved", STAND_IN, "claude");
    let app: Shared = std::sync::Arc::new(Bridge::default());
    let (lane, _) = app
        .lanes
        .ensure(&rig.target, "zed-moved", rig.spec())
        .await
        .unwrap();
    let crew = |profile: &str| {
        json!({
            "members": [{"id":"zed-moved","kind":"agent","subscriptionId":"s1"}],
            "subscriptions": [{"id":"s1","profileId":profile}],
        })
    };
    // Still on the same profile: the line stays.
    app.close_old_lines(&crew(&rig.target.id)).await;
    assert!(
        lane.alive().await,
        "a line of the current profile must stay"
    );
    // Moved to another profile: the old line ends now, not after the idle time.
    app.close_old_lines(&crew("p-another")).await;
    assert!(!lane.alive().await, "the old profile's line ended");
    // The same for a member with no assignment at all.
    let (again, _) = app
        .lanes
        .ensure(&rig.target, "zed-moved", rig.spec())
        .await
        .unwrap();
    app.close_old_lines(&json!({"members":[{"id":"zed-moved","kind":"agent"}],"subscriptions":[]}))
        .await;
    assert!(!again.alive().await);
}

fn terminal_signal(agent: &str) -> Option<app_core::activity::State> {
    app_core::activity::snapshot()
        .into_iter()
        .find(|s| s.source == app_core::activity::Source::Terminal && s.subject == agent)
        .map(|s| s.state)
}

#[tokio::test]
async fn a_lane_that_dies_or_fails_tells_the_watch_and_a_working_lane_says_it_recovered() {
    use app_core::activity::State;
    let rig = Rig::new("signals");
    let lanes = Lanes::default();
    let agent = "terminal-signals-a";
    let (lane, _) = lanes.ensure(&rig.target, agent, rig.spec()).await.unwrap();
    assert_eq!(terminal_signal(agent), Some(State::Recovered));
    lane.ask("раз").await.unwrap();
    assert_eq!(terminal_signal(agent), Some(State::Recovered));
    // The CLI's session is gone: the lane ended by itself.
    terminal::kill_server(lane.as_ref()).await;
    assert!(matches!(
        lanes.status(&rig.target.id, agent, Cli::Claude).await,
        Status::Ended(End::Stopped)
    ));
    assert_eq!(terminal_signal(agent), Some(State::Offline));
    // The next work starts a lane again: an explicit recovery.
    let (fresh, _) = lanes.ensure(&rig.target, agent, rig.spec()).await.unwrap();
    assert_eq!(terminal_signal(agent), Some(State::Recovered));
    // A turn that fails is an error of the line; one that works again clears it.
    assert!(fresh.ask("LIMIT").await.is_err());
    assert_eq!(terminal_signal(agent), Some(State::Failure));
    fresh.ask("снова").await.unwrap();
    assert_eq!(terminal_signal(agent), Some(State::Recovered));
    // Ending a lane on purpose (revoked) is not a fault.
    lanes.revoke_profile(&rig.target.id).await;
    assert_eq!(terminal_signal(agent), Some(State::Recovered));
    // A lane that cannot start is an error of the line.
    let other = "terminal-signals-b";
    let mut missing = rig.spec();
    missing.bin = rig.root.join("absent");
    assert!(lanes.ensure(&rig.target, other, missing).await.is_err());
    assert_eq!(terminal_signal(other), Some(State::Failure));
}

#[tokio::test]
async fn a_paired_machines_member_views_its_own_line_read_only_and_nothing_else() {
    let rig = rig_for("peer", STAND_IN, "claude");
    let app = bridge(&rig);
    let (mine, theirs) = (alias(1), alias(2));
    app.lanes
        .ensure(&rig.target, &mine, rig.spec())
        .await
        .unwrap();
    app.lanes
        .ensure(&rig.target, &theirs, rig.spec())
        .await
        .unwrap();
    let ask = |agent: &str, v: Value| {
        let mut v = v;
        v["agentId"] = agent.into();
        v
    };

    // Its own alias: attach, read, detach; the view cannot write.
    let a = view_as(
        &app,
        &rig,
        ask(&mine, json!({"action":"attach","cols":100,"rows":30})),
        true,
    )
    .await
    .unwrap();
    assert_eq!(a["state"], "live");
    assert_eq!(a["write"], false);
    let conn = a["connection"].as_str().unwrap().to_owned();
    let r = view_as(
        &app,
        &rig,
        ask(
            &mine,
            json!({"action":"read","connectionId":conn,"cursor":a["cursor"]}),
        ),
        true,
    )
    .await
    .unwrap();
    assert_eq!(r["write"], false);
    for action in ["input", "send", "keys"] {
        let w = view_as(
            &app,
            &rig,
            ask(
                &mine,
                json!({"action":action,"connectionId":conn,"data":"rm -rf /"}),
            ),
            true,
        )
        .await;
        assert!(w.is_err(), "{action} must be refused");
    }
    // The pair's line carried nothing in: only the stand-in's own start-up, no request of ours.
    assert!(
        !rig.target.home.join("requests").exists()
            || fs::read_to_string(rig.target.home.join("requests")).unwrap() == "0"
    );
    view_as(
        &app,
        &rig,
        ask(&mine, json!({"action":"detach","connectionId":conn})),
        true,
    )
    .await
    .unwrap();

    // A well-formed alias that has no line here (another pair's, an old grant's, or one not started yet) is told
    // `no-lane` and nothing else: no frames, no connection. A malformed alias or a crew id is refused: 403.
    let old_grant = alias(3);
    let none = view_as(
        &app,
        &rig,
        ask(&old_grant, json!({"action":"attach"})),
        true,
    )
    .await
    .unwrap();
    assert_eq!(none["state"], "no-lane");
    assert!(none.get("connection").is_none() && none.get("data").is_none());
    let sloppy = format!("peer_{}", "g".repeat(64));
    for agent in [sloppy.as_str(), "mira", "peer_short"] {
        let r = view_as(&app, &rig, ask(agent, json!({"action":"attach"})), true).await;
        assert_eq!(r.unwrap_err(), StatusCode::FORBIDDEN, "{agent}");
    }
    // The same alias asked by the local owner's path is not a crew member: refused, never served.
    let local = view_as(&app, &rig, ask(&mine, json!({"action":"attach"})), false).await;
    assert_eq!(local.unwrap_err(), StatusCode::FORBIDDEN);
    // A crew member through the local path works as it did.
    app.lanes
        .ensure(&rig.target, "mira", rig.spec())
        .await
        .unwrap();
    let crew = view_as(
        &app,
        &rig,
        json!({"agentId":"mira","action":"attach"}),
        false,
    )
    .await
    .unwrap();
    assert_eq!(crew["state"], "live");
}

#[tokio::test]
async fn a_revoked_pair_gets_revoked_on_an_open_view_and_403_after() {
    let rig = rig_for("peer-revoked", STAND_IN, "claude");
    let app = bridge(&rig);
    let mine = alias(7);
    app.lanes
        .ensure(&rig.target, &mine, rig.spec())
        .await
        .unwrap();
    let a = view_as(
        &app,
        &rig,
        json!({"agentId":mine,"action":"attach","cols":100,"rows":30}),
        true,
    )
    .await
    .unwrap();
    let conn = a["connection"].as_str().unwrap().to_owned();
    // The pair's line ends (what the owner's revoke does to its work).
    app.lanes
        .revoke_agent(&rig.target.id, &mine, Cli::Claude)
        .await;
    let read = json!({"agentId":mine,"action":"read","connectionId":conn,"cursor":a["cursor"]});
    let told = view_as(&app, &rig, read.clone(), true).await.unwrap();
    assert_eq!(told["state"], "revoked");
    assert_eq!(told["write"], false);
    assert_eq!(
        view_as(&app, &rig, read, true).await.unwrap_err(),
        StatusCode::FORBIDDEN
    );
}

#[test]
fn the_profile_config_is_private_from_its_first_byte() {
    let rig = Rig::new("config-mode");
    let home = rig.root.join("cfg-home");
    let work = rig.root.join("cfg-work");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&work).unwrap();
    // A leftover from an earlier run, created with a loose mode, must not be reused.
    let tmp = home.join(".claude.json.hornhoof");
    fs::write(&tmp, "x").unwrap();
    fs::set_permissions(&tmp, fs::Permissions::from_mode(0o644)).unwrap();
    prepare_claude_config(&home, &work).unwrap();
    let mode = fs::metadata(home.join(".claude.json"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    assert!(!tmp.exists());
}

/// The CLI looks up its trust entry by the real path of the folder it runs in. A work folder reached
/// through a symlink (macOS keeps temporary folders under /var, a link to /private/var) is trusted
/// under its real path, or the CLI stops at the trust dialog (Neon M01 stream 1 and 3, providers lane).
#[test]
fn the_trust_entry_names_the_real_path_of_the_work_folder() {
    let rig = Rig::new("config-real-path");
    let home = rig.root.join("trust-home");
    let real = rig.root.join("trust-real");
    let link = rig.root.join("trust-link");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&real).unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    prepare_claude_config(&home, &link).unwrap();
    let doc: Value = serde_json::from_slice(&fs::read(home.join(".claude.json")).unwrap()).unwrap();
    let projects = doc["projects"].as_object().unwrap();
    let key = fs::canonicalize(&real)
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert_eq!(projects[&key]["hasTrustDialogAccepted"], true);
    assert!(!projects.contains_key(link.to_string_lossy().as_ref()));
}
