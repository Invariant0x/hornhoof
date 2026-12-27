//! What a line of an agent asks of the computers, over a listener of this computer only (`line` of the
//! operations). On a joined computer every ask goes to the ship, as for the vault and the phones.
use super::{Ask, Holder, Said, refused};
use app_platform::access::lines::{Lines, no_line};
use axum::{
    Json, Router,
    body::{Body, Bytes},
    extract::{DefaultBodyLimit, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::{StreamExt, stream};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    io,
    sync::{Arc, OnceLock},
    time::Duration,
};
use tokio::time::sleep;

/// What an agent is told, before the names of the computers.
pub const HOW: &str = r#"You have full access, as their person, to computers of the project: install programs there, drive them and the browser, use whatever the task needs. Run a command (bash; PowerShell on Windows): `curl -sSN --fail-with-body -H "Authorization: Bearer $HORNHOOF_COMPUTERS_LINE" --json '{"computer":"NAME","command":"..."}' "$HORNHOOF_COMPUTERS"`. Its output comes as it runs and ends with a line `exit N`; with no such line the outcome is unknown, look before you run it again. Closing the request ends the command, so start long work detached. A file there: `curl -sS --fail-with-body -H "Authorization: Bearer $HORNHOOF_COMPUTERS_LINE" -T - "$HORNHOOF_COMPUTERS?computer=NAME&command=COMMAND" < FILE`, where COMMAND, url-encoded, writes its input: `cat > PATH.part && mv PATH.part PATH`; on Windows `$o=[IO.File]::Create('PATH.part'); [Console]::OpenStandardInput().CopyTo($o); $o.Close(); Move-Item -Force PATH.part PATH`. A file back: the same address without `-T`, with `-o FILE` and a COMMAND that prints it: `cat PATH`; on Windows `[IO.File]::OpenRead('PATH').CopyTo([Console]::OpenStandardOutput())`. A path is from the home folder there unless absolute. The computers:"#;

type Kept = Arc<Lines<Holder>>;

fn lines() -> Kept {
    static OPEN: OnceLock<Kept> = OnceLock::new();
    OPEN.get_or_init(Default::default).clone()
}

/// `line`: the address and a token of its own for a new line.
pub fn open(who: Holder) -> Option<Value> {
    let open = lines();
    let said = open.open(who.clone(), || app(lines()))?;
    let token = said["token"].as_str()?.to_owned();
    // The line is known by its token, so that its end ends what it runs.
    let line = token.clone();
    open.insert(token, Holder { line, ..who });
    Some(said)
}

pub fn close(token: &str) {
    lines().close(token);
}

fn app(open: Kept) -> Router {
    Router::new()
        .route("/", get(take).post(asked).put(put))
        .layer(DefaultBodyLimit::disable())
        .with_state(open)
}

/// Asked of the ship, here or at the other end of the fleet.
async fn ship(who: &Holder, ask: Ask) -> Said {
    let far: String = who.line.chars().take(16).collect();
    let input = json!({ "agent": who.agent, "computer": { "line": far, "ask": ask } });
    match app_platform::ports::ship_vault::ask(input) {
        Some(answer) => answer.await,
        None => super::ask(who, ask),
    }
}

fn answer((status, body): Said) -> Response {
    let status = StatusCode::from_u16(status).unwrap_or(StatusCode::CONFLICT);
    (status, Json(body)).into_response()
}

/// The output of one job as it comes. Dropped before its end, the job is stopped.
struct Job {
    who: Holder,
    id: String,
    over: bool,
}

impl Drop for Job {
    fn drop(&mut self) {
        if !self.over {
            let (who, id) = (self.who.clone(), self.id.clone());
            tokio::spawn(async move { ship(&who, Ask::Stop { id }).await });
        }
    }
}

/// How the job ended.
type End = Result<i64, String>;

impl Job {
    /// The next output, and the end with the last of it.
    async fn read(&mut self) -> (Vec<u8>, Option<End>) {
        loop {
            let id = self.id.clone();
            let (status, body) = ship(&self.who, Ask::Read { id }).await;
            let data = body["data"].as_str().and_then(|d| STANDARD.decode(d).ok());
            let data = data.unwrap_or_default();
            let why = || body["error"].as_str().unwrap_or("The ship did not answer.");
            let end = if status != 200 {
                Some(Err(why().to_owned()))
            } else if body["done"] != true {
                None
            } else if let Some(code) = body["code"].as_i64() {
                Some(Ok(code))
            } else if body["error"].is_string() {
                Some(Err(why().to_owned()))
            } else {
                Some(Ok(0))
            };
            self.over = end.is_some();
            if end.is_some() || !data.is_empty() {
                return (data, end);
            }
            sleep(Duration::from_millis(150)).await;
        }
    }
}

/// A started job, or the refusal to answer with.
async fn start(who: Holder, ask: Ask) -> Result<Job, Response> {
    let (status, body) = ship(&who, ask).await;
    match body["id"].as_str().filter(|_| status == 200) {
        Some(id) => Ok(Job {
            who,
            id: id.to_owned(),
            over: false,
        }),
        None => Err(answer((status, body))),
    }
}

/// What `POST` says.
#[derive(Deserialize)]
struct Command {
    computer: String,
    command: String,
}

fn run(Command { computer, command }: Command, stdin: bool, raw: bool) -> Ask {
    Ask::Run {
        computer,
        command,
        stdin,
        raw,
    }
}

async fn asked(
    State(open): State<Kept>,
    headers: HeaderMap,
    Json(said): Json<Command>,
) -> Response {
    let Some((who, _)) = open.holder(&headers) else {
        return no_line();
    };
    match start(who, run(said, false, false)).await {
        Ok(job) => text(job),
        Err(no) => no,
    }
}

/// The output as it comes, and `exit N` on a line of its own.
fn text(job: Job) -> Response {
    let output = stream::unfold(Some((job, true)), |left| async move {
        let (mut job, mut fresh) = left?;
        let (mut data, end) = job.read().await;
        if let Some(last) = data.last() {
            fresh = *last == b'\n';
        }
        let more = end.is_none();
        if let Some(end) = end {
            let gap = if fresh { "" } else { "\n" };
            let last = match end {
                Ok(code) => format!("{gap}exit {code}\n"),
                Err(why) => format!("{gap}error: {why}\n"),
            };
            data.extend(last.into_bytes());
        }
        let next = more.then_some((job, fresh));
        Some((Ok::<_, io::Error>(Bytes::from(data)), next))
    });
    Body::from_stream(output).into_response()
}

/// Why stdout that was asked for as it is did not come whole.
fn broken(end: &End) -> Option<String> {
    match end {
        Ok(0) => None,
        Ok(code) => Some(format!("the command ended with exit {code}")),
        Err(why) => Some(why.clone()),
    }
}

/// `GET`: the stdout of a command, as it is.
async fn take(
    State(open): State<Kept>,
    headers: HeaderMap,
    Query(said): Query<Command>,
) -> Response {
    let Some((who, _)) = open.holder(&headers) else {
        return no_line();
    };
    let mut job = match start(who, run(said, false, true)).await {
        Ok(job) => job,
        Err(no) => return no,
    };
    // A command that failed with nothing to give is a refusal; one that failed later is a broken answer.
    let (first, end) = job.read().await;
    let why = end.as_ref().and_then(broken);
    if first.is_empty()
        && let Some(why) = &why
    {
        return answer(refused(why.clone()));
    }
    let rest = end.is_none().then_some(job);
    let head = match why {
        Some(why) => Err(io::Error::other(why)),
        None => Ok(Bytes::from(first)),
    };
    let rest = stream::unfold(rest, |job| async move {
        let mut job = job?;
        let (data, end) = job.read().await;
        let next = end.is_none().then_some(job);
        let data = match end.as_ref().and_then(broken) {
            Some(why) => Err(io::Error::other(why)),
            None => Ok(Bytes::from(data)),
        };
        Some((data, next))
    });
    Body::from_stream(stream::iter([head]).chain(rest)).into_response()
}

/// `PUT`: the body of the request is the input of the command.
async fn put(
    State(open): State<Kept>,
    headers: HeaderMap,
    Query(said): Query<Command>,
    body: Body,
) -> Response {
    let Some((who, _)) = open.holder(&headers) else {
        return no_line();
    };
    let job = match start(who, run(said, true, false)).await {
        Ok(job) => job,
        Err(no) => return no,
    };
    // Left early, the job is dropped and the command stopped: its input is never closed short.
    let mut body = body.into_data_stream();
    let mut held = Vec::new();
    let mut more = true;
    while more {
        match body.next().await {
            Some(Ok(piece)) => held.extend_from_slice(&piece),
            Some(Err(_)) => return answer(refused("The input did not come whole.")),
            None => more = false,
        }
        while held.len() >= super::hub::PIECE || !more {
            let size = held.len().min(super::hub::PIECE);
            let last = !more && size == held.len();
            let ask = Ask::In {
                id: job.id.clone(),
                data: STANDARD.encode(&held[..size]),
                more: !last,
            };
            let said = ship(&job.who, ask).await;
            match said {
                (200, _) => drop(held.drain(..size)),
                (429, _) => {
                    sleep(Duration::from_millis(100)).await;
                    continue;
                }
                // The command ended without the rest.
                (410, _) => return text(job),
                said => return answer(said),
            }
            if last {
                break;
            }
        }
    }
    text(job)
}
