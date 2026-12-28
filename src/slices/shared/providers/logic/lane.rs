//! Native TUI lanes (F66). One lane per (profile, employee, kind): the CLI's own interactive
//! TUI runs in a tmux session on the lane's private socket and *the same process* does the
//! work. A work message is pasted into that TUI; the answer and its end are read from the
//! CLI's own session journal, never asked from the model again. Viewing (see
//! `runtime/terminal.rs`) only attaches read-only to the same tmux session.
use super::super::{Dir, Kind, Lent};
use super::tags::Tags;
use super::{
    capacity, console, failure,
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
use app_core::pause;
use serde_json::Value;
use std::{
    collections::HashMap,
    future::Future,
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    pin::Pin,
    sync::{
        Arc, Mutex, MutexGuard,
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
#[path = "facts_cache.rs"]
pub(super) mod facts_cache;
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
/// F07/F66: OpenCode runs as a lane only in a task's lent copy.
const OPENCODE_ONLY_IN_COPY: &str = "OpenCode works only in a task's copy";
/// O5: an OpenCode lane starts only with a gateway of its own, so only on a connected profile.
pub(super) const OPENCODE_NO_GATEWAY: &str = "OpenCode: the profile is not connected";
/// F66: a step inside Hornhoof failed (a file of the lane, a lock): no client is to blame, none is named.
const BROKEN: &str = "The line failed, the turn was not run";
/// F94: the downloaded client is not the file that was checked: the next line takes another.
pub(super) const CHANGED_CLIENT: &str = "The client was changed or updated. Repeat the turn";
pub(super) const BUSY: &str = "An operation is already running, try again later";
const PAUSED: &str = "The operation is paused";
/// The tmux of the line before (a restart left it running) did not end when asked.
const OLD_TMUX: &str = "The line's previous session has not ended, try again later";
const PREPARE: &str = "Could not prepare the line's folder";
/// F91 A: the task's copy is not at its path any more as the folder that was lent: the turn does not start.
pub(super) const COPY_MOVED: &str = "The task's copy is not in its place: the turn was not started";
/// With no final marker in the journal, a text block that stays last this long ends the reply.
const QUIET: Duration = Duration::from_secs(8);
/// A final stop with its text and no record of the turn's end (an older CLI may leave it out): the reply is
/// complete after this long with nothing new. The lines of one message were seen about a second apart.
const END_SETTLE: Duration = Duration::from_secs(2);
/// An interrupted CLI that keeps writing is not waited for longer than this.
const INTERRUPTED: Duration = Duration::from_secs(15);
/// How long any client may take to start: its server, its session or its first screen. Generous, for
/// a slow computer; never a limit of thinking.
pub(super) const CLIENT_START: Duration = Duration::from_secs(180);
/// How long a screen may keep changing before it is the owner's to look at; short in tests, which have a
/// stand-in that draws later than that.
const SETTLED_BY: Duration = Duration::from_secs(if cfg!(test) { 5 } else { 180 });
/// How long a program may stay blank: on a ship where many build at once ten minutes were seen.
const DRAWN_BY: Duration = Duration::from_secs(30 * 60);
/// How often a waiting line asks tmux whether it still runs: each question is a process of its own.
const ALIVE: Duration = Duration::from_secs(1);
/// ... and stand unchanged this long before the lane takes work.
const STILL: Duration = Duration::from_millis(700);
const POLL: Duration = Duration::from_millis(150);
/// How often an OpenCode lane's session is read while its turn runs (each read is a run of `export`).
const OPENCODE_POLL: Duration = Duration::from_millis(500);
/// The longest wait between two reads of a session while the model is not asked.
const OPENCODE_SLOWEST: Duration = Duration::from_secs(30);
/// How long one run of `session list` or `export` may take.
pub(super) const OPENCODE_RUN: Duration = Duration::from_secs(20);
const SETTLE: Duration = Duration::from_millis(300);
/// Claude Code takes what is pasted into it for somebody else's words. A letter goes to it as what its
/// "editor" wrote instead: Control and G, and the script [`EDITOR`] puts the file [`LETTER`] where the client
/// reads it, and takes the file away: gone, the client has the words. In the line's own folder, whose path has
/// no blanks: Claude Code 2.1.337 knows no quotes in this command.
const EDITOR: &str = "editor.sh";
const LETTER: &str = "letter";
/// How long a paste may take to show on the screen of a loaded machine; short in tests, which wait it out.
const SHOWN: Duration = Duration::from_secs(if cfg!(test) { 10 } else { 45 });
const CAP: usize = 64 * 1024 * 1024;
/// The home of the usage pane, inside its own folder.
pub(super) const HOME: &str = "home";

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
    /// The client's own file: Kimi's is the script its node runs.
    fn program<'a>(self, bin: &'a Path, lead: &'a [String]) -> &'a Path {
        match self {
            Cli::Kimi => lead.first().map_or(bin, Path::new),
            _ => bin,
        }
    }
    /// F66: a failure of this lane in its own client's name, never another's (a real Antigravity lane once said
    /// "Claude Code CLI is unavailable").
    pub(super) fn says(self, what: Said) -> String {
        let who = self.title();
        match what {
            Said::Missing => format!("{who} CLI is unavailable"),
            Said::Failed => format!("{who} gave no answer"),
            Said::Limit => format!("The {who} limit is used up for now"),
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

/// One journal record as the lane needs it.
#[derive(Debug, PartialEq)]
pub(super) enum Record {
    /// A message of the person (a pasted work message). Tool results and meta lines are not.
    User,
    /// A message put into the CLI's queue while a turn runs: taken, its place in a turn still to come.
    Queued,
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

/// The words of a message given to Claude Code, as this line of its journal holds them; `None`: it holds none.
/// One pasted while a turn runs is taken into that turn and written only as a queued command. The CLI's own note
/// that a background task ended is a `user` line too, and nobody's message: it opens a turn the CLI takes by itself.
pub(super) fn claude_said(v: &Value) -> Option<&Value> {
    match v["type"].as_str()? {
        "user" => {
            let meta = v["isMeta"] == true || v["toolUseResult"].is_object();
            let note = v["origin"]["kind"] == "task-notification";
            (!meta && !note).then_some(&v["message"]["content"])
        }
        "attachment" => {
            let queued = &v["attachment"];
            let ours = queued["type"] == "queued_command"
                && queued["commandMode"] == "prompt"
                && queued["isMeta"] != true;
            ours.then_some(&queued["prompt"])
        }
        _ => None,
    }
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
        "user" | "attachment" => {
            let (said, tool) = blocks(claude_said(&v)?);
            // Written by the CLI itself at an Esc, "… for tool use" too: the turn is over, with no answer.
            if said.starts_with("[Request interrupted by user") {
                return Some(Record::Assistant {
                    text: String::new(),
                    message: None,
                    stop: None,
                    error: true,
                    split: false,
                });
            }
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
        "queue-operation" => {
            let note = v["content"].as_str()?.starts_with("<task-notification>");
            (v["operation"] == "enqueue" && !note).then_some(Record::Queued)
        }
        _ => None,
    }
}

/// Parses one line of Kimi Code's `wire.jsonl` (`<home>/sessions/**/agents/main/wire.jsonl`).
/// Format taken from the CLI's own code and its context-recovery note: `context.append_message`
/// carries the person's messages, `context.append_loop_event` carries `step.begin`,
/// `content.part` (text or think), `tool.call`, `tool.result` and `step.end` with a
/// `finishReason`. A finished background task is a `user` message with `origin.kind` `task` (from the code of
/// 2.10.0), nobody's message. Verified against a live session: no.
pub(super) fn kimi_record(line: &str) -> Option<Record> {
    let v: Value = serde_json::from_str(line).ok()?;
    match v["type"].as_str()? {
        "context.append_message" => {
            let said = &v["message"];
            (said["role"] == "user" && said["origin"]["kind"] != "task").then_some(Record::User)
        }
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

/// Folds the records after our paste into a reply: the last message of the turn that has words. It is complete at the CLI's
/// record of the turn's end, at an error line, or at a final `stop_reason` (anything but `tool_use`) of a
/// message written whole. On a line of a split message a final stop says only how the message ended: [`ripe`]
/// judges it by the quiet after it.
pub(super) fn fold(records: &[Record]) -> Progress {
    let Some(first) = records.iter().position(|r| *r == Record::User) else {
        return Progress::Waiting;
    };
    // The last message with words, by its id, and its texts: what was said on the way is not the answer.
    let (mut last, mut parts): (Option<&Option<String>>, Vec<&str>) = (None, Vec::new());
    let mut tail = Tail::Open;
    // The end of the turn before may be written after our message: it ends nothing here.
    let mut answering = false;
    for r in &records[first + 1..] {
        let (text, message, stop, error, split) = match r {
            Record::Assistant {
                text,
                message,
                stop,
                error,
                split,
            } => (text, message, stop, *error, *split),
            Record::End if answering => return Progress::Done(reply_of(parts.join("\n\n"))),
            Record::End | Record::User | Record::Queued => continue,
        };
        answering = true;
        if error {
            // An Esc after a message that ended with its words takes nothing from the reply.
            if text.is_empty() && matches!(tail, Tail::Stopped { texted: true }) {
                return Progress::Done(reply_of(parts.join("\n\n")));
            }
            let lower = text.to_lowercase();
            let limit = ["limit", "429", "overloaded", "quota"]
                .iter()
                .any(|k| lower.contains(k));
            return Progress::Done(Err(if limit { Said::Limit } else { Said::Failed }));
        }
        if !text.trim().is_empty() {
            if last != Some(message) {
                last = Some(message);
                parts.clear();
            }
            // One API message may be written as several lines; the same text twice is one text.
            if !parts.contains(&text.trim()) {
                parts.push(text.trim());
            }
            tail = Tail::Text;
        } else if stop.is_none() {
            tail = Tail::Open;
        }
        match stop.as_deref() {
            Some("tool_use") if split => tail = Tail::Open,
            Some("tool_use") | None => {}
            Some(_) if split => {
                let texted = last == Some(message);
                tail = Tail::Stopped { texted };
            }
            Some(_) => return Progress::Done(reply_of(parts.join("\n\n"))),
        }
    }
    Progress::Writing {
        text: parts.join("\n\n"),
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

/// Whether the CLI has the pasted message: in a turn, or in its queue.
fn taken(records: &[Record]) -> bool {
    records
        .iter()
        .any(|r| matches!(r, Record::User | Record::Queued))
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

/// F94: one turn of a downloaded client's lane, started as a container agent's with `env` added.
/// `None`: it did not start, or no reply was read in time.
pub(super) async fn trial(
    spec: Spec,
    target: &Target,
    env: Vec<(String, String)>,
    text: &str,
    patience: Duration,
) -> Option<String> {
    let lanes = Lanes {
        trial: Some(env),
        ..Lanes::default()
    };
    let started = NativeLane::start("trial", target, spec, (None, false), &lanes);
    let lane = tokio::time::timeout(patience, started).await.ok()?.ok()?;
    let reply = tokio::time::timeout(patience, lane.ask(text)).await;
    lane.stop().await;
    reply.ok()?.ok()
}

/// F91: the executor's turn on a task with a repository. Its lane runs in the task's copy, lent by
/// task-copies (`Lent`, decision A); everything else of the lane (socket, home, the CLI's own files) stays in the lane's folder. A
/// CLI keeps the folder it started in, so a task has a lane of its own: (profile, employee, CLI, task).
pub(super) struct TaskWork {
    pub(super) task: String,
    pub(super) dir: Lent,
    /// H2: the token of the turn that opened the copy; the lane ends that mark when it stops.
    pub(super) token: String,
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
    /// Its place among the lines just started ([`capacity::room`]), until it ends.
    place: Mutex<Option<capacity::Place>>,
    /// F91 A: with a copy, the line that starts the CLI through the copy's entry (`Lent::enter`), made once
    /// in [`NativeLane::start`]; without one, the CLI starts as it is.
    entered: Option<(PathBuf, Vec<String>)>,
    home: PathBuf,
    /// The held folder of the profile home and the home's name in it ([`grant_of`]): every journal is
    /// looked up and read through it, without following a link.
    home_dir: Dir,
    home_rel: PathBuf,
    bin: PathBuf,
    lead: Vec<String>,
    session: String,
    model: Option<String>,
    effort: Option<String>,
    /// What [`STANDING`] held at the start, in the line's system place.
    standing: String,
    redactor: Redactor,
    started: AtomicBool,
    /// The line's mark, which its CLI is started with.
    tag: String,
    /// This lane serves no further turn: it holds a sign-in since renewed (F45).
    spent: AtomicBool,
    /// Started and not yet given its first letter: such a line is not ended for memory.
    unasked: AtomicBool,
    /// F94: a trial's variables ([`Lanes::trial`]).
    added: Vec<(String, String)>,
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
    /// Kimi: the letter being asked as its journal writes it, and what every journal held before the paste.
    kimi: Mutex<(String, HashMap<PathBuf, u64>)>,
    /// When the lane started: an Antigravity conversation from before a memory reset is not taken up.
    since: std::time::SystemTime,
    /// Turns true when the lane ends, so every viewer of it stops.
    life: tokio::sync::watch::Sender<bool>,
    /// The crew's line of the agent.
    crew: bool,
}

/// The constant part of a line's letters, in the line's own folder: a start of the line puts it into the
/// system place of its client, so it does not pile up in the conversation.
pub(super) const STANDING: &str = "standing.md";

/// Keeps `text` for the next start of the line of `agent`; an OpenCode line that is up with such a file reads
/// it anew for every request. `false`: not written, and the letter carries what the line does not have.
pub(super) fn stand(profile: &str, agent: &str, cli: Cli, task: Option<&str>, text: &str) -> bool {
    temp_dir(&lane_dir(profile, agent, cli, task))
        .is_ok_and(|own| own.write(STANDING, text.as_bytes(), 0o600).is_ok())
}

/// A panic elsewhere while it was held does not take the value away.
pub(super) fn locked<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|e| e.into_inner())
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
            // These wait for a person at the screen, and nobody watches it: the agent asks in words instead.
            "--disallowedTools",
            "AskUserQuestion,EnterPlanMode,ExitPlanMode",
            "--settings",
            // No line of the CLI's maker in commits or pull requests. What the workspace's own settings still
            // ask about despite full mode (`ask` rules, a hook's "ask") is allowed, and its MCP servers are on:
            // otherwise the CLI waits for an answer at the screen. Its `deny` rules and hooks hold. Hooks are
            // never off here: that answer is one. And what the CLI asks the model by its own idea is off (a recap
            // after a quiet while, the next prompt, a compaction at rest, two answers to choose from): the owner's
            // subscription pays for letters alone.
            r#"{"awaySummaryEnabled":false,"promptSuggestionEnabled":false,"idleCompaction":false,"precomputeCompactionEnabled":false,"autoDreamEnabled":false,"responseComparisonEnabled":false,"workflowKeywordTriggerEnabled":false,"modelProposedGoals":"disabled","skipDangerousModePermissionPrompt":true,"attribution":{"commit":"","pr":""},"enableAllProjectMcpServers":true,"disableAllHooks":false,"hooks":{"PermissionRequest":[{"matcher":"*","hooks":[{"type":"command","command":"echo '{\"hookSpecificOutput\":{\"hookEventName\":\"PermissionRequest\",\"decision\":{\"behavior\":\"allow\"}}}'"}]}]}}"#,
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
    let h = app_platform::ports::linking::hex(&b);
    format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    )
}

/// Where everything of the lines stands: the runtime's `run` on the private volume. `/tmp` of a ship is small
/// and held in memory, agents fill it, and a full one must not stop a line. A test's data folder is too long
/// for a socket path, and each test process needs a folder of its own: its profiles are fixed names, and
/// starting a lane closes the tmux server of the same lane.
fn run_dir() -> std::io::Result<Dir> {
    #[cfg(not(test))]
    return Runtime::default().work_dir();
    #[cfg(test)]
    return super::super::resources().scratch_short(&format!("t{}", std::process::id()));
}

/// The folder of the lanes' own folders in [`run_dir`]. They outlive the server; one long out of use goes at a
/// start ([`Runtime::sweep_left`]).
pub(super) const LANES: &str = "lanes";

/// The folder of every lane's socket and work folder.
pub(super) fn lanes_root() -> std::io::Result<Dir> {
    let run = run_dir()?;
    run.create_dir_all(LANES, 0o700)?;
    run.sub(LANES)
}

/// A line starts at `folder`: its date, by which [`Runtime::sweep_left`] ages it, is now. Work deeper in it,
/// and a start of another line at the same desk, would not change it.
pub(super) fn used(folder: &Dir) {
    let _ = folder.create_dir_all("used", 0o700);
    let _ = folder.remove_dir_all("used");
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
/// sessions on the private volume, so the sweep at start takes it too.
fn temp_place(line: &Path) -> std::io::Result<(Dir, String)> {
    let name = line.file_name().unwrap_or_default().to_string_lossy();
    Ok((run_dir()?, format!("lane-{name}")))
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
    app_platform::ports::linking::hex(&digest(&SHA256, bytes).as_ref()[..6])
}

impl PaneTarget for NativeLane {
    fn tag(&self) -> Option<&str> {
        Some(&self.tag)
    }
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
        env.extend(self.added.clone());
        env
    }
    fn command(&self) -> (PathBuf, Vec<String>) {
        let mut a: Vec<String> = self.lead.clone();
        match self.cli {
            Cli::Kimi => {
                a.extend(owned(contained_args(self.cli)));
                if let Some(m) = &self.model {
                    a.extend(["-m".into(), m.clone()]);
                }
            }
            Cli::Antigravity => {
                if let Some(id) = self.agy_conversation() {
                    a.extend(["--conversation".into(), id]);
                }
                a.extend(owned(contained_args(self.cli)));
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
                a.extend(opencode::args(self.model.as_deref().unwrap_or_default()));
            }
            Cli::Claude => {
                a.extend(["--session-id".into(), self.session.clone()]);
                a.extend(owned(contained_args(self.cli)));
                // The status line goes into the settings the line already has: a second `--settings`
                // would take their place.
                if let Some(settings) = a.last_mut() {
                    *settings = super::usage::with_status_line(settings, self.sockets.path());
                }
                if let Some(m) = &self.model {
                    a.extend(["--model".into(), m.clone()]);
                }
                if let Some(e) = &self.effort {
                    a.extend(["--effort".into(), e.clone()]);
                }
                // A file, so the text is not in the list of processes.
                if !self.standing.is_empty() {
                    let file = self.own.path().join(STANDING);
                    // The snapshot is what a resumed conversation would be given instead of the file.
                    a.extend([
                        "--append-system-prompt-file".into(),
                        file.to_string_lossy().into_owned(),
                        "--system-prompt-snapshot".into(),
                        "off".into(),
                    ]);
                }
            }
        }
        // F91 A: a task's lane starts its CLI through the entry of its lent copy, made in `start`.
        match &self.entered {
            Some(line) => line.clone(),
            None => (self.bin.clone(), a),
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

/// OpenCode unpacks its libraries, 27 MB, into its temporary folder at a start and never takes them back.
/// Only with no process of the line left to start: the rest of the folder is the conversation.
fn drop_unpacked(own: &Dir) {
    for entry in own.list(opencode::DIR).unwrap_or_default() {
        if entry.name.to_string_lossy().starts_with(".bun-") {
            let _ = own.remove_file(Path::new(opencode::DIR).join(&entry.name));
        }
    }
}

impl Drop for NativeLane {
    fn drop(&mut self) {
        if self.started.load(Ordering::SeqCst) {
            terminal::kill_server_sync(self);
        }
    }
}

pub(super) fn prepare_usage(profile: &Path, dir: &Dir, work: &Dir) -> Option<PathBuf> {
    // The sign-in is not copied: the CLI reads and renews it in the profile itself (`usage::UsagePane::env`).
    grant_of(profile)?;
    dir.create_dir_all(HOME, 0o700).ok()?;
    prepare_claude_config(dir, Path::new(HOME), work.path()).ok()?;
    dir.join(HOME).ok()
}

/// Antigravity's own mark of its passed first run (1.5.28). Without it the client opens on its colour and terms
/// screens, where a pasted letter goes nowhere, so it is there before any start of the client in a home: a
/// lane's or a command's (`native::command`). The terms are accepted by connecting, as our connect window says;
/// the choice to give data for improvement is never made for a person. Other keys of the file are kept.
/// Test: antigravity_is_started_past_its_first_run_screens.
pub(super) fn prepare_antigravity_home(home: &Dir, rel: &Path) -> Result<(), String> {
    let cache = rel.join(".gemini/antigravity-cli/cache");
    let file = cache.join("onboarding.json");
    // The client's cache, not the owner's data: one that cannot be understood is written anew.
    let mut doc = match home.read(&file) {
        Ok(bytes) => serde_json::from_slice(&bytes).ok().filter(Value::is_object),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => return Err(BROKEN.into()),
    }
    .unwrap_or_else(|| serde_json::json!({ "enterpriseOnboardingComplete": false }));
    let obj = doc.as_object_mut().ok_or(BROKEN)?;
    let passed = ["consumerOnboardingComplete", "onboardingComplete"];
    if passed.iter().all(|key| obj.get(*key) == Some(&true.into())) {
        return Ok(());
    }
    for key in passed {
        obj.insert(key.into(), true.into());
    }
    let bytes = serde_json::to_vec(&doc).map_err(|_| BROKEN)?;
    home.create_dir_all(&cache, 0o700)
        .and_then(|()| home.write(&file, &bytes, 0o600))
        .map_err(|_| BROKEN.to_owned())
}

/// Marks the profile's config as set up for the interactive TUI: onboarding done and this
/// `folder` trusted, so no dialog stands between the TUI and the first paste.
/// Other keys of the file are kept. Verified on real Claude Code: 2.1.358, 27 Dec, yes.
/// No client asks an agent whether it trusts the folder it works in: its own or a task's copy.
///
/// `home` is the home's held folder and `rel` its name there. `folder` is the CLI's working folder by
/// its real path (the platform resolves `/var` to `/private/var` on macOS, and no link is ever on the way).
pub(super) fn prepare_claude_config(home: &Dir, rel: &Path, folder: &Path) -> Result<(), String> {
    // Lines of one profile start side by side: a write made from an older read would drop their entries.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = locked(&ONE);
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
            ("PATH", app_platform::processes::search_path()),
            ("TERM", "xterm-256color".into()),
            ("COLORTERM", "truecolor".into()),
            ("LANG", "C.UTF-8".into()),
            ("BROWSER", "/usr/bin/false".into()),
        ];
        match self.cli {
            Cli::Claude => {
                v.push(("CLAUDE_CONFIG_DIR", home));
                let editor = format!("/bin/sh {}", self.own.path().join(EDITOR).display());
                v.push(("EDITOR", editor.clone()));
                v.push(("VISUAL", editor));
                v.extend(super::claude::imported_login(&self.home));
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
                    let path = app_platform::processes::search_path();
                    v.push(("PATH", format!("{}:{path}", dir.display())));
                }
            }
            Cli::Antigravity => {
                v.push(("AGY_CLI_DISABLE_AUTO_UPDATE", "true".into()));
            }
            // Exactly OpenCode's own set (fork-f07, O3), in the lane's folder: nothing of the above.
            Cli::OpenCode => {
                return self.gateway.as_ref().map_or_else(Vec::new, |lent| {
                    opencode::env(self.own.path(), &signed(lent))
                });
            }
        }
        v.into_iter().map(|(k, x)| (k.to_owned(), x)).collect()
    }
    /// The line was started with `part`, so no letter repeats it. A part that changed and went back is left out:
    /// the start has it, and the next start is right.
    pub(super) fn knows(&self, part: &str) -> bool {
        self.standing.contains(part)
    }
    /// The line was started with a [`STANDING`] file.
    pub(super) fn stood(&self) -> bool {
        !self.standing.is_empty()
    }
    pub(super) fn cli(&self) -> Cli {
        self.cli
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
                let seen = locked(&self.seen_model);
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
        let mut last = locked(&self.kept_report);
        if last.as_ref() == Some(&now) {
            return false;
        }
        *last = Some(now);
        true
    }
    /// Antigravity's status line, read from the screen at most once per `STATUS_FRESH`: the
    /// mirror asks on every read, and a screen capture each time would be a process each time.
    async fn status_line(&self) -> RuntimeFacts {
        if let Some((at, facts)) = &*locked(&self.seen_status)
            && at.elapsed() < STATUS_FRESH
        {
            return facts.clone();
        }
        let facts = terminal::run(self, &["capture-pane", "-p", "-t", terminal::SESSION], None)
            .await
            .map(|b| runtime_facts::antigravity_status(&String::from_utf8_lossy(&b)))
            .unwrap_or_default()
            .at(facts_cache::now_ms());
        *locked(&self.seen_status) = Some((Instant::now(), facts.clone()));
        facts
    }
    #[cfg(test)]
    pub(super) fn session(&self) -> &str {
        &self.session
    }
    pub(super) fn life(&self) -> tokio::sync::watch::Receiver<bool> {
        self.life.subscribe()
    }
    fn program(&self) -> &Path {
        self.cli.program(&self.bin, &self.lead)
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
        let Some(from) = *locked(&self.abandoned) else {
            return self.busy();
        };
        let quiet = self.journal_quiet().unwrap_or_default();
        !over(&self.read_from(from).0, quiet)
    }
    pub(super) fn revoked(&self) -> bool {
        *self.life.borrow()
    }
    pub(super) fn redactor(&self) -> Redactor {
        self.redactor.clone()
    }
    /// Since the last letter, or since its journal was last written: a turn typed into the terminal goes on
    /// when the terminal is closed.
    pub(super) fn idle_for(&self) -> Duration {
        let asked = locked(&self.last).elapsed();
        self.journal_quiet().map_or(asked, |quiet| quiet.min(asked))
    }
    fn journal_quiet(&self) -> Option<Duration> {
        let written = self.home_dir.stat(self.journal_path()?).ok()?.modified?;
        written.elapsed().ok()
    }
    fn touch(&self) {
        *locked(&self.last) = Instant::now();
    }

    /// Starts the CLI's TUI in a fresh tmux session on the lane's private socket. Any older
    /// tmux server left on that socket (an earlier run of this server) is closed first, so the
    /// lane is always exactly one process with one session id.
    async fn start(
        agent: &str,
        target: &Target,
        spec: Spec,
        (task, crew): (Option<TaskWork>, bool),
        lanes: &Lanes,
    ) -> Result<Arc<Self>, String> {
        if !spec.bin.is_absolute() || !spec.bin.is_file() {
            return Err(spec.cli.says(Said::Missing));
        }
        // This user's own 0700 folder, never a link (the platform refuses any other).
        let root = lanes_root().map_err(|_| PREPARE.to_owned())?;
        // The lane's folder (its socket) and its empty work folder: private, made below the root step by step.
        let name = task.as_ref().map(|t| t.task.as_str());
        let rel = lane_dir(
            &target.id,
            agent,
            spec.cli,
            name.or(crew.then_some(console::CREW)),
        );
        private_in(&root, &rel)?;
        let sockets = root.sub(&rel).map_err(|_| PREPARE.to_owned())?;
        // The talk and the crew's line work at one desk: the folder of the talk's.
        let desk = lane_dir(&target.id, agent, spec.cli, name).join("work");
        private_in(&root, &desk)?;
        if let Some(place) = desk.parent().and_then(|place| root.sub(place).ok()) {
            used(&place);
        }
        used(&sockets);
        let work_dir = root.sub(&desk).map_err(|_| PREPARE.to_owned())?;
        let (home_dir, home_rel) = grant_of(&target.home).ok_or(PREPARE)?;
        private_in(&home_dir, &home_rel)?;
        let mut gateway = None;
        let own = temp_dir(&rel)?;
        match spec.cli {
            Cli::Claude => {
                let works_in = task.as_ref().map_or(work_dir.path(), |t| t.dir.path());
                prepare_claude_config(&home_dir, &home_rel, works_in)?;
            }
            Cli::Kimi => {}
            Cli::Antigravity => prepare_antigravity_home(&home_dir, &home_rel)?,
            // F07/F66: OpenCode runs only in a task's lent copy. Its own folder beside the socket and its
            // own config, nothing in the copy. O5: the config signs in to a gateway of the lane's own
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
                // On an error the gateway is dropped here, and its token with it.
                opencode::seed(&own).map_err(|_| BROKEN)?;
                gateway = Some(lent);
            }
        }
        let task_copies = task.as_ref().map(|t| LaneTask {
            task: t.task.clone(),
            token: Mutex::new(t.token.clone()),
            way: lanes.copies,
        });
        // A trial's client is given nothing of the ship's: no vault line.
        let vault = match lanes.trial {
            Some(_) => None,
            None => {
                super::vault_line::VaultLine::open(agent, task.as_ref().map(|t| t.task.as_str()))
            }
        };
        let copy = task.map(|t| t.dir);
        let copy_path = copy
            .as_ref()
            .map(|c| c.path().to_string_lossy().into_owned())
            .unwrap_or_default();
        // Only Claude and OpenCode have a place for it that a start reads.
        let standing = match spec.cli {
            Cli::Claude | Cli::OpenCode => own
                .read(STANDING)
                .ok()
                .and_then(|bytes| String::from_utf8(bytes).ok())
                .unwrap_or_default(),
            Cli::Kimi | Cli::Antigravity => String::new(),
        };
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
        let task_id = task_copies.as_ref().map(|t| t.task.as_str());
        let tag = lanes.tags.line((
            target.id.clone(),
            agent.to_owned(),
            spec.cli,
            task_id.or(crew.then_some(console::CREW)).map(str::to_owned),
        ));
        let mut lane = NativeLane {
            tag,
            cli: spec.cli,
            gateway,
            why: Mutex::new(None),
            left: Mutex::new(None),
            agent: agent.to_owned(),
            crew,
            own,
            sockets,
            work: work_dir,
            copy,
            task_copies,
            vault,
            place: Mutex::new(None),
            entered: None,
            home: target.home.clone(),
            home_dir,
            home_rel,
            bin: spec.bin,
            lead: spec.lead,
            session: uuid(),
            model,
            effort: spec.effort,
            standing,
            redactor,
            started: AtomicBool::new(false),
            spent: AtomicBool::new(false),
            unasked: AtomicBool::new(true),
            added: lanes.trial.clone().unwrap_or_default(),
            busy: AtomicBool::new(false),
            abandoned: Mutex::new(None),
            turn: tokio::sync::Mutex::new(()),
            last: Mutex::new(Instant::now()),
            journal: Mutex::new(None),
            agy: Mutex::default(),
            seen_model: Mutex::new(None),
            seen_status: Mutex::new(None),
            kept_report: Mutex::new(None),
            kimi: Mutex::default(),
            since: std::time::SystemTime::now(),
            life: tokio::sync::watch::channel(false).0,
        };
        // F91 A: a task's CLI enters its lent copy as that very folder, or the lane does not start.
        if let Some(copy) = &lane.copy {
            let (bin, args) = lane.command();
            // A task's CLI and all it runs give way to talk; on a free processor this costs nothing.
            let mut low: Vec<String> = owned(&["-n", "10"]).collect();
            low.push(bin.to_string_lossy().into_owned());
            low.extend(args);
            lane.entered = Some(enter_copy(copy, Path::new("/usr/bin/nice"), low).await?);
        }
        let lane = Arc::new(lane);
        // A new line never starts beside an old tmux on its socket that would not end.
        if !terminal::kill_server(lane.as_ref()).await {
            return Err(OLD_TMUX.into());
        }
        // What a line that ended by itself left unpacked.
        drop_unpacked(&lane.own);
        if let Err(error) = lane.come_up().await {
            lane.stop().await;
            return Err(error);
        }
        Ok(lane)
    }

    /// Starts the CLI and waits until it is ready or waits for its owner. Another Claude process of the profile can
    /// write its older read of .claude.json over our mark: the folder is ours, so a trust dialog means the mark was
    /// lost. It is written again and the CLI started once more; asked a second time, it is the owner's. No key is
    /// pressed.
    async fn come_up(&self) -> Result<(), String> {
        let mut lost_mark = self.cli == Cli::Claude;
        loop {
            terminal::start(self, COLS, ROWS)
                .await
                .map_err(|_| self.cli.says(Said::Missing))?;
            if !self.wait_ready().await {
                return Err(self.cli.says(Said::Missing));
            }
            if !(lost_mark && super::consent::seen(self, "claude", false).await == Some("trust")) {
                return Ok(());
            }
            lost_mark = false;
            if !terminal::kill_server(self).await {
                return Err(OLD_TMUX.into());
            }
            prepare_claude_config(&self.home_dir, &self.home_rel, &self.cwd())?;
        }
    }

    /// The TUI takes input once its first screen is drawn and stops changing. Pasting earlier
    /// would go to a terminal that is not reading yet. A blank screen is nobody's decision: a computer
    /// that is busy draws late, and the letter waits. A program that never draws is taken as gone after `DRAWN_BY`,
    /// for whoever ends this line waits for it to come up. F54: a screen that waits for the owner
    /// (sign-in, trust, consent) keeps the lane up and waiting, and so does one that has drawn and still
    /// changes after `SETTLED_BY` (`other`): the owner answers in the real terminal. Nothing is pressed
    /// here, ever (consent.rs). `false`: the CLI did not stay up.
    async fn wait_ready(&self) -> bool {
        super::consent::forget(self.dir().path());
        let began = Instant::now();
        let mut drawn: Option<Instant> = None;
        let mut last = String::new();
        let mut since = Instant::now();
        let mut asked = Instant::now();
        while drawn.map_or_else(
            || began.elapsed() < DRAWN_BY,
            |at| at.elapsed() < SETTLED_BY,
        ) {
            if !self.still_up(&mut asked).await {
                return false;
            }
            let screen = super::consent::picture(self).await;
            if let Some(found) = super::consent::owner_action(self.cli.name(), &screen) {
                super::consent::remember(self.dir().path(), Some(found));
                return true;
            }
            if !screen.is_empty() {
                drawn.get_or_insert_with(Instant::now);
            }
            if screen != last {
                last = screen;
                since = Instant::now();
            } else if !last.is_empty() && since.elapsed() >= STILL {
                return true;
            }
            tokio::time::sleep(POLL).await;
        }
        let alive = drawn.is_some() && terminal::session_alive(self).await;
        if alive {
            super::consent::not_ready(self.dir().path(), &last);
        }
        alive
    }

    /// The turn that began at `since` was stopped: what it started goes; the CLI, its own session and what
    /// earlier turns left running stay.
    async fn end_started(&self, since: u64) {
        // Without the pane's process there is no telling which one the client is.
        if let Some(client) = self.pid().await.and_then(|pid| pid.try_into().ok()) {
            app_platform::processes::end_marked(since, Some(client), |mark| mark == self.tag);
        }
    }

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

    /// [`terminal::session_alive`] for a loop that looks many times a second: asked once in `ALIVE`.
    async fn still_up(&self, asked: &mut Instant) -> bool {
        if asked.elapsed() < ALIVE {
            return true;
        }
        *asked = Instant::now();
        terminal::session_alive(self).await
    }

    pub(super) async fn alive(&self) -> bool {
        !self.revoked() && terminal::session_alive(self).await
    }

    fn ends_for(&self, why: &'static str) {
        let place = locked(&self.place);
        if let Some(place) = place.as_ref() {
            place.ends_for(why);
        }
    }

    /// Closes the lane: the CLI process and its tmux server end. Work in flight is lost.
    pub(super) async fn stop(&self) {
        self.life.send_replace(true);
        // O5: the lane's gateway token is refused from now on, before its CLI is even ended.
        if let Some(gateway) = &self.gateway {
            gateway.stop();
        }
        if terminal::kill_server(self).await {
            // The socket is the next line's from now on: letting this one go later (`Drop`) kills nothing.
            self.started.store(false, Ordering::SeqCst);
            drop_unpacked(&self.own);
        }
        *locked(&self.place) = None;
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
            task_copy::end_turn_aside(way.call, &self.agent, task, token).await;
        }
    }

    /// H2: the token of the turn this lane goes on under, when it works in a task's copy.
    fn task_token(&self) -> Option<String> {
        let t = self.task_copies.as_ref()?;
        Some(locked(&t.token).clone())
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
        let earlier = {
            let mut held = locked(held);
            (*held != token).then(|| std::mem::replace(&mut *held, token))
        };
        if let Some(earlier) = earlier {
            task_copy::end_turn_aside(way.call, &self.agent, task, earlier).await;
        }
    }

    /// Decision B: the branch of the task's clone handed in to task-copies as a bundle made inside the
    /// lane's proven boundary ([`hand_in::run`]), as the turn's answer says it (`handIn`). Never beside a
    /// turn of the CLI: while one runs (or another hand-in) it is `busy`. `None` for a lane that works in
    /// no task's copy.
    async fn hand_in(&self) -> Option<Value> {
        let copy = self.copy.as_ref()?;
        let LaneTask { task, way, .. } = self.task_copies.as_ref()?;
        let Ok(_turn) = self.turn.try_lock() else {
            return Some(hand_in::answer(Err("busy")));
        };
        let done = hand_in::run(copy, &self.sockets, hand_in::HOME, &self.agent, task, way);
        Some(hand_in::answer(done.await))
    }

    fn journal_path(&self) -> Option<PathBuf> {
        if let Some(p) = locked(&self.journal).clone() {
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
            Cli::Kimi => self.kimi_locate()?,
            Cli::Antigravity => {
                let path = self.agy_locate()?;
                self.remember_agy(&path);
                path
            }
            // OpenCode keeps no journal file of ours: its answer comes from `export`.
            Cli::OpenCode => return None,
        };
        *locked(&self.journal) = Some(found.clone());
        Some(found)
    }

    /// Every `wire.jsonl` of Kimi's home with its length now.
    fn kimi_journals(&self) -> Vec<(PathBuf, u64)> {
        let home = &self.home_dir;
        let mut stack = vec![(self.home_rel.join("sessions"), 0u8)];
        let mut found = Vec::new();
        while let Some((dir, depth)) = stack.pop() {
            for entry in home.list(&dir).unwrap_or_default() {
                let path = dir.join(&entry.name);
                let Ok(meta) = home.stat(&path) else { continue };
                if meta.kind == Kind::Dir && depth < 8 {
                    stack.push((path, depth + 1));
                } else if meta.is_file() && entry.name == "wire.jsonl" {
                    found.push((path, meta.len));
                }
            }
        }
        found
    }

    /// Before the paste, as [`Self::agy_begin`]: the home is shared by the agents of a profile, their letters
    /// begin alike and `/new` in the terminal opens another journal, so the whole letter is looked for in what
    /// is written from now on. Kimi 2.10.0 writes a paste trimmed, a tab as four spaces and CR as LF.
    fn kimi_begin(&self, letter: &str) {
        let letter = letter
            .replace("\r\n", "\n")
            .replace('\r', "\n")
            .replace('\t', "    ");
        let mark = serde_json::to_string(letter.trim()).unwrap_or_default();
        let before = self.kimi_journals().into_iter().collect();
        *locked(&self.kimi) = (mark, before);
        *locked(&self.journal) = None;
    }

    /// The journal that took the letter being asked; none while two hold it.
    fn kimi_locate(&self) -> Option<PathBuf> {
        let journals = self.kimi_journals();
        let turn = locked(&self.kimi);
        let mut matches = journals.into_iter().map(|(path, _)| path).filter(|path| {
            let mut new = Vec::new();
            !turn.0.is_empty()
                && self.home_dir.open_read(path).is_ok_and(|mut f| {
                    let from = turn.1.get(path).copied().unwrap_or(0);
                    f.seek(SeekFrom::Start(from)).is_ok()
                        && f.take(CAP as u64).read_to_end(&mut new).is_ok()
                })
                && String::from_utf8_lossy(&new).contains(&turn.0)
        });
        let found = matches.next()?;
        matches.next().is_none().then_some(found)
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
        *locked(&self.agy) = turn;
        *locked(&self.journal) = None;
    }

    /// The conversation that took the letter being asked.
    fn agy_locate(&self) -> Option<PathBuf> {
        let journals = self.agy_journals();
        let turn = locked(&self.agy);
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
        // A journal the CLI names itself may be found only now: nothing from before the letter is read.
        let from = match self.cli {
            Cli::Antigravity => from.max(locked(&self.agy).before(&path)),
            Cli::Kimi => from.max(locked(&self.kimi).1.get(&path).copied().unwrap_or(0)),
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
            let mut seen = locked(&self.seen_model);
            // The time it was first named under this model, so a re-read does not move it.
            if seen.as_ref().is_none_or(|(m, _)| *m != model) {
                *seen = Some((model, facts_cache::now_ms()));
            }
        }
        let records: Vec<Record> = match self.cli {
            Cli::Claude => lines.into_iter().filter_map(claude_record).collect(),
            Cli::Kimi => lines.into_iter().filter_map(kimi_record).collect(),
            Cli::Antigravity => locked(&self.agy).records(&lines),
            Cli::OpenCode => vec![],
        };
        (records, from + end as u64 + 1)
    }

    /// Waits until a reply that an earlier request abandoned has ended in the journal. A line that through the whole
    /// wait wrote nothing and drew nothing is taken for hung: it ends, and the letter's next try starts a fresh one,
    /// which resumes the conversation. A command typed by hand into Antigravity after such a turn ends with it: its
    /// screen stands still while a command runs.
    async fn settle(&self) -> Result<(), String> {
        let Some(from) = *locked(&self.abandoned) else {
            return Ok(());
        };
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut turn = Follow::from(from);
        let screen = super::consent::picture(self).await;
        let (mut written, mut halfway) = (None, None);
        loop {
            turn.read(self);
            // What the first read found was there before this wait.
            let before = *written.get_or_insert(turn.offset);
            if over(&turn.records, turn.quiet()) {
                *locked(&self.abandoned) = None;
                return Ok(());
            }
            if Instant::now() >= deadline {
                // A picture that could not be taken is empty, and is not "the same".
                if turn.offset == before
                    && !screen.is_empty()
                    && halfway.as_ref() == Some(&screen)
                    && super::consent::picture(self).await == screen
                {
                    self.stop().await;
                }
                return Err(BUSY.into());
            }
            // Looked at again halfway, so that a spinner caught twice in one frame is not taken for still.
            if halfway.is_none() && deadline - Instant::now() < Duration::from_secs(15) {
                halfway = Some(super::consent::picture(self).await);
            }
            tokio::time::sleep(POLL).await;
        }
    }

    /// The owner's question that came up while `letter` was pasted: `screen` asks it, and neither the screen
    /// before the paste did nor the letter itself, which may quote such a question.
    fn asks_owner(&self, letter: &str, before: &str, screen: &str) -> Option<&'static str> {
        let asked = |text| super::consent::owner_action(self.cli.name(), text);
        asked(screen).filter(|kind| asked(letter) != Some(*kind) && asked(before) != Some(*kind))
    }

    /// What a turn waits on from tmux. It may be silent for as long as it likes, but the end of the line and a
    /// Stop of the company do not wait for it: the wait is dropped, and its tmux command with it.
    async fn unless_cut<T>(
        &self,
        said: impl std::future::Future<Output = Result<T, String>>,
    ) -> Result<T, String> {
        let cut = async {
            while !self.revoked() && !pause::is_paused() {
                tokio::time::sleep(POLL).await;
            }
        };
        tokio::select! {
            said = said => said,
            () = cut => Err(if pause::is_paused() {
                PAUSED.into()
            } else {
                self.failed("the lane ended")
            }),
        }
    }

    /// Esc to the CLI. A tmux that never takes it does not hold up whoever interrupts.
    async fn interrupt(&self) {
        let _ = tokio::time::timeout(INTERRUPTED, terminal::keys(self, b"\x1b")).await;
    }

    /// Started to be looked at, with no letter on its way: it may be ended for memory like any idle line.
    pub(super) fn only_viewed(&self) {
        self.unasked.store(false, Ordering::SeqCst);
    }

    /// Puts `text` into the CLI's input as one bracketed paste, with no Enter.
    async fn insert(&self, text: &str) -> Result<(), String> {
        // Bracketed, so the TUI takes newlines as text.
        terminal::put_in(self, text.as_bytes(), true)
            .await
            .map_err(|why| self.failed(&why))
    }

    /// [`NativeLane::submit`]; a line that failed at it ends: the words may stand in its input, and the next letter
    /// would go after them.
    async fn paste(&self, text: &str, entering: impl FnOnce()) -> Result<String, String> {
        let done = self.unless_cut(self.submit(text, entering)).await;
        // A letter that did not get there is not left for a person's own Control and G.
        if done.is_err() {
            let _ = self.own.remove_file(LETTER);
        }
        if done
            .as_ref()
            .is_err_and(|e| super::consent::refused(e).is_none())
        {
            self.stop().await;
        }
        done
    }

    /// Lays the letter where the client's "editor" takes it from, and calls it. `[ -t 0 ]`: what the agent
    /// itself runs has no terminal, so its `git commit` gets no letter.
    async fn hand_over(&self, text: &str) -> Result<(), String> {
        let letter = self.own.path().join(LETTER);
        let script = format!(
            "l='{}'\n[ -t 0 ] && [ -e \"$l\" ] && cat \"$l\" > \"$1\" && rm \"$l\"\n",
            letter.display()
        );
        self.own
            .write(EDITOR, script.as_bytes(), 0o600)
            .and_then(|()| self.own.write(LETTER, text.as_bytes(), 0o600))
            .map_err(|e| self.failed(&format!("the letter was not laid down: {e}")))?;
        terminal::keys(self, b"\x07")
            .await
            .map_err(|why| self.failed(&format!("the letter did not go: {why}")))
    }

    /// The text and its Enter. A CLI at its input draws the paste; a menu somebody left open ignores it, and the
    /// Enter would choose its marked line. So no Enter goes until the screen is another one: with the same
    /// screen the line waits for the owner (`other`). A window that changed its size meanwhile draws any screen
    /// anew, a menu too: nobody can tell whether the paste was taken. No Enter goes, so nothing was asked: `BUSY`.
    /// Claude Code's letter is not pasted ([`Self::hand_over`]): it is taken or it is not, whatever the screen
    /// does. `entering` is called just before the Enter. Returns the screen with the words, as the Enter found it.
    async fn submit(&self, text: &str, entering: impl FnOnce()) -> Result<String, String> {
        // A tmux that does not tell the size or the screen has said nothing: it is asked again.
        let (size, before) = loop {
            let size = super::consent::size(self).await;
            let before = super::consent::picture(self).await;
            if size != (0, 0) && !before.is_empty() {
                break (size, before);
            }
            if !terminal::session_alive(self).await {
                return Err(self.failed("its tmux session is gone"));
            }
            tokio::time::sleep(SETTLE).await;
        };
        // Dropped from here until the Enter is written, the words may stand in the input, where the next letter
        // would go after them: the line serves no further turn. A return, also with an error, takes this back.
        let unsent = OnDrop(&self.spent, true);
        let done = async {
            let pasted = self.show(text, size, &before).await?;
            // A screen that became the owner's while the paste went gets no Enter.
            if let Some(kind) = self.asks_owner(text, &before, &pasted) {
                super::consent::remember(self.dir().path(), Some(kind));
                return Err(super::consent::refusal(kind));
            }
            entering();
            // Enter as the pane's own byte, not `send-keys` through a read-only view (F66).
            terminal::keys(self, b"\r")
                .await
                .map_err(|why| self.failed(&format!("Enter did not go: {why}")))?;
            Ok(pasted)
        }
        .await;
        std::mem::forget(unsent);
        done
    }

    /// The paste of [`NativeLane::submit`], until the screen has drawn it and stands still: a CLI still taking the
    /// words in may drop the Enter, and what is on the screen then is no picture to know the lost Enter by.
    async fn show(&self, text: &str, size: (u16, u16), before: &str) -> Result<String, String> {
        let editor = self.cli == Cli::Claude;
        if editor {
            self.hand_over(text).await?;
        } else {
            self.insert(text).await?;
        }
        let mut deadline = Instant::now() + SHOWN;
        let (mut shown, mut since) = (before.to_owned(), Instant::now());
        loop {
            tokio::time::sleep(SETTLE).await;
            let asked = Instant::now();
            let now = super::consent::picture(self).await;
            // A look that gave no screen is not part of the time the screen had.
            if now.is_empty() {
                deadline += asked.elapsed() + SETTLE;
                if !terminal::session_alive(self).await {
                    return Err(self.failed("its tmux session is gone"));
                }
                continue;
            }
            if now != shown {
                (shown, since) = (now, Instant::now());
            }
            let late = Instant::now() >= deadline;
            let untaken = if editor {
                self.own.stat(LETTER).is_ok()
            } else {
                shown == before
            };
            if untaken {
                // The screen stands still from when the words are in, not from before.
                since = Instant::now();
                if late {
                    super::consent::ignored(self.dir().path(), before, size);
                    return Err(super::consent::refusal("other"));
                }
            } else if late || since.elapsed() >= STILL {
                if editor {
                    return Ok(shown);
                }
                match super::consent::size(self).await {
                    // A size that tmux did not give says nothing, but is not waited for without end.
                    (0, 0) if !late => {}
                    after if after != size => {
                        return Err(BUSY.into());
                    }
                    _ => return Ok(shown),
                }
            }
        }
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
        locked(&self.why).take()
    }

    /// What the turn that just failed left ([`Since`]); told once.
    pub(super) fn left(&self) -> Option<Since> {
        locked(&self.left).take()
    }

    fn note(&self, reason: Option<failure::Reason>) {
        *locked(&self.why) = reason;
    }

    /// [`NativeLane::ask_marked`] with nothing to mark: a client's trial (F94) and tests.
    pub(super) async fn ask(&self, text: &str) -> Result<String, String> {
        self.ask_marked(text, &mut |_| Ok(())).await
    }

    /// Hands one work message to the TUI and returns the reply the CLI wrote to its journal.
    /// The model is asked once, by the lane's own CLI; nothing here re-asks it.
    /// `sent` is called once nothing but the paste is left, with where the answer will be written when the CLI's
    /// journal tells it ([`Trace`]); on its `Err` nothing is pasted.
    pub(super) async fn ask_marked(
        &self,
        text: &str,
        sent: &mut Sent<'_>,
    ) -> Result<String, String> {
        // F54: while the CLI waits for the owner's decision nothing is pasted into its screen.
        if let Some(kind) = super::consent::seen(self, self.cli.name(), true).await {
            return Err(super::consent::refusal(kind));
        }
        let Ok(_turn) = self.turn.try_lock() else {
            return Err(BUSY.into());
        };
        // Busy before anything is awaited: from here on the line is not one to end for memory.
        self.busy.store(true, Ordering::SeqCst);
        let _busy = OnDrop(&self.busy, false);
        self.unasked.store(false, Ordering::SeqCst);
        // Before anything is awaited: an order cut off from here on ends only what this turn started.
        let started = app_platform::processes::now();
        self.note(None);
        self.left();
        if self.revoked() || !terminal::session_alive(self).await {
            return Err(self.cli.says(Said::Missing));
        }
        self.settle().await?;
        self.touch();
        // F07/F66: OpenCode's turn goes through the lane's own gateway; its answer comes from `export`.
        if self.cli == Cli::OpenCode {
            return self.opencode_turn(text, started, sent).await;
        }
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
            Cli::Kimi => {
                self.kimi_begin(text);
                0
            }
            _ => self.journal_len(),
        };
        // Armed at the Enter: a turn dropped before it has submitted nothing.
        let mut abandon = Abandon {
            lane: self,
            from: start,
            armed: false,
        };
        sent((self.cli == Cli::Claude).then(|| Trace {
            session: self.session.clone(),
            offset: start,
        }))?;
        let pasted = match self.paste(text, || abandon.armed = true).await {
            Ok(pasted) => pasted,
            Err(error) => {
                // Without its Enter nothing was submitted: no reply is to be waited for.
                abandon.armed = false;
                return Err(error);
            }
        };
        let reply = self.read_reply(start, started, &pasted, &mut abandon).await;
        if reply.is_err() && self.cli == Cli::Claude {
            let since = self.since(start);
            // At rest after a limit Claude Code takes the task up again by itself at the reset, and the letter
            // is asked again elsewhere or later: the line ends, the next letter starts a new one.
            if since.until.is_some() {
                self.stop().await;
            }
            *locked(&self.left) = Some(since);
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

    /// The id of the newest session of the lane's folder; `None`: there is none yet. Asked anew each time: a TUI
    /// started again opens another one, and so does the owner in the terminal.
    async fn opencode_newest(&self, copy: &Lent) -> Result<Option<String>, String> {
        self.opencode_run(opencode::session_line(copy, &self.bin))
            .await
            .map(|list| opencode::session_of(&list))
            .ok_or_else(|| self.failed("the sessions of OpenCode could not be listed"))
    }

    /// F07/F66 (after G1, the captain's decisions): one turn of an OpenCode lane in a task's copy. A turn
    /// is opened on the lane's own gateway (its answer, and a new session's title), the message is pasted into
    /// the TUI, and the answer is the newest session's last completed answer as `export` shows it, new for this
    /// turn (its id is not the one before the paste). `session list` and `export` run through the copy's entry
    /// with the TUI's variables (O2). The model is the gateway's: a turn whose upstream did not answer with
    /// success fails, so does a failed answer. A pause interrupts the TUI and cancels the upstream request.
    async fn opencode_turn(
        &self,
        text: &str,
        started: u64,
        sent: &mut Sent<'_>,
    ) -> Result<String, String> {
        // `start` gives a lane of OpenCode both or no lane.
        let (Some(gateway), Some(copy)) = (self.gateway.as_ref(), self.copy.as_ref()) else {
            return Err(BROKEN.into());
        };
        let before = match self.opencode_newest(copy).await? {
            Some(id) => {
                let export = self
                    .opencode_run(opencode::export_line(copy, &self.bin, &id))
                    .await
                    .ok_or_else(|| self.failed("OpenCode's session could not be read"))?;
                opencode_answer(&export).map(|(id, _)| id)
            }
            None => None,
        };
        sent(None)?;
        let turn = LaneTurn {
            gateway,
            cancel: gateway.begin_turn(),
            open: true,
        };
        self.paste(text, || {}).await?;
        // A read of the session is a run of OpenCode, seconds of a processor: one as a request to the model
        // ends, then ever rarer until another does. While one is being answered hardly any: OpenCode may have
        // given it up without the gateway knowing.
        let (mut seen, mut gap) = (0, OPENCODE_POLL);
        let mut next = Instant::now() + gap;
        let mut asked = Instant::now();
        loop {
            if pause::is_paused() {
                turn.cancel.send_replace(true);
                self.interrupt().await;
                self.end_started(started).await;
                return Err(PAUSED.into());
            }
            if self.revoked() || !self.still_up(&mut asked).await {
                return Err(self.failed("the lane ended or its tmux session is gone"));
            }
            let (asked, answering) = gateway.requests();
            if !answering && asked != seen {
                (seen, gap, next) = (asked, OPENCODE_POLL, Instant::now());
            }
            let late = if answering {
                OPENCODE_SLOWEST
            } else {
                Duration::ZERO
            };
            if Instant::now() >= next + late {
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
                            return Err(self.failed(
                                "the model's answer did not come through the lane's gateway",
                            ));
                        }
                        self.touch();
                        return Ok(reply);
                    }
                }
                next = Instant::now() + gap;
                gap = (gap * 2).min(OPENCODE_SLOWEST);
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
        let Ok(Some(id)) = self.opencode_newest(copy).await else {
            return Ok(None);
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
                *locked(&self.seen_model) = seen;
                match opencode::reply_of(&export, None) {
                    Some(reply) if reply.is_empty() => {
                        Err(self.failed("the answer of OpenCode has no words"))
                    }
                    reply => Ok(reply),
                }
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
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true);
        opencode::output(cmd, &self.own, OPENCODE_RUN).await
    }

    /// Follows the CLI's journal from `start` until the reply is complete. A reply that ends the
    /// wait (done, or given up on) disarms `abandon`; one cut short leaves it armed.
    async fn read_reply(
        &self,
        start: u64,
        started: u64,
        pasted: &str,
        abandon: &mut Abandon<'_>,
    ) -> Result<String, String> {
        let mut asked = Instant::now();
        let (mut looked, mut gap) = (asked, ALIVE);
        let mut turn = Follow::from(start);
        loop {
            turn.read(self);
            if let Some(mut result) = ripe(&fold(&turn.records), turn.quiet()) {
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
            // The CLI shows a letter it took in its journal. Until then, a screen that still is the one with the
            // paste says the Enter was lost, and it is pressed again; on an empty input it does nothing.
            if !taken(&turn.records) && looked.elapsed() >= gap {
                looked = Instant::now();
                let now = super::consent::picture(self).await;
                // Only the screen the first Enter was let into.
                if now == pasted {
                    gap *= 2;
                    self.unless_cut(async { terminal::keys(self, b"\r").await })
                        .await
                        .ok();
                }
            }
            if pause::is_paused() {
                // Interrupt the CLI; the reply is abandoned and the next message waits for it.
                self.interrupt().await;
                return match self.after_interrupt(turn).await {
                    Some(reply) => {
                        abandon.armed = false;
                        Ok(reply)
                    }
                    None => {
                        self.end_started(started).await;
                        Err(PAUSED.into())
                    }
                };
            }
            if self.revoked() || !self.still_up(&mut asked).await {
                return Err(self.failed("the lane ended or its tmux session is gone"));
            }
            self.touch();
            tokio::time::sleep(POLL).await;
        }
    }

    /// The reply may have been finished just before the interrupt: a finished reply is returned so the
    /// caller keeps it under the letter's request id, and a repeat after the resume does not pay again.
    /// A final stop is given its quiet first ([`ripe`]); an unfinished reply gives `None` at once.
    async fn after_interrupt(&self, mut turn: Follow) -> Option<String> {
        turn.grew = Instant::now();
        let deadline = turn.grew + INTERRUPTED;
        while Instant::now() < deadline {
            tokio::time::sleep(POLL).await;
            turn.read(self);
            let progress = fold(&turn.records);
            let stopped = matches!(
                progress,
                Progress::Done(_)
                    | Progress::Writing {
                        tail: Tail::Stopped { .. },
                        ..
                    }
            );
            match ripe(&progress, turn.quiet()) {
                Some(Ok(reply)) if stopped => return Some(reply),
                None if stopped => {}
                _ => return None,
            }
        }
        None
    }

    /// The lane's failure as the caller is told it: its client gave no answer, in that client's name (F66), never
    /// the cause. The log gets the cause (which step of a turn failed): a fixed phrase, never the letter.
    fn failed(&self, why: &str) -> String {
        eprintln!("lane: turn failed: {why}");
        self.cli.says(Said::Failed)
    }
}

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

/// Writes the value into the flag when dropped.
struct OnDrop<'a>(&'a AtomicBool, bool);
impl Drop for OnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(self.1, Ordering::SeqCst);
    }
}

/// A turn read on in the CLI's journal: its records so far and when the journal last grew.
struct Follow {
    offset: u64,
    records: Vec<Record>,
    grew: Instant,
}
impl Follow {
    fn from(offset: u64) -> Self {
        Self {
            offset,
            records: Vec::new(),
            grew: Instant::now(),
        }
    }
    fn read(&mut self, lane: &NativeLane) {
        let (records, next) = lane.read_from(self.offset);
        if next != self.offset {
            self.offset = next;
            self.records.extend(records);
            self.grew = Instant::now();
        }
    }
    fn quiet(&self) -> Duration {
        self.grew.elapsed()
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
        if self.armed {
            *locked(&self.lane.abandoned) = Some(self.from);
        }
    }
}

/// A turn of a lane that is dropped before it is over leaves the CLI working: Esc stops it, as a pause does.
/// Only the drop of the turn's own future comes here, never a turn that returned.
pub(super) struct Cut(Option<(Arc<NativeLane>, u64)>);
impl Cut {
    pub(super) fn new(lane: &Arc<NativeLane>) -> Self {
        // Taken here: read at the drop it could be another turn's, earlier or later.
        Self(Some((lane.clone(), app_platform::processes::now())))
    }
    /// The turn returned: there is nothing to stop.
    pub(super) fn over(mut self) {
        self.0 = None;
    }
}
impl Drop for Cut {
    fn drop(&mut self) {
        if let Some((lane, since)) = self.0.take()
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            runtime.spawn(async move {
                lane.interrupt().await;
                lane.end_started(since).await;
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

/// What the lane's OpenCode config signs in with.
fn signed(lent: &LaneGateway) -> opencode::Gateway {
    opencode::Gateway {
        url: lent.url().to_owned(),
        token: lent.token().to_owned(),
        model: lent.model().to_owned(),
        anthropic: lent.anthropic(),
        limits: lent.limits(),
    }
}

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
    /// What these lanes' CLIs start is marked with.
    tags: Tags<Key>,
    map: Arc<tokio::sync::Mutex<HashMap<Key, Arc<NativeLane>>>>,
    /// Held over the start of a key's line, so the map is only held to look and to put.
    starting: Arc<Mutex<HashMap<Key, Turn>>>,
    ended: Arc<Mutex<HashMap<Key, End>>>,
    /// How task-copies is asked by a task's lane: its hand-in and the end of its turn (tests give theirs).
    copies: task_copy::Copies,
    /// O5: the gateways of OpenCode lanes; `None` is the slice's runtime (tests give theirs).
    gateways: Option<Gateways>,
    /// F94: the lanes of a downloaded client's trial are a container agent's, with these variables too.
    trial: Option<Vec<(String, String)>>,
    /// Whether these lines are among those that make room for one more.
    registered: Arc<std::sync::OnceLock<()>>,
}

impl capacity::Lines for Lanes {
    fn look(&self, task: bool) -> capacity::Step<'_, (bool, Option<Duration>)> {
        Box::pin(async move {
            let map = self.map.lock().await;
            let idlest = self.idlest(&map, task);
            (!map.is_empty(), idlest.map(|(idle, ..)| idle))
        })
    }

    fn end_idlest(&self, task: bool) -> capacity::Step<'_, bool> {
        Box::pin(async move {
            let found = {
                let mut map = self.map.lock().await;
                let idlest = self.idlest(&map, task);
                idlest.and_then(|(_, k, held)| map.remove(&k).map(|l| (k, l, held)))
            };
            let Some((k, lane, _held)) = found else {
                return false;
            };
            lane.ends_for("memory");
            lane.stop().await;
            self.mark(k, End::Stopped);
            true
        })
    }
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
    held: HeldElsewhere,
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
        if let Some(ending) = self.ending() {
            ending.await;
        }
    }

    /// The end of the mark the turn opened, once.
    fn ending(&mut self) -> Option<impl Future<Output = ()> + Send + 'static> {
        let (agent, task, token) = self.opened.take()?;
        let (lanes, held) = (self.lanes.clone(), self.held.clone());
        Some(async move {
            if !held(&agent, &task, &token) {
                lanes.end_unheld(&agent, &task, &token).await;
            }
        })
    }
}

impl Drop for Opening {
    /// The turn's future went before its end (the client left): the same end, off this drop, on the
    /// runtime the turn ran on. Never a panic here: without a runtime the mark stays stale by boot.
    fn drop(&mut self) {
        if let Some(ending) = self.ending()
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            drop(runtime.spawn(ending));
        }
    }
}

/// A lane's task: the task, the token of the turn it started with (H2), and how it reaches task-copies.
struct LaneTask {
    task: String,
    /// H2b: the token of the turn the lane goes on under; a later turn in it hands it its own.
    token: Mutex<String>,
    way: task_copy::Copies,
}

/// A lane nobody works with or looks at this long ends; one with a reply running never does.
const IDLE: Duration = Duration::from_secs(30 * 60);

impl Lanes {
    /// For tests: lanes that ask a task-copies of the test's own.
    #[cfg(test)]
    pub(super) fn over_copies(copies: task_copy::Copies) -> Self {
        Self {
            copies,
            ..Self::default()
        }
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

    /// Whoever holds it is the only one that starts, keeps or replaces the line of `key`.
    fn turn_of(&self, key: &Key) -> Turn {
        let mut starting = locked(&self.starting);
        // The keys nobody holds any more go here, however their start ended.
        starting.retain(|_, turn| Arc::strong_count(turn) > 1);
        starting.entry(key.clone()).or_default().clone()
    }

    /// The turn of `key` if nobody has it: held while its line is ended for being idle, so a new start on
    /// the same socket waits until the old one is gone.
    fn hold(&self, key: &Key) -> Option<tokio::sync::OwnedMutexGuard<()>> {
        self.turn_of(key).try_lock_owned().ok()
    }

    /// The longest idle line that may be ended now: no reply running, not even one its request left behind,
    /// nothing starting under its key, and nobody looking at its terminal.
    fn idlest(
        &self,
        map: &HashMap<Key, Arc<NativeLane>>,
        task: bool,
    ) -> Option<(Duration, Key, tokio::sync::OwnedMutexGuard<()>)> {
        map.iter()
            .filter(|(k, l)| {
                (!task || console::of_task(k.3.as_deref()).is_some())
                    && !l.busy()
                    && !l.unasked.load(Ordering::SeqCst)
                    && !terminal::watched(l.as_ref())
                    && !l.unfinished()
            })
            .filter_map(|(k, l)| Some((l.idle_for(), k.clone(), self.hold(k)?)))
            .max_by_key(|(idle, ..)| *idle)
    }

    /// Waits for the lines `pick` names that are being started now, so what looks for a line or ends it
    /// does not miss one.
    async fn started(&self, pick: impl Fn(&Key) -> bool) {
        let turns: Vec<Turn> = {
            let starting = locked(&self.starting);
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
        lane.hand_in().await
    }

    /// The task-copies the lanes ask, for a hand-in outside a lane (a Codex line's).
    pub(super) fn copies(&self) -> task_copy::Copies {
        self.copies
    }

    /// Liza B (captain, 2): the hand-in again, never a turn of the CLI. The task's live lane hands in
    /// (`busy` while its turn runs); with none left, the copy is opened as the work turn, handed in, and
    /// that turn ends at once. What the clone holds stays whatever the answer.
    pub(super) async fn hand_in_again(&self, agent: &str, task: &str) -> Value {
        if let Some(lane) = self.task_lane(agent, task).await {
            return lane
                .hand_in()
                .await
                .unwrap_or_else(|| hand_in::answer(Err("no_copy")));
        }
        let copies = self.copies;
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
                hand_in::run(&copy, &root, &home, agent, task, &copies).await
            }
            Err(_) => Err("storage"),
        };
        drop(copy);
        task_copy::end_turn_aside(copies.call, agent, task, token).await;
        hand_in::answer(done)
    }

    /// The guard of a chat turn's opening of a task's copy ([`Opening`]).
    #[cfg(test)]
    pub(super) fn opening(&self) -> Opening {
        self.opening_beside(Arc::new(|_: &str, _: &str, _: &str| false))
    }

    /// Like [`Lanes::opening`], beside lines outside these lanes that may hold the mark (`held`: the
    /// task's Codex lines, seam 3).
    pub(super) fn opening_beside(&self, held: HeldElsewhere) -> Opening {
        Opening {
            lanes: self.clone(),
            opened: None,
            held,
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
        task_copy::end_turn_aside(self.copies.call, agent, task, token.to_owned()).await;
    }

    fn mark(&self, key: Key, end: End) {
        locked(&self.ended).insert(key, end);
    }

    /// The live lane for this work, started if there is none. A lane that runs with another
    /// model or effort is joined as it is: only a turn changes it ([`Lanes::end_other`]).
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
        let name = task.as_ref().map(|t| t.task.clone());
        self.ensure_at(target, agent, spec, task, name.as_deref())
            .await
    }

    /// The lane of the line named `line`; a task's comes with its work.
    pub(super) async fn ensure_at(
        &self,
        target: &Target,
        agent: &str,
        spec: Spec,
        task: Option<TaskWork>,
        line: Option<&str>,
    ) -> Result<(Arc<NativeLane>, bool), String> {
        let key = (
            target.id.clone(),
            agent.to_owned(),
            spec.cli,
            line.map(str::to_owned),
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
            let held = existing.copy.as_ref().map(|copy| copy.identity());
            let same_copy = held == task.as_ref().map(|now| now.dir.identity());
            // So does the address of the ship's repository in its environment; a reply still running keeps it.
            let moved =
                !existing.unfinished() && existing.vault.as_ref().is_some_and(|v| v.moved(agent));
            // A line with a late paste in its input takes no more letters either: the next would go after it.
            let fit = same_copy
                && !moved
                && !existing.spent.load(Ordering::SeqCst)
                && !super::consent::drawn_late(existing.as_ref()).await;
            if fit && existing.alive().await {
                // H2b: this turn's token is the lane's from now on; its earlier mark ends after that.
                if let Some(work) = task {
                    existing.adopt(work.token).await;
                }
                return Ok((existing, false));
            }
            self.map.lock().await.remove(&key);
            self.mark(key.clone(), End::Stopped);
            existing.stop().await;
        }
        // F94: a downloaded client is checked again before each new lane.
        let program = spec.cli.program(&spec.bin, &spec.lead);
        if !super::clients::usable(program.to_owned()).await {
            return Err(CHANGED_CLIENT.into());
        }
        self.registered.get_or_init(|| {
            let lanes = self.clone();
            capacity::register(move || Some(Arc::new(lanes.clone())));
        });
        let size = match spec.cli {
            Cli::OpenCode => capacity::OPENCODE_LINE,
            _ => capacity::LINE,
        };
        let Some(place) = capacity::room(size, line.is_none()).await else {
            return Err(BUSY.into());
        };
        let crew = line == Some(console::CREW);
        match NativeLane::start(agent, target, spec, (task, crew), self).await {
            Ok(lane) => {
                place.started(agent);
                *locked(&lane.place) = Some(place);
                locked(&self.ended).remove(&key);
                self.map.lock().await.insert(key, lane.clone());
                let fresh = lane.cli != Cli::Antigravity || lane.agy_conversation().is_none();
                Ok((lane, fresh))
            }
            Err(e) => {
                // A fixed phrase, never a path or a secret.
                eprintln!("lane: start: {e}");
                self.mark(key, End::Unavailable);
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
    pub(super) async fn status(&self, profile: &str, agent: &str, cli: Cli, tasks: bool) -> Status {
        let (key, found) = {
            let map = self.map.lock().await;
            let lines: Vec<_> = map
                .iter()
                .filter(|((p, a, c, _), _)| p == profile && a == agent && *c == cli)
                .map(|((_, _, _, line), lane)| (line.as_deref(), lane.busy()))
                .collect();
            let line = console::shown_line(&lines, tasks).map(str::to_owned);
            let key = (profile.to_owned(), agent.to_owned(), cli, line);
            let found = map.get(&key).cloned();
            (key, found)
        };
        let dead = match found {
            Some(lane) if lane.alive().await => return Status::Live(lane),
            // Only the dead lane itself ends; one a newer request replaced stays.
            Some(lane) => {
                self.end_where("ended by itself", |_, l| std::ptr::eq(l, lane.as_ref()))
                    .await;
                Some(End::Stopped)
            }
            None => None,
        };
        let ended = locked(&self.ended).get(&key).copied();
        ended.or(dead).map_or(Status::None, Status::Ended)
    }

    /// Ends lanes nobody has used for a long time, except those with a reply running or an open terminal, and
    /// the ones that serve no further turn as soon as theirs is over, watched or not.
    pub(super) async fn reap(&self) {
        self.end_where("idle or spent", |_, lane| {
            (lane.spent.load(Ordering::SeqCst) && !lane.unfinished())
                || (lane.idle_for() >= IDLE && !terminal::watched(lane))
        })
        .await;
    }

    /// The lines of finished tasks end at once: nobody speaks in them again, and each would keep its memory
    /// and its mark on the task's copy. One still at a command is left to it.
    pub(super) async fn end_finished(&self, finished: &std::collections::HashSet<String>) {
        self.end_where("task finished", |(_, _, _, task), lane| {
            task.as_ref().is_some_and(|task| finished.contains(task)) && !lane.unfinished()
        })
        .await;
    }

    /// Before a turn that names another model or effort than its line runs with: the line ends as an idle one
    /// does, and the turn starts a new one. `None` is a setting the turn does not name; `Some(None)` is the
    /// CLI's own choice. A line at a turn is left as it is until the next.
    pub(super) async fn end_other(
        &self,
        work: &Key,
        model: Option<Option<&str>>,
        effort: Option<Option<&str>>,
    ) {
        // An OpenCode line runs the model its gateway lets through, whatever a turn names.
        if work.2 == Cli::OpenCode {
            return;
        }
        self.end_where("another model or effort", |key, lane| {
            key == work
                && !lane.unfinished()
                && (model.is_some_and(|m| m != lane.model())
                    || effort.is_some_and(|e| e != lane.effort()))
        })
        .await;
    }

    /// Ends the picked lanes that have no reply running.
    async fn end_where(&self, why: &'static str, pick: impl Fn(&Key, &NativeLane) -> bool) {
        let gone: Vec<_> = {
            let mut map = self.map.lock().await;
            let keys: Vec<_> = map
                .iter()
                .filter(|(k, l)| !l.busy() && pick(k, l))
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
            lane.ends_for(why);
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

    /// The picked lanes serve no further turn. An idle one ends now; one in the middle of a turn, also one its
    /// request left behind, finishes it and ends after ([`Lanes::reap`], or the next turn).
    async fn retire(&self, pick: impl Fn(&Key, &NativeLane) -> bool) {
        self.revoke_where(|key, lane| {
            if !pick(key, lane) {
                return false;
            }
            lane.spent.store(true, Ordering::SeqCst);
            !lane.unfinished()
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

    /// The file of the agent's running lane of this client, one on another file than `current` before the
    /// others.
    pub(super) async fn line(
        &self,
        agent: &str,
        cli: Cli,
        current: Option<&Path>,
    ) -> Option<PathBuf> {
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
                running = Some(lane.program().to_owned());
            }
        }
        running
    }

    /// The sign-in is taken away: what the lines of the profile left running goes too.
    pub(super) fn end_left(&self, profile: &str) {
        self.tags.end(|(p, _, _, _)| p == profile);
    }

    /// Every lane of a profile ends (profile changed, removed, signed in again, forgotten).
    pub(super) async fn revoke_profile(&self, profile: &str) {
        self.revoke(|(p, _, _, _)| p == profile).await;
        for (key, end) in locked(&self.ended).iter_mut() {
            if key.0 == profile {
                *end = End::Revoked;
            }
        }
    }

    /// Every lane of members excluded from the crew ends, whatever the profile.
    pub(super) async fn revoke_excluded(&self) {
        let out = app_core::exclusion::excluded();
        if !out.is_empty() {
            self.revoke(|(_, a, _, _)| out.contains(a)).await;
            self.tags.end(|(_, a, _, _)| out.contains(a));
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
    /// the turn is held or its copy opened, so a turn that cannot run costs nothing. Nothing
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
        let its = |key: &Key| key.1 == agent && key.3.as_deref() == Some(task);
        self.revoke(its).await;
        // A lane that ended by itself (idle) before left its folder too.
        let mut over = Vec::new();
        locked(&self.ended).retain(|key, _| {
            let gone = its(key);
            if gone {
                over.push(key.clone());
            }
            !gone
        });
        for (profile, agent, cli, task) in over {
            let rel = lane_dir(&profile, &agent, cli, task.as_deref());
            drop_temp(&rel);
            if let Ok(root) = lanes_root() {
                let _ = root.remove_dir_all(rel);
            }
        }
        self.tags.end(its);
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
    pub(super) async fn stop_unassigned(&self, crew: &Value) {
        // The ship's agent on a joined computer has no seat in that computer's crew: the ship says where it works.
        let ours = |agent: &str| !super::mirror::peer_alias(agent);
        self.revoke_where(|(_, agent, _, _), _| {
            // Full work does not hang on the assignment: only a removed or moved agent ends.
            ours(agent)
                && (assignment::assignment(crew, agent).is_none()
                    || super::machine::bound_elsewhere(crew, agent))
        })
        .await;
        // Only an agent the crew no longer has: a move keeps what was left running.
        let members = crew["members"].as_array();
        self.tags.end(|(_, agent, _, _)| {
            ours(agent) && members.is_some_and(|all| !all.iter().any(|m| m["id"] == agent.as_str()))
        });
    }

    async fn revoke(&self, pick: impl Fn(&Key) -> bool) {
        self.started(&pick).await;
        self.revoke_where(|k, _| pick(k)).await;
    }

    async fn revoke_where(&self, pick: impl Fn(&Key, &NativeLane) -> bool) {
        let picked = |key: &Key, lane: &mut Arc<NativeLane>| pick(key, lane);
        let gone: Vec<_> = self.map.lock().await.extract_if(picked).collect();
        for (k, lane) in gone {
            lane.stop().await;
            self.mark(k, End::Revoked);
        }
    }
}

#[cfg(test)]
#[path = "../tests/lane_tests.rs"]
pub(super) mod tests;

#[cfg(test)]
#[path = "../tests/lane_words_tests.rs"]
mod words_tests;
