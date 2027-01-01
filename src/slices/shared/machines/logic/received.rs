//! F91: a task with code of the ship on an agent of this computer's own subscription. Before the letter of the
//! board the ship's package comes down into the task's copy here, at "done" the work goes up, each by an order
//! of the ship; the copy and Git are providers' and task-copies'. What the ship has not taken, or what is not
//! committed, stays here; no record of the task is kept.
use super::{
    super::Lent,
    client::Client,
    copies::{CHUNK, service_account},
    directory::Directory,
    package::MAX_PACKAGE,
    protocol::{Command, UP_CHUNK},
};
use app_platform::operations::OperationError;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::sync::Arc;

const COPIES: &str = "shared/task-copies";

/// How this slice asks task-copies about tasks: the application's asks the operations, the tests theirs.
#[derive(Clone, Copy)]
pub(super) struct Tasks {
    /// The ship's copy for a turn of `agent` on `task` is ready (`path_of`); `Err`: the turn must not run.
    pub(super) ready: fn(&str, &str) -> Result<(), String>,
    /// A folder of a received task (`open_received`): `copy` or `mail`.
    pub(super) folder: fn(&str, &str) -> Result<Lent, OperationError>,
    /// `drop_received`.
    pub(super) drop: fn(&str),
    /// The tasks with a copy here (`received_tasks`); `Err`: it cannot be said.
    pub(super) held: fn() -> Result<Vec<String>, ()>,
    /// The package in `mail` goes into the copy (`false`), or what is new in the copy goes into `mail` (`true`),
    /// with the path of the copy; `Err`: why not.
    pub(super) pass: fn(&str, bool) -> Result<String, String>,
    /// Puts what the copy of the task has and the ship has not, uncommitted changes too, into its `mail`
    /// (`leave_task`); `false`: it could not.
    pub(super) leave: fn(&str) -> bool,
    /// F101: whether this installation has a captain of its own; what cannot be asked is taken as yes.
    pub(super) captain: fn() -> bool,
    /// F101: what the ship put here goes (`forget_ship` of the slices that hold it), its sign-ins always, the
    /// copies when all their work has got through (`true`); `false`: not all went.
    pub(super) clear: fn(bool) -> bool,
}

impl Default for Tasks {
    fn default() -> Self {
        Self {
            ready: |agent, task| {
                let who = app_platform::documents::crew_principal(agent, agent);
                let answer = app_platform::operations::call(
                    COPIES,
                    &who,
                    "path_of",
                    json!({ "taskId": task }),
                    super::super::resources(),
                )
                .map_err(|_| "copies_unavailable".to_owned())?;
                match answer["outcome"].as_str() {
                    Some("ready") => Ok(()),
                    _ => Err(answer["reason"]
                        .as_str()
                        .unwrap_or("copies_unavailable")
                        .to_owned()),
                }
            },
            folder: |task, part| {
                app_platform::operations::open(
                    COPIES,
                    &service_account(),
                    "open_received",
                    json!({ "taskId": task, "part": part }),
                    super::super::resources(),
                )
            },
            drop: |task| {
                // A folder that could not be removed stays and is used again by the next turn.
                let _ = app_platform::operations::call(
                    COPIES,
                    &service_account(),
                    "drop_received",
                    json!({ "taskId": task }),
                    super::super::resources(),
                );
            },
            held: || {
                let told = app_platform::operations::call(
                    COPIES,
                    &service_account(),
                    "received_tasks",
                    json!({}),
                    super::super::resources(),
                )
                .map_err(drop)?;
                serde_json::from_value(told["tasks"].clone()).map_err(drop)
            },
            pass: |task, give| {
                let input = json!({ "taskId": task, "give": give });
                match providers("task_copy", input) {
                    Ok(told) => Ok(told["folder"].as_str().unwrap_or_default().to_owned()),
                    Err(OperationError::Invalid(why)) => Err(why.to_owned()),
                    Err(_) => Err("workspace-failed".to_owned()),
                }
            },
            leave: |task| providers("leave_task", json!({ "taskId": task })).is_ok(),
            captain: || belongs("captain"),
            clear: |copies| {
                let providers = providers("forget_ship", json!({}));
                let copies = !copies
                    || app_platform::operations::call(
                        COPIES,
                        &service_account(),
                        "forget_ship",
                        json!({}),
                        super::super::resources(),
                    )
                    .is_ok();
                providers.is_ok() && copies
            },
        }
    }
}

/// An operation of providers, asked as this slice.
fn providers(op: &str, input: Value) -> Result<Value, OperationError> {
    app_platform::operations::call(
        "shared/providers",
        &service_account(),
        op,
        input,
        super::super::resources(),
    )
}

/// The people membership told of last. Before it has told of anybody nothing is taken from anybody.
pub(super) fn belongs(person: &str) -> bool {
    app_core::aboard::people().is_none_or(|people| people.iter().any(|one| one.id == person))
}

fn failed(status: u16, word: &str) -> (u16, Value) {
    (status, json!({ "error": word }))
}

/// Why a step with the server did not come through: a number and a word.
type Failure = (u16, String);
fn failure(code: u16, word: &str) -> Failure {
    (code, word.to_owned())
}
/// What a step with the server answered when it did not say yes: its own number and word.
fn told_no(status: u16, data: &Value, otherwise: &str) -> Failure {
    (
        status,
        data["error"].as_str().unwrap_or(otherwise).to_owned(),
    )
}
/// Adds the next piece of what the server gives in pieces `{size, offset, data, done}`, of at most `most` bytes in all, checked against what
/// the ones before said: whether it was the last, `None` for a piece that does not fit them.
pub(super) fn take_piece(
    bytes: &mut Vec<u8>,
    size: &mut Option<u64>,
    piece: &Value,
    most: u64,
) -> Option<bool> {
    let (total, done) = (piece["size"].as_u64()?, piece["done"].as_bool()?);
    let chunk = STANDARD.decode(piece["data"].as_str()?).ok()?;
    let now = bytes.len() as u64 + chunk.len() as u64;
    let fits = piece["offset"].as_u64()? == bytes.len() as u64
        && total <= most
        && *size.get_or_insert(total) == total
        && chunk.len() <= CHUNK
        && now <= total
        && (done || !chunk.is_empty())
        && (!done || now == total);
    bytes.extend(chunk);
    fits.then_some(done)
}

/// A reply that says no: the number of the status and the word, as the caller of the call is told.
impl Directory {
    /// The package of a task, whole, from the server: asked in order from offset 0, each time as `command` puts
    /// it, until it says it is done, every piece checked against what the one before said (the offset it was asked
    /// for, the size, bounded, base64, never more than the size).
    pub(super) async fn fetch_package(
        self: &Arc<Self>,
        client: &Client,
        command: impl Fn(u64) -> Command + Send + Sync,
    ) -> std::result::Result<Vec<u8>, Failure> {
        let remote = client.server_remote();
        let (mut bytes, mut size) = (Vec::new(), None);
        loop {
            let receipt = self
                .exchange_waiting(
                    &client.server,
                    &remote,
                    || true,
                    || command(bytes.len() as u64),
                )
                .await
                .map_err(|_| failure(503, "server-unreachable"))?;
            if receipt.status != 200 {
                return Err(told_no(receipt.status, &receipt.data, "fetch-failed"));
            }
            if take_piece(&mut bytes, &mut size, &receipt.data, MAX_PACKAGE)
                .ok_or_else(|| failure(502, "bad-package"))?
            {
                return Ok(bytes);
            }
        }
    }
    /// A bundle to the ship in chunks in order, each as `command` puts it; the last names `head`.
    pub(super) async fn send_up(
        self: &Arc<Self>,
        client: &Client,
        bundle: &[u8],
        head: &str,
        command: impl Fn(u64, String, Option<String>) -> Command + Send + Sync,
    ) -> std::result::Result<String, Failure> {
        let remote = client.server_remote();
        let mut offset = 0u64;
        let mut outcome = "unchanged".to_owned();
        let chunks: Vec<&[u8]> = bundle.chunks(UP_CHUNK).collect();
        for (n, chunk) in chunks.iter().enumerate() {
            let last = n + 1 == chunks.len();
            let receipt = self
                .exchange_waiting(
                    &client.server,
                    &remote,
                    || true,
                    || {
                        command(
                            offset,
                            STANDARD.encode(chunk),
                            last.then(|| head.to_owned()),
                        )
                    },
                )
                .await
                .map_err(|_| failure(503, "server-unreachable"))?;
            if receipt.status != 200 {
                return Err(told_no(receipt.status, &receipt.data, "hand-in-failed"));
            }
            offset += chunk.len() as u64;
            if let Some(said) = receipt.data["outcome"].as_str() {
                outcome = said.to_owned();
            }
        }
        Ok(outcome)
    }
    /// The ship put this computer out: what each copy still has goes to its task's branch, and a copy goes
    /// only when the ship has said it has it. `false`: one stays, and is tried again at the next contact.
    pub(super) async fn farewell(self: &Arc<Self>, client: &Client) -> bool {
        let tasks = self.tasks();
        let Ok(held) = (tasks.held)() else {
            return false;
        };
        let mut all = true;
        for task in held {
            match self.send_left(client, &task).await {
                Ok(()) => (tasks.drop)(&task),
                Err(word) => {
                    self.client_note(&format!("the work of task {task} stays here: {word}"));
                    all = false;
                }
            }
        }
        all
    }

    async fn send_left(self: &Arc<Self>, client: &Client, task: &str) -> Result<(), String> {
        let tasks = self.tasks();
        let (leave, id) = (tasks.leave, task.to_owned());
        let left = tokio::task::spawn_blocking(move || leave(&id)).await;
        if !left.unwrap_or(false) {
            return Err("workspace-failed".into());
        }
        let mail = (tasks.folder)(task, "mail").map_err(|_| "workspace-failed")?;
        if mail.exists("bundle") {
            let (Ok(bundle), Ok(head)) = (mail.read("bundle"), mail.read_to_string("head")) else {
                return Err("workspace-failed".into());
            };
            self.send_up(client, &bundle, head.trim(), |offset, data, done| {
                Command::Farewell {
                    task: task.to_owned(),
                    offset,
                    data,
                    done,
                }
            })
            .await
            .map_err(|(_, word)| word)?;
        }
        // Changes that are not the task's are not sent: the copy that holds them stays.
        mail.exists("clean")
            .then_some(())
            .ok_or_else(|| "uncommitted-off-the-task".into())
    }

    /// The ship's package of `task` goes into its `mail`, fetched as `command` puts it.
    async fn bring(
        self: &Arc<Self>,
        client: &Client,
        task: &str,
        command: impl Fn(u64, String) -> Command + Send + Sync,
    ) -> std::result::Result<(), (u16, String)> {
        let tasks = self.tasks();
        let no_folder = || (503, "workspace-failed".to_owned());
        let (Ok(copy), Ok(mail)) = ((tasks.folder)(task, "copy"), (tasks.folder)(task, "mail"))
        else {
            return Err(no_folder());
        };
        let have = copy
            .read_to_string(".git/ship-head")
            .map(|commit| commit.trim().to_owned())
            .ok()
            .filter(|have| have.len() == 40 && have.bytes().all(|b| b.is_ascii_hexdigit()))
            .unwrap_or_default();
        let package = self
            .fetch_package(client, |offset| command(offset, have.clone()))
            .await?;
        mail.write("package", &package, 0o600)
            .map_err(|_| no_folder())
    }

    /// What the agent committed in `task` goes up as `command` puts it, and a copy that holds nothing of its own
    /// goes. `taken`, `unchanged`, or the word of why the ship did not take it.
    async fn take_up(
        self: &Arc<Self>,
        client: &Client,
        task: &str,
        command: impl Fn(u64, String, Option<String>) -> Command + Send + Sync,
    ) -> std::result::Result<String, String> {
        let tasks = self.tasks();
        let mail = (tasks.folder)(task, "mail").map_err(|_| "workspace-failed")?;
        let _ = mail.remove_file("package");
        let mut outcome = "unchanged".to_owned();
        if mail.exists("bundle") {
            let (Ok(bundle), Ok(head)) = (mail.read("bundle"), mail.read_to_string("head")) else {
                return Err("workspace-failed".into());
            };
            outcome = self
                .send_up(client, &bundle, head.trim(), command)
                .await
                .map_err(|(_, word)| word)?;
        }
        if mail.exists("clean") {
            (tasks.drop)(task);
        }
        Ok(outcome)
    }

    /// The package of `task` or its work, as the ship orders: `{bring: {task}}` answers `{folder}` of the copy
    /// here, `{take: {task}}` answers `{handIn}` as providers says one.
    pub(super) async fn task_order(self: &Arc<Self>, client: &Client, body: Value) -> (u16, Value) {
        let take = body.get("take").is_some();
        let Some(task) = body[if take { "take" } else { "bring" }]["task"].as_str() else {
            return failed(400, "invalid");
        };
        let task = task.to_owned();
        let pass = |give: bool| {
            let (pass, task) = (self.tasks().pass, task.clone());
            tokio::task::spawn_blocking(move || pass(&task, give))
        };
        let lost = |_| "workspace-failed".to_owned();
        if take {
            let package = |offset, data, done| Command::TaskPackage {
                task: task.clone(),
                offset,
                data,
                done,
            };
            let taken = async {
                pass(true).await.map_err(lost)??;
                self.take_up(client, &task, package).await
            };
            let told = match taken.await {
                Ok(outcome) => json!({ "outcome": outcome }),
                // As the board writes a reason.
                Err(word) => json!({ "outcome": "refused", "reason": word.replace('-', "_") }),
            };
            return (200, json!({ "handIn": told }));
        }
        let fetch = |offset, have| Command::TaskFetch {
            task: task.clone(),
            offset,
            have,
        };
        if let Err((status, word)) = self.bring(client, &task, fetch).await {
            return failed(status, &word);
        }
        match pass(false).await.map_err(lost).and_then(|done| done) {
            Ok(folder) => (200, json!({ "folder": folder })),
            Err(word) => failed(409, &word),
        }
    }
}
