//! F104: full access to a computer. The switches and what runs there are in `hub.rs`, the tools of agents in
//! `run.rs`, the helper of this computer in `helper.rs`. See `contract/`.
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
#[path = "run.rs"]
mod run;
#[path = "owner_cli.rs"]
mod owner_cli;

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
    // The version names the installer of this ship's release, the instance the installation on the ship's computer.
    let instance = super::resources().env("HORNHOOF_INSTANCE").ok().flatten();
    Json(
        json!({ "computers": hub.list(), "version": env!("CARGO_PKG_VERSION"), "instance": instance }),
    )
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
    match op {
        "list_computers" => Ok(run::computers(&hub().list())),
        "run_on_computer" => {
            use app_platform::ports::agent_files::{fetch, lay};
            use app_platform::ports::call::broken;
            Ok(run::run(&input, ask, lay, fetch, broken))
        }
        // With no machine named, this computer is the one that was ended.
        "carry" if input["ended"] == true => {
            match input["machine"].as_str() {
                Some(machine) => hub().forget(machine),
                None => hub().ended(),
            }
            Ok(json!({}))
        }
        "carry" => Ok(helper::carry(&hub(), &input)),
        _ => Err(OperationError::Invalid("operation")),
    }
}

#[cfg(test)]
#[path = "../tests/api.rs"]
mod tests;
