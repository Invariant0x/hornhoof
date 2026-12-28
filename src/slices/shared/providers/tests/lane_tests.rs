// Stand-in CLI only: a small program that behaves like Claude Code's TUI (alternate screen,
// colours, Cyrillic, bracketed paste input, a session journal in the CLI's format and a request
// counter). No real CLI, account or network is involved.
use super::super::runtime::{filters::Redactor, terminal::Viewer};
use super::*;
use std::{fs, os::unix::fs::PermissionsExt};

/// A quiet far past the end of any reply.
const HOUR: Duration = Duration::from_secs(3600);

const STAND_IN: &str = r#"#!/usr/bin/python3
import os, sys, json, time, tty, hashlib, subprocess
args = sys.argv[1:]
def opt(name):
    return args[args.index(name) + 1] if name in args else None
home = os.environ["CLAUDE_CONFIG_DIR"]
session = opt("--session-id")
assert os.environ["TERM"] == "xterm-256color" and os.environ["LANG"] == "C.UTF-8"
assert os.environ["HOME"] == home and "BROWSER" in os.environ
assert "--dangerously-skip-permissions" in args
cwd = os.getcwd()
json.dump({"argv": args, "pid": os.getpid(), "cwd": cwd}, open(home + "/standin.json", "w"))
def put(s): os.write(1, s.encode())
trusted = False
try:
    cfg = json.load(open(home + "/.claude.json"))
    trusted = cfg.get("hasCompletedOnboarding") and cfg["projects"][cwd]["hasTrustDialogAccepted"]
except Exception:
    pass
# Another process of the profile wrote its older read over the folder's mark: this many starts find it gone.
if os.path.exists(home + "/lose-mark"):
    left = int(open(home + "/lose-mark").read())
    if left:
        open(home + "/lose-mark", "w").write(str(left - 1))
        json.dump({"hasCompletedOnboarding": True}, open(home + "/.claude.json", "w"))
        put("Trust this folder?\r\n > No, exit\r\n   Yes, I trust this folder\r\n")
        time.sleep(3600)
# A computer too busy to draw: the screen stays blank this many seconds.
if os.path.exists(home + "/slowstart"):
    time.sleep(float(open(home + "/slowstart").read()))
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
import signal
def redraw(*_):
    # A picker is drawn anew when its window changes its size.
    if os.path.exists(home + "/menu"):
        put("\x1b[2J\x1b[HSelect model\r\n")
signal.signal(signal.SIGWINCH, redraw)
buf = b""
count = 0
while True:
    data = os.read(0, 65536)
    if not data:
        break
    with open(home + "/keys", "ab") as f:
        f.write(data)
    if os.path.exists(home + "/menu"):
        # A picker somebody left open: it draws nothing for a paste, and Esc closes it.
        if data == b"\x1b":
            os.remove(home + "/menu")
            put("\r\n(closed)\r\n")
        continue
    buf += data
    if b"DRAWSLATE" in data:
        time.sleep(3)
    if b"DRAWLATE" in data and not os.path.exists(home + "/late"):
        open(home + "/late", "w").close()
        time.sleep(12)
    if b"DRAWN IN PARTS" in data:
        # The words are still being taken in: an Enter that comes meanwhile is lost.
        os.write(1, b"\r\nPasting...")
        time.sleep(0.6)
        import termios
        termios.tcflush(0, termios.TCIFLUSH)
    # The first Enter of such a letter is lost on the way.
    if b"LOSE ENTER" in buf and b"\r" in buf.split(b"\x1b[201~", 1)[-1] and b"\x1b[201~" in buf and not os.path.exists(home + "/lost"):
        open(home + "/lost", "w").close()
        pasted, after = buf.split(b"\x1b[201~", 1)
        buf = pasted + b"\x1b[201~" + after.replace(b"\r", b"", 1)
        continue
    if b"\x1b[201~" in buf:
        os.write(1, b"\r\n[Pasted %s]" % os.urandom(3).hex().encode())
        if b"QUOTED" in buf:
            # The words stand in the input box as they are.
            os.write(1, b"\r\n" + buf.split(b"\x1b[200~", 1)[-1].split(b"\x1b[201~", 1)[0].replace(b"\n", b"\r\n"))
    while b"\x1b[200~" in buf and b"\x1b[201~" in buf and b"\r" in buf.split(b"\x1b[201~", 1)[1]:
        head, rest = buf.split(b"\x1b[200~", 1)
        body, tail = rest.split(b"\x1b[201~", 1)
        buf = tail.split(b"\r", 1)[1]
        prompt = body.decode()
        if "NOT TAKEN" in prompt:
            continue
        count += 1
        open(home + "/requests", "w").write(str(count))
        with open(home + "/prompts.jsonl", "a") as f:
            f.write(json.dumps(prompt, ensure_ascii=False) + "\n")
        write({"type": "user", "message": {"role": "user", "content": prompt}, "uuid": "u%d" % count})
        put("\r\n\x1b[32m> \x1b[0m" + prompt.split("\n")[0][:60] + "\r\n")
        if "LEAVE" in prompt:
            # A program left running in a session of its own, as a CLI's shell starts its commands.
            left = subprocess.Popen(["sleep", "300"], start_new_session=True, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            open(home + "/left", "w").write(str(left.pid))
        if "SLOW" in prompt:
            time.sleep(2)
        if "LIMIT" in prompt:
            write({"type": "assistant", "isApiErrorMessage": True, "message": {"id": "e", "model": "<synthetic>", "role": "assistant", "content": [{"type": "text", "text": "Claude usage limit reached"}], "stop_reason": "stop_sequence"}})
            continue
        # As 2.1.355 writes a message: one line for each content block, the final stop_reason already on every one
        # of them, and after the turn the CLI's own record of it.
        def say(block, stop="end_turn"):
            write({"type": "assistant", "message": {"id": "m%d" % count, "model": "claude-standin-" + (opt("--model") or "auto"), "role": "assistant", "content": [block], "stop_reason": stop}})
        def ended():
            write({"type": "system", "subtype": "turn_duration", "durationMs": 1})
        answer = "ответ #%d: %s" % (count, prompt.split("\n")[0][:30])
        if "BIG" in prompt:
            # More than one read of the journal, and one line longer than a whole read.
            for size in (2, 2, 5):
                write({"type": "user", "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "t", "content": "x" * (size << 20)}]}})
        if "HANGS" in prompt:
            # A long command that says nothing.
            say({"type": "tool_use", "id": "t%d" % count, "name": "Bash", "input": {}}, "tool_use")
            continue
        if "JOURNAL" in prompt:
            # A recorded turn as it stands, each line long enough alone for the lane to read it.
            for line in open(home + "/recorded.jsonl").read().splitlines()[1:]:
                time.sleep(0.6)
                with open(journal, "a") as f:
                    f.write(line + "\n")
            continue
        if "OLDSTYLE" in prompt:
            # An older CLI: no stop on the thinking line, no record of the turn's end.
            say({"type": "thinking", "thinking": "..."}, None)
            time.sleep(0.4)
            say({"type": "text", "text": answer})
            continue
        say({"type": "thinking", "thinking": "..."})
        time.sleep(0.4)
        if "SILENT" in prompt:
            continue
        put("\x1b[33m" + answer + "\x1b[0m\r\n")
        say({"type": "text", "text": answer})
        if "TWICE" in prompt:
            time.sleep(0.6)
            say({"type": "text", "text": "и ещё"})
        if "UNMARKED" not in prompt:
            ended()
"#;

/// A fresh, empty folder for a stand-in home in the slice's own scratch folder of lane rigs: a profile home
/// the lane reaches only through a held folder (`session::grant_of`), as a granted one in the server.
/// The name of a folder of a rig inside the held folder of rigs.
fn grant_rel(path: &Path) -> PathBuf {
    super::super::session::grant_of(path).unwrap().1
}

fn rig_root(name: &str) -> PathBuf {
    super::super::session::rig_root(name)
}

/// Runs `command` (this test binary, in the environment it was given) on the calling test alone: what it
/// printed, once that one test ran there and passed.
fn passed_alone(command: &mut std::process::Command) -> String {
    let current = std::thread::current().name().unwrap().to_string();
    let output = command
        .args(["--exact", &current, "--test-threads=1", "--nocapture"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let printed = format!(
        "stdout:\n{stdout}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "{printed}"
    );
    printed
}

/// `true` in the child: the calling test again in a process of its own, with `marker` and `vars` set. In the
/// parent `false`, once it passed there.
pub(in super::super) fn alone_with(marker: &str, vars: &[(&str, &std::ffi::OsStr)]) -> bool {
    if std::env::var_os(marker).is_some() {
        return true;
    }
    passed_alone(
        std::process::Command::new(std::env::current_exe().unwrap())
            .env(marker, "1")
            .envs(vars.iter().copied()),
    );
    false
}

/// The calling test again in a process of its own with a cleared environment, in which `marker`, `HOME`,
/// `TMPDIR`, `APP_DATA_DIR` and `HORNHOOF_PRIVATE_DIR` name `dir`; `vars` are set after them. Returns what
/// it printed, once it passed there.
pub(in super::super) fn clean_child(marker: &str, dir: &Path, vars: &[(&str, PathBuf)]) -> String {
    let own = [
        marker,
        "HOME",
        "TMPDIR",
        "APP_DATA_DIR",
        "HORNHOOF_PRIVATE_DIR",
    ];
    passed_alone(
        std::process::Command::new(std::env::current_exe().unwrap())
            .env_clear()
            .envs(own.map(|name| (name, dir)))
            .envs(vars.iter().map(|(name, value)| (name, value))),
    )
}

/// A `tmux` in `dir` that is `script`, with the machine's own tmux for `@TMUX@`.
fn tmux_script(dir: &Path, script: &str) -> PathBuf {
    let tmux = dir.join("tmux");
    let script = script.replace("@TMUX@", &system_tmux().to_string_lossy());
    fs::write(&tmux, script).unwrap();
    fs::set_permissions(&tmux, fs::Permissions::from_mode(0o700)).unwrap();
    tmux
}

pub(in super::super) struct Rig {
    root: PathBuf,
    pub(in super::super) target: Target,
    // A lane cuts its answer short on a company Stop; another test of this binary may turn Stop on.
    _pause: app_platform::work::PauseTestReader,
}
impl Rig {
    pub(in super::super) fn new(name: &str) -> Self {
        // A lane asks the stored crew when it starts (`Lanes::granted`), and a test run alone, or the child
        // process a test starts, has no catalog installed yet.
        super::super::super::ensure_catalog();
        let root = rig_root(&format!("{}-{name}", std::process::id()));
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
            _pause: app_platform::work::pause_test_reader(),
        }
    }
    pub(in super::super) fn spec(&self) -> Spec {
        Spec {
            cli: Cli::Claude,
            bin: self.root.join("claude"),
            lead: vec![],
            model: Some("sonnet".into()),
            effort: Some("high".into()),
        }
    }
    pub(in super::super) fn count(&self) -> u32 {
        fs::read_to_string(self.target.home.join("requests"))
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0)
    }
    fn file_text(&self, name: &str) -> Option<String> {
        fs::read_to_string(self.target.home.join(name)).ok()
    }
    fn standin(&self) -> Value {
        serde_json::from_slice(&fs::read(self.target.home.join("standin.json")).unwrap()).unwrap()
    }
}
impl Drop for Rig {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
        // This test's lanes (their sockets and work folders); the folder of this process goes once it is
        // empty: `remove_dir` never removes a folder another test of this process still uses.
        let lanes = super::test_profile_lanes(&self.target.id);
        for line in fs::read_dir(&lanes).into_iter().flatten().flatten() {
            super::drop_temp(Path::new(&line.file_name()));
        }
        let _ = fs::remove_dir_all(&lanes);
        if let Some(root) = lanes.parent() {
            let _ = fs::remove_dir(root);
        }
    }
}

fn rec(v: Value) -> Option<Record> {
    claude_record(&v.to_string())
}

/// The lines stand below the ship's private folder, not in `/tmp`: their sockets still fit there.
#[test]
fn a_ships_private_folder_leaves_room_for_a_lines_socket() {
    for below in ["lanes/0123456789ab/tmux.sock", "lane-cx01234567/app.sock"] {
        let whole = format!("/var/lib/hornhoof-private/agent-runtime/run/{below}");
        assert!(whole.len() <= terminal::SOCKET_PATH_MAX, "{whole}");
    }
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
    let ended = serde_json::json!({"type":"system","subtype":"turn_duration","durationMs":1});
    assert_eq!(rec(ended.clone()), Some(Record::End));
    let mut side = ended;
    side["isSidechain"] = true.into();
    assert_eq!(rec(side), None);
    assert_eq!(
        rec(serde_json::json!({"type":"system","subtype":"other"})),
        None
    );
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
    let mut all = vec![
        Record::User,
        text("часть", None),
        text("часть", None),
        text("конец", Some("end_turn")),
    ];
    // A final stop on one line is not yet the end; the turn's record is.
    assert_eq!(
        fold(&all),
        Progress::Writing {
            text: "часть\n\nконец".into(),
            tail: Tail::Stopped { texted: true }
        }
    );
    assert_eq!(ripe(&fold(&all), END_SETTLE - POLL), None);
    assert_eq!(
        ripe(&fold(&all), END_SETTLE),
        Some(Ok("часть\n\nконец".into()))
    );
    all.push(Record::End);
    assert_eq!(fold(&all), Progress::Done(Ok("часть\n\nконец".into())));
    let open = vec![Record::User, text("пишу", None)];
    assert_eq!(
        fold(&open),
        Progress::Writing {
            text: "пишу".into(),
            tail: Tail::Text
        }
    );
    // A tool call is not the end.
    let tool_use = vec![Record::User, text("шаг", Some("tool_use"))];
    assert_eq!(ripe(&fold(&tool_use), HOUR), None);
    // Thinking (redacted or not) that already says `end_turn`: the text is still to come.
    let hidden = |kind: &str, stop: &str| {
        rec(serde_json::json!({"type":"assistant","message":{"id":"m2","content":[{"type":kind}],"stop_reason":stop}})).unwrap()
    };
    for kind in ["thinking", "redacted_thinking"] {
        let silent = vec![Record::User, hidden(kind, "end_turn")];
        assert_eq!(ripe(&fold(&silent), END_SETTLE), None);
        assert_eq!(ripe(&fold(&silent), QUIET), Some(Err(Said::Failed)));
        assert_eq!(
            fold(&[Record::User, hidden(kind, "end_turn"), Record::End]),
            Progress::Done(Err(Said::Failed))
        );
    }
    // A step before a tool keeps its words; the thinking of the next message waits for that message's text.
    let mut steps = vec![
        Record::User,
        text("шаг", Some("tool_use")),
        hidden("thinking", "tool_use"),
    ];
    assert_eq!(ripe(&fold(&steps), HOUR), None);
    steps.push(hidden("thinking", "end_turn"));
    assert_eq!(ripe(&fold(&steps), END_SETTLE), None);
    // The answer is the last message of the turn; what was said beside a tool on the way is not in it.
    let of = |id: &str, block: serde_json::Value, stop: &str| {
        rec(serde_json::json!({"type":"assistant","message":{"id":id,"content":[block],"stop_reason":stop}})).unwrap()
    };
    let words = |t: &str| serde_json::json!({"type":"text","text":t});
    let tool = || serde_json::json!({"type":"tool_use","name":"Bash"});
    let mut turn = vec![
        Record::User,
        of("a", words("смотрю файл"), "tool_use"),
        of("a", tool(), "tool_use"),
        of("b", words("готово"), "end_turn"),
        of("b", words("{\"action\":\"tasks\"}"), "end_turn"),
    ];
    let said = "готово\n\n{\"action\":\"tasks\"}";
    assert_eq!(ripe(&fold(&turn), END_SETTLE), Some(Ok(said.into())));
    turn.push(Record::End);
    assert_eq!(fold(&turn), Progress::Done(Ok(said.into())));
    // A turn that ended at a tool answers with the last words said in it.
    let mute = [
        Record::User,
        of("a", words("смотрю файл"), "tool_use"),
        of("b", tool(), "tool_use"),
        Record::End,
    ];
    assert_eq!(fold(&mute), Progress::Done(Ok("смотрю файл".into())));
    // An Esc ends the turn: what a person types after it is not the answer to the letter.
    for note in [
        "[Request interrupted by user]",
        "[Request interrupted by user for tool use]",
    ] {
        let cut = rec(
            serde_json::json!({"type":"user","message":{"role":"user","content":[{"type":"text","text":note}]}}),
        );
        let after = vec![
            Record::User,
            text("шаг", Some("tool_use")),
            cut.unwrap(),
            Record::User,
            text("другое", Some("end_turn")),
            Record::End,
        ];
        assert_eq!(fold(&after), Progress::Done(Err(Said::Failed)));
        assert!(over(&after[..3], Duration::ZERO), "the line is free again");
        // One that came after the whole answer takes nothing from it.
        let late = rec(serde_json::json!({"type":"user","message":{"role":"user","content":note}}));
        let whole = [Record::User, text("ответ", Some("end_turn")), late.unwrap()];
        assert_eq!(fold(&whole), Progress::Done(Ok("ответ".into())));
    }
    let limit = vec![
        Record::User,
        Record::Assistant {
            text: "Claude usage limit reached".into(),
            message: None,
            stop: None,
            error: true,
            split: true,
        },
    ];
    assert_eq!(fold(&limit), Progress::Done(Err(Said::Limit)));
    let other = vec![
        Record::User,
        Record::Assistant {
            text: "Internal error".into(),
            message: None,
            stop: None,
            error: true,
            split: true,
        },
    ];
    assert_eq!(fold(&other), Progress::Done(Err(Said::Failed)));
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

/// Lines that start at once on a busy computer draw late, later than a drawn screen may take to stand still.
/// None is anybody's decision: every letter waits for its line and is answered.
#[tokio::test]
async fn lines_that_draw_late_answer_every_letter_and_refuse_none() {
    let rig = Rig::new("slow-starts");
    fs::create_dir_all(&rig.target.home).unwrap();
    fs::write(rig.target.home.join("slowstart"), "7").unwrap();
    let lanes = Lanes::default();
    let agents = ["a1", "a2", "a3", "a4", "a5", "a6", "a7", "a8"];
    let answers = futures_util::future::join_all(agents.map(|agent| {
        let (lanes, rig) = (&lanes, &rig);
        async move {
            let (lane, _) = lanes.ensure(&rig.target, agent, rig.spec()).await?;
            lane.ask(agent).await
        }
    }))
    .await;
    for (agent, answer) in agents.iter().zip(answers) {
        let answer = answer.unwrap_or_else(|why| panic!("{agent}: {why}"));
        assert!(answer.ends_with(agent), "{agent}: {answer}");
    }
    lanes.revoke_profile(&rig.target.id).await;
}

#[tokio::test]
async fn a_lane_reports_the_model_its_cli_really_took_and_the_setting_it_runs_with() {
    // F46: left to the CLI, the profile showed "Automatic"; the journal says which model answered.
    let rig = Rig::new("facts");
    let lanes = Lanes::default();
    let mut auto = rig.spec();
    auto.model = None;
    auto.effort = None;
    let (lane, _) = lanes.ensure(&rig.target, "mira", auto).await.unwrap();
    assert_eq!(
        lane.actual().await,
        RuntimeFacts::default(),
        "nothing is known before the CLI answers"
    );
    lane.ask("Какая модель?").await.unwrap();
    assert_eq!(
        reported(lane.actual().await.to_json()),
        serde_json::json!({"model":"claude-standin-auto","modelSource":"cli","via":"journal"})
    );
    // A chosen model and effort: the setting until the journal names a model; the effort stays the setting.
    let (chosen, _) = lanes.ensure(&rig.target, "hugo", rig.spec()).await.unwrap();
    assert_eq!(
        chosen.actual().await.to_json(),
        serde_json::json!({"model":"sonnet","effort":"high","modelSource":"setting","effortSource":"setting"})
    );
    chosen.ask("LIMIT").await.ok();
    assert_eq!(
        chosen.actual().await.model.as_deref(),
        Some("sonnet"),
        "an error line names no model"
    );
    chosen.ask("Ещё").await.unwrap();
    assert_eq!(
        reported(chosen.actual().await.to_json()),
        serde_json::json!({
            "model": "claude-standin-sonnet", "effort": "high",
            "modelSource": "cli", "effortSource": "setting", "via": "journal"
        })
    );
    lanes.revoke_profile(&rig.target.id).await;
}

/// A reported fact without its time, after checking that the time is there.
fn reported(mut v: Value) -> Value {
    let at = v.as_object_mut().and_then(|o| o.remove("confirmedAt"));
    assert!(
        at.is_some_and(|t| t.as_u64().is_some_and(|t| t > 0)),
        "confirmedAt in {v}"
    );
    v
}

#[tokio::test]
async fn a_card_without_a_live_line_is_given_the_assignment_and_never_an_invented_model() {
    // F46 v2: no live line, nothing kept: the member's choice, as the CLI would be given it.
    let rig = Rig::new("assigned");
    let crew = serde_json::json!({
        "subscriptions": [{"id": "sub", "profileId": rig.target.id}],
        "members": [
            {"id": "ann", "kind": "agent", "subscriptionId": "sub", "model": "claude-sonnet", "effort": "xhigh"},
            {"id": "bob", "kind": "agent", "subscriptionId": "sub", "model": "auto", "effort": "auto"},
            {"id": "cy", "kind": "agent", "subscriptionId": "sub", "model": "claude-opus"}
        ]
    });
    let app: Shared = std::sync::Arc::new(Bridge {
        crew: mirror::Crew(std::sync::Arc::new(move || Some(crew.clone()))),
        ..Bridge::default()
    });
    let ask = |agent: &str| serde_json::json!({"agentId": agent, "action": "facts"});
    assert_eq!(
        view(&app, &rig, ask("ann")).await.unwrap(),
        serde_json::json!({"model":"claude-sonnet","effort":"xhigh","modelSource":"setting","effortSource":"setting"})
    );
    // "Auto" with nothing reported: no field, no model made up.
    assert_eq!(
        view(&app, &rig, ask("bob")).await.unwrap(),
        serde_json::json!({})
    );
    assert_eq!(
        view(&app, &rig, ask("cy")).await.unwrap(),
        serde_json::json!({"model":"claude-opus","modelSource":"setting"})
    );
    // Nothing was started for a card.
    assert!(
        app.lanes
            .get(&rig.target.id, "ann", Cli::Claude)
            .await
            .is_none()
    );
}

/// A line whose terminal a person has open is not idle: no room is made by closing it under their hands.
#[tokio::test]
async fn a_line_a_person_is_looking_at_is_not_idle() {
    use super::super::capacity::Lines;
    let rig = Rig::new("watched");
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    assert_eq!(lane.ask("первый").await.unwrap(), "ответ #1: первый");
    assert!(
        lanes.look(false).await.1.is_some(),
        "nobody looks: it is idle"
    );
    // Held while the view is open: a dropped one reads as the lane's end.
    let (_held, life) = tokio::sync::watch::channel(false);
    let viewer = Viewer::attach(lane.clone(), 100, 30, lane.redactor(), life)
        .await
        .unwrap();
    viewer.read(0).await.unwrap();
    assert_eq!(lanes.look(false).await, (true, None));
    assert!(!lanes.end_idlest(false).await);
    assert!(lane.alive().await);
    viewer.close().await;
    lanes.revoke_profile(&rig.target.id).await;
}

#[tokio::test]
async fn viewing_never_asks_the_model_and_closing_the_view_keeps_the_work() {
    let rig = Rig::new("view");
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    assert_eq!(lane.ask("первый").await.unwrap(), "ответ #1: первый");
    let pid = lane.pid().await.unwrap();
    // Held while the view is open: a dropped one reads as the lane's end.
    let (_held, life) = tokio::sync::watch::channel(false);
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
    assert_eq!(
        lane.ask("LIMIT please").await.unwrap_err(),
        Cli::Claude.says(Said::Limit)
    );
    assert_eq!(lane.ask("после").await.unwrap(), "ответ #2: после");
    lanes.revoke_profile(&rig.target.id).await;
}

/// A limit of a native line is its reason, told by the kind of the failure (`Said::Limit`), never by its words:
/// the 502 says `limit` beside the line's own sentence. A turn that answers leaves no reason behind. The status of
/// a model behind a gateway names the reason the same way.
#[tokio::test]
async fn a_limit_of_a_native_line_is_the_reason_of_its_502() {
    use super::super::{chat_answer, console};
    use axum::http::StatusCode;
    use serde_json::json;
    let rig = Rig::new("limit-reason");
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    let said = lane.ask("LIMIT please").await.unwrap_err();
    let why = lane.failure();
    assert_eq!(why, Some(failure::Reason::Limit));
    assert_eq!(lane.failure(), None, "the reason is told once");

    let hub = console::Hub::default();
    let turn = hub.reserve(&rig.target.id, "limit-agent", None).unwrap();
    let reply = chat_answer(
        Err(failure::marked(why, said)),
        &turn,
        "limit-agent",
        false,
        None,
    );
    assert_eq!(reply.status(), StatusCode::BAD_GATEWAY);
    let body = axum::body::to_bytes(reply.into_body(), 1024).await.unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap(),
        json!({"error": Cli::Claude.says(Said::Limit), "reason": "limit"})
    );

    assert_eq!(lane.ask("после").await.unwrap(), "ответ #2: после");
    assert_eq!(lane.failure(), None);
    for (status, why) in [
        (429, Some(failure::Reason::Limit)),
        (401, Some(failure::Reason::SignIn)),
        (403, Some(failure::Reason::SignIn)),
        (0, None),
        (200, None),
        (402, None),
        (404, None),
        (413, None),
        (500, None),
        (502, None),
        (504, None),
    ] {
        assert_eq!(failure::Reason::of(status), why, "{status}");
    }
    lanes.revoke_profile(&rig.target.id).await;
}

/// No room for one more line, or its turn is taken: the answer the inbox waits on, not a failure.
#[tokio::test]
async fn a_busy_line_is_answered_as_busy() {
    use super::super::{chat_answer, console};
    use axum::http::StatusCode;
    let hub = console::Hub::default();
    let turn = hub.reserve("busy-profile", "busy-agent", None).unwrap();
    let reply = chat_answer(
        Err(super::BUSY.to_owned()),
        &turn,
        "busy-agent",
        false,
        None,
    );
    assert_eq!(reply.status(), StatusCode::CONFLICT);
    let body = axum::body::to_bytes(reply.into_body(), 1024).await.unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap()["code"],
        "busy"
    );
}

/// One lane, one message, its answer; bounded so that a turn the lane never ends fails the test.
async fn one_turn(rig: &Rig, prompt: &str) -> Result<String, String> {
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    let said = tokio::time::timeout(Duration::from_secs(40), lane.ask(prompt))
        .await
        .expect("the turn never ended");
    lanes.revoke_profile(&rig.target.id).await;
    said
}

/// Claude Code 2.1.355: the thinking line already says `end_turn` and stands alone for a moment before the
/// text line. A real journal of such a turn, every string replaced.
#[tokio::test]
async fn a_turn_that_begins_with_thinking_is_read_to_its_text() {
    let rig = Rig::new("journal-355");
    fs::create_dir_all(&rig.target.home).unwrap();
    fs::write(
        rig.target.home.join("recorded.jsonl"),
        include_str!("claude_355_turn.jsonl"),
    )
    .unwrap();
    assert_eq!(one_turn(&rig, "JOURNAL").await, Ok("made-up text".into()));
}

#[tokio::test]
async fn every_text_block_of_a_message_is_in_the_reply() {
    let rig = Rig::new("two-blocks");
    assert_eq!(
        one_turn(&rig, "TWICE").await,
        Ok("ответ #1: TWICE\n\nи ещё".into())
    );
}

/// Without the CLI's record of the turn's end the reply is complete once nothing new has come for a while.
#[tokio::test]
async fn a_reply_without_the_turns_end_record_is_complete_after_a_short_quiet() {
    for prompt in ["UNMARKED TWICE", "OLDSTYLE"] {
        let rig = Rig::new(&format!("unmarked-{}", &prompt[..2]));
        let said = one_turn(&rig, prompt).await.unwrap();
        assert!(said.starts_with("ответ #1: "), "{said}");
        assert_eq!(said.ends_with("и ещё"), prompt.contains("TWICE"), "{said}");
    }
}

/// A final stop with no text is not an end at once, and not a wait for the whole turn's time either.
#[tokio::test]
async fn a_final_stop_that_no_text_follows_fails_after_a_bounded_wait() {
    let rig = Rig::new("silent");
    let began = Instant::now();
    assert_eq!(
        one_turn(&rig, "SILENT").await,
        Err(Cli::Claude.says(Said::Failed))
    );
    assert!(
        began.elapsed() >= QUIET,
        "gave up too soon: {:?}",
        began.elapsed()
    );
}

/// No clock ends a letter the CLI has not taken: the line waits, and only an end of the line cuts the wait.
#[tokio::test]
async fn a_letter_the_cli_has_not_taken_is_waited_for_until_the_line_ends() {
    let rig = Rig::new("not-taken");
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    let revoke = async {
        tokio::time::sleep(Duration::from_secs(4)).await;
        assert!(terminal::session_alive(lane.as_ref()).await);
        lanes.revoke_profile(&rig.target.id).await;
    };
    let (answer, ()) = tokio::join!(lane.ask("NOT TAKEN"), revoke);
    assert_eq!(answer, Err(Cli::Claude.says(Said::Failed)));
}

#[tokio::test]
async fn an_enter_that_was_lost_is_pressed_again() {
    let rig = Rig::new("lost-enter");
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    let answer = tokio::time::timeout(Duration::from_secs(30), lane.ask("LOSE ENTER")).await;
    assert_eq!(answer, Ok(Ok("ответ #1: LOSE ENTER".into())));
    assert!(rig.target.home.join("lost").exists());
    assert_eq!(rig.count(), 1);
    lanes.revoke_profile(&rig.target.id).await;
}

/// A CLI draws a long paste in parts and drops the Enter that comes before it has all the words. The letter waited
/// for ever then: the screen was no longer the one the Enter had found.
#[tokio::test]
async fn an_enter_waits_until_the_paste_is_drawn() {
    let rig = Rig::new("parts-enter");
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    let letter = "DRAWN IN PARTS";
    let answer = tokio::time::timeout(Duration::from_secs(30), lane.ask(letter)).await;
    assert_eq!(answer, Ok(Ok("ответ #1: DRAWN IN PARTS".into())));
    assert_eq!(rig.count(), 1);
    lanes.revoke_profile(&rig.target.id).await;
}

/// Agents write about sign-ins and trust: a letter that quotes the owner's question is not that question.
#[tokio::test]
async fn a_letter_that_quotes_the_trust_screen_goes_out() {
    let rig = Rig::new("quoted-trust");
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    let letter = "QUOTED\nTrust this folder?\n  No, exit\n  Yes, I trust this folder";
    assert!(super::super::consent::owner_action("claude", letter).is_some());
    let answer = tokio::time::timeout(Duration::from_secs(30), lane.ask(letter)).await;
    assert_eq!(answer, Ok(Ok("ответ #1: QUOTED".into())));
    lanes.revoke_profile(&rig.target.id).await;
}

/// Lines are not ended for memory before their first letter: the one who started it is about to ask.
#[tokio::test]
async fn a_line_is_not_ended_for_memory_before_its_first_letter() {
    use super::super::capacity::Lines;
    let rig = Rig::new("unasked");
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    assert!(!lanes.end_idlest(false).await);
    assert_eq!(lane.ask("первое").await, Ok("ответ #1: первое".into()));
    assert!(lanes.end_idlest(false).await);
}

/// tmux of a starved ship: a start, a paste and, once asked for, the size take longer than five seconds.
const STARVED_TMUX: &str = r#"#!/bin/sh
case " $* " in
  *" new-session "*|*" paste-buffer "*) sleep 7 ;;
  *" display-message "*) if rm '@SLOW@' 2>/dev/null; then sleep 7; fi ;;
esac
exec "@TMUX@" "$@"
"#;

#[tokio::test]
async fn a_slow_tmux_kills_neither_a_start_nor_a_letter() {
    const MARK: &str = "HORNHOOF_STARVED_TMUX_CHILD";
    const SLOW: &str = "HORNHOOF_STARVED_TMUX_PATH";
    if std::env::var_os(MARK).is_none() {
        let dir = super::super::staging::Scratch::temporary().unwrap();
        let slow = dir.0.join("slow");
        let script = STARVED_TMUX.replace("@SLOW@", &slow.to_string_lossy());
        let tmux = tmux_script(&dir.0, &script);
        alone_with(
            MARK,
            &[
                (SLOW, slow.as_os_str()),
                ("HORNHOOF_TMUX_BIN", tmux.as_os_str()),
            ],
        );
        return;
    }
    let slow = PathBuf::from(std::env::var_os(SLOW).unwrap());
    let rig = Rig::new("starved");
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    fs::write(&slow, "").unwrap();
    assert_eq!(lane.ask("первое").await, Ok("ответ #1: первое".into()));
    assert!(!slow.exists(), "the size was not asked");
    lanes.revoke_profile(&rig.target.id).await;
}

/// tmux that says no size once a letter was pasted.
const SIZELESS_TMUX: &str = r#"#!/bin/sh
case " $* " in
  *" paste-buffer "*) : > "$0.pasted" ;;
  *history_size*) if [ -e "$0.pasted" ]; then exit 1; fi ;;
esac
exec "@TMUX@" "$@"
"#;

#[tokio::test]
async fn a_size_that_is_never_said_does_not_hold_a_letter_for_ever() {
    const MARK: &str = "HORNHOOF_SIZELESS_TMUX_CHILD";
    if std::env::var_os(MARK).is_none() {
        let dir = super::super::staging::Scratch::temporary().unwrap();
        let tmux = tmux_script(&dir.0, SIZELESS_TMUX);
        alone_with(MARK, &[("HORNHOOF_TMUX_BIN", tmux.as_os_str())]);
        return;
    }
    let rig = Rig::new("sizeless");
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    let answer = tokio::time::timeout(SHOWN + Duration::from_secs(20), lane.ask("первое")).await;
    assert!(matches!(answer, Ok(Err(_))), "{answer:?}");
    lanes.revoke_profile(&rig.target.id).await;
}

/// tmux that never comes back from a paste.
const SILENT_TMUX: &str = r#"#!/bin/sh
case " $* " in
  *" paste-buffer "*) exec sleep 600 ;;
esac
exec "@TMUX@" "$@"
"#;

#[tokio::test]
async fn a_stop_and_a_revocation_cut_the_wait_on_a_silent_tmux() {
    const MARK: &str = "HORNHOOF_SILENT_TMUX_CHILD";
    if std::env::var_os(MARK).is_none() {
        let dir = super::super::staging::Scratch::temporary().unwrap();
        let tmux = tmux_script(&dir.0, SILENT_TMUX);
        alone_with(MARK, &[("HORNHOOF_TMUX_BIN", tmux.as_os_str())]);
        return;
    }
    let rig = Rig::new("silent-tmux");
    let lanes = Lanes::default();
    let soon = Duration::from_secs(30);
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    let stop = async {
        tokio::time::sleep(Duration::from_secs(2)).await;
        app_core::pause::set(true);
    };
    let (answer, ()) = tokio::join!(tokio::time::timeout(soon, lane.ask("письмо")), stop);
    assert_eq!(answer, Ok(Err(PAUSED.into())));
    app_core::pause::set(false);
    let (next, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    let revoke = async {
        tokio::time::sleep(Duration::from_secs(2)).await;
        lanes.revoke_profile(&rig.target.id).await;
    };
    let (answer, ()) = tokio::join!(tokio::time::timeout(soon, next.ask("письмо")), revoke);
    assert_eq!(answer, Ok(Err(Cli::Claude.says(Said::Failed))));
    assert_eq!(rig.count(), 0);
}

/// The caller of `asked` gives up when the CLI has taken the letter and has not answered yet.
async fn left_behind(rig: &Rig, asked: impl Future) {
    let before = rig.count();
    let taken = async {
        while rig.count() == before {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    };
    tokio::select! {
        _ = asked => panic!("answered before the caller gave up"),
        () = taken => {}
    }
}

#[tokio::test]
async fn a_reply_that_overlaps_a_new_message_is_waited_for_not_mixed() {
    let rig = Rig::new("overlap");
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    // The caller gives up while the CLI is still writing.
    left_behind(&rig, lane.ask("SLOW первое")).await;
    // Short memory does not end it either: the turn would be paid twice.
    assert!(!super::super::capacity::Lines::end_idlest(&lanes, false).await);
    let answer = lane.ask("второе").await.unwrap();
    assert_eq!(answer, "ответ #2: второе");
    assert_eq!(rig.count(), 2);
    lanes.revoke_profile(&rig.target.id).await;
}

#[tokio::test]
async fn a_turn_dropped_before_its_end_stops_the_cli_and_a_turn_that_returned_sends_nothing() {
    let rig = Rig::new("cut");
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    let cut = Cut::new(&lane);
    lane.ask("первое").await.unwrap();
    cut.over();
    assert!(!keys(&rig).ends_with(b"\x1b"));
    let asked = async {
        let cut = Cut::new(&lane);
        let _ = lane.ask("SLOW второе").await;
        cut.over();
    };
    left_behind(&rig, asked).await;
    let before = keys(&rig).len();
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(
        keys(&rig).ends_with(b"\x1b") || keys(&rig)[before..].contains(&0x1b),
        "no Esc reached the CLI"
    );
    lanes.revoke_profile(&rig.target.id).await;
}

/// The process runs still (a killed one that nobody has waited for yet does not).
#[cfg(target_os = "linux")]
fn running(pid: &str) -> bool {
    fs::read_to_string(format!("/proc/{pid}/stat"))
        .is_ok_and(|stat| !stat.rsplit_once(')').is_some_and(|s| s.1.starts_with(" Z")))
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_program_left_by_a_finished_turn_outlives_the_line_and_goes_with_its_removal() {
    let rig = Rig::new("left");
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    lane.ask("LEAVE сервер").await.unwrap();
    let left = rig.file_text("left").unwrap();
    // An ordinary end of the line: idle, or another model.
    lane.stop().await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(running(&left), "an ordinary end took the program");
    // A new sign-in renews the lines; only the sign-in taken away takes what they left.
    lanes.revoke_profile(&rig.target.id).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(running(&left), "a new sign-in took the program");
    lanes.end_left(&rig.target.id);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!running(&left), "the removal left the program running");
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_stopped_turn_ends_what_it_started_and_keeps_the_cli() {
    let rig = Rig::new("stopped");
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    let pid = lane.pid().await.expect("pane pid");
    // What an earlier, finished turn left running is not this turn's.
    lane.ask("LEAVE сервер").await.unwrap();
    let earlier = rig.file_text("left").unwrap();
    let asked = async {
        let cut = Cut::new(&lane);
        let _ = lane.ask("LEAVE SLOW долгая команда").await;
        cut.over();
    };
    let started = async {
        while rig
            .file_text("left")
            .is_none_or(|left| left.is_empty() || left == earlier)
        {
            tokio::time::sleep(POLL).await;
        }
    };
    // The turn is dropped while the program runs, as a broken-off order drops it.
    tokio::select! {
        _ = asked => panic!("the turn ended before it was stopped"),
        _ = started => {}
    }
    let left = rig.file_text("left").unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(!running(&left), "the stop left the program running");
    assert!(running(&earlier), "the stop took an earlier turn's program");
    assert_eq!(lane.pid().await, Some(pid), "the CLI itself stays");
    lanes.revoke_profile(&rig.target.id).await;
}

/// A turn dropped before it began (the order broken off while the CLI was asked about a dialog) has started
/// nothing: what the turn before it left running is not its own.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_turn_dropped_before_it_began_ends_nothing_of_the_turn_before() {
    let rig = Rig::new("early");
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    lane.ask("LEAVE сервер").await.unwrap();
    let earlier = rig.file_text("left").unwrap();
    drop(Cut::new(&lane));
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(running(&earlier), "the stop took an earlier turn's program");
    lanes.revoke_profile(&rig.target.id).await;
}

/// A trust mark another process wrote over costs one more start and nobody's attention; a CLI that asks again
/// after it was marked anew is the owner's.
#[tokio::test]
async fn a_lost_trust_mark_is_written_again_and_the_cli_started_once_more() {
    use super::super::consent;
    let rig = Rig::new("lost-mark");
    fs::create_dir_all(&rig.target.home).unwrap();
    let lose = rig.target.home.join("lose-mark");
    let lanes = Lanes::default();
    fs::write(&lose, "1").unwrap();
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    assert_eq!(lane.ask("первое").await, Ok("ответ #1: первое".into()));
    assert!(
        keys(&rig).starts_with(b"\x1b[200~"),
        "a key answered the dialog"
    );
    lanes.revoke_profile(&rig.target.id).await;

    fs::write(&lose, "2").unwrap();
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    assert_eq!(
        lane.ask("второе").await.err(),
        Some(consent::refusal("trust"))
    );
    assert_eq!(fs::read_to_string(&lose).unwrap(), "0", "started twice");
    lanes.revoke_profile(&rig.target.id).await;
}

/// A letter pasted into a menu somebody left open is ignored there, and an Enter would choose the marked line: none is
/// written, the line waits for its owner until a key is pressed, and then the letter goes out once. A slow
/// CLI that draws the paste seconds later is given its letter.
#[tokio::test]
async fn a_paste_the_screen_ignores_gets_no_enter_and_goes_out_once_after_esc() {
    use super::super::consent;
    let rig = rig_for("menu", STAND_IN, "claude");
    let app = bridge(&rig);
    let (lane, _) = app
        .lanes
        .ensure(&rig.target, "mira", rig.spec())
        .await
        .unwrap();
    lane.ask("первое").await.unwrap();
    fs::write(rig.target.home.join("menu"), "").unwrap();
    let before = keys(&rig).len();
    for _ in 0..2 {
        assert_eq!(
            lane.ask("письмо").await.err(),
            Some(consent::refusal("other"))
        );
    }
    let (same, _) = app
        .lanes
        .ensure(&rig.target, "mira", rig.spec())
        .await
        .unwrap();
    assert!(
        Arc::ptr_eq(&lane, &same),
        "the line with the open menu was ended"
    );
    let typed = keys(&rig)[before..].to_vec();
    assert!(!typed.contains(&b'\r'), "an Enter went into the menu");
    assert_eq!(
        typed.windows(6).filter(|w| *w == b"\x1b[200~").count(),
        1,
        "nothing is pasted while the menu stands"
    );
    let open = json!({"agentId":"mira","action":"attach","cols":100,"rows":30,"expectedProfile":rig.target.id});
    let view = mirror::handle_for(&app, &rig.target, open).await.unwrap();
    assert_eq!(view["state"], "owner-action", "{view}");
    let esc = keystroke(view["connection"].as_str().unwrap(), 1, "\x1b");
    type_in(&app, &rig, esc).await.unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(lane.ask("письмо").await, Ok("ответ #2: письмо".into()));
    assert_eq!(
        lane.ask("DRAWSLATE третье").await,
        Ok("ответ #3: DRAWSLATE третье".into())
    );
    assert_eq!(rig.count(), 3);
    app.lanes.revoke_profile(&rig.target.id).await;
}

/// A loaded computer draws the paste after the line was taken for one with an open menu: nobody would ever press
/// a key there, so the next try ends that line and the letter goes out once, from a fresh one.
#[tokio::test]
async fn a_paste_drawn_after_its_time_is_delivered_once_by_a_fresh_line() {
    use super::super::consent;
    let rig = rig_for("late", STAND_IN, "claude");
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    assert_eq!(
        lane.ask("DRAWLATE письмо").await.err(),
        Some(consent::refusal("other"))
    );
    tokio::time::sleep(Duration::from_secs(4)).await;
    let (next, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    assert!(!Arc::ptr_eq(&lane, &next), "the deaf line stays");
    assert_eq!(
        next.ask("DRAWLATE письмо").await,
        Ok("ответ #1: DRAWLATE письмо".into())
    );
    assert_eq!(rig.count(), 1);
    lanes.revoke_profile(&rig.target.id).await;
}

/// When memory runs out the kernel takes an agent's program, never the server or the tmux that holds it.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_lines_program_is_taken_before_the_server() {
    let rig = Rig::new("expendable");
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    let score = |of: String| fs::read_to_string(format!("/proc/{of}/oom_score_adj")).unwrap();
    let pid = lane.pid().await.expect("pane pid");
    assert_eq!(score(pid.to_string()).trim(), "500");
    // The parent of the pane's program is tmux: it keeps the number of the server, whatever that is here (the
    // jobs of GitHub already run at 500).
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    let tmux = stat
        .rsplit(')')
        .next()
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap();
    assert_eq!(score(tmux.into()), score("self".into()));
    lanes.revoke_profile(&rig.target.id).await;
}

/// The shell of a client's commands: what a command reads and says passes through it, a command ended by a signal
/// is reported at once and with its number, and a stop of the group leaves nothing of it.
#[cfg(target_os = "linux")]
#[test]
fn a_command_that_kills_itself_returns_at_once_and_says_how() {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::os::unix::process::CommandExt;
    use std::process::{Child, Command, Stdio};
    let at = std::env::temp_dir().join(format!("client-shell-{}", std::process::id()));
    fs::write(&at, include_str!("../logic/runtime/bash")).unwrap();
    let start = |command: &str| -> Child {
        Command::new("/bin/sh")
            .arg(&at)
            .args(["-c", command, "_", "word"])
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    };

    let mut child = start("cat; echo \" $1 $(cat /proc/self/oom_score_adj)\"; exit 7");
    child.stdin.take().unwrap().write_all(b"in").unwrap();
    let said = child.wait_with_output().unwrap();
    assert_eq!(said.status.code(), Some(7));
    assert_eq!(String::from_utf8_lossy(&said.stdout), "in word 800\n");

    let ended = start("kill -9 $$").wait().unwrap();
    assert_eq!(ended.code(), Some(128 + 9));

    let began = Instant::now();
    let mut child = start("sleep 30 & echo up; sleep 30");
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    out.read_line(&mut line).unwrap();
    let stop = format!("kill -TERM -- -{}", child.id());
    assert!(
        Command::new("/bin/bash")
            .args(["-c", &stop])
            .status()
            .unwrap()
            .success()
    );
    // The pipe ends only when the last process that holds it has ended.
    out.read_to_string(&mut line).unwrap();
    child.wait().unwrap();
    assert!(began.elapsed() < Duration::from_secs(20));
    fs::remove_file(at).unwrap();
}

/// A turn broken off between the paste and its Enter leaves the words in the input of the CLI, and no answer of
/// theirs will ever be written: the line is at no turn and goes without waiting for the next letter.
#[tokio::test]
async fn a_turn_cut_during_its_paste_leaves_the_next_one_a_clean_line() {
    let rig = Rig::new("cut-paste");
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    lane.ask("первое").await.unwrap();
    // A screen that draws nothing for the paste holds the turn before its Enter.
    fs::write(rig.target.home.join("menu"), "").unwrap();
    let before = keys(&rig).len();
    tokio::select! {
        answer = lane.ask("письмо") => panic!("the paste was not drawn: {answer:?}"),
        _ = typed_since(&rig, before, 1) => {}
    }
    fs::remove_file(rig.target.home.join("menu")).unwrap();
    assert!(
        !lane.unfinished(),
        "a letter with no Enter is still at work"
    );
    lanes.reap().await;
    let left = lanes.get(&rig.target.id, "mira", Cli::Claude).await;
    assert!(left.is_none(), "the line with the words in its input stays");
    let (next, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    // The new stand-in counts from its own start.
    assert_eq!(next.ask("второе").await, Ok("ответ #1: второе".into()));
    lanes.revoke_profile(&rig.target.id).await;
}

/// tmux for a test that holds the lane's Enter: while `@HOLD@` stands, keys that are no bracketed paste are
/// never written, and `@HOLD@.held` says that one waits.
const HOLDING_TMUX: &str = r#"#!/bin/sh
case " $* " in
  *" -p ") ;;
  *" paste-buffer "*)
    if [ -e "@HOLD@" ]; then
      : >"@HOLD@.held"
      exec sleep 30
    fi
    ;;
esac
exec "@TMUX@" "$@"
"#;

/// A turn broken off while its Enter is being written: the words stand in the input with no Enter, so the next
/// letter gets a new line instead of waiting for an answer to them.
#[tokio::test]
async fn a_turn_cut_at_its_enter_leaves_the_next_one_a_clean_line() {
    const MARK: &str = "HORNHOOF_HELD_ENTER_CHILD";
    const HOLD: &str = "HORNHOOF_HELD_ENTER_PATH";
    if std::env::var_os(MARK).is_none() {
        let dir = super::super::staging::Scratch::temporary().unwrap();
        let hold = dir.0.join("hold");
        let script = HOLDING_TMUX.replace("@HOLD@", &hold.to_string_lossy());
        let tmux = tmux_script(&dir.0, &script);
        alone_with(
            MARK,
            &[
                (HOLD, hold.as_os_str()),
                ("HORNHOOF_TMUX_BIN", tmux.as_os_str()),
            ],
        );
        return;
    }
    let hold = PathBuf::from(std::env::var_os(HOLD).unwrap());
    let rig = Rig::new("cut-enter");
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    lane.ask("первое").await.unwrap();
    fs::write(&hold, "").unwrap();
    let held = hold.with_extension("held");
    let waits = async {
        while !held.exists() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::select! {
        answer = lane.ask("письмо") => panic!("the Enter was not held: {answer:?}"),
        _ = waits => {}
    }
    fs::remove_file(&hold).unwrap();
    let (next, fresh) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    assert!(fresh, "the line with the words in its input serves on");
    // The new stand-in counts from its own start.
    assert_eq!(next.ask("второе").await, Ok("ответ #1: второе".into()));
    lanes.revoke_profile(&rig.target.id).await;
}

/// A tmux too slow to answer has not said that the session is gone: the turn and the line go on.
#[tokio::test]
async fn a_tmux_that_does_not_answer_is_not_a_line_that_ended() {
    const MARK: &str = "HORNHOOF_SLOW_TMUX_CHILD";
    const HANG: &str = "HORNHOOF_SLOW_TMUX_PATH";
    if std::env::var_os(MARK).is_none() {
        let dir = super::super::staging::Scratch::temporary().unwrap();
        let hang = dir.0.join("hang");
        let script = "#!/bin/sh\ncase \"$*\" in *has-session*) [ -f '@HANG@' ] && exec sleep 30 ;; esac\nexec @TMUX@ \"$@\"\n"
            .replace("@HANG@", &hang.to_string_lossy());
        let tmux = tmux_script(&dir.0, &script);
        alone_with(
            MARK,
            &[
                (HANG, hang.as_os_str()),
                ("HORNHOOF_TMUX_BIN", tmux.as_os_str()),
            ],
        );
        return;
    }
    let hang = PathBuf::from(std::env::var_os(HANG).unwrap());
    let rig = Rig::new("slow-tmux");
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    fs::write(&hang, "").unwrap();
    assert!(lane.alive().await, "no answer was read as no session");
    fs::remove_file(&hang).unwrap();
    assert_eq!(lane.ask("первое").await, Ok("ответ #1: первое".into()));
    lanes.revoke_profile(&rig.target.id).await;
}

/// Nothing was submitted to a window that changed its size: the next try, on a line of its own, gives the letter
/// once. After the Enter a new size changes nothing.
#[tokio::test]
async fn a_letter_a_resized_window_did_not_take_goes_once_on_the_next_try() {
    let rig = Rig::new("paste-resized");
    let lanes = Lanes::default();
    let resize = async |lane: &NativeLane| {
        let window = [
            "resize-window",
            "-t",
            terminal::SESSION,
            "-x",
            "90",
            "-y",
            "30",
        ];
        terminal::run(lane, &window, None).await.unwrap();
    };
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    lane.ask("первое").await.unwrap();
    let before = keys(&rig).len();
    let during = async {
        typed_since(&rig, before, 1).await;
        resize(lane.as_ref()).await;
    };
    let (answer, ()) = tokio::join!(lane.ask("письмо"), during);
    assert_eq!(answer, Err(BUSY.to_owned()));
    assert!(!keys(&rig)[before..].contains(&b'\r'), "an Enter went");
    assert_eq!(rig.count(), 1);

    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    let before = keys(&rig).len();
    let after = async {
        while !keys(&rig)[before..].contains(&b'\r') {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        resize(lane.as_ref()).await;
    };
    let (answer, ()) = tokio::join!(lane.ask("письмо"), after);
    assert!(answer.is_ok(), "{answer:?}");
    // The stand-in of the new line counts its own.
    assert_eq!(rig.count(), 1);
    lanes.revoke_profile(&rig.target.id).await;
}

/// The window changes its size while the letter is pasted into an open menu: the menu drawn anew is not the paste.
#[tokio::test]
async fn a_window_resized_during_a_paste_sends_no_enter_into_a_menu() {
    let rig = Rig::new("menu-resized");
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    lane.ask("первое").await.unwrap();
    fs::write(rig.target.home.join("menu"), "").unwrap();
    let before = keys(&rig).len();
    let resize = async {
        typed_since(&rig, before, 1).await;
        let window = [
            "resize-window",
            "-t",
            terminal::SESSION,
            "-x",
            "90",
            "-y",
            "30",
        ];
        terminal::run(lane.as_ref(), &window, None).await.unwrap();
    };
    let (answer, ()) = tokio::join!(lane.ask("письмо"), resize);
    assert_eq!(answer, Err(BUSY.to_owned()));
    let typed = keys(&rig)[before..].to_vec();
    assert!(!typed.contains(&b'\r'), "an Enter went into the menu");
    assert_eq!(rig.count(), 1);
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
json.dump(dict(os.environ), open(home + "/standin.env", "w"))
tty.setraw(0)
import os as _o
_h = _o.environ.get("CLAUDE_CONFIG_DIR") or _o.environ.get("KIMI_CODE_HOME") or _o.environ.get("HOME")
if _o.path.exists(_h + "/flood"):
    os.write(1, "".join("история строка %d\r\n" % i for i in range(300)).encode())
put(("" if _o.path.exists(_h + "/flood") else "\x1b[?1049h") + "\x1b[?2004h\x1b[H\x1b[2J")
# As Kimi 2.10.0 (main.mjs:26912 trustWorkspaceEnvTrusted, :27048 isTrusted): the question is asked first, on the
# folder it runs in, unless KIMI_CODE_TRUST_WORKSPACE is 1, true, yes or on.
if _o.environ.get("KIMI_CODE_TRUST_WORKSPACE", "").lower() not in ("1", "true", "yes", "on"):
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
    if b"\x1b[201~" in buf:
        os.write(1, b"\r\n[Pasted %s]" % os.urandom(3).hex().encode())
    while b"\x1b[200~" in buf and b"\x1b[201~" in buf and b"\r" in buf.split(b"\x1b[201~", 1)[1]:
        _, rest = buf.split(b"\x1b[200~", 1)
        body, tail = rest.split(b"\x1b[201~", 1)
        buf = tail.split(b"\r", 1)[1]
        prompt = body.decode()
        count += 1
        open(home + "/requests", "w").write(str(count))
        # As after `/new` typed in its terminal: another session, another journal.
        if os.path.exists(home + "/new"):
            journal = home + "/sessions/s-new/agents/main/wire.jsonl"
            os.makedirs(os.path.dirname(journal), exist_ok=True)
        write({"type": "context.append_message", "agentId": "main", "message": {"role": "user", "content": [{"type": "text", "text": prompt}]}})
        write({"type": "context.append_loop_event", "agentId": "main", "event": {"type": "step.begin", "uuid": "s%d" % count}})
        write({"type": "context.append_loop_event", "agentId": "main", "event": {"type": "content.part", "stepUuid": "s%d" % count, "part": {"type": "think", "think": "..."}}})
        time.sleep(0.3)
        answer = "кими #%d: %s" % (count, prompt.split("\n")[0][:30])
        put("\r\n" + answer + "\r\n")
        write({"type": "context.append_loop_event", "agentId": "main", "event": {"type": "content.part", "stepUuid": "s%d" % count, "part": {"type": "text", "text": answer}}})
        write({"type": "context.append_loop_event", "agentId": "main", "event": {"type": "step.end", "uuid": "s%d" % count, "finishReason": "end_turn"}})
"#;

/// F45: how the stand-ins of Antigravity write a turn, in the real path and shape of 1.5.28, with the traps
/// beside it: the compact journal, the list of prompts, and another agent's conversation whose letter begins
/// with the same line. It takes the place of the line `#AGY_JOURNAL#` in a stand-in's script.
pub(in super::super) const AGY_JOURNAL: &str = r#"
import itertools
steps = itertools.count()
def line(path, row):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    text = json.dumps(row, ensure_ascii=False)
    # Go escapes these three inside strings.
    text = text.replace("<", "\\u003c").replace(">", "\\u003e").replace("&", "\\u0026")
    with open(path, "a") as f:
        f.write(text + "\n")
def agy_turn(prompt, answer):
    root = os.environ["HOME"] + "/.gemini/antigravity-cli"
    logs = "/.system_generated/logs/"
    def step(conversation, name, source, kind, content, **inner):
        row = {"step_index": next(steps), "source": source, "type": kind, "status": "DONE", "content": content}
        row.update(inner)
        line(root + "/brain/" + conversation + logs + name, row)
        return row
    asked = "<USER_REQUEST>\n" + prompt + "\n</USER_REQUEST>"
    line(root + "/history.jsonl", {"display": prompt})
    if "\n" in prompt:
        step("c0", "transcript_full.jsonl", "USER_EXPLICIT", "USER_INPUT", prompt.split("\n")[0] + "\nagent B")
        step("c0", "transcript_full.jsonl", "MODEL", "PLANNER_RESPONSE", "not ours")
    for name in ["transcript.jsonl", "transcript_full.jsonl"]:
        step("c1", name, "USER_EXPLICIT", "USER_INPUT", asked)
    time.sleep(0.2)
    step("c1", "transcript.jsonl", "MODEL", "PLANNER_RESPONSE", "cut short")
    full = "transcript_full.jsonl"
    step("c1", full, "MODEL", "PLANNER_RESPONSE", "looking", thinking="inner", tool_calls=[{"name": "view_file"}])
    step("c1", full, "MODEL", "VIEW_FILE", "inner")
    # A letter that says LATE: the step is written short first, and whole a moment later.
    short = answer[:3] if "LATE" in prompt else answer
    final = step("c1", full, "MODEL", "PLANNER_RESPONSE", short, thinking="inner")
    if "LATE" in prompt:
        time.sleep(0.05)
    final["content"] = answer
    line(root + "/brain/c1" + logs + full, final)
"#;

pub(super) const STAND_IN_AGY: &str = r#"#!/usr/bin/python3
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
    seen = b""
    while b"\r" not in seen:
        seen += os.read(0, 65536)
    # Whoever pressed Enter here signed in: recorded so the test sees it was the owner.
    open(home + "/signed-in", "w").write(seen.decode(errors="replace"))
    put("\x1b[H\x1b[2J")
put("\x1b[34mAntigravity (stand-in)\x1b[0m\r\n")
if os.path.exists(home + "/status"):
    # A status-like line in the conversation, and the real status line on the bottom row.
    put("> plan · X · Y\r\nplan · X · Y\r\n\x1b[999;1Hplan · Gemini Neon · high\x1b[3;1H")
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

pub(super) fn rig_for(name: &str, script: &str, kind: &str) -> Rig {
    let mut rig = Rig::new(name);
    fs::write(
        rig.root.join("claude"),
        script.replace("#AGY_JOURNAL#", AGY_JOURNAL),
    )
    .unwrap();
    rig.target.kind = kind.into();
    rig
}

/// What the owner's key in the real terminal (F66 input) does on a dialog: one Enter.
async fn owner_presses_enter(lane: &NativeLane) {
    terminal::keys(lane, b"\r").await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
}

/// A lane waits for its CLI's journal without end; a test does not.
async fn answered(asked: impl std::future::Future<Output = Result<String, String>>) -> String {
    let limit = Duration::from_secs(60);
    let asked = tokio::time::timeout(limit, asked).await;
    asked.expect("no reply was read").unwrap()
}

/// F46: the wire journal of Kimi is read as its answers.
#[tokio::test]
async fn kimi_lane_reads_the_wire_journal() {
    let rig = rig_for("kimi", STAND_IN_KIMI, "kimi");
    let lanes = Lanes::default();
    let mut spec = rig.spec();
    spec.cli = Cli::Kimi;
    spec.effort = None;
    let (lane, fresh) = lanes.ensure(&rig.target, "mira", spec).await.unwrap();
    assert!(fresh);
    let pid = lane.pid().await.unwrap();
    assert_eq!(
        answered(lane.ask("Привет, Кими")).await,
        "кими #1: Привет, Кими"
    );
    assert_eq!(answered(lane.ask("ещё")).await, "кими #2: ещё");
    // F46: Kimi reports no model of its own, the setting is what is known.
    assert_eq!(
        lane.actual().await.to_json(),
        serde_json::json!({"model":"sonnet","modelSource":"setting"})
    );
    assert_eq!(lane.pid().await, Some(pid));
    let argv = fs::read_to_string(rig.target.home.join("standin.argv")).unwrap();
    assert!(argv.contains("--auto") && argv.contains("\"-m\"") && argv.contains("sonnet"));
    assert!(!argv.contains("--agent-file") && !argv.contains("--prompt"));
    assert_eq!(rig.count(), 2);
    // After `/new` the line follows Kimi into its new journal and stays there.
    fs::write(rig.target.home.join("new"), "").unwrap();
    assert_eq!(answered(lane.ask("заново")).await, "кими #3: заново");
    assert_eq!(answered(lane.ask("дальше")).await, "кими #4: дальше");
    // The home is shared and letters begin alike: only a journal with the whole letter is the line's, and of
    // two that hold it neither.
    let letter = "Two rules\n\t\"ours\" ";
    lane.kimi_begin(letter);
    let add = |session: &str, text: &str| {
        let folder = rig.target.home.join("sessions").join(session);
        fs::create_dir_all(&folder).unwrap();
        let line = serde_json::json!({"text": text});
        fs::write(folder.join("wire.jsonl"), format!("{line}\n")).unwrap();
    };
    add("s-other", "Two rules\n    theirs");
    assert_eq!(lane.kimi_locate(), None);
    add("s-ours", "Two rules\n    \"ours\"");
    assert!(lane.kimi_locate().unwrap().ends_with("s-ours/wire.jsonl"));
    add("s-twin", "Two rules\n    \"ours\"");
    assert_eq!(lane.kimi_locate(), None);
    lanes.revoke_profile(&rig.target.id).await;
}

#[test]
fn a_turn_the_cli_takes_by_itself_is_not_taken_for_the_letter() {
    let note = rec(
        serde_json::json!({"type":"user","origin":{"kind":"task-notification"},
        "message":{"role":"user","content":"<task-notification>made up</task-notification>"}}),
    );
    assert_eq!(note, None);
    let queued = |mode: &str, prompt: Value| {
        rec(serde_json::json!({"type":"attachment",
            "attachment":{"type":"queued_command","commandMode":mode,"prompt":prompt}}))
    };
    assert_eq!(queued("task-notification", "made up".into()), None);
    let letter = queued("prompt", "a made-up letter".into());
    assert_eq!(letter, Some(Record::User));
    let blocks = serde_json::json!([{"type":"text","text":"a made-up letter"}]);
    assert_eq!(queued("prompt", blocks), Some(Record::User));
    let said = |text: &str| {
        rec(serde_json::json!({"type":"assistant","message":{"id":text,
            "content":[{"type":"text","text":text}],"stop_reason":"end_turn"}}))
        .unwrap()
    };
    // The CLI's own turn between the paste and our letter is not its answer.
    let after = [
        said("own words"),
        Record::End,
        Record::User,
        said("answer"),
        Record::End,
    ];
    assert_eq!(fold(&after), Progress::Done(Ok("answer".into())));
    // The letter taken into a turn of the CLI's own is answered by what follows it there.
    let inside = [
        said("own words"),
        letter.unwrap(),
        said("answer"),
        Record::End,
    ];
    assert_eq!(fold(&inside), Progress::Done(Ok("answer".into())));
    // An abandoned turn with no answer, then a turn of the CLI's own: the wait for it ends.
    assert!(over(&[Record::User, said("own words"), Record::End], HOUR));

    // Queued while the CLI's own turn sits in a tool: taken, though its place in a turn is still to come.
    let enqueued = |content: &str| {
        rec(serde_json::json!({"type":"queue-operation","operation":"enqueue","content":content}))
    };
    assert_eq!(
        enqueued("<task-notification>made up</task-notification>"),
        None
    );
    let mut all = vec![said("own words")];
    assert!(!taken(&all));
    all.push(enqueued("a made-up letter").unwrap());
    assert!(taken(&all));
    assert_eq!(fold(&all), Progress::Waiting);
    all.extend([Record::User, said("answer"), Record::End]);
    assert_eq!(fold(&all), Progress::Done(Ok("answer".into())));

    let kimi = r#"{"type":"context.append_message","message":{"role":"user","content":[],"origin":{"kind":"task"}}}"#;
    assert_eq!(kimi_record(kimi), None);
}

#[test]
fn kimi_lines_become_records() {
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
            error: false,
            split: false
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
}

/// F54 (decision of 20.12, contract 2): this test was `…_sign_in_screen_means_unavailable`. The
/// sign-in screen no longer refuses the lane: the lane stays up as the owner's action `login` and
/// the owner signs in in the real terminal (the F45 form stays the other way). The contract changed
/// by that decision, not to make the test weaker: nothing is pasted or pressed, the mirror says
/// `owner-action`/`login`, chat answers 409 `owner_action_required`/`login`, and after the owner's
/// sign-in the same lane works without a new one.
#[tokio::test]
async fn antigravity_lane_reads_its_journal_and_a_sign_in_screen_is_the_owners_login() {
    use super::super::{chat_answer, consent, console};
    let rig = rig_for("agy", STAND_IN_AGY, "antigravity");
    let app = bridge(&rig);
    let mut spec = rig.spec();
    spec.cli = Cli::Antigravity;
    let (lane, fresh) = app.lanes.ensure(&rig.target, "mira", spec).await.unwrap();
    assert!(fresh);
    assert_eq!(
        lane.ask("привет").await.err(),
        Some(consent::refusal("login"))
    );
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(rig.count(), 0);
    assert!(
        !rig.target.home.join("signed-in").exists(),
        "the server answered the sign-in screen"
    );
    let attach = json!({"agentId":"mira","action":"attach","cols":100,"rows":30,"takeover":true});
    let a = view(&app, &rig, attach.clone()).await.unwrap();
    assert_eq!(a["state"], "owner-action", "{a}");
    assert_eq!(
        a["ownerAction"],
        json!({"kind":"login","provider":"antigravity"})
    );
    let hub = console::Hub::default();
    let turn = hub.reserve(&rig.target.id, "agy-login", None).unwrap();
    let reply = chat_answer(
        Err(consent::refusal("login")),
        &turn,
        "agy-login",
        false,
        None,
    );
    assert_eq!(reply.status(), StatusCode::CONFLICT);
    let body = axum::body::to_bytes(reply.into_body(), 1024).await.unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap(),
        json!({"error":"owner_action_required","kind":"login"})
    );
    // The owner signs in in the terminal: the same lane is live and does the work.
    owner_presses_enter(&lane).await;
    assert_eq!(rig.file_text("signed-in").as_deref(), Some("\r"));
    let mut live = Value::Null;
    for _ in 0..20 {
        live = view(&app, &rig, attach.clone()).await.unwrap();
        if live["state"] == "live" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    }
    assert_eq!(live["state"], "live", "{live}");
    assert_eq!(lane.ask("привет").await.unwrap(), "agy #1");
    assert_eq!(lane.ask("ещё раз").await.unwrap(), "agy #2");
    // A letter of several lines, with another agent's conversation that begins the same way beside it.
    let letter = "SYSTEM:\nагент Мира\nUSER: a < b && c > d?";
    assert_eq!(lane.ask(letter).await.unwrap(), "agy #3");
    // A long talk: a journal past what one read takes is still the lane's journal.
    let journal = rig
        .target
        .home
        .join(".gemini/antigravity-cli/brain/c1/.system_generated/logs/transcript_full.jsonl");
    let mut old = fs::read(&journal).unwrap();
    old.extend(
        format!(
            "{{\"type\":\"PADDING\",\"content\":\"{}\"}}\n",
            "x".repeat(5 << 20)
        )
        .bytes(),
    );
    fs::write(&journal, old).unwrap();
    // The whole answer is taken when its step is written again a moment later.
    assert_eq!(lane.ask("привет LATE").await.unwrap(), "agy #4");
    assert_eq!(rig.count(), 4);
    let mut spec = rig.spec();
    spec.cli = Cli::Antigravity;
    let (again, fresh) = app.lanes.ensure(&rig.target, "mira", spec).await.unwrap();
    assert!(!fresh && Arc::ptr_eq(&again, &lane));
    app.lanes.revoke_profile(&rig.target.id).await;
}

#[tokio::test]
async fn antigravity_status_line_is_what_the_mirror_and_a_card_are_told() {
    // What a card was told is kept on disk (`facts_cache`): this test runs in a child process with a
    // data folder of its own, so no earlier run and no other test answers for it.
    const MARK: &str = "HORNHOOF_AGY_FACTS_CHILD";
    if std::env::var_os(MARK).is_none() {
        let data = super::super::super::resources().temp("agy-facts").unwrap();
        alone_with(MARK, &[("APP_DATA_DIR", data.path().as_os_str())]);
        return;
    }
    // F46: left to the CLI, the model and effort are read from the status line on the bottom row.
    let rig = rig_for("agy-facts", STAND_IN_AGY, "antigravity");
    // The lane makes its home only when it starts; the stand-in's switches go in before that.
    fs::create_dir_all(&rig.target.home).unwrap();
    fs::write(rig.target.home.join("signed-in"), "1").unwrap();
    fs::write(rig.target.home.join("status"), "1").unwrap();
    let app: Shared = std::sync::Arc::new(Bridge {
        crew: mirror::test_crew(&rig.target.id, &["mira", "hugo"]),
        ..Bridge::default()
    });
    let mut spec = rig.spec();
    spec.cli = Cli::Antigravity;
    spec.model = None;
    spec.effort = None;
    // No live line yet: a card is told nothing, and nothing is started for it.
    let facts = serde_json::json!({"agentId":"mira","action":"facts"});
    assert_eq!(
        view(&app, &rig, facts.clone()).await.unwrap(),
        serde_json::json!({})
    );
    assert!(
        app.lanes
            .get(&rig.target.id, "mira", Cli::Antigravity)
            .await
            .is_none()
    );
    let (lane, _) = app.lanes.ensure(&rig.target, "mira", spec).await.unwrap();
    let told = serde_json::json!({
        "model": "Gemini Neon",
        "effort": "high",
        "modelSource": "cli",
        "effortSource": "cli",
        "via": "status-line"
    });
    assert_eq!(reported(lane.actual().await.to_json()), told);
    assert_eq!(
        reported(view(&app, &rig, facts.clone()).await.unwrap()),
        told
    );
    // The mirror shows the same, not "Automatic".
    let att = view(
        &app,
        &rig,
        serde_json::json!({"agentId":"mira","action":"attach"}),
    )
    .await
    .unwrap();
    assert_eq!(
        (att["model"].as_str(), att["effort"].as_str()),
        (Some("Gemini Neon"), Some("high"))
    );
    // Facts open no view: a connection, a size or a cursor makes the request invalid.
    let conn = att["connection"].as_str().unwrap();
    let with_conn = serde_json::json!({"agentId":"mira","action":"facts","connection":conn});
    assert_eq!(
        view(&app, &rig, with_conn).await.unwrap_err(),
        StatusCode::BAD_REQUEST
    );
    let sized = serde_json::json!({"agentId":"mira","action":"facts","cols":80,"rows":24});
    assert_eq!(
        view(&app, &rig, sized).await.unwrap_err(),
        StatusCode::BAD_REQUEST
    );
    // Another member without a live line, and somebody who is not on the crew.
    let hugo = serde_json::json!({"agentId":"hugo","action":"facts"});
    assert_eq!(view(&app, &rig, hugo).await.unwrap(), serde_json::json!({}));
    let stranger = serde_json::json!({"agentId":"stranger","action":"facts"});
    assert_eq!(
        view(&app, &rig, stranger).await.unwrap_err(),
        StatusCode::FORBIDDEN
    );
    app.lanes.revoke_profile(&rig.target.id).await;
    // The line has ended before any answer: the card is still told what the open terminal's status
    // line showed, as kept (`cli-cached`), not nothing (decision of 21.12).
    assert_eq!(
        reported(view(&app, &rig, facts).await.unwrap()),
        serde_json::json!({
            "model": "Gemini Neon",
            "effort": "high",
            "modelSource": "cli-cached",
            "effortSource": "cli-cached",
            "via": "status-line"
        })
    );
    // Another member was told nothing and has nothing kept.
    let hugo = serde_json::json!({"agentId":"hugo","action":"facts"});
    assert_eq!(view(&app, &rig, hugo).await.unwrap(), serde_json::json!({}));
}

/// F46 (captain, 21.12): the terminal showed `Gemini Neon · high` before any answer, and after a
/// restart the card said nothing. What the mirror sees on the status line is kept at once, by the
/// mirror itself, with no card asking for facts; a restarted server tells it as `cli-cached`.
#[tokio::test]
async fn antigravity_status_line_the_mirror_sees_is_kept_without_a_card_and_told_after_a_restart() {
    const MARK: &str = "HORNHOOF_AGY_SEEN_CHILD";
    if std::env::var_os(MARK).is_none() {
        let data = super::super::super::resources().temp("agy-seen").unwrap();
        alone_with(MARK, &[("APP_DATA_DIR", data.path().as_os_str())]);
        return;
    }
    let rig = rig_for("agy-seen", STAND_IN_AGY, "antigravity");
    fs::create_dir_all(&rig.target.home).unwrap();
    fs::write(rig.target.home.join("signed-in"), "1").unwrap();
    fs::write(rig.target.home.join("status"), "1").unwrap();
    let app = bridge(&rig);
    let mut spec = rig.spec();
    spec.cli = Cli::Antigravity;
    spec.model = None;
    spec.effort = None;
    let auto: facts_cache::Choice = (None, None);
    assert!(facts_cache::kept(&rig.target.id, "mira", &auto).is_none());
    app.lanes.ensure(&rig.target, "mira", spec).await.unwrap();
    // The terminal is opened and read: only the mirror, no `facts`.
    let attach = json!({"agentId":"mira","action":"attach","cols":100,"rows":30});
    let att = view(&app, &rig, attach).await.unwrap();
    assert_eq!(
        (att["model"].as_str(), att["effort"].as_str()),
        (Some("Gemini Neon"), Some("high")),
        "{att}"
    );
    let conn = att["connection"].as_str().unwrap().to_owned();
    let read = json!({"agentId":"mira","action":"read","connection":conn,"cursor":0});
    view(&app, &rig, read).await.unwrap();
    // Kept already, as the CLI showed it: one entry for the member.
    let kept = facts_cache::kept(&rig.target.id, "mira", &auto).expect("kept by the mirror");
    assert_eq!(
        (kept.model.as_deref(), kept.effort.as_deref(), kept.via),
        (
            Some("Gemini Neon"),
            Some("high"),
            Some(runtime_facts::Via::StatusLine)
        )
    );
    let detach = json!({"agentId":"mira","action":"detach","connection":conn});
    view(&app, &rig, detach).await.unwrap();
    // A restart: a new server over the same data, no live line. The card is told what was seen.
    let restarted = bridge(&rig);
    let facts = json!({"agentId":"mira","action":"facts"});
    assert_eq!(
        reported(view(&restarted, &rig, facts).await.unwrap()),
        json!({
            "model": "Gemini Neon",
            "effort": "high",
            "modelSource": "cli-cached",
            "effortSource": "cli-cached",
            "via": "status-line"
        })
    );
    // The ship's card asks by the machine's road, under the alias, also with no live line here.
    let peer = alias(1);
    let said = RuntimeFacts::reported(
        Some("Gemini Neon".into()),
        Some("high".into()),
        runtime_facts::Via::StatusLine,
    );
    facts_cache::observe(&rig.target.id, &peer, &auto, &said);
    let facts = json!({"agentId":peer,"action":"facts"});
    let told = view_as(&restarted, &rig, facts, true).await.unwrap();
    assert_eq!(told["model"], "Gemini Neon", "{told}");
    assert_eq!(told["modelSource"], "cli-cached", "{told}");
    let member = json!({"agentId":"mira","action":"facts"});
    assert_eq!(
        view_as(&restarted, &rig, member, true).await.unwrap_err(),
        StatusCode::FORBIDDEN
    );
    app.lanes.revoke_profile(&rig.target.id).await;
}

/// The owner gives another model while the line of the former one still runs, looks at the card and opens the
/// terminal. What that line says is not kept for the new choice: once it has ended, the card shows the new one.
#[tokio::test]
async fn what_a_former_line_says_is_not_kept_for_a_new_choice() {
    const MARK: &str = "HORNHOOF_FORMER_LINE_CHILD";
    if std::env::var_os(MARK).is_none() {
        let data = super::super::super::resources()
            .temp("former-line")
            .unwrap();
        let bin = data.path().join("claude");
        fs::write(&bin, STAND_IN).unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        let vars = [
            ("APP_DATA_DIR", data.path().as_os_str()),
            ("HORNHOOF_CLAUDE_BIN", bin.as_os_str()),
        ];
        alone_with(MARK, &vars);
        return;
    }
    let rig = Rig::new("former-line");
    let chosen = Arc::new(std::sync::Mutex::new("sonnet"));
    let (model, profile) = (chosen.clone(), rig.target.id.clone());
    let app: Shared = Arc::new(Bridge {
        crew: mirror::Crew(Arc::new(move || {
            let model = *model.lock().unwrap();
            Some(json!({
                "subscriptions": [{"id": "sub", "profileId": profile}],
                "members": [{"id": "mira", "kind": "agent", "subscriptionId": "sub", "model": model}],
            }))
        })),
        ..Bridge::default()
    });
    let turn = app.hub.reserve(&rig.target.id, "mira", None).ok().unwrap();
    super::super::chat::reply(
        &rig.target,
        json!({"agentId": "mira", "message": "Привет", "model": "sonnet"}),
        &app.runtime,
        &app.codex,
        &app.lanes,
        &turn,
        (None, &mut |_| Ok(())),
    )
    .await
    .unwrap();
    drop(turn);
    *chosen.lock().unwrap() = "opus";
    let ask = |action: &str| view(&app, &rig, json!({"agentId": "mira", "action": action}));
    let card = ask("facts").await.unwrap();
    assert_eq!(card["modelSource"], "cli", "the line still runs: {card}");
    ask("attach").await.unwrap();
    app.lanes.revoke_profile(&rig.target.id).await;
    assert_eq!(
        ask("facts").await.unwrap(),
        json!({"model": "opus", "modelSource": "setting"})
    );
}

// Real CLIs of the pinned releases, in clean QA profiles with no sign-in and no model call.
// Run by hand: `source qa.env; cargo test -- --ignored real_`. They prove the lane starts the
// real TUI in tmux (a sign-in or trust screen keeps it up as the owner's action, F54); a signed-in stand is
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

/// A real CLI in a clean profile: the lane starts and its first work is refused with the owner's
/// decision the screen waits for (F54); nothing is pasted or pressed.
async fn real_refusal(name: &str, kind: &str) -> Option<(Rig, Option<&'static str>)> {
    let (rig, spec) = real_rig(name, kind)?;
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", spec).await.unwrap();
    let refusal = lane.ask("hi").await.err().unwrap_or_default();
    lanes.revoke_profile(&rig.target.id).await;
    Some((rig, super::super::consent::refused(&refusal)))
}

#[tokio::test]
#[ignore = "needs the real Kimi CLI (HORNHOOF_KIMI_JS, HORNHOOF_NODE_BIN)"]
async fn real_kimi_trust_waits_for_the_owner_and_nothing_answers_it() {
    let Some((rig, kind)) = real_refusal("real-kimi", "kimi").await else {
        return;
    };
    assert!(matches!(kind, Some("trust" | "login")), "{kind:?}");
    assert!(
        fs::read_dir(rig.target.home.join("workspace-trust")).is_err(),
        "the trust question was answered for the owner"
    );
}

#[tokio::test]
#[ignore = "needs the real Antigravity CLI (HORNHOOF_ANTIGRAVITY_BIN)"]
async fn real_antigravity_without_login_is_the_owners_login() {
    if let Some((_, kind)) = real_refusal("real-agy", "antigravity").await {
        assert_eq!(kind, Some("login"));
    }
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
    let caller = match delegated {
        true => mirror::Caller::Delegated,
        false => mirror::Caller::Owner,
    };
    view_by(app, rig, v, caller).await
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
    // Kimi's own lane needs no answer of the owner: the folder is the lane's own, trusted by the lane (F45).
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
    assert_eq!(a["write"], true, "the local owner types into a live line");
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
    if !alone_with(MARK, &[]) {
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
    dir: super::super::super::TempDir,
    cwd: PathBuf,
    env: Vec<(String, String)>,
    cmd: (PathBuf, Vec<String>),
}
impl terminal::PaneTarget for Raw {
    fn dir(&self) -> &Dir {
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
    fn term(&self) -> &str {
        "xterm-256color"
    }
    fn viewer_starts(&self) -> bool {
        false
    }
}

fn raw_for(cli: &str, root: &Path, port: u16) -> Option<Raw> {
    let var = |k: &str| std::env::var_os(k).map(PathBuf::from);
    let dir = super::super::super::resources().temp_short("pane").ok()?;
    let home = root.join("home");
    let work = root.join("work");
    for d in [&home, &work] {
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
            let (held, rel) = super::super::session::grant_of(&home)?;
            let (in_held, work_rel) = super::super::session::grant_of(&work)?;
            prepare_claude_config(&held, &rel, in_held.sub(work_rel).ok()?.path()).ok()?;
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
        let root = rig_root(&format!("matrix-{}-{cli}", std::process::id()));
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
            let r = Raw {
                dir: super::super::super::resources()
                    .temp_short("render")
                    .unwrap(),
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

#[tokio::test]
async fn a_lane_that_dies_is_ended_and_one_that_cannot_start_errs() {
    let rig = Rig::new("signals");
    let lanes = Lanes::default();
    let agent = "terminal-signals-a";
    let (lane, _) = lanes.ensure(&rig.target, agent, rig.spec()).await.unwrap();
    lane.ask("раз").await.unwrap();
    // The CLI's session is gone: the lane ended by itself.
    terminal::kill_server(lane.as_ref()).await;
    assert!(matches!(
        lanes
            .status(&rig.target.id, agent, Cli::Claude, false)
            .await,
        Status::Ended(End::Stopped)
    ));
    // The next work starts a lane again. A turn that fails leaves it able to work again.
    let (fresh, _) = lanes.ensure(&rig.target, agent, rig.spec()).await.unwrap();
    assert!(fresh.ask("LIMIT").await.is_err());
    fresh.ask("снова").await.unwrap();
    lanes.revoke_profile(&rig.target.id).await;
    // A lane that cannot start is an error.
    let mut missing = rig.spec();
    missing.bin = rig.root.join("absent");
    assert!(
        lanes
            .ensure(&rig.target, "terminal-signals-b", missing)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_joined_computers_member_opens_its_own_line_and_nothing_else() {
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

    // Its own alias: attach, read, detach. The ship's owner may type there.
    let a = view_as(
        &app,
        &rig,
        ask(&mine, json!({"action":"attach","cols":100,"rows":30})),
        true,
    )
    .await
    .unwrap();
    assert_eq!(a["state"], "live");
    assert_eq!(a["write"], true);
    let conn = a["connection"].as_str().unwrap().to_owned();
    let r = view_as(
        &app,
        &rig,
        ask(
            &mine,
            json!({"action":"read","connection":conn,"cursor":a["cursor"]}),
        ),
        true,
    )
    .await
    .unwrap();
    assert_eq!(r["write"], true);
    for action in ["input", "send", "keys"] {
        let w = view_as(
            &app,
            &rig,
            ask(
                &mine,
                json!({"action":action,"connection":conn,"data":"rm -rf /"}),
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
        ask(&mine, json!({"action":"detach","connection":conn})),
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
    let read = json!({"agentId":mine,"action":"read","connection":conn,"cursor":a["cursor"]});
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
    let (held, rel) = super::super::session::grant_of(&home).unwrap();
    let work = held.sub(grant_rel(&work)).unwrap();
    prepare_claude_config(&held, &rel, work.path()).unwrap();
    let mode = fs::metadata(home.join(".claude.json"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    assert!(!tmp.exists());
}

/// F54: for a line without a task the trust written into Claude's config names its empty `work` folder
/// (`<lane dir>/work`, created by the lane): exactly one project entry, the folder the CLI really
/// runs in, under the lanes' private root, with nobody's code in it.
#[tokio::test]
async fn the_claude_trust_names_the_folder_the_cli_runs_in() {
    let rig = Rig::new("trust-own-work");
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    let doc: Value =
        serde_json::from_slice(&fs::read(rig.target.home.join(".claude.json")).unwrap()).unwrap();
    let projects: Vec<String> = doc["projects"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    let cwd = rig.standin()["cwd"].as_str().unwrap().to_owned();
    assert_eq!(projects, vec![cwd.clone()]);
    let own = fs::canonicalize(lane.dir().join("work").unwrap()).unwrap();
    assert_eq!(PathBuf::from(&cwd), own);
    let root = fs::canonicalize(lanes_root().unwrap().path()).unwrap();
    assert!(own.starts_with(&root), "{own:?}");
    assert_eq!(
        fs::read_dir(&own).unwrap().count(),
        0,
        "the work folder is not empty"
    );
    lanes.revoke_profile(&rig.target.id).await;
}

/// A home new to this computer (a new sign-in, or one carried from another) holds no mark of Antigravity's first run:
/// its colour screen is not recognised, so a letter pasted into it went nowhere. The mark the client itself keeps
/// after that run is written before any start of the client; nothing is pressed and nothing about sharing data is
/// sent.
#[tokio::test]
async fn antigravity_is_started_past_its_first_run_screens() {
    let rig = rig_for("agy-first", STAND_IN_AGY, "antigravity");
    let file = rig
        .target
        .home
        .join(".gemini/antigravity-cli/cache/onboarding.json");
    let read = || -> Value { serde_json::from_slice(&fs::read(&file).unwrap()).unwrap() };
    let passed = |mark: &Value| {
        assert_eq!(mark["onboardingComplete"], true);
        assert_eq!(mark["consumerOnboardingComplete"], true);
    };
    // In a home that has just arrived the limits are read before any lane starts.
    super::super::native::query_antigravity(&rig.target, false).await;
    passed(&read());
    assert_eq!(read()["enterpriseOnboardingComplete"], false);
    // A broken file, or one that is no object, is written anew.
    for broken in ["{\"onboardingComp", "[]"] {
        fs::write(&file, broken).unwrap();
        super::super::native::query_antigravity(&rig.target, false).await;
        passed(&read());
    }
    // A file that says the run is not passed is set right, and the rest of it stays.
    fs::write(&file, r#"{"onboardingComplete":false,"theme":"solar"}"#).unwrap();
    let lanes = Lanes::default();
    let mut spec = rig.spec();
    spec.cli = Cli::Antigravity;
    lanes.ensure(&rig.target, "mira", spec).await.unwrap();
    passed(&read());
    assert_eq!(read()["theme"], "solar");
    lanes.revoke_profile(&rig.target.id).await;
}

/// A task's copy as task-copies gives it (F91 A): a folder in a scene of its own, lent by `scene.lend("copy")`.
pub(in super::super) fn lent_copy() -> (super::super::super::TempDir, PathBuf) {
    let scene = super::super::super::resources().temp("copy").unwrap();
    scene.sub_create("copy", 0o700).unwrap();
    let copy = scene.path().join("copy");
    (scene, copy)
}

/// F91: the executor's turn on a task runs in a lane of its own, in the task's copy lent as a `Lent`,
/// beside the employee's ordinary lane. The copy is trusted, so the CLI asks nothing, and
/// the lane's own files stay in the lane's folder, not in the copy.
#[tokio::test]
async fn a_task_lane_works_in_its_copy_apart_from_the_ordinary_lane() {
    let rig = Rig::new("task-copy");
    let lanes = Lanes::default();
    let (scene, copy) = lent_copy();
    let task = || TaskWork {
        task: "t1".into(),
        dir: scene.lend("copy").unwrap(),
        token: "0".repeat(32),
    };
    let (lane, fresh) = lanes
        .ensure_in(&rig.target, "mira", rig.spec(), Some(task()))
        .await
        .unwrap();
    assert!(fresh);
    let real = fs::canonicalize(copy.as_path()).unwrap();
    // The CLI really runs there: what the process says of itself, and what the system says of the very
    // process in the lane's pane (its working directory), are both the copy.
    let cwd = rig.standin()["cwd"].as_str().unwrap().to_owned();
    assert_eq!(PathBuf::from(&cwd), real);
    let pid = lane.pid().await.expect("pane pid");
    assert_eq!(rig.standin()["pid"].as_u64(), Some(u64::from(pid)));
    #[cfg(target_os = "linux")]
    assert_eq!(fs::read_link(format!("/proc/{pid}/cwd")).unwrap(), real);
    assert_eq!(lane.cwd(), real, "the lane's own working folder");
    let doc: Value =
        serde_json::from_slice(&fs::read(rig.target.home.join(".claude.json")).unwrap()).unwrap();
    assert_eq!(
        doc["projects"][&cwd]["hasTrustDialogAccepted"], true,
        "{doc}"
    );
    assert_eq!(
        fs::read_dir(copy.as_path()).unwrap().count(),
        0,
        "the lane wrote into the copy"
    );
    // The same task finds its lane again; the employee's ordinary lane is another lane and process.
    let (again, fresh) = lanes
        .ensure_in(&rig.target, "mira", rig.spec(), Some(task()))
        .await
        .unwrap();
    assert!(!fresh && Arc::ptr_eq(&again, &lane));
    let (plain, fresh) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    assert!(fresh && !Arc::ptr_eq(&plain, &lane));
    assert_ne!(plain.pid().await, lane.pid().await);
    assert_ne!(rig.standin()["cwd"].as_str(), Some(cwd.as_str()));
    lanes.revoke_profile(&rig.target.id).await;
}

static LET_GO: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// A new task waits for room while a line at rest holds its copy: that line ends, so the copy's mark goes.
#[tokio::test]
async fn a_task_that_waits_for_room_lets_an_idle_task_line_go() {
    use super::super::task_copy::Copies;
    use super::super::{Bridge, Shared, chat_reply};
    use app_core::access::Principal;
    use app_platform::operations::OperationError;
    use axum::{body::Body, extract::State};
    fn copies(_: &Principal, op: &str, input: Value) -> Result<Value, OperationError> {
        if op == "end_turn" {
            LET_GO
                .lock()
                .unwrap()
                .push(input["taskId"].as_str().unwrap().to_owned());
        }
        Ok(json!({ "outcome": "refused", "reason": "busy" }))
    }
    let way = Copies {
        path_of: copies,
        call: copies,
        ..Copies::default()
    };
    let rig = Rig::new("task-let-go");
    let app: Shared = std::sync::Arc::new(Bridge {
        copies: way,
        lanes: Lanes::over_copies(way),
        ..Bridge::default()
    });
    let (scene, _copy) = lent_copy();
    let work = TaskWork {
        task: "t1".into(),
        dir: scene.lend("copy").unwrap(),
        token: "0".repeat(32),
    };
    let (held, _) = app
        .lanes
        .ensure_in(&rig.target, "mira", rig.spec(), Some(work))
        .await
        .unwrap();
    let (plain, _) = app
        .lanes
        .ensure(&rig.target, "mira", rig.spec())
        .await
        .unwrap();
    // Lines with no letter on its way, as a viewer leaves them.
    held.only_viewed();
    plain.only_viewed();
    let body =
        json!({ "expectedProfile": "p", "agentId": "lev", "message": "m", "taskId": "t-new" });
    let answer = chat_reply(State(app.clone()), Body::from(body.to_string())).await;
    assert_eq!(answer.status(), axum::http::StatusCode::CONFLICT);
    assert!(held.pid().await.is_none(), "the task's line still runs");
    assert_eq!(*LET_GO.lock().unwrap(), ["t1"]);
    assert!(plain.pid().await.is_some(), "a line with no task stays");
    app.lanes.revoke_profile(&rig.target.id).await;
}

/// Lines of one profile start side by side over one `.claude.json`: each keeps the others' trust entries.
#[test]
fn starts_side_by_side_keep_each_others_trust_entries() {
    let rig = Rig::new("trust-together");
    let home = rig.root.join("trust-home");
    fs::create_dir_all(&home).unwrap();
    let (held, rel) = super::super::session::grant_of(&home).unwrap();
    let folders: Vec<PathBuf> = (0..24).map(|i| rig.root.join(format!("w{i}"))).collect();
    let go = std::sync::Barrier::new(folders.len());
    std::thread::scope(|threads| {
        for folder in &folders {
            threads.spawn(|| {
                go.wait();
                prepare_claude_config(&held, &rel, folder).unwrap();
            });
        }
    });
    let doc: Value = serde_json::from_slice(&fs::read(home.join(".claude.json")).unwrap()).unwrap();
    assert_eq!(doc["projects"].as_object().unwrap().len(), folders.len());
}

/// The CLI looks up its trust entry by the real path of the folder it runs in. A work folder reached
/// through a symlink (macOS keeps temporary folders under /var, a link to /private/var) must be trusted
/// under its real path, or the CLI stops at the trust dialog (Neon M01 stream 1 and 3, providers lane).
/// The work folder is a held folder, whose path is its real one; a link cannot be held as a work folder.
#[test]
fn the_trust_entry_names_the_real_path_of_the_work_folder() {
    let rig = Rig::new("config-real-path");
    let home = rig.root.join("trust-home");
    let real = rig.root.join("trust-real");
    let link = rig.root.join("trust-link");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&real).unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let (held, rel) = super::super::session::grant_of(&home).unwrap();
    assert!(
        held.sub(grant_rel(&link)).is_err(),
        "a link is never a work folder"
    );
    let work = held.sub(grant_rel(&real)).unwrap();
    prepare_claude_config(&held, &rel, work.path()).unwrap();
    let doc: Value = serde_json::from_slice(&fs::read(home.join(".claude.json")).unwrap()).unwrap();
    let projects = doc["projects"].as_object().unwrap();
    let key = fs::canonicalize(&real)
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert_eq!(projects[&key]["hasTrustDialogAccepted"], true);
    assert!(!projects.contains_key(link.to_string_lossy().as_ref()));
}

// ---- the owner's keystrokes (F66 input) ------------------------------------------------------

fn keys(rig: &Rig) -> Vec<u8> {
    fs::read(rig.target.home.join("keys")).unwrap_or_default()
}

/// What reached the CLI's stdin after `from` bytes, once `want` of them are there.
async fn typed_since(rig: &Rig, from: usize, want: usize) -> Vec<u8> {
    for _ in 0..40 {
        if keys(rig).len() >= from + want {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    keys(rig).get(from..).unwrap_or_default().to_vec()
}

async fn type_as(
    app: &Shared,
    rig: &Rig,
    v: Value,
    caller: mirror::Caller,
) -> Result<Value, mirror::Refusal> {
    let mut v = v;
    v["expectedProfile"] = rig.target.id.clone().into();
    mirror::input_for(app, &rig.target, v, caller).await
}

async fn type_in(app: &Shared, rig: &Rig, v: Value) -> Result<Value, mirror::Refusal> {
    type_as(app, rig, v, mirror::Caller::Owner).await
}

fn keystroke(conn: &str, seq: i64, data: &str) -> Value {
    json!({"agentId":"mira","action":"input","connection":conn,"seq":seq,"data":data})
}

/// The captain's keystrokes reach an agent on a joined computer: they come through the machine's road,
/// under the alias, and are typed as the owner's own. Only machines of the fleet have that road.
#[tokio::test]
async fn the_ships_keystrokes_reach_the_line_of_its_agent_on_a_joined_computer() {
    let rig = rig_for("typingfar", STAND_IN, "claude");
    let app = bridge(&rig);
    let alias = format!("peer_{}", "a".repeat(64));
    app.lanes
        .ensure(&rig.target, &alias, rig.spec())
        .await
        .unwrap();
    let attach = json!({"agentId":alias,"action":"attach","cols":100,"rows":30,"expectedProfile":rig.target.id});
    let a = mirror::handle_for_caller(&app, &rig.target, attach, mirror::Caller::Delegated)
        .await
        .unwrap();
    assert_eq!(a["write"], true, "{a}");
    let mut key = keystroke(a["connection"].as_str().unwrap(), 1, "Привет");
    key["agentId"] = alias.into();
    let before = keys(&rig).len();
    type_as(&app, &rig, key, mirror::Caller::Delegated)
        .await
        .unwrap();
    assert_eq!(
        typed_since(&rig, before, "Привет".len()).await,
        "Привет".as_bytes()
    );
}

#[tokio::test]
async fn the_owner_types_the_exact_bytes_into_the_lanes_own_pane_and_nothing_is_replayed() {
    let rig = rig_for("typing", STAND_IN, "claude");
    let app = bridge(&rig);
    let (lane, _) = app
        .lanes
        .ensure(&rig.target, "mira", rig.spec())
        .await
        .unwrap();
    let pid = lane.pid().await.unwrap();
    let a = view(
        &app,
        &rig,
        json!({"agentId":"mira","action":"attach","cols":100,"rows":30}),
    )
    .await
    .unwrap();
    assert_eq!(a["state"], "live");
    assert_eq!(a["write"], true);
    let conn = a["connection"].as_str().unwrap().to_owned();

    // Enter, an arrow, Ctrl-C and Cyrillic text: byte for byte, in order, nothing added.
    let mut seq = 0;
    for data in ["\r", "\x1b[A", "\x03", "ls -la Привет\r"] {
        seq += 1;
        let before = keys(&rig).len();
        let r = type_in(&app, &rig, keystroke(&conn, seq, data))
            .await
            .unwrap();
        assert_eq!(r, json!({"accepted": data.len(), "seq": seq}), "{data:?}");
        assert_eq!(
            typed_since(&rig, before, data.len()).await,
            data.as_bytes(),
            "{data:?}"
        );
    }
    assert_eq!(lane.pid().await, Some(pid), "the same CLI, no new shell");
    assert_eq!(rig.count(), 0, "keystrokes are not a message to the model");

    // A repeated or older seq is refused.
    for old in [seq, 1] {
        assert_eq!(
            type_in(&app, &rig, keystroke(&conn, old, "x"))
                .await
                .unwrap_err(),
            (StatusCode::CONFLICT, "duplicate_input")
        );
    }
    // Malformed: nothing, too much, no seq, no connection, a field of another action, a command,
    // a negative seq, keystrokes on a read.
    let mut too_much = keystroke(&conn, 9, "a");
    too_much["data"] = "a".repeat(4097).into();
    let mut no_seq = keystroke(&conn, 9, "a");
    no_seq.as_object_mut().unwrap().remove("seq");
    let mut no_conn = keystroke(&conn, 9, "a");
    no_conn.as_object_mut().unwrap().remove("connection");
    let mut with_cursor = keystroke(&conn, 9, "a");
    with_cursor["cursor"] = 0.into();
    let mut with_command = keystroke(&conn, 9, "a");
    with_command["command"] = "sh".into();
    for bad in [
        keystroke(&conn, 9, ""),
        too_much,
        no_seq,
        no_conn,
        with_cursor,
        with_command,
        keystroke(&conn, -1, "a"),
        json!({"agentId":"mira","action":"read","connection":conn,"cursor":0,"data":"a"}),
    ] {
        assert_eq!(
            type_in(&app, &rig, bad.clone()).await.unwrap_err(),
            (StatusCode::BAD_REQUEST, "invalid_input"),
            "{bad}"
        );
    }
    // 4096 bytes is the most one call carries.
    seq += 1;
    let before = keys(&rig).len();
    type_in(&app, &rig, keystroke(&conn, seq, &"a".repeat(4096)))
        .await
        .unwrap();
    assert_eq!(typed_since(&rig, before, 4096).await.len(), 4096);
    let typed = keys(&rig).len();

    // Not the owner, a paired machine, another member, a connection that is not this view's.
    for caller in [mirror::Caller::Delegated, mirror::Caller::Other] {
        assert_eq!(
            type_as(&app, &rig, keystroke(&conn, 99, "x"), caller)
                .await
                .unwrap_err(),
            (StatusCode::FORBIDDEN, "input_denied")
        );
    }
    let mut stranger = keystroke(&conn, 99, "x");
    stranger["agentId"] = "stranger".into();
    assert_eq!(
        type_in(&app, &rig, stranger).await.unwrap_err(),
        (StatusCode::FORBIDDEN, "input_denied")
    );
    assert_eq!(
        type_in(&app, &rig, keystroke("0123abcd", 99, "x"))
            .await
            .unwrap_err(),
        (StatusCode::CONFLICT, "connection_stale")
    );
    // The viewing entry still never types.
    assert_eq!(
        view(&app, &rig, keystroke(&conn, 99, "x"))
            .await
            .unwrap_err(),
        StatusCode::FORBIDDEN
    );

    // Reconnect: the old connection is stale, the new one starts clean, nothing is replayed.
    let b = view(
        &app,
        &rig,
        json!({"agentId":"mira","action":"attach","cols":100,"rows":30,"takeover":true}),
    )
    .await
    .unwrap();
    let fresh = b["connection"].as_str().unwrap().to_owned();
    assert_ne!(fresh, conn);
    assert_eq!(
        type_in(&app, &rig, keystroke(&conn, 99, "x"))
            .await
            .unwrap_err(),
        (StatusCode::CONFLICT, "connection_stale")
    );
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(
        keys(&rig).len(),
        typed,
        "nothing was typed by the refusals or the reconnect"
    );
    type_in(&app, &rig, keystroke(&fresh, 1, "\r"))
        .await
        .unwrap();
    assert_eq!(typed_since(&rig, typed, 1).await, b"\r");
    app.lanes.revoke_profile(&rig.target.id).await;
}

#[tokio::test]
async fn typing_is_refused_when_the_seat_is_revoked_or_the_line_is_another_one() {
    let rig = rig_for("typing-revoked", STAND_IN, "claude");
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
    let (lane, _) = app
        .lanes
        .ensure(&rig.target, "mira", rig.spec())
        .await
        .unwrap();
    let attach = || async {
        view(
            &app,
            &rig,
            json!({"agentId":"mira","action":"attach","cols":100,"rows":30,"takeover":true}),
        )
        .await
        .unwrap()["connection"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let conn = attach().await;

    // The line died and a new one was started under the same names: the old view types nowhere.
    let old = lane.session().to_owned();
    terminal::kill_server(lane.as_ref()).await;
    let (fresh_lane, fresh) = app
        .lanes
        .ensure(&rig.target, "mira", rig.spec())
        .await
        .unwrap();
    assert!(fresh && fresh_lane.session() != old);
    let before = keys(&rig).len();
    assert_eq!(
        type_in(&app, &rig, keystroke(&conn, 1, "\r"))
            .await
            .unwrap_err(),
        (StatusCode::CONFLICT, "connection_stale")
    );

    // The seat is taken away: refused, and the open view is closed.
    let conn = attach().await;
    crew.lock().unwrap()["members"] = json!([]);
    assert_eq!(
        type_in(&app, &rig, keystroke(&conn, 1, "\r"))
            .await
            .unwrap_err(),
        (StatusCode::FORBIDDEN, "input_denied")
    );
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(keys(&rig).len(), before, "nothing reached the CLI");
    app.lanes.revoke_profile(&rig.target.id).await;
}

#[tokio::test]
async fn typing_is_refused_in_pause_and_a_paused_view_says_it_cannot_write() {
    const MARK: &str = "HORNHOOF_PAUSE_CHILD";
    if !alone_with(MARK, &[]) {
        return;
    }
    let rig = rig_for("typing-pause", STAND_IN, "claude");
    let app = bridge(&rig);
    app.lanes
        .ensure(&rig.target, "mira", rig.spec())
        .await
        .unwrap();
    let live = view(
        &app,
        &rig,
        json!({"agentId":"mira","action":"attach","cols":100,"rows":30}),
    )
    .await
    .unwrap();
    assert_eq!(live["write"], true);
    let conn = live["connection"].as_str().unwrap().to_owned();
    let before = keys(&rig).len();
    app_core::pause::set(true);
    assert_eq!(
        type_in(&app, &rig, keystroke(&conn, 1, "\x03"))
            .await
            .unwrap_err(),
        (StatusCode::LOCKED, "paused")
    );
    let paused = view(
        &app,
        &rig,
        json!({"agentId":"mira","action":"read","connection":conn,"cursor":0}),
    )
    .await
    .unwrap();
    assert_eq!(paused["state"], "paused");
    assert_eq!(paused["write"], false);
    app_core::pause::set(false);
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(
        keys(&rig).len(),
        before,
        "nothing was kept to be typed after the pause"
    );
    // After the pause the same view types again, and seq 1 is still free: nothing was taken.
    type_in(&app, &rig, keystroke(&conn, 1, "\r"))
        .await
        .unwrap();
    assert_eq!(typed_since(&rig, before, 1).await, b"\r");
    app.lanes.revoke_profile(&rig.target.id).await;
}

/// Keystrokes hold only their own work's turn, and only that: while one work's send hangs,
/// another work is typed into; while a read of a view waits for output, the same view is typed into.
#[tokio::test]
async fn keystrokes_wait_neither_for_another_works_send_nor_for_a_read_of_their_own_view() {
    let rig = rig_for("typing-gates", STAND_IN, "claude");
    let app: Shared = std::sync::Arc::new(Bridge {
        crew: mirror::test_crew(&rig.target.id, &["mira", "lev"]),
        ..Bridge::default()
    });
    let mut conns = Vec::new();
    for agent in ["mira", "lev"] {
        app.lanes
            .ensure(&rig.target, agent, rig.spec())
            .await
            .unwrap();
        let a = view(
            &app,
            &rig,
            json!({"agentId":agent,"action":"attach","cols":100,"rows":30}),
        )
        .await
        .unwrap();
        assert_eq!(a["write"], true, "{agent}");
        conns.push(a["connection"].as_str().unwrap().to_owned());
    }
    let quick = std::time::Duration::from_secs(3);

    // Mira's send hangs (her keystroke turn is held): Lev is typed into all the same.
    let hung = app
        .mirrors
        .hold_for_test(&rig.target.id, "mira", true)
        .await;
    let before = keys(&rig).len();
    let mut to_lev = keystroke(&conns[1], 1, "\x1b[A");
    to_lev["agentId"] = "lev".into();
    let typed = tokio::time::timeout(quick, type_in(&app, &rig, to_lev))
        .await
        .expect("another work's hung send held this one up");
    assert_eq!(typed.unwrap()["accepted"], 3);
    assert_eq!(typed_since(&rig, before, 3).await, b"\x1b[A");
    // Mira herself waits for her own turn: her keystrokes stay in order.
    assert!(
        tokio::time::timeout(
            std::time::Duration::from_millis(300),
            type_in(&app, &rig, keystroke(&conns[0], 1, "x"))
        )
        .await
        .is_err(),
        "a keystroke overtook the one before it"
    );
    drop(hung);

    // A read of Mira's view waits for output (her view gate is held): her keystrokes still go.
    let reading = app
        .mirrors
        .hold_for_test(&rig.target.id, "mira", false)
        .await;
    let before = keys(&rig).len();
    let typed = tokio::time::timeout(quick, type_in(&app, &rig, keystroke(&conns[0], 2, "\r")))
        .await
        .expect("a waiting read held up the keystrokes of its view");
    assert_eq!(typed.unwrap()["accepted"], 1);
    assert_eq!(typed_since(&rig, before, 1).await, b"\r");
    drop(reading);
    app.lanes.revoke_profile(&rig.target.id).await;
}

// ---- the owner's paste (F66) ---------------------------------------------------------------

/// A paste: the call of a keystroke, marked as pasted text.
fn paste_call(conn: &str, seq: i64, data: &str) -> Value {
    let mut v = keystroke(conn, seq, data);
    v["paste"] = true.into();
    v
}

/// The stand-in's line with the owner's view open: the app and the view's connection.
async fn attached(rig: &Rig) -> (Shared, String) {
    let app = bridge(rig);
    app.lanes
        .ensure(&rig.target, "mira", rig.spec())
        .await
        .unwrap();
    let a = view(
        &app,
        rig,
        json!({"agentId":"mira","action":"attach","cols":100,"rows":30}),
    )
    .await
    .unwrap();
    assert_eq!(a["write"], true, "{a}");
    let conn = a["connection"].as_str().unwrap().to_owned();
    (app, conn)
}

/// The stand-in asks for bracketed paste before the view opens: several lines are one paste to it,
/// with no carriage return it could take for the Enter.
#[tokio::test]
async fn a_paste_of_several_lines_is_one_paste_and_nothing_is_sent_until_enter() {
    let rig = rig_for("paste", STAND_IN, "claude");
    let (app, conn) = attached(&rig).await;

    // Nothing but control characters: nothing to paste, and the `seq` is not spent.
    assert_eq!(
        type_in(&app, &rig, paste_call(&conn, 1, "\x1b\x07\u{9b}"))
            .await
            .unwrap_err(),
        (StatusCode::BAD_REQUEST, "invalid_input")
    );
    let text = "вставка 1\r\nстрока 2";
    let want = "\x1b[200~вставка 1\nстрока 2\x1b[201~";
    let before = keys(&rig).len();
    assert_eq!(
        type_in(&app, &rig, paste_call(&conn, 1, text))
            .await
            .unwrap(),
        json!({"accepted": text.len(), "seq": 1})
    );
    assert_eq!(typed_since(&rig, before, want.len()).await, want.as_bytes());
    assert_eq!(rig.count(), 0, "a paste is not sent by itself");

    type_in(&app, &rig, keystroke(&conn, 2, "\r"))
        .await
        .unwrap();
    for _ in 0..40 {
        if rig.count() > 0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(rig.count(), 1);
    assert_eq!(
        rig.file_text("prompts.jsonl").unwrap(),
        "\"вставка 1\\nстрока 2\"\n"
    );

    // Nothing inside the text ends the paste or stands for the Enter.
    let text = "a\x1b[201~\rb\u{9b}201~\x07\0\tc\rd";
    let want = "\x1b[200~a[201~\nb201~\tc\nd\x1b[201~";
    let before = keys(&rig).len();
    type_in(&app, &rig, paste_call(&conn, 3, text))
        .await
        .unwrap();
    assert_eq!(typed_since(&rig, before, want.len()).await, want.as_bytes());

    // Typed, not pasted: the same bytes go as they are.
    let text = "вставка 1\r\nстрока 2\x1b[201~\r\t";
    let before = keys(&rig).len();
    type_in(&app, &rig, keystroke(&conn, 4, text))
        .await
        .unwrap();
    assert_eq!(typed_since(&rig, before, text.len()).await, text.as_bytes());
    app.lanes.revoke_profile(&rig.target.id).await;
}

/// The marks are tmux's, and only for a program that asked for them: without that the text goes as
/// plain text, its line ends as line feeds.
#[tokio::test]
async fn a_paste_to_a_program_that_asked_for_no_marks_goes_as_plain_text() {
    const ASKS: &str = r"\x1b[?2004h";
    assert!(STAND_IN.contains(ASKS));
    let rig = rig_for("paste-unmarked", &STAND_IN.replace(ASKS, ""), "claude");
    let (app, conn) = attached(&rig).await;
    let want = "вставка 1\nстрока 2";
    let before = keys(&rig).len();
    type_in(&app, &rig, paste_call(&conn, 1, "вставка 1\r\nстрока 2"))
        .await
        .unwrap();
    assert_eq!(typed_since(&rig, before, want.len()).await, want.as_bytes());
    app.lanes.revoke_profile(&rig.target.id).await;
}

/// `paste` belongs to keystrokes only and is refused by the same rules as typing; no line is needed.
#[tokio::test]
async fn a_paste_is_input_only_and_is_refused_as_typing_is() {
    const MARK: &str = "HORNHOOF_PASTE_CHILD";
    if !alone_with(MARK, &[]) {
        return;
    }
    let rig = Rig::new("paste-refused");
    let app = bridge(&rig);
    for call in [
        json!({"agentId":"mira","action":"attach","cols":100,"rows":30,"paste":true}),
        json!({"agentId":"mira","action":"read","connection":"c","cursor":0,"paste":true}),
    ] {
        assert_eq!(
            view(&app, &rig, call.clone()).await.unwrap_err(),
            StatusCode::BAD_REQUEST,
            "{call}"
        );
    }
    for only_controls in ["\x1b", "\x07\0\u{9b}\x7f"] {
        assert_eq!(
            type_in(&app, &rig, paste_call("c", 1, only_controls))
                .await
                .unwrap_err(),
            (StatusCode::BAD_REQUEST, "invalid_input"),
            "{only_controls:?}"
        );
    }
    // The size is that of what was sent, before anything is taken out of it.
    assert_eq!(
        type_in(&app, &rig, paste_call("c", 1, &"\x1b".repeat(4097)))
            .await
            .unwrap_err(),
        (StatusCode::BAD_REQUEST, "invalid_input")
    );
    let crew = mira_on(&rig.target.id, &"ab".repeat(32));
    let far = over_crew(&rig, &std::sync::Arc::new(std::sync::Mutex::new(crew)));
    assert_eq!(
        type_in(&far, &rig, paste_call("c", 1, "text"))
            .await
            .unwrap_err(),
        (StatusCode::FORBIDDEN, "input_denied")
    );
    app_core::pause::set(true);
    assert_eq!(
        type_in(&app, &rig, paste_call("c", 1, "text"))
            .await
            .unwrap_err(),
        (StatusCode::LOCKED, "paused")
    );
}

// ---- TERMINAL-ETA p.1: opening the terminal starts the line --------------------------------

/// The owner opens the terminal: an attach asking for the line (`start`).
fn opening() -> Value {
    json!({"agentId":"mira","action":"attach","cols":100,"rows":30,"start":true})
}

/// A bridge whose open terminal starts the rig's stand-in in place of the installed CLI.
fn opened(rig: &Rig) -> Shared {
    let app = bridge(rig);
    app.mirrors.start_with_for_test(rig.root.join("claude"));
    app
}

/// Opens as the client does: `starting` (read-only, no connection) until the line is up.
async fn open_terminal(app: &Shared, rig: &Rig, v: Value) -> Value {
    for _ in 0..300 {
        let r = view(app, rig, v.clone()).await.unwrap();
        if r["state"] != "starting" {
            return r;
        }
        assert_eq!(r["write"], false, "{r}");
        assert!(r.get("connection").is_none(), "{r}");
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    panic!("the line never came up");
}

async fn view_by(
    app: &Shared,
    rig: &Rig,
    v: Value,
    caller: mirror::Caller,
) -> Result<Value, StatusCode> {
    let mut v = v;
    v["expectedProfile"] = rig.target.id.clone().into();
    mirror::handle_for_caller(app, &rig.target, v, caller).await
}

/// The process has ended (within 3 s).
async fn ended(pid: u32) -> bool {
    for _ in 0..30 {
        let alive = std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if !alive {
            return true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    false
}

/// Nothing started: no line in the lanes and no CLI ever ran for the rig.
async fn nothing_started(app: &Shared, rig: &Rig, agent: &str) {
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert!(
        app.lanes
            .get(&rig.target.id, agent, Cli::Claude)
            .await
            .is_none()
    );
    assert!(rig.file_text("standin.json").is_none(), "a CLI ran");
}

/// A restarted server finds the old line's tmux still running on the line's socket: the new line
/// replaces it and comes up, every time.
#[tokio::test]
async fn a_line_started_over_the_tmux_of_a_line_before_a_restart_comes_up_every_time() {
    let rig = Rig::new("resocket");
    // Each round is a restart: the lanes before it are kept, as a process that died leaves its tmux.
    let mut before = Vec::new();
    let mut pids = Vec::new();
    for round in 0..5 {
        let lanes = Lanes::default();
        let (lane, fresh) = lanes
            .ensure(&rig.target, "mira", rig.spec())
            .await
            .unwrap_or_else(|e| panic!("round {round}: {e}"));
        assert!(fresh && lane.alive().await, "round {round}");
        let pid = lane.pid().await.unwrap();
        for old in &pids {
            assert!(
                ended(*old).await,
                "round {round}: the CLI {old} of before still runs"
            );
        }
        pids.push(pid);
        before.push(lanes);
    }
    assert_eq!(rig.count(), 0);
    if let Some(last) = before.last() {
        last.revoke_profile(&rig.target.id).await;
    }
}

#[tokio::test]
async fn opening_the_terminal_starts_the_line_without_a_message_and_the_owner_types_at_once() {
    let rig = Rig::new("open");
    let app = opened(&rig);
    // A look without `start` (another device, an old client) starts nothing.
    let look = view(
        &app,
        &rig,
        json!({"agentId":"mira","action":"attach","cols":100,"rows":30}),
    )
    .await
    .unwrap();
    assert_eq!(look["state"], "no-lane");
    assert_eq!(look["write"], false);
    nothing_started(&app, &rig, "mira").await;
    // `start` belongs to an attach only.
    assert_eq!(
        view(
            &app,
            &rig,
            json!({"agentId":"mira","action":"read","connection":"c","cursor":0,"start":true})
        )
        .await
        .unwrap_err(),
        StatusCode::BAD_REQUEST
    );

    // The first open of a member that never worked: `starting`, then the live line with input.
    let first = view(&app, &rig, opening()).await.unwrap();
    assert_eq!(first["state"], "starting");
    assert_eq!(first["write"], false);
    let live = open_terminal(&app, &rig, opening()).await;
    assert_eq!(live["state"], "live", "{live}");
    assert_eq!(live["write"], true);
    let conn = live["connection"].as_str().unwrap().to_owned();
    let lane = app
        .lanes
        .get(&rig.target.id, "mira", Cli::Claude)
        .await
        .unwrap();
    let pid = lane.pid().await.unwrap();
    // The assignment (F46 v2): "auto" names no model; the orchestrator's role gives `xhigh`.
    let argv: Vec<String> = serde_json::from_value(rig.standin()["argv"].clone()).unwrap();
    assert!(!argv.iter().any(|a| a == "--model"), "{argv:?}");
    assert!(
        argv.windows(2).any(|w| w == ["--effort", "xhigh"]),
        "{argv:?}"
    );
    let before = keys(&rig).len();
    assert_eq!(
        type_in(&app, &rig, keystroke(&conn, 1, "\r"))
            .await
            .unwrap(),
        json!({"accepted": 1, "seq": 1})
    );
    assert_eq!(typed_since(&rig, before, 1).await, b"\r");
    assert_eq!(rig.count(), 0, "opening asked nothing of the model");

    // Opened again: the same line and pane, no second CLI.
    let again = open_terminal(
        &app,
        &rig,
        json!({"agentId":"mira","action":"attach","cols":100,"rows":30,"start":true,"takeover":true}),
    )
    .await;
    assert_eq!(again["state"], "live");
    assert_eq!(again["write"], true);
    let same = app
        .lanes
        .get(&rig.target.id, "mira", Cli::Claude)
        .await
        .unwrap();
    assert!(std::sync::Arc::ptr_eq(&same, &lane));
    assert_eq!(lane.pid().await, Some(pid));

    // After a restart of the server (new lanes, views and turns): one new line, the old one gone.
    let after = opened(&rig);
    let restarted = open_terminal(&after, &rig, opening()).await;
    assert_eq!(restarted["state"], "live", "{restarted}");
    assert_eq!(restarted["write"], true);
    let fresh = after
        .lanes
        .get(&rig.target.id, "mira", Cli::Claude)
        .await
        .unwrap();
    let fresh_pid = fresh.pid().await.unwrap();
    assert_ne!(fresh_pid, pid);
    // The same socket now holds the new line: the old CLI itself must be gone.
    assert!(ended(pid).await, "the CLI of before the restart still runs");
    let once_more = open_terminal(
        &after,
        &rig,
        json!({"agentId":"mira","action":"attach","cols":100,"rows":30,"start":true,"takeover":true}),
    )
    .await;
    assert_eq!(once_more["state"], "live");
    assert_eq!(fresh.pid().await, Some(fresh_pid));
    assert_eq!(rig.count(), 0);
    after.lanes.revoke_profile(&rig.target.id).await;
    app.lanes.revoke_profile(&rig.target.id).await;
}

#[tokio::test]
async fn an_open_terminal_starts_nothing_for_another_caller_a_stranger_or_in_pause() {
    const MARK: &str = "HORNHOOF_PAUSE_CHILD";
    if !alone_with(MARK, &[]) {
        return;
    }
    let rig = Rig::new("open-refused");
    let app = opened(&rig);
    // Anyone else the route lets through (not the local owner) views only.
    let other = view_by(&app, &rig, opening(), mirror::Caller::Other)
        .await
        .unwrap();
    assert_eq!(other["state"], "no-lane");
    assert_eq!(other["write"], false);
    nothing_started(&app, &rig, "mira").await;
    // Not a member working with this profile (another subscription): refused.
    let mut stranger = opening();
    stranger["agentId"] = "lev".into();
    assert_eq!(
        view(&app, &rig, stranger).await.unwrap_err(),
        StatusCode::FORBIDDEN
    );
    nothing_started(&app, &rig, "lev").await;
    // A CLI that cannot start: `unavailable` with its machine reason, and no new try for a while.
    let broken = bridge(&rig);
    broken.mirrors.start_with_for_test(rig.root.join("absent"));
    let failed = open_terminal(&broken, &rig, opening()).await;
    assert_eq!(failed["state"], "unavailable", "{failed}");
    assert_eq!(failed["reason"], "cli_missing");
    assert_eq!(failed["write"], false);
    let still = view(&broken, &rig, opening()).await.unwrap();
    assert_eq!(
        (&still["state"], &still["reason"]),
        (&json!("unavailable"), &json!("cli_missing"))
    );
    nothing_started(&broken, &rig, "mira").await;
    // In pause the owner's open is told `paused` and starts nothing.
    app_core::pause::set(true);
    let paused = view(&app, &rig, opening()).await.unwrap();
    assert_eq!(paused["state"], "paused");
    assert_eq!(paused["write"], false);
    nothing_started(&app, &rig, "mira").await;
    // After the pause the same open starts the line.
    app_core::pause::set(false);
    let live = open_terminal(&app, &rig, opening()).await;
    assert_eq!(live["state"], "live", "{live}");
    assert_eq!(live["write"], true);
    assert_eq!(rig.count(), 0);
    app.lanes.revoke_profile(&rig.target.id).await;
}

// ---- the terminal of an agent another machine is named for ------------------------------

/// The rig's crew: `mira` of this profile, on a subscription of `machine`.
fn mira_on(profile: &str, machine: &str) -> Value {
    json!({
        "subscriptions": [{"id": "sub", "profileId": profile, "machineId": machine, "enabled": true}],
        "members": [{"id": "mira", "kind": "agent", "name": "Mira", "role": "Developer", "subscriptionId": "sub"}],
    })
}

/// A bridge over a crew the test changes, whose open terminal would start the rig's stand-in.
fn over_crew(rig: &Rig, crew: &std::sync::Arc<std::sync::Mutex<Value>>) -> Shared {
    let seen = crew.clone();
    let app: Shared = std::sync::Arc::new(Bridge {
        crew: mirror::Crew(std::sync::Arc::new(move || {
            Some(seen.lock().unwrap().clone())
        })),
        ..Bridge::default()
    });
    app.mirrors.start_with_for_test(rig.root.join("claude"));
    app
}

/// The owner moved an agent to another subscription and back: the mark of the withdrawn line told open views
/// so, and must not keep a new terminal from its line.
#[tokio::test]
async fn a_terminal_opened_after_the_agent_came_back_to_the_profile_starts_its_line() {
    let rig = rig_for("came-back", STAND_IN, "claude");
    let crew = std::sync::Arc::new(std::sync::Mutex::new(mira_on(&rig.target.id, "local")));
    let app = over_crew(&rig, &crew);
    let opening = json!({"agentId":"mira","action":"attach","start":true,"cols":100,"rows":30});
    let first = open_terminal(&app, &rig, opening.clone()).await;
    assert_eq!(first["state"], "live", "{first}");

    // Moved to another profile: the server ends the old line, and a terminal of it is refused.
    let away = mira_on("another-profile", "local");
    *crew.lock().unwrap() = away.clone();
    app.close_old_lines(&away).await;
    let gone = view(&app, &rig, opening.clone()).await;
    assert!(
        !matches!(&gone, Ok(r) if r["state"] == "starting" || r["state"] == "live"),
        "{gone:?}"
    );

    // Back again. A glance without `start` still says what happened; opening starts the line.
    *crew.lock().unwrap() = mira_on(&rig.target.id, "local");
    let glance = view(&app, &rig, json!({"agentId":"mira","action":"attach"}))
        .await
        .unwrap();
    assert_eq!(glance["state"], "revoked", "{glance}");
    let back = view(&app, &rig, opening.clone()).await.unwrap();
    assert_eq!(back["state"], "starting", "{back}");
    let live = open_terminal(&app, &rig, opening).await;
    assert_eq!(live["state"], "live", "{live}");
    app.lanes.revoke_profile(&rig.target.id).await;
}

/// A paired machine that opens the terminal with `start` gets the line of its own alias up, as the owner
/// does here. Which agent is on this machine is the pair's side to say; here only its alias is taken.
#[tokio::test]
async fn a_paired_machine_that_opens_the_terminal_starts_the_line_of_its_alias() {
    let rig = rig_for("peer-opens", STAND_IN, "claude");
    let app = opened(&rig);
    let mine = alias(9);
    let opening = json!({"agentId":mine,"action":"attach","start":true,"model":"sonnet","cols":100,"rows":30});
    let first = view_as(&app, &rig, opening.clone(), true).await.unwrap();
    assert_eq!(first["state"], "starting", "{first}");
    let mut live = first;
    for _ in 0..300 {
        if live["state"] != "starting" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        live = view_as(&app, &rig, opening.clone(), true).await.unwrap();
    }
    assert_eq!(live["state"], "live", "{live}");
    assert_eq!(live["write"], true, "{live}");
    // The model the other side says its agent is assigned: this machine's crew does not know the agent.
    assert_eq!(live["model"], "sonnet", "{live}");

    // Still refused: an agent that is not a pair's alias, and an excluded one.
    let crew_member = json!({"agentId":"mira","action":"attach","start":true});
    assert_eq!(
        view_as(&app, &rig, crew_member, true).await.unwrap_err(),
        StatusCode::FORBIDDEN
    );
    let out = alias(10);
    app_core::exclusion::publish_excluded([out.clone()].into());
    let refused = view_as(
        &app,
        &rig,
        json!({"agentId":out,"action":"attach","start":true}),
        true,
    )
    .await;
    app_core::exclusion::publish_excluded(Default::default());
    assert_eq!(refused.unwrap_err(), StatusCode::FORBIDDEN);
    app.lanes.revoke_profile(&rig.target.id).await;
}

#[tokio::test]
async fn an_open_terminal_starts_nothing_for_an_agent_another_machine_is_named_for() {
    // A CLI's own line, Codex's and OpenCode's: the refusal comes before they part.
    for (name, kind) in [
        ("open-far-claude", "claude"),
        ("open-far-codex", "plan"),
        ("open-far-api", "api"),
    ] {
        let rig = rig_for(name, STAND_IN, kind);
        let crew = mira_on(&rig.target.id, &"ab".repeat(32));
        let app = over_crew(&rig, &std::sync::Arc::new(std::sync::Mutex::new(crew)));
        let first = view(&app, &rig, opening()).await.unwrap();
        assert_eq!(first["state"], "starting", "{kind}: {first}");
        let refused = open_terminal(&app, &rig, opening()).await;
        assert_eq!(refused["state"], "unavailable", "{kind}: {refused}");
        assert_eq!(refused["reason"], "other_machine", "{kind}: {refused}");
        assert_eq!(refused["write"], false, "{kind}");
        nothing_started(&app, &rig, "mira").await;
        assert!(
            !super::test_profile_lanes(&rig.target.id).exists(),
            "{kind}"
        );
    }
}

#[tokio::test]
async fn a_line_opened_before_the_agent_moved_is_still_read_and_takes_no_keys() {
    let rig = rig_for("typing-moved", STAND_IN, "claude");
    let here = mira_on(&rig.target.id, "local");
    let crew = std::sync::Arc::new(std::sync::Mutex::new(here.clone()));
    let app = over_crew(&rig, &crew);
    let (lane, _) = app
        .lanes
        .ensure(&rig.target, "mira", rig.spec())
        .await
        .unwrap();
    let pid = lane.pid().await.unwrap();
    let a = view(
        &app,
        &rig,
        json!({"agentId":"mira","action":"attach","cols":100,"rows":30}),
    )
    .await
    .unwrap();
    assert_eq!(a["state"], "live");
    let conn = a["connection"].as_str().unwrap().to_owned();

    *crew.lock().unwrap() = mira_on(&rig.target.id, &"ab".repeat(32));
    let before = keys(&rig).len();
    assert_eq!(
        type_in(&app, &rig, keystroke(&conn, 1, "x"))
            .await
            .unwrap_err(),
        (StatusCode::FORBIDDEN, "input_denied")
    );
    assert!(typed_since(&rig, before, 1).await.is_empty());
    assert!(lane.alive().await);
    assert_eq!(lane.pid().await, Some(pid));
    let read = view(
        &app,
        &rig,
        json!({"agentId":"mira","action":"read","connection":conn,"cursor":0}),
    )
    .await
    .unwrap();
    assert_eq!(read["state"], "live", "{read}");

    // Back on this machine, the same view takes keys again.
    *crew.lock().unwrap() = here;
    type_in(&app, &rig, keystroke(&conn, 2, "x")).await.unwrap();
    assert_eq!(typed_since(&rig, before, 1).await, b"x");
    app.lanes.revoke_profile(&rig.target.id).await;
}

/// macOS: `sun_path` holds 104 bytes with its NUL. Every lane socket must fit, for the longest
/// profile id (`p` and 39 hex), whatever the temp folder: the root is a short folder of `/tmp` when
/// the scratch one is too long ([`terminal::socket_dir`]). The whole path is counted.
#[test]
fn every_lane_socket_fits_the_macos_limit() {
    let profile = format!("p{}", "f".repeat(39));
    assert!(super::super::runtime::filters::profile_id(&profile));
    let root = lanes_root().unwrap();
    for cli in [Cli::Claude, Cli::Kimi, Cli::Antigravity] {
        let sock = root
            .path()
            .join(lane_dir(&profile, "mira", cli, None))
            .join("tmux.sock");
        assert!(
            sock.as_os_str().len() <= terminal::SOCKET_PATH_MAX,
            "{} bytes: {sock:?}",
            sock.as_os_str().len()
        );
    }
}

/// tmux as F66 found it on the captain's Mac (3.6a): with a read-only client attached, `send-keys`
/// is refused ("client is read-only"). A tmux command line names no client, so its target client
/// is the best client of the session: the view's own read-only client. tmux here (3.3a) types the
/// keys all the same, so this one refuses as 3.6a did. The real tmux does everything else.
const READ_ONLY_TMUX: &str = r#"#!/bin/sh
sock=""
prev=""
for a in "$@"; do
  if [ "$prev" = "-S" ]; then sock="$a"; fi
  prev="$a"
done
for a in "$@"; do
  case "$a" in
    send-keys|send)
      case "$("@TMUX@" -S "$sock" list-clients -F '#{client_readonly}' 2>/dev/null)" in
        *1*) echo "client is read-only" >&2; exit 1 ;;
      esac ;;
  esac
done
exec "@TMUX@" "$@"
"#;

/// F66 (captain's Mac, tmux 3.6a): with the owner's view open, the owner's Enter and the lane's own
/// Enter after a pasted message go into the pane itself, not through a client: no viewer's client
/// is asked, and the view stays read-only.
#[tokio::test]
async fn the_owners_keys_and_the_lanes_enter_reach_the_pane_past_a_read_only_view() {
    const MARK: &str = "HORNHOOF_READ_ONLY_CHILD";
    if std::env::var_os(MARK).is_none() {
        let dir = super::super::staging::Scratch::temporary().unwrap();
        let tmux = tmux_script(&dir.0, READ_ONLY_TMUX);
        alone_with(MARK, &[("HORNHOOF_TMUX_BIN", tmux.as_os_str())]);
        return;
    }
    let rig = rig_for("typing-read-only", STAND_IN, "claude");
    let app = bridge(&rig);
    let (lane, _) = app
        .lanes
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
    assert_eq!(a["state"], "live");
    assert_eq!(a["write"], true);
    let conn = a["connection"].as_str().unwrap().to_owned();
    let clients = || async {
        let out = terminal::run(
            lane.as_ref(),
            &["list-clients", "-F", "#{client_readonly}"],
            None,
        )
        .await
        .unwrap();
        String::from_utf8(out).unwrap()
    };
    assert_eq!(
        clients().await.trim(),
        "1",
        "the view's client is read-only"
    );

    let mut seq = 0;
    for data in ["\r", "x\r", "\x1b[A"] {
        seq += 1;
        let before = keys(&rig).len();
        let r = type_in(&app, &rig, keystroke(&conn, seq, data))
            .await
            .unwrap();
        assert_eq!(r, json!({"accepted": data.len(), "seq": seq}), "{data:?}");
        assert_eq!(
            typed_since(&rig, before, data.len()).await,
            data.as_bytes(),
            "{data:?}"
        );
    }
    // A message of the chat while the view is open: pasted, then the lane's Enter sends it.
    lane.ask("Привет").await.unwrap();
    assert_eq!(rig.count(), 1);
    assert_eq!(
        clients().await.trim(),
        "1",
        "the view is still read-only, and no other client was attached"
    );
    app.lanes.revoke_profile(&rig.target.id).await;
}

/// The owner's keys go whole: nothing is not a send, 64 KiB and more go in one piece, two sends at
/// once into one pane each go whole (each in its own buffer: one name would paste one of them
/// twice and lose the other), and tmux keeps no buffer of any of them.
#[tokio::test]
async fn the_owners_keys_go_whole_one_send_at_a_time_and_tmux_keeps_none_of_them() {
    let rig = rig_for("typing-whole", STAND_IN, "claude");
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    let buffers = || async {
        let out = terminal::run(lane.as_ref(), &["list-buffers"], None)
            .await
            .unwrap();
        String::from_utf8(out).unwrap()
    };
    assert_eq!(buffers().await, "");

    let before = keys(&rig).len();
    assert_eq!(
        terminal::keys(lane.as_ref(), b"").await,
        Err("nothing to send".to_owned())
    );
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(keys(&rig).len(), before, "nothing was typed");

    let big: Vec<u8> = (0..70_000u32).map(|i| b'a' + (i % 26) as u8).collect();
    let before = keys(&rig).len();
    terminal::keys(lane.as_ref(), &big).await.unwrap();
    assert!(
        typed_since(&rig, before, big.len()).await == big,
        "70 000 bytes, whole"
    );
    assert_eq!(buffers().await, "", "no buffer is kept");

    let one = [b"1".repeat(20_000), b"\r".to_vec()].concat();
    let two = [b"2".repeat(20_000), b"\x03".to_vec()].concat();
    let before = keys(&rig).len();
    let (a, b) = tokio::join!(
        terminal::keys(lane.as_ref(), &one),
        terminal::keys(lane.as_ref(), &two)
    );
    a.unwrap();
    b.unwrap();
    let got = typed_since(&rig, before, one.len() + two.len()).await;
    assert!(
        got == [one.clone(), two.clone()].concat() || got == [two, one].concat(),
        "each send whole, not mixed ({} bytes)",
        got.len()
    );
    assert_eq!(buffers().await, "", "no buffer is kept");
    lanes.revoke_profile(&rig.target.id).await;
}

/// The tmux of this machine, as a lane finds it with no `HORNHOOF_TMUX_BIN`.
fn system_tmux() -> std::path::PathBuf {
    [
        "/usr/bin/tmux",
        "/usr/local/bin/tmux",
        "/opt/homebrew/bin/tmux",
    ]
    .into_iter()
    .map(std::path::PathBuf::from)
    .find(|p| p.is_file())
    .or_else(|| {
        std::env::split_paths(&std::env::var_os("PATH")?)
            .map(|d| d.join("tmux"))
            .find(|p| p.is_file())
    })
    .expect("tmux")
}

/// How many modes of tmux the lane's pane is in (copy, view, clock, ...: `#{pane_in_mode}` counts
/// them; `0` is the program itself).
async fn in_mode(lane: &NativeLane) -> String {
    let out = terminal::run(
        lane,
        &[
            "display-message",
            "-p",
            "-t",
            terminal::SESSION,
            "#{pane_in_mode}",
        ],
        None,
    )
    .await
    .unwrap();
    String::from_utf8(out).unwrap().trim().to_owned()
}

/// F66 on the captain's Mac (tmux 3.6a): a pane left in a mode of tmux (`pane_in_mode=1`) held the
/// message and its Enter, and the CLI read nothing for 45 s. tmux 3.3a here still writes a paste
/// past a mode, so what is asked of every version is the terminal's own rule: the owner's keys and
/// the lane's message take the pane out of the mode, then go to the CLI.
#[tokio::test]
async fn the_owners_keys_and_a_message_take_the_pane_out_of_a_mode_and_reach_the_cli() {
    let rig = rig_for("typing-in-mode", STAND_IN, "claude");
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();

    terminal::run(lane.as_ref(), &["copy-mode", "-t", terminal::SESSION], None)
        .await
        .unwrap();
    assert_ne!(in_mode(&lane).await, "0", "{}", pane_state(&lane).await);
    let before = keys(&rig).len();
    terminal::keys(lane.as_ref(), b"x\r").await.unwrap();
    assert_eq!(typed_since(&rig, before, 2).await, b"x\r");
    assert_eq!(in_mode(&lane).await, "0", "the owner's keys left the mode");

    terminal::run(lane.as_ref(), &["copy-mode", "-t", terminal::SESSION], None)
        .await
        .unwrap();
    assert_ne!(in_mode(&lane).await, "0", "{}", pane_state(&lane).await);
    assert_eq!(lane.ask("в режиме").await.unwrap(), "ответ #1: в режиме");
    assert_eq!(in_mode(&lane).await, "0", "the message left the mode");
    lanes.revoke_profile(&rig.target.id).await;
}

/// tmux for a test that hears what a view says to its own client: everything written to the stdin
/// of a control client (`-C attach`) is also kept in `@LOG@`. The real tmux does the rest. tmux takes
/// this script's place (`exec`, its stdin through a fifo that `tee` fills): the view's client is the
/// process the view kills when it closes or is dropped, so no client outlives its test (a client
/// left behind kept what the test run held open, the shared run lock among it).
const LOGGING_TMUX: &str = r#"#!/bin/sh
case " $* " in
  *" -C attach "*)
    fifo="@LOG@.$$.fifo"
    mkfifo -m 600 "$fifo" || exit 1
    exec 3<&0
    (exec 4>"$fifo"; rm -f "$fifo"; exec /usr/bin/tee -a "@LOG@" <&3 >&4 4>&-) &
    exec "@TMUX@" "$@" <"$fifo" 3<&-
    ;;
esac
exec "@TMUX@" "$@"
"#;

/// What tmux says of the lane's pane and clients, for a failure.
async fn pane_state(lane: &NativeLane) -> String {
    let say = |out: Option<Vec<u8>>| {
        out.map_or("(tmux failed)".to_owned(), |o| {
            String::from_utf8_lossy(&o).trim_end().replace('\n', "; ")
        })
    };
    let pane = terminal::run(
        lane,
        &[
            "display-message",
            "-p",
            "-t",
            terminal::SESSION,
            "mode=#{pane_in_mode}:#{pane_mode} alternate=#{alternate_on} \
             size=#{window_width}x#{window_height}",
        ],
        None,
    )
    .await;
    let clients = terminal::run(
        lane,
        &[
            "list-clients",
            "-F",
            "#{client_name} readonly=#{client_readonly} control=#{client_control_mode}",
        ],
        None,
    )
    .await;
    format!("pane {}; clients: {}", say(pane), say(clients))
}

/// F66: a view without the right to type (another member, a paired machine) neither types nor takes
/// the pane out of a mode. That is this code's rule, not tmux's (tmux 3.3a runs `copy-mode -q` and
/// `send-keys` sent down a read-only control client, `-C attach -r`), so what is checked is ours:
/// input is refused before tmux and not a byte reaches the CLI; the view's client is sent nothing but
/// its size; and the modes the pane is in on an unchanged screen are the same after the view read and
/// was refused as before (their number: tmux 3.6a may hold a mode of its own beneath ours). The mode
/// is entered after the view is attached and its size taken, and only modes that hold 500 ms with no
/// view at work count: tmux itself may leave a mode on a resize or a redraw, and that is not the
/// view's.
#[tokio::test]
async fn a_view_that_may_not_type_neither_types_nor_leaves_a_mode() {
    const MARK: &str = "HORNHOOF_VIEW_MODE_CHILD";
    const LOG: &str = "HORNHOOF_VIEW_MODE_LOG";
    if std::env::var_os(MARK).is_none() {
        let dir = super::super::staging::Scratch::temporary().unwrap();
        let log = dir.0.join("view-stdin.log");
        let script = LOGGING_TMUX.replace("@LOG@", &log.to_string_lossy());
        let tmux = tmux_script(&dir.0, &script);
        alone_with(
            MARK,
            &[
                (LOG, log.as_os_str()),
                ("HORNHOOF_TMUX_BIN", tmux.as_os_str()),
            ],
        );
        return;
    }
    let log = std::path::PathBuf::from(std::env::var_os(LOG).unwrap());
    let rig = rig_for("view-in-mode", STAND_IN, "claude");
    let app = bridge(&rig);
    let (lane, _) = app
        .lanes
        .ensure(&rig.target, "mira", rig.spec())
        .await
        .unwrap();
    let attach = json!({"agentId":"mira","action":"attach","cols":100,"rows":30});
    let seen = view_by(&app, &rig, attach, mirror::Caller::Other)
        .await
        .unwrap();
    assert_eq!(seen["write"], false, "{seen}");
    let conn = seen["connection"].as_str().unwrap().to_owned();
    let said = || fs::read_to_string(&log).unwrap_or_default();

    // A mode on an unchanged screen, held with no view at work.
    terminal::run(lane.as_ref(), &["copy-mode", "-t", terminal::SESSION], None)
        .await
        .unwrap();
    let modes = in_mode(&lane).await;
    assert_ne!(modes, "0", "copy-mode: {}", pane_state(&lane).await);
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert_eq!(
        in_mode(&lane).await,
        modes,
        "tmux changed the modes by itself: {}",
        pane_state(&lane).await
    );
    let before = keys(&rig).len();

    let read = json!({"agentId":"mira","action":"read","connection":conn,"cursor":0});
    view_by(&app, &rig, read, mirror::Caller::Other)
        .await
        .unwrap();
    for caller in [mirror::Caller::Delegated, mirror::Caller::Other] {
        assert_eq!(
            type_as(&app, &rig, keystroke(&conn, 1, "zz\r"), caller)
                .await
                .unwrap_err(),
            (StatusCode::FORBIDDEN, "input_denied")
        );
    }
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;

    assert_eq!(keys(&rig).len(), before, "a byte reached the CLI");
    let lines = said();
    assert!(!lines.is_empty(), "the view's client was heard");
    for line in lines.lines() {
        if line == terminal::redraw_command().trim_end() {
            continue;
        }
        let size = line.strip_prefix("refresh-client -C ");
        assert!(
            size.and_then(|s| s.split_once('x'))
                .is_some_and(|(c, r)| { c.parse::<u16>().is_ok() && r.parse::<u16>().is_ok() }),
            "the view's client was sent {line:?}, not only its size and the asking for a picture"
        );
    }
    assert_eq!(
        in_mode(&lane).await,
        modes,
        "the modes changed while the view read: {}; the view's client was sent {lines:?}",
        pane_state(&lane).await
    );
    // The view is closed before its line ends, and its client with it.
    let detach = json!({"agentId":"mira","action":"detach","connection":conn});
    view_by(&app, &rig, detach, mirror::Caller::Other)
        .await
        .unwrap();
    let clients = terminal::run(lane.as_ref(), &["list-clients"], None).await;
    assert_eq!(
        clients.as_deref(),
        Some(&b""[..]),
        "a view's client is left"
    );
    app.lanes.revoke_profile(&rig.target.id).await;
}

/// F66: the owner's keys and a message reach the CLI from a pane two modes deep (tmux stacks them;
/// the captain's Mac showed `pane_in_mode=2`), and leave the pane in none. tmux 3.3a here: one
/// `copy-mode -q` ends both (checked: 2 levels, then 0, and 7a 0d reach the program).
#[tokio::test]
async fn the_owners_keys_and_a_message_leave_a_pane_two_modes_deep() {
    let rig = rig_for("typing-two-modes", STAND_IN, "claude");
    let app = bridge(&rig);
    let (lane, _) = app
        .lanes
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
    assert_eq!(a["write"], true);
    let conn = a["connection"].as_str().unwrap().to_owned();
    let two_modes = || async {
        for mode in ["copy-mode", "clock-mode"] {
            terminal::run(lane.as_ref(), &[mode, "-t", terminal::SESSION], None)
                .await
                .unwrap();
        }
        let modes: u32 = in_mode(&lane).await.parse().unwrap();
        assert!(modes >= 2, "{}", pane_state(&lane).await);
    };

    two_modes().await;
    let before = keys(&rig).len();
    let r = type_in(&app, &rig, keystroke(&conn, 1, "y\r"))
        .await
        .unwrap();
    assert_eq!(r["accepted"], 2);
    assert_eq!(typed_since(&rig, before, 2).await, b"y\r");
    assert_eq!(in_mode(&lane).await, "0", "{}", pane_state(&lane).await);

    two_modes().await;
    assert_eq!(
        lane.ask("два режима").await.unwrap(),
        "ответ #1: два режима"
    );
    assert_eq!(in_mode(&lane).await, "0", "{}", pane_state(&lane).await);
    app.lanes.revoke_profile(&rig.target.id).await;
}

// ---- F91: a removed copy closes the task's lane ---------------------------------------------

/// task-copies' `open_copy` for tests whose turns never reach a copy's folder: being asked is the failure.
fn never_lent(
    _: &app_core::access::Principal,
    _: &str,
    _: Value,
) -> Result<Lent, app_platform::operations::OperationError> {
    panic!("a copy's folder was asked for")
}

static COPY_GONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// task-copies for the task `t-gone` of `mira`: ready until the copy is removed, then `removed`.
fn copy_then_removed(
    who: &app_core::access::Principal,
    op: &str,
    input: Value,
) -> Result<Value, app_platform::operations::OperationError> {
    assert_eq!(op, "path_of");
    assert_eq!(app_platform::documents::crew_actor(who), Some("mira"));
    assert_eq!(input["taskId"], "t-gone");
    Ok(if COPY_GONE.load(std::sync::atomic::Ordering::SeqCst) {
        json!({ "outcome": "refused", "reason": "removed" })
    } else {
        json!({ "outcome": "ready", "branch": "task-t-gone" })
    })
}

/// The copy is removed between two turns: the next turn asks first, gets 409 `removed`, and the task's
/// lane is gone with its process and its folder. The copy itself is not the lane's to touch.
#[tokio::test]
async fn a_copy_removed_between_turns_closes_the_task_lane() {
    let rig = Rig::new("task-gone");
    let app: Shared = std::sync::Arc::new(Bridge {
        copies: super::super::task_copy::Copies {
            path_of: copy_then_removed,
            open: never_lent,
            call: copy_then_removed,
        },
        ..Bridge::default()
    });
    let (scene, copy) = lent_copy();
    let work = TaskWork {
        task: "t-gone".into(),
        dir: scene.lend("copy").unwrap(),
        token: "0".repeat(32),
    };
    let (lane, _) = app
        .lanes
        .ensure_in(&rig.target, "mira", rig.spec(), Some(work))
        .await
        .unwrap();
    let folder = lane.dir().path().to_path_buf();
    let pid = lane.pid().await.expect("pane pid");
    assert!(folder.is_dir());
    drop(lane);

    COPY_GONE.store(true, std::sync::atomic::Ordering::SeqCst);
    let next = json!({
        "expectedProfile": rig.target.id,
        "agentId": "mira",
        "taskId": "t-gone",
        "message": "Next step",
    });
    let res = super::super::chat_reply(
        axum::extract::State(app.clone()),
        axum::body::Body::from(next.to_string()),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    let bytes = axum::body::to_bytes(res.into_body(), 64 * 1024)
        .await
        .unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body["reason"], "removed");

    assert!(
        app.lanes
            .get_task(&rig.target.id, "mira", Cli::Claude, "t-gone")
            .await
            .is_none()
    );
    assert!(
        !folder.exists(),
        "the task lane's folder stayed: {folder:?}"
    );
    // The CLI ends with its tmux; the system may take a moment to let the process go.
    let mut waited = 0;
    while still_runs(pid) && waited < 50 {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        waited += 1;
    }
    assert!(!still_runs(pid), "the task lane's CLI still runs");
    assert!(copy.as_path().is_dir(), "the lane touched the copy");
}

/// Whether the process of a lane's pane is still there, asked of the system on Linux and macOS alike:
/// `/proc` on Linux, `ps -p` elsewhere (only its exit code is read, nothing it prints).
fn still_runs(pid: u32) -> bool {
    #[cfg(target_os = "linux")]
    {
        Path::new(&format!("/proc/{pid}")).exists()
    }
    #[cfg(not(target_os = "linux"))]
    {
        std::process::Command::new("ps")
            .args(["-p", &pid.to_string()])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .expect("ps runs")
            .success()
    }
}

// ---- F91 A: the lane enters the lent copy, or does not start --------------------------------

/// The copy is lent, then swapped for a link before its lane starts: the CLI never starts anywhere. The
/// entry (`Lent::enter`) finds another folder at the copy's path and stops before its program (124,
/// `unsafe_path`); nothing runs in, or is written to, the folder the link points to, and no lane is kept.
#[tokio::test]
async fn a_copy_swapped_for_a_link_before_the_cli_starts_never_runs_outside() {
    let rig = Rig::new("task-swap");
    let lanes = Lanes::default();
    let (scene, copy) = lent_copy();
    let lent = scene.lend("copy").unwrap();
    scene.sub_create("outside", 0o700).unwrap();
    let outside = scene.path().join("outside");
    fs::rename(&copy, scene.path().join("moved")).unwrap();
    std::os::unix::fs::symlink(&outside, &copy).unwrap();

    // The entry itself, run on its own from the swapped path: it stops before the program starts.
    let marker = outside.join("ran");
    let line = lent
        .enter(Path::new("/usr/bin/touch"), &[marker.as_os_str()])
        .unwrap();
    let out = std::process::Command::new(&line[0])
        .args(&line[1..])
        .current_dir(&copy)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(124));
    assert!(String::from_utf8_lossy(&out.stderr).contains("unsafe_path"));
    assert!(!marker.exists(), "the program ran outside");

    let work = TaskWork {
        task: "t-swap".into(),
        dir: lent,
        token: "0".repeat(32),
    };
    let refused = lanes
        .ensure_in(&rig.target, "mira", rig.spec(), Some(work))
        .await
        .err();
    assert_eq!(refused.as_deref(), Some(COPY_MOVED));
    assert!(
        !rig.target.home.join("standin.json").exists(),
        "the CLI started"
    );
    assert_eq!(
        fs::read_dir(&outside).unwrap().count(),
        0,
        "something was written outside"
    );
    assert!(
        lanes
            .get_task(&rig.target.id, "mira", Cli::Claude, "t-swap")
            .await
            .is_none()
    );
    lanes.revoke_profile(&rig.target.id).await;
}

/// The copy is lent, then another real folder takes its place before its lane starts (renamed away, a new
/// folder made at the same path: no link anywhere). The path is right, the folder is not: the entry
/// compares device and inode with the lent one and stops (124); the CLI never starts and nothing is
/// written in the folder that stands there now.
#[tokio::test]
async fn a_copy_swapped_for_another_folder_before_the_cli_starts_never_runs_there() {
    let rig = Rig::new("task-swap-dir");
    let lanes = Lanes::default();
    let (scene, copy) = lent_copy();
    let lent = scene.lend("copy").unwrap();
    fs::rename(&copy, scene.path().join("moved")).unwrap();
    scene.sub_create("copy", 0o700).unwrap();

    let marker = copy.join("ran");
    let line = lent
        .enter(Path::new("/usr/bin/touch"), &[marker.as_os_str()])
        .unwrap();
    let out = std::process::Command::new(&line[0])
        .args(&line[1..])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(124));
    assert!(String::from_utf8_lossy(&out.stderr).contains("unsafe_path"));
    assert!(!marker.exists(), "the program ran in the other folder");

    let work = TaskWork {
        task: "t-swap-dir".into(),
        dir: lent,
        token: "0".repeat(32),
    };
    let refused = lanes
        .ensure_in(&rig.target, "mira", rig.spec(), Some(work))
        .await
        .err();
    assert_eq!(refused.as_deref(), Some(COPY_MOVED));
    assert!(
        !rig.target.home.join("standin.json").exists(),
        "the CLI started"
    );
    assert_eq!(
        fs::read_dir(&copy).unwrap().count(),
        0,
        "something was written in the other folder"
    );
    assert!(
        lanes
            .get_task(&rig.target.id, "mira", Cli::Claude, "t-swap-dir")
            .await
            .is_none()
    );
    lanes.revoke_profile(&rig.target.id).await;
}

/// Rule (b), F66 × F91: a task's lane serves only the very folder it entered. When the next turn lends
/// another folder for the task (the copy moved, made again or swapped at its place), the lane stops, its
/// saved entry line goes with it, and a lane is started anew for the folder lent now.
#[tokio::test]
async fn another_folder_for_the_same_task_stops_the_lane_and_starts_anew() {
    let rig = Rig::new("task-other-copy");
    let lanes = Lanes::default();
    let (scene, copy) = lent_copy();
    let first = TaskWork {
        task: "t-other".into(),
        dir: scene.lend("copy").unwrap(),
        token: "0".repeat(32),
    };
    let (old, started) = lanes
        .ensure_in(&rig.target, "mira", rig.spec(), Some(first))
        .await
        .unwrap();
    assert!(started);
    let old_line = old.entered.clone().expect("entered");

    fs::rename(&copy, scene.path().join("before")).unwrap();
    scene.sub_create("copy", 0o700).unwrap();
    let again = scene.lend("copy").unwrap();
    let now = again.identity();
    let next = TaskWork {
        task: "t-other".into(),
        dir: again,
        token: "0".repeat(32),
    };
    let (new, started) = lanes
        .ensure_in(&rig.target, "mira", rig.spec(), Some(next))
        .await
        .unwrap();
    assert!(started, "the lane of the other folder was used again");
    assert!(!std::sync::Arc::ptr_eq(&old, &new));
    assert!(
        !old.alive().await,
        "the lane of the other folder still runs"
    );
    assert_eq!(new.copy.as_ref().map(|c| c.identity()), Some(now));
    assert_ne!(new.entered.clone().expect("entered"), old_line);
    lanes.revoke_profile(&rig.target.id).await;
}

/// The line of a finished task ends at once, so that it keeps neither memory nor the task's copy (a live
/// lane holds the turn's mark). A task still open keeps its line, and so does a command still running.
#[tokio::test]
async fn the_line_of_a_finished_task_ends_at_once() {
    let rig = Rig::new("task-done");
    let lanes = Lanes::default();
    let (scene, _copy) = lent_copy();
    let work = |task: &str| TaskWork {
        task: task.into(),
        dir: scene.lend("copy").unwrap(),
        token: "0".repeat(32),
    };
    let start =
        |task: &'static str| lanes.ensure_in(&rig.target, "mira", rig.spec(), Some(work(task)));
    let (done, _) = start("t-done").await.unwrap();
    let (open, _) = start("t-open").await.unwrap();
    let (running, _) = start("t-running").await.unwrap();
    let (plain, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    // The request gave up while the CLI is still at its command.
    left_behind(&rig, running.ask("SLOW первое")).await;
    let finished = ["t-done", "t-running"].map(String::from).into();
    lanes.end_finished(&finished).await;
    assert!(!done.alive().await, "the finished task's line still runs");
    assert!(open.alive().await && plain.alive().await);
    assert!(running.alive().await, "a running command was cut");
    lanes.revoke_profile(&rig.target.id).await;
}

/// A crew in which `agent` is on the enabled subscription `sub-t` of `profile`, on this machine.
fn crew_of(profile: &str, agent: &str) -> Value {
    serde_json::json!({
        "subscriptions": [{ "id": "sub-t", "profileId": profile, "machineId": "local", "enabled": true }],
        "members": [{ "id": agent, "kind": "agent", "subscriptionId": "sub-t" }],
    })
}

#[tokio::test]
async fn a_running_agent_stops_when_moved_to_another_machine() {
    let rig = Rig::new("turn-lost");
    let lanes = Lanes::default();
    let (first, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    let mut crew = crew_of(&rig.target.id, "mira");
    lanes.stop_unassigned(&crew).await;
    assert!(first.alive().await);
    crew["members"][0]["machineId"] = serde_json::json!("other");
    lanes.stop_unassigned(&crew).await;
    assert!(!first.alive().await);
}

#[tokio::test]
async fn a_line_is_not_cut_for_a_subscription_that_is_off() {
    let rig = Rig::new("kept-off");
    let lanes = Lanes::default();
    let mut crew = crew_of(&rig.target.id, "mira");
    crew["subscriptions"][0]["enabled"] = serde_json::json!(false);
    let (line, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    lanes.stop_unassigned(&crew).await;
    assert!(line.alive().await);
    crew["members"] = serde_json::json!([]);
    lanes.stop_unassigned(&crew).await;
    assert!(!line.alive().await);
}

/// What task-copies was asked by lanes ending their turn: (member, task).
static TURNS_ENDED: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

fn end_noted(
    who: &app_core::access::Principal,
    op: &str,
    input: Value,
) -> Result<Value, app_platform::operations::OperationError> {
    assert_eq!(op, "end_turn");
    assert!(!who.owner);
    let member = app_platform::documents::crew_actor(who)
        .unwrap_or_default()
        .to_owned();
    let task = input["taskId"].as_str().unwrap_or_default().to_owned();
    TURNS_ENDED.lock().unwrap().push((member, task));
    Ok(json!({ "outcome": "ended" }))
}

fn no_path_of(
    _: &app_core::access::Principal,
    _: &str,
    _: Value,
) -> Result<Value, app_platform::operations::OperationError> {
    panic!("a lane asked path_of")
}

/// Liza B: a task's lane that stops (here: its task is closed) ends its turn in task-copies, so the copy's
/// turn mark goes with it; a lane without a task asks nothing.
#[tokio::test]
async fn a_task_lane_ends_its_turn_in_task_copies_when_it_stops() {
    let rig = Rig::new("task-end-turn");
    let lanes = Lanes::over_copies(super::super::task_copy::Copies {
        path_of: no_path_of,
        open: never_lent,
        call: end_noted,
    });
    let (scene, _) = lent_copy();
    let work = TaskWork {
        task: "t-ends".into(),
        dir: scene.lend("copy").unwrap(),
        token: "0".repeat(32),
    };
    let (lane, _) = lanes
        .ensure_in(&rig.target, "mira", rig.spec(), Some(work))
        .await
        .unwrap();
    drop(lane);
    let (plain, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    lanes.close_task("mira", "t-ends").await;
    plain.stop().await;
    let ended: Vec<_> = TURNS_ENDED
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, task)| task == "t-ends")
        .cloned()
        .collect();
    assert_eq!(ended, [("mira".to_owned(), "t-ends".to_owned())]);
}

/// A line that was stopped and is still held somewhere goes later: it must not take the server of the new
/// line of the same work with it (both have one socket).
#[tokio::test]
async fn a_stopped_lane_let_go_later_leaves_the_new_one_alive() {
    let rig = Rig::new("late-drop");
    let lanes = Lanes::default();
    let (scene, _copy) = lent_copy();
    let work = || TaskWork {
        task: "t-late".into(),
        dir: scene.lend("copy").unwrap(),
        token: "0".repeat(32),
    };
    let (old, _) = lanes
        .ensure_in(&rig.target, "mira", rig.spec(), Some(work()))
        .await
        .unwrap();
    lanes.close_task("mira", "t-late").await;
    let (new, fresh) = lanes
        .ensure_in(&rig.target, "mira", rig.spec(), Some(work()))
        .await
        .unwrap();
    assert!(fresh);
    drop(old);
    assert!(new.alive().await);
    assert!(new.ask("Ещё раз").await.is_ok());
    lanes.revoke_profile(&rig.target.id).await;
}

/// The same of a line whose CLI ended by itself while its terminal was open, whoever found it ended: the next
/// letter, or a look at the terminal.
#[tokio::test]
async fn a_line_that_ended_by_itself_let_go_later_leaves_the_new_one_alive() {
    let rig = Rig::new("late-dead");
    let lanes = Lanes::default();
    for looked_at in [false, true] {
        let (old, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
        terminal::kill_server(old.as_ref()).await;
        if looked_at {
            let seen = lanes.status(&rig.target.id, "mira", Cli::Claude, false);
            assert!(matches!(seen.await, Status::Ended(End::Stopped)));
        }
        let (new, fresh) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
        assert!(fresh);
        drop(old);
        assert!(new.alive().await, "looked at: {looked_at}");
        lanes.revoke_profile(&rig.target.id).await;
    }
}

/// Antigravity 1.5.28 on its first run in a folder: "Do you trust the contents of this project?" (the binary's
/// own words; the captain's screen on 8598ea60 stood on them). The stand-in records the arguments it was
/// started with, waits there for an Enter, records who pressed it, then answers like `STAND_IN_AGY`.
const STAND_IN_AGY_TRUST: &str = r#"#!/usr/bin/python3
import os, sys, json, time, tty
home = os.environ["HOME"]
def put(s): os.write(1, s.encode())
json.dump(sys.argv[1:], open(home + "/standin.argv", "w"))
tty.setraw(0)
put("\x1b[?1049h\x1b[?2004h\x1b[H\x1b[2J")
if not os.path.exists(home + "/trusted"):
    put("Do you trust the contents of this project?\r\n ❯ Yes, I trust this folder\r\n   No, exit\r\n")
    seen = b""
    while b"\r" not in seen:
        seen += os.read(0, 65536)
    # Whoever pressed Enter here trusted the folder: recorded so the test sees it was the owner.
    open(home + "/trusted", "w").write(seen.decode(errors="replace"))
    put("\x1b[H\x1b[2J")
put("\x1b[34mAntigravity (stand-in)\x1b[0m\r\n")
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

/// What the stand-in Antigravity was started with.
fn started_with(rig: &Rig) -> Vec<String> {
    let text = fs::read_to_string(rig.target.home.join("standin.argv")).unwrap();
    serde_json::from_str(&text).unwrap()
}

/// Antigravity is trusted for the folder it works in, its own or a task's copy: the setting of that session
/// names exactly that folder (its real path) and is never saved by the CLI.
#[tokio::test]
async fn antigravity_is_trusted_in_its_own_folder_and_in_a_task_copy() {
    let rig = rig_for("agy-own-trust", STAND_IN_AGY_TRUST, "antigravity");
    let lanes = Lanes::default();
    let agy = || {
        let mut spec = rig.spec();
        spec.cli = Cli::Antigravity;
        spec
    };
    let (lane, _) = lanes.ensure(&rig.target, "mira", agy()).await.unwrap();
    let argv = started_with(&rig);
    assert_eq!(
        argv.iter().filter(|a| *a == "--settings").count(),
        1,
        "{argv:?}"
    );
    let at = argv.iter().position(|a| a == "--settings").unwrap();
    let settings: Value = serde_json::from_str(&argv[at + 1]).unwrap();
    let own = fs::canonicalize(lane.dir().join("work").unwrap()).unwrap();
    assert_eq!(
        settings,
        json!({"trustedWorkspaces": [own.to_string_lossy()], "showFeedbackSurvey": false}),
        "{argv:?}"
    );
    // Full mode, as every line.
    assert!(
        argv.iter().any(|a| a == "--dangerously-skip-permissions"),
        "{argv:?}"
    );
    assert!(argv.iter().all(|a| !a.contains("login")), "{argv:?}");

    // A lane in a task's copy names the copy.
    fs::remove_file(rig.target.home.join("standin.argv")).unwrap();
    let (scene, copy) = lent_copy();
    let task = TaskWork {
        task: "t1".into(),
        dir: scene.lend("copy").unwrap(),
        token: "0".repeat(32),
    };
    let (in_copy, _) = lanes
        .ensure_in(&rig.target, "mira", agy(), Some(task))
        .await
        .unwrap();
    let argv = started_with(&rig);
    let at = argv.iter().position(|a| a == "--settings").unwrap();
    let settings: Value = serde_json::from_str(&argv[at + 1]).unwrap();
    let real = fs::canonicalize(&copy).unwrap();
    assert_eq!(
        settings["trustedWorkspaces"],
        json!([real.to_string_lossy()]),
        "{argv:?}"
    );
    assert_ne!(in_copy.pid().await, lane.pid().await);
    lanes.revoke_profile(&rig.target.id).await;
}

/// The trust dialog of Antigravity (a folder that is not one the lane trusts itself) is the owner's question:
/// the lane stays up and waiting, nothing is pasted or pressed, the mirror says `owner-action`/`trust`, chat
/// answers 409 `owner_action_required`/`trust` (never "online" and then "no answer"), and after the owner's
/// Enter in the real terminal the same lane works.
#[tokio::test]
async fn antigravity_trust_dialog_waits_for_the_owner_and_nothing_is_pasted_into_it() {
    use super::super::{chat_answer, consent, console};
    let rig = rig_for("agy-trust-dialog", STAND_IN_AGY_TRUST, "antigravity");
    let app = bridge(&rig);
    let mut spec = rig.spec();
    spec.cli = Cli::Antigravity;
    let (lane, fresh) = app.lanes.ensure(&rig.target, "mira", spec).await.unwrap();
    assert!(fresh);
    assert_eq!(
        lane.ask("привет").await.err(),
        Some(consent::refusal("trust"))
    );
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(rig.count(), 0, "work went into the trust dialog");
    assert!(
        !rig.target.home.join("trusted").exists(),
        "the server answered the owner's dialog"
    );
    let attach = json!({"agentId":"mira","action":"attach","cols":100,"rows":30,"takeover":true});
    let a = view(&app, &rig, attach.clone()).await.unwrap();
    assert_eq!(a["state"], "owner-action", "{a}");
    assert_eq!(
        a["ownerAction"],
        json!({"kind":"trust","provider":"antigravity"})
    );
    let hub = console::Hub::default();
    let turn = hub.reserve(&rig.target.id, "agy-trust", None).unwrap();
    let reply = chat_answer(
        Err(consent::refusal("trust")),
        &turn,
        "agy-trust",
        false,
        None,
    );
    assert_eq!(reply.status(), StatusCode::CONFLICT);
    let body = axum::body::to_bytes(reply.into_body(), 1024).await.unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap(),
        json!({"error":"owner_action_required","kind":"trust"})
    );
    // The owner answers in the terminal: the same lane is live and does the work.
    owner_presses_enter(&lane).await;
    assert_eq!(rig.file_text("trusted").as_deref(), Some("\r"));
    let mut live = Value::Null;
    for _ in 0..20 {
        live = view(&app, &rig, attach.clone()).await.unwrap();
        if live["state"] == "live" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    }
    assert_eq!(live["state"], "live", "{live}");
    assert_eq!(lane.ask("привет").await.unwrap(), "agy #1");
    app.lanes.revoke_profile(&rig.target.id).await;
}

/// F45, Kimi 2.10.0 (checked live in a clean HOME): without `KIMI_CODE_TRUST_WORKSPACE` its first screen is
/// "Trust this project?" on the folder it runs in; with it (1, true, yes, on: main.mjs:26912
/// `trustWorkspaceEnvTrusted`, read by `isTrusted()` at :27048) there is no dialog and no trust is written to the
/// profile. The lane sets it for its own work folder and for a task's copy alike.
#[tokio::test]
async fn kimi_is_trusted_in_its_own_folder_and_in_a_task_copy() {
    use std::collections::{BTreeMap, BTreeSet};
    const TRUST: &str = "KIMI_CODE_TRUST_WORKSPACE";
    let rig = rig_for("kimi-own-trust", STAND_IN_KIMI, "kimi");
    let lanes = Lanes::default();
    let kimi = || {
        let mut spec = rig.spec();
        spec.cli = Cli::Kimi;
        spec.effort = None;
        spec
    };
    let env_of = |rig: &Rig| -> BTreeMap<String, String> {
        serde_json::from_str(&rig.file_text("standin.env").unwrap()).unwrap()
    };
    let (own, _) = lanes.ensure(&rig.target, "mira", kimi()).await.unwrap();
    let own_env = env_of(&rig);
    assert_eq!(
        own_env.get(TRUST).map(String::as_str),
        Some("1"),
        "{own_env:?}"
    );
    // The folder is trusted, so the lane works at once, with no answer of the owner.
    assert_eq!(own.ask("Привет").await.unwrap(), "кими #1: Привет");

    // A lane in a task's copy: the same variable, and no question.
    fs::remove_file(rig.target.home.join("standin.env")).unwrap();
    let (scene, _copy) = lent_copy();
    let task = TaskWork {
        task: "t1".into(),
        dir: scene.lend("copy").unwrap(),
        token: "0".repeat(32),
    };
    let (in_copy, _) = lanes
        .ensure_in(&rig.target, "mira", kimi(), Some(task))
        .await
        .unwrap();
    let copy_env = env_of(&rig);
    assert_eq!(
        copy_env.get(TRUST).map(String::as_str),
        Some("1"),
        "{copy_env:?}"
    );
    assert!(in_copy.ask("в копии").await.is_ok());
    lanes.revoke_profile(&rig.target.id).await;
    // Only the copy goes through a shell. It can report its nesting level and its own directory.
    let own_names: BTreeSet<&String> = own_env.keys().collect();
    let mut copy_names: BTreeSet<&String> = copy_env.keys().collect();
    if let Some(level) = copy_env.get("SHLVL") {
        assert!(level.parse::<u16>().is_ok(), "invalid shell level");
        copy_names.remove(&"SHLVL".to_owned());
    }
    if let Some(before) = copy_env.get("OLDPWD") {
        assert_eq!(Some(before), copy_env.get("PWD"), "{copy_env:?}");
        copy_names.remove(&"OLDPWD".to_owned());
    }
    assert_eq!(own_names, copy_names);
}

/// Claude Code 2.1.341 that is not signed in (live, clean HOME, the config the lane writes, `--permission-mode
/// plan`): no dialog, the input line `❯` and the status line `Not logged in · run /login`. The stand-in is the
/// ordinary one with that screen first; it waits for one Enter, which it records as the owner's sign-in.
fn stand_in_claude_not_logged_in() -> String {
    const WHERE: &str = "if not trusted:\n";
    assert!(STAND_IN.contains(WHERE));
    STAND_IN.replace(
        WHERE,
        r#"if not os.path.exists(home + "/logged-in"):
    put("\x1b[36mClaude Code (stand-in)\x1b[0m\r\n\x1b[?25h ❯ \r\n  Not logged in · run /login\r\n")
    seen = b""
    while b"\r" not in seen:
        seen += os.read(0, 65536)
    # Whoever pressed Enter here signed in: recorded so the test sees it was the owner.
    open(home + "/logged-in", "w").write(seen.decode(errors="replace"))
    put("\x1b[H\x1b[2J")
if not trusted:
"#,
    )
}

/// The screen of a Claude that is not signed in is the owner's login, not a lane that is "online" and then
/// "no answer": the lane stays up and waiting, nothing is pasted or pressed, the mirror says
/// `owner-action`/`login`, chat answers 409 `owner_action_required`/`login`, and after the owner's sign-in the
/// same lane works.
#[tokio::test]
async fn claude_that_is_not_logged_in_waits_for_the_owner_and_nothing_is_pasted_into_it() {
    use super::super::{chat_answer, consent, console};
    let script = stand_in_claude_not_logged_in();
    assert_ne!(script, STAND_IN);
    let rig = rig_for("claude-not-logged-in", &script, "claude");
    let app = bridge(&rig);
    let (lane, fresh) = app
        .lanes
        .ensure(&rig.target, "mira", rig.spec())
        .await
        .unwrap();
    assert!(fresh);
    assert_eq!(
        lane.ask("привет").await.err(),
        Some(consent::refusal("login"))
    );
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(rig.count(), 0, "work went into the signed-out screen");
    assert!(
        !rig.target.home.join("logged-in").exists(),
        "the server answered the owner's sign-in"
    );
    let attach = json!({"agentId":"mira","action":"attach","cols":100,"rows":30,"takeover":true});
    let a = view(&app, &rig, attach.clone()).await.unwrap();
    assert_eq!(a["state"], "owner-action", "{a}");
    assert_eq!(
        a["ownerAction"],
        json!({"kind":"login","provider":"claude"})
    );
    let hub = console::Hub::default();
    let turn = hub.reserve(&rig.target.id, "claude-login", None).unwrap();
    let reply = chat_answer(
        Err(consent::refusal("login")),
        &turn,
        "claude-login",
        false,
        None,
    );
    assert_eq!(reply.status(), StatusCode::CONFLICT);
    let body = axum::body::to_bytes(reply.into_body(), 1024).await.unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap(),
        json!({"error":"owner_action_required","kind":"login"})
    );
    // The owner signs in in the terminal: the same lane is live and does the work.
    owner_presses_enter(&lane).await;
    assert_eq!(rig.file_text("logged-in").as_deref(), Some("\r"));
    let mut live = Value::Null;
    for _ in 0..20 {
        live = view(&app, &rig, attach.clone()).await.unwrap();
        if live["state"] == "live" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    }
    assert_eq!(live["state"], "live", "{live}");
    assert_eq!(lane.ask("привет").await.unwrap(), "ответ #1: привет");
    app.lanes.revoke_profile(&rig.target.id).await;
}

#[tokio::test]
async fn antigravity_reopens_only_this_agents_chat_once_without_pasting_a_message() {
    let script = STAND_IN_AGY.replace(
        "home = os.environ[\"HOME\"]",
        "home = os.environ[\"HOME\"]\njson.dump(sys.argv[1:], open(home + '/argv', 'w'))",
    );
    let rig = rig_for("agy-resume", &script, "antigravity");
    fs::create_dir_all(&rig.target.home).unwrap();
    fs::write(rig.target.home.join("signed-in"), "1").unwrap();
    let spec = || Spec {
        cli: Cli::Antigravity,
        ..rig.spec()
    };
    let args = || serde_json::from_str::<Vec<String>>(&rig.file_text("argv").unwrap()).unwrap();

    let old = bridge(&rig);
    let (first, fresh) = old.lanes.ensure(&rig.target, "mira", spec()).await.unwrap();
    assert!(fresh && !args().contains(&"--conversation".to_owned()));
    assert_eq!(first.ask("First").await.unwrap(), "agy #1");
    old.lanes.revoke_profile(&rig.target.id).await;
    assert_eq!(
        rig.file_text(".hornhoof-antigravity-mira.conversation")
            .as_deref(),
        Some("c1")
    );

    // A newer journal in this same profile belongs to someone else.
    let other = rig
        .target
        .home
        .join(antigravity_journal::BRAIN)
        .join("c2")
        .join(antigravity_journal::FULL);
    fs::create_dir_all(other.parent().unwrap()).unwrap();
    fs::write(other, "{}\n").unwrap();
    let app = bridge(&rig);
    let (native, fresh) = app.lanes.ensure(&rig.target, "mira", spec()).await.unwrap();
    assert!(!fresh && args().windows(2).any(|w| w == ["--conversation", "c1"]));
    assert_eq!(rig.count(), 1);
    let attach = json!({"agentId":"mira","action":"attach","cols":100,"rows":30});
    assert_eq!(view(&app, &rig, attach).await.unwrap()["state"], "live");
    let (chat, fresh) = app
        .lanes
        .ensure_in(&rig.target, "mira", spec(), None)
        .await
        .unwrap();
    assert!(!fresh && Arc::ptr_eq(&native, &chat));
    assert_eq!(native.pid().await, chat.pid().await);
    assert_eq!(chat.ask("Next").await.unwrap(), "agy #1");
    let (_, fresh) = app.lanes.ensure(&rig.target, "lara", spec()).await.unwrap();
    assert!(fresh && !args().contains(&"--conversation".to_owned()));
    app.lanes.revoke_profile(&rig.target.id).await;
}

/// A sign-in with a year-long token is a file of the profile: every line of Claude starts with it.
#[tokio::test]
async fn a_claude_line_starts_with_the_year_long_token_of_its_profile() {
    let script = STAND_IN.replace(
        "args = sys.argv[1:]\n",
        "args = sys.argv[1:]\njson.dump(dict(os.environ), open(os.environ['CLAUDE_CONFIG_DIR'] + '/standin.env', 'w'))\n",
    );
    let rig = rig_for("own-token", &script, "claude");
    fs::create_dir_all(&rig.target.home).unwrap();
    let token = rig.target.home.join("claude-oauth-token");
    fs::write(&token, "sk-ant-oat01-fixture").unwrap();
    fs::set_permissions(&token, fs::Permissions::from_mode(0o600)).unwrap();
    let lanes = Lanes::default();
    lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    let env: Value = serde_json::from_str(&rig.file_text("standin.env").unwrap()).unwrap();
    assert_eq!(env["CLAUDE_CODE_OAUTH_TOKEN"], "sk-ant-oat01-fixture");
    lanes.revoke_profile(&rig.target.id).await;
}

/// The agent's memory was reset: the conversation from before is neither kept by the line that was
/// already running nor taken up by the next one.
#[tokio::test]
async fn antigravity_takes_up_no_conversation_from_before_a_memory_reset() {
    let script = STAND_IN_AGY.replace(
        "home = os.environ[\"HOME\"]",
        "home = os.environ[\"HOME\"]\njson.dump(sys.argv[1:], open(home + '/argv', 'w'))",
    );
    let rig = rig_for("agy-reset", &script, "antigravity");
    fs::create_dir_all(&rig.target.home).unwrap();
    fs::write(rig.target.home.join("signed-in"), "1").unwrap();
    let spec = || Spec {
        cli: Cli::Antigravity,
        ..rig.spec()
    };
    let lanes = Lanes::default();
    let (running, _) = lanes.ensure(&rig.target, "kira", spec()).await.unwrap();
    assert_eq!(running.ask("First").await.unwrap(), "agy #1");
    tokio::time::sleep(Duration::from_millis(5)).await;
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_millis() as u64;
    app_core::exclusion::publish_resets([("kira".to_owned(), now)].into());
    running.ask("Still the line from before").await.unwrap();
    lanes.revoke_profile(&rig.target.id).await;
    let (_, fresh) = lanes.ensure(&rig.target, "kira", spec()).await.unwrap();
    let args = rig.file_text("argv").unwrap();
    assert!(fresh && !args.contains("--conversation"), "{args}");
    lanes.revoke_profile(&rig.target.id).await;
}

/// F64: on a joined computer the ship's agent comes as `peer_…`, which has no seat in that computer's crew.
/// Its line works in full like any other, and stays.
#[tokio::test]
async fn a_line_of_an_agent_lent_by_the_ship_works_in_full() {
    let alias = format!("peer_{}", "a".repeat(64));
    for (cli, script, kind) in [
        (Cli::Claude, STAND_IN, "claude"),
        (Cli::Kimi, STAND_IN_KIMI, "kimi"),
        (Cli::Antigravity, STAND_IN_AGY, "antigravity"),
    ] {
        let rig = rig_for(&format!("lent-{kind}"), script, kind);
        let lanes = Lanes::default();
        let spec = || Spec {
            cli,
            effort: None,
            ..rig.spec()
        };
        let (lane, _) = lanes.ensure(&rig.target, &alias, spec()).await.unwrap();
        let (_, line) = lane.command();
        let full = super::super::lane::contained_args(cli);
        assert!(
            line.windows(full.len())
                .any(|w| w.iter().zip(full).all(|(a, b)| a == b)
                    || (cli == Cli::Claude && w[..full.len() - 1] == full[..full.len() - 1])),
            "{kind}: {line:?}"
        );
        assert!(
            !line.iter().any(|a| a == "plan" || a == "--plan"),
            "{kind}: {line:?}"
        );
        // The crew of this computer is told of again, and the next turn comes: the same line.
        lanes
            .stop_unassigned(&crew_of(&rig.target.id, "mira"))
            .await;
        assert!(lane.alive().await, "{kind}: stopped");
        let (again, fresh) = lanes.ensure(&rig.target, &alias, spec()).await.unwrap();
        assert!(!fresh && Arc::ptr_eq(&lane, &again), "{kind}: started anew");
        // Nor does an agent of this computer that no crew row assigns here lose its line between calls.
        let (own, _) = lanes.ensure(&rig.target, "lara", spec()).await.unwrap();
        let (again, fresh) = lanes.ensure(&rig.target, "lara", spec()).await.unwrap();
        assert!(!fresh && Arc::ptr_eq(&own, &again), "{kind}: unassigned");
        lanes.revoke_profile(&rig.target.id).await;
    }
}

/// The captain chose another model in the member's card: the next turn gets a line that runs with it.
#[tokio::test]
async fn a_turn_that_names_another_model_or_effort_ends_the_idle_line_and_no_other() {
    let rig = Rig::new("renamed");
    let lanes = Lanes::default();
    let work = (rig.target.id.clone(), "mira".to_owned(), Cli::Claude, None);
    let line = || async { lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap() };
    let (first, _) = line().await;
    // The same settings, or none named (a terminal opened): the same line.
    lanes
        .end_other(&work, Some(Some("sonnet")), Some(Some("high")))
        .await;
    lanes.end_other(&work, None, None).await;
    assert!(Arc::ptr_eq(&first, &line().await.0));
    // At a turn: untouched.
    first.busy.store(true, Ordering::SeqCst);
    lanes.end_other(&work, Some(Some("opus")), None).await;
    assert!(Arc::ptr_eq(&first, &line().await.0));
    first.busy.store(false, Ordering::SeqCst);
    lanes.end_other(&work, Some(Some("opus")), None).await;
    let (second, fresh) = line().await;
    assert!(fresh && !Arc::ptr_eq(&first, &second));
    lanes.end_other(&work, None, Some(None)).await;
    assert!(line().await.1, "the CLI's own effort is a change too");
    lanes.revoke_profile(&rig.target.id).await;
}

/// The captain names a repository in the middle of the talk: the next turn gets a line that is told its
/// address, and a turn that is running is left to its end.
#[tokio::test]
async fn a_line_told_an_address_that_moved_is_started_anew() {
    use super::super::vault_line::ADDRESSES;
    let rig = Rig::new("moved-address");
    let lanes = Lanes::default();
    let agent = "moved-address";
    let name = |url: &str| {
        ADDRESSES
            .lock()
            .unwrap()
            .insert(agent.to_owned(), url.to_owned())
    };
    let line = || async { lanes.ensure(&rig.target, agent, rig.spec()).await.unwrap() };
    let told = |lane: &NativeLane| {
        let env = lane.vault.iter().flat_map(|line| line.env());
        env.filter(|(key, _)| key == "HORNHOOF_REPOSITORY")
            .map(|(_, url)| url)
            .collect::<Vec<_>>()
    };
    name("/own.git");
    let (first, _) = line().await;
    assert_eq!(told(&first), ["/own.git"]);
    assert!(Arc::ptr_eq(&first, &line().await.0));
    name("https://example.com/ship.git");
    first.busy.store(true, Ordering::SeqCst);
    assert!(Arc::ptr_eq(&first, &line().await.0));
    first.busy.store(false, Ordering::SeqCst);
    let (second, fresh) = line().await;
    assert!(fresh && !Arc::ptr_eq(&first, &second));
    assert_eq!(told(&second), ["https://example.com/ship.git"]);
    lanes.revoke_profile(&rig.target.id).await;
}

/// The trust of a task's copy is written, and the skip-permissions warning is answered too.
#[tokio::test]
async fn a_lane_asks_the_owner_nothing() {
    let rig = Rig::new("boxed");
    let lanes = Lanes::default();
    let (scene, copy) = lent_copy();
    let work = TaskWork {
        task: "t-boxed".into(),
        dir: scene.lend("copy").unwrap(),
        token: "0".repeat(32),
    };
    let (lane, _) = lanes
        .ensure_in(&rig.target, "mira", rig.spec(), Some(work))
        .await
        .unwrap();
    let (_, line) = lane.command();
    // No tool that waits for a person at the screen.
    let held = [
        "--disallowedTools",
        "AskUserQuestion,EnterPlanMode,ExitPlanMode",
    ];
    assert!(line.windows(2).any(|w| w == held), "{line:?}");
    // With it goes the status line that tells the lane's limits.
    let skips = line
        .iter()
        .filter_map(|a| serde_json::from_str::<Value>(a).ok())
        .any(|v| v["skipDangerousModePermissionPrompt"] == true && v["statusLine"].is_object());
    assert!(skips, "{line:?}");
    let unsigned = line
        .iter()
        .filter_map(|a| serde_json::from_str::<Value>(a).ok())
        .any(|v| v["attribution"] == json!({ "commit": "", "pr": "" }));
    assert!(unsigned, "{line:?}");
    let doc: Value =
        serde_json::from_slice(&fs::read(rig.target.home.join(".claude.json")).unwrap()).unwrap();
    let real = fs::canonicalize(&copy).unwrap();
    let trusted = &doc["projects"][real.to_str().unwrap()]["hasTrustDialogAccepted"];
    assert_eq!(trusted, true, "{doc}");
    lanes.revoke_profile(&rig.target.id).await;
}

/// F45: a new sign-in does not cut a turn in the middle: its lane serves it and no further one.
#[tokio::test]
async fn a_busy_lane_finishes_its_turn_before_a_new_sign_in_replaces_it() {
    let rig = Rig::new("renew-busy");
    let lanes = Lanes::default();
    let (first, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    first.busy.store(true, Ordering::SeqCst);
    lanes.renew_profile(&rig.target.id).await;
    assert!(first.alive().await, "a turn was cut");
    first.busy.store(false, Ordering::SeqCst);
    let (next, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    assert!(!Arc::ptr_eq(&first, &next) && !first.alive().await);
    // A turn its request left behind is not cut either.
    left_behind(&rig, next.ask("SLOW первое")).await;
    lanes.renew_profile(&rig.target.id).await;
    assert!(next.alive().await, "a turn left behind was cut");
    tokio::time::sleep(Duration::from_secs(3)).await;
    lanes.reap().await;
    assert!(!next.alive().await);
    lanes.revoke_profile(&rig.target.id).await;
}

/// F94: a new version of a client replaces only the lanes of that client still running another file.
#[tokio::test]
async fn a_new_client_version_replaces_the_lanes_that_run_another_file() {
    let rig = Rig::new("renew-client");
    let lanes = Lanes::default();
    let spec = rig.spec();
    let (cli, bin) = (spec.cli, spec.bin.clone());
    let (lane, _) = lanes.ensure(&rig.target, "mira", spec).await.unwrap();
    lanes.renew_client(cli, &bin).await;
    assert!(lane.alive().await, "the same file");
    let newer = Path::new("/newer");
    let running = lanes.line("mira", cli, Some(&bin)).await;
    assert_eq!(running, Some(bin.clone()));
    assert_eq!(lanes.line("other", cli, Some(&bin)).await, None);
    lane.busy.store(true, Ordering::SeqCst);
    assert_eq!(
        lanes.line("mira", cli, Some(newer)).await,
        Some(bin.clone())
    );
    lanes.renew_client(cli, newer).await;
    assert!(lane.alive().await, "a turn was cut");
    lane.busy.store(false, Ordering::SeqCst);
    lanes.reap().await;
    assert!(!lane.alive().await);
    assert_eq!(lanes.line("mira", cli, Some(newer)).await, None);
}

/// A turn left behind that wrote more than one read of the journal takes is still seen to have ended.
#[tokio::test]
async fn a_long_turn_left_behind_does_not_leave_the_line_busy() {
    let rig = Rig::new("long-left");
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    left_behind(&rig, lane.ask("SLOW BIG первое")).await;
    let answer = lane.ask("второе").await.unwrap();
    assert_eq!(answer, "ответ #2: второе");
    lanes.revoke_profile(&rig.target.id).await;
}

/// A turn left behind that is never written and draws nothing does not hold the next letters for ever.
#[tokio::test]
async fn a_hung_line_is_ended_and_the_next_letter_gets_a_fresh_one() {
    let rig = Rig::new("hung-line");
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    left_behind(&rig, lane.ask("HANGS первое")).await;
    assert_eq!(lane.ask("второе").await, Err(BUSY.into()));
    let (fresh, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    assert!(!Arc::ptr_eq(&lane, &fresh));
    fresh.ask("третье").await.unwrap();
    lanes.revoke_profile(&rig.target.id).await;
}

/// The account's own settings that cannot be read are not replaced by ours alone.
#[test]
fn an_unread_claude_config_is_left_as_it_is() {
    let dir = super::super::super::resources().temp("claude-cut").unwrap();
    dir.write(".claude.json", b"{cut", 0o600).unwrap();
    assert!(super::prepare_claude_config(&dir, Path::new(""), Path::new("/work")).is_err());
    assert_eq!(dir.read(".claude.json").unwrap(), b"{cut");
}

/// One start that hangs holds its own key only: another agent's line and every look answer at once, what
/// ends the hanging line waits for it, and two callers of one key get one line.
#[tokio::test(flavor = "multi_thread")]
async fn a_start_that_hangs_holds_its_own_line_only() {
    let rig = Rig::new("hang");
    let lanes = Lanes::over_gateways(Arc::new(|_: &Target, _: &str| {
        Box::pin(std::future::pending::<Option<LaneGateway>>())
    }));
    let (scene, _copy) = lent_copy();
    let work = TaskWork {
        task: "t-hang".into(),
        dir: scene.lend("copy").unwrap(),
        token: "0".repeat(32),
    };
    let mut spec = rig.spec();
    spec.cli = Cli::OpenCode;
    let hung = {
        let (lanes, target) = (lanes.clone(), rig.target.clone());
        tokio::spawn(async move {
            let _ = lanes.ensure_in(&target, "mira", spec, Some(work)).await;
        })
    };
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!hung.is_finished(), "the start did not hang");
    let within = |seconds| Duration::from_secs(seconds);
    let status = lanes.status(&rig.target.id, "mira", Cli::OpenCode, false);
    assert!(tokio::time::timeout(within(1), status).await.is_ok());
    let both = async {
        tokio::join!(
            lanes.ensure(&rig.target, "lev", rig.spec()),
            lanes.ensure(&rig.target, "lev", rig.spec())
        )
    };
    let (one, two) = tokio::time::timeout(within(20), both).await.unwrap();
    assert!(Arc::ptr_eq(&one.unwrap().0, &two.unwrap().0));
    let ended = {
        let (lanes, profile) = (lanes.clone(), rig.target.id.clone());
        tokio::spawn(async move { lanes.revoke_agent(&profile, "mira", Cli::OpenCode).await })
    };
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!ended.is_finished(), "a line being started was passed over");
    hung.abort();
    tokio::time::timeout(within(1), ended)
        .await
        .unwrap()
        .unwrap();
    lanes.revoke_profile(&rig.target.id).await;
}

/// The server's own round ends the lines nobody used, and at a stop every line, before it lets go.
#[tokio::test(flavor = "multi_thread")]
async fn the_round_ends_idle_lines_and_a_stop_ends_all() {
    let rig = Rig::new("round");
    let lanes = Lanes::default();
    let (idle, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    let (other, _) = lanes.ensure(&rig.target, "lev", rig.spec()).await.unwrap();
    *idle.last.lock().unwrap() = Instant::now().checked_sub(HOUR).unwrap();
    let state = Arc::new(super::super::Bridge {
        lanes: lanes.clone(),
        ..Default::default()
    });
    let (stop, stopping) = tokio::sync::watch::channel(false);
    let round = tokio::spawn(super::super::keep_lines(Arc::downgrade(&state), stopping));
    let ended = async {
        while idle.alive().await {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(20), ended)
        .await
        .expect("an idle line stayed");
    assert!(other.alive().await);
    stop.send_replace(true);
    tokio::time::timeout(Duration::from_secs(20), stop.closed())
        .await
        .expect("the round did not let go");
    assert!(!other.alive().await);
    round.await.unwrap();
}

/// A turn typed into the terminal has no letter: while its journal is written, the line stays.
#[tokio::test]
async fn a_line_whose_journal_is_written_is_not_idle() {
    let rig = Rig::new("typed");
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    lane.ask("раз").await.unwrap();
    *lane.last.lock().unwrap() = Instant::now().checked_sub(HOUR).unwrap();
    lanes.reap().await;
    assert!(lane.alive().await, "the typed turn was cut");
    let journal = lane.home_dir.join(lane.journal_path().unwrap()).unwrap();
    let file = fs::File::options().write(true).open(journal).unwrap();
    file.set_modified(std::time::SystemTime::now() - HOUR)
        .unwrap();
    lanes.reap().await;
    assert!(!lane.alive().await, "an idle line stayed");
}

/// tmux puts its `default-shell`, which runs nothing, into SHELL; a client runs its commands with SHELL.
#[tokio::test]
async fn a_lanes_client_is_told_a_shell_that_runs_commands() {
    let told = "tty.setraw(0)\nimport os as _e\nopen(_e.environ['CLAUDE_CONFIG_DIR'] + '/shell', 'w').write(_e.environ.get('SHELL', ''))\n";
    assert!(STAND_IN.contains("tty.setraw(0)\n"));
    let rig = rig_for(
        "shell",
        &STAND_IN.replace("tty.setraw(0)\n", told),
        "claude",
    );
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    lane.ask("раз").await.unwrap();
    assert_eq!(rig.file_text("shell").as_deref(), Some("/bin/bash"));
    lanes.revoke_profile(&rig.target.id).await;
}

/// `/tmp` of a ship is small and runs nothing: what a lane's commands put aside is in the lanes' own place,
/// which in a ship is on the private volume.
#[tokio::test]
async fn a_lanes_temporary_folder_takes_a_build_and_runs_what_is_put_there() {
    let rig = rig_for("temp", STAND_IN, "claude");
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    let env = lane.env();
    let temp = &env.iter().find(|(k, _)| k == "TMPDIR").unwrap().1;
    let run = super::run_dir().unwrap();
    assert!(std::path::Path::new(temp).starts_with(run.path()), "{temp}");
    let build = "head -c 20000000 /dev/zero > \"$TMPDIR/big\" && \
        printf '#!/bin/sh\\necho ran' > \"$TMPDIR/tool\" && chmod 700 \"$TMPDIR/tool\" && \"$TMPDIR/tool\"";
    let ran = std::process::Command::new("/bin/sh")
        .args(["-c", build])
        .env_clear()
        .envs(env.iter().map(|(k, v)| (k, v)))
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&ran.stdout), "ran\n");
    lanes.revoke_profile(&rig.target.id).await;
}

/// The constant part of the letters is a start's own: in a file, in the system place; what it did not have
/// goes with the letters, and the start after has what was kept last.
#[tokio::test]
async fn a_line_is_started_with_the_constant_block_and_leaves_only_that_out_of_letters() {
    let rig = Rig::new("standing");
    let lanes = Lanes::default();
    let given = |lane: &NativeLane| {
        let (_, line) = lane.command();
        let at = line
            .iter()
            .position(|a| a == "--append-system-prompt-file")?;
        fs::read_to_string(&line[at + 1]).ok()
    };
    super::stand(
        &rig.target.id,
        "mira",
        Cli::Claude,
        None,
        "rules\n\nold block",
    );
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    assert_eq!(given(&lane).as_deref(), Some("rules\n\nold block"));
    assert!(
        lane.command()
            .1
            .windows(2)
            .any(|a| a == ["--system-prompt-snapshot", "off"])
    );
    assert!(lane.knows("rules") && lane.knows("old block") && !lane.knows("new block"));
    // Changed while the line is up: it stands as it is, the new part goes with the letters.
    super::stand(
        &rig.target.id,
        "mira",
        Cli::Claude,
        None,
        "rules\n\nnew block",
    );
    assert!(!lane.knows("new block"));
    lanes.revoke_profile(&rig.target.id).await;
    // A start that brings no letter (a terminal opened) has what was kept.
    let (again, fresh) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    assert!(fresh);
    assert_eq!(given(&again).as_deref(), Some("rules\n\nnew block"));
    assert!(again.knows("new block") && !again.knows("old block"));
    lanes.revoke_profile(&rig.target.id).await;
}

/// A line's shell looks where the server does, so it finds what the ship's image puts in /usr/local/bin.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_lines_shell_searches_where_the_server_does() {
    let rig = Rig::new("search-path");
    let lanes = Lanes::default();
    let (lane, _) = lanes.ensure(&rig.target, "mira", rig.spec()).await.unwrap();
    let pid = lane.pid().await.expect("pane pid");
    let environ = fs::read(format!("/proc/{pid}/environ")).unwrap();
    let path = format!("PATH={}", std::env::var("PATH").unwrap());
    assert!(environ.split(|b| *b == 0).any(|v| v == path.as_bytes()));
    lanes.revoke_profile(&rig.target.id).await;
}
