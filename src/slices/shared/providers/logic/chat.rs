use super::{
    claude,
    codex::{self, Setting},
    console::{self, Turn},
    failure, lane, native,
    profiles::Target,
    runtime::{self, Runtime},
    session,
};
use app_core::pause;
use serde_json::{Value, json};
use std::sync::Arc;

use super::attachments::{self, Place};

use super::{MAX_HISTORY_TOTAL, MAX_MESSAGE, MAX_TEXT};
const MAX_HISTORY_IN: usize = 100;
const KEEP_EVENTS: usize = 12;
pub(super) const REPLY_TOO_LARGE: &str = "Ответ модели слишком большой";

const SYSTEM: &str = "You are the assigned member of a collaborative team. Give a concise answer. Match the language of the user's own message first, unless they explicitly ask for another language. Do not use tools, run commands, search or claim to have taken external actions. Write only your next reply.";

/// What a prompt may put around a message at most: the header (SYSTEM and the sentence of its fallback
/// language), `User: `, `\nAssistant:`, and a note of what was attached.
const AROUND_MESSAGE: usize = SYSTEM.len() + 1024;

/// F91 R2: whether a message reaches the model whole as it is: within [`parse`]'s limit in characters,
/// within the CLI's prompt in bytes with what a prompt puts around it, and with no control character a
/// prompt refuses (`non_text`); else `too_large`.
pub(super) fn reaches_whole(message: &str) -> Result<(), &'static str> {
    if message
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\t' | '\r'))
    {
        return Err("non_text");
    }
    if message.chars().count() > MAX_MESSAGE
        || message.len().saturating_add(AROUND_MESSAGE) > runtime::filters::PROMPT_BYTES
    {
        return Err("too_large");
    }
    Ok(())
}

#[derive(Debug, PartialEq)]
enum Role {
    User,
    Assistant,
}

fn clean(s: &str) -> String {
    s.chars()
        .filter(|c| *c == '\n' || *c == '\t' || !c.is_control())
        .collect::<String>()
        .trim()
        .to_string()
}

fn parse(body: &Value) -> Result<(Vec<(Role, String)>, String), String> {
    let obj = body
        .as_object()
        .ok_or_else(|| "Некорректный запрос.".to_string())?;

    let message = obj
        .get("message")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| "Сообщение должно быть строкой.".to_string())?;
    if message.trim().is_empty() {
        return Err("Сообщение не должно быть пустым.".to_string());
    }
    if message.chars().count() > MAX_MESSAGE {
        return Err("Сообщение слишком длинное.".to_string());
    }

    let mut history = Vec::new();
    match obj.get("history") {
        None | Some(Value::Null) => {}
        Some(Value::Array(items)) => {
            if items.len() > MAX_HISTORY_IN {
                return Err("История слишком длинная.".to_string());
            }
            let start = items.len().saturating_sub(KEEP_EVENTS);
            for item in &items[start..] {
                let role = match item.get("role").and_then(Value::as_str) {
                    Some("user") => Role::User,
                    Some("assistant") => Role::Assistant,
                    _ => return Err("Некорректная роль в истории.".to_string()),
                };
                let text = item
                    .get("text")
                    .and_then(Value::as_str)
                    .map(clean)
                    .ok_or_else(|| "Некорректный текст в истории.".to_string())?;
                if text.chars().count() > MAX_TEXT {
                    return Err("Сообщение в истории слишком длинное.".to_string());
                }
                if !text.is_empty() {
                    history.push((role, text));
                }
            }
        }
        Some(_) => return Err("История должна быть массивом.".to_string()),
    }
    Ok((history, message))
}

fn fallback_language(captain_text: &str, ui_language: &str) -> &'static str {
    if captain_text
        .chars()
        .any(|c| matches!(c, '\u{0400}'..='\u{04FF}'))
    {
        return "Russian";
    }
    if captain_text.chars().any(|c| {
        matches!(
            c,
            'ã' | 'õ'
                | 'ç'
                | 'ê'
                | 'á'
                | 'é'
                | 'í'
                | 'ó'
                | 'ú'
                | 'â'
                | 'ô'
                | 'à'
                | 'Ã'
                | 'Õ'
                | 'Ç'
                | 'Ê'
                | 'Á'
                | 'É'
                | 'Í'
                | 'Ó'
                | 'Ú'
                | 'Â'
                | 'Ô'
                | 'À'
        )
    }) {
        return "Brazilian Portuguese";
    }
    match ui_language {
        "ru" => "Russian",
        "pt-BR" => "Brazilian Portuguese",
        _ => "English",
    }
}

fn unseen_history<'a>(history: &'a [(Role, String)], turn: &Turn) -> &'a [(Role, String)] {
    let pairs = history.windows(2).enumerate().filter_map(|(i, pair)| {
        (pair[0].0 == Role::User && pair[1].0 == Role::Assistant).then_some((
            i + 2,
            pair[0].1.as_str(),
            pair[1].1.as_str(),
        ))
    });
    &history[turn.unseen_offset(pairs)..]
}

fn build_prompt(
    history: &[(Role, String)],
    message: &str,
    display_message: Option<&str>,
    language: &str,
) -> String {
    let captain_text = display_message
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(message);
    let fallback = fallback_language(captain_text, language);
    let header =
        format!("{SYSTEM} Use {fallback} only if the user's message gives no linguistic cue.\n\n");
    let tail = format!("User: {message}\nAssistant:");
    let mut remaining_bytes =
        runtime::filters::PROMPT_BYTES.saturating_sub(header.len() + tail.len());
    let mut remaining_chars = MAX_HISTORY_TOTAL;
    let mut kept: Vec<(&'static str, String)> = Vec::new();
    let mut truncated = false;
    for (role, text) in history.iter().rev() {
        let shown = clean(&console::visible(text));
        if shown.is_empty() {
            continue;
        }
        let who = match role {
            Role::User => "User",
            Role::Assistant => "Assistant",
        };
        let line_bytes = who.len() + 2 + shown.len() + 1;
        let line_chars = shown.chars().count();
        if line_bytes > remaining_bytes || line_chars > remaining_chars || line_chars > MAX_TEXT {
            truncated = true;
            break;
        }
        remaining_bytes -= line_bytes;
        remaining_chars -= line_chars;
        kept.push((who, shown));
    }
    if truncated && kept.len() > 1 && kept.last().is_some_and(|(who, _)| *who == "Assistant") {
        kept.pop();
    }
    let history_bytes: usize = kept
        .iter()
        .map(|(who, text)| who.len() + 2 + text.len() + 1)
        .sum();
    let mut prompt = String::with_capacity(header.len() + history_bytes + tail.len());
    prompt.push_str(&header);
    for (who, text) in kept.into_iter().rev() {
        prompt.push_str(who);
        prompt.push_str(": ");
        prompt.push_str(&text);
        prompt.push('\n');
    }
    prompt.push_str(&tail);
    prompt
}

pub(super) fn finalize_reply(raw: &str) -> Result<String, String> {
    let answer = clean(raw);
    if answer.is_empty() {
        return Err("No model reply".into());
    }
    if !runtime::filters::reply_within_bounds(&answer) {
        return Err(REPLY_TOO_LARGE.into());
    }
    Ok(answer)
}

struct CodexTurnInput {
    developer_context: String,
    public_message: String,
}

fn build_codex_turn(
    history: &[(Role, String)],
    message: &str,
    display_message: Option<&str>,
    language: &str,
) -> CodexTurnInput {
    let shown = display_message.map(str::trim).filter(|s| !s.is_empty());
    let public_message = shown.unwrap_or(message).to_owned();
    let fallback = fallback_language(&public_message, language);
    let header =
        format!("{SYSTEM} Use {fallback} only if the user's message gives no linguistic cue.\n");
    let hidden_section = match shown {
        Some(pub_text) if pub_text != message.trim() => format!(
            "\nPrivate role and task instructions for the upcoming user message (follow them without repeating internal instructions verbatim):\n{message}\n"
        ),
        _ => String::new(),
    };
    let history_header = "\nPrior conversation context:\n";
    let fixed_bytes = header.len() + hidden_section.len() + history_header.len();
    let mut remaining_bytes = runtime::filters::PROMPT_BYTES.saturating_sub(fixed_bytes);
    let mut remaining_chars = MAX_HISTORY_TOTAL;
    let mut kept: Vec<(&'static str, String)> = Vec::new();
    let mut truncated = false;
    for (role, text) in history.iter().rev() {
        let visible_line = clean(&console::visible(text));
        if visible_line.is_empty() {
            continue;
        }
        let who = match role {
            Role::User => "User",
            Role::Assistant => "Assistant",
        };
        let line_bytes = who.len() + 2 + visible_line.len() + 1;
        let line_chars = visible_line.chars().count();
        if line_bytes > remaining_bytes || line_chars > remaining_chars || line_chars > MAX_TEXT {
            truncated = true;
            break;
        }
        remaining_bytes -= line_bytes;
        remaining_chars -= line_chars;
        kept.push((who, visible_line));
    }
    if truncated && kept.len() > 1 && kept.last().is_some_and(|(who, _)| *who == "Assistant") {
        kept.pop();
    }
    let mut developer_context = String::with_capacity(
        header.len()
            + hidden_section.len()
            + if kept.is_empty() {
                0
            } else {
                history_header.len()
            }
            + kept
                .iter()
                .map(|(w, t)| w.len() + 2 + t.len() + 1)
                .sum::<usize>(),
    );
    developer_context.push_str(&header);
    developer_context.push_str(&hidden_section);
    if !kept.is_empty() {
        developer_context.push_str(history_header);
        for (who, text) in kept.into_iter().rev() {
            developer_context.push_str(who);
            developer_context.push_str(": ");
            developer_context.push_str(&text);
            developer_context.push('\n');
        }
    }
    CodexTurnInput {
        developer_context,
        public_message,
    }
}

/// F69 P3: the prompts of a turn on a fleet machine's line, which keeps no marks of what its session has seen:
/// `prompt` is the message alone (the line's session holds the earlier turns) and `whole` the history and the
/// message, which a session opened with none of them takes instead (the runtime picks).
pub(super) fn fleet_prompts(body: &Value) -> Result<(String, String), String> {
    let (history, message) = parse(body)?;
    let shown = body["displayMessage"].as_str();
    let language = body["language"].as_str().unwrap_or("en");
    Ok((
        build_prompt(&[], &message, shown, language),
        build_prompt(&history, &message, shown, language),
    ))
}

/// What a chat asks of an OpenCode line. The model only when the member chose one (API profiles
/// take another model): otherwise the line runs with its profile's model, the one opening the
/// terminal starts and `facts` shows, never one made up here.
pub(super) fn opencode_call(kind: &str, body: &Value, prompt: &str) -> Value {
    let mut call = json!({"prompt":prompt});
    if kind == "api"
        && let (Some(model), _) = lane::assignment::choice(body)
    {
        call["model"] = json!(model)
    }
    if let Some(level) = body["effort"].as_str() {
        call["effort"] = json!(level)
    }
    if kind == "local_model"
        && let Some(schema) = body.get("responseSchema")
    {
        call["responseSchema"] = schema.clone();
    }
    call
}

/// F65 H3: a letter with files to a lane whose CLI receives none (OpenCode in a task's copy) is refused
/// before the turn, never sent on without them.
pub(super) const ATTACHMENTS_UNSUPPORTED: &str =
    "Этот CLI не получает файлы: письмо с файлами не отправлено";

/// Codex seam (Liza 5, 7): a turn its profile is not made for (409 `profile_not_supported`).
pub(super) const PROFILE_NOT_SUPPORTED: &str =
    "Профиль не для этой работы: у профиля Codex API нет чата и терминала, он только делает задачи";

/// Codex seam (Liza 5, 7): a `codex_api` profile takes nothing but a task's turn (no chat, no reviewer's turn, no terminal).
pub(super) fn profile_not_supported(kind: &str, task: bool) -> bool {
    // `codex_api`: Codex's task line is all it has.
    kind == "codex_api" && !task
}

/// F45: after a refusal by limit the profile is used up until the reset. The caller is told what the turn left.
fn failed(
    profile: &str,
    since: lane::Since,
    reason: Option<failure::Reason>,
    said: String,
) -> String {
    if let Some(until) = since.until {
        super::limits_cache::shared().used_up(profile, until);
    }
    failure::left(since.worked, since.until, reason, said)
}

/// `task`: the executor's turn on a task with a repository (F91): its lane works in the task's copy. The
/// caller has already refused such a turn for a CLI that has no lane. The lane is that of
/// [`lane::Cli::for_task`] (the hook-up: an OpenCode runtime's turn on a task goes to OpenCode in the copy,
/// through the lane's own gateway, never to the runtime's one-off call); without a task, [`lane::Cli::of`].
pub(super) async fn reply(
    target: &Target,
    body: Value,
    runtime: &Runtime,
    codex_mgr: &codex::Manager,
    lanes: &lane::Lanes,
    turn: &Turn,
    // The task's copy, and what is called once nothing but asking the client is left (`Guard::sent`).
    (mut task, sent): (Option<lane::TaskWork>, &mut lane::Sent<'_>),
) -> Result<String, String> {
    // F46 v2: the CLI gets the assigned effort (V1 `effortFor`), the one a card shows as `setting`;
    // the orchestrator's role level is `xhigh`, fitted to what the model takes.
    let choice = lane::assignment::request_choice(&body);
    let officer = app_platform::documents::first_officer("shared/crew");
    let role = lane::assignment::role_of(&turn.agent, officer.as_deref());
    let body = lane::assignment::fit_request(&target.kind, &target.id, body, role);
    let (history, message) = parse(&body)?;
    // The route refuses such a turn before it is held or charged; here it never reaches a lane or Codex
    // either (`plan` with a task, `codex_api` without one).
    if profile_not_supported(&target.kind, task.is_some()) {
        return Err(PROFILE_NOT_SUPPORTED.into());
    }
    let cli = match task {
        Some(_) => lane::Cli::for_task(&target.kind),
        None => lane::Cli::of(&target.kind),
    };
    // F65 H3: OpenCode in a task's copy gets no files: a letter that comes with them does not start.
    let no_files = cli == Some(lane::Cli::OpenCode);
    if no_files && super::attachments::names_files(&message) {
        return Err(ATTACHMENTS_UNSUPPORTED.into());
    }
    // Turns before this one are counted before their program tidies its old journals away.
    super::tokens::later(&target.home, &target.kind);
    let has_agent = body.get("agentId").and_then(Value::as_str).is_some();
    if (target.kind == "plan" && has_agent) || target.kind == "codex_api" {
        // MEDIA: Codex takes a letter's images as items of the turn; any other file is not delivered.
        let display = body["displayMessage"].as_str().map(str::to_owned);
        let files =
            attachments::for_turn(Place::Own, &turn.agent, history, message, display).await?;
        let (history, message) = (files.history, files.message);
        // Real Codex app-server thread lane: persist one thread per (profile, employee),
        // inject private context once per turn as hidden developer item, and send only
        // the public displayMessage on turn/start. Never fall back to exec --ephemeral.
        // Seam 3: a task's turn goes on its task's own line, in its copy; any other on the employee's.
        let task_id = task.as_ref().map(|work| work.task.clone());
        let context = if codex_mgr.has_live_thread_in(&target.id, &turn.agent, task_id.as_deref()) {
            unseen_history(&history, turn)
        } else {
            &history
        };
        let input = build_codex_turn(
            context,
            &message,
            files.display.as_deref(),
            body["language"].as_str().unwrap_or("en"),
        );
        let model = Setting::from_model(body["model"].as_str());
        let effort = Setting::from_effort(body["effort"].as_str());
        sent(None)?;
        let answer = codex_mgr
            .reply_in(
                target,
                codex::Said {
                    developer_context: &input.developer_context,
                    public_message: &input.public_message,
                    images: &files.images,
                },
                model,
                effort,
                turn,
                task,
            )
            .await?;
        // What Codex said it took for the thread is kept for the card after a restart.
        if let Some(facts) = codex_mgr.actual_in(&target.id, &turn.agent, task_id.as_deref()) {
            lane::facts_cache::observe(&target.id, &turn.agent, &choice, &facts);
            // F91: what ran this turn of a task, for the independent review.
            let task = super::task_turn(&body).map(|(task, _)| task);
            super::ran::after_turn(task, &target.id, &turn.agent, &facts);
        }
        let reply = finalize_reply(&answer)?;
        attachments::report(&turn.agent, "codex", files.outcomes).await;
        return Ok(reply);
    }
    // OpenCode persists its own (profile, agent) session, so send only the
    // unseen public suffix after the latest already-successful pair on this
    // lane (or bounded public context from the caller when there is no match).
    // A Claude lane is one live TUI session: it already holds the earlier conversation.
    let picture = task.as_mut().and_then(|work| work.picture.take());
    let native = match cli {
        Some(cli) => Some(claude_lane(target, &body, cli, lanes, turn, task).await?),
        None => None,
    };
    // MEDIA: a native lane gets a letter's files copied into its work folder. OpenCode gets none:
    // its requests pass the gateway's 2 MiB bound (`filters::BODY`) and the session sends its
    // earlier messages again each turn, so one photo would break every later turn of the line.
    // A CLI that takes no file is told so plainly, and the owner sees it at the file.
    let place = match (&native, cli) {
        (Some((line, _)), Some(kind)) if kind != lane::Cli::OpenCode => {
            Place::Lane(line.work_dir())
        }
        _ => Place::Nowhere,
    };
    let cli = cli
        .map(lane::Cli::name)
        .or_else(|| runtime::handles(&target.kind).then_some("opencode"));
    let files = attachments::for_turn(place, &turn.agent, history, message, None).await?;
    let (history, message) = (files.history, files.message);
    let continuing = match &native {
        Some((_, fresh)) => !fresh,
        None => runtime::handles(&target.kind),
    };
    let context = if continuing {
        unseen_history(&history, turn)
    } else {
        &history
    };
    let prompt = build_prompt(
        context,
        &message,
        body["displayMessage"].as_str(),
        body["language"].as_str().unwrap_or("en"),
    );
    let answer = if let Some((line, _)) = native {
        // F72: the line that holds this letter's turn is known to whoever asks how it ended.
        let key = body["requestId"]
            .as_str()
            .map(|id| super::replay::key(&target.id, &turn.agent, id));
        let mut held = |trace| {
            if let Some(key) = &key {
                lane::outcome::asking(key.clone(), &line);
            }
            sent(trace)
        };
        // Dropped before the answer (the order of a machine broken off): the CLI is told to stop.
        let cut = lane::Cut::new(&line);
        let answer = line
            .ask_marked(&prompt, picture.as_deref(), &mut held)
            .await;
        cut.over();
        super::limits_cache::after_turn(line.clone(), target.id.clone());
        let answer = match answer {
            Ok(answer) => answer,
            Err(error) => {
                let reason = line.failure();
                return Err(match line.left() {
                    Some(since) => failed(&target.id, since, reason, error),
                    None => failure::marked(reason, error),
                });
            }
        };
        // What the CLI reported (Claude's journal, Antigravity's status line) is kept.
        let facts = line.actual().await;
        lane::facts_cache::observe(&target.id, &turn.agent, &choice, &facts);
        // F91: what ran this turn of a task, for the independent review.
        // The executor's and the reviewer's turn alike.
        let task = super::task_turn(&body).map(|(task, _)| task);
        super::ran::after_turn(task, &target.id, &turn.agent, &facts);
        answer
    } else if runtime::handles(&target.kind) {
        let mut call = opencode_call(&target.kind, &body, &prompt);
        // A session the runtime opens with no checkpoint has seen none of it: it takes the whole history.
        call["whole"] = json!(build_prompt(
            &history,
            &message,
            body["displayMessage"].as_str(),
            body["language"].as_str().unwrap_or("en"),
        ));
        sent(None)?;
        let out = runtime
            .call(target, &turn.agent, "chat", call)
            .await
            .map_err(|status| {
                let said = match status {
                    axum::http::StatusCode::PAYLOAD_TOO_LARGE => REPLY_TOO_LARGE,
                    _ => "OpenCode unavailable",
                };
                failure::marked(failure::Reason::of(status.as_u16()), said.into())
            })?;
        if out["unprimed"] == true {
            // Its lane starts from this turn: no earlier pair counts as seen.
            turn.reset_completed();
        }
        // F91: the model OpenCode answered with, kept as any other line's report.
        let model = out["model"].as_str().map(str::to_owned);
        let via = lane::runtime_facts::Via::Protocol;
        let facts = lane::runtime_facts::RuntimeFacts::reported(model, None, via);
        lane::facts_cache::observe(&target.id, &turn.agent, &choice, &facts);
        let task = super::task_turn(&body).map(|(task, _)| task);
        super::ran::after_turn(task, &target.id, &turn.agent, &facts);
        out["reply"].as_str().unwrap_or_default().to_owned()
    } else {
        sent(None)?;
        tokio::select! {
            answer = codex(target, &prompt, &body) => answer?,
            () = runtime::called_off(pause::epoch(), &turn.agent) => return Err("Codex turn broken off".into()),
        }
    };
    let reply = finalize_reply(&answer)?;
    if let (true, Some(cli)) = (has_agent, cli) {
        attachments::report(&turn.agent, cli, files.outcomes).await;
    }
    Ok(reply)
}

/// The native TUI lane that does this employee's work with this profile (started on first use).
async fn claude_lane(
    target: &Target,
    body: &Value,
    cli: lane::Cli,
    lanes: &lane::Lanes,
    turn: &Turn,
    task: Option<lane::TaskWork>,
) -> Result<(Arc<lane::NativeLane>, bool), String> {
    let spec = match cli {
        lane::Cli::Claude => {
            let (model, effort) = claude::options(body)?;
            lane::Spec {
                cli,
                bin: claude::Client::installed().binary().to_path_buf(),
                lead: vec![],
                model: model.map(str::to_owned),
                effort: effort.map(str::to_owned),
            }
        }
        _ => native::lane_spec(cli, body)?,
    };
    let (found, fresh) = lanes.ensure_in(target, &turn.agent, spec, task).await?;
    if fresh {
        turn.reset_completed();
    }
    Ok((found, fresh))
}

async fn codex(target: &Target, prompt: &str, body: &Value) -> Result<String, String> {
    let mut cmd = session::cli(target)?;
    cmd.args([
        "exec",
        "--json",
        "--ephemeral",
        "--skip-git-repo-check",
        "--ignore-user-config",
        "--sandbox",
        "read-only",
        "--disable",
        "shell_tool",
        "--disable",
        "unified_exec",
        "-c",
        "web_search=\"disabled\"",
        "--color",
        "never",
    ]);
    if let Some(model) = body.get("model").and_then(Value::as_str) {
        cmd.args(["--model", model]);
    }
    if let Some(level) = body.get("effort").and_then(Value::as_str) {
        cmd.arg("-c")
            .arg(format!("model_reasoning_effort=\"{level}\""));
    }
    cmd.arg("-");
    let mut answer = String::new();
    let ok = native::records(cmd, prompt, |event| {
        // `--ephemeral` keeps no journal: what it spent is told here only.
        if event["type"] == "turn.completed" {
            super::tokens::spent(&target.home, super::tokens::openai(&event["usage"]));
        }
        if event["type"] == "item.completed"
            && event["item"]["type"] == "agent_message"
            && let Some(text) = event["item"]["text"].as_str()
        {
            answer = text.to_owned();
        }
    })
    .await?;
    if !ok || answer.trim().is_empty() {
        return Err("Codex did not return a reply".into());
    }
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_opencode_chat_names_only_a_model_the_member_chose() {
        // Nothing chosen, or "auto": no model, the line runs with its profile's (never "gpt-5").
        for body in [json!({}), json!({"model": "auto"}), json!({"model": ""})] {
            let call = opencode_call("api", &body, "Привет");
            assert_eq!(call, json!({"prompt": "Привет"}), "{body}");
        }
        let chosen = json!({"model": "gpt-5-mini", "effort": "low"});
        assert_eq!(
            opencode_call("api", &chosen, "Привет"),
            json!({"prompt": "Привет", "model": "gpt-5-mini", "effort": "low"})
        );
        // Other OpenCode profiles take no model from a chat at all.
        assert!(
            opencode_call("local_model", &chosen, "x")
                .get("model")
                .is_none()
        );
    }

    #[test]
    fn prompt_validation() {
        assert!(parse(&json!({"message": "   ", "history": []})).is_err());
        assert!(
            parse(&json!({"message": "привет", "history": [{"role": "system", "text": "x"}]}))
                .is_err()
        );
        assert!(parse(&json!({"message": "я".repeat(MAX_MESSAGE + 1)})).is_err());
        let prompt = format!("  \n{}\n", "я".repeat(MAX_MESSAGE - 4));
        assert_eq!(parse(&json!({"message":prompt})).unwrap().1, prompt);

        let items: Vec<Value> = (0..20)
            .map(|i| json!({"role": if i % 2 == 0 { "user" } else { "assistant" }, "text": format!("т{i}")}))
            .collect();
        let (history, message) = parse(&json!({"message": "привет", "history": items})).unwrap();
        assert_eq!(history.len(), KEEP_EVENTS);
        assert_eq!(history[0].1, "т8");
        let prompt = build_prompt(&history, &message, None, "ru");
        assert!(prompt.ends_with("User: привет\nAssistant:"));
        assert!(!prompt.contains("JSON"));
        // Captain's Cyrillic text takes precedence even if UI locale is English
        // or the outer wrapper prompt is in English.
        let ru_in_en = build_prompt(
            &[],
            "Discuss the idea with the captain: Привет, обсудим проект",
            Some("Привет, обсудим проект"),
            "en",
        );
        assert!(ru_in_en.contains("Use Russian only if"));
        assert!(!ru_in_en.contains("JSON"));
        // Explicit separate plan request from first-officer passes through intact.
        let plan = build_prompt(
            &[],
            "Return only JSON matching {\"goal\":\"string\"}.",
            None,
            "en",
        );
        assert!(plan.contains("Return only JSON matching"));
        assert!(!plan.starts_with("If a JSON"));
    }

    #[test]
    fn reply_bound_preserves_valid_proposals_and_rejects_oversized() {
        // 12,000-char Cyrillic proposal (previously silently truncated at 8,000) stays intact.
        let valid_proposal = format!("{{\"plan\":\"{}\"}}", "п".repeat(12_000));
        assert_eq!(finalize_reply(&valid_proposal).unwrap(), valid_proposal);

        // Exact char ceiling passes without truncation.
        let exact_chars = "я".repeat(runtime::filters::REPLY_CHARS);
        assert_eq!(
            finalize_reply(&exact_chars).unwrap().chars().count(),
            runtime::filters::REPLY_CHARS
        );

        // Exceeding char ceiling reports too large instead of truncating.
        let over_chars = "я".repeat(runtime::filters::REPLY_CHARS + 1);
        assert_eq!(finalize_reply(&over_chars).unwrap_err(), REPLY_TOO_LARGE);

        // Exceeding UTF-8 byte ceiling (4-byte emoji under char limit) also reports too large.
        let over_bytes = "🚀".repeat(runtime::filters::REPLY_BYTES / 4 + 1);
        assert!(over_bytes.chars().count() < runtime::filters::REPLY_CHARS);
        assert_eq!(finalize_reply(&over_bytes).unwrap_err(), REPLY_TOO_LARGE);
    }

    #[test]
    fn runtime_hand_off_across_profiles_and_no_duplicate_within_lane() {
        let hub = console::Hub::default();
        let hist_ab = vec![
            (Role::User, "Control word is ALBATROSS-42".to_string()),
            (Role::Assistant, "Noted ALBATROSS-42".to_string()),
        ];

        // Turn 1 completes on (air, hugo).
        let t1 = hub.reserve("air", "hugo").unwrap();
        t1.begin("Control word is ALBATROSS-42");
        // In-flight start() must not count as already-successful before complete().
        assert_eq!(unseen_history(&hist_ab, &t1), hist_ab.as_slice());
        t1.complete("Noted ALBATROSS-42");
        drop(t1);

        // Turn 2 on the same (air, hugo) lane sends no duplicate transcript.
        let t2 = hub.reserve("air", "hugo").unwrap();
        t2.begin("Follow-up on air");
        let same_lane = unseen_history(&hist_ab, &t2);
        assert!(same_lane.is_empty());
        let same_prompt = build_prompt(same_lane, "Follow-up on air", None, "en");
        assert!(!same_prompt.contains("ALBATROSS-42"));
        assert!(same_prompt.ends_with("User: Follow-up on air\nAssistant:"));
        drop(t2);

        // Reassigning Hugo to studio-lab gets bounded public context from caller.
        let t3 = hub.reserve("studio-lab", "hugo").unwrap();
        t3.begin("What is the control word?");
        let reassigned = unseen_history(&hist_ab, &t3);
        assert_eq!(reassigned, hist_ab.as_slice());
        let handoff_prompt = build_prompt(reassigned, "What is the control word?", None, "en");
        assert!(handoff_prompt.contains("User: Control word is ALBATROSS-42\n"));
        assert!(handoff_prompt.contains("Assistant: Noted ALBATROSS-42\n"));
        t3.complete("ALBATROSS-42");
        drop(t3);

        // Switching back to (air, hugo) sends only the unseen suffix after the matched pair.
        let hist_with_suffix = vec![
            (Role::User, "Control word is ALBATROSS-42".to_string()),
            (Role::Assistant, "Noted ALBATROSS-42".to_string()),
            (Role::User, "What is the control word?".to_string()),
            (Role::Assistant, "ALBATROSS-42".to_string()),
        ];
        let t4 = hub.reserve("air", "hugo").unwrap();
        t4.begin("Back on air");
        assert_eq!(
            unseen_history(&hist_with_suffix, &t4),
            &hist_with_suffix[2..]
        );
        drop(t4);

        // Server restart (fresh Hub) falls back to caller public context.
        let restarted = console::Hub::default();
        let t5 = restarted.reserve("air", "hugo").unwrap();
        t5.begin("After restart");
        assert_eq!(
            unseen_history(&hist_with_suffix, &t5),
            hist_with_suffix.as_slice()
        );
        drop(t5);

        // Credential lines in caller history are scrubbed while normal words remain intact.
        let leaky = vec![(
            Role::User,
            "Check task-list\nAuthorization: Bearer secret-999\nsk-live-secret-123456".to_string(),
        )];
        let scrubbed = build_prompt(&leaky, "Continue", None, "en");
        assert!(scrubbed.contains("Check task-list"));
        assert!(!scrubbed.contains("secret-999"));
        assert!(!scrubbed.contains("sk-live-secret-123456"));
    }

    #[test]
    fn old_empty_and_oversized_histories_preserve_whole_newest_turns_and_message() {
        let hub = console::Hub::default();

        // Empty history stays empty.
        let t_empty = hub.reserve("p1", "hugo").unwrap();
        t_empty.begin("Hello");
        assert!(unseen_history(&[], &t_empty).is_empty());
        let empty_prompt = build_prompt(&[], "Hello", None, "en");
        assert!(empty_prompt.ends_with("User: Hello\nAssistant:"));
        drop(t_empty);

        // Old history evicted past lane capacity (or never seen) falls back to caller context.
        for i in 0..70 {
            let t = hub.reserve("p1", "hugo").unwrap();
            t.begin(&format!("q{i}"));
            t.complete(&format!("a{i}"));
        }
        let old_hist = vec![
            (Role::User, "q0".to_string()),
            (Role::Assistant, "a0".to_string()),
        ];
        let t_old = hub.reserve("p1", "hugo").unwrap();
        t_old.begin("Check old");
        assert_eq!(unseen_history(&old_hist, &t_old), old_hist.as_slice());
        let latest_hist = vec![
            (Role::User, "q69".to_string()),
            (Role::Assistant, "a69".to_string()),
        ];
        assert!(unseen_history(&latest_hist, &t_old).is_empty());
        drop(t_old);

        // Oversized UTF-8 history with max Cyrillic message keeps newest whole turn and full message.
        let max_cyrillic = "я".repeat(MAX_MESSAGE);
        let oversized_utf8 = vec![
            (Role::User, "ж".repeat(10_000)),
            (Role::Assistant, "old-answer".to_string()),
            (Role::User, "keep-user".to_string()),
            (Role::Assistant, "keep-assistant".to_string()),
        ];
        let bounded = build_prompt(&oversized_utf8, &max_cyrillic, None, "ru");
        assert!(bounded.len() <= runtime::filters::PROMPT_BYTES);
        assert!(bounded.contains("User: keep-user\nAssistant: keep-assistant\n"));
        assert!(!bounded.contains("old-answer"));
        assert!(bounded.ends_with(&format!("User: {max_cyrillic}\nAssistant:")));

        // Oversized 4-byte emoji history stays under PROMPT_BYTES preserving newest whole turns.
        let emoji_history: Vec<(Role, String)> = (0..6)
            .map(|i| {
                let role = if i % 2 == 0 {
                    Role::User
                } else {
                    Role::Assistant
                };
                (role, format!("m{i}-{}", "🚀".repeat(4_000)))
            })
            .collect();
        let emoji_prompt = build_prompt(&emoji_history, "Recall", None, "en");
        assert!(emoji_prompt.len() <= runtime::filters::PROMPT_BYTES);
        assert!(emoji_prompt.contains("m5-"));
        assert!(emoji_prompt.contains("m4-"));
        assert!(!emoji_prompt.contains("m0-"));
        assert!(emoji_prompt.ends_with("User: Recall\nAssistant:"));

        // ASCII history exceeding MAX_HISTORY_TOTAL drops oldest whole turns without shortening message.
        let ascii_history: Vec<(Role, String)> = (0..8)
            .map(|i| {
                let role = if i % 2 == 0 {
                    Role::User
                } else {
                    Role::Assistant
                };
                (role, format!("t{i}-{}", "a".repeat(6_000)))
            })
            .collect();
        let ascii_prompt = build_prompt(&ascii_history, "Current question", None, "en");
        assert!(ascii_prompt.len() <= runtime::filters::PROMPT_BYTES);
        assert!(ascii_prompt.contains("t7-"));
        assert!(ascii_prompt.contains("t6-"));
        assert!(!ascii_prompt.contains("t0-"));
        assert!(ascii_prompt.ends_with("User: Current question\nAssistant:"));

        // Current message itself is never silently shortened even when it leaves zero room for history.
        let huge_msg = "🚀".repeat(16_384);
        let no_room = build_prompt(&old_hist, &huge_msg, None, "en");
        assert!(!no_room.contains("User: q0"));
        assert!(no_room.ends_with(&format!("User: {huge_msg}\nAssistant:")));
    }

    #[test]
    fn codex_turn_splits_hidden_role_prompt_and_public_display_message() {
        let hist = vec![
            (Role::User, "Earlier Bearer secret-tok-12345".to_string()),
            (Role::Assistant, "Earlier reply".to_string()),
        ];
        let full = "Role: First Officer. Hidden instructions.\nUser asked: Привет, план?";
        let turn = build_codex_turn(&hist, full, Some("Привет, план?"), "en");
        assert_eq!(turn.public_message, "Привет, план?");
        assert!(turn.developer_context.contains("Use Russian only if"));
        assert!(turn.developer_context.contains("Hidden instructions."));
        assert!(turn.developer_context.contains("Earlier reply"));
        assert!(!turn.developer_context.contains("secret-tok-12345"));

        // Plain turn without separate displayMessage keeps message public and omits duplicate wrapper.
        let plain = build_codex_turn(&[], "Hello team", None, "en");
        assert_eq!(plain.public_message, "Hello team");
        assert!(
            !plain
                .developer_context
                .contains("Private role and task instructions")
        );
    }
}
