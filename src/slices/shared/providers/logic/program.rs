//! A turn whose console the core's program holds: providers says what the agent is (`declare`) and takes how
//! its turn ended (`turn_ended`). What a turn needs before it, and what follows it, is what a chat's turn has.

use super::{
    ActivityState, Shared, activity, assignment, attachments, chat, claude, clients, consent,
    failure, pause, places, profiles, replay, runtime::filters::Redactor, session, tokens, usage,
    vault_line,
};
use app_core::exclusion;
use app_platform::{
    aicore::{Aicore, Error, State, Turn, known_as, letter_turn, secret_values},
    storage::Store,
};
use axum::{http::StatusCode, response::Response};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    path::PathBuf,
    sync::Mutex,
    time::Duration,
};

const SLICE: &str = "shared/providers";
const BOOK: &str = "state/providers.program.json";
/// The ends of turns that are remembered, so that one told twice changes nothing.
const ENDS: usize = 200;
/// How often a chat's turn asks where it stands.
const LOOK: Duration = Duration::from_millis(100);
/// How long a sign-out or a move waits for the program to say whether it is at a turn.
const ASKED_MOST: Duration = Duration::from_secs(5);

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Book {
    agents: BTreeMap<String, Declared>,
    /// The turns declared and not ended.
    turns: BTreeMap<String, Open>,
    /// What each end told was answered with, by `turn:n`.
    ends: Vec<(String, Value)>,
    /// The client's file each name the program knows was last declared with.
    programs: BTreeMap<String, PathBuf>,
    /// When the owner last signed each profile in anew.
    signed: BTreeMap<String, i64>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Open {
    profile: String,
    agent: String,
    /// The task is the ship's: its work goes back through the mail, not into a hand-in here.
    received: bool,
    task: Option<String>,
    /// Where it works: no answer of it names the place.
    work: PathBuf,
    /// What its letter brought that the talk did not have.
    brought: String,
    /// The instructions its talk has heard once this letter is answered.
    standing: String,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Declared {
    /// The lowest life of the agent that still counts, less one.
    lives: u64,
    /// Excluded, and the program was told.
    gone: bool,
    tasks: Vec<String>,
    /// The files with secret values its lines were ever started with.
    secrets: BTreeSet<String>,
    /// What each of its talks is of and the system text it began with, the talk named by its task or by nothing.
    talks: BTreeMap<String, (String, String)>,
    /// What each talk has heard since: the parts its letters brought, none brought again, and its latest
    /// instructions, those it began with or those a letter brought.
    heard: BTreeMap<String, (String, String)>,
    /// The model and the effort it was last declared with.
    model: Option<String>,
    effort: Option<String>,
}

impl Declared {
    fn life(&self) -> u64 {
        self.lives + 1
    }
}

/// One look at or change of what is kept. `None`: it cannot be read or written.
fn book<T>(act: impl FnOnce(&mut Book) -> T) -> Option<T> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let store = Store::current().for_slice(SLICE).ok()?;
    let kept = store.read_json::<Book>(BOOK);
    let kept = kept.map_err(|e| eprintln!("providers: the book of turns cannot be read: {e}"));
    let mut book = kept.ok()?.unwrap_or_default();
    let before = serde_json::to_vec(&book).ok()?;
    let out = act(&mut book);
    if serde_json::to_vec(&book).ok()? != before {
        store.write_json(BOOK, &book).ok()?;
    }
    Some(out)
}

pub(super) async fn operation(state: &Shared, op: &str, input: &Value) -> Value {
    match op {
        "declare" => match declare(state, input).await {
            Ok(said) => said,
            Err(refused) => {
                let said = refusal(refused).await;
                let agent = input["agent"].as_str().unwrap_or_default();
                let (status, why) = (
                    &said["refused"]["status"],
                    &said["refused"]["body"]["error"],
                );
                eprintln!("providers: {agent} was not declared: {status} {why}");
                said
            }
        },
        _ => turn_ended(state, input).await,
    }
}

/// The mark of a turn in its task's copy is named by the turn, so it is the same after a restart.
fn mark_token(turn: &str) -> String {
    use ring::digest::{SHA256, digest};
    app_platform::ports::linking::hex(&digest(&SHA256, turn.as_bytes()).as_ref()[..16])
}

/// A refused `declare` says what a chat's turn would answer, to be read by the same rule.
async fn refusal(refused: Response) -> Value {
    let status = refused.status().as_u16();
    let body = axum::body::to_bytes(refused.into_body(), 4096).await;
    let body: Value = body
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    json!({ "refused": { "status": status, "body": body } })
}

/// The member of this server's crew, the profile it works on and whether it leads.
async fn own_member(state: &Shared, agent: &str) -> Result<(Value, String, bool), Response> {
    let crew = super::crew_now(state).await;
    let crew = crew.ok_or_else(|| failed("The crew cannot be read"))?;
    let excluded = || super::refused_as("The agent is not in the crew", "excluded");
    let members = crew["members"].as_array();
    let member = members
        .and_then(|all| all.iter().find(|m| m["id"] == agent))
        .ok_or_else(excluded)?;
    let assigned = assignment::assignment(&crew, agent)
        .filter(|assigned| !assigned.excluded)
        .ok_or_else(excluded)?;
    let officer = app_platform::documents::first_officer("shared/crew");
    let leads = officer.as_deref() == Some(agent);
    Ok((member.clone(), assigned.profile_id, leads))
}

/// What keeps the turn from being declared here and now.
fn failed(what: &str) -> Response {
    super::fail(StatusCode::INTERNAL_SERVER_ERROR, what)
}

/// The model and the effort the program was last told of the agent.
pub(super) fn told(agent: &str) -> (Option<String>, Option<String>) {
    let told = book(|book| {
        let record = book.agents.get(agent)?;
        Some((record.model.clone(), record.effort.clone()))
    });
    told.flatten().unwrap_or_default()
}

/// What no answer and no screen of `agent` shows: tokens, `paths`, and what stands in the files with secrets
/// that the agent was given.
pub(super) fn redactor(agent: &str, paths: &[&str]) -> Redactor {
    let files = book(|book| Some(book.agents.get(agent)?.secrets.clone()));
    let files = files.flatten().unwrap_or_default();
    let values = secret_values(&files);
    let mut hidden = paths.to_vec();
    hidden.extend(values.iter().map(|value| value.trim()));
    Redactor::with_token_scrub(&hidden)
}

/// The task whose turn is open for the agent, if one is: its console is another than the chat's.
pub(super) fn open_task(agent: &str) -> Option<String> {
    let task = book(|book| {
        let mut open = book.turns.values().filter(|open| open.agent == agent);
        open.find_map(|open| open.task.clone())
    });
    task.flatten()
}

/// Whether a turn of the agent on the task is not ended: the program still names the files of its line.
pub(super) fn holds_task(agent: &str, task: &str) -> bool {
    let holds = book(|book| {
        let mut open = book.turns.values();
        open.any(|open| open.agent == agent && open.task.as_deref() == Some(task))
    });
    // A book that cannot be read ends no line.
    holds.unwrap_or(true)
}

/// The program may start `file` for `name` again: a turn that waits, or a console begun anew.
pub(super) fn declared_with(name: &str, file: PathBuf) {
    book(|book| book.programs.insert(name.to_owned(), file));
}

/// The client files the program was told to start: none of them is removed by an update.
pub(super) fn declared_files() -> Vec<PathBuf> {
    let files = book(|book| book.programs.values().cloned().collect());
    files.unwrap_or_default()
}

/// The owner signed `profile` in anew. Nothing else tells the program of it (the client renews the sign-in
/// by itself), so the next declaration differs: a console at rest begins anew, one at work after its turn.
pub(super) fn signed_anew(profile: &str) {
    let now = chrono::Utc::now().timestamp();
    book(|book| book.signed.insert(profile.to_owned(), now));
}

/// A console that is opened gets the declaration a turn would: the same one changes nothing, a new one the
/// program takes up by itself. When it cannot be made, the program keeps the one it has.
pub(super) async fn declare_at_open(state: &Shared, agent: &str) {
    let said = operation(state, "declare", &json!({ "agent": agent })).await;
    if let (Some(program), false) = (&state.views.program, said["declared"].is_null()) {
        let _ = program.put_agent(agent, &said["declared"]).await;
    }
}

/// Instructions other than the talk heard last stand before the letter.
fn with_instructions(said: String, heard: &str, standing: &str) -> String {
    match standing {
        standing if standing.is_empty() || standing == heard => said,
        standing => format!("{standing}\n\n{said}"),
    }
}

async fn declare(state: &Shared, input: &Value) -> Result<Value, Response> {
    let text = |key: &str| input[key].as_str().filter(|said| !said.is_empty());
    let Some(agent) = text("agent") else {
        return Err(super::fail(StatusCode::BAD_REQUEST, "Invalid turn"));
    };
    // Without a turn: a console is being opened.
    let turn = text("turn");
    let task = text("task");
    // On a joined computer the agent is not in the crew: the ship says who it is, whether it leads, and which
    // sign-in of this computer it works on.
    let sent = input.get("member").filter(|member| member.is_object());
    // A chat's turn names the sign-in and the model itself, on whichever computer it is.
    let chat_asks = input.get("chat").filter(|chat| chat.is_object());
    let (member, profile, leads) = match (sent, chat_asks) {
        (Some(member), _) => {
            let profile = text("profile").ok_or_else(|| failed("No sign-in is named"))?;
            (member.clone(), profile.to_owned(), input["leads"] == true)
        }
        (None, Some(asked)) => {
            let profile = text("profile").ok_or_else(|| failed("No sign-in is named"))?;
            let own = own_member(state, agent).await.ok();
            let (mut member, _, leads) = own.unwrap_or_else(|| (json!({}), String::new(), false));
            for key in ["model", "effort"] {
                if asked[key].is_string() {
                    member[key] = asked[key].clone();
                }
            }
            (member, profile.to_owned(), leads)
        }
        (None, None) => own_member(state, agent).await?,
    };
    state.reconcile_memory(agent).await;
    if sent.is_none() && super::works_elsewhere(state, agent).await {
        let why = super::machine::WORKS_ELSEWHERE;
        return Err(super::refused_as(why, "other_machine"));
    }
    let received = task.is_some()
        && (sent.is_some() || chat_asks.is_some_and(|asked| asked["received"] == true));
    let request = json!({
        "agentId": agent, "taskId": task, "model": member["model"], "effort": member["effort"],
        "received": received,
    });
    let copy = super::task_work(state, &request).await?;
    let (_listed, target) = super::target_of(state, &profile, &request).await?;
    let opencode = matches!(
        target.kind.as_str(),
        "api" | "glm" | "custom_api" | "local_model"
    );
    if !matches!(
        target.kind.as_str(),
        "claude" | "plan" | "codex_api" | "kimi" | "antigravity"
    ) && !opencode
    {
        let why = "The core's program does not drive this client yet";
        return Err(super::refused_as(why, "unsupported"));
    }
    let token = mark_token(turn.unwrap_or(agent));
    let (copy, _) = super::make_ready(state, &request, &target, agent, copy, token).await?;
    let role = leads.then_some(assignment::ORCHESTRATOR_EFFORT);
    let request = assignment::fit_request(&target.kind, &target.id, request, role);
    let (model, effort) = match target.kind.as_str() {
        "claude" => claude::options(&request).map_err(|e| failed(&e))?,
        _ => (chosen(&request, "model"), chosen(&request, "effort")),
    };
    let work = match &copy {
        Some((dir, ..)) => dir.path().to_path_buf(),
        None => {
            places::desk(&target.id, agent, None).ok_or_else(|| failed("No folder to work in"))?
        }
    };
    let standing = app_platform::work::standing_instructions(&member);
    let standing = standing.map_err(|_| failed("The instructions cannot be composed"))?;
    // A client whose system text changes is started anew, and Codex loses its talk with it: the text stays what
    // the talk began with, by a letter or by a console opened, until the sign-in, the folder, the memory or the
    // life is another. What it lacks goes with the letter: a standing part of it, or instructions changed since.
    let message = input["message"].as_str();
    let mut system = chat::standing_of(message.unwrap_or_default(), "");
    if !standing.is_empty() && !system.contains(&standing) {
        system.push(standing.clone());
    }
    let system = system.join("\n\n");
    let held = book(|book| {
        let record = book.agents.entry(agent.to_owned()).or_default();
        let reset = app_core::exclusion::memory_reset_at(agent);
        let of = format!(
            "{}\n{}\n{reset}\n{}",
            target.id,
            work.display(),
            record.life()
        );
        let name = task.unwrap_or_default().to_owned();
        let talk = record.talks.entry(name.clone()).or_default();
        if talk.0 != of {
            *talk = (of, system);
            let begun = (String::new(), standing.clone());
            record.heard.insert(name.clone(), begun);
        }
        let text = talk.1.clone();
        (text, record.heard.get(&name).cloned().unwrap_or_default())
    })
    .ok_or_else(|| failed("The turn cannot be written down"))?;
    let (held, (told, heard)) = held;
    // Kimi and Antigravity have no system place of their own for the ship's text: every letter carries all of it.
    let carried = matches!(target.kind.as_str(), "kimi" | "antigravity");
    let has = match carried {
        true => held.clone(),
        false => format!("{held}\n\n{told}"),
    };
    let mut brought = Vec::new();
    if let Some(said) = message {
        app_core::standing::sift(said, |part| {
            if !has.contains(part) {
                brought.push(part.to_owned());
            }
            false
        });
    }
    let chosen = (model, effort);
    let place = work.clone();
    let letters = carried.then(|| held.clone());
    let system = held;
    let mut key_file = None;
    let declared = match target.kind.as_str() {
        "claude" => claude_of_program(&target, agent, task, work, system, chosen),
        "kimi" => {
            let program = clients::Client::Kimi.installed();
            kimi_of_program(&target, program, agent, task, work, model)
        }
        "antigravity" => {
            let program = clients::Client::Antigravity.installed();
            antigravity_of_program(&target, program, agent, task, work, chosen)
        }
        _ if opencode => {
            let program =
                super::runtime::opencode_bin().map_err(|_| failed("OpenCode is not here"))?;
            let provider = state.runtime.direct(&target, agent).await;
            let mut provider = provider.ok_or_else(|| failed("The profile is not connected"))?;
            // On an API profile the model is the member's to choose.
            if let Some(model) = chosen.0.filter(|_| target.kind == "api") {
                provider.endpoint.model = model.to_owned();
                provider.endpoint.served.clear();
            }
            let file = provider.key.as_ref();
            key_file = file.map(|file| file.to_string_lossy().into_owned());
            opencode_of_program(&target, program, agent, task, work, system, &provider)
        }
        _ => {
            let program = session::codex_bin_path().map_err(|e| failed(&e))?;
            let mut declared =
                codex_of_program(&target, program, agent, task, work, system, chosen);
            if target.kind == "codex_api" {
                let line = state.runtime.codex_line(&target, agent);
                let line = line.ok_or_else(|| failed("The profile is not connected"))?;
                at_endpoint(&mut declared, line);
            }
            declared
        }
    };
    let files = declared["secrets"].as_object().into_iter().flatten();
    let mut files: Vec<String> = files
        .filter_map(|(_, file)| file.as_str().map(str::to_owned))
        .collect();
    // OpenCode's key is named in its settings and not among the secrets.
    files.extend(key_file);
    if let Some(file) = declared["program"].as_str() {
        declared_with(&known_as(agent, task), file.into());
    }
    let life = book(|book| {
        let record = book.agents.entry(agent.to_owned()).or_default();
        record.secrets.extend(files);
        // Hired again: the life the program's floor now stands at.
        record.gone = false;
        if let Some(task) = task
            && !record.tasks.iter().any(|known| known == task)
        {
            record.tasks.push(task.to_owned());
        }
        record.model = model.map(str::to_owned);
        record.effort = effort.map(str::to_owned);
        let life = record.life();
        if let Some(turn) = turn {
            // A turn declared again without its letter (a look after a restart, another sign-in) keeps what the
            // letter it was given brought.
            let given = message.is_none().then(|| book.turns.remove(turn)).flatten();
            let (brought, standing) = match given {
                Some(open) => (open.brought, open.standing),
                // Heard again in every letter, there is nothing to remember.
                None if carried => (brought.join("\n\n"), String::new()),
                None => (brought.join("\n\n"), standing.clone()),
            };
            let open = Open {
                profile: target.id.clone(),
                agent: agent.to_owned(),
                received,
                task: task.map(str::to_owned),
                work: place,
                brought,
                standing,
            };
            book.turns.insert(turn.to_owned(), open);
        }
        life
    })
    .ok_or_else(|| failed("The turn cannot be written down"))?;
    // Held until `turn_ended`.
    let copied = copy.map(|(dir, _, mark)| {
        mark.keep();
        dir
    });
    let message = message.map(|said| app_core::standing::sift(said, |part| !has.contains(part)));
    // The letter's files are copied beside the agent's work, and its lines name where.
    let message = match (message, turn) {
        (Some(said), Some(_)) => {
            let desk;
            let place = match &copied {
                Some(dir) => dir,
                None => {
                    desk = places::desk_files(&target.id, agent)
                        .ok_or_else(|| failed("No folder to work in"))?;
                    &desk
                }
            };
            let files = attachments::for_turn(place, agent, said).await;
            let (said, outcomes) = files.map_err(|e| failed(&e))?;
            let client = match target.kind.as_str() {
                "claude" => "claude",
                "plan" | "codex_api" => "codex",
                "kimi" => "kimi",
                "antigravity" => "antigravity",
                _ => "opencode",
            };
            attachments::report(agent, client, outcomes).await;
            Some(said)
        }
        (said, _) => said,
    };
    let message = message.map(|said| with_instructions(said, &heard, &standing));
    let message = match &letters {
        Some(system) => message.map(|said| format!("{system}\n\n{said}")),
        None => message,
    };
    let opening = chat::opening(&input["history"]);
    Ok(json!({ "declared": declared, "message": message, "opening": opening, "life": life }))
}

/// The one end of a turn, however it was left: what still runs of it is stopped, and providers is told what it
/// came to. `told`: what the program last said of it, where the caller has that.
async fn end(
    state: &Shared,
    program: &Aicore,
    (agent, task): (&str, Option<&str>),
    turn: &str,
    told: Option<Turn>,
) -> Value {
    let (told, reached) = match told {
        Some(told) => (Some(told), true),
        None => match program.turn(turn).await {
            Ok(found) => (found, true),
            Err(_) => (None, false),
        },
    };
    let running = |told: &Turn| matches!(told.state, State::Waiting | State::Asked);
    let came_to = match &told {
        Some(told) if !running(told) => json!(told.state),
        _ => {
            let stopped = program.stop(turn).await.is_ok();
            // One that cannot be reached may still be at work: its copy stays its own.
            json!(if reached || stopped {
                "stopped"
            } else {
                "unknown"
            })
        }
    };
    let told = told.unwrap_or_default();
    let input = json!({
        "agent": agent, "task": task, "turn": turn, "n": (told.n > 0).then_some(told.n), "state": came_to,
        "again": false, "why": told.why, "text": told.text, "usage": told.usage, "until": told.until,
        "said": told.said,
    });
    turn_ended(state, &input).await
}

/// A turn of a chat that is waited for, ended as any if whoever carries it is broken off.
struct Waited(Option<(Shared, std::sync::Arc<Aicore>, Value)>);

impl Drop for Waited {
    fn drop(&mut self) {
        if let Some((state, program, held)) = self.0.take()
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            runtime.spawn(async move {
                let text = |key: &str| held[key].as_str();
                let of = (text("agent").unwrap_or_default(), text("task"));
                end(&state, &program, of, text("turn").unwrap_or_default(), None).await;
            });
        }
    }
}

/// Asked and not answered yet, or not asked yet: a turn that waits names why, and "behind" and "memory" the core
/// settles by itself.
fn at_it(told: &Turn) -> bool {
    let settles = matches!(told.why.as_deref(), None | Some("behind" | "memory"));
    told.state == State::Asked || (told.state == State::Waiting && settles)
}

/// `POST chat` of a client the program drives: one turn of it, declared and ended as a letter's is, waited
/// for. The letter's mark keeps the turn's id, so what became of it is asked of the program ([`outcome`]).
pub(super) async fn chat(
    state: &Shared,
    replay: Option<&mut replay::Guard>,
    profile: &str,
    request: Value,
) -> Response {
    let Some(program) = state.views.program.clone() else {
        return super::upstream("The core's program is not here".into());
    };
    let agent = request["agentId"].as_str().unwrap_or("standalone");
    let task = request["taskId"].as_str();
    let turn = super::task_copy::new_token();
    let said = declare(
        state,
        &json!({
            "agent": agent, "task": task, "turn": turn, "profile": profile,
            "message": request["message"], "history": request["history"], "chat": request,
        }),
    )
    .await;
    let said = match said {
        Ok(said) => said,
        Err(refused) => return refused,
    };
    // Declared: from here on the turn is ended, however this is left.
    let held = json!({ "agent": agent, "task": task, "turn": turn });
    let mut waited = Waited(Some((state.clone(), program.clone(), held)));
    let mark = replay::Trace {
        session: format!("{}{turn}", replay::PROGRAM_TURN),
        offset: 0,
        store: None,
    };
    let mut replay = replay;
    if let Some(Err(error)) = replay.as_mut().map(|guard| guard.sent(Some(mark))) {
        end(state, &program, (agent, task), &turn, None).await;
        waited.0 = None;
        return super::upstream(error);
    }
    let pause_gen = pause::epoch();
    let crew = request["line"] == "crew";
    let body = letter_turn(agent, task, crew, &said, exclusion::memory_reset_at(agent));
    let put = match program
        .put_agent(&known_as(agent, task), &said["declared"])
        .await
    {
        Ok(()) => program.put_turn(&turn, &body).await.map(drop),
        Err(error) => Err(error),
    };
    let taken = match put {
        Ok(()) => true,
        // It may have been taken: asked.
        Err(Error::Unreached(_)) => !matches!(program.turn(&turn).await, Ok(None)),
        Err(Error::Refused { .. }) => false,
    };
    let not_taken = || super::upstream("The core's program did not take the turn".into());
    if !taken {
        end(state, &program, (agent, task), &turn, None).await;
        waited.0 = None;
        if let Some(guard) = replay {
            guard.refused();
        }
        return not_taken();
    }
    activity::report(agent, ActivityState::Working);
    let told = loop {
        if pause::paused_since(pause_gen) {
            break None;
        }
        match program.turn(&turn).await {
            Ok(Some(told)) if !at_it(&told) => break Some(told),
            // The program has no such turn: there is nothing to wait for.
            Ok(None) => {
                waited.0 = None;
                end(state, &program, (agent, task), &turn, None).await;
                if let Some(guard) = replay {
                    guard.refused();
                }
                activity::report(agent, ActivityState::Failure);
                return not_taken();
            }
            _ => {}
        }
        tokio::time::sleep(LOOK).await;
    };
    let (came_to, why, until) = match &told {
        Some(told) => (
            Some(told.state),
            told.why.clone(),
            told.until.as_ref().and_then(Value::as_i64),
        ),
        None => (None, None, None),
    };
    // One that waits for a limit or a person is stopped by its end: it is the caller's to send again.
    let ended = end(state, &program, (agent, task), &turn, told).await;
    waited.0 = None;
    let Some(came_to) = came_to else {
        activity::report(agent, ActivityState::Cancelled);
        return super::paused_started_response();
    };
    if let Some(reason) = ended["refused"].as_str() {
        activity::report(agent, ActivityState::Failure);
        return super::task_refused(reason);
    }
    if came_to == State::Answered {
        let Some(reply) = ended["text"].as_str() else {
            activity::report(agent, ActivityState::Failure);
            return super::upstream("The client gave no answer".into());
        };
        if let Some(guard) = replay {
            guard.finish(reply);
        }
        activity::report(agent, ActivityState::Finished);
        let mut body = json!({ "reply": reply });
        if !ended["handIn"].is_null() {
            body["handIn"] = ended["handIn"].clone();
        }
        return axum::response::IntoResponse::into_response(axum::Json(body));
    }
    let why = why.as_deref().unwrap_or("no_answer");
    // What a model may have worked on does not go again by itself, whatever it ended for. A task's turn that
    // was asked at all may have changed files; a letter's was worked on when it was broken off or nobody knows.
    let worked = match task {
        Some(_) => came_to != State::Waiting,
        None => matches!(came_to, State::Cut | State::Unknown),
    };
    let (reason, said, reset) = match why {
        // With no time of a reset it may be a busy server or a key without money: what the provider said.
        "limit" => {
            let provider = until.is_none().then(|| ended["said"].as_str()).flatten();
            let said = provider.unwrap_or("The limit is used up");
            (Some(failure::Reason::Limit), said, until)
        }
        "sign_in" => (
            Some(failure::Reason::SignIn),
            "The sign-in is not accepted",
            None,
        ),
        "person" => (None, "The client waits for its owner", None),
        // With no phrase of the ship's own: what the client or the provider said of it.
        why => (None, ended["said"].as_str().unwrap_or(why), None),
    };
    let error = if why == "person" && !worked {
        consent::waits_for_owner()
    } else {
        failure::left(worked, reset, reason, said.to_owned())
    };
    // Refused before any work, as a line's own refusal: the same letter may be given again.
    if failure::nothing_done(&error, task.is_some())
        && let Some(guard) = replay
    {
        guard.refused();
    }
    super::turn_failed(error, |seen| activity::report(agent, seen))
}

/// What became of a letter whose turn the program has, by the turn its mark names; `None`: it names none.
pub(super) async fn outcome(
    state: Option<&Shared>,
    program: Option<&Aicore>,
    replays: &replay::Replays,
    key: &str,
    letter: &replay::Letter,
) -> Option<super::outcome::Outcome> {
    use super::outcome::Outcome;
    let replay::Record::Marked(Some(mark)) = replays.record(key, letter) else {
        return None;
    };
    let turn = mark.session.strip_prefix(replay::PROGRAM_TURN)?;
    let Some(program) = program else {
        return Some(Outcome::Unknown);
    };
    let told = match program.turn(turn).await {
        Ok(Some(told)) => told,
        Ok(None) => return Some(Outcome::NotSent),
        Err(_) => return Some(Outcome::Unknown),
    };
    if at_it(&told) {
        return Some(Outcome::Running);
    }
    let came_to = told.state;
    let mut text = String::new();
    // Whoever waited for it may be gone with the server: it ends here as it would have.
    if let Some(state) = state {
        let open = book(|book| book.turns.get(turn).cloned()).flatten();
        let open = open.unwrap_or_default();
        let of = (open.agent.as_str(), open.task.as_deref());
        let ended = end(state, program, of, turn, Some(told)).await;
        if ended["refused"].is_string() {
            return Some(Outcome::Unknown);
        }
        ended["text"]
            .as_str()
            .unwrap_or_default()
            .clone_into(&mut text);
    }
    Some(match came_to {
        State::Answered => match chat::finalize_reply(&text) {
            Ok(reply) => {
                replays.answer(key, letter, &reply);
                Outcome::Answered(reply)
            }
            Err(_) => Outcome::Unanswered,
        },
        State::Unknown => Outcome::Unknown,
        _ => Outcome::Interrupted,
    })
}

/// What was chosen for the agent; "auto" or nothing leaves it to the client.
fn chosen<'a>(request: &'a Value, key: &str) -> Option<&'a str> {
    let said = request[key].as_str();
    said.filter(|said| !said.is_empty() && *said != "auto")
}

/// Git at a task's work looks for no repository above the copy.
fn ceiling(task: Option<&str>, work: &Path) -> Option<(String, Value)> {
    let above = task.and(work.parent())?;
    Some(("GIT_CEILING_DIRECTORIES".to_owned(), json!(above)))
}

/// The body of the program's `PUT agents`, whatever the console: what a line of the agent is started with.
fn line_of_program(
    console: &str,
    program: PathBuf,
    home: &str,
    work: PathBuf,
    system: String,
    env: Vec<(&str, String)>,
    (agent, task): (&str, Option<&str>),
) -> Value {
    let (line, secrets) = vault_line::of_program(agent, task);
    let env: Map<String, Value> = env
        .into_iter()
        .map(|(name, value)| (name.to_owned(), json!(value)))
        .chain(line.into_iter().map(|(name, value)| (name, json!(value))))
        .chain(ceiling(task, &work))
        .collect();
    let secrets: Map<String, Value> = secrets
        .into_iter()
        .map(|(name, file)| (name, json!(file)))
        .collect();
    json!({
        "console": console,
        "program": program,
        "home": home,
        "work": work,
        "project": true,
        "system": { "extend": system },
        "mind": "off",
        // Each talk has one console that stays between turns, for the letters and for a person.
        "terminal": true,
        "env": env,
        "secrets": secrets,
    })
}

/// What every Codex of ours is started with, as `-c name=value`: its sign-in in a file of its home, full access
/// with no question (the container is the border), nothing told about a turn but to its provider.
pub(super) fn codex_settings() -> Map<String, Value> {
    [
        ("cli_auth_credentials_store", json!("file")),
        ("approval_policy", json!("never")),
        ("sandbox_mode", json!("danger-full-access")),
        ("web_search", json!("live")),
        ("notify", json!([])),
        ("otel.exporter", json!("none")),
        ("otel.log_user_prompt", json!(false)),
    ]
    .into_iter()
    .map(|(name, value)| (name.to_owned(), value))
    .collect()
}

fn codex_of_program(
    target: &profiles::Target,
    program: PathBuf,
    agent: &str,
    task: Option<&str>,
    work: PathBuf,
    system: String,
    (model, effort): (Option<&str>, Option<&str>),
) -> Value {
    let home = target.home.to_string_lossy().into_owned();
    // `HOME` and `CODEX_HOME` are the program's to set, from `home`: a request that names them is refused whole.
    let env = vec![
        ("TERM", "xterm-256color".into()),
        ("COLORTERM", "truecolor".into()),
        ("LANG", "C.UTF-8".into()),
        ("RUST_LOG", "error".into()),
    ];
    let mut declared = line_of_program("codex", program, &home, work, system, env, (agent, task));
    // The program gives each talk a home of its own, with the profile's sign-in linked into it.
    declared["apart"] = json!(true);
    let mut settings = codex_settings();
    if let Some(effort) = effort {
        settings.insert("model_reasoning_effort".into(), json!(effort));
    }
    declared["settings"] = settings.into();
    if let Some(model) = model {
        declared["model"] = json!(model);
    }
    declared
}

/// Codex at an address and with a key of the profile's own: a provider of its settings, the key a secret.
fn at_endpoint(declared: &mut Value, (model, base_url, key): (String, String, PathBuf)) {
    const KEY: &str = "HORNHOOF_LINE_KEY";
    declared["model"] = json!(model);
    declared["secrets"][KEY] = json!(key);
    let settings = &mut declared["settings"];
    settings["model_provider"] = json!("hornhoof");
    settings["model_providers.hornhoof.name"] = json!("Hornhoof");
    settings["model_providers.hornhoof.base_url"] = json!(base_url);
    settings["model_providers.hornhoof.env_key"] = json!(KEY);
    settings["shell_environment_policy.exclude"] = json!([KEY]);
    settings["model_providers.hornhoof.wire_api"] = json!("responses");
    settings["model_providers.hornhoof.requires_openai_auth"] = json!(false);
    settings["model_providers.hornhoof.supports_websockets"] = json!(false);
}

fn kimi_of_program(
    target: &profiles::Target,
    program: PathBuf,
    agent: &str,
    task: Option<&str>,
    work: PathBuf,
    model: Option<&str>,
) -> Value {
    let home = target.home.to_string_lossy().into_owned();
    // `HOME` and `KIMI_CODE_HOME` are the program's to set, from `home`.
    let env = vec![
        ("TERM", "xterm-256color".into()),
        ("COLORTERM", "truecolor".into()),
        ("LANG", "C.UTF-8".into()),
    ];
    let mut declared = line_of_program(
        "kimi",
        program,
        &home,
        work,
        String::new(),
        env,
        (agent, task),
    );
    declared["system"] = json!("keep");
    if let Some(model) = model {
        declared["model"] = json!(model);
    }
    declared
}

/// Antigravity cannot be told a text: it keeps its own prompt, and the letter brings the ship's.
fn antigravity_of_program(
    target: &profiles::Target,
    program: PathBuf,
    agent: &str,
    task: Option<&str>,
    work: PathBuf,
    (model, effort): (Option<&str>, Option<&str>),
) -> Value {
    let home = target.home.to_string_lossy().into_owned();
    let env = vec![
        ("TERM", "xterm-256color".into()),
        ("COLORTERM", "truecolor".into()),
        ("LANG", "C.UTF-8".into()),
    ];
    let whose = (agent, task);
    let mut declared = line_of_program(
        "antigravity",
        program,
        &home,
        work,
        String::new(),
        env,
        whose,
    );
    declared["system"] = json!("keep");
    if let Some(effort) = effort {
        declared["settings"] = json!({ "effort": effort });
    }
    if let Some(model) = model {
        declared["model"] = json!(model);
    }
    declared
}

/// OpenCode asks the provider of its profile itself, with the key from the program's `secrets`.
fn opencode_of_program(
    target: &profiles::Target,
    program: PathBuf,
    agent: &str,
    task: Option<&str>,
    work: PathBuf,
    system: String,
    provider: &super::runtime::Direct,
) -> Value {
    use super::runtime::endpoint::{GLM_BASE, Protocol};
    let home = target.home.to_string_lossy().into_owned();
    let env = vec![("LANG", "C.UTF-8".into())];
    let mut declared =
        line_of_program("opencode", program, &home, work, system, env, (agent, task));
    let (endpoint, limits) = (&provider.endpoint, provider.limits);
    let (sdk, url) = match endpoint.protocol {
        Protocol::Anthropic => ("@ai-sdk/anthropic", format!("{}/v1", endpoint.base_url)),
        Protocol::OpenAi => ("@ai-sdk/openai-compatible", endpoint.base_url.clone()),
    };
    // The SDK refuses a turn without a key, also where the provider takes none.
    let mut options = json!({ "baseURL": url, "apiKey": "none" });
    if let Some(file) = &provider.key {
        let key = format!("{{file:{}}}", file.display());
        options["apiKey"] = json!(key);
        // Another key is another line: the console that holds the old one begins anew.
        declared["env"]["HORNHOOF_MODEL_REVISION"] = json!(endpoint.revision);
        // It takes its key as a bearer's, unlike Anthropic itself.
        if endpoint.base_url == GLM_BASE {
            options["headers"] = json!({ "authorization": format!("Bearer {key}") });
        }
    }
    let id = endpoint.called();
    let model = format!("project/{id}");
    let limit = json!({ "context": limits.context, "output": limits.output });
    declared["settings"] = json!({
        "small_model": model,
        "enabled_providers": ["project"],
        "provider": { "project": {
            "npm": sdk, "name": "Project", "options": options,
            "models": { id: { "name": endpoint.model, "limit": limit } },
        } },
    });
    declared["model"] = json!(model);
    declared["apart"] = json!(true);
    declared
}

/// The body of the program's `PUT agents`: what a line of the agent is started with.
fn claude_of_program(
    target: &profiles::Target,
    agent: &str,
    task: Option<&str>,
    work: PathBuf,
    system: String,
    (model, effort): (Option<&str>, Option<&str>),
) -> Value {
    let home = target.home.to_string_lossy().into_owned();
    let (line, mut secrets) = vault_line::of_program(agent, task);
    let mut env: Map<String, Value> = places::screen_env(&home)
        .into_iter()
        .chain(places::claude_env(&home))
        // The program's own to set, from `home`: a request that names them is refused whole.
        .filter(|(name, _)| !matches!(*name, "HOME" | "CLAUDE_CONFIG_DIR"))
        .map(|(name, value)| (name.to_owned(), json!(value)))
        .collect();
    env.extend(line.into_iter().map(|(name, value)| (name, json!(value))));
    env.extend(ceiling(task, &work));
    if let Some(Some(at)) = book(|book| book.signed.get(&target.id).copied()) {
        env.insert("HORNHOOF_SIGNED_IN".into(), json!(at.to_string()));
    }
    if let Some(effort) = effort {
        env.insert("CLAUDE_CODE_EFFORT_LEVEL".into(), json!(effort));
    }
    if let Some(file) = claude::token_file(&target.home) {
        let file = file.to_string_lossy().into_owned();
        secrets.push(("CLAUDE_CODE_OAUTH_TOKEN".into(), file));
    }
    let secrets: Map<String, Value> = secrets
        .into_iter()
        .map(|(name, file)| (name, json!(file)))
        .collect();
    let mut declared = json!({
        "console": "claude_code",
        "program": claude::Client::installed().binary(),
        "home": home,
        "work": work,
        "project": true,
        "system": { "extend": system },
        // Each talk in a folder of its own; the one sign-in of the home serves them all.
        "apart": true,
        "mind": "off",
        // Each talk has one console that stays between turns, for the letters and for a person.
        "terminal": true,
        "env": env,
        "secrets": secrets,
        // With the ship's own status line: the limits it is told are kept in the profile's home.
        "settings": serde_json::from_str::<Value>(&usage::with_status_line(places::CLAUDE_SETTINGS, &target.home))
            .unwrap_or_default(),
    });
    if let Some(model) = model {
        declared["model"] = json!(model);
    }
    declared
}

/// The status line writes moments after the answer, so the turn's end does not wait for it.
fn limits_after(state: &Shared, target: &profiles::Target) {
    let (limits, home, id) = (state.limits.clone(), target.home.clone(), target.id.clone());
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(2)).await;
        if let Some(value) = usage::taken(&home, chrono::Utc::now().timestamp()) {
            limits.answered(&id, value).await;
        }
    });
}

async fn turn_ended(state: &Shared, input: &Value) -> Value {
    let text = |key: &str| input[key].as_str().unwrap_or_default();
    let (agent, turn, how) = (text("agent"), text("turn"), text("state"));
    let task = input["task"].as_str();
    let end = format!("{turn}:{}", input["n"]);
    // One the program never took has no end of its own: nothing to remember, only to let go.
    let numbered = !input["n"].is_null();
    let told = book(|book| {
        let told = book.ends.iter().find(|(of, _)| numbered && *of == end);
        (
            told.map(|(_, said)| said.clone()),
            book.turns.get(turn).cloned(),
        )
    });
    let Some((told, open)) = told else {
        return Value::Null;
    };
    if let Some(said) = told {
        return marked_kept(said);
    }
    let received = open.as_ref().is_some_and(|open| open.received);
    let target = open
        .as_ref()
        .and_then(|open| profiles::confirmed(&open.profile).ok());
    // The words as a chat's answer says them; none when the client gave none. A letter, a chat and a task get
    // them without the token of the line and without this computer's folders.
    let words = input["text"].as_str();
    let words = words.and_then(|words| chat::finalize_reply(words).ok());
    let shown = |words: &str| {
        let line = app_platform::access::lines::ship().open(agent, task);
        let token = line.as_ref().and_then(|line| line["token"].as_str());
        let folder = |path: Option<&PathBuf>| path.map(|path| path.to_string_lossy().into_owned());
        let home = folder(target.as_ref().map(|target| &target.home)).unwrap_or_default();
        let work = folder(open.as_ref().map(|open| &open.work)).unwrap_or_default();
        redactor(agent, &[token.unwrap_or_default(), &home, &work]).scrub(words)
    };
    let words = words.map(|words| shown(&words));
    let mut said = json!({ "text": words });
    if let Some(words) = input["said"].as_str() {
        said["said"] = json!(shown(words));
    }
    if let Some(target) = &target {
        // A talk apart is in no journal of the profile's home: what it spent is what the program says.
        let keyed = super::runtime::keeps(&target.kind);
        if keyed || target.kind == "claude" {
            tokens::spent(&target.home, spent(&input["usage"]));
        } else {
            tokens::later(&target.home, &target.kind);
        }
        limits_after(state, target);
        // The card says the subscription is used up until then.
        if input["why"] == "limit"
            && let Some(until) = input["until"].as_i64()
        {
            super::limits_cache::shared().used_up(&target.id, until);
        }
        // A key is not signed out: the person replaces it.
        if input["why"] == "sign_in" && !keyed {
            state.clear(&target.id);
            if let Err(e) = profiles::set_connected(&target.id, false) {
                eprintln!("providers: the profile was not closed: {e}");
            }
        }
    }
    // Its console may still be at work: the copy stays its own.
    let over = input["again"] != true && how != "unknown";
    if let Some(task) = task.filter(|_| over && received) {
        if let Err(reason) = super::give_back(agent, task).await {
            said["handIn"] = json!({ "outcome": "refused", "reason": reason, "kept": true });
        }
    } else if let Some(task) = task.filter(|_| over) {
        if how == "answered" {
            said["handIn"] = super::hand_in_task(state, agent, task).await;
        }
        let who = app_platform::documents::crew_principal(agent, agent);
        let copies = state.copies;
        let ends = json!({ "taskId": task, "turnToken": mark_token(turn) });
        let _ = tokio::task::spawn_blocking(move || (copies.call)(&who, "end_turn", ends)).await;
    }
    book(|book| {
        if over {
            // What an answered letter brought is in its talk now.
            if let Some(open) = book.turns.remove(turn)
                && how == "answered"
                && let Some(record) = book.agents.get_mut(agent)
            {
                let talk = open.task.unwrap_or_default();
                let (told, heard) = record.heard.entry(talk).or_default();
                if !open.standing.is_empty() {
                    *heard = open.standing;
                }
                if !told.contains(&open.brought) {
                    told.push_str(&format!("{}\n\n", open.brought));
                }
            }
            // The task's work is done with its copy: nothing holds the client it was told to start.
            if let Some(task) = task {
                book.programs.remove(&known_as(agent, Some(task)));
                if let Some(record) = book.agents.get_mut(agent) {
                    record.talks.remove(task);
                    record.heard.remove(task);
                }
            }
        }
        if numbered {
            book.ends.push((end, said.clone()));
        }
        let over = book.ends.len().saturating_sub(ENDS);
        book.ends.drain(..over);
    });
    marked_kept(said)
}

/// The answer of `turn_ended` names why the work of a received task did not get back to its mail: such a turn
/// is not answered.
fn marked_kept(mut said: Value) -> Value {
    if said["handIn"]["kept"] == true {
        said["refused"] = said["handIn"]["reason"].clone();
    }
    said
}

/// Whether the program has a console at a turn declared on `profile`, of `agent` or of anyone. One that cannot
/// be asked, or does not say in time, may have it.
pub(super) async fn at_work(profile: &str, agent: Option<&str>) -> bool {
    match app_platform::aicore::ship() {
        Some(program) => tokio::time::timeout(ASKED_MOST, asked(&program, profile, agent))
            .await
            .unwrap_or(true),
        None => false,
    }
}

pub(super) async fn asked(program: &Aicore, profile: &str, agent: Option<&str>) -> bool {
    let ours = |open: &Open| open.profile == profile && agent.is_none_or(|a| a == open.agent);
    let turns = book(|book| {
        let turns = book.turns.iter().filter(|(_, open)| ours(open));
        turns.map(|(turn, _)| turn.clone()).collect::<Vec<_>>()
    });
    for turn in turns.unwrap_or_default() {
        match program.turn(&turn).await {
            Ok(Some(told)) if told.state == State::Asked => return true,
            Err(app_platform::aicore::Error::Unreached(_)) => return true,
            _ => {}
        }
    }
    false
}

/// This computer is put out: a turn its program still holds (one waiting for a limit) would go later on the
/// owner's subscription, after the ship has said it does not know its end.
pub(super) async fn stop_turns(program: &Aicore, ship_only: bool) {
    let turns = book(|book| {
        // The ship's agents go here by the names machines lends them.
        let its = |open: &Open| !ship_only || super::screens::peer_alias(&open.agent);
        let turns = book.turns.iter().filter(|(_, open)| its(open));
        turns.map(|(turn, _)| turn.clone()).collect::<Vec<_>>()
    });
    for turn in turns.unwrap_or_default() {
        if let Err(e) = program.stop(&turn).await {
            eprintln!("providers: a turn was not stopped: {e:?}");
        }
    }
}

/// The program's usage as the profile's card counts it.
fn spent(usage: &Value) -> tokens::Counts {
    tokens::Counts {
        input: usage["input"].as_u64(),
        output: usage["output"].as_u64(),
        cache_read: usage["cached"].as_u64(),
        cache_write: None,
    }
}

/// The program is told what may not be known any more: after a memory reset, and at an exclusion, when the
/// agent's life ends. An agent that was never declared has nothing there. Not told, it is told again.
pub(super) async fn floors(agent: &str, excluded: bool) {
    if let Some(program) = app_platform::aicore::ship() {
        tell_floors(&program, agent, excluded).await;
    }
}

pub(super) async fn tell_floors(program: &Aicore, agent: &str, excluded: bool) {
    let found = book(|book| {
        let record = book.agents.get(agent)?;
        (!(excluded && record.gone)).then(|| (record.lives, record.tasks.clone()))
    });
    let Some((lives, tasks)) = found.flatten() else {
        return;
    };
    let lives = lives + u64::from(excluded);
    let floors = json!({
        "life": lives + 1, "generation": exclusion::memory_reset_at(agent), "audiences": {},
    });
    let work = tasks.iter().map(|task| format!("{agent}:{task}"));
    for name in std::iter::once(agent.to_owned()).chain(work) {
        let told = program.floors(&name, &floors).await;
        if matches!(told, Err(app_platform::aicore::Error::Unreached(_))) {
            return;
        }
    }
    book(|book| {
        if let Some(record) = book.agents.get_mut(agent) {
            record.lives = lives;
            record.gone |= excluded;
        }
        if excluded {
            let its = format!("{agent}:");
            book.programs
                .retain(|name, _| name != agent && !name.starts_with(&its));
        }
    });
}

#[cfg(test)]
#[path = "../tests/program_console_tests.rs"]
mod console_tests;
