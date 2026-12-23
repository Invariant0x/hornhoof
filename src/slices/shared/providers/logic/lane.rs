//! Native TUI lanes (F66). One lane per (profile, employee, kind): the CLI's own interactive
//! TUI runs in a tmux session on the lane's private socket and *the same process* does the
//! work. A work message is pasted into that TUI; the answer and its end are read from the
//! CLI's own session journal, never asked from the model again. Viewing (see
//! `runtime/terminal.rs`) only attaches read-only to the same tmux session.
use super::super::{Dir, Kind, Lent};
use super::{
    failure,
    profiles::Target,
    replay::Trace,
    runtime::{
        LaneGateway, Runtime,
        filters::Redactor,
        terminal::{self, PaneTarget},
    },
    session::{grant_of, private_in},
    task_copy,
};
use app_core::{
    activity::{self, Source, State},
    pause,
};
use serde_json::Value;
use std::{
    collections::HashMap,
    future::Future,
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// How long a status line read from Antigravity's screen stands for the current one.
const STATUS_FRESH: Duration = Duration::from_secs(2);

/// F72: how the turn of a letter ended, read from the CLI's journal; no model is asked.
#[path = "outcome.rs"]
pub(super) mod outcome;
/// What is called just before the paste: the mark of the turn.
pub(super) type Sent<'a> = dyn FnMut(Option<Trace>) -> Result<(), String> + Send + 'a;
/// F45: the steps of Antigravity's own journal.
#[path = "antigravity_journal.rs"]
mod antigravity_journal;
#[path = "antigravity_resume.rs"]
mod antigravity_resume;
#[path = "assignment.rs"]
pub(super) mod assignment;
#[path = "autonomy.rs"]
pub(super) mod autonomy;
#[path = "facts_cache.rs"]
pub(super) mod facts_cache;
/// F70: the picture of a phone's screen in a line, and clearing what it left.
#[path = "frame.rs"]
mod frame;
/// Decision B: the work turn's hand-in of the clone's branch, made inside the boundary.
#[path = "hand_in.rs"]
pub(super) mod hand_in;
/// F07/F66: OpenCode's lane in a task's copy (fork-f07's file): its lines, env, config and answers.
#[path = "opencode_lane.rs"]
pub(super) mod opencode;
/// F91: the other computer's copy of a task, made from the ship's package.
#[path = "package_in.rs"]
pub(super) mod package_in;
#[path = "runtime_facts.rs"]
pub(super) mod runtime_facts;
pub(super) use runtime_facts::{RuntimeFacts, Source as FactSource};

pub(super) const COLS: u16 = 120;
pub(super) const ROWS: u16 = 36;
/// F07/F66: an OpenCode lane without its gateway or its copy takes no turn (a lane always has both).
const OPENCODE_NOT_WIRED: &str = "Ход OpenCode в копии задачи ещё не подключён";
/// F07/F66: OpenCode runs as a lane only in a task's lent copy.
const OPENCODE_ONLY_IN_COPY: &str = "OpenCode работает только в копии задачи";
/// O5: an OpenCode lane starts only with a gateway of its own, so only on a connected profile.
pub(super) const OPENCODE_NO_GATEWAY: &str = "OpenCode: профиль не подключён";
/// F66: a step inside Hornhoof failed (a file of the lane, a lock): no client is to blame, none is named.
const BROKEN: &str = "Сбой линии, ход не выполнен";
/// F94: the downloaded client is not the file that was checked: the next line takes another.
const CHANGED_CLIENT: &str = "Клиент изменён или обновлён. Повторите ход";
const BUSY: &str = "Операция уже выполняется, повторите позже";
const PAUSED: &str = "Операция приостановлена";
/// The tmux of the line before (a restart left it running) did not end when asked.
const OLD_TMUX: &str = "Прежний сеанс линии не завершился, повторите позже";
const PREPARE: &str = "Не удалось подготовить каталог линии";
/// F91 A: the task's copy is not at its path any more as the folder that was lent: the turn does not start.
pub(super) const COPY_MOVED: &str = "Копия задачи не на своём месте: ход не начат";
/// The CLI must show the pasted message in its journal within this time, or the paste was not taken.
const ACCEPT: Duration = Duration::from_secs(45);
/// With no final marker in the journal, a text block that stays last this long ends the reply.
const QUIET: Duration = Duration::from_secs(8);
/// A final stop with its text and no record of the turn's end (an older CLI may leave it out): the reply is
/// complete after this long with nothing new. The lines of one message were seen about a second apart.
const END_SETTLE: Duration = Duration::from_secs(2);
/// An interrupted CLI that keeps writing is not waited for longer than this.
const INTERRUPTED: Duration = Duration::from_secs(15);
/// How long any client may take to start: its server, its session or its first screen. Generous, for
/// a slow computer; a limit of the start only, never of thinking.
pub(super) const CLIENT_START: Duration = Duration::from_secs(180);
/// ... and stand unchanged this long before the lane takes work.
const STILL: Duration = Duration::from_millis(700);
const POLL: Duration = Duration::from_millis(150);
/// How often an OpenCode lane's session is read while its turn runs (each read is a run of `export`).
const OPENCODE_POLL: Duration = Duration::from_millis(500);
/// How long one run of `session list` or `export` may take.
const OPENCODE_RUN: Duration = Duration::from_secs(20);
const SETTLE: Duration = Duration::from_millis(300);
/// F70: the CLI shows the picture as attached within this time, or the turn's message is not sent.
const ATTACH: Duration = Duration::from_secs(10);
const KIMI_AGENT: &str = "---\nname: hornhoof-chat\ndescription: Text response only\ntools: []\nsubagents: []\n---\nReply without tools. Never run a shell or open files.";
const CAP: usize = 4 * 1024 * 1024;
const LANES: usize = 64;

/// Which CLI the lane runs; decides the command line, the first-start dialogs and the journal format.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum Cli {
    Claude,
    Kimi,
    Antigravity,
    /// F07/F66: only a task's lane, in its lent copy, for a profile whose runtime is OpenCode
    /// ([`Cli::for_task`]); never a chat's lane (`Cli::of`).
    OpenCode,
}

impl Cli {
    pub(super) fn of(kind: &str) -> Option<Self> {
        match kind {
            "claude" => Some(Cli::Claude),
            "kimi" => Some(Cli::Kimi),
            "antigravity" => Some(Cli::Antigravity),
            _ => None,
        }
    }
    /// The CLI of a lane working in a task's copy: as [`Cli::of`], and OpenCode for the profiles whose
    /// runtime is OpenCode (F07/F66). Only for a turn that comes with its `TaskWork`.
    pub(super) fn for_task(kind: &str) -> Option<Self> {
        match kind {
            "api" | "glm" | "custom_api" | "local_model" => Some(Cli::OpenCode),
            other => Cli::of(other),
        }
    }
    pub(super) fn name(self) -> &'static str {
        match self {
            Cli::Claude => "claude",
            Cli::Kimi => "kimi",
            Cli::Antigravity => "antigravity",
            Cli::OpenCode => "opencode",
        }
    }
    /// F66: the client's name as its owner knows it, for what the lane says in its name.
    pub(super) fn title(self) -> &'static str {
        match self {
            Cli::Claude => "Claude Code",
            Cli::Kimi => "Kimi",
            Cli::Antigravity => "Antigravity",
            Cli::OpenCode => "OpenCode",
        }
    }
    /// F66: a failure of this lane in its own client's name, never another's (a real Antigravity lane once said
    /// "Claude Code CLI недоступен").
    pub(super) fn says(self, what: Said) -> String {
        let who = self.title();
        match what {
            Said::Missing => format!("{who} CLI недоступен"),
            Said::Failed => format!("{who} не вернул ответ"),
            Said::Limit => format!("Временно исчерпан лимит {who}"),
        }
    }
}

/// F66: what went wrong with the lane's client, said by [`Cli::says`] in that client's name.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Said {
    /// Its CLI is not there or its TUI did not come up.
    Missing,
    /// It gave no answer.
    Failed,
    /// Its limit is used up for now.
    Limit,
}

enum Ready {
    /// Ready for work, or up and waiting for its owner (consent.rs: sign-in, trust, consent, other).
    Yes,
    No,
}

/// One journal record as the lane needs it.
#[derive(Debug, PartialEq)]
pub(super) enum Record {
    /// A message of the person (a pasted work message). Tool results and meta lines are not.
    User,
    Assistant {
        /// Text blocks only; thinking and tool calls are never shown.
        text: String,
        message: Option<String>,
        /// `end_turn`, `max_tokens`, ... Absent while the reply is still being written.
        stop: Option<String>,
        /// The CLI wrote this as its own error line (rate limit, API error).
        error: bool,
        /// The CLI writes one message as several lines, each already carrying the message's `stop`: more of the
        /// message may follow this one.
        split: bool,
    },
    /// The CLI's own record that the turn is over.
    End,
}

/// Parses one line of Claude Code's session journal
/// (`$CLAUDE_CONFIG_DIR/projects/<cwd>/<session-id>.jsonl`).
/// Verified against a journal of Claude Code 2.1.355: each content block of one API message is a line of its
/// own, with the same message id and the final `stop_reason` already on every one of them; the turn ends with
/// `{"type":"system","subtype":"turn_duration"}`.
pub(super) fn claude_record(line: &str) -> Option<Record> {
    let v: Value = serde_json::from_str(line).ok()?;
    if v["isSidechain"] == true {
        return None;
    }
    let blocks = |content: &Value| -> (String, bool) {
        match content {
            Value::String(s) => (s.clone(), false),
            Value::Array(list) => {
                let mut text = String::new();
                let mut other = false;
                for b in list {
                    match b["type"].as_str() {
                        Some("text") => text.push_str(b["text"].as_str().unwrap_or_default()),
                        Some("tool_result") => other = true,
                        _ => {}
                    }
                }
                (text, other)
            }
            _ => (String::new(), false),
        }
    };
    match v["type"].as_str()? {
        "user" => {
            if v["isMeta"] == true || v["toolUseResult"].is_object() {
                return None;
            }
            let (_, tool) = blocks(&v["message"]["content"]);
            (!tool).then_some(Record::User)
        }
        "assistant" => {
            let m = &v["message"];
            let (text, _) = blocks(&m["content"]);
            Some(Record::Assistant {
                text,
                message: m["id"].as_str().map(str::to_owned),
                stop: m["stop_reason"].as_str().map(str::to_owned),
                error: v["isApiErrorMessage"] == true || v["error"].is_string(),
                split: true,
            })
        }
        "system" => (v["subtype"] == "turn_duration").then_some(Record::End),
        _ => None,
    }
}

/// Parses one line of Kimi Code's `wire.jsonl` (`<home>/sessions/**/agents/main/wire.jsonl`).
/// Format taken from the CLI's own code and its context-recovery note: `context.append_message`
/// carries the person's messages, `context.append_loop_event` carries `step.begin`,
/// `content.part` (text or think), `tool.call`, `tool.result` and `step.end` with a
/// `finishReason`. Verified against a live session: no.
pub(super) fn kimi_record(line: &str) -> Option<Record> {
    let v: Value = serde_json::from_str(line).ok()?;
    match v["type"].as_str()? {
        "context.append_message" => (v["message"]["role"] == "user").then_some(Record::User),
        "context.append_loop_event" => {
            let e = &v["event"];
            match e["type"].as_str()? {
                "content.part" if e["part"]["type"] == "text" => Some(Record::Assistant {
                    text: e["part"]["text"].as_str().unwrap_or_default().to_owned(),
                    message: e["stepUuid"].as_str().map(str::to_owned),
                    stop: None,
                    error: false,
                    split: false,
                }),
                "step.end" => {
                    let reason = e["finishReason"].as_str().unwrap_or("end_turn");
                    Some(Record::Assistant {
                        text: String::new(),
                        message: e["uuid"].as_str().map(str::to_owned),
                        stop: Some(reason.to_owned()),
                        error: matches!(reason, "error" | "interrupted"),
                        split: false,
                    })
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// Where a reply stands after the records read so far.
#[derive(Debug, PartialEq)]
pub(super) enum Progress {
    /// The pasted message is not in the journal yet.
    Waiting,
    Writing {
        text: String,
        tail: Tail,
    },
    Done(Result<String, Said>),
}

/// How an unfinished reply stands at its last record: what a quiet journal means then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tail {
    /// More is coming.
    Open,
    /// A text block with no stop on it, and nothing followed it yet.
    Text,
    /// A final stop on a line of a split message ([`Record::Assistant`]); `texted`: a text of that message is in.
    Stopped { texted: bool },
}

/// Folds the records after our paste into a reply. It is complete at the CLI's record of the turn's end, at an
/// error line, or at a final `stop_reason` (anything but `tool_use`) of a message written whole. On a line of a
/// split message a final stop says only how the message ended: [`ripe`] judges it by the quiet after it.
pub(super) fn fold(records: &[Record]) -> Progress {
    let Some(first) = records.iter().position(|r| *r == Record::User) else {
        return Progress::Waiting;
    };
    let mut parts: Vec<(Option<String>, String)> = Vec::new();
    let mut tail = Tail::Open;
    // The end of the turn before may be written after our message: it ends nothing here.
    let mut answering = false;
    let joined = |parts: &[(Option<String>, String)]| {
        parts
            .iter()
            .map(|(_, t)| t.trim())
            .collect::<Vec<_>>()
            .join("\n\n")
    };
    for r in &records[first + 1..] {
        let (text, message, stop, error, split) = match r {
            Record::Assistant {
                text,
                message,
                stop,
                error,
                split,
            } => (text, message, stop, *error, *split),
            Record::End if answering => return Progress::Done(reply_of(joined(&parts))),
            Record::End | Record::User => continue,
        };
        answering = true;
        if error {
            let lower = text.to_lowercase();
            let limit = ["limit", "429", "overloaded", "quota"]
                .iter()
                .any(|k| lower.contains(k));
            return Progress::Done(Err(if limit { Said::Limit } else { Said::Failed }));
        }
        if !text.trim().is_empty() {
            // One API message may be written as several lines; the same text twice is one text.
            let seen = parts.iter().any(|(m, t)| m == message && t == text);
            if !seen {
                parts.push((message.clone(), text.clone()));
            }
            tail = Tail::Text;
        } else if stop.is_none() {
            tail = Tail::Open;
        }
        match stop.as_deref() {
            Some("tool_use") if split => tail = Tail::Open,
            Some("tool_use") | None => {}
            Some(_) if split => {
                let texted = parts.iter().any(|(m, _)| m == message);
                tail = Tail::Stopped { texted };
            }
            Some(_) => return Progress::Done(reply_of(joined(&parts))),
        }
    }
    Progress::Writing {
        text: joined(&parts),
        tail,
    }
}

/// A turn that ended: its words, or the client gave none.
fn reply_of(text: String) -> Result<String, Said> {
    if text.trim().is_empty() {
        Err(Said::Failed)
    } else {
        Ok(text)
    }
}

/// The reply once it can be taken, after `quiet` with nothing new in the journal.
pub(super) fn ripe(progress: &Progress, quiet: Duration) -> Option<Result<String, Said>> {
    match progress {
        Progress::Done(result) => Some(result.clone()),
        Progress::Writing { text, tail } => match *tail {
            Tail::Stopped { texted } => {
                let wait = if texted { END_SETTLE } else { QUIET };
                (quiet >= wait).then(|| reply_of(text.clone()))
            }
            // Some CLI versions leave `stop_reason` empty on the last line.
            Tail::Text => (quiet >= QUIET).then(|| Ok(text.clone())),
            Tail::Open => None,
        },
        Progress::Waiting => None,
    }
}

/// Whether an abandoned reply is over, so that the next message may be pasted: it can be taken ([`ripe`]),
/// or the CLI recorded the end of a turn that said nothing (interrupted before its answer).
fn over(records: &[Record], quiet: Duration) -> bool {
    let mut ours = records.iter().skip_while(|r| **r != Record::User);
    ripe(&fold(records), quiet).is_some() || ours.any(|r| *r == Record::End)
}

/// F45: what a failed turn left in the journal: whether work was done in it, and, when the subscription's limit
/// refused it, when it may be asked again (unix seconds). The two are told apart: a turn that failed for another
/// or an unrecognised reason may have run tools too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Since {
    pub worked: bool,
    pub until: Option<i64>,
}

/// With no reset time on the refusal, this long.
const LIMIT_WAIT: i64 = 30 * 60;

/// Reads what Claude Code's journal got since the paste, from our message on as [`fold`] does: a line of the
/// turn before is not ours. The refusal is read from its fields (2.1.330 and later), never from its words.
/// More than [`CAP`] is not read through, so it counts as work.
pub(super) fn since_in(bytes: &[u8], now: i64) -> Since {
    let mut since = Since {
        worked: bytes.len() > CAP,
        until: None,
    };
    let journal = String::from_utf8_lossy(bytes);
    let ours = journal
        .lines()
        .skip_while(|line| claude_record(line) != Some(Record::User));
    for line in ours {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let content = v["message"]["content"].as_array();
        since.worked |= content.is_some_and(|c| c.iter().any(|block| block["type"] == "tool_use"));
        let refused = v["isApiErrorMessage"] == true
            && (v["apiError"] == "usage_limit_reached" || v["quotaLimits"]["status"] == "rejected");
        if refused && since.until.is_none() {
            let reset = v["quotaLimits"]["resetsAt"].as_i64();
            since.until = Some(reset.filter(|at| *at > now).unwrap_or(now + LIMIT_WAIT));
        }
    }
    since
}

/// F91: the executor's turn on a task with a repository. Its lane runs in the task's copy, lent by
/// task-copies (`Lent`, decision A); everything else of the lane (socket, home, the CLI's own files) stays in the lane's folder. A
/// CLI keeps the folder it started in, so a task has a lane of its own: (profile, employee, CLI, task).
pub(super) struct TaskWork {
    pub(super) task: String,
    pub(super) dir: Lent,
    /// H2: the token of the turn that opened the copy; the lane ends that mark when it stops.
    pub(super) token: String,
    /// F70: the picture of a phone's screen that goes with this turn ([`NativeLane::ask_with`]); only a Claude
    /// line's turn is given one.
    pub(super) picture: Option<Vec<u8>>,
}

/// Everything a lane needs to start; built by the caller from the profile and the request.
pub(super) struct Spec {
    pub cli: Cli,
    pub bin: PathBuf,
    /// Arguments before the lane's own (Kimi: the script that node runs).
    pub lead: Vec<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
}

pub(super) struct NativeLane {
    cli: Cli,
    /// F07/F66 O5: an OpenCode lane's own gateway; its token is revoked by [`NativeLane::stop`] (and on drop).
    gateway: Option<LaneGateway>,
    /// OpenCode's session of this lane, once its first turn made it (`session list`).
    opencode_session: Mutex<Option<String>>,
    /// Why the last turn failed, when that is the owner's to act on; taken by [`NativeLane::failure`].
    why: Mutex<Option<failure::Reason>>,
    /// F45: what the last failed turn left in the journal, taken by [`NativeLane::left`].
    left: Mutex<Option<Since>>,
    /// The employee, for the operations watch.
    agent: String,
    /// The lane's folder as granted: its tmux socket and config ([`PaneTarget::dir`]).
    sockets: Dir,
    /// The lane's TMPDIR, on the private volume ([`temp_dir`]); an OpenCode lane's home and config too. A
    /// lane on its own keeps its `work`: its boundary lets it write nowhere else.
    own: Dir,
    /// The lane's work folder as held: the CLI works here and MEDIA copies the files of a letter into it.
    work: Dir,
    /// F91: the task's copy, lent: a task's lane works here instead (its own `work` keeps the CLI's files).
    copy: Option<Lent>,
    /// Decision B: the task the copy is of, and how task-copies is asked for the hand-in and the turn's end.
    task_copies: Option<LaneTask>,
    /// A2: what this line takes keys with, until the lane goes.
    vault: Option<super::vault_line::VaultLine>,
    /// F91 A: with a copy, the line that starts the CLI through the copy's entry (`Lent::enter`), made once
    /// in [`NativeLane::start`]; without one, the CLI starts as it is.
    entered: Option<(PathBuf, Vec<String>)>,
    home: PathBuf,
    /// The profile's own home: a year-long token is read from there for every start, and never copied
    /// into the home of a lane on its own.
    account: PathBuf,
    /// The held folder of the profile home and the home's name in it ([`grant_of`]): every journal is
    /// looked up and read through it, without following a link.
    home_dir: Dir,
    home_rel: PathBuf,
    bin: PathBuf,
    lead: Vec<String>,
    session: String,
    model: Option<String>,
    effort: Option<String>,
    /// F07/F45/F66: set for a local assignment with a working boundary (`autonomy::decide`);
    /// the CLI then works on its own inside its copy, otherwise it keeps `plan`.
    docker: bool,
    autonomy: Option<(autonomy::Boundary, &'static [&'static str])>,
    #[cfg(test)]
    forced: AtomicBool,
    redactor: Redactor,
    started: AtomicBool,
    revoked: AtomicBool,
    /// This lane serves no further turn: it was given a picture (F70: what it left goes when it stops) or
    /// holds a sign-in since renewed (F45).
    spent: AtomicBool,
    busy: AtomicBool,
    /// Offset of a reply that was started and abandoned; a new message waits until it ends.
    abandoned: Mutex<Option<u64>>,
    turn: tokio::sync::Mutex<()>,
    last: Mutex<Instant>,
    /// The journal found, relative to `home_dir`.
    journal: Mutex<Option<PathBuf>>,
    /// Antigravity's turn being asked: its letter and where the journals stood before it.
    agy: Mutex<antigravity_journal::Turn>,
    /// The last model the CLI's journal named (Claude only), see `actual`.
    seen_model: Mutex<Option<(String, u64)>>,
    /// The status line Antigravity last showed and when it was read; see `actual`.
    seen_status: Mutex<Option<(Instant, RuntimeFacts)>>,
    /// The CLI's report (model, effort) last kept for a card (F46), so it is kept once a change.
    kept_report: Mutex<Option<(Option<String>, Option<String>)>>,
    /// The start of the message being asked, to find a journal that is named by the CLI itself.
    needle: Mutex<Option<String>>,
    since: std::time::SystemTime,
    /// Turns true when the lane ends, so every viewer of it stops.
    life: tokio::sync::watch::Sender<bool>,
}

fn owned(args: &[&str]) -> impl Iterator<Item = String> {
    args.iter().map(|x| (*x).to_owned())
}

/// What a lane inside the container adds to its CLI so that it asks no permission. F94: the trial of a
/// downloaded client starts it with these, so that a new question shows there.
pub(super) fn contained_args(cli: Cli) -> &'static [&'static str] {
    match cli {
        Cli::Kimi => &["--auto"],
        Cli::Antigravity => &["--mode", "auto", "--dangerously-skip-permissions"],
        // The CLI's own "No, exit / Yes, I accept" screen is not asked of the owner: the container is the
        // workspace the project already gave the agent.
        Cli::Claude => &[
            "--dangerously-skip-permissions",
            "--settings",
            r#"{"skipDangerousModePermissionPrompt":true}"#,
        ],
        // Its permissions are in its config.
        Cli::OpenCode => &[],
    }
}

pub(super) fn uuid() -> String {
    use rand_core::{OsRng, RngCore};
    let mut b = [0u8; 16];
    OsRng.fill_bytes(&mut b);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    )
}

/// The folder of every lane's socket and work folder. A test binary may run in several processes at
/// once (two trees, the captain's check beside a fork's run, a re-run after a crash), and its profiles
/// are fixed names: each test process has its own folder, so starting a lane never closes the tmux
/// server of the same lane in another process.
fn lanes_root() -> std::io::Result<Dir> {
    // Below the root: `/<12 hex>/tmux.sock`, and in a test `/<profile>` before it (`p` + 39 hex).
    const LANE: usize = "/0123456789ab/tmux.sock".len();
    #[cfg(not(test))]
    return terminal::socket_dir("lanes", LANE);
    #[cfg(test)]
    {
        const PROFILE: usize = 1 + 40;
        terminal::socket_dir(&format!("t{}", std::process::id()), PROFILE + LANE)
    }
}

/// One lane's folder, named inside the root. In tests each profile has a folder of its own, so a test removes
/// exactly its own lanes when it ends ([`test_profile_lanes`]) and never another test's.
fn lane_dir(profile: &str, agent: &str, cli: Cli, task: Option<&str>) -> PathBuf {
    let name = PathBuf::from(match task {
        None => short(profile, agent, cli),
        Some(task) => short_hex(format!("{profile}\0{agent}\0{}\0{task}", cli.name()).as_bytes()),
    });
    #[cfg(test)]
    let name = Path::new(profile).join(name);
    name
}

/// A line's own folder for temporary files, `lane-<the line's name>` beside the folders of the runtime's
/// sessions on the private volume, so the sweep at start takes it too. `/tmp` of a ship is 16 MB and runs
/// nothing: a build ends there, and OpenCode unpacks a library it loads there.
fn temp_place(line: &Path) -> std::io::Result<(Dir, String)> {
    let name = line.file_name().unwrap_or_default().to_string_lossy();
    // A test binary's runs share one data folder and a line's name is the same in each: an OpenCode lane
    // would find the files of an earlier run in its own folder.
    #[cfg(test)]
    let name = format!("{}-{name}", std::process::id());
    Ok((Runtime::default().work_dir()?, format!("lane-{name}")))
}

/// [`temp_place`] of `line`, made (0700) and held.
pub(super) fn temp_dir(line: &Path) -> Result<Dir, String> {
    let (work, name) = temp_place(line).map_err(|_| PREPARE.to_owned())?;
    private_in(&work, Path::new(&name))?;
    work.sub(&name).map_err(|_| PREPARE.to_owned())
}

/// Removes [`temp_dir`] of a line that is gone.
pub(super) fn drop_temp(line: &Path) {
    if let Ok((work, name)) = temp_place(line) {
        let _ = work.remove_dir_all(name);
    }
}

/// The folder of every lane of `profile` in this test process (see [`lane_dir`]).
#[cfg(test)]
fn test_profile_lanes(profile: &str) -> PathBuf {
    lanes_root()
        .map(|root| root.path().join(profile))
        .unwrap_or_default()
}

fn short(profile: &str, agent: &str, cli: Cli) -> String {
    short_hex(format!("{profile}\0{agent}\0{}", cli.name()).as_bytes())
}

/// 12 hex digits of the SHA-256 of `bytes`.
fn short_hex(bytes: &[u8]) -> String {
    use ring::digest::{SHA256, digest};
    digest(&SHA256, bytes).as_ref()[..6]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl PaneTarget for NativeLane {
    fn dir(&self) -> &Dir {
        &self.sockets
    }
    fn cwd(&self) -> PathBuf {
        self.copy
            .as_deref()
            .unwrap_or(&self.work)
            .path()
            .to_path_buf()
    }
    fn env(&self) -> Vec<(String, String)> {
        let mut env = self.client_env();
        env.extend(self.vault.iter().flat_map(|line| line.env()));
        env
    }
    fn command(&self) -> (PathBuf, Vec<String>) {
        let own = self
            .autonomy
            .as_ref()
            .map(|(_, f)| f.iter().map(|x| (*x).to_owned()));
        let mut a: Vec<String> = self.lead.clone();
        match self.cli {
            Cli::Kimi => {
                match own {
                    _ if self.docker => a.extend(owned(contained_args(self.cli))),
                    Some(f) => a.extend(f),
                    None => a.push("--plan".into()),
                }
                if let Some(m) = &self.model {
                    a.extend(["-m".into(), m.clone()]);
                }
                if !self.docker {
                    a.extend([
                        "--agent-file".into(),
                        self.work
                            .path()
                            .join("chat.md")
                            .to_string_lossy()
                            .into_owned(),
                        "--skills-dir".into(),
                        self.work
                            .path()
                            .join("empty")
                            .to_string_lossy()
                            .into_owned(),
                    ]);
                }
            }
            Cli::Antigravity => {
                if let Some(id) = self.agy_conversation() {
                    a.extend(["--conversation".into(), id]);
                }
                match own {
                    _ if self.docker => a.extend(owned(contained_args(self.cli))),
                    Some(f) => a.extend(f),
                    None => a.extend(["--mode".into(), "plan".into(), "--sandbox".into()]),
                }
                if let Some(m) = &self.model {
                    a.extend(["--model".into(), m.clone()]);
                }
                if let Some(e) = &self.effort {
                    a.extend(["--effort".into(), e.clone()]);
                }
                let settings = serde_json::json!({
                    "trustedWorkspaces": [self.cwd().to_string_lossy()],
                    "showFeedbackSurvey": false,
                });
                a.extend(["--settings".into(), settings.to_string()]);
            }
            Cli::OpenCode => {
                a.extend(opencode::args(
                    None,
                    self.model.as_deref().unwrap_or_default(),
                ));
            }
            Cli::Claude => {
                a.extend(["--session-id".into(), self.session.clone()]);
                // F70: a turn's picture is put in the lane's own `work`, which is not a task line's working
                // folder (its copy is): the CLI takes a file from there only when the folder is given.
                if self.copy.is_some() {
                    let work = self.work.path().to_string_lossy().into_owned();
                    a.extend(["--add-dir".into(), work]);
                }
                if self.docker {
                    a.extend(owned(contained_args(self.cli)));
                    // The status line goes into the settings the line already has: a second `--settings`
                    // would take their place.
                    if let Some(settings) = a.last_mut() {
                        *settings = super::usage::with_status_line(settings, self.sockets.path());
                    }
                } else {
                    match own {
                        Some(f) => a.extend(f),
                        None => a.extend(
                            ["--permission-mode", "plan", "--tools", ""].map(str::to_owned),
                        ),
                    }
                    for x in [
                        "--disallowedTools",
                        "mcp__*",
                        "--strict-mcp-config",
                        "--mcp-config",
                        r#"{"mcpServers":{}}"#,
                        "--restricted",
                        "--disable-slash-commands",
                        "--no-chrome",
                        "--settings",
                        r#"{"disableAllHooks":true,"autoMemoryEnabled":false}"#,
                    ] {
                        a.push(x.to_owned());
                    }
                }
                if let Some(m) = &self.model {
                    a.extend(["--model".into(), m.clone()]);
                }
                if let Some(e) = &self.effort {
                    a.extend(["--effort".into(), e.clone()]);
                }
            }
        }
        // F91 A: a task's lane starts its CLI through the entry of its lent copy, made in `start`.
        match (&self.entered, &self.autonomy) {
            (Some(line), _) => line.clone(),
            (None, Some((b, _))) => autonomy::wrap(b, &self.bin, &a),
            (None, None) => (self.bin.clone(), a),
        }
    }
    fn mark_tmux_started(&self) {
        self.started.store(true, Ordering::SeqCst);
    }
    fn term(&self) -> &str {
        "xterm-256color"
    }
    fn viewer_starts(&self) -> bool {
        false
    }
}

/// F91 A: the line that starts `bin args…` in a task's lent copy, and the copy's own check before it. The
/// entry is run once with nothing to start: a copy no longer at its path as the lent folder never gets a
/// lane (`COPY_MOVED`). The same check runs again in the line itself, so a swap after this one stops the
/// CLI before it starts, never in another folder.
async fn enter_copy(
    copy: &Lent,
    bin: &Path,
    args: Vec<String>,
) -> Result<(PathBuf, Vec<String>), String> {
    let probe = copy
        .enter(Path::new("/usr/bin/true"), &[] as &[&str])
        .map_err(|_| COPY_MOVED)?;
    let entered = tokio::process::Command::new(&probe[0])
        .args(&probe[1..])
        .env_clear()
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .await
        .is_ok_and(|status| status.success());
    if !entered {
        return Err(COPY_MOVED.into());
    }
    let mut line = copy
        .enter(bin, &args)
        .map_err(|_| COPY_MOVED)?
        .into_iter()
        .map(|piece| piece.into_string().map_err(|_| COPY_MOVED));
    let program = line.next().ok_or(COPY_MOVED)??;
    Ok((PathBuf::from(program), line.collect::<Result<_, _>>()?))
}

impl Drop for NativeLane {
    fn drop(&mut self) {
        if self.started.load(Ordering::SeqCst) {
            terminal::kill_server_sync(self);
        }
    }
}

fn local_assignment(crew: Option<&Value>, profile: &str, agent: &str) -> bool {
    // The ship's agent on a joined computer has no seat in that computer's crew: the ship says where it works.
    if super::mirror::peer_alias(agent) {
        return true;
    }
    crew.and_then(|crew| assignment::assignment(crew, agent))
        .is_some_and(|binding| {
            binding.here
                && !binding.excluded
                && binding.profile_id == profile
                && !app_core::exclusion::is_excluded(agent)
        })
}

/// CLI permission flags are selected automatically for this agent's own isolated workspace.
fn autonomy_for(
    assigned: bool,
    agent: &str,
    spec: &Spec,
    root: &Dir,
    sockets: &Dir,
    work: &Dir,
    profile_home: (&Dir, &Path),
) -> Option<(autonomy::Boundary, &'static [&'static str])> {
    let copy = autonomy::checked_copy(sockets, work);
    // F1 (F65): a lane on its own runs with its own home inside its lane folder, never the profile's.
    let own_home = sockets.join(autonomy::HOME);
    let boundary = match (&copy, &own_home, assigned, autonomy::flags(spec.cli)) {
        (Ok(c), Ok(home), true, Some(_)) => {
            let roots = boundary_roots(root);
            let mut files = vec![spec.bin.clone()];
            files.extend(
                spec.lead
                    .iter()
                    .map(PathBuf::from)
                    .filter(|p| p.is_absolute() && p.is_file()),
            );
            autonomy::boundary(&files, c, home, &roots)
        }
        _ => Err("not_tried"),
    };
    let mut decided = autonomy::decide(spec.cli, assigned, copy, boundary);
    // Its own home: made and given the CLI's sign-in when on its own, removed otherwise.
    let (from, rel) = profile_home;
    let settled = autonomy::settle_home(sockets, decided.is_ok());
    if decided.is_ok()
        && settled
            .and_then(|()| autonomy::seed(spec.cli, from, rel, sockets))
            .is_err()
    {
        let _ = autonomy::settle_home(sockets, false);
        decided = Err(autonomy::Refusal::HomeUnavailable);
    }
    // The lane says why it is or is not on its own: `on` or the refusal code, beside its socket.
    let said = match &decided {
        Ok(_) => "on".to_owned(),
        Err(r) => r.code(),
    };
    let _ = sockets.write("autonomy", said.as_bytes(), 0o600);
    if assigned && decided.is_err() {
        eprintln!("lane autonomy refused for {agent}: {said}");
    }
    decided.ok()
}

/// The server's folders a boundary keeps from what runs in it: `/tmp`, the temp folder, the lanes root
/// and the data, private and runtime roots the slice's own grants lie in.
fn boundary_roots(root: &Dir) -> Vec<PathBuf> {
    let mut roots = vec![
        PathBuf::from("/tmp"),
        std::env::temp_dir(),
        root.path().to_path_buf(),
    ];
    let granted_dirs = super::super::resources();
    for name in ["data", "private", "runtime"] {
        if let Ok(d) = granted_dirs.dir(name) {
            roots.extend(d.path().parent().map(Path::to_path_buf));
        }
    }
    roots
}

/// Decision B (Liza C): the line that runs Git in a task's lent copy inside the lane's proven boundary,
/// entered as that very folder: enter → confine → git. Git's own folders are readable, the copy and
/// `home` writable, nothing else of the server's. No boundary here: `boundary_unavailable`.
fn confined_git(
    copy: &Lent,
    home: &Path,
    git: &Path,
    args: &[String],
) -> Result<(PathBuf, Vec<String>), &'static str> {
    let root = lanes_root().map_err(|_| "boundary_unavailable")?;
    let roots = boundary_roots(&root);
    let boundary = autonomy::boundary(&[git.to_path_buf()], copy.path(), home, &roots)
        .map_err(|_| "boundary_unavailable")?;
    let (program, line) = autonomy::wrap(&boundary, git, args);
    hand_in::line_of(copy.enter(&program, &line))
}

/// The hand-in's Git with no boundary of its own: entered into the lent copy, as the lane's CLI is.
pub(super) fn open_git(
    copy: &Lent,
    _: &Path,
    git: &Path,
    args: &[String],
) -> Result<(PathBuf, Vec<String>), &'static str> {
    hand_in::line_of(copy.enter(git, args))
}

/// A lane on its own may take another turn only while its assignment and its boundary
/// still hold, both asked anew now; a lane in plan is held to neither (nothing is asked).
fn keeps_autonomy(
    own: Option<&autonomy::Boundary>,
    assigned: impl FnOnce() -> bool,
    holds: impl FnOnce(&autonomy::Boundary) -> bool,
) -> bool {
    own.is_none_or(|b| assigned() && holds(b))
}

/// Rule (a): a lane in a lent copy keeps plan, has no home of its own, and says so beside its socket.
fn lent_copy_keeps_plan(sockets: &Dir) {
    let _ = autonomy::settle_home(sockets, false);
    let _ = sockets.write("autonomy", b"lent_copy", 0o600);
}

pub(super) fn prepare_usage(profile: &Path, dir: &Dir, work: &Dir) -> Option<PathBuf> {
    // The sign-in is not copied: the CLI reads and renews it in the profile itself (`usage::UsagePane::env`).
    grant_of(profile)?;
    autonomy::settle_home(dir, true).ok()?;
    prepare_claude_config(dir, Path::new(autonomy::HOME), work.path()).ok()?;
    dir.join(autonomy::HOME).ok()
}

/// Antigravity's own mark of its passed first run (1.5.28). A home new to this computer has none, and
/// the client opens on its colour and terms screens, where a pasted letter goes nowhere. The terms are
/// accepted by connecting, as our connect window says; the choice to give data for improvement is never
/// made for a person. Test: antigravity_is_started_past_its_first_run_screens.
fn prepare_antigravity_home(home: &Dir, rel: &Path) -> Result<(), String> {
    let cache = rel.join(".gemini/antigravity-cli/cache");
    let mark = br#"{"consumerOnboardingComplete":true,"enterpriseOnboardingComplete":false,"onboardingComplete":true}"#;
    let file = cache.join("onboarding.json");
    // The client's own file is never written over.
    if home.stat(&file).is_ok() {
        return Ok(());
    }
    home.create_dir_all(&cache, 0o700)
        .and_then(|()| home.write(&file, mark, 0o600))
        .map_err(|_| BROKEN.to_owned())
}

/// Marks the profile's config as set up for the interactive TUI: onboarding done and this
/// `folder` trusted, so no dialog stands between the TUI and the first paste.
/// Other keys of the file are kept. Verified on real Claude Code: no.
/// No client asks an agent whether it trusts the folder it works in: its own or a task's copy.
///
/// `home` is the home's held folder and `rel` its name there. `folder` is the CLI's working folder by
/// its real path (the platform resolves `/var` to `/private/var` on macOS, and no link is ever on the way).
pub(super) fn prepare_claude_config(home: &Dir, rel: &Path, folder: &Path) -> Result<(), String> {
    let path = rel.join(".claude.json");
    // The account and the projects are in it: only «not there» is empty.
    let mut doc = match home.read(&path) {
        Ok(bytes) => serde_json::from_slice::<Value>(&bytes).map_err(|_| BROKEN)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => serde_json::json!({}),
        Err(_) => return Err(BROKEN.into()),
    };
    let obj = doc.as_object_mut().ok_or(BROKEN)?;
    obj.insert("hasCompletedOnboarding".into(), true.into());
    obj.entry("theme").or_insert_with(|| "dark".into());
    let projects = obj
        .entry("projects")
        .or_insert_with(|| serde_json::json!({}));
    if !projects.is_object() {
        *projects = serde_json::json!({});
    }
    // The CLI trusts the folder it finds itself in, which is the real path (macOS: /var is /private/var).
    let key = folder.to_string_lossy().into_owned();
    let entry = projects
        .as_object_mut()
        .ok_or(BROKEN)?
        .entry(key)
        .or_insert_with(|| serde_json::json!({}));
    if let Some(e) = entry.as_object_mut() {
        e.insert("hasTrustDialogAccepted".into(), true.into());
    }
    let bytes = serde_json::to_vec(&doc).map_err(|_| BROKEN)?;
    // The temporary file of an earlier version, never reused.
    let _ = home.remove_file(rel.join(".claude.json.hornhoof"));
    // Atomic and private from the first byte (the profile's config can hold tokens); a link at the name is
    // refused, not followed.
    home.write(&path, &bytes, 0o600)
        .map_err(|_| BROKEN.to_owned())
}

impl NativeLane {
    fn client_env(&self) -> Vec<(String, String)> {
        let home = self.home.to_string_lossy().into_owned();
        let mut v: Vec<(&str, String)> = vec![
            ("HOME", home.clone()),
            ("TMPDIR", self.own.path().to_string_lossy().into_owned()),
            ("PATH", "/usr/local/bin:/usr/bin:/bin".into()),
            ("TERM", "xterm-256color".into()),
            ("COLORTERM", "truecolor".into()),
            ("LANG", "C.UTF-8".into()),
            ("BROWSER", "/usr/bin/false".into()),
        ];
        match self.cli {
            Cli::Claude => {
                v.push(("CLAUDE_CONFIG_DIR", home));
                v.extend(super::claude::imported_login(&self.account));
                v.extend(super::claude::QUIET.map(|(k, x)| (k, x.to_owned())));
                v.push(("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1".into()));
            }
            Cli::Kimi => {
                v.push(("KIMI_CODE_HOME", home));
                // Kimi 2.10.0 (main.mjs:26912 `trustWorkspaceEnvTrusted`): no "Trust this project?" for this
                // process, and nothing is written to the profile.
                v.push(("KIMI_CODE_TRUST_WORKSPACE", "1".into()));
                // The `node` that runs the CLI lives beside its binary.
                if let Some(dir) = self.bin.parent() {
                    v.retain(|(k, _)| *k != "PATH");
                    v.push(("PATH", format!("{}:/usr/bin:/bin", dir.display())));
                }
            }
            Cli::Antigravity => {
                v.push(("AGY_CLI_DISABLE_AUTO_UPDATE", "true".into()));
            }
            // Exactly OpenCode's own set (fork-f07, O3), in the lane's folder: nothing of the above.
            Cli::OpenCode => {
                return opencode::env(self.own.path());
            }
        }
        v.into_iter().map(|(k, x)| (k.to_owned(), x)).collect()
    }
    pub(super) fn model(&self) -> Option<&str> {
        self.model.as_deref()
    }
    pub(super) fn effort(&self) -> Option<&str> {
        self.effort.as_deref()
    }
    /// F46: what this lane really runs with. Claude's model is the one its journal last named;
    /// Antigravity's model and effort are on the status line of its screen; Kimi says neither.
    /// What the CLI did not report is the setting the lane was started with. Only reads.
    pub(super) async fn actual(&self) -> RuntimeFacts {
        let reported = match self.cli {
            Cli::Claude | Cli::OpenCode => {
                let via = match self.cli {
                    Cli::Claude => runtime_facts::Via::Journal,
                    _ => runtime_facts::Via::Protocol,
                };
                let seen = self.seen_model.lock().unwrap_or_else(|e| e.into_inner());
                match &*seen {
                    Some((model, at)) => {
                        RuntimeFacts::reported(Some(model.clone()), None, via).at(*at)
                    }
                    None => RuntimeFacts::default(),
                }
            }
            Cli::Antigravity => self.status_line().await,
            Cli::Kimi => RuntimeFacts::default(),
        };
        reported.or_setting(self.model(), self.effort())
    }
    /// Whether `facts` carry a report of this lane's CLI (source `cli`) not kept yet: true once a
    /// change, so what the mirror sees is kept once and not on every read.
    pub(super) fn newly_reported(&self, facts: &RuntimeFacts) -> bool {
        let Some(r) = facts.reported_only() else {
            return false;
        };
        let now = (r.model, r.effort);
        let mut last = self.kept_report.lock().unwrap_or_else(|e| e.into_inner());
        if last.as_ref() == Some(&now) {
            return false;
        }
        *last = Some(now);
        true
    }
    /// Antigravity's status line, read from the screen at most once per `STATUS_FRESH`: the
    /// mirror asks on every read, and a screen capture each time would be a process each time.
    async fn status_line(&self) -> RuntimeFacts {
        if let Some((at, facts)) = &*self.seen_status.lock().unwrap_or_else(|e| e.into_inner())
            && at.elapsed() < STATUS_FRESH
        {
            return facts.clone();
        }
        let facts = terminal::run(self, &["capture-pane", "-p", "-t", terminal::SESSION], None)
            .await
            .map(|b| runtime_facts::antigravity_status(&String::from_utf8_lossy(&b)))
            .unwrap_or_default()
            .at(facts_cache::now_ms());
        *self.seen_status.lock().unwrap_or_else(|e| e.into_inner()) =
            Some((Instant::now(), facts.clone()));
        facts
    }
    #[cfg(test)]
    pub(super) fn session(&self) -> &str {
        &self.session
    }
    pub(super) fn life(&self) -> tokio::sync::watch::Receiver<bool> {
        self.life.subscribe()
    }
    /// The client's own file: Kimi's is the script its node runs.
    fn program(&self) -> &Path {
        match self.cli {
            Cli::Kimi => self.lead.first().map_or(&*self.bin, Path::new),
            _ => &self.bin,
        }
    }

    pub(super) fn busy(&self) -> bool {
        self.busy.load(Ordering::SeqCst)
    }
    /// F72: whether this line's CLI lives and is still at a turn: one being asked, or one its request left
    /// behind that has not ended, however long it has said nothing (a long command).
    pub(super) fn unfinished(&self) -> bool {
        if self.revoked() || !terminal::session_alive_sync(self) {
            return false;
        }
        let Some(from) = self.abandoned.lock().ok().and_then(|from| *from) else {
            return self.busy();
        };
        let quiet = self
            .journal_path()
            .and_then(|path| self.home_dir.stat(path).ok())
            .and_then(|meta| meta.modified)
            .and_then(|at| at.elapsed().ok())
            .unwrap_or_default();
        !over(&self.read_from(from).0, quiet)
    }
    pub(super) fn revoked(&self) -> bool {
        self.revoked.load(Ordering::SeqCst)
    }
    /// Whether the CLI of this lane works on its own (its boundary and local assignment hold).
    pub(super) fn autonomous(&self) -> bool {
        #[cfg(test)]
        if self.forced.load(Ordering::SeqCst) {
            return true;
        }
        self.docker || self.autonomy.is_some()
    }
    /// For tests: a lane that counts as one on its own, where the machine holds no boundary.
    #[cfg(test)]
    pub(super) fn force_autonomous(&self) {
        self.forced.store(true, Ordering::SeqCst);
    }
    /// Rule (c), F66: whether this lane may serve another turn as it is: one on its own only while the
    /// assignment and its boundary hold, both asked anew now; a lane in plan is held to neither (the
    /// assignment is not even asked). A lane forced to count as one on its own in a test has no boundary to ask.
    fn keeps(&self, assigned: impl FnOnce() -> bool) -> bool {
        #[cfg(test)]
        if self.forced.load(Ordering::SeqCst) {
            return assigned();
        }
        if self.docker {
            return true;
        }
        keeps_autonomy(self.autonomy.as_ref().map(|(b, _)| b), assigned, |b| {
            autonomy::works(b).is_ok()
        })
    }
    pub(super) fn redactor(&self) -> Redactor {
        self.redactor.clone()
    }
    pub(super) fn idle_for(&self) -> Duration {
        self.last.lock().map(|t| t.elapsed()).unwrap_or_default()
    }
    fn touch(&self) {
        if let Ok(mut t) = self.last.lock() {
            *t = Instant::now();
        }
    }

    /// Starts the CLI's TUI in a fresh tmux session on the lane's private socket. Any older
    /// tmux server left on that socket (an earlier run of this server) is closed first, so the
    /// lane is always exactly one process with one session id.
    async fn start(
        profile: &str,
        agent: &str,
        target: &Target,
        spec: Spec,
        task: Option<TaskWork>,
        lanes: &Lanes,
    ) -> Result<Arc<Self>, String> {
        if !spec.bin.is_absolute() || !spec.bin.is_file() {
            return Err(spec.cli.says(Said::Missing));
        }
        // This user's own 0700 folder, never a link (the platform refuses any other).
        let root = lanes_root().map_err(|_| PREPARE.to_owned())?;
        // The lane's folder (its socket) and its empty work folder: private, made below the root step by step.
        let rel = lane_dir(
            profile,
            agent,
            spec.cli,
            task.as_ref().map(|t| t.task.as_str()),
        );
        private_in(&root, &rel)?;
        let sockets = root.sub(&rel).map_err(|_| PREPARE.to_owned())?;
        private_in(&sockets, Path::new("work"))?;
        let work_dir = sockets.sub("work").map_err(|_| PREPARE.to_owned())?;
        let (home_dir, home_rel) = grant_of(&target.home).ok_or(PREPARE)?;
        private_in(&home_dir, &home_rel)?;
        // A Docker installation is the workspace of whoever it runs: no gates inside the own ship.
        let docker = lanes.in_container();
        let mut gateway = None;
        let mut own = temp_dir(&rel)?;
        match spec.cli {
            Cli::Claude => prepare_claude_config(&home_dir, &home_rel, work_dir.path())?,
            Cli::Kimi if docker => {}
            Cli::Kimi => {
                // A text-only agent and an empty skills folder, as the earlier one-shot run used.
                work_dir
                    .write("chat.md", KIMI_AGENT.as_bytes(), 0o600)
                    .map_err(|_| BROKEN)?;
                private_in(&work_dir, Path::new("empty"))?;
            }
            Cli::Antigravity => {}
            // F07/F66: OpenCode runs only in a task's lent copy. Its own folder beside the socket and its
            // deny-all config, nothing in the copy. O5: the config signs in to a gateway of the lane's own
            // (its address and a token of its own, never the upstream key) and runs the gateway's model;
            // `stop` revokes the token. The gateway admits nothing but a turn opened on it
            // (`opencode_turn`), and holds only while the profile's endpoint is the same (G1).
            Cli::OpenCode => {
                if task.is_none() {
                    return Err(OPENCODE_ONLY_IN_COPY.into());
                }
                let lent = match lanes.gateways.as_ref() {
                    Some(of) => of(target, agent).await,
                    None => runtime_gateway(target, agent).await,
                }
                .ok_or(OPENCODE_NO_GATEWAY)?;
                let signed = opencode::Gateway {
                    url: lent.url().to_owned(),
                    token: lent.token().to_owned(),
                    model: lent.model().to_owned(),
                    anthropic: lent.anthropic(),
                };
                // On an error the gateway is dropped here, and its token with it.
                opencode::seed(&own, &signed).map_err(|_| BROKEN)?;
                gateway = Some(lent);
            }
        }
        let autonomy = if docker {
            None
        } else if task.is_some() {
            lent_copy_keeps_plan(&sockets);
            None
        } else {
            autonomy_for(
                lanes.assigned_now(profile, agent).ok_or(PREPARE)?,
                agent,
                &spec,
                &root,
                &sockets,
                &work_dir,
                (&home_dir, home_rel.as_path()),
            )
        };
        // On its own the CLI's home is the lane's own (F1): its config and journals are looked up there.
        let (home, home_dir, home_rel) = match &autonomy {
            Some((b, _)) => {
                let own = sockets.try_clone().map_err(|_| PREPARE.to_owned())?;
                if spec.cli == Cli::Claude {
                    prepare_claude_config(&own, Path::new(autonomy::HOME), work_dir.path())?;
                }
                (b.home.clone(), own, PathBuf::from(autonomy::HOME))
            }
            None => (target.home.clone(), home_dir, home_rel),
        };
        if spec.cli == Cli::Antigravity {
            prepare_antigravity_home(&home_dir, &home_rel)?;
        }
        if let (Cli::Claude, Some(t)) = (spec.cli, &task) {
            prepare_claude_config(&home_dir, &home_rel, t.dir.path())?;
        }
        if autonomy.is_some() {
            own = work_dir.try_clone().map_err(|_| PREPARE.to_owned())?;
        }
        let task_copies = task.as_ref().map(|t| LaneTask {
            task: t.task.clone(),
            token: Mutex::new(t.token.clone()),
            way: lanes.copies,
        });
        let vault =
            super::vault_line::VaultLine::open(agent, task.as_ref().map(|t| t.task.as_str()));
        let copy = task.map(|t| t.dir);
        let copy_path = copy
            .as_ref()
            .map(|c| c.path().to_string_lossy().into_owned())
            .unwrap_or_default();
        let redactor = Redactor::with_token_scrub(&[
            &sockets.path().to_string_lossy(),
            &work_dir.path().to_string_lossy(),
            &target.home.to_string_lossy(),
            &copy_path,
        ]);
        // O5: an OpenCode lane runs the model its gateway lets through.
        let model = gateway
            .as_ref()
            .map(|g| g.model().to_owned())
            .or(spec.model);
        let mut lane = NativeLane {
            cli: spec.cli,
            gateway,
            opencode_session: Mutex::new(None),
            why: Mutex::new(None),
            left: Mutex::new(None),
            agent: agent.to_owned(),
            own,
            sockets,
            work: work_dir,
            copy,
            task_copies,
            vault,
            entered: None,
            home,
            account: target.home.clone(),
            home_dir,
            home_rel,
            bin: spec.bin,
            lead: spec.lead,
            session: uuid(),
            model,
            effort: spec.effort,
            docker,
            autonomy,
            #[cfg(test)]
            forced: AtomicBool::new(false),
            redactor,
            started: AtomicBool::new(false),
            revoked: AtomicBool::new(false),
            spent: AtomicBool::new(false),
            busy: AtomicBool::new(false),
            abandoned: Mutex::new(None),
            turn: tokio::sync::Mutex::new(()),
            last: Mutex::new(Instant::now()),
            journal: Mutex::new(None),
            agy: Mutex::default(),
            seen_model: Mutex::new(None),
            seen_status: Mutex::new(None),
            kept_report: Mutex::new(None),
            needle: Mutex::new(None),
            since: std::time::SystemTime::now(),
            life: tokio::sync::watch::channel(false).0,
        };
        // F91 A: a task's CLI enters its lent copy as that very folder, or the lane does not start.
        if let Some(copy) = &lane.copy {
            let (bin, args) = lane.command();
            lane.entered = Some(enter_copy(copy, &bin, args).await?);
        }
        let lane = Arc::new(lane);
        // A new line never starts beside an old tmux on its socket that would not end.
        if !terminal::kill_server(lane.as_ref()).await {
            return Err(OLD_TMUX.into());
        }
        // F70: what a turn with a picture left here (a server that stopped within it) goes before the CLI runs.
        frame::sweep(
            &lane.work,
            &lane.own,
            &[(&lane.home_dir, lane.home_rel.as_path())],
            None,
        );
        terminal::start(lane.as_ref(), COLS, ROWS)
            .await
            .map_err(|_| lane.cli.says(Said::Missing))?;
        match lane.wait_ready().await {
            Ready::Yes => {}
            Ready::No => {
                lane.stop().await;
                return Err(lane.cli.says(Said::Missing));
            }
        }
        Ok(lane)
    }

    /// The TUI takes input once its first screen is drawn and stops changing. Pasting earlier
    /// would go to a terminal that is not reading yet. F54: a screen that waits for the owner
    /// (sign-in, trust, consent) keeps the lane up and waiting, and so does a CLI that is still not
    /// ready after `CLIENT_START` (`other`): the owner answers in the real terminal. Nothing is pressed
    /// here, ever (consent.rs).
    async fn wait_ready(&self) -> Ready {
        super::consent::forget(self.dir().path());
        let deadline = Instant::now() + CLIENT_START;
        let mut last = String::new();
        let mut since = Instant::now();
        while Instant::now() < deadline {
            if !terminal::session_alive(self).await {
                return Ready::No;
            }
            let screen =
                terminal::run(self, &["capture-pane", "-p", "-t", terminal::SESSION], None)
                    .await
                    .map(|b| String::from_utf8_lossy(&b).trim().to_owned())
                    .unwrap_or_default();
            if let Some(found) = super::consent::owner_action(self.cli.name(), &screen) {
                super::consent::remember(self.dir().path(), Some(found));
                return Ready::Yes;
            }
            if screen != last {
                last = screen;
                since = Instant::now();
            } else if !last.is_empty() && since.elapsed() >= STILL {
                return Ready::Yes;
            }
            tokio::time::sleep(POLL).await;
        }
        if terminal::session_alive(self).await {
            super::consent::not_ready(self.dir().path(), &last);
            return Ready::Yes;
        }
        Ready::No
    }

    #[cfg(test)]
    /// Process id of the CLI in the lane's pane (what a viewer sees, and what does the work).
    pub(super) async fn pid(&self) -> Option<u32> {
        let out = terminal::run(
            self,
            &[
                "display-message",
                "-p",
                "-t",
                terminal::SESSION,
                "#{pane_pid}",
            ],
            None,
        )
        .await?;
        String::from_utf8_lossy(&out).trim().parse().ok()
    }

    pub(super) async fn alive(&self) -> bool {
        !self.revoked() && terminal::session_alive(self).await
    }

    /// Closes the lane: the CLI process and its tmux server end. Work in flight is lost.
    pub(super) async fn stop(&self) {
        self.revoked.store(true, Ordering::SeqCst);
        // O5: the lane's gateway token is refused from now on, before its CLI is even ended.
        if let Some(gateway) = &self.gateway {
            gateway.stop();
        }
        self.life.send_replace(true);
        // F70: a CLI that did not end could still write what is removed here: its file then stays for the start.
        if terminal::kill_server(self).await {
            // The socket is the next line's from now on: letting this one go later (`Drop`) kills nothing.
            self.started.store(false, Ordering::SeqCst);
            if self.spent.load(Ordering::SeqCst) {
                let home = (&self.home_dir, self.home_rel.as_path());
                frame::sweep(&self.work, &self.own, &[home], None);
            }
        }
        // Liza B: the turn in the task's copy ended with the lane; task-copies takes its mark away, that
        // turn's own (H2). N4: the lane is revoked and its CLI killed before, so no turn of it runs on
        // unmarked; with the token no other turn's mark goes with it.
        self.end_mark().await;
    }

    /// H2: task-copies ends the mark of the turn this lane goes on under (its token now).
    async fn end_mark(&self) {
        let Some(token) = self.task_token() else {
            return;
        };
        if let Some(LaneTask { task, way, .. }) = &self.task_copies {
            self.end_token(way.copies.call, task, token).await;
        }
    }

    async fn end_token(&self, call: task_copy::Call, task: &str, token: String) {
        let (agent, task) = (self.agent.clone(), task.to_owned());
        let _ =
            tokio::task::spawn_blocking(move || task_copy::end_turn(call, &agent, &task, &token))
                .await;
    }

    /// H2: the token of the turn this lane goes on under, when it works in a task's copy.
    fn task_token(&self) -> Option<String> {
        let t = self.task_copies.as_ref()?;
        t.token.lock().ok().map(|token| token.clone())
    }

    /// H2b: a turn goes on in this live lane under its own new token: the lane takes it first, and only
    /// then the mark of its earlier turn ends (never the new one).
    async fn adopt(&self, token: String) {
        let Some(LaneTask {
            task,
            token: held,
            way,
        }) = &self.task_copies
        else {
            return;
        };
        let earlier = match held.lock() {
            Ok(mut held) if *held != token => Some(std::mem::replace(&mut *held, token)),
            _ => None,
        };
        if let Some(earlier) = earlier {
            self.end_token(way.copies.call, task, earlier).await;
        }
    }

    /// Decision B: the branch of the task's clone handed in to task-copies as a bundle made inside the
    /// lane's proven boundary ([`hand_in::run`]), as the turn's answer says it (`handIn`). Never beside a
    /// turn of the CLI: while one runs (or another hand-in) it is `busy`. `None` for a lane that works in
    /// no task's copy.
    async fn hand_in(&self, confine: hand_in::Confine) -> Option<Value> {
        let copy = self.copy.as_ref()?;
        let LaneTask { task, way, .. } = self.task_copies.as_ref()?;
        let Ok(_turn) = self.turn.try_lock() else {
            return Some(hand_in::answer(Err("busy")));
        };
        let done = hand_in::run(
            copy,
            &self.sockets,
            hand_in::HOME,
            &self.agent,
            task,
            &way.copies,
            confine,
        );
        Some(hand_in::answer(done.await))
    }

    fn journal_path(&self) -> Option<PathBuf> {
        if let Some(p) = self.journal.lock().ok()?.clone() {
            return Some(p);
        }
        let found = match self.cli {
            // The folder name is the CLI's own encoding of its working directory: look the
            // session id up instead of re-deriving that encoding.
            Cli::Claude => {
                let name = format!("{}.jsonl", self.session);
                let projects = self.home_rel.join("projects");
                self.home_dir
                    .list(&projects)
                    .ok()?
                    .into_iter()
                    .map(|d| projects.join(d.name).join(&name))
                    .find(|p| self.home_dir.stat(p).is_ok_and(|m| m.is_file()))?
            }
            // These CLIs name their own session: it is the new journal that holds our message.
            Cli::Kimi => self.locate("sessions", Some("wire.jsonl"))?,
            Cli::Antigravity => {
                let path = self.agy_locate()?;
                self.remember_agy(&path);
                path
            }
            // OpenCode keeps no journal file of ours: its answer comes from `export`.
            Cli::OpenCode => return None,
        };
        *self.journal.lock().ok()? = Some(found.clone());
        Some(found)
    }

    /// A `.jsonl` file under `root` written since the lane started that holds the message being
    /// asked (its first line, as JSON text).
    fn locate(&self, root: &str, name: Option<&str>) -> Option<PathBuf> {
        let needle = self.needle.lock().ok()?.clone()?;
        let home = &self.home_dir;
        let mut stack = vec![(self.home_rel.join(root), 0u8)];
        while let Some((dir, depth)) = stack.pop() {
            for entry in home.list(&dir).ok()? {
                let path = dir.join(&entry.name);
                let meta = home.stat(&path).ok()?;
                if meta.kind == Kind::Dir && depth < 8 {
                    stack.push((path, depth + 1));
                } else if meta.is_file()
                    && path.extension().is_some_and(|e| e == "jsonl")
                    && name.is_none_or(|n| path.file_name().is_some_and(|f| f == n))
                    && meta.modified.is_some_and(|m| m >= self.since)
                    && meta.len < CAP as u64
                    && home
                        .read_to_string(&path)
                        .is_ok_and(|t| t.contains(&needle))
                {
                    return Some(path);
                }
            }
        }
        None
    }

    /// Antigravity's conversation journals of this home with their length now. One that cannot be read is passed
    /// over: it must not hide the others.
    fn agy_journals(&self) -> Vec<(PathBuf, u64)> {
        let brain = self.home_rel.join(antigravity_journal::BRAIN);
        if let Some(id) = self.agy_conversation() {
            let path = brain.join(id).join(antigravity_journal::FULL);
            let Ok(meta) = self.home_dir.stat(&path) else {
                return vec![];
            };
            return vec![(path, meta.len)];
        }
        let Ok(conversations) = self.home_dir.list(&brain) else {
            return vec![];
        };
        conversations
            .into_iter()
            .filter_map(|c| {
                let path = brain.join(c.name).join(antigravity_journal::FULL);
                let meta = self.home_dir.stat(&path).ok()?;
                meta.is_file().then_some((path, meta.len))
            })
            .collect()
    }

    /// Before the paste: the journal of the turn before is forgotten and what every journal holds now is noted,
    /// so only what is written after this counts as the turn of this letter.
    fn agy_begin(&self, letter: &str) {
        let turn =
            antigravity_journal::Turn::new(letter, self.agy_journals().into_iter().collect());
        *self.agy.lock().unwrap_or_else(|e| e.into_inner()) = turn;
        *self.journal.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// The conversation that took the letter being asked.
    fn agy_locate(&self) -> Option<PathBuf> {
        let journals = self.agy_journals();
        let turn = self.agy.lock().ok()?;
        let mut matches = journals.into_iter().map(|(path, _)| path).filter(|path| {
            let mut new = Vec::new();
            self.home_dir.open_read(path).is_ok_and(|mut f| {
                f.seek(SeekFrom::Start(turn.before(path))).is_ok()
                    && f.take(CAP as u64).read_to_end(&mut new).is_ok()
            }) && turn.held_by(&String::from_utf8_lossy(&new))
        });
        let found = matches.next()?;
        matches.next().is_none().then_some(found)
    }

    fn journal_len(&self) -> u64 {
        self.journal_path()
            .and_then(|p| self.home_dir.stat(p).ok())
            .map_or(0, |m| m.len)
    }

    /// Complete records after `from` and the offset after the last complete line.
    fn read_from(&self, from: u64) -> (Vec<Record>, u64) {
        let Some(path) = self.journal_path() else {
            return (vec![], from);
        };
        // Antigravity's journal may be found only now: nothing from before the letter is read.
        let from = match self.cli {
            Cli::Antigravity => from.max(
                self.agy
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .before(&path),
            ),
            _ => from,
        };
        let Ok(mut f) = self.home_dir.open_read(path) else {
            return (vec![], from);
        };
        if f.seek(SeekFrom::Start(from)).is_err() {
            return (vec![], from);
        }
        let mut buf = Vec::new();
        if (&mut f).take(CAP as u64).read_to_end(&mut buf).is_err() {
            return (vec![], from);
        }
        // A line longer than one read is taken whole, else it is never passed.
        if !buf.contains(&b'\n') && BufReader::new(f).read_until(b'\n', &mut buf).is_err() {
            return (vec![], from);
        }
        let Some(end) = buf.iter().rposition(|b| *b == b'\n') else {
            return (vec![], from);
        };
        let lines: Vec<&str> = buf[..end]
            .split(|b| *b == b'\n')
            .filter_map(|l| std::str::from_utf8(l).ok())
            .collect();
        if self.cli == Cli::Claude
            && let Some(model) = lines
                .iter()
                .rev()
                .find_map(|l| runtime_facts::claude_model(l))
        {
            let mut seen = self.seen_model.lock().unwrap_or_else(|e| e.into_inner());
            // The time it was first named under this model, so a re-read does not move it.
            if seen.as_ref().is_none_or(|(m, _)| *m != model) {
                *seen = Some((model, facts_cache::now_ms()));
            }
        }
        let records: Vec<Record> = match self.cli {
            Cli::Claude => lines.into_iter().filter_map(claude_record).collect(),
            Cli::Kimi => lines.into_iter().filter_map(kimi_record).collect(),
            Cli::Antigravity => self
                .agy
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .records(&lines),
            Cli::OpenCode => vec![],
        };
        (records, from + end as u64 + 1)
    }

    /// Waits until a reply that an earlier request abandoned has ended in the journal.
    async fn settle(&self) -> Result<(), String> {
        let Some(from) = *self.abandoned.lock().map_err(|_| BROKEN)? else {
            return Ok(());
        };
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut offset = from;
        let mut all: Vec<Record> = Vec::new();
        let mut last_change = Instant::now();
        loop {
            let (records, next) = self.read_from(offset);
            if next != offset {
                offset = next;
                all.extend(records);
                last_change = Instant::now();
            }
            if over(&all, last_change.elapsed()) {
                *self.abandoned.lock().map_err(|_| BROKEN)? = None;
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(BUSY.into());
            }
            tokio::time::sleep(POLL).await;
        }
    }

    /// Puts `text` into the CLI's input as one bracketed paste, with no Enter.
    async fn insert(&self, text: &str) -> Result<(), String> {
        let buffer = format!("hh-{}", &self.session[..8]);
        let ok = terminal::run(
            self,
            &["load-buffer", "-b", &buffer, "-"],
            Some(text.as_bytes()),
        )
        .await
        .is_some();
        // -p: bracketed paste, so the TUI takes newlines as text; -r: keep them as line feeds (tmux
        // would turn them into carriage returns); -d: drop the buffer afterwards. First the pane
        // leaves any mode of tmux: tmux 3.6a held a paste in a mode (F66).
        let ok = ok
            && terminal::run(
                self,
                &[
                    "copy-mode",
                    "-q",
                    "-t",
                    terminal::SESSION,
                    ";",
                    "paste-buffer",
                    "-p",
                    "-r",
                    "-d",
                    "-b",
                    &buffer,
                    "-t",
                    terminal::SESSION,
                ],
                None,
            )
            .await
            .is_some();
        if !ok {
            return Err(self.failed("the message was not pasted"));
        }
        Ok(())
    }

    async fn paste(&self, text: &str) -> Result<(), String> {
        self.insert(text).await?;
        tokio::time::sleep(SETTLE).await;
        // Enter as the pane's own byte, not `send-keys` through a read-only view (F66).
        terminal::keys(self, b"\r")
            .await
            .map_err(|why| self.failed(&format!("Enter did not go: {why}")))
    }

    /// How many pictures the CLI's screen shows as attached.
    async fn pictures_shown(&self) -> usize {
        terminal::run(self, &["capture-pane", "-p", "-t", terminal::SESSION], None)
            .await
            .map_or(0, |screen| {
                String::from_utf8_lossy(&screen).matches("[Image #").count()
            })
    }

    /// F70: writes the picture and pastes its path alone, which is how the CLI takes a file as a picture;
    /// returns once the screen shows one more. From here on the line is this turn's alone, however it ends.
    async fn attach(&self, png: &[u8]) -> Result<(), String> {
        self.spent.store(true, Ordering::SeqCst);
        let path = frame::put(&self.work, &self.session, png)
            .map_err(|_| self.failed("the picture was not written"))?;
        let before = self.pictures_shown().await;
        self.insert(&path.to_string_lossy()).await?;
        let deadline = Instant::now() + ATTACH;
        while self.pictures_shown().await <= before {
            if pause::is_paused() {
                return Err(PAUSED.into());
            }
            if Instant::now() >= deadline {
                return Err(self.failed("the CLI did not attach the picture"));
            }
            tokio::time::sleep(POLL).await;
        }
        Ok(())
    }

    /// F45: the limits the status line was told with the last answer; only a Claude lane in a container has one.
    pub(super) fn limits(&self) -> Option<Value> {
        super::usage::told(&self.sockets, chrono::Utc::now().timestamp())
    }
    /// The folder the CLI works in (MEDIA copies the files of a letter here).
    pub(super) fn work_dir(&self) -> &Dir {
        &self.work
    }

    /// Why the turn that just failed is the owner's to act on; told once.
    pub(super) fn failure(&self) -> Option<failure::Reason> {
        self.why.lock().ok().and_then(|mut why| why.take())
    }

    /// What the turn that just failed left ([`Since`]); told once.
    pub(super) fn left(&self) -> Option<Since> {
        self.left.lock().ok().and_then(|mut left| left.take())
    }

    fn note(&self, reason: Option<failure::Reason>) {
        if let Ok(mut why) = self.why.lock() {
            *why = reason;
        }
    }

    /// [`NativeLane::ask_with`] with no picture, for tests.
    #[cfg(test)]
    pub(super) async fn ask(&self, text: &str) -> Result<String, String> {
        self.ask_with(text, None).await
    }

    /// [`Self::ask_marked`] with nothing to mark, for tests.
    #[cfg(test)]
    pub(super) async fn ask_with(
        &self,
        text: &str,
        picture: Option<&[u8]>,
    ) -> Result<String, String> {
        self.ask_marked(text, picture, &mut |_| Ok(())).await
    }

    /// Hands one work message to the TUI and returns the reply the CLI wrote to its journal.
    /// The model is asked once, by the lane's own CLI; nothing here re-asks it.
    /// With a picture of a phone's screen (F70) the CLI is given the picture first, then the message. A line that
    /// was given one serves that turn alone ([`Lanes::one_turn`]).
    /// `sent` is called once nothing but the paste is left, with where the answer will be written when the CLI's
    /// journal tells it ([`Trace`]); on its `Err` nothing is pasted.
    pub(super) async fn ask_marked(
        &self,
        text: &str,
        picture: Option<&[u8]>,
        sent: &mut Sent<'_>,
    ) -> Result<String, String> {
        // F54: while the CLI waits for the owner's decision nothing is pasted into its screen.
        if let Some(kind) = super::consent::seen(self, self.cli.name(), true).await {
            return Err(super::consent::refusal(kind));
        }
        let result = self.turn_of(text, picture, sent).await;
        // The operations watch hears of a turn that failed, and of one that worked again. A busy
        // lane and a pause are neither.
        match &result {
            Ok(_) => activity::report(Source::Terminal, &self.agent, State::Recovered),
            Err(e) if e == BUSY || e == PAUSED => {}
            Err(_) => activity::report(Source::Terminal, &self.agent, State::Failure),
        }
        result
    }

    async fn turn_of(
        &self,
        text: &str,
        picture: Option<&[u8]>,
        sent: &mut Sent<'_>,
    ) -> Result<String, String> {
        let Ok(_turn) = self.turn.try_lock() else {
            return Err(BUSY.into());
        };
        self.note(None);
        self.left();
        if self.revoked() || !terminal::session_alive(self).await {
            return Err(self.cli.says(Said::Missing));
        }
        // F07/F66: OpenCode's turn goes through the lane's own gateway; its answer comes from `export`.
        if self.cli == Cli::OpenCode {
            sent(None)?;
            return self.opencode_turn(text).await;
        }
        self.settle().await?;
        self.busy.store(true, Ordering::SeqCst);
        let _busy = Busy(&self.busy);
        self.touch();
        // Antigravity names its conversation itself and its home serves several agents: the turn is found by the
        // whole letter in what is written after this moment, so no journal is chosen before the paste.
        if self.cli == Cli::Claude {
            super::usage::forget_told(&self.sockets);
        }
        let start = match self.cli {
            Cli::Antigravity => {
                self.agy_begin(text);
                0
            }
            _ => {
                self.remember_needle(text);
                self.journal_len()
            }
        };
        let mut abandon = Abandon {
            lane: self,
            from: start,
            armed: true,
        };
        if let Some(png) = picture {
            self.attach(png).await?;
        }
        let marked = sent((self.cli == Cli::Claude).then(|| Trace {
            session: self.session.clone(),
            offset: start,
            own: self.autonomy.is_some(),
        }));
        if let Err(error) = marked {
            // Nothing was pasted: no reply is to be waited for.
            abandon.armed = false;
            return Err(error);
        }
        match picture {
            // The message starts its own line after the attached picture.
            Some(_) => self.paste(&format!("\n{text}")).await?,
            None => self.paste(text).await?,
        }
        let reply = self.read_reply(start, &mut abandon).await;
        if reply.is_err() && self.cli == Cli::Claude {
            let since = self.since(start);
            if let Ok(mut held) = self.left.lock() {
                *held = Some(since);
            }
        }
        reply
    }

    /// F45: what the journal got from `start` on. No journal: the CLI recorded nothing. One that cannot be
    /// read may hold work.
    fn since(&self, start: u64) -> Since {
        let mut since = Since {
            worked: false,
            until: None,
        };
        let Some(path) = self.journal_path() else {
            return since;
        };
        let mut bytes = Vec::new();
        let read = self.home_dir.open_read(path).and_then(|mut file| {
            file.seek(SeekFrom::Start(start))?;
            // One byte more than is read through, to tell that there is more.
            file.take(CAP as u64 + 1).read_to_end(&mut bytes)
        });
        match read {
            Ok(_) => since = since_in(&bytes, chrono::Utc::now().timestamp()),
            Err(_) => since.worked = true,
        }
        since
    }

    /// F07/F66 (after G1, the captain's decisions): one turn of an OpenCode lane in a task's copy. A turn
    /// is opened on the lane's own gateway (its answer, and a new session's title on its first turn only:
    /// F65 L1), the
    /// message is pasted into the TUI, and the answer is the session's last completed answer as `export`
    /// shows it, new for this turn (its id is not the one before the paste). `session list` (the session's
    /// id, once the first turn made it) and `export` run through the copy's entry with the TUI's variables
    /// (O2). The model is the gateway's: a turn whose upstream did not answer with success fails, so does
    /// a failed answer. A pause interrupts the TUI and cancels the upstream request.
    async fn opencode_turn(&self, text: &str) -> Result<String, String> {
        let (Some(gateway), Some(copy)) = (self.gateway.as_ref(), self.copy.as_ref()) else {
            return Err(OPENCODE_NOT_WIRED.into());
        };
        self.busy.store(true, Ordering::SeqCst);
        let _busy = Busy(&self.busy);
        self.touch();
        let known = self.opencode_session.lock().map_err(|_| BROKEN)?.clone();
        // F65 L1: only a new session's first turn (no session known yet) may ask for its title too.
        let first = known.is_none();
        let result = self.opencode_turn_in(gateway, copy, text, known).await;
        // F65 L1 (the edge): after any end of a first turn (answered, failed, paused, timed out), its
        // session is read once more, so a later turn is not a first one. Unread, the next turn still
        // admits two: OpenCode would ask for the title then, and its refusal would leave the lane
        // without an answer for good.
        if first
            && self
                .opencode_session
                .lock()
                .is_ok_and(|session| session.is_none())
            && let Some(id) = self
                .opencode_run(opencode::session_line(copy, &self.bin))
                .await
                .and_then(|list| opencode::session_of(&list))
            && let Ok(mut session) = self.opencode_session.lock()
        {
            session.get_or_insert(id);
        }
        result
    }

    /// The turn itself, its gateway's turn open from the paste to the answer (or its end).
    async fn opencode_turn_in(
        &self,
        gateway: &LaneGateway,
        copy: &Lent,
        text: &str,
        known: Option<String>,
    ) -> Result<String, String> {
        let first = known.is_none();
        let before = match known {
            Some(id) => {
                let export = self
                    .opencode_run(opencode::export_line(copy, &self.bin, &id))
                    .await
                    .ok_or_else(|| self.failed("OpenCode's session could not be read"))?;
                opencode_answer(&export).map(|(id, _)| id)
            }
            None => None,
        };
        let turn = LaneTurn {
            gateway,
            cancel: gateway.begin_turn(first),
            open: true,
        };
        self.paste(text).await?;
        loop {
            if pause::is_paused() {
                turn.cancel.send_replace(true);
                let _ = terminal::keys(self, b"\x1b").await;
                return Err(PAUSED.into());
            }
            if self.revoked() || !terminal::session_alive(self).await {
                return Err(self.failed("the lane ended or its tmux session is gone"));
            }
            // The status the gateway saw names the reason of a failure, whatever OpenCode wrote of it.
            match self.opencode_reply(copy, before.as_deref()).await {
                Ok(None) => {}
                Err(error) => {
                    self.note(failure::Reason::of(turn.end()));
                    return Err(error);
                }
                Ok(Some(reply)) => {
                    let status = turn.end();
                    if !(200..300).contains(&status) {
                        self.note(failure::Reason::of(status));
                        return Err(self
                            .failed("the model's answer did not come through the lane's gateway"));
                    }
                    self.touch();
                    return Ok(reply);
                }
            }
            tokio::time::sleep(OPENCODE_POLL).await;
        }
    }

    /// The answer of this turn once `export` shows it completed: `None` while there is none new (or the
    /// session is not known yet), an error when it failed.
    async fn opencode_reply(
        &self,
        copy: &Lent,
        before: Option<&str>,
    ) -> Result<Option<String>, String> {
        let known = self.opencode_session.lock().map_err(|_| BROKEN)?.clone();
        let id = match known {
            Some(id) => id,
            None => {
                let Some(list) = self
                    .opencode_run(opencode::session_line(copy, &self.bin))
                    .await
                else {
                    return Ok(None);
                };
                let Some(id) = opencode::session_of(&list) else {
                    return Ok(None);
                };
                *self.opencode_session.lock().map_err(|_| BROKEN)? = Some(id.clone());
                id
            }
        };
        let Some(export) = self
            .opencode_run(opencode::export_line(copy, &self.bin, &id))
            .await
        else {
            return Ok(None);
        };
        match opencode_answer(&export) {
            Some((answer, failed_answer)) if Some(answer.as_str()) != before => {
                if failed_answer {
                    return Err(self.failed("OpenCode's answer failed"));
                }
                let seen = opencode::model_of(&export).map(|model| (model, facts_cache::now_ms()));
                *self.seen_model.lock().unwrap_or_else(|e| e.into_inner()) = seen;
                Ok(opencode::reply_of(&export))
            }
            _ => Ok(None),
        }
    }

    /// Runs one line of OpenCode beside the TUI (`session list`, `export`): through the copy's entry, its
    /// variables exactly the TUI's, nothing on stdin; its stdout when it ends well in time.
    async fn opencode_run(
        &self,
        line: std::io::Result<Vec<std::ffi::OsString>>,
    ) -> Option<Vec<u8>> {
        let line = line.ok()?;
        let (program, args) = line.split_first()?;
        let mut cmd = tokio::process::Command::new(program);
        cmd.args(args)
            .env_clear()
            .envs(self.env())
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true);
        let out = tokio::time::timeout(OPENCODE_RUN, cmd.output())
            .await
            .ok()?
            .ok()?;
        out.status.success().then_some(out.stdout)
    }

    /// A test build's account of a message the CLI did not take (F66 on the captain's Mac): what
    /// tmux says of the pane and its clients, the end of the screen, and the last bytes a stand-in
    /// CLI of the tests read (it keeps them in `keys` in its home).
    #[cfg(test)]
    async fn explain(&self) -> String {
        let say = |out: Option<Vec<u8>>| {
            out.map_or("(tmux failed)".to_owned(), |o| {
                String::from_utf8_lossy(&o).trim_end().replace('\n', "; ")
            })
        };
        let pane = terminal::run(
            self,
            &[
                "display-message",
                "-p",
                "-t",
                terminal::SESSION,
                "mode=#{pane_in_mode}:#{pane_mode} input_off=#{pane_input_off} dead=#{pane_dead} \
                 alternate=#{alternate_on} size=#{window_width}x#{window_height} \
                 attached=#{session_attached}",
            ],
            None,
        )
        .await;
        let clients = terminal::run(
            self,
            &[
                "list-clients",
                "-F",
                "#{client_name} readonly=#{client_readonly} control=#{client_control_mode}",
            ],
            None,
        )
        .await;
        let buffers = terminal::run(self, &["list-buffers", "-F", "#{buffer_name}"], None).await;
        let screen =
            terminal::run(self, &["capture-pane", "-p", "-t", terminal::SESSION], None).await;
        let read = std::fs::read(self.home.join("keys")).map_or("(none)".to_owned(), |k| {
            format!(
                "{:?}",
                String::from_utf8_lossy(&k[k.len().saturating_sub(160)..])
            )
        });
        format!(
            "lane turn: pane {}\n  clients: {}\n  buffers: {}\n  screen: {}\n  the stand-in read last: {read}",
            say(pane),
            say(clients),
            say(buffers),
            say(screen)
        )
    }

    /// The start of the message being asked, to find a journal that is named by the CLI itself.
    fn remember_needle(&self, text: &str) {
        let Ok(mut n) = self.needle.lock() else {
            return;
        };
        let line = text
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or_default();
        let snippet: String = line.chars().take(60).collect();
        let quoted = serde_json::to_string(&snippet).unwrap_or_default();
        *n = Some(quoted.trim_matches('"').to_owned());
    }

    /// Follows the CLI's journal from `start` until the reply is complete. A reply that ends the
    /// wait (done, or given up on) disarms `abandon`; one cut short leaves it armed.
    async fn read_reply(&self, start: u64, abandon: &mut Abandon<'_>) -> Result<String, String> {
        let began = Instant::now();
        let mut offset = start;
        let mut all: Vec<Record> = Vec::new();
        let mut last_change = Instant::now();
        loop {
            let (records, next) = self.read_from(offset);
            if next != offset {
                offset = next;
                all.extend(records);
                last_change = Instant::now();
            }
            let progress = fold(&all);
            if let Some(mut result) = ripe(&progress, last_change.elapsed()) {
                abandon.armed = false;
                self.touch();
                if self.cli == Cli::Antigravity && result.is_ok() {
                    // Its step may be written once more, longer: the turn is read once again, after a moment.
                    tokio::time::sleep(SETTLE).await;
                    if let Some(Record::Assistant { text, .. }) = self.read_from(0).0.pop() {
                        result = Ok(text.trim().to_owned());
                    }
                }
                return result.map_err(|what| {
                    self.note((what == Said::Limit).then_some(failure::Reason::Limit));
                    self.cli.says(what)
                });
            }
            if progress == Progress::Waiting && began.elapsed() >= ACCEPT {
                abandon.armed = false;
                #[cfg(test)]
                eprintln!("{}", self.explain().await);
                return Err(self.failed("the CLI took no message in 45 s"));
            }
            if pause::is_paused() {
                // Interrupt the CLI; the reply is abandoned and the next message waits for it.
                let _ = terminal::keys(self, b"\x1b").await;
                return match self.after_interrupt(offset, all).await {
                    Some(reply) => {
                        abandon.armed = false;
                        Ok(reply)
                    }
                    None => Err(PAUSED.into()),
                };
            }
            if self.revoked() || !terminal::session_alive(self).await {
                return Err(self.failed("the lane ended or its tmux session is gone"));
            }
            self.touch();
            tokio::time::sleep(POLL).await;
        }
    }

    /// The reply may have been finished just before the interrupt: a finished reply is returned so the
    /// caller keeps it under the letter's request id, and a repeat after the resume does not pay again.
    /// A final stop is given its quiet first ([`ripe`]); an unfinished reply gives `None` at once.
    async fn after_interrupt(&self, mut offset: u64, mut all: Vec<Record>) -> Option<String> {
        let mut last_change = Instant::now();
        let deadline = last_change + INTERRUPTED;
        while Instant::now() < deadline {
            tokio::time::sleep(POLL).await;
            let (records, next) = self.read_from(offset);
            if next != offset {
                offset = next;
                all.extend(records);
                last_change = Instant::now();
            }
            let progress = fold(&all);
            let stopped = matches!(
                progress,
                Progress::Done(_)
                    | Progress::Writing {
                        tail: Tail::Stopped { .. },
                        ..
                    }
            );
            match ripe(&progress, last_change.elapsed()) {
                Some(Ok(reply)) if stopped => return Some(reply),
                None if stopped => {}
                _ => return None,
            }
        }
        None
    }

    /// The lane's failure as the caller is told it: its client gave no answer, in that client's name (F66), never
    /// the cause. A test build prints the cause beside it (F66 on the captain's Mac: which step of a turn failed).
    fn failed(&self, why: &str) -> String {
        #[cfg(test)]
        eprintln!("lane turn failed: {why}");
        let _ = why;
        self.cli.says(Said::Failed)
    }
}

/// Clears the lane's busy flag however the turn ends.
/// An OpenCode lane's turn open on its gateway: ended (and its requests cancelled) when it is over, however
/// it ends.
struct LaneTurn<'a> {
    gateway: &'a LaneGateway,
    cancel: tokio::sync::watch::Sender<bool>,
    open: bool,
}
impl LaneTurn<'_> {
    /// The upstream's status of the turn.
    fn end(mut self) -> u16 {
        self.open = false;
        self.cancel.send_replace(true);
        self.gateway.end_turn()
    }
}
impl Drop for LaneTurn<'_> {
    fn drop(&mut self) {
        if self.open {
            self.cancel.send_replace(true);
            self.gateway.end_turn();
        }
    }
}

/// The last answer of an OpenCode session's export: its id, and whether it failed.
fn opencode_answer(export: &[u8]) -> Option<(String, bool)> {
    let doc: Value = serde_json::from_slice(export).ok()?;
    let last = doc["messages"]
        .as_array()?
        .iter()
        .rev()
        .find(|m| m["info"]["role"] == "assistant")?;
    let id = last["info"]["id"].as_str()?.to_owned();
    Some((id, !last["info"]["error"].is_null()))
}

struct Busy<'a>(&'a AtomicBool);
impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// A request that ended early (dropped, paused, timed out) leaves its reply running in the TUI.
struct Abandon<'a> {
    lane: &'a NativeLane,
    from: u64,
    armed: bool,
}
impl Drop for Abandon<'_> {
    fn drop(&mut self) {
        if self.armed
            && let Ok(mut a) = self.lane.abandoned.lock()
        {
            *a = Some(self.from);
        }
    }
}

/// A turn of a lane that is dropped before it is over leaves the CLI working: Esc stops it, as a pause does.
/// Only the drop of the turn's own future comes here, never a turn that returned.
pub(super) struct Cut(Option<Arc<NativeLane>>);
impl Cut {
    pub(super) fn new(lane: &Arc<NativeLane>) -> Self {
        Self(Some(lane.clone()))
    }
    /// The turn returned: there is nothing to stop.
    pub(super) fn over(mut self) {
        self.0 = None;
    }
}
impl Drop for Cut {
    fn drop(&mut self) {
        if let Some(lane) = self.0.take()
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            runtime.spawn(async move {
                let _ = terminal::keys(&*lane, b"\x1b").await;
            });
        }
    }
}

/// Why a lane is not there any more; a viewer is told the truth, never a stale screen.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum End {
    /// The profile changed, was removed, signed in again or forgotten.
    Revoked,
    /// The lane ended by itself (idle, CLI exited).
    Stopped,
    /// The CLI is not installed or shows its sign-in screen.
    Unavailable,
}

pub(super) enum Status {
    /// No work has started a lane.
    None,
    Live(Arc<NativeLane>),
    Ended(End),
}

type Key = (String, String, Cli, Option<String>);

/// Where the crew record is read for the assignment of an agent: by default anew on every call, as the
/// server's own `Bridge.crew` does.
type CrewOf = Arc<dyn Fn() -> Option<Value> + Send + Sync>;

/// O5: how an OpenCode lane gets a gateway of its own (`None`: the profile is not connected).
type GatewayOf = Pin<Box<dyn Future<Output = Option<LaneGateway>> + Send>>;
type Gateways = Arc<dyn Fn(&Target, &str) -> GatewayOf + Send + Sync>;

/// O5: the lane's gateway from the slice's runtime, over the profile's sealed endpoint.
fn runtime_gateway(target: &Target, agent: &str) -> GatewayOf {
    let (target, agent) = (target.clone(), agent.to_owned());
    Box::pin(async move { Runtime::default().lane_gateway(&target, &agent).await.ok() })
}

/// The one start of a key's line at a time.
type Turn = Arc<tokio::sync::Mutex<()>>;

/// Lanes of this server, by (profile, employee, CLI, and the task when the lane works in its copy).
#[derive(Default, Clone)]
pub(super) struct Lanes {
    map: Arc<tokio::sync::Mutex<HashMap<Key, Arc<NativeLane>>>>,
    /// Held over the start of a key's line, so the map is only held to look and to put.
    starting: Arc<Mutex<HashMap<Key, Turn>>>,
    ended: Arc<Mutex<HashMap<Key, End>>>,
    /// The crew record the assignment is read from; `None` is the stored crew, read anew each time.
    crew: Option<CrewOf>,
    /// How task-copies is asked by a task's lane: its hand-in and the end of its turn (tests give theirs).
    copies: TaskCopies,
    /// O5: the gateways of OpenCode lanes; `None` is the slice's runtime (tests give theirs).
    gateways: Option<Gateways>,
    /// For tests: lanes that count this machine as a container.
    #[cfg(test)]
    container: bool,
}

/// Liza B (captain, 3, "when a run closes"): a chat turn that opened (and so marked) a task's copy. However
/// the turn ends — answered ([`Opening::end`]), refused, or its future dropped when the client goes before
/// the lane starts — the mark ends with it unless a live lane holds the task ([`Lanes::end_unheld`]).
pub(super) struct Opening {
    lanes: Lanes,
    /// The agent, the task and the turn's token (H2).
    opened: Option<(String, String, String)>,
    /// Seam 3: whether a line outside these lanes (a task's Codex line) holds the mark of (agent, task,
    /// token); such a mark is the line's to end.
    held: Option<HeldElsewhere>,
}

/// Seam 3: whether a line outside the lanes holds the mark of (agent, task, token).
pub(super) type HeldElsewhere = Arc<dyn Fn(&str, &str, &str) -> bool + Send + Sync>;

impl Opening {
    /// D1: the turn is about to open `task`'s copy as `agent` — held before the opening, so a future
    /// dropped during it ends the mark too. Each turn gets a fresh token, even if a live lane adopts it.
    pub(super) fn mark(&mut self, agent: &str, task: &str) -> String {
        let token = task_copy::new_token();
        self.opened = Some((agent.to_owned(), task.to_owned(), token.clone()));
        token
    }

    /// The agent and the task whose copy the turn opened.
    pub(super) fn opened(&self) -> Option<(&str, &str)> {
        self.opened
            .as_ref()
            .map(|(a, t, _)| (a.as_str(), t.as_str()))
    }

    /// The turn was answered: its mark ends now unless a live lane (or a task's Codex line) holds it.
    pub(super) async fn end(mut self) {
        if let Some((agent, task, token)) = self.opened.take() {
            if self.held.as_ref().is_some_and(|h| h(&agent, &task, &token)) {
                return;
            }
            self.lanes.end_unheld(&agent, &task, &token).await;
        }
    }
}

impl Drop for Opening {
    /// The turn's future went before its end (the client left): the same end, off this drop, on the
    /// runtime the turn ran on. Never a panic here: without a runtime the mark stays stale by boot.
    fn drop(&mut self) {
        let Some((agent, task, token)) = self.opened.take() else {
            return;
        };
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            let (lanes, held) = (self.lanes.clone(), self.held.take());
            drop(runtime.spawn(async move {
                if held.is_some_and(|h| h(&agent, &task, &token)) {
                    return;
                }
                lanes.end_unheld(&agent, &task, &token).await
            }));
        }
    }
}

/// F70: a turn that may give its line a picture ([`Lanes::one_turn`]).
pub(super) struct OneTurn {
    lanes: Lanes,
    /// The agent, the task and the turn's token; none once closing has begun.
    of: Option<(String, String, String)>,
}

impl OneTurn {
    /// Closing goes on by itself, on the runtime the turn ran on, whoever stops waiting for it.
    fn closing(&mut self) -> Option<tokio::task::JoinHandle<()>> {
        let (agent, task, token) = self.of.take()?;
        let runtime = tokio::runtime::Handle::try_current().ok()?;
        let lanes = self.lanes.clone();
        Some(runtime.spawn(async move { lanes.close_pictured(&agent, &task, &token).await }))
    }

    /// The turn is over: closes its line and waits for it.
    pub(super) async fn close(mut self) {
        if let Some(closing) = self.closing() {
            let _ = closing.await;
        }
    }
}

impl Drop for OneTurn {
    fn drop(&mut self) {
        drop(self.closing());
    }
}

/// A lane's task: the task, the token of the turn it started with (H2), and how it reaches task-copies.
struct LaneTask {
    task: String,
    /// H2b: the token of the turn the lane goes on under; a later turn in it hands it its own.
    token: Mutex<String>,
    way: TaskCopies,
}

/// How a task's lane reaches task-copies (its hand-in, the end of its turn) and where its Git runs (the
/// proven boundary; tests give theirs).
#[derive(Clone, Copy)]
pub(super) struct TaskCopies {
    copies: task_copy::Copies,
    confine: hand_in::Confine,
}

impl Default for TaskCopies {
    fn default() -> Self {
        Self {
            copies: task_copy::Copies::default(),
            confine: confined_git,
        }
    }
}

/// A lane nobody works with or looks at this long ends; one with a reply running never does.
const IDLE: Duration = Duration::from_secs(30 * 60);

impl Lanes {
    /// For tests: a crew of the test's own that can change between turns.
    #[cfg(test)]
    pub(super) fn with_crew(
        mut self,
        crew: impl Fn() -> Option<Value> + Send + Sync + 'static,
    ) -> Self {
        self.crew = Some(Arc::new(crew));
        self
    }

    /// For tests: lanes of a server that runs in a container.
    #[cfg(test)]
    pub(super) fn containerised(mut self) -> Self {
        self.container = true;
        self
    }

    fn in_container(&self) -> bool {
        #[cfg(test)]
        if self.container {
            return true;
        }
        super::super::resources().in_container()
    }

    /// For tests: lanes that ask a task-copies of the test's own.
    #[cfg(test)]
    pub(super) fn over_copies(copies: task_copy::Copies) -> Self {
        Self::over_hand_in(copies, confined_git)
    }

    /// For tests: lanes whose OpenCode lanes get their gateways from `of` (a test upstream of the test's own).
    #[cfg(test)]
    pub(super) fn over_gateways<F, G>(of: Arc<F>) -> Self
    where
        F: Fn(&Target, &str) -> G + Send + Sync + 'static,
        G: Future<Output = Option<LaneGateway>> + Send + 'static,
    {
        Self {
            gateways: Some(Arc::new(move |target: &Target, agent: &str| -> GatewayOf {
                Box::pin(of(target, agent))
            })),
            ..Self::default()
        }
    }

    /// For tests: lanes that ask a task-copies of the test's own and run Git within a boundary of theirs.
    #[cfg(test)]
    pub(super) fn over_hand_in(copies: task_copy::Copies, confine: hand_in::Confine) -> Self {
        Self {
            copies: TaskCopies { copies, confine },
            ..Self::default()
        }
    }

    /// Whoever holds it is the only one that starts, keeps or replaces the line of `key`.
    fn turn_of(&self, key: &Key) -> Turn {
        let mut starting = self.starting.lock().unwrap_or_else(|e| e.into_inner());
        // The keys nobody holds any more go here, however their start ended.
        starting.retain(|_, turn| Arc::strong_count(turn) > 1);
        starting.entry(key.clone()).or_default().clone()
    }

    /// The turn of `key` if nobody has it: held while its line is ended for being idle, so a new start on
    /// the same socket waits until the old one is gone.
    fn hold(&self, key: &Key) -> Option<tokio::sync::OwnedMutexGuard<()>> {
        self.turn_of(key).try_lock_owned().ok()
    }

    /// Waits for the lines `pick` names that are being started now, so what looks for a line or ends it
    /// does not miss one.
    async fn started(&self, pick: impl Fn(&Key) -> bool) {
        let turns: Vec<Turn> = {
            let starting = self.starting.lock().unwrap_or_else(|e| e.into_inner());
            let picked = starting.iter().filter(|(key, _)| pick(key));
            picked.map(|(_, turn)| turn.clone()).collect()
        };
        for turn in turns {
            drop(turn.lock().await);
        }
    }

    /// The live lane of `agent` that works in `task`'s copy, whatever its profile.
    async fn task_lane(&self, agent: &str, task: &str) -> Option<Arc<NativeLane>> {
        self.started(|(_, a, _, t)| a == agent && t.as_deref() == Some(task))
            .await;
        let map = self.map.lock().await;
        map.iter()
            .find(|((_, a, _, t), lane)| {
                a == agent && t.as_deref() == Some(task) && !lane.revoked()
            })
            .map(|(_, lane)| lane.clone())
    }

    /// Decision B: the hand-in of `agent`'s lane on `task` after its work turn (`handIn`); `None` when no
    /// lane works in the task's copy.
    pub(super) async fn hand_in(&self, agent: &str, task: &str) -> Option<Value> {
        let lane = self.task_lane(agent, task).await?;
        lane.hand_in(self.git_of()).await
    }

    /// The task-copies the lanes ask, for a hand-in outside a lane (a Codex line's).
    pub(super) fn copies(&self) -> task_copy::Copies {
        self.copies.copies
    }

    /// Where the hand-in's Git runs for `agent`, asked anew each time. A Docker installation is the
    /// workspace of its assigned agents, so there their Git runs as their CLI does; elsewhere inside the
    /// boundary, and without one nowhere.
    pub(super) fn git_of(&self) -> hand_in::Confine {
        // No gates inside the own ship.
        if self.in_container() {
            open_git
        } else {
            self.copies.confine
        }
    }

    /// Liza B (captain, 2): the hand-in again, never a turn of the CLI. The task's live lane hands in
    /// (`busy` while its turn runs); with none left, the copy is opened as the work turn, handed in, and
    /// that turn ends at once. What the clone holds stays whatever the answer.
    pub(super) async fn hand_in_again(&self, agent: &str, task: &str) -> Value {
        if let Some(lane) = self.task_lane(agent, task).await {
            return lane
                .hand_in(self.git_of())
                .await
                .unwrap_or_else(|| hand_in::answer(Err("no_copy")));
        }
        let (copies, confine) = (self.copies.copies, self.git_of());
        let ready = task_copy::Ready {
            task: task.to_owned(),
            agent: agent.to_owned(),
        };
        // H2: a turn of its own, whose end takes away only its own mark (never a turn starting meanwhile).
        let token = task_copy::new_token();
        let (open, at) = (copies.open, token.clone());
        let opened =
            tokio::task::spawn_blocking(move || task_copy::folder(open, &ready, &at)).await;
        let copy = match opened {
            Ok(Ok(copy)) => copy,
            Ok(Err(reason)) => return hand_in::answer(Err(reason)),
            Err(_) => return hand_in::answer(Err("copies_unavailable")),
        };
        // H1: Git's home is this hand-in's own (`hand-in-<token>`), never one of another task's.
        let done = match lanes_root() {
            Ok(root) => {
                let home = format!("{}-{token}", hand_in::HOME);
                hand_in::run(&copy, &root, &home, agent, task, &copies, confine).await
            }
            Err(_) => Err("storage"),
        };
        drop(copy);
        let (call, who, what) = (copies.call, agent.to_owned(), task.to_owned());
        let _ = tokio::task::spawn_blocking(move || task_copy::end_turn(call, &who, &what, &token))
            .await;
        hand_in::answer(done)
    }

    /// The guard of a chat turn's opening of a task's copy ([`Opening`]).
    #[cfg(test)]
    pub(super) fn opening(&self) -> Opening {
        Opening {
            lanes: self.clone(),
            opened: None,
            held: None,
        }
    }

    /// Like [`Lanes::opening`], beside lines outside these lanes that may hold the mark (`held`: the
    /// task's Codex lines, seam 3).
    pub(super) fn opening_beside(&self, held: HeldElsewhere) -> Opening {
        Opening {
            lanes: self.clone(),
            opened: None,
            held: Some(held),
        }
    }

    /// Liza B (captain, 3): a turn opened (and so marked) the task's copy; when no lane holds the task
    /// after it (refused before its lane, a lane that did not start), task-copies ends the mark now. A live
    /// lane keeps it until it stops ([`NativeLane::stop`]).
    pub(super) async fn end_unheld(&self, agent: &str, task: &str, token: &str) {
        let held = self.task_lane(agent, task).await;
        if held.is_some_and(|lane| lane.task_token().as_deref() == Some(token)) {
            return;
        }
        let call = self.copies.copies.call;
        let (agent, task, token) = (agent.to_owned(), task.to_owned(), token.to_owned());
        let _ =
            tokio::task::spawn_blocking(move || task_copy::end_turn(call, &agent, &task, &token))
                .await;
    }

    /// F70: the guard of a turn that takes a picture, held until its hand-in is done: the line that was given
    /// the picture is closed, also when the request is dropped.
    pub(super) fn one_turn(&self, agent: &str, task: &str, token: &str) -> OneTurn {
        OneTurn {
            lanes: self.clone(),
            of: Some((agent.to_owned(), task.to_owned(), token.to_owned())),
        }
    }

    /// Stops the line of the task that goes on under `token` and was given a picture; a line that took none
    /// stays.
    async fn close_pictured(&self, agent: &str, task: &str, token: &str) {
        let gone: Vec<_> = {
            let mut map = self.map.lock().await;
            let keys: Vec<_> = map
                .iter()
                .filter(|((_, a, _, t), lane)| {
                    a == agent
                        && t.as_deref() == Some(task)
                        && lane.spent.load(Ordering::SeqCst)
                        && lane.task_token().as_deref() == Some(token)
                })
                .map(|(key, _)| key.clone())
                .collect();
            keys.into_iter()
                .filter_map(|k| map.remove(&k).map(|l| (k, l)))
                .collect()
        };
        for (key, lane) in gone {
            lane.stop().await;
            self.mark(key, End::Stopped);
        }
    }

    /// F70: once at the start of the server, what turns with a picture left when it stopped within them; `homes`
    /// are the Claude profiles', `before` the time this process started.
    pub(super) fn sweep_left(homes: &[PathBuf], before: std::time::SystemTime) {
        if let Ok(root) = lanes_root() {
            frame::sweep_all(&root, homes, before);
        }
    }

    /// `None`: the crew could not be read, which is no «not assigned». No record at all assigns nobody.
    fn assigned_now(&self, profile: &str, agent: &str) -> Option<bool> {
        self.crew_now()
            .map(|crew| local_assignment(Some(&crew), profile, agent))
    }

    /// The crew record as it is now; `None` when it cannot be read.
    fn crew_now(&self) -> Option<Value> {
        match &self.crew {
            Some(of) => of(),
            None => app_platform::documents::read_records(&["shared/crew"])
                .map(|r| r.values.get("shared/crew").cloned().unwrap_or(Value::Null)),
        }
    }

    fn mark(&self, key: Key, end: End) {
        if let Ok(mut m) = self.ended.lock() {
            m.insert(key, end);
        }
    }

    /// The live lane for this work, started if there is none. A lane that runs with another
    /// model or effort than the request names keeps running as it is: a lane never restarts for
    /// a different setting while it lives, only when it has ended.
    pub(super) async fn ensure(
        &self,
        target: &Target,
        agent: &str,
        spec: Spec,
    ) -> Result<(Arc<NativeLane>, bool), String> {
        self.ensure_in(target, agent, spec, None).await
    }

    /// Like [`Lanes::ensure`]; with `task`, the lane of that task, working in its copy (F91).
    pub(super) async fn ensure_in(
        &self,
        target: &Target,
        agent: &str,
        spec: Spec,
        task: Option<TaskWork>,
    ) -> Result<(Arc<NativeLane>, bool), String> {
        let key = (
            target.id.clone(),
            agent.to_owned(),
            spec.cli,
            task.as_ref().map(|t| t.task.clone()),
        );
        let turn = self.turn_of(&key);
        let _turn = turn.lock().await;
        // Touched while the map is held: the line in hand is not idle from here on.
        let found = self
            .map
            .lock()
            .await
            .get(&key)
            .inspect(|lane| lane.touch())
            .cloned();
        if let Some(existing) = found {
            // Rule (b), F66 × F91: a task's lane serves only the folder it entered. Another folder lent
            // now (the copy moved, made again or swapped) stops it, and its saved entry line goes with it.
            let same_copy = match (&existing.copy, &task) {
                (Some(held), Some(now)) => held.identity() == now.dir.identity(),
                (held, now) => held.is_none() && now.is_none(),
            };
            // Rule (c), F66: on its own only while the assignment and the boundary hold, asked anew each turn.
            // A crew that cannot be read now leaves the line as it is.
            let keeps = existing.keeps(|| self.assigned_now(&key.0, agent) != Some(false));
            let fit = same_copy && keeps && !existing.spent.load(Ordering::SeqCst);
            if fit && existing.alive().await {
                // H2b: this turn's token is the lane's from now on; its earlier mark ends after that.
                if let Some(work) = task {
                    existing.adopt(work.token).await;
                }
                return Ok((existing, false));
            }
            self.map.lock().await.remove(&key);
            self.mark(key.clone(), End::Stopped);
            if fit {
                // It ended by itself (the CLI exited or its session is gone): not an idle end. Its mark
                // goes with it (H2b: its own token, never this turn's).
                activity::report(Source::Terminal, agent, State::Offline);
                existing.end_mark().await;
            } else {
                existing.stop().await;
            }
        }
        // F94: a downloaded client is checked again before each new lane.
        let program = match spec.cli {
            Cli::Kimi => spec
                .lead
                .first()
                .map_or_else(|| spec.bin.clone(), PathBuf::from),
            _ => spec.bin.clone(),
        };
        if !super::clients::usable(program).await {
            return Err(CHANGED_CLIENT.into());
        }
        // Lines started at the same moment each see the room free, so the limit is a soft one.
        let mut map = self.map.lock().await;
        let mut room = None;
        if map.len() >= LANES {
            let mut idle: Option<(Key, Duration, _)> = None;
            for (k, l) in map.iter() {
                if !l.busy()
                    && idle.as_ref().is_none_or(|(_, t, _)| l.idle_for() > *t)
                    && let Some(held) = self.hold(k)
                {
                    idle = Some((k.clone(), l.idle_for(), held));
                }
            }
            let Some((k, _, held)) = idle else {
                return Err(BUSY.into());
            };
            room = map.remove(&k).map(|l| (k, l, held));
        }
        drop(map);
        if let Some((k, l, _held)) = room {
            l.stop().await;
            self.mark(k, End::Stopped);
        }
        match NativeLane::start(&target.id, agent, target, spec, task, self).await {
            Ok(lane) => {
                if let Ok(mut m) = self.ended.lock() {
                    m.remove(&key);
                }
                self.map.lock().await.insert(key, lane.clone());
                activity::report(Source::Terminal, agent, State::Recovered);
                let fresh = lane.cli != Cli::Antigravity || lane.agy_conversation().is_none();
                Ok((lane, fresh))
            }
            Err(e) => {
                self.mark(key, End::Unavailable);
                activity::report(Source::Terminal, agent, State::Failure);
                Err(e)
            }
        }
    }

    #[cfg(test)]
    pub(super) async fn get(
        &self,
        profile: &str,
        agent: &str,
        cli: Cli,
    ) -> Option<Arc<NativeLane>> {
        self.map
            .lock()
            .await
            .get(&(profile.to_owned(), agent.to_owned(), cli, None))
            .cloned()
    }

    /// What a viewer is told about this work's lane.
    pub(super) async fn status(&self, profile: &str, agent: &str, cli: Cli) -> Status {
        let key = (profile.to_owned(), agent.to_owned(), cli, None);
        let found = self.map.lock().await.get(&key).cloned();
        if let Some(lane) = found {
            if lane.alive().await {
                return Status::Live(lane);
            }
            // Only the dead lane itself is removed; one a newer request replaced stays.
            let mut map = self.map.lock().await;
            if map.get(&key).is_some_and(|l| Arc::ptr_eq(l, &lane)) {
                map.remove(&key);
                self.mark(key.clone(), End::Stopped);
                activity::report(Source::Terminal, agent, State::Offline);
            }
        }
        match self.ended.lock().ok().and_then(|m| m.get(&key).copied()) {
            Some(end) => Status::Ended(end),
            None => Status::None,
        }
    }

    /// Ends lanes nobody has used for a long time, except those with a reply running.
    pub(super) async fn reap(&self) {
        let gone: Vec<_> = {
            let mut map = self.map.lock().await;
            let keys: Vec<_> = map
                .iter()
                .filter(|(_, l)| !l.busy() && l.idle_for() >= IDLE)
                .map(|(k, _)| k.clone())
                .collect();
            keys.into_iter()
                .filter_map(|k| {
                    let held = self.hold(&k)?;
                    map.remove(&k).map(|l| (k, l, held))
                })
                .collect()
        };
        for (k, lane, _held) in gone {
            lane.stop().await;
            self.mark(k, End::Stopped);
        }
    }

    /// The server stops: every line ends, all at once. A line still being started goes with the process, and
    /// the next start on its socket closes what is left of it.
    pub(super) async fn end_all(&self) {
        let mut ending = tokio::task::JoinSet::new();
        for (_, lane) in self.map.lock().await.drain() {
            ending.spawn(async move { lane.stop().await });
        }
        while ending.join_next().await.is_some() {}
    }

    /// `revoke_profile` from code that cannot await (profile changes are made synchronously).
    pub(super) fn revoke_profile_later(&self, profile: &str) {
        let (lanes, profile) = (self.clone(), profile.to_owned());
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            rt.spawn(async move { lanes.revoke_profile(&profile).await });
        }
    }

    /// The picked lanes serve no further turn. An idle one ends now; one in the middle of a turn finishes it
    /// and is replaced at its next.
    async fn retire(&self, pick: impl Fn(&Key, &NativeLane) -> bool) {
        self.revoke_where(|key, lane| {
            if !pick(key, lane) {
                return false;
            }
            lane.spent.store(true, Ordering::SeqCst);
            !lane.busy()
        })
        .await;
    }

    /// F45: after a new sign-in of a profile its lanes hold the old one.
    pub(super) async fn renew_profile(&self, profile: &str) {
        self.started(|(of, ..)| of == profile).await;
        self.retire(|(of, ..), _| of == profile).await;
    }

    /// F94: after a new version of a client, its lanes that run another file.
    pub(super) async fn renew_client(&self, cli: Cli, file: &Path) {
        self.started(|(_, _, of, _)| *of == cli).await;
        self.retire(|_, lane| lane.cli == cli && lane.program() != file)
            .await;
    }

    /// Whether the agent has a lane of this client.
    pub(super) async fn has(&self, agent: &str, cli: Cli) -> bool {
        let map = self.map.lock().await;
        map.iter()
            .any(|((_, of, ..), lane)| of == agent && lane.cli == cli)
    }

    /// The agent's running lane of this client, one on another file than `current` before the others:
    /// its file and whether a turn is in progress.
    pub(super) async fn line(
        &self,
        agent: &str,
        cli: Cli,
        current: Option<&Path>,
    ) -> Option<(PathBuf, bool)> {
        let found: Vec<_> = {
            let map = self.map.lock().await;
            map.iter()
                .filter(|((_, of, ..), lane)| of == agent && lane.cli == cli)
                .map(|(_, lane)| lane.clone())
                .collect()
        };
        let mut running = None;
        for lane in found {
            let behind = Some(lane.program()) != current;
            if (running.is_none() || behind) && lane.alive().await {
                running = Some((lane.program().to_owned(), lane.busy()));
            }
        }
        running
    }

    /// Whether the agent's lane of this client runs another file than `file`: `Some(true)` in the middle of
    /// a turn.
    pub(super) async fn behind(&self, agent: &str, cli: Cli, file: &Path) -> Option<bool> {
        let map = self.map.lock().await;
        map.iter()
            .find(|((_, of, ..), l)| of == agent && l.cli == cli && l.program() != file)
            .map(|(_, lane)| lane.busy())
    }

    /// Every lane of a profile ends (profile changed, removed, signed in again, forgotten).
    pub(super) async fn revoke_profile(&self, profile: &str) {
        self.revoke(|(p, _, _, _)| p == profile).await;
        if let Ok(mut m) = self.ended.lock() {
            for (k, v) in m.iter_mut() {
                if k.0 == profile {
                    *v = End::Revoked;
                }
            }
        }
    }

    /// The employee's lanes end (stopped, removed from the crew).
    /// Every lane of members excluded from the crew ends, whatever the profile.
    pub(super) async fn revoke_excluded(&self) {
        let out = app_core::exclusion::excluded();
        if !out.is_empty() {
            self.revoke(|(_, a, _, _)| out.contains(a)).await;
        }
    }

    pub(super) async fn revoke_agent(&self, profile: &str, agent: &str, cli: Cli) {
        self.revoke(|(p, a, c, _)| p == profile && a == agent && *c == cli)
            .await;
    }

    /// The lines of an agent on every profile but `keep` end at once (its assignment moved or was removed).
    pub(super) async fn revoke_agent_outside(&self, agent: &str, keep: Option<&str>) {
        self.revoke(|(p, a, _, _)| a == agent && keep != Some(p.as_str()))
            .await;
    }

    /// F65 H3: whether a task's OpenCode lane of `agent` on `target` could have its gateway, asked before
    /// the turn is held, charged or its copy opened, so a turn that cannot run costs nothing. Nothing
    /// starts: the runtime answers whether the profile's sealed endpoint is there for the agent; a seam
    /// of the tests is asked as a starting lane would ask it (what it gives is dropped at once). A lane
    /// that then cannot have it all the same (a race) is refused when it starts.
    pub(super) async fn gateway_ready(&self, target: &Target, agent: &str) -> bool {
        match &self.gateways {
            Some(of) => of(target, agent).await.is_some(),
            None => {
                let (target, agent) = (target.clone(), agent.to_owned());
                tokio::task::spawn_blocking(move || {
                    Runtime::default().lane_gateway_ready(&target, &agent)
                })
                .await
                .unwrap_or(false)
            }
        }
    }

    /// F91: the lanes of `agent` on `task` end and their folders go, when task-copies says the agent has
    /// no copy of the task any more (removed, gone, reassigned, no longer bound to a repository). Each turn
    /// on a task asks first, so the next turn after a removal closes them.
    pub(super) async fn close_task(&self, agent: &str, task: &str) {
        self.started(|(_, a, _, t)| a == agent && t.as_deref() == Some(task))
            .await;
        let gone: Vec<_> = {
            let mut map = self.map.lock().await;
            let keys: Vec<_> = map
                .keys()
                .filter(|(_, a, _, t)| a == agent && t.as_deref() == Some(task))
                .cloned()
                .collect();
            keys.into_iter()
                .filter_map(|k| map.remove(&k).map(|l| (k, l)))
                .collect()
        };
        for ((profile, agent, cli, task), lane) in gone {
            lane.stop().await;
            drop(lane);
            let rel = lane_dir(&profile, &agent, cli, task.as_deref());
            drop_temp(&rel);
            if let Ok(root) = lanes_root() {
                let _ = root.remove_dir_all(rel);
            }
            if let Ok(mut m) = self.ended.lock() {
                m.remove(&(profile, agent, cli, task));
            }
        }
    }

    /// The live lane of a task, for tests.
    #[cfg(test)]
    pub(super) async fn get_task(
        &self,
        profile: &str,
        agent: &str,
        cli: Cli,
        task: &str,
    ) -> Option<Arc<NativeLane>> {
        self.map
            .lock()
            .await
            .get(&(
                profile.to_owned(),
                agent.to_owned(),
                cli,
                Some(task.to_owned()),
            ))
            .cloned()
    }

    /// The same crew snapshot that reconciles profiles also ends unmanned or moved lanes.
    pub(super) async fn stop_unassigned(&self, crew: Option<&Value>) {
        self.revoke_where(|(profile, agent, _, _), lane| {
            lane.autonomous() && !local_assignment(crew, profile, agent)
        })
        .await;
    }

    async fn revoke(&self, pick: impl Fn(&Key) -> bool) {
        self.started(&pick).await;
        self.revoke_where(|k, _| pick(k)).await;
    }

    async fn revoke_where(&self, pick: impl Fn(&Key, &NativeLane) -> bool) -> usize {
        let gone: Vec<_> = {
            let mut map = self.map.lock().await;
            let keys: Vec<_> = map
                .iter()
                .filter(|(k, lane)| pick(k, lane))
                .map(|(k, _)| k.clone())
                .collect();
            keys.into_iter()
                .filter_map(|k| map.remove(&k).map(|l| (k, l)))
                .collect()
        };
        let count = gone.len();
        for (k, lane) in gone {
            lane.stop().await;
            self.mark(k, End::Revoked);
        }
        count
    }
}

#[cfg(test)]
#[path = "../tests/frame_tests.rs"]
mod frame_tests;

#[cfg(test)]
#[path = "../tests/lane_tests.rs"]
pub(super) mod tests;

#[cfg(test)]
#[path = "../tests/lane_words_tests.rs"]
mod words_tests;
