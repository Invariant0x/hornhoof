//! F104: full access to a computer. The switches and what runs there are in `hub.rs`, the lines of agents in
//! `listener.rs`, the helper of this computer in `helper.rs`. See `contract/`.
use super::Dir;
use app_platform::operations::{self, OperationError};
use axum::{
    Json, Router,
    extract::{Query, State},
    http::StatusCode,
    routing::get,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::{Arc, OnceLock};

#[path = "helper.rs"]
mod helper;
#[path = "hub.rs"]
mod hub;
#[path = "listener.rs"]
mod listener;
#[path = "owner_cli.rs"]
mod owner_cli;

pub(super) use listener::HOW;

use hub::{Ask, Book, HERE, Holder, Hub, Said, refused};

pub(super) const OWNER_COMMAND: app_platform::facts::OwnerCommand = owner_cli::COMMAND;

/// In the slice's private folder: the switches and the record.
const BOOK: &str = "access.json";

fn itself() -> app_core::access::Principal {
    app_platform::documents::crew_principal("computer-access", "Service")
}

/// The book as it is on disk. One that cannot be read starts empty and is not written over.
fn read_book(own: &Dir) -> Option<Book> {
    match own.read(BOOK) {
        Ok(bytes) => serde_json::from_slice(&bytes).ok(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Book::default()),
        Err(_) => None,
    }
}

fn hub() -> Arc<Hub> {
    static HUB: OnceLock<Arc<Hub>> = OnceLock::new();
    HUB.get_or_init(|| {
        let own = super::resources().dir("own").ok();
        let book = own.as_ref().and_then(read_book);
        let readable = book.is_some();
        Arc::new(Hub::new(book.unwrap_or_default(), move |book| {
            let Some(own) = own.as_ref().filter(|_| readable) else {
                return false;
            };
            serde_json::to_vec(book).is_ok_and(|bytes| own.write(BOOK, &bytes, 0o600).is_ok())
        }))
    })
    .clone()
}

/// Whether this installation is a computer that joined a ship.
fn joined() -> bool {
    app_platform::ports::ship_vault::ask(Value::Null).is_some()
}

/// The text as the record has it: a value of the vault stands by its name. `None` when the vault cannot say.
fn logged(text: &str) -> Option<String> {
    let input = json!({ "text": text });
    let answer = operations::call(
        "shared/vault",
        &itself(),
        "names",
        input,
        super::resources(),
    );
    answer.ok()?["text"].as_str().map(str::to_owned)
}

/// One thing a line asked of the ship.
fn ask(who: &Holder, ask: Ask) -> Said {
    let record = match &ask {
        Ask::Run { command, .. } => match logged(command) {
            Some(record) => record,
            None => return refused("The record could not be written."),
        },
        _ => String::new(),
    };
    hub().ask(who, ask, record)
}

/// What every turn of an agent is told while some computer has access; `None` while none has.
fn told() -> Option<String> {
    app_core::crew_words::lay("computers.md", HOW);
    let all = hub().list();
    let with: Vec<String> = all
        .iter()
        .filter(|c| c["state"] == "on")
        .map(|c| {
            let word = |key: &str| c[key].as_str().unwrap_or_default().to_owned();
            format!("{} ({})", word("name"), word("os"))
        })
        .collect();
    if with.is_empty() {
        return None;
    }
    Some(format!(
        "computers.md: you have full access, as their person, to computers of the project: {}.",
        with.join(", ")
    ))
}

#[derive(Deserialize)]
struct Of {
    #[serde(default)]
    machine: String,
}

async fn record(State(hub): State<Arc<Hub>>, Query(of): Query<Of>) -> Json<Value> {
    let mut log = hub.record(&of.machine);
    for line in &mut log {
        let id = line["agent"].as_str().unwrap_or_default();
        line["agent"] = app_platform::documents::stored_member_name("shared/crew", id).into();
    }
    Json(json!({ "log": log }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Switch {
    machine: String,
    on: bool,
    #[serde(default)]
    lang: String,
}

async fn screen(State(hub): State<Arc<Hub>>) -> Json<Value> {
    // The version names the installer of this ship's release.
    Json(json!({ "computers": hub.list(), "version": env!("CARGO_PKG_VERSION") }))
}

async fn flip(State(hub): State<Arc<Hub>>, Json(said): Json<Switch>) -> StatusCode {
    if said.machine != HERE && !app_platform::work::is_hex64(&said.machine) {
        return StatusCode::NOT_FOUND;
    }
    let lang = match said.lang.get(..2) {
        Some("ru") => "ru",
        Some("pt") => "pt-BR",
        _ => "en",
    };
    match hub.switch(&said.machine, said.on, lang) {
        true => StatusCode::NO_CONTENT,
        false => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

pub(super) fn router() -> Router {
    Router::new()
        .route("/", get(screen).post(flip))
        .route("/log", get(record))
        .with_state(hub())
}

/// Started with the server.
pub(super) fn start() {
    helper::start();
}

/// What `operations.rs` hands on.
pub(super) fn operation(op: &str, input: Value) -> Result<Value, OperationError> {
    let word = |key: &str| {
        let said = input[key].as_str().filter(|w| !w.is_empty());
        said.map(str::to_owned)
            .ok_or(OperationError::Invalid("computer access"))
    };
    match op {
        "line" => {
            let holder = |token: &str| Holder {
                agent: String::new(),
                task: None,
                line: token.to_owned(),
            };
            let mut who = holder("");
            who.agent = word("agent")?;
            who.task = input["task"].as_str().map(str::to_owned);
            listener::open(who).ok_or(OperationError::Internal)
        }
        "line_end" => {
            let token = word("token")?;
            listener::close(&token);
            hub().end(&token);
            Ok(json!({}))
        }
        "agent" => {
            let who = Holder {
                agent: word("agent")?,
                task: None,
                line: format!("far:{}", word("line")?),
            };
            let asked = serde_json::from_value::<Ask>(input["ask"].clone());
            let asked = asked.map_err(|_| OperationError::Invalid("ask"))?;
            let (status, body) = ask(&who, asked);
            Ok(json!({ "status": status, "body": body }))
        }
        "carry" if input["ended"] == true => {
            hub().forget(&word("machine")?);
            Ok(json!({}))
        }
        "carry" => Ok(helper::carry(&hub(), &input)),
        "told" => Ok(json!({ "text": told() })),
        _ => Err(OperationError::Invalid("operation")),
    }
}

#[cfg(test)]
#[path = "../tests/api.rs"]
mod tests;
