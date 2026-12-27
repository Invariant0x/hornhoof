//! F70: how an agent works with phones. Each running line of an agent has a token of its own, told the address of a
//! listener on this computer only. A phone is held by the agent, not by the line (`lending.rs`). On a computer that
//! joined a ship the listener asks the ship: the phones and who holds them are there.
use super::{
    actions::TEXT_MOST,
    driver::{self, Reached, Verb},
    listing,
    session::Bridge,
};
use app_platform::{
    access::lines::{self as agent_lines, no_line},
    operations::OperationError,
};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::post,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard},
};
use tokio::time::{Duration, Instant};

/// The picture crosses to a joined computer in pieces of at most so many bytes: a reply of the door holds no more.
pub(super) const PIECE: usize = 192 * 1024;
/// How long a picture not taken to the end is kept: its line may have gone.
const KEEP: Duration = Duration::from_secs(5 * 60);
const APK_MAX: usize = 512 * 1024 * 1024;
pub(super) const COMMAND_MAX: usize = 32 * 1024;

/// What a line asks, as the body says it.
#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "lowercase", deny_unknown_fields)]
enum Ask {
    List,
    Take {
        phone: String,
    },
    Release {
        phone: String,
    },
    /// `from`: the piece of the picture a joined computer asks for next.
    Screen {
        phone: String,
        #[serde(default, rename = "from")]
        _from: usize,
    },
    Shell {
        phone: String,
        command: String,
    },
    Type {
        phone: String,
        text: String,
    },
}

impl Ask {
    /// The phone as the line named it and what to do to it; `None` for what is not done to a phone.
    fn verb(self) -> Option<(String, Verb)> {
        match self {
            Self::Screen { phone, .. } => Some((phone, Verb::Capture)),
            Self::Shell { phone, command } => {
                let fits = (1..=COMMAND_MAX).contains(&command.len()) && !command.contains('\0');
                fits.then_some((phone, Verb::Shell(command)))
            }
            Self::Type { phone, text } => {
                let fits = (1..=TEXT_MOST).contains(&text.len());
                fits.then_some((phone, Verb::Type(text)))
            }
            Self::List | Self::Take { .. } | Self::Release { .. } => None,
        }
    }
}

/// What a line is answered with; the error is in words for the agent.
pub(super) enum Said {
    Json(Value),
    Png(Vec<u8>),
}
/// Why not: the word of the refusal, and what the agent reads.
pub(super) struct No {
    /// The listener tells the words alone; the tests ask which refusal it was.
    #[cfg_attr(not(test), allow(dead_code))]
    pub code: &'static str,
    pub words: String,
}
type Answer = std::result::Result<Said, No>;
fn no(code: &'static str) -> No {
    No {
        code,
        words: driver::message(code).to_owned(),
    }
}

#[derive(Default)]
struct Kept {
    /// The running lines and the agent of each.
    open: agent_lines::Lines<String>,
    /// The picture a joined computer is taking in pieces, by agent and line.
    shots: Mutex<Shots>,
}
type Shots = HashMap<(String, String), (Instant, Vec<u8>)>;
#[derive(Clone, Default)]
pub(super) struct Lines(Arc<Kept>);

impl Lines {
    fn shots(&self) -> MutexGuard<'_, Shots> {
        self.0.shots.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// `line {agent, task?}` and `line_end {token}` of the operations, answered at once.
pub(super) fn told(bridge: &Bridge, op: &str, input: Value) -> Result<Value, OperationError> {
    let word = |key: &str| {
        let said = input[key].as_str().map(str::to_owned);
        said.ok_or(OperationError::Invalid("the line"))
    };
    if op == "line_end" {
        bridge.lines.0.open.close(&word("token")?);
        return Ok(json!({}));
    }
    line(bridge, &word("agent")?).ok_or(OperationError::Internal)
}

/// `line {agent}`: a token for a new line and the address it asks.
pub(super) fn line(bridge: &Bridge, agent: &str) -> Option<Value> {
    let open = &bridge.lines.0.open;
    open.open(agent.to_owned(), || app(bridge.clone()))
}

/// What the ship knows a line of a joined computer by: not its token.
fn short(token: &str) -> &str {
    token.get(..16).unwrap_or(token)
}

/// The id of the phone a line named by its id or name.
fn found(bridge: &Bridge, named: &str) -> std::result::Result<String, No> {
    let phones = bridge.lending.registry.list().unwrap_or_default();
    let phone = phones
        .into_iter()
        .find(|p| p.id == named || p.name == named);
    phone.map(|p| p.id).ok_or_else(|| no("phone_not_allowed"))
}

/// The member's name as the crew has it now.
pub(super) fn name_of(agent: &str) -> String {
    app_platform::documents::stored_member_name("shared/crew", agent)
}

/// The phone is another's: whose.
fn busy(bridge: &Bridge, phone: &str) -> No {
    let words = match bridge.lending.holder(phone) {
        Some(agent) => format!("busy, {} has it", name_of(&agent)),
        None => "busy".to_owned(),
    };
    No {
        code: "phone_busy",
        words,
    }
}
fn refused(bridge: &Bridge, phone: &str, code: &'static str) -> No {
    match code {
        "phone_busy" => busy(bridge, phone),
        code => no(code),
    }
}

/// One thing an agent asked, done.
pub(super) async fn say(bridge: &Bridge, agent: &str, body: Value) -> Answer {
    let ask = serde_json::from_value::<Ask>(body).map_err(|_| no("invalid_action"))?;
    let done = || Ok(Said::Json(json!({ "done": true })));
    // Giving a phone back goes through a pause: nothing goes to the phone.
    if let Ask::Release { phone } = &ask {
        bridge.lending.release(&found(bridge, phone)?, agent);
        return done();
    }
    if bridge.pause.is_paused() {
        return Err(no("paused"));
    }
    match ask {
        Ask::List => {
            let phones = listing::of(bridge, agent).await;
            let phones = phones.map_err(|_| no("unavailable"))?;
            Ok(Said::Json(json!({ "phones": phones })))
        }
        Ask::Take { phone } => {
            let id = found(bridge, &phone)?;
            let taken = driver::take(bridge, agent, &id).await;
            taken.map_err(|err| {
                if err == super::Error::Gone && bridge.pause.is_paused() {
                    return no("paused");
                }
                refused(bridge, &id, driver::code(err))
            })?;
            done()
        }
        ask => {
            let (phone, verb) = ask.verb().ok_or_else(|| no("invalid_action"))?;
            act(bridge, agent, &found(bridge, &phone)?, verb).await
        }
    }
}

/// An action: the phone is taken for the agent when it is free, and the one command goes to it.
async fn act(bridge: &Bridge, agent: &str, phone: &str, verb: Verb) -> Answer {
    let reached = driver::serve(bridge, agent, phone, verb).await;
    match reached.map_err(|code| refused(bridge, phone, code))? {
        Reached::Png(png) => Ok(Said::Png(png)),
        Reached::Output(output) => Ok(Said::Json(json!({ "output": output }))),
    }
}

/// The verb and its arguments of an order of the server, read as a line's own; a phone is not named in it.
pub(super) fn order(verb: &str, mut args: Value) -> Option<Verb> {
    let said = args.as_object_mut()?;
    let verb = if verb == "capture" { "screen" } else { verb };
    said.insert("do".into(), verb.into());
    said.insert("phone".into(), "-".into());
    let ask = serde_json::from_value::<Ask>(args).ok()?;
    ask.verb().map(|(_, verb)| verb)
}

/// The listener of the lines.
pub(super) fn app(bridge: Bridge) -> Router {
    Router::new()
        .route("/", post(asked))
        .route(
            "/install",
            post(install).layer(DefaultBodyLimit::max(APK_MAX)),
        )
        .with_state(bridge)
}

fn refusal(status: StatusCode, words: &str) -> Response {
    (status, Json(json!({ "error": words }))).into_response()
}
fn respond(answer: Answer) -> Response {
    match answer {
        Ok(Said::Json(body)) => Json(body).into_response(),
        Ok(Said::Png(png)) => ([(header::CONTENT_TYPE, "image/png")], png).into_response(),
        Err(no) => refusal(StatusCode::CONFLICT, &no.words),
    }
}

/// Whose line asks: its agent and its token.
fn holder(bridge: &Bridge, headers: &HeaderMap) -> Option<(String, String)> {
    bridge.lines.0.open.holder(headers)
}
async fn asked(
    State(bridge): State<Bridge>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let Some((agent, token)) = holder(&bridge, &headers) else {
        return no_line();
    };
    if let Some(answer) = far(&agent, &token, &body).await {
        return respond(answer);
    }
    respond(say(&bridge, &agent, body).await)
}

/// Why the ship did not say yes. With no answer from it (503) a command may have been carried out all the same.
pub(super) fn unsaid(ask: &Value, status: u16, said: &Value) -> No {
    let words = said["error"].as_str().unwrap_or("The ship did not answer");
    if status == 503 && matches!(ask["do"].as_str(), Some("shell" | "type")) {
        let code = "outcome_unknown";
        let words = format!("{words}. {}", driver::message(code));
        return No { code, words };
    }
    No {
        code: "unavailable",
        words: words.to_owned(),
    }
}

/// The same asked of the ship this computer joined; `None`: it joined none. A picture comes in pieces.
async fn far(agent: &str, token: &str, body: &Value) -> Option<Answer> {
    let mut picture = Vec::new();
    loop {
        let mut ask = body.clone();
        if !picture.is_empty() {
            ask["from"] = picture.len().into();
        }
        let phone = json!({ "line": short(token), "ask": ask });
        let input = json!({ "agent": agent, "phone": phone });
        let (status, said) = app_platform::ports::ship_vault::ask(input)?.await;
        if status != 200 {
            return Some(Err(unsaid(body, status, &said)));
        }
        let Some(piece) = said["png"].as_str() else {
            return Some(Ok(Said::Json(said)));
        };
        match STANDARD.decode(piece) {
            Ok(piece) if !piece.is_empty() => picture.extend(piece),
            _ => return Some(Err(no("unavailable"))),
        }
        if picture.len() as u64 >= said["size"].as_u64().unwrap_or(0) {
            return Some(Ok(Said::Png(picture)));
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct FromMachine {
    agent: String,
    line: String,
    ask: Value,
}

/// `agent` of the operations: what a line of a joined computer asks, answered as `{status, body}`. A picture is kept
/// in memory until its last piece is taken.
pub(super) async fn of_machine(bridge: &Bridge, input: Value) -> Option<Value> {
    let FromMachine { agent, line, ask } = serde_json::from_value(input).ok()?;
    // A line may take the pictures of two phones at once.
    let key = (agent, format!("{line} {}", ask["phone"]));
    let from = ask["from"].as_u64().unwrap_or(0) as usize;
    if from > 0 {
        let mut shots = bridge.lines.shots();
        let png = shots.get(&key).map(|(_, png)| png.clone());
        let png = png.unwrap_or_default();
        if from.saturating_add(PIECE) >= png.len() {
            shots.remove(&key);
        }
        return Some(piece(&png, from));
    }
    Some(match say(bridge, &key.0, ask).await {
        Ok(Said::Json(body)) => json!({ "status": 200, "body": body }),
        Ok(Said::Png(png)) => {
            let first = piece(&png, 0);
            let mut shots = bridge.lines.shots();
            // What a computer that went away never took to the end goes with a later picture.
            shots.retain(|_, (taken, _)| taken.elapsed() < KEEP);
            if png.len() > PIECE {
                shots.insert(key, (Instant::now(), png));
            }
            first
        }
        Err(no) => json!({ "status": 409, "body": { "error": no.words } }),
    })
}
/// The piece of the picture that starts at `from`, and the size of the whole.
fn piece(png: &[u8], from: usize) -> Value {
    let rest = png.get(from..).unwrap_or_default();
    let part = STANDARD.encode(&rest[..rest.len().min(PIECE)]);
    json!({ "status": 200, "body": { "png": part, "size": png.len() } })
}

#[derive(Deserialize)]
struct Where {
    phone: String,
}

/// An apk file, put on a phone of this computer.
async fn install(
    State(bridge): State<Bridge>,
    headers: HeaderMap,
    Query(Where { phone }): Query<Where>,
    apk: Bytes,
) -> Response {
    let Some((agent, _)) = holder(&bridge, &headers) else {
        return no_line();
    };
    let elsewhere = "An apk installs only from a line of the ship, on a phone of its own computer. On this phone open the app's Play Store page: am start -a android.intent.action.VIEW -d <url>.";
    if app_platform::ports::ship_vault::ask(Value::Null).is_some() {
        return refusal(StatusCode::CONFLICT, elsewhere);
    }
    if bridge.pause.is_paused() {
        return respond(Err(no("paused")));
    }
    let id = match found(&bridge, &phone) {
        Ok(id) => id,
        Err(no) => return respond(Err(no)),
    };
    let phone = bridge.lending.registry.get(&id);
    if phone.is_ok_and(|p| p.machine.is_some()) {
        return refusal(StatusCode::CONFLICT, elsewhere);
    }
    respond(act(&bridge, &agent, &id, Verb::Install(apk)).await)
}
